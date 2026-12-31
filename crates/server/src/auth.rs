//! Harness sign-in: real status per program and an in-app login flow.
//!
//! Status comes from the program's own check (`claude auth status`, `codex login status`,
//! `cursor-agent status`) plus what real runs report: a run that fails with an expired or
//! missing login marks its program as "needs login" until the next successful run or login.
//!
//! Login runs the program's login command under `script` (a pseudo terminal) on the computer,
//! with a dedicated home (`DATA_DIR/auth/<harness>/home`). The UI shows the sign-in link, a
//! device code or a field for the code the browser shows. After a successful login the new
//! credentials are copied to every Orbi of that program and to the service account, so new
//! Orbis start signed in.
//!
//! Claude Code is the exception (ADR 37): it keeps, renews and ends its login itself, in one
//! folder of its own (`DATA_DIR/auth/claude/login`) that every Orbi using it reads. OrbitBot never
//! opens that login; it only starts Claude Code's own commands and asks it who is signed in.
//!
//! Straight on a Mac (ADR 38) the service account is the user: his home is never read, written or
//! signed out. An API key is no environment variable there, because every process could read it. It
//! lies in a file: for Claude Code beside its login, for Codex as `auth.json`. Claude Code cannot save a
//! login there without the keychain, so its sign-in is `claude setup-token`: the server takes the token from
//! the screen (`setup_token.rs`) and writes it to Claude Code's login file, nowhere else.

use crate::db::{DbResult, Report};
use crate::programs::{Program, Programs};
use crate::setup_token::Screen;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::runner::App;

const INSTALL_FAILED: &str = "Die Installation hat nicht geklappt. Versuche es noch einmal.";
/// The installer builds the same images at the moment (`App::setup_builds`).
const SETUP_BUILDS: &str =
    "Die Einrichtung des Servers läuft noch und lädt das gerade. Versuche es danach noch einmal.";
/// The meta entry while the update of the programs waits for room on the disk.
const UPDATE_WAITS: &str = "update_waits";
/// What the dictation image with its model takes, with some room to build it.
const SPEECH_NEED: u64 = 4_000_000_000;

/// One change of the `auth_failed` list at a time (`mark_auth_failed`, `clear_auth_failed`).
static FAILED_LOGINS: Mutex<()> = Mutex::new(());

/// The Orbi image recipe, so the app can install or update all programs on any server.
const SANDBOX_DOCKERFILE: &str = include_str!("../../../share/deploy/sandbox/Dockerfile");
const SANDBOX_FILES: &[(&str, &[u8])] = &[
    ("Dockerfile", SANDBOX_DOCKERFILE.as_bytes()),
    (
        "orbitbot-desktop",
        include_bytes!("../../../share/deploy/sandbox/orbitbot-desktop"),
    ),
    (
        "orbitbot-browser",
        include_bytes!("../../../share/deploy/sandbox/orbitbot-browser"),
    ),
    (
        "orbitbot-browser.desktop",
        include_bytes!("../../../share/deploy/sandbox/orbitbot-browser.desktop"),
    ),
    (
        "orbitbot-browser-helper.desktop",
        include_bytes!("../../../share/deploy/sandbox/orbitbot-browser-helper.desktop"),
    ),
];
/// The speech input image recipe (ffmpeg, onnx-asr and the Parakeet model).
const SPEECH_DOCKERFILE: &str = include_str!("../../../share/deploy/speech/Dockerfile");

/// How long a sign-in may stay open before it is ended.
const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Claude Code renews an access token only in its last five minutes. While an Orbi works with it, and
/// before every run, it gets the chance to when nobody asked for this long (ms).
const CLAUDE_CHECK_AGE: i64 = 180_000;
const CLAUDE_CHECKED: &str = "auth_checked:claude";
/// A check that failed (a slow or missing Docker) is not tried again by every run right away.
const CLAUDE_CHECK_FAILED: &str = "auth_check_failed:claude";
const CLAUDE_STATUS: &[&str] = &["auth", "status", "--json"];
/// Shows the plan's usage. It needs a valid access token and no model, so Claude Code renews its login
/// first when that is due; `claude auth status` does not do so reliably (2.1.347).
const CLAUDE_RENEW: &[&str] = &["-p", "--no-session-persistence", "/usage"];
/// Commands that may write Claude Code's login take turns: none brings back a login that a sign-out
/// just ended.
static CLAUDE_TURN: Mutex<()> = Mutex::new(());

type LoginCommand = (
    &'static str,
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
);

/// Programs with an in-app login: command, arguments and extra environment.
fn login_command(harness: &str) -> Option<LoginCommand> {
    match harness {
        "claude" => Some(("claude", &["auth", "login"], &[])),
        "codex" => Some(("codex", &["login", "--device-auth"], &[])),
        "cursor" => Some(("cursor-agent", &["login"], &[])),
        // Antigravity signs in on its first start; an SSH session makes it print the link
        // and ask for the code instead of opening a browser.
        "antigravity" => Some(("agy", &[], &[("SSH_CONNECTION", "10.0.0.1 1 10.0.0.2 22")])),
        _ => None,
    }
}

/// How to end a running login or install.
enum Stop {
    Container(String),
    Pid(u32),
}

impl Stop {
    fn run(&self) {
        let (program, args) = match self {
            Stop::Container(name) => ("docker", vec!["rm".into(), "-f".into(), name.clone()]),
            Stop::Pid(pid) => ("kill", vec![pid.to_string()]),
        };
        let mut command = std::process::Command::new(program);
        command.args(args);
        let _ = crate::computer::limited_output(command);
    }
}

/// Credential files per program, relative to the home folder. Of `.claude.json` only the account
/// belongs to the login (`sandbox::remove_auth`). Claude Code's are only those an older version
/// copied into the homes, or a sign-in in a terminal; its login is in `App::claude_login`.
pub fn auth_files(harness: &str) -> &'static [&'static str] {
    match harness {
        "claude" => &[".claude/.credentials.json", ".claude.json"],
        "codex" => &[".codex/auth.json"],
        "cursor" => &[".config/cursor/auth.json"],
        "antigravity" => &[
            ".gemini/antigravity-cli/antigravity-oauth-token",
            ".config/antigravity/credential-user-scope",
        ],
        _ => &[],
    }
}

/// Run output that means the program must sign in again.
pub fn looks_like_auth_failure<'a>(texts: impl IntoIterator<Item = &'a str>) -> bool {
    texts.into_iter().any(|text| {
        let text = text.to_lowercase();
        [
            "oauth session expired",
            "failed to authenticate",
            "not logged in",
            "please run /login",
            "invalid api key",
            "authentication_error",
            "you are not logged in",
            "authentication required",
            "login required",
            "token has expired",
            "invalid_grant",
            // Codex: a refused key or login, and a login it can no longer renew.
            "401 unauthorized",
            "incorrect api key",
            "access token could not be refreshed",
        ]
        .iter()
        .any(|needle| text.contains(needle))
    })
}

pub fn login_hint(harness: &str) -> String {
    crate::errors::shown(crate::errors::Kind::Auth, harness, false).0
}

pub fn display_name(harness: &str) -> &str {
    match harness {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "cursor" => "Cursor",
        "antigravity" => "Antigravity",
        crate::mac_browser::COMMAND => "Browser",
        other => other,
    }
}

#[derive(Default)]
struct Session {
    harness: String,
    output: String,
    status: &'static str,
    error: Option<String>,
    stdin: Option<ChildStdin>,
    stop: Option<Stop>,
    /// Antigravity's login menu was answered.
    entered: bool,
    /// The sign-in link, kept once seen: wide terminal frames can push it out of `output`.
    url: Option<String>,
    /// Of a download by the server itself, 0 to 1.
    progress: Option<f64>,
    /// Of `claude setup-token`. Its end shows a token: `output` gets only what comes before it.
    screen: Option<Screen>,
}

/// Between a typed code and its Enter, at least; and how long to wait until the program has drawn the code.
const ENTER_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);
const ECHO_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);

const NO_CREDENTIALS: &str = "Die Anmeldung hat keine Zugangsdaten hinterlassen.";
const NOT_FINISHED: &str = "Die Anmeldung wurde nicht abgeschlossen.";
const EXPIRED: &str = "Die Anmeldung ist abgelaufen. Starte sie noch einmal.";
const REPLACED: &str = "Die Anmeldung wurde an anderer Stelle neu gestartet.";
const CODE_REFUSED: &str =
    "Der Code wurde nicht angenommen. Starte die Anmeldung noch einmal und nimm den neuen Code.";

/// Why Claude Code ended without a login, from its own words. The other programs never say this.
fn why_not_finished(output: &str) -> &'static str {
    match output.contains("code wasn't accepted") {
        true => CODE_REFUSED,
        false => NOT_FINISHED,
    }
}

impl Session {
    /// Draws the output of `claude setup-token`. It asks again after a refused code, but with a sign-in
    /// that no longer fits the open browser page: end it and say so.
    fn follow(&mut self, raw: &str) -> Option<Stop> {
        let screen = self.screen.as_mut()?;
        screen.draw(raw);
        self.output = screen.shown();
        let settled = screen.settled();
        if let Some(url) = first_url(&settled) {
            self.url = Some(url);
        }
        let error = settled.find("OAuth error:").map(|at| &settled[at..]);
        let error = error.filter(|_| self.status == "running")?;
        self.error = Some(why_not_finished(error).into());
        self.status = "failed";
        self.stdin = None;
        self.screen = None;
        self.stop.take()
    }
}

#[derive(Default, Clone)]
pub struct Logins(Arc<Mutex<HashMap<String, Session>>>);

impl Logins {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Removes ANSI escape sequences and carriage returns from terminal output.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\u{1b}' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for next in chars.by_ref() {
                        if next.is_ascii_alphabetic() || next == '~' {
                            break;
                        }
                    }
                } else if chars.peek() == Some(&']') {
                    // OSC (e.g. hyperlinks): skip to BEL or ESC \.
                    for next in chars.by_ref() {
                        if next == '\u{7}' || next == '\\' {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\r' => {}
            ch if ch.is_control() && ch != '\n' => {}
            ch => out.push(ch),
        }
    }
    out
}

/// How many bytes of `bytes` end on a whole character and outside an escape sequence, so a
/// sign-in link inside a terminal hyperlink is never cut between two reads.
fn complete_prefix(bytes: &[u8]) -> usize {
    let whole = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        _ => bytes.len(),
    };
    // A sequence that never ends must not hold back the output forever.
    if whole > 65_536 {
        return whole;
    }
    let Some(start) = bytes[..whole].iter().rposition(|b| *b == 0x1b) else {
        return whole;
    };
    let rest = &bytes[start + 1..whole];
    let done = match rest.first() {
        None => false,
        Some(b'[') => rest[1..]
            .iter()
            .any(|b| b.is_ascii_alphabetic() || *b == b'~'),
        Some(b']') => rest.contains(&0x07),
        Some(b'(' | b')') => rest.len() > 1,
        Some(_) => true,
    };
    if done { whole } else { start }
}

/// Progress of a Docker build from its plain output: the last "[k/n]" step, step k still
/// running, as a fraction for the progress bar. `None` when the output has no steps (npm).
fn build_progress(output: &str) -> Option<f64> {
    output.rmatch_indices('[').find_map(|(i, _)| {
        let rest = &output[i + 1..];
        let (k, n) = rest[..rest.find(']')?].split_once('/')?;
        let (k, n) = (k.trim().parse::<f64>().ok()?, n.trim().parse::<f64>().ok()?);
        (n > 0.0 && k >= 1.0 && k <= n).then(|| (k - 0.5) / n)
    })
}

/// The first sign-in link in the output.
fn first_url(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '<' || c == '>')
        .find(|word| word.starts_with("https://") && word.len() > 12)
        .map(|word| word.trim_end_matches(['.', ',', ')', ']']).to_string())
}

/// A device code like "ABCD-12345".
fn device_code(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace())
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-'))
        .find(|word| {
            let mut parts = word.split('-');
            matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None)
                if (4..=6).contains(&a.len()) && (4..=6).contains(&b.len())
                    && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-'))
        })
        .map(String::from)
}

/// The state behind a status that does not say "signed in": `login`, or `unknown` when the program did
/// not even run (Docker is down or slow), which says nothing about its login.
fn signed_out(answer: Result<String, String>) -> &'static str {
    match answer {
        Err(e) if crate::computer::did_not_run(&e) => "unknown",
        _ => "login",
    }
}

/// Antigravity is signed in, but Google holds the account back ("Your current account is not
/// eligible for Antigravity. Verify your account to continue."): `Some`, with Google's
/// verification link when the answer has one. Only a link to Google's own sign-in pages passes.
/// `command_result` keeps the last lines of the error only, so both the reason and the request
/// to verify count.
fn google_verify(error: &str) -> Option<Option<String>> {
    let lower = error.to_lowercase();
    if !lower.contains("verify your account") && !lower.contains("not eligible for antigravity") {
        return None;
    }
    let url = error
        .split_whitespace()
        .find(|word| word.starts_with("https://accounts.google.com/"))
        .map(|word| word.trim_end_matches(['.', ',', ')', ']']).to_string());
    Some(url)
}

/// Plain facts of a program's stored login for the account panel: e-mail, plan, organisation and
/// how it signed in. Read from the server's own login home only (an Orbi writes its home freely),
/// and only these named fields: no token ever leaves this function. `said` is the program's own
/// status (Claude Code and Cursor name their account there, their login is not read). `None` when
/// nothing is known.
pub(crate) fn account_details(home: &Path, harness: &str, said: &str) -> Option<Value> {
    let read = |file: &str| -> Value {
        crate::sandbox::read_auth(home, file)
            .ok()
            .and_then(|(_, bytes)| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null)
    };
    let text = |value: &Value, path: &str| -> Option<String> {
        value
            .pointer(path)?
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty() && text.len() <= 200)
            .map(String::from)
    };
    let title = |word: String| {
        let mut chars = word.chars();
        chars
            .next()
            .map(|first| first.to_uppercase().chain(chars).collect::<String>())
            .unwrap_or_default()
    };
    let (email, plan, organization, method) = match harness {
        "claude" => {
            let status: Value = serde_json::from_str(said.trim()).unwrap_or(Value::Null);
            // "max_5x" is "Max 5x"; an older version names only the plan.
            let plan = text(&status, "/planTier")
                .or_else(|| text(&status, "/subscriptionType"))
                .map(|plan| title(plan.replace('_', " ")));
            (
                text(&status, "/email"),
                plan,
                text(&status, "/orgName"),
                (status["authMethod"] == "claude.ai").then(|| "claude".to_string()),
            )
        }
        "codex" => {
            let login = read(".codex/auth.json");
            // A real id_token is far longer than a shown fact (the signature alone is ~340
            // characters): read it with its own limit, only its claims are shown.
            let claims = login
                .pointer("/tokens/id_token")
                .and_then(Value::as_str)
                .filter(|token| token.len() <= 16 * 1024)
                .and_then(crate::refresh::jwt_claims)
                .unwrap_or(Value::Null);
            (
                text(&claims, "/email"),
                text(&claims, "/https:~1~1api.openai.com~1auth/chatgpt_plan_type").map(title),
                None,
                text(&login, "/auth_mode").map(|mode| match mode.as_str() {
                    "chatgpt" => "chatgpt".to_string(),
                    _ => "apikey".to_string(),
                }),
            )
        }
        "cursor" => {
            let email = plain(said)
                .lines()
                .find_map(|line| line.split_once("Logged in as ").map(|(_, rest)| rest))
                .and_then(|rest| rest.split_whitespace().next())
                .map(|word| word.trim_end_matches(['.', ',']).to_string())
                .filter(|word| word.contains('@') && word.len() <= 200);
            (email, None, None, None)
        }
        "antigravity" => {
            let login = read(auth_files("antigravity")[0]);
            (
                text(&login, "/id_token_email"),
                None,
                None,
                text(&login, "/auth_method").map(|method| match method.as_str() {
                    "consumer" => "google".to_string(),
                    _ => "sso".to_string(),
                }),
            )
        }
        _ => return None,
    };
    let mut out = serde_json::Map::new();
    for (key, value) in [
        ("email", email),
        ("plan", plan),
        ("organization", organization),
        ("method", method),
    ] {
        if let Some(value) = value {
            out.insert(key.into(), json!(value));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

type LoginFile = Option<(std::time::SystemTime, Vec<u8>)>;

/// The program's main credential file in the login home: its time and content.
fn login_file(home: &Path, harness: &str) -> LoginFile {
    let file = auth_files(harness).first()?;
    crate::sandbox::read_auth(home, file).ok()
}

/// Whether the login home got a credential file since `before` was taken.
fn signed_in_since(before: &LoginFile, home: &Path, harness: &str) -> bool {
    let now = login_file(home, harness);
    now.is_some() && now != *before
}

/// The file Claude Code keeps its login in. OrbitBot asks whether it is there, never what is in it.
const CLAUDE_LOGIN_FILE: &str = ".credentials.json";
/// The API key of Claude Code on a Mac, beside its login: Orbis that use Claude Code can read this
/// folder, none can write it.
const CLAUDE_KEY_FILE: &str = "api-key";

/// When the token of the last `claude setup-token` ends (ms). Claude Code does not tell.
const CLAUDE_TOKEN_UNTIL: &str = "auth_token_until:claude";
/// Anthropic says one year; a day less, so OrbitBot asks for a new sign-in before runs fail.
const CLAUDE_TOKEN_LIFE: i64 = 364 * 24 * 60 * 60 * 1000;
/// Where the user ends such a token at Anthropic: Claude Code has no command for it.
const CLAUDE_REVOKE_URL: &str = "https://claude.ai/settings/claude-code";

/// Codex's `auth.json` with an API key, as `codex login --with-api-key` writes it.
fn codex_key_login(key: &str) -> Vec<u8> {
    json!({"auth_mode":"apikey", "OPENAI_API_KEY":key})
        .to_string()
        .into_bytes()
}

/// Whether an `auth.json` of Codex holds an API key, not the login of an account.
fn is_codex_key_login(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .is_ok_and(|login| login["OPENAI_API_KEY"].is_string() && !login["tokens"].is_object())
}

/// Sign-in, sign-out and the login sync of every program take turns.
static AUTH_LOCK: Mutex<()> = Mutex::new(());

impl App {
    fn auth_home(&self, harness: &str) -> PathBuf {
        self.cfg.data_dir.join("auth").join(harness).join("home")
    }

    /// The home of the service account, where programs on the server's own computer find their login.
    /// Straight on a Mac it is the user's own home: nothing of OrbitBot touches it.
    fn service_home(&self) -> Option<PathBuf> {
        if self.pc.has_own_programs() {
            return None;
        }
        std::env::var_os("HOME").map(PathBuf::from)
    }

    /// The homes that hold a copy of the program's login: its Orbis and the service account.
    fn login_copies(&self, harness: &str) -> Vec<PathBuf> {
        let mut homes: Vec<PathBuf> = self
            .db
            .bots_using(harness)
            .into_iter()
            .map(|bot| {
                if self.pc.has_own_programs()
                    && let Err(e) = self.make_orbi_home(&bot.id)
                {
                    warn!("auth", "{harness}: home of an Orbi: {e}");
                }
                self.cfg.data_dir.join("bots").join(bot.id).join("home")
            })
            .collect();
        homes.extend(self.service_home());
        homes
    }

    /// On a Mac nothing else brings the login into a new home, so it has to be there before the first run.
    fn make_orbi_home(&self, bot_id: &str) -> std::io::Result<()> {
        use crate::sandbox::at;
        let bots = self.cfg.data_dir.join("bots");
        std::fs::create_dir_all(&bots)?;
        let orbi = at::open_or_make_dir(&at::open_root(&bots)?, bot_id)?;
        at::open_or_make_dir(&orbi, "home").map(drop)
    }

    /// The API key of a program on a Mac. A token of a Claude account is none (`CLAUDE_CODE_OAUTH_TOKEN`):
    /// only versions older than the Mac variant stored one.
    fn mac_key(&self, harness: &str) -> Option<String> {
        self.program_key_env(harness)
            .into_iter()
            .find(|(name, _)| name.ends_with("_API_KEY"))
            .map(|(_, key)| key)
    }

    /// `program_env` for a Mac: where the key or the login is, never the key itself.
    pub(crate) fn mac_program_env(&self, harness: &str) -> Vec<(String, String)> {
        if harness != "claude" {
            return Vec::new();
        }
        if self.mac_key(harness).is_some() {
            let file = self.claude_login_dir().join(CLAUDE_KEY_FILE);
            return vec![(
                crate::adapters::claude::KEY_FILE_ENV.into(),
                file.display().to_string(),
            )];
        }
        self.claude_login()
            .map(|login| self.pc.claude_login_env(&login))
            .unwrap_or_default()
    }

    /// The home with Codex's API key on a Mac, apart from the login of the account: that one counts again
    /// once the key is deleted.
    fn codex_key_home(&self) -> PathBuf {
        self.cfg.data_dir.join("auth/codex/key")
    }

    /// Puts the API key of a program where only the programs of OrbitBot find it, or removes it there.
    /// With a lock of its own: a finished sign-in deletes the old key while it holds `AUTH_LOCK`.
    fn store_mac_key(&self, harness: &str) -> std::io::Result<()> {
        static KEY_LOCK: Mutex<()> = Mutex::new(());
        let _guard = KEY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let key = self.mac_key(harness);
        let (home, file, bytes) = match harness {
            "claude" => (
                self.make_claude_login_dir()
                    .map_err(std::io::Error::other)?,
                CLAUDE_KEY_FILE,
                key.map(String::into_bytes),
            ),
            "codex" => (
                self.codex_key_home(),
                auth_files("codex")[0],
                key.map(|key| codex_key_login(&key)),
            ),
            _ => return Ok(()),
        };
        let Some(bytes) = bytes else {
            return crate::sandbox::remove_auth(&home, &[file]).map_err(std::io::Error::other);
        };
        if crate::sandbox::read_auth(&home, file).is_ok_and(|(_, now)| now == bytes) {
            return Ok(());
        }
        std::fs::create_dir_all(&home)?;
        crate::sandbox::write_auth(&home, file, &bytes)
    }

    /// The user saved or deleted the API key of a program on a Mac: the files follow at once.
    pub(crate) fn mac_key_changed(&self, harness: &str) {
        // Only the key of Claude Code is ever deleted under the locks `sync_auth` takes.
        if harness != "claude" {
            return self.sync_auth(harness);
        }
        if let Err(e) = self.store_mac_key(harness) {
            warn!("auth", "{harness}: API key file: {e}");
        }
    }

    pub(crate) fn has_auth(home: &Path, harness: &str) -> bool {
        auth_files(harness)
            .first()
            .is_some_and(|file| home.join(file).exists())
    }

    /// Claude Code's login folder. Only Claude Code opens the file in it.
    fn claude_login_dir(&self) -> PathBuf {
        self.cfg.data_dir.join("auth/claude/login")
    }

    /// The login folder once Claude Code is signed in there. An SSH computer keeps its own.
    pub(crate) fn claude_login(&self) -> Option<PathBuf> {
        let dir = self.claude_login_dir();
        let signed_in = !self.pc.is_ssh() && dir.join(CLAUDE_LOGIN_FILE).is_file();
        signed_in.then_some(dir)
    }

    /// The login folder for the sandbox of an Orbi that uses Claude Code (also only in a group):
    /// there from the start, so a later sign-in needs no new container.
    pub(crate) fn claude_login_mount(&self, bot_id: &str) -> Option<PathBuf> {
        let uses = |bot: &crate::db::Bot| bot.id == bot_id;
        if !self.pc.is_isolated() || !self.db.bots_using("claude").iter().any(uses) {
            return None;
        }
        self.make_claude_login_dir()
            .map_err(|e| warn!("auth", "claude: {e}"))
            .ok()
    }

    fn make_claude_login_dir(&self) -> Result<PathBuf, String> {
        use std::os::unix::fs::DirBuilderExt;
        let dir = self.claude_login_dir();
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("login folder: {e}"))?;
        Ok(dir)
    }

    /// An older version kept Claude Code's login file in the login home and copied it to the Orbis.
    /// Moves that file, unread, to where Claude Code looks after it now, and deletes the copies. When
    /// Claude Code does not find it there (an older program), all stays as it was until the next start.
    /// Blocking.
    pub fn adopt_claude_login(&self) {
        let old = self.auth_home("claude").join(auth_files("claude")[0]);
        let plain = std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_file());
        if !plain || self.pc.is_ssh() || self.claude_login().is_some() {
            return;
        }
        let home = self.auth_home("claude");
        let moved = self.make_claude_login_dir().and_then(|dir| {
            let new = dir.join(CLAUDE_LOGIN_FILE);
            std::fs::rename(&old, &new).map_err(|e| e.to_string())?;
            let said = self.pc.claude_keeper(CLAUDE_STATUS, &home, &dir);
            let status: Value = serde_json::from_str(said.as_deref().unwrap_or_default().trim())
                .unwrap_or(Value::Null);
            if status["loggedIn"] == true {
                return Ok(());
            }
            let _ = std::fs::rename(&new, &old);
            Err(said
                .err()
                .unwrap_or_else(|| "Claude Code did not find it".into()))
        });
        match moved {
            Ok(()) => {
                self.remove_claude_copies();
                info!(
                    "auth",
                    "claude: the login moved to Claude Code's own folder"
                );
            }
            Err(e) => warn!("auth", "claude: the login stays where it was: {e}"),
        }
    }

    /// Deletes the login files an older version put into the homes of the Orbis.
    fn remove_claude_copies(&self) {
        for bot in self.db.bots() {
            let home = self.cfg.data_dir.join("bots").join(bot.id).join("home");
            if let Err(e) = crate::sandbox::remove_auth(&home, &auth_files("claude")[..1]) {
                warn!("auth", "claude: {e}");
            }
        }
    }

    /// Lets Claude Code look after its login when nobody did for `max_age` ms: it renews an access token
    /// that is about to end. It would do so in every run too, but the Orbis only read the folder, so one
    /// place renews and no Orbi can end or swap the login.
    pub fn check_claude_login(&self, max_age: i64) {
        // The token of a Mac cannot be renewed: there is nothing to look after.
        if self.prints_token("claude") {
            return;
        }
        let Some(login) = self.claude_login() else {
            return;
        };
        let _turn = CLAUDE_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let now = crate::db::now();
        let within = |key: &str| {
            let last = self.db.meta(key).and_then(|v| v.parse::<i64>().ok());
            last.is_some_and(|last| (0..max_age).contains(&(now - last)))
        };
        if within(CLAUDE_CHECKED) || within(CLAUDE_CHECK_FAILED) || self.signing_in("claude") {
            return;
        }
        let home = self.auth_home("claude");
        if let Err(e) = self.pc.claude_keeper(CLAUDE_RENEW, &home, &login) {
            warn!("auth", "claude: login check: {e}");
            // From the end of the try: one that timed out took a while itself.
            self.db
                .set_meta(CLAUDE_CHECK_FAILED, &crate::db::now().to_string())
                .report("remember the failed login check");
            return;
        }
        self.db
            .set_meta(CLAUDE_CHECKED, &now.to_string())
            .report("remember the login check");
    }

    /// The scheduler's part: a run can outlast the access token. Without work there is nothing to do,
    /// the next run asks first.
    pub fn keep_claude_login(&self) {
        let mut bots = self.db.bots_using("claude").into_iter();
        if bots.any(|bot| self.is_running(&bot.id)) {
            self.check_claude_login(CLAUDE_CHECK_AGE);
        }
    }

    /// The sign-in is `claude setup-token`: straight on a Mac, `claude auth login` cannot save its login
    /// (measured with 2.1.347 and 2.1.352: it wants the keychain, which the sandbox keeps closed).
    fn prints_token(&self, harness: &str) -> bool {
        harness == "claude" && self.pc.has_own_programs()
    }

    /// Writes the token of a finished `claude setup-token` where Claude Code reads its login.
    fn store_claude_token(&self, token: &str) -> Result<(), String> {
        let until = crate::db::now() + CLAUDE_TOKEN_LIFE;
        let file = crate::setup_token::login_file(token, until);
        let dir = self.make_claude_login_dir()?;
        if let Err(e) = crate::sandbox::write_auth(&dir, CLAUDE_LOGIN_FILE, &file) {
            warn!("auth", "claude: save the login: {e}");
            return Err(NO_CREDENTIALS.into());
        }
        self.db
            .set_meta(CLAUDE_TOKEN_UNTIL, &until.to_string())
            .report("remember the end of a sign-in");
        Ok(())
    }

    /// `harness_auth` for that token. `claude auth status` calls every token signed in, also an invalid one,
    /// and names no account, so it is not asked: the date and a failed run tell.
    fn claude_token_auth(&self) -> Value {
        let until: Option<i64> = self
            .db
            .meta(CLAUDE_TOKEN_UNTIL)
            .and_then(|v| v.parse().ok());
        if self.claude_login().is_none() {
            return json!({"id":"claude", "state":"login", "expiresAt":null, "canLogin":true});
        }
        if until.is_some_and(|until| until <= crate::db::now())
            || self.failed_logins().contains_key("claude")
        {
            return json!({"id":"claude", "state":"login", "reason":"expired", "canLogin":true});
        }
        // With an API key the date says nothing about the runs.
        let until = until.filter(|_| self.mac_key("claude").is_none());
        json!({
            "id":"claude", "state":"ok", "expiresAt":until, "canLogin":true, "via":"token",
            "account":{"method":"token"}
        })
    }

    fn signing_in(&self, harness: &str) -> bool {
        self.logins
            .lock()
            .values()
            .any(|session| session.harness == harness && session.status == "running")
    }

    /// The home whose credentials represent this program: the login home, else the first
    /// Orbi of the program.
    pub(crate) fn status_home(&self, harness: &str) -> Option<PathBuf> {
        if self.pc.has_own_programs() {
            // Never the home of an Orbi: what it left there would steer an answer that is not its own.
            return match harness {
                "claude" => self.claude_login().map(|_| self.auth_home("claude")),
                "codex" => [self.codex_key_home(), self.auth_home("codex")]
                    .into_iter()
                    .find(|home| Self::has_auth(home, "codex")),
                _ => None,
            };
        }
        let own = self.auth_home(harness);
        if Self::has_auth(&own, harness) || (harness == "claude" && self.claude_login().is_some()) {
            return Some(own);
        }
        self.db
            .bots_using(harness)
            .into_iter()
            .map(|bot| self.cfg.data_dir.join("bots").join(bot.id).join("home"))
            .find(|home| Self::has_auth(home, harness))
    }

    pub(crate) fn failed_logins(&self) -> serde_json::Map<String, Value> {
        self.db
            .meta("auth_failed")
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default()
    }

    /// A sign-in change: `write` stores it, then the known answer is forgotten. In this order a
    /// check that starts in between reads the new state and is still not kept; the other way
    /// round it would read the old state and be kept (a check reads the failed logins and the
    /// sign-outs).
    fn change_sign_in(&self, write: impl FnOnce()) {
        write();
        self.known_auth().forget();
    }

    pub fn mark_auth_failed(&self, harness: &str) {
        // Read, change and write the list as one step: two programs marked at once kept only one.
        let _turn = FAILED_LOGINS.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.failed_logins();
        let new = map
            .insert(harness.into(), json!(crate::db::now()))
            .is_none();
        let write = || {
            self.db
                .set_meta("auth_failed", &Value::Object(map).to_string())
                .report("remember a failed login");
        };
        if new {
            self.change_sign_in(write)
        } else {
            write()
        }
    }

    pub fn clear_auth_failed(&self, harness: &str) {
        self.forget_reviewer_model(); // a new sign-in or key may change what is usable
        let _turn = FAILED_LOGINS.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.failed_logins();
        if map.remove(harness).is_some() {
            self.change_sign_in(|| {
                self.db
                    .set_meta("auth_failed", &Value::Object(map).to_string())
                    .report("forget a failed login");
            });
        }
    }

    /// Sign-in state of one program: `ok`, `login`, `missing` (not installed) or `unknown`.
    pub fn harness_auth(&self, harness: &str) -> Value {
        self.wait_for_programs();
        if !self.harness_list().contains(&harness) {
            return json!({"id":harness, "state":"missing", "canLogin":false});
        }
        if self.prints_token(harness) {
            return self.claude_token_auth();
        }
        let can_login = login_command(harness).is_some() && !self.pc.is_ssh();
        let home = self.status_home(harness);
        let check = |bin: &str, args: &[&str]| self.pc.output(bin, args, home.as_deref());
        // What the program's own status said, for the account line (Cursor names it there).
        let mut said = String::new();
        let (state, detail) = match harness {
            "claude" => {
                let login = self.claude_login();
                let answer = match &login {
                    Some(login) => {
                        let _turn = CLAUDE_TURN.lock().unwrap_or_else(|e| e.into_inner());
                        self.pc
                            .claude_keeper(CLAUDE_STATUS, &self.auth_home(harness), login)
                    }
                    None => check("claude", CLAUDE_STATUS),
                };
                let value: Value = answer
                    .as_deref()
                    .ok()
                    .and_then(|text| serde_json::from_str(text.trim()).ok())
                    .unwrap_or(Value::Null);
                if value["loggedIn"] == true {
                    said = answer.unwrap_or_default();
                    ("ok", value["loginExpiresAt"].clone())
                } else if value["loggedIn"] != false {
                    // No word from Claude Code (Docker is down or slow): that says nothing about the login.
                    if let Err(e) = answer {
                        warn!("auth", "claude: no answer about the login: {e}");
                    }
                    ("unknown", Value::Null)
                } else if login.is_some() {
                    // Claude Code gave up a login it had: it ended or was revoked.
                    return json!({"id":harness, "state":"login", "reason":"expired", "canLogin":can_login});
                } else {
                    ("login", Value::Null)
                }
            }
            "codex" => match check("codex", &["login", "status"]) {
                Ok(text) if !text.to_lowercase().contains("not logged in") => ("ok", Value::Null),
                answer => (signed_out(answer), Value::Null),
            },
            "cursor" => match check("cursor-agent", &["status"]) {
                Ok(text) if !text.to_lowercase().contains("not logged in") => {
                    said = text;
                    ("ok", Value::Null)
                }
                answer => (signed_out(answer), Value::Null),
            },
            "antigravity" => match check("agy", &["models"]) {
                Ok(_) => ("ok", Value::Null),
                Err(error) => match google_verify(&error) {
                    // Signed in, but Google holds the account back until it is verified there:
                    // a new sign-in changes nothing, so say what does.
                    Some(url) => {
                        let mut entry = json!({"id":harness, "state":"login", "reason":"verify", "canLogin":can_login});
                        if let Some(url) = url {
                            entry["verifyUrl"] = json!(url);
                        }
                        if let Some(account) =
                            account_details(&self.auth_home(harness), harness, "")
                        {
                            entry["account"] = account;
                        }
                        return entry;
                    }
                    None => (signed_out(Err(error)), Value::Null),
                },
            },
            _ => {
                let signed_in = home.is_some()
                    || self
                        .service_home()
                        .is_some_and(|home| Self::has_auth(&home, harness));
                (if signed_in { "ok" } else { "unknown" }, Value::Null)
            }
        };
        // A run that failed on its sign-in marks the program: it says "expired" only while the
        // program itself still claims to be signed in. Never signed in stays plain "login".
        if matches!(state, "ok" | "unknown") && self.failed_logins().contains_key(harness) {
            return json!({"id":harness, "state":"login", "reason":"expired", "canLogin":can_login});
        }
        let mut entry =
            json!({"id":harness, "state":state, "expiresAt":detail, "canLogin":can_login});
        if state == "unknown" && login_command(harness).is_some() {
            entry["reason"] = json!("no_answer");
        }
        if state == "ok"
            && let Some(account) = account_details(&self.auth_home(harness), harness, &said)
        {
            entry["account"] = account;
        }
        entry
    }

    pub fn harnesses_auth(&self) -> Value {
        self.wait_for_programs();
        let check = self.known_auth().start();
        let list: Vec<Value> = std::thread::scope(|scope| {
            let handles: Vec<_> = ["claude", "codex", "cursor", "antigravity"]
                .into_iter()
                .chain(self.harness_list())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(|harness| scope.spawn(move || self.harness_auth(harness)))
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let auth = json!({"harnesses":list});
        self.known_auth()
            .store(check, crate::db::now(), auth.clone());
        auth
    }

    /// Tests: what the last sign-in check said.
    #[cfg(test)]
    pub(crate) fn test_know_auth(&self, auth: Value) {
        self.known_auth().answer = Some((0, auth));
    }

    fn known_auth(&self) -> std::sync::MutexGuard<'_, KnownAuth> {
        self.auth_known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The last answer of [`Self::harnesses_auth`] at once, without running a check:
    /// `{harnesses, cached:true, checkedAt}`, or `{harnesses:[], cached:false}` before the first
    /// check. The settings page shows it while the live check runs, so it is never seconds empty.
    pub fn harnesses_auth_known(&self) -> Value {
        let known = self.known_auth().answer.clone();
        match known {
            Some((at, mut auth)) => {
                auth["cached"] = json!(true);
                auth["checkedAt"] = json!(at);
                auth
            }
            None => json!({"harnesses":[], "cached":false}),
        }
    }

    /// Adds `installing` to every missing program that is being loaded right now, whoever started it, and
    /// `progress` (0 to 1) once its download has begun. Live, also on a cached answer.
    pub fn add_install_state(&self, auth: &mut Value) {
        let running = self
            .login_state("install")
            .ok()
            .filter(|session| session["status"] == "running");
        // The first setup of a server builds the image with all programs in it.
        let setup = self.pc.uses_containers()
            && self
                .background_setup()
                .is_some_and(|setup| setup["state"] == "running");
        if running.is_none() && !setup {
            return;
        }
        let there = self.harness_list();
        let done = running.and_then(|session| session["progress"].as_f64());
        for entry in auth["harnesses"].as_array_mut().into_iter().flatten() {
            let id = entry["id"].as_str().unwrap_or("");
            if entry["state"] != "missing" || there.contains(&id) {
                continue;
            }
            let progress = if self.pc.has_own_programs() {
                // One after the other, each with an equal part of the whole (`load_programs`).
                let all = Program::HARNESSES;
                let Some(at) = all.iter().position(|program| program.name() == id) else {
                    continue;
                };
                let part = done.map(|done| done * all.len() as f64 - at as f64);
                // The next one loads already: this one failed.
                if part.is_some_and(|part| part > 1.0) {
                    continue;
                }
                part
            } else {
                done
            };
            entry["installing"] = json!(true);
            if let Some(progress) = progress.filter(|progress| *progress > 0.0) {
                entry["progress"] = json!(progress);
            }
        }
    }

    /// Starts the program's login. Returns the session id; poll with `login_state`.
    pub fn start_login(self: &Arc<Self>, harness: &str) -> Result<Value, String> {
        let (bin, mut args, env) = login_command(harness)
            .ok_or_else(|| format!("{} meldest du im Terminal an.", display_name(harness)))?;
        self.wait_for_programs();
        let prints_token = self.prints_token(harness);
        if prints_token {
            args = &["setup-token"];
        }
        if !self.harness_list().contains(&harness) {
            return Err(format!(
                "{} ist noch nicht installiert.",
                display_name(harness)
            ));
        }
        if self.pc.is_ssh() {
            return Err("Auf einem eigenen Rechner meldest du dich dort im Terminal an.".into());
        }
        let home = self.auth_home(harness);
        std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
        let before = login_file(&home, harness);
        let claude_login = match harness {
            // `setup-token` saves nothing: that program gets no way to the login.
            "claude" if !prints_token => Some(self.make_claude_login_dir()?),
            _ => None,
        };
        let id = crate::short_id();
        let container = format!("orbitbot-login-{id}");
        let mut command =
            self.pc
                .interactive(bin, args, &home, env, claude_login.as_deref(), &container)?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!("Die Anmeldung hat nicht geklappt ({e}). Versuch es gleich nochmal.")
            })?;
        let stop = if self.pc.uses_containers() {
            Stop::Container(container)
        } else {
            Stop::Pid(child.id())
        };
        let mut sessions = self.logins.lock();
        sessions.retain(|_, session| session.status == "running");
        // A new login replaces an open one of the same program (e.g. a closed dialog).
        let old: Vec<Stop> = sessions
            .values_mut()
            .filter(|session| session.harness == harness)
            .filter_map(|session| {
                session.status = "failed";
                session.error = Some(REPLACED.into());
                session.stdin = None;
                session.screen = None;
                session.stop.take()
            })
            .collect();
        sessions.insert(
            id.clone(),
            Session {
                harness: harness.into(),
                status: "running",
                stdin: child.stdin.take(),
                stop: Some(stop),
                screen: prints_token.then(Screen::default),
                ..Default::default()
            },
        );
        drop(sessions);
        old.iter().for_each(Stop::run);
        // Nobody finished the sign-in: end it so no login container stays behind.
        let app = self.clone();
        let session_id = id.clone();
        std::thread::spawn(move || {
            std::thread::sleep(LOGIN_TIMEOUT);
            app.end_login(&session_id, EXPIRED);
        });
        let mut readers = Vec::new();
        for pipe in [
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let logins = self.logins.clone();
            let id = id.clone();
            readers.push(std::thread::spawn(move || {
                let mut pipe = pipe;
                let mut buffer = [0u8; 2048];
                // Bytes of a character or escape sequence cut off by the read size.
                let mut pending = Vec::new();
                while let Ok(read) = pipe.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    pending.extend_from_slice(&buffer[..read]);
                    let cut = complete_prefix(&pending);
                    let raw = String::from_utf8_lossy(&pending[..cut]).into_owned();
                    pending.drain(..cut);
                    if prints_token {
                        let refused = logins.lock().get_mut(&id).and_then(|s| s.follow(&raw));
                        if let Some(stop) = refused {
                            stop.run();
                        }
                        continue;
                    }
                    let text = plain(&raw);
                    if let Some(session) = logins.lock().get_mut(&id) {
                        session.output.push_str(&text);
                        if session.url.is_none() {
                            // Only whole words: a link may still continue in the next read.
                            let end = session.output.rfind(char::is_whitespace).unwrap_or(0);
                            session.url = first_url(&session.output[..end]);
                        }
                        // Antigravity first asks how to sign in: pick "Google OAuth".
                        if session.harness == "antigravity"
                            && !session.entered
                            && session.output.contains("Select login method")
                        {
                            session.entered = true;
                            if let Some(stdin) = session.stdin.as_mut() {
                                let _ = stdin.write_all(b"\r").and_then(|()| stdin.flush());
                            }
                        }
                        if session.output.len() > 20_000 {
                            let cut = session.output.len() - 20_000;
                            let cut = (cut..session.output.len())
                                .find(|i| session.output.is_char_boundary(*i))
                                .unwrap_or(cut);
                            session.output.drain(..cut);
                        }
                    }
                }
            }));
        }
        let app = self.clone();
        let session_id = id.clone();
        let harness = harness.to_string();
        // The sign-in ends on a thread of its own, and a greeting that waited for it starts a run
        // there (`after_login`): that needs the server's runtime.
        let runtime = tokio::runtime::Handle::try_current().ok();
        if harness == "antigravity" {
            // Antigravity stays open after signing in: finish once its credentials are new. Those
            // of an earlier sign-in are still in the login home.
            let app = self.clone();
            let session_id = id.clone();
            let harness = harness.clone();
            let before = before.clone();
            let runtime = runtime.clone();
            std::thread::spawn(move || {
                let _runtime = runtime.as_ref().map(|runtime| runtime.enter());
                let mut seen = 0;
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    let running = app
                        .logins
                        .lock()
                        .get(&session_id)
                        .is_some_and(|s| s.status == "running");
                    if !running {
                        break;
                    }
                    seen = if signed_in_since(&before, &app.auth_home(&harness), &harness) {
                        seen + 1
                    } else {
                        0
                    };
                    if seen >= 2 {
                        let error = app.finish_login(&harness, &session_id).err();
                        if error.is_none() {
                            app.after_login(&harness);
                        }
                        let stop = app.logins.lock().get_mut(&session_id).and_then(|session| {
                            session.status = if error.is_none() { "done" } else { "failed" };
                            session.error = error;
                            session.stdin = None;
                            session.stop.take()
                        });
                        if let Some(stop) = stop {
                            stop.run();
                        }
                        break;
                    }
                }
            });
        }
        std::thread::spawn(move || {
            let _runtime = runtime.as_ref().map(|runtime| runtime.enter());
            let status = child.wait();
            // The pipes close with the program: read them to the end.
            readers.into_iter().for_each(|reader| {
                let _ = reader.join();
            });
            let finished = app
                .logins
                .lock()
                .get(&session_id)
                .is_none_or(|s| s.status != "running");
            if finished {
                return;
            }
            // Antigravity also ends well when it was closed without signing in.
            let ok = status.as_ref().is_ok_and(|s| s.success())
                && (harness != "antigravity"
                    || signed_in_since(&before, &app.auth_home(&harness), &harness));
            let error = if ok {
                let error = app.finish_login(&harness, &session_id).err();
                if error.is_none() {
                    app.after_login(&harness);
                }
                error
            } else {
                // `claude auth login` ends with a refused code instead of asking again.
                let sessions = app.logins.lock();
                let said = sessions.get(&session_id).map_or("", |s| &s.output);
                Some(why_not_finished(said).into())
            };
            if let Some(session) = app.logins.lock().get_mut(&session_id) {
                if session.status == "running" {
                    session.status = if error.is_none() { "done" } else { "failed" };
                    session.error = error;
                }
                session.stdin = None;
                session.stop = None;
                session.screen = None;
            }
        });
        Ok(json!({"id":id}))
    }

    /// Signs the program out: ends an open login and deletes its credentials everywhere the
    /// login put them (login home, every Orbi of the program, the service account). Claude Code
    /// ends its own login, which also tells Anthropic; what it leaves behind is deleted. The token of a
    /// Mac stays valid there until the user ends it: `revokeUrl` says where.
    pub fn logout(&self, harness: &str) -> Result<Value, String> {
        if crate::adapters::get(harness).is_none() {
            return Err("Unbekanntes Programm.".into());
        }
        self.forget_reviewer_model();
        let open: Vec<String> = self
            .logins
            .lock()
            .iter()
            .filter(|(_, s)| s.harness == harness && s.status == "running")
            .map(|(id, _)| id.clone())
            .collect();
        open.iter().for_each(|id| self.cancel_login(id));
        let _guard = AUTH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        self.set_signed_out(harness, true);
        let revoke = self.prints_token(harness) && self.claude_login().is_some();
        let claude = match harness {
            "claude" => self.end_claude_login(),
            _ => Ok(()),
        };
        let mut homes: Vec<PathBuf> = self
            .db
            .bots()
            .into_iter()
            .map(|bot| self.cfg.data_dir.join("bots").join(bot.id).join("home"))
            .collect();
        homes.push(self.auth_home(harness));
        homes.extend(self.service_home());
        // Every Orbi, also one that has used the program before. Every home is tried: one that fails must not leave the others signed in.
        let failed: Vec<String> = homes
            .iter()
            .filter_map(|home| crate::sandbox::remove_auth(home, auth_files(harness)).err())
            .chain(claude.err())
            .collect();
        // A check that ran while the files were still there must not bring the old answer back.
        self.known_auth().forget();
        if !failed.is_empty() {
            return Err(failed.join("; "));
        }
        self.clear_auth_failed(harness);
        Ok(match revoke {
            true => json!({"ok":true, "revokeUrl":CLAUDE_REVOKE_URL}),
            false => json!({"ok":true}),
        })
    }

    /// Lets Claude Code sign out, then removes what is left of its login and a token of an older version.
    fn end_claude_login(&self) -> Result<(), String> {
        let _turn = CLAUDE_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let file = match self.claude_login() {
            // Claude Code would look for more in the keychain. It only deletes the file, too.
            Some(login) if self.prints_token("claude") => {
                crate::sandbox::remove_auth(&login, &[CLAUDE_LOGIN_FILE])
            }
            Some(login) => {
                let home = self.auth_home("claude");
                if let Err(e) = self.pc.claude_keeper(&["auth", "logout"], &home, &login) {
                    warn!("auth", "claude: sign-out: {e}");
                }
                crate::sandbox::remove_auth(&login, &[CLAUDE_LOGIN_FILE])
            }
            None => Ok(()),
        };
        file.and(self.delete_claude_token())
    }

    /// The login home (`DATA_DIR/auth/<program>/home`) is the one source of a program's login:
    /// before and after every run, every older copy (Orbis, the service account) gets it, so a
    /// new or long idle Orbi starts with the current login. A copy newer than the source is never
    /// overwritten (its Orbi renewed it). Copies are never taken back from Orbi homes: an Orbi
    /// writes its home freely, so nothing there proves which account a file belongs to.
    /// Claude Code has no copies: it only looks after its own login (`check_claude_login`).
    pub fn sync_auth(&self, harness: &str) {
        if self.pc.is_ssh() {
            return;
        }
        if self.pc.has_own_programs()
            && let Err(e) = self.store_mac_key(harness)
        {
            warn!("auth", "{harness}: API key file: {e}");
        }
        if harness == "claude" {
            return self.check_claude_login(CLAUDE_CHECK_AGE);
        }
        self.renew_login(harness);
        let Some(file) = auth_files(harness).first() else {
            return;
        };
        let _guard = AUTH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if self.pc.has_own_programs() && self.spread_codex_key(harness) {
            return;
        }
        // After a sign-out a still running Orbi may write a renewed login: never spread anything.
        if self.signed_out(harness) {
            return;
        }
        let Ok((newest, bytes)) = crate::sandbox::read_auth(&self.auth_home(harness), file) else {
            return;
        };
        let targets = self.login_copies(harness);
        let mut copied = 0;
        // An Orbi without a home yet gets the login with its first run.
        for home in targets.into_iter().filter(|home| home.is_dir()) {
            match crate::sandbox::read_auth(&home, file) {
                Ok((_, copy)) if copy == bytes => continue,
                Ok((at, _)) if at > newest => continue,
                _ => {}
            }
            match crate::sandbox::write_auth(&home, file, &bytes) {
                Ok(()) => copied += 1,
                Err(e) => warn!(
                    "auth",
                    "{harness}: login copy to {} failed: {e}",
                    home.display()
                ),
            }
        }
        if copied > 0 {
            info!("auth", "{harness}: current login copied to {copied} homes");
        }
    }

    /// On a Mac: with an API key every Orbi of Codex gets it in place of the login (true). Without one, what
    /// an earlier key left in their homes goes, so the login can take its place again.
    fn spread_codex_key(&self, harness: &str) -> bool {
        if harness != "codex" {
            return false;
        }
        let file = auth_files("codex")[0];
        let key = self.mac_key("codex").map(|key| codex_key_login(&key));
        let using = self.login_copies("codex");
        // Every Orbi: one that has changed its program must not keep the key.
        for bot in self.db.bots() {
            let home = self.cfg.data_dir.join("bots").join(bot.id).join("home");
            let key = key.as_ref().filter(|_| using.contains(&home));
            let now = crate::sandbox::read_auth(&home, file).ok().map(|(_, b)| b);
            let done = match key {
                Some(key) if now.as_ref() != Some(key) => {
                    crate::sandbox::write_auth(&home, file, key).map_err(|e| e.to_string())
                }
                None if now.is_some_and(|now| is_codex_key_login(&now)) => {
                    crate::sandbox::remove_auth(&home, &[file])
                }
                _ => Ok(()),
            };
            if let Err(e) = done {
                warn!("auth", "codex: API key in {}: {e}", home.display());
            }
        }
        key.is_some()
    }

    /// Renews the login home of Codex when it is due (`crate::refresh`, ADR 17),
    /// only while no Orbi of the program runs and no sign-in is open. A run that starts
    /// meanwhile waits for the renewal, so it gets the new login. Failures back off; a refused
    /// login waits for a new sign-in.
    pub fn renew_login(&self, harness: &str) {
        use crate::refresh;
        use sha1::Digest;
        static RENEW: Mutex<()> = Mutex::new(());
        let hash = |bytes: &[u8]| crate::hex(&sha1::Sha1::digest(bytes));
        if !refresh::renews(harness) || self.pc.is_ssh() || self.signed_out(harness) {
            return;
        }
        let _renewing = RENEW.lock().unwrap_or_else(|e| e.into_inner());
        if self.signing_in(harness) {
            return;
        }
        let now = crate::db::now();
        let next_key = format!("auth_renew_next:{harness}");
        if self
            .db
            .meta(&next_key)
            .and_then(|v| v.parse::<i64>().ok())
            .is_some_and(|next| now < next)
        {
            return;
        }
        let Some(file) = auth_files(harness).first() else {
            return;
        };
        let home = self.auth_home(harness);
        let Ok((login_at, login)) = crate::sandbox::read_auth(&home, file) else {
            return;
        };
        // A login the provider refused stays refused until a new sign-in changes the file.
        let dead_key = format!("auth_renew_dead:{harness}");
        if self.db.meta(&dead_key).as_deref() == Some(hash(&login).as_str()) {
            return;
        }
        if !refresh::due(harness, &login, now) {
            return;
        }
        let bots: Vec<_> = self.db.bots_using(harness).into_iter().collect();
        if bots.iter().any(|bot| self.is_running(&bot.id)) {
            return;
        }
        let backoff = |ms: i64| {
            self.db
                .set_meta(&next_key, &(crate::db::now() + ms).to_string())
                .report("remember the next login renewal");
        };
        // The account this login must keep, from the server-written file.
        let Some(expected) = refresh::login_account(harness, &login) else {
            warn!(
                "auth",
                "{harness}: the login's account is unknown; not renewed"
            );
            backoff(30 * 60_000);
            return;
        };
        // Tokens an Orbi renewed itself (newer copies with another token), newest first, never
        // one the server already used up (offering a used token can revoke the whole grant).
        let retired_key = format!("auth_retired:{harness}");
        let mut retired: Vec<String> = self
            .db
            .meta(&retired_key)
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        let own = refresh::refresh_token(harness, &login);
        let mut offered: Vec<(std::time::SystemTime, String)> = bots
            .iter()
            .map(|bot| self.cfg.data_dir.join("bots").join(&bot.id).join("home"))
            .filter_map(|orbi| crate::sandbox::read_auth(&orbi, file).ok())
            .filter(|(at, _)| *at > login_at)
            .filter_map(|(at, bytes)| {
                refresh::refresh_token(harness, &bytes)
                    .filter(|token| Some(token) != own.as_ref())
                    .filter(|token| !retired.contains(&hash(token.as_bytes())))
                    .map(|token| (at, token))
            })
            .collect();
        offered.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        offered.dedup_by(|a, b| a.1 == b.1);
        let candidates: Vec<String> = offered.into_iter().take(2).map(|(_, t)| t).collect();
        let out = refresh::renew(
            harness,
            &login,
            &expected,
            &candidates,
            now,
            refresh::call,
            refresh::account,
        );
        retired.extend(out.used.iter().map(|token| hash(token.as_bytes())));
        if out.login.is_some() {
            retired.extend(own.iter().map(|token| hash(token.as_bytes())));
        }
        let keep = retired.len().saturating_sub(50);
        self.db
            .set_meta(&retired_key, &json!(retired[keep..]).to_string())
            .report("remember used refresh tokens");
        let Some(bytes) = out.login else {
            if out.own_rejected && !out.transient {
                self.db
                    .set_meta(&dead_key, &hash(&login))
                    .report("remember a refused login");
                self.login_renewal_said(harness, false);
            }
            backoff(5 * 60_000);
            return;
        };
        // The rotated token exists only in this answer now: store it before anything else, unless
        // a sign-out or a new sign-in replaced the login meanwhile.
        let _guard = AUTH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let unchanged = crate::sandbox::read_auth(&home, file).is_ok_and(|(_, now)| now == login);
        if self.signed_out(harness) || !unchanged {
            warn!(
                "auth",
                "{harness}: the login changed during the renewal; renewal dropped"
            );
            return;
        }
        let mut stored = Err(std::io::Error::other("not written"));
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            stored = crate::sandbox::write_auth(&home, file, &bytes);
            if stored.is_ok() {
                break;
            }
        }
        match stored {
            Ok(()) => {
                info!("auth", "{harness}: login renewed by the server");
                backoff(60_000);
                self.login_renewal_said(harness, true);
            }
            Err(e) => {
                error!("auth", "{harness}: could not store the renewed login: {e}");
                backoff(5 * 60_000);
            }
        }
    }

    /// What a renewal says about the program. With an API key the program does not run on the login:
    /// then the mark belongs to the key, and only a run or a new key changes it.
    fn login_renewal_said(&self, harness: &str, works: bool) {
        if self.has_own_key(harness) {
            return;
        }
        if works {
            self.clear_auth_failed(harness);
        } else {
            self.mark_auth_failed(harness);
        }
    }

    fn signed_out(&self, harness: &str) -> bool {
        self.db
            .meta(&format!("auth_signed_out:{harness}"))
            .is_some_and(|v| v == "1")
    }

    fn set_signed_out(&self, harness: &str, out: bool) {
        // The known answer says the opposite now: nothing is known until a check that starts
        // after this write.
        self.change_sign_in(|| {
            self.db
                .set_meta(
                    &format!("auth_signed_out:{harness}"),
                    if out { "1" } else { "0" },
                )
                .report("remember a sign-out");
        });
    }

    /// Copies fresh credentials to every Orbi of the program and to the service account. Claude
    /// Code's stay where it put them.
    fn finish_login(&self, harness: &str, session_id: &str) -> Result<(), String> {
        let source = self.auth_home(harness);
        let claude = harness == "claude";
        let token = match self.prints_token(harness) {
            true => self
                .logins
                .lock()
                .get(session_id)
                .and_then(|session| session.screen.as_ref()?.token()),
            false => None,
        };
        let signed_in = match claude {
            true if self.prints_token(harness) => token.is_some(),
            true => self.claude_login().is_some(),
            false => Self::has_auth(&source, harness),
        };
        if !signed_in {
            return Err(NO_CREDENTIALS.into());
        }
        let _guard = AUTH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // A sign-out (or cancel) that came first ends this sign-in: spread nothing.
        let still_open = self
            .logins
            .lock()
            .get(session_id)
            .is_some_and(|session| session.status == "running");
        if !still_open {
            return Err("Die Anmeldung wurde abgebrochen.".into());
        }
        if let Some(token) = &token {
            self.store_claude_token(token)?;
        }
        if claude {
            // The newest choice counts: a key or token stored before would still win over the account.
            self.delete_program_key(harness)?;
            self.remove_claude_copies();
        }
        let targets = self.login_copies(harness);
        // Written without following any link an Orbi placed in its home (`write_auth`).
        for file in auth_files(harness).iter().filter(|_| !claude) {
            let Ok((_, bytes)) = crate::sandbox::read_auth(&source, file) else {
                continue;
            };
            // An Orbi without a home yet gets the login with its first run (`sync_auth`).
            for target in targets.iter().filter(|t| t.is_dir()) {
                // The login home counts; one broken copy must not keep the others signed out.
                if let Err(e) = crate::sandbox::write_auth(target, file, &bytes) {
                    warn!("auth", "{}: {e}", target.join(file).display());
                }
            }
        }
        self.set_signed_out(harness, false);
        // Forgets the known answer again once the failure is gone (`clear_auth_failed`).
        self.clear_auth_failed(harness);
        // A new sign-in may be renewed at once.
        self.db
            .set_meta(&format!("auth_renew_next:{harness}"), "0")
            .report("reset the login renewal");
        Ok(())
    }

    pub fn login_state(&self, id: &str) -> Result<Value, String> {
        let sessions = self.logins.lock();
        let session = sessions
            .get(id)
            .ok_or_else(|| "Diese Anmeldung gibt es nicht mehr.".to_string())?;
        let output = &session.output;
        // A link that is still being drawn on a screen is not whole (`follow`).
        let url = session.url.clone().or_else(|| match session.screen {
            Some(_) => None,
            None => first_url(output),
        });
        let code = matches!(session.harness.as_str(), "codex" | "cursor")
            .then(|| device_code(output))
            .flatten();
        let lower = output.to_lowercase();
        let asks_for_code = match session.harness.as_str() {
            "claude" => lower.contains("paste code"),
            "antigravity" => lower.contains("paste it below"),
            _ => false,
        };
        let tail: String = output
            .lines()
            .rev()
            .filter(|line| !line.trim().is_empty())
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let progress = match session.status {
            "done" => Some(1.0),
            _ => session.progress.or_else(|| build_progress(output)),
        };
        Ok(json!({
            "id":id, "harness":session.harness, "status":session.status, "progress":progress,
            "url":url, "code":code, "needsCode":asks_for_code && session.status == "running",
            "error":session.error, "tail":tail
        }))
    }

    /// Types the code and presses Enter. As two steps: Claude Code takes a longer text that arrives together
    /// with its Enter as one paste and then waits for ever (measured with 2.1.352). So Enter only follows
    /// once the program has drawn the code. Blocking.
    pub fn login_input(&self, id: &str, text: &str) -> Result<Value, String> {
        let line = text.trim();
        if line.is_empty() || line.len() > 4096 || line.contains(char::is_control) {
            return Err("Der Code ist ungültig.".into());
        }
        let before = self.type_into_login(id, line)?;
        let start = std::time::Instant::now();
        loop {
            std::thread::sleep(ENTER_PAUSE);
            let drawn = self
                .logins
                .lock()
                .get(id)
                .is_none_or(|session| session.output != before);
            if drawn || start.elapsed() >= ECHO_LIMIT {
                break;
            }
        }
        self.type_into_login(id, "\r")?;
        Ok(json!({"ok":true}))
    }

    /// Sends `text` to a running sign-in and returns what it had drawn until then.
    fn type_into_login(&self, id: &str, text: &str) -> Result<String, String> {
        let mut sessions = self.logins.lock();
        let session = sessions
            .get_mut(id)
            .filter(|session| session.status == "running")
            .ok_or_else(|| "Diese Anmeldung läuft nicht mehr.".to_string())?;
        let stdin = session
            .stdin
            .as_mut()
            .ok_or_else(|| "Diese Anmeldung nimmt keine Eingabe an.".to_string())?;
        stdin
            .write_all(text.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|e| e.to_string())?;
        Ok(session.output.clone())
    }

    pub fn cancel_login(&self, id: &str) {
        self.end_login(id, "Abgebrochen.");
    }

    fn end_login(&self, id: &str, reason: &str) {
        let stop = self.logins.lock().get_mut(id).and_then(|session| {
            session.stdin = None;
            session.screen = None;
            if session.status == "running" {
                session.status = "failed";
                session.error = Some(reason.into());
            }
            session.stop.take()
        });
        if let Some(stop) = stop {
            stop.run();
        }
    }

    /// Installs or updates every program: Docker rebuilds the Orbi image (all programs, latest
    /// versions); straight on a Mac the server loads its own copies; a local computer installs the missing
    /// ones. Poll with `login_state("install")`.
    pub fn install_harnesses(self: &Arc<Self>) -> Result<Value, String> {
        if self.pc.is_ssh() {
            return Err("Auf einem eigenen Rechner installierst du die Programme dort.".into());
        }
        if self.setup_builds() {
            return Err(SETUP_BUILDS.into());
        }
        let mut sessions = self.logins.lock();
        if sessions
            .get("install")
            .is_some_and(|s| s.status == "running")
        {
            return Ok(json!({"id":"install"}));
        }
        if self.pc.has_own_programs() {
            sessions.insert(
                "install".into(),
                Session {
                    harness: "install".into(),
                    status: "running",
                    progress: Some(0.0),
                    ..Default::default()
                },
            );
            let programs = self.own_programs();
            let app = self.clone();
            std::thread::spawn(move || app.load_programs(&programs));
            return Ok(json!({"id":"install"}));
        }
        if self.pc.uses_containers() {
            sessions.insert(
                "install".into(),
                Session {
                    harness: "install".into(),
                    status: "running",
                    ..Default::default()
                },
            );
            drop(sessions);
            let app = self.clone();
            // Removing computers may start waiting turns, which needs the runtime.
            let runtime = tokio::runtime::Handle::try_current().ok();
            std::thread::spawn(move || {
                let _runtime = runtime.as_ref().map(|r| r.enter());
                if let Err(error) = app.build_sandbox_image()
                    && let Some(session) = app.logins.lock().get_mut("install")
                {
                    session.status = "failed";
                    session.error = Some(error);
                    app.send(json!({"type":"resync"}));
                }
            });
            return Ok(json!({"id":"install"}));
        }
        let mut script = String::from("set -e");
        for (harness, line) in [
            ("claude", "npm install --global @anthropic-ai/claude-code"),
            ("codex", "npm install --global @openai/codex"),
            ("cursor", "curl -fsSL https://cursor.com/install | bash"),
            (
                "antigravity",
                "curl -fsSL https://antigravity.google/cli/install.sh | bash",
            ),
        ] {
            if !self.harness_list().contains(&harness) {
                script.push_str("; ");
                script.push_str(line);
            }
        }
        let mut command = std::process::Command::new("sh");
        command.args(["-c", &script]);
        self.run_job(
            "install",
            command,
            |app, ok| {
                app.refresh_harnesses();
                (!ok).then(|| INSTALL_FAILED.into())
            },
            &mut sessions,
        )
    }

    /// Builds the Orbi image under another name; it takes the name in use once it is built and
    /// starts (`Sandbox::promote`). With too little room the build waits.
    fn build_sandbox_image(self: &Arc<Self>) -> Result<(), String> {
        // Containers of older images keep those; the resting ones go now.
        self.drop_old_computers();
        let sandbox = &self.pc.sandbox;
        let need = sandbox.build_need();
        if let Err(short) = sandbox.make_room(need) {
            warn!(
                "image",
                "Update postponed: {} MB free, {} MB needed",
                short.free / 1_000_000,
                short.need / 1_000_000
            );
            return Err(self.postpone_update(Some(short.free), short.need));
        }
        let command = {
            let context = self.cfg.data_dir.join("sandbox-build");
            let _ = std::fs::remove_dir_all(&context);
            std::fs::create_dir_all(&context).map_err(|e| e.to_string())?;
            for (file, contents) in SANDBOX_FILES {
                std::fs::write(context.join(file), contents).map_err(|e| e.to_string())?;
            }
            let botctl = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .with_file_name("botctl");
            std::fs::copy(&botctl, context.join("botctl")).map_err(|e| format!("botctl: {e}"))?;
            let mut c = std::process::Command::new(&sandbox.program);
            c.args(["build", "--pull", "--progress", "plain", "--build-arg"])
                .arg(format!(
                    "PROGRAM_REFRESH={}",
                    chrono::Utc::now().date_naive()
                ))
                .arg("--tag")
                .arg(crate::image::tagged(&sandbox.image, "next"))
                .arg(&context);
            c
        };
        let mut sessions = self.logins.lock();
        self.run_job(
            "install",
            command,
            |app, ok| app.finish_sandbox_image(ok),
            &mut sessions,
        )
        .map(|_| ())
    }

    /// The end of a build: the new image comes into use, or the old one stays. The answer is the
    /// error to show.
    fn finish_sandbox_image(self: &Arc<Self>, built: bool) -> Option<String> {
        let sandbox = &self.pc.sandbox;
        let next = crate::image::tagged(&sandbox.image, "next");
        let problem = if built {
            sandbox.promote(&next).err()
        } else {
            sandbox.discard(&next);
            let output = self
                .logins
                .lock()
                .get("install")
                .map(|session| session.output.clone())
                .unwrap_or_default();
            Some(output)
        };
        if problem.is_none() {
            self.drop_stopped_computers();
        }
        sandbox.after_build(problem.is_none());
        let Some(problem) = problem else {
            sandbox.keep_reserve();
            // A wait the installer noted before this build must not come back after it.
            self.note_installer_wait();
            self.db
                .set_meta(UPDATE_WAITS, "")
                .report("forget the waiting update");
            self.refresh_harnesses();
            return None;
        };
        if crate::image::says_disk_full(&problem) {
            let free = sandbox.free_for_images();
            // More than estimated: it did not fit although there was that much.
            let need = sandbox.build_need().max(free.unwrap_or(0) + 1_000_000_000);
            return Some(self.postpone_update(free, need));
        }
        warn!(
            "image",
            "The new sandbox image was not taken into use: {}",
            crate::adapters::short(&problem)
        );
        Some(INSTALL_FAILED.into())
    }

    /// Remembers that the update waits for room, for the settings, and says it in words. `free` is
    /// left out when it cannot be measured: no number is better than a wrong one.
    fn postpone_update(&self, free: Option<u64>, need: u64) -> String {
        // An earlier run of the installer that worked is over: it must not end this wait.
        self.note_installer_wait();
        let free = free.map(|free| free / 1_000_000_000);
        let need = need.div_ceil(1_000_000_000);
        self.db
            .set_meta(
                UPDATE_WAITS,
                &json!({"freeGb":free,"needGb":need}).to_string(),
            )
            .report("remember the waiting update");
        self.send(json!({"type":"resync"}));
        let german = free.map_or(String::new(), |free| format!("{free} GB frei, "));
        let english = free.map_or(String::new(), |free| format!("{free} GB free, "));
        self.tr(
            &format!("Für das Update ist nicht genug Platz: {german}gebraucht werden {need} GB. Deine Orbis arbeiten mit den bisherigen Programmen weiter."),
            &format!("There is not enough room for the update: {english}{need} GB needed. Your Orbis go on with the programs they have."),
        )
        .to_string()
    }

    /// `{freeGb, needGb}` while the update of the programs waits for room.
    pub fn update_waits(&self) -> Option<Value> {
        self.note_installer_wait();
        serde_json::from_str(&self.db.meta(UPDATE_WAITS)?).ok()
    }

    /// `install-server.sh` found no room for the new image and only wrote it into `setup.json`.
    /// Taken over once per run of it, so that a later build of the server still ends the wait. A run that worked
    /// built the image and ends the wait, too, also when only speech input is missing (`speech_failed` there);
    /// any other error may have kept the old image.
    fn note_installer_wait(&self) {
        const SEEN: &str = "installer_wait_seen";
        let Some(progress) = self.background_setup() else {
            return;
        };
        let at = progress["updatedAt"].to_string();
        if self.db.meta(SEEN).as_deref() == Some(at.as_str()) {
            return;
        }
        let waits = &progress["imageWaits"];
        let worked = progress["state"] == "done"
            && progress["updatedAt"].is_number()
            && (progress["error"] == "" || progress["text"] == "Spracheingabe einrichten");
        let waits = if waits.is_object() {
            waits.to_string()
        } else if worked {
            String::new()
        } else {
            return;
        };
        self.db
            .set_meta(UPDATE_WAITS, &waits)
            .and_then(|()| self.db.set_meta(SEEN, &at))
            .report("remember how the installer left the update");
    }

    /// OrbitBot's own copies of the programs, straight on a Mac.
    pub(crate) fn own_programs(&self) -> Programs {
        Programs::new(self.pc.mac.programs.clone())
    }

    /// Loads the newest version of every program for the session `install`. One that fails does not keep the
    /// others, and the version in use stays. Blocking.
    fn load_programs(&self, programs: &Programs) {
        let english = self.tr("de", "en") == "en";
        let mut error = None;
        let count = Program::HARNESSES.len() as f64;
        for (done, program) in Program::HARNESSES.into_iter().enumerate() {
            let progress = |percent: u8| {
                if let Some(session) = self.logins.lock().get_mut("install") {
                    session.progress = Some((done as f64 + f64::from(percent) / 100.0) / count);
                }
            };
            let before = programs.installed(program);
            let result = match before {
                Some(_) => programs.update(program, &progress),
                None => programs.install(program, &progress),
            };
            match result {
                Ok(now) if Some(&now) != before.as_ref() => {
                    info!("auth", "{} {} installed", program.name(), now.version);
                    // Usable at once, also while the next one still loads.
                    self.refresh_harnesses();
                    self.send(json!({"type":"resync"}));
                }
                Ok(_) => {}
                Err(failure) => {
                    warn!(
                        "auth",
                        "{}: install: {:?}: {}",
                        program.name(),
                        failure.kind,
                        failure.detail
                    );
                    error.get_or_insert(failure.shown(program, english));
                }
            }
            progress(100);
        }
        self.refresh_harnesses();
        if let Some(session) = self.logins.lock().get_mut("install") {
            session.status = if error.is_none() { "done" } else { "failed" };
            session.error = error;
        }
        self.send(json!({"type":"resync"}));
    }

    /// Straight on a Mac: loads the driver of the Orbis' browser when Google Chrome is there and the
    /// driver is missing or of another version. A failure is only logged; the next try comes with the clock.
    /// Blocking.
    pub(crate) fn load_browser(&self, programs: &Programs) {
        if self.pc.browser_missing() == Some("chrome") || programs.driver_is_current() {
            return;
        }
        match programs.update(Program::Driver, &|_| {}) {
            Ok(now) => {
                info!("browser", "agent-browser {} installed", now.version);
                self.refresh_harnesses();
                self.send(json!({"type":"resync"}));
            }
            Err(e) => warn!("browser", "agent-browser: {:?}: {}", e.kind, e.detail),
        }
    }

    /// Remembers whether the user removed dictation on the server.
    fn set_speech_off(&self, off: bool) -> DbResult<()> {
        self.db
            .set_meta("speech_disabled", if off { "1" } else { "0" })?;
        self.note_speech_off();
        Ok(())
    }

    /// The installer cannot read the database: the empty file `speech-off` tells it not to build the image
    /// again with the next update. Also written at the start, for a removal by an older version.
    pub(crate) fn note_speech_off(&self) {
        let file = self.cfg.data_dir.join("speech-off");
        let result = if self.speech_off() {
            std::fs::write(&file, "")
        } else {
            std::fs::remove_file(&file)
        };
        if let Err(e) = result
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!("auth", "speech-off: {e}");
        }
    }

    /// Installs speech input: builds the `orbitbot-speech` image with ffmpeg, onnx-asr and the
    /// Parakeet model, so the service needs no root rights. Poll with `login_state("speech")`.
    pub fn install_speech(self: &Arc<Self>) -> Result<Value, String> {
        if !self.pc.has_speech() {
            return Err("Diktieren geht direkt auf dem Mac noch nicht.".into());
        }
        if self.cfg.transcribe_command.is_empty() && self.setup_builds() {
            return Err(SETUP_BUILDS.into());
        }
        // The dictation image must not take the room the Orbis need.
        if self.pc.uses_containers()
            && self.cfg.transcribe_command.is_empty()
            && let Err(short) = self.pc.sandbox.make_room(SPEECH_NEED)
        {
            let need = short.need / 1_000_000_000;
            return Err(format!(
                "Für Diktieren ist nicht genug Platz auf dem Server. Es braucht {need} GB."
            ));
        }
        let mut sessions = self.logins.lock();
        if sessions
            .get("speech")
            .is_some_and(|s| s.status == "running")
        {
            return Ok(json!({"id":"speech"}));
        }
        if !self.cfg.transcribe_command.is_empty() {
            self.set_speech_off(false).map_err(|e| e.to_string())?;
            sessions.insert(
                "speech".into(),
                Session {
                    harness: "speech".into(),
                    status: "done",
                    ..Default::default()
                },
            );
            self.send(json!({"type":"resync"}));
            return Ok(json!({"id":"speech"}));
        }
        let context = self.cfg.data_dir.join("speech-build");
        let _ = std::fs::remove_dir_all(&context);
        std::fs::create_dir_all(&context).map_err(|e| e.to_string())?;
        std::fs::write(context.join("Dockerfile"), SPEECH_DOCKERFILE).map_err(|e| e.to_string())?;
        let mut command = std::process::Command::new("docker");
        command
            .args(["build", "--progress", "plain", "--tag", crate::SPEECH_IMAGE])
            .arg(&context);
        self.run_job(
            "speech",
            command,
            |app, ok| {
                if app.pc.uses_containers() {
                    app.pc.sandbox.after_build(ok);
                }
                app.refresh_speech();
                if app.speech_image.load(std::sync::atomic::Ordering::Relaxed) {
                    app.set_speech_off(false).report("enable speech input");
                }
                (!ok).then(|| INSTALL_FAILED.into())
            },
            &mut sessions,
        )
    }

    /// Removes the app-managed dictation image. An external transcription command is disabled.
    pub fn remove_speech(&self) -> Result<Value, String> {
        let sessions = self.logins.lock();
        if sessions
            .get("speech")
            .is_some_and(|session| session.status == "running")
        {
            return Err("Warte, bis Diktieren fertig installiert ist.".into());
        }
        if self.cfg.transcribe_command.is_empty() {
            self.refresh_speech();
            if self.speech_image.load(std::sync::atomic::Ordering::Relaxed) {
                let mut remove = std::process::Command::new("docker");
                remove.args(["image", "rm", crate::SPEECH_IMAGE]);
                let limit = std::time::Duration::from_secs(5 * 60);
                let removed = crate::computer::output_within(remove, limit)?;
                if !removed.status.success() {
                    return Err(
                        "Diktieren wird gerade verwendet oder konnte nicht entfernt werden.".into(),
                    );
                }
                self.refresh_speech();
            }
        }
        self.set_speech_off(true)
            .map_err(|error| error.to_string())?;
        self.send(json!({"type":"resync"}));
        Ok(json!({"speech":false}))
    }

    /// Runs a long install command as session `id`: output for the progress line, then `done`.
    fn run_job(
        self: &Arc<Self>,
        id: &'static str,
        mut command: std::process::Command,
        done: fn(&Arc<App>, bool) -> Option<String>,
        sessions: &mut HashMap<String, Session>,
    ) -> Result<Value, String> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!("Die Installation hat nicht geklappt ({e}). Versuch es gleich nochmal.")
            })?;
        sessions.insert(
            id.into(),
            Session {
                harness: id.into(),
                status: "running",
                stop: Some(Stop::Pid(child.id())),
                ..Default::default()
            },
        );
        for pipe in [
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let logins = self.logins.clone();
            std::thread::spawn(move || {
                let mut pipe = pipe;
                let mut buffer = [0u8; 4096];
                // Bytes of a character or escape sequence cut off by the read size.
                let mut pending = Vec::new();
                while let Ok(read) = pipe.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    pending.extend_from_slice(&buffer[..read]);
                    let cut = complete_prefix(&pending);
                    let text = plain(&String::from_utf8_lossy(&pending[..cut]));
                    pending.drain(..cut);
                    if let Some(session) = logins.lock().get_mut(id) {
                        session.output.push_str(&text);
                        if session.output.len() > 20_000 {
                            let cut = session.output.len() - 20_000;
                            let cut = (cut..session.output.len())
                                .find(|i| session.output.is_char_boundary(*i))
                                .unwrap_or(cut);
                            session.output.drain(..cut);
                        }
                    }
                }
            });
        }
        let app = self.clone();
        let runtime = tokio::runtime::Handle::try_current().ok();
        std::thread::spawn(move || {
            let _runtime = runtime.as_ref().map(|r| r.enter());
            let ok = child.wait().is_ok_and(|s| s.success());
            let problem = done(&app, ok);
            if let Some(session) = app.logins.lock().get_mut(id) {
                session.status = if problem.is_none() { "done" } else { "failed" };
                session.error = problem;
                session.stop = None;
            }
            app.send(json!({"type":"resync"}));
        });
        Ok(json!({"id":id}))
    }
}

/// The last answer of [`App::harnesses_auth`] for `GET /api/harnesses/auth?known=1`, and which
/// check it came from. Checks run in parallel and take seconds, so a check that started before a
/// newer one, or before a sign-in or sign-out, must not replace what is known.
#[derive(Default)]
pub struct KnownAuth {
    /// The answer and when its check finished (ms).
    answer: Option<(i64, Value)>,
    /// Counts check starts and sign-in changes.
    next: u64,
    /// The number of the check whose answer is stored.
    stored: u64,
    /// The number of the last sign-in change.
    changed: u64,
}

impl KnownAuth {
    /// A check starts: its number.
    fn start(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Keeps the answer of check `check` unless a newer check is stored or the sign-in changed
    /// after it started.
    fn store(&mut self, check: u64, at: i64, answer: Value) {
        if check > self.stored && check > self.changed {
            self.answer = Some((at, answer));
            self.stored = check;
        }
    }

    /// A sign-in or sign-out happened: nothing is known until a check that starts now.
    fn forget(&mut self) {
        self.next += 1;
        self.changed = self.next;
        self.answer = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_update_without_room_waits_and_builds_nothing_and_a_built_image_ends_the_wait() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::runner::test_dir();
        let docker = dir.join("docker");
        let at = dir.display();
        std::fs::write(
            &docker,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{at}/calls'\ncase \"$*\" in\n  \
                 \"run \"*\"df -Pk /\") printf 'h\\no 1 1 1000 1%% /\\n' ;;\n  \
                 \"image ls\"*|\"ps \"*) ;;\nesac\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        let pc = crate::computer::Computer::parse("docker", "/w".into(), Default::default(), 0)
            .unwrap()
            .with_docker_program(&docker.display().to_string());
        let app = crate::runner::test_app_on(dir.clone(), pc);
        app.install_harnesses().unwrap();
        let state = loop {
            let state = app.login_state("install").unwrap();
            if state["status"] != "running" {
                break state;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(state["status"], "failed");
        assert!(
            state["error"]
                .as_str()
                .unwrap()
                .contains("nicht genug Platz")
        );
        assert_eq!(app.update_waits().unwrap(), json!({"freeGb":0,"needGb":8}));
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        assert!(
            !calls.lines().any(|line| line.starts_with("build ")),
            "{calls}"
        );

        // The installer noted a wait, too, and nobody looked before the server built the image.
        std::fs::write(
            dir.join("setup.json"),
            r#"{"state":"done","updatedAt":7,"error":"x","imageWaits":{"freeGb":5,"needGb":6}}"#,
        )
        .unwrap();
        assert_eq!(app.finish_sandbox_image(true), None);
        assert_eq!(app.update_waits(), None);
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        assert!(calls.contains("tag orbitbot-sandbox:next orbitbot-sandbox:latest"));
    }

    #[test]
    fn a_wait_the_installer_noted_reaches_the_settings_once() {
        let app = crate::runner::test_app();
        let file = app.cfg.data_dir.join("setup.json");
        std::fs::write(
            &file,
            r#"{"state":"done","updatedAt":7,"imageWaits":{"freeGb":5,"needGb":6}}"#,
        )
        .unwrap();
        assert_eq!(app.update_waits().unwrap(), json!({"freeGb":5,"needGb":6}));
        // The server built the image later: the old note does not come back.
        app.db.set_meta(UPDATE_WAITS, "").unwrap();
        assert_eq!(app.update_waits(), None);
    }

    #[test]
    fn an_installer_that_worked_ends_the_wait_and_one_that_failed_does_not() {
        let app = crate::runner::test_app();
        let file = app.cfg.data_dir.join("setup.json");
        let waits = json!({"freeGb":5,"needGb":6});
        std::fs::write(
            &file,
            r#"{"state":"done","updatedAt":7,"error":"x","imageWaits":{"freeGb":5,"needGb":6}}"#,
        )
        .unwrap();
        assert_eq!(app.update_waits(), Some(waits.clone()));
        for state in [
            r#"{"state":"failed","updatedAt":8,"error":""}"#,
            r#"{"state":"done","updatedAt":8,"text":"Fertig","error":"Das hat nicht geklappt."}"#,
        ] {
            std::fs::write(&file, state).unwrap();
            assert_eq!(app.update_waits(), Some(waits.clone()), "{state}");
        }
        for state in [
            r#"{"state":"done","updatedAt":9,"text":"Fertig","error":""}"#,
            r#"{"state":"done","updatedAt":10,"text":"Spracheingabe einrichten","error":"x"}"#,
        ] {
            app.db.set_meta(UPDATE_WAITS, &waits.to_string()).unwrap();
            std::fs::write(&file, state).unwrap();
            assert_eq!(app.update_waits(), None, "{state}");
        }
    }

    #[test]
    fn a_wait_of_the_server_outlives_an_older_run_of_the_installer() {
        let app = crate::runner::test_app();
        let file = app.cfg.data_dir.join("setup.json");
        std::fs::write(&file, r#"{"state":"done","updatedAt":8,"error":""}"#).unwrap();
        app.postpone_update(Some(5_000_000_000), 6_000_000_000);
        for _ in 0..2 {
            assert_eq!(app.update_waits(), Some(json!({"freeGb":5,"needGb":6})));
        }
    }

    #[test]
    fn dictation_the_user_removed_leaves_a_note_for_the_installer() {
        let app = crate::runner::test_app();
        let note = app.cfg.data_dir.join("speech-off");
        for off in [true, true, false, false] {
            app.set_speech_off(off).unwrap();
            assert_eq!(note.exists(), off);
        }
        // Removed with an older version, which wrote no file: the start does.
        app.db.set_meta("speech_disabled", "1").unwrap();
        app.note_speech_off();
        assert!(note.exists());
    }

    #[test]
    fn a_setup_that_was_cut_off_does_not_miss_dictation_the_user_removed() {
        let app = crate::runner::test_app();
        std::fs::write(
            app.cfg.data_dir.join("setup.json"),
            r#"{"state":"ready","updatedAt":1,"error":"","unit":false}"#,
        )
        .unwrap();
        let error = || app.background_setup().unwrap()["error"].clone();
        assert_ne!(error(), "");
        app.set_speech_off(true).unwrap();
        assert_eq!(error(), "");
    }

    #[test]
    fn a_status_that_never_ran_says_nothing_about_the_login() {
        for error in [
            "docker run: no answer within 20 s",
            "codex: no answer within 20 s",
            "docker: Cannot connect to the Docker daemon at unix:///var/run/docker.sock.",
            "codex: No such file or directory (os error 2)",
        ] {
            assert_eq!(signed_out(Err(error.into())), "unknown", "{error}");
        }
        for error in ["Not logged in", "codex exited with exit status: 1"] {
            assert_eq!(signed_out(Err(error.into())), "login", "{error}");
        }
        assert_eq!(signed_out(Ok("Not logged in".into())), "login");
    }

    #[test]
    fn known_auth_keeps_only_the_newest_check_after_the_last_sign_in_change() {
        let mut known = super::KnownAuth::default();
        let old = known.start();
        let new = known.start();
        known.store(new, 2, json!("new"));
        known.store(old, 3, json!("old")); // started first, finished last
        assert_eq!(known.answer, Some((2, json!("new"))));
        let before = known.start();
        known.forget(); // a sign-out while that check runs
        assert_eq!(known.answer, None);
        known.store(before, 4, json!("signed in"));
        assert_eq!(known.answer, None);
        let after = known.start();
        known.store(after, 5, json!("signed out"));
        assert_eq!(known.answer, Some((5, json!("signed out"))));
    }

    use super::*;

    /// A server straight on a Mac, with the real sandbox around every program.
    fn mac_app() -> Arc<App> {
        // Short names: the sandbox leaves room for the paths of sockets.
        let short = || std::env::temp_dir().join(&crate::short_id()[..6]);
        let (dir, tmp) = (short(), short());
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let roots = crate::computer::MacRoots::open(&dir.join("d"), &dir.join("p"), &tmp).unwrap();
        let data = roots.data.clone();
        let workspace = dir.join("ws").display().to_string();
        let pc = crate::computer::Computer::parse("mac", workspace, dir.join("b"), 7420);
        crate::runner::test_app_on(data, pc.unwrap().with_mac(roots))
    }

    /// The words of `claude auth login` (2.1.352) after an invented code; it ends with status 1.
    #[test]
    fn a_refused_code_is_named_also_when_the_program_ends() {
        let said = "Finishing sign-in…\nCouldn't log in: That code wasn't accepted. It may be incomplete, \
                    expired, already used, or from an earlier sign-in attempt.";
        assert_eq!(why_not_finished(said), CODE_REFUSED);
        assert_eq!(why_not_finished("Couldn't log in: timed out"), NOT_FINISHED);
    }

    /// An invented token in the form of `claude setup-token`.
    fn token(mark: &str) -> String {
        format!("sk-ant-oat01-{}{mark}", "Ab3_-xYz9".repeat(10))
    }

    /// Claude Code's `setup-token` as 2.1.352 draws it: jumps for spaces, a link in two pieces, and a token
    /// without the characters that already stand there. `right-code` is the code it takes. As in the real one,
    /// an Enter that arrives together with the code does not count.
    #[cfg(target_os = "macos")]
    fn fake_claude(app: &App, token: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = app.pc.mac.programs.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let (left, right) = token.split_at(50);
        // The row holds "Y" where the token has its 51st character.
        let (first, rest) = right.split_at(1);
        let script = format!(
            r#"#!/bin/sh
echo "$*" >> "$HOME/calls"
[ "$1" = setup-token ] || exit 9
printf '\033[2G\033[1mOpening\033[10Gbrowser\r\n'
printf '\033]8;id=1;https://claude.ai/oauth/x\007https://claude.ai/oauth/auth'
sleep 0.3
printf 'orize?FIRST_LINK\033]8;;\007\r\n\r\n\033[2GPaste\033[8Gcode\033[13Ghere\033[18Gif\033[21Gprompted\r\n > '
stty raw -echo
code=$(dd bs=4096 count=1 2>/dev/null)
printf '****'
enter=$(dd bs=4096 count=1 2>/dev/null | od -An -tx1 | tr -d ' ')
stty -raw
[ "$enter" = 0d ] || sleep 60
if [ "$code" != right-code ]; then
  printf "\r\nOAuth error: That code wasn't accepted.\r\n Press Enter to retry\r\n"
  sleep 60
fi
printf '\r\nYour OAuth token (valid for 1 year):\r\n\r\n\033[51G{first}\r'
printf '\033[33m{left}'
sleep 0.3
printf '\033[52G{rest}\033[39m\r\n\r\nStore this token securely.\r\n'
"#
        );
        let file = bin.join("claude");
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        app.refresh_harnesses();
    }

    /// Signs in with `code` and returns every state the app saw on the way.
    #[cfg(target_os = "macos")]
    fn sign_in(app: &Arc<App>, code: &str) -> Vec<Value> {
        let id = app.start_login("claude").unwrap()["id"].clone();
        let id = id.as_str().unwrap();
        let mut states = Vec::new();
        let mut sent = false;
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 20 {
            let state = app.login_state(id).unwrap();
            if state["needsCode"] == true
                && !std::mem::replace(&mut sent, state["needsCode"] == true)
            {
                app.login_input(id, code).unwrap();
            }
            states.push(state);
            if states.last().unwrap()["status"] != "running" {
                return states;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the sign-in did not end: {:?}", states.last());
    }

    /// Every file below `dir` that holds `needle`, without the fake programs themselves.
    #[cfg(target_os = "macos")]
    fn holding(dir: &Path, needle: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, kind) = (entry.path(), entry.file_type().unwrap());
            if kind.is_dir() && path.file_name().is_some_and(|name| name != "bin") {
                found.extend(holding(&path, needle));
            } else if kind.is_file()
                && String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(needle)
            {
                found.push(path);
            }
        }
        found
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_signs_in_with_a_setup_token_that_nobody_sees() {
        use std::os::unix::fs::PermissionsExt;
        let app = mac_app();
        let secret = token("ONE");
        fake_claude(&app, &secret);
        assert_eq!(app.harness_auth("claude")["state"], "login");

        let states = sign_in(&app, "right-code");
        assert_eq!(states.last().unwrap()["status"], "done", "{states:?}");
        for state in &states {
            assert!(!state.to_string().contains("sk-ant"), "{state}");
            // Never a half-drawn link: the app opens the first one it sees.
            let url = &state["url"];
            assert!(url.is_null() || url == "https://claude.ai/oauth/authorize?FIRST_LINK");
        }

        // Only Claude Code's login file has it: no database, no log, no home.
        let file = app.claude_login_dir().join(CLAUDE_LOGIN_FILE);
        assert_eq!(
            holding(&app.cfg.data_dir, &secret[20..]),
            std::slice::from_ref(&file)
        );
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let login: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let login = &login["claudeAiOauth"];
        assert_eq!(login["accessToken"], secret);
        assert_eq!(login["refreshToken"], Value::Null);
        assert!(login.get("subscriptionType").is_none());

        let auth = app.harness_auth("claude");
        assert_eq!(
            (&auth["state"], &auth["via"]),
            (&json!("ok"), &json!("token"))
        );
        assert_eq!(auth["account"], json!({"method":"token"}));
        assert_eq!(auth["expiresAt"], login["expiresAt"]);
        let left = login["expiresAt"].as_i64().unwrap() - crate::db::now();
        assert!((363..=364).contains(&(left / 86_400_000)), "{left}");
        assert_eq!(
            app.program_env("claude")[0].0,
            "CLAUDE_SECURESTORAGE_CONFIG_DIR"
        );

        // Nothing renews it or asks about it: the program ran for the sign-in only.
        app.check_claude_login(0);
        app.sync_auth("claude");
        let calls = std::fs::read_to_string(app.auth_home("claude").join("calls")).unwrap();
        assert_eq!(calls, "setup-token\n");

        // A failed run and the date both ask for a new sign-in.
        app.mark_auth_failed("claude");
        assert_eq!(app.harness_auth("claude")["reason"], "expired");
        app.clear_auth_failed("claude");
        app.db.set_meta(CLAUDE_TOKEN_UNTIL, "1").unwrap();
        assert_eq!(app.harness_auth("claude")["reason"], "expired");

        let out = app.logout("claude").unwrap();
        assert_eq!(out["revokeUrl"], CLAUDE_REVOKE_URL);
        assert!(!file.exists());
        assert_eq!(app.harness_auth("claude")["state"], "login");
        assert_eq!(app.logout("claude").unwrap(), json!({"ok":true}));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_refused_code_on_a_mac_keeps_the_login_there_is() {
        let app = mac_app();
        fake_claude(&app, &token("TWO"));
        let dir = app.make_claude_login_dir().unwrap();
        std::fs::write(dir.join(CLAUDE_LOGIN_FILE), "old").unwrap();
        let states = sign_in(&app, "wrong-code");
        let end = states.last().unwrap();
        assert_eq!(
            (&end["status"], &end["error"]),
            (&json!("failed"), &json!(CODE_REFUSED))
        );
        assert_eq!(std::fs::read(dir.join(CLAUDE_LOGIN_FILE)).unwrap(), b"old");
        assert!(app.logins.lock().values().all(|s| s.stop.is_none()));
    }

    fn codex_login(app: &App, bot_id: &str) -> Option<Value> {
        let file = format!("bots/{bot_id}/home/.codex/auth.json");
        let bytes = std::fs::read(app.cfg.data_dir.join(file)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    const ACCOUNT: &str = r#"{"auth_mode":"chatgpt","tokens":{"access_token":"a"}}"#;

    #[test]
    fn on_a_mac_the_key_of_claude_code_is_a_file_and_no_variable() {
        use std::os::unix::fs::PermissionsExt;
        let app = mac_app();
        let key = "sk-ant-api03-erfunden-0001";
        assert_eq!(app.program_env("claude"), []);
        app.set_program_key("claude", key).unwrap();

        let file = app.claude_login_dir().join(CLAUDE_KEY_FILE);
        assert_eq!(
            app.program_env("claude"),
            [(
                crate::adapters::claude::KEY_FILE_ENV.to_string(),
                file.display().to_string()
            )]
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), key);
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        // A new key replaces the old one, a deleted one leaves nothing.
        app.set_program_key("claude", "sk-ant-api03-erfunden-0002")
            .unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().ends_with("0002"));
        app.delete_program_key("claude").unwrap();
        assert!(!file.exists());
        std::fs::write(app.claude_login_dir().join(CLAUDE_LOGIN_FILE), "{}").unwrap();
        let env = app.program_env("claude");
        assert_eq!(env[0].0, "CLAUDE_SECURESTORAGE_CONFIG_DIR");
    }

    /// `finish_login` deletes the key while it holds the lock of every sign-in.
    #[test]
    fn a_claude_sign_in_on_a_mac_ends_the_key() {
        let app = mac_app();
        app.set_program_key("claude", "sk-ant-api03-erfunden-0001")
            .unwrap();
        let mut screen = Screen::default();
        screen.draw(&token("ONE"));
        app.logins.lock().insert(
            "s1".into(),
            Session {
                harness: "claude".into(),
                status: "running",
                screen: Some(screen),
                ..Default::default()
            },
        );
        let (sender, done) = std::sync::mpsc::channel();
        let other = app.clone();
        std::thread::spawn(move || sender.send(other.finish_login("claude", "s1")));
        let result = done.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(result.expect("no deadlock"), Ok(()));
        assert!(!app.claude_login_dir().join(CLAUDE_KEY_FILE).exists());
    }

    #[test]
    fn on_a_mac_only_orbis_of_codex_get_its_key_and_the_login_comes_back() {
        let app = mac_app();
        let codex = app.db.create_bot("A", None, "codex", None, None, true);
        let claude = app.db.create_bot("B", None, "claude", None, None, false);
        let login = app.auth_home("codex").join(".codex/auth.json");
        std::fs::create_dir_all(login.parent().unwrap()).unwrap();
        std::fs::write(&login, ACCOUNT).unwrap();
        let account: Value = serde_json::from_str(ACCOUNT).unwrap();

        // The home of a new Orbi is made for the login: nothing else brings it there.
        app.sync_auth("codex");
        assert_eq!(codex_login(&app, &codex.id), Some(account.clone()));
        assert_eq!(app.status_home("codex"), Some(app.auth_home("codex")));

        app.set_program_key("codex", "sk-erfunden-0001").unwrap();
        let key = json!({"auth_mode":"apikey", "OPENAI_API_KEY":"sk-erfunden-0001"});
        assert_eq!(codex_login(&app, &codex.id), Some(key.clone()));
        assert_eq!(codex_login(&app, &claude.id), None);
        assert_eq!(app.program_env("codex"), []);
        assert_eq!(app.status_home("codex"), Some(app.codex_key_home()));
        assert_eq!(std::fs::read_to_string(&login).unwrap(), ACCOUNT);

        // An Orbi that changed its file gets the key again.
        let file = format!("bots/{}/home/.codex/auth.json", codex.id);
        std::fs::write(app.cfg.data_dir.join(&file), "{}").unwrap();
        app.sync_auth("codex");
        assert_eq!(codex_login(&app, &codex.id), Some(key));

        app.delete_program_key("codex").unwrap();
        assert_eq!(codex_login(&app, &codex.id), Some(account));
        assert_eq!(app.status_home("codex"), Some(app.auth_home("codex")));

        // Without a login the key just goes.
        app.set_program_key("codex", "sk-erfunden-0002").unwrap();
        std::fs::remove_file(&login).unwrap();
        app.delete_program_key("codex").unwrap();
        assert_eq!(codex_login(&app, &codex.id), None);
        assert_eq!(app.status_home("codex"), None);
    }

    #[test]
    fn on_a_mac_a_login_never_leaves_the_folder_of_orbitbot() {
        let app = mac_app();
        assert_eq!(app.service_home(), None);
        let outside = crate::runner::test_dir();
        std::fs::create_dir_all(outside.join(".codex")).unwrap();
        // One Orbi led its program folder to somewhere else, another its whole home.
        let first = app.db.create_bot("A", None, "codex", None, None, true);
        let second = app.db.create_bot("B", None, "codex", None, None, false);
        app.sync_auth("codex");
        let bots = app.cfg.data_dir.join("bots");
        let link = |to: &Path, at: PathBuf| std::os::unix::fs::symlink(to, at);
        link(
            &outside.join(".codex"),
            bots.join(&first.id).join("home/.codex"),
        )
        .unwrap();
        std::fs::remove_dir(bots.join(&second.id).join("home")).unwrap();
        link(&outside, bots.join(&second.id).join("home")).unwrap();

        app.set_program_key("codex", "sk-erfunden-0001").unwrap();
        let untouched = || std::fs::read_dir(outside.join(".codex")).unwrap().count() == 0;
        assert!(untouched());
        // Signing out does not delete through the links either.
        std::fs::write(outside.join(".codex/auth.json"), ACCOUNT).unwrap();
        app.delete_program_key("codex").unwrap();
        app.logout("codex").unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.join(".codex/auth.json")).unwrap(),
            ACCOUNT
        );
    }

    #[test]
    fn a_local_server_still_shares_its_login_with_the_service_account() {
        let app = crate::runner::test_app();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        assert_eq!(app.service_home(), home);
        assert_eq!(app.login_copies("codex").last(), home.as_ref());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn installing_on_a_mac_loads_both_programs_and_names_what_failed() {
        use crate::programs::tests as maker;
        let app = mac_app();
        let source = maker::Maker::start();
        let programs = maker::stand_in(app.pc.mac.programs.clone(), &source);
        let start = || {
            app.logins.lock().insert(
                "install".into(),
                Session {
                    harness: "install".into(),
                    status: "running",
                    progress: Some(0.0),
                    ..Default::default()
                },
            );
            app.load_programs(&programs);
            app.login_state("install").unwrap()
        };
        // Only Codex is offered: it is installed although Claude Code fails before it.
        source.codex("0.9.0", &maker::codex_archive("0.9.0"));
        let state = start();
        assert_eq!(state["status"], "failed");
        let error = state["error"].as_str().unwrap();
        assert!(error.contains("Claude Code"), "{error}");
        assert_eq!(app.harness_list(), ["codex"]);

        source.claude("2.1.0", &maker::script(maker::CLAUDE_TEAM, "2.1.0"));
        let state = start();
        assert_eq!(
            (&state["status"], &state["progress"]),
            (&json!("done"), &json!(1.0))
        );
        assert_eq!(app.harness_list(), ["claude", "codex"]);
    }

    #[test]
    fn a_program_that_is_being_loaded_says_so_with_its_own_progress() {
        let app = mac_app();
        let auth = || {
            let mut auth = json!({"harnesses":[
                {"id":"claude","state":"missing"}, {"id":"codex","state":"missing"}, {"id":"cursor","state":"missing"}]});
            app.add_install_state(&mut auth);
            auth["harnesses"].clone()
        };
        assert!(auth()[0]["installing"].is_null());
        let at = |status: &'static str, progress: f64| {
            app.logins.lock().insert(
                "install".into(),
                Session {
                    harness: "install".into(),
                    status,
                    progress: Some(progress),
                    ..Default::default()
                },
            );
        };
        // Claude Code is the first of two: a quarter of the whole is half of it. Codex waits for its turn.
        at("running", 0.25);
        assert_eq!(
            auth(),
            json!([
                {"id":"claude","state":"missing","installing":true,"progress":0.5},
                {"id":"codex","state":"missing","installing":true},
                {"id":"cursor","state":"missing"}
            ])
        );
        at("running", 0.75);
        assert_eq!(auth()[1]["progress"], 0.5);
        assert!(auth()[0]["installing"].is_null(), "it failed");
        at("failed", 0.75);
        assert!(auth()[1]["installing"].is_null());
    }

    #[test]
    fn a_check_that_started_before_a_failed_login_changed_is_not_kept() {
        let app = crate::runner::test_app();
        app.mark_auth_failed("claude");
        // A check starts while the program still counts as expired, then the sign-in clears
        // the failure, then the check's old answer arrives.
        let check = app.known_auth().start();
        app.clear_auth_failed("claude");
        app.known_auth().store(
            check,
            1,
            json!({"harnesses":[{"id":"claude","state":"login","reason":"expired"}]}),
        );
        assert_eq!(app.harnesses_auth_known()["cached"], false);
        // A failure marked while a check runs counts the same way.
        let check = app.known_auth().start();
        app.mark_auth_failed("claude");
        app.known_auth().store(
            check,
            2,
            json!({"harnesses":[{"id":"claude","state":"ok"}]}),
        );
        assert_eq!(app.harnesses_auth_known()["cached"], false);
        // A check that starts after the change is kept.
        let check = app.known_auth().start();
        app.known_auth().store(check, 3, json!({"harnesses":[]}));
        assert_eq!(app.harnesses_auth_known()["cached"], true);
        // A sign-out and a sign-in count the same way.
        for out in [true, false] {
            let check = app.known_auth().start();
            app.set_signed_out("claude", out);
            app.known_auth().store(
                check,
                4,
                json!({"harnesses":[{"id":"claude","state":"ok"}]}),
            );
            assert_eq!(app.harnesses_auth_known()["cached"], false, "out={out}");
        }
    }

    /// The known answer is forgotten after the change is written, not before: a check that
    /// starts between the two is not kept either.
    #[test]
    fn a_check_that_starts_while_a_sign_in_change_is_written_is_not_kept() {
        let app = crate::runner::test_app();
        let mut check = 0;
        app.change_sign_in(|| {
            app.db.set_meta("auth_signed_out:claude", "1").unwrap();
            check = app.known_auth().start();
        });
        app.known_auth().store(
            check,
            1,
            json!({"harnesses":[{"id":"claude","state":"login"}]}),
        );
        assert_eq!(app.harnesses_auth_known()["cached"], false);
    }

    #[test]
    fn a_dead_login_behind_an_api_key_does_not_reject_the_key() {
        let app = crate::runner::test_app();
        let codex = || {
            let mut auth = json!({"harnesses":[{"id":"codex", "state":"ok"}]});
            app.add_key_state(&mut auth);
            auth["harnesses"][0].clone()
        };
        app.set_program_key("codex", "sk-erfunden-0001").unwrap();
        app.login_renewal_said("codex", false);
        assert!(!app.failed_logins().contains_key("codex"));
        let entry = codex();
        assert_eq!(
            (&entry["state"], &entry["via"], &entry["keyInvalid"]),
            (&json!("ok"), &json!("key"), &Value::Null)
        );

        // A key that a run found rejected stays so, whatever becomes of the login.
        app.mark_auth_failed("codex");
        app.login_renewal_said("codex", true);
        assert_eq!(codex()["keyInvalid"], true);

        // Without the key the login counts again: it is asked once more, and its answer is kept.
        app.db
            .set_meta("auth_renew_dead:codex", "refused-login")
            .unwrap();
        app.delete_program_key("codex").unwrap();
        assert_eq!(app.db.meta("auth_renew_dead:codex").as_deref(), Some(""));
        assert!(
            !app.failed_logins().contains_key("codex"),
            "the mark was about the key"
        );
        app.login_renewal_said("codex", false);
        assert!(app.failed_logins().contains_key("codex"));
        app.login_renewal_said("codex", true);
        assert!(!app.failed_logins().contains_key("codex"));
    }

    /// Two programs marked at the same moment both stay in the list (review of 2026-12-17).
    #[test]
    fn failed_logins_marked_at_once_are_all_kept() {
        let app = crate::runner::test_app();
        let names: Vec<String> = (0..16).map(|i| format!("prog{i}")).collect();
        std::thread::scope(|scope| {
            for name in &names {
                let app = &app;
                scope.spawn(move || app.mark_auth_failed(name));
            }
        });
        let map = app.failed_logins();
        for name in &names {
            assert!(map.contains_key(name), "{name} lost: {map:?}");
        }
    }

    #[test]
    fn auth_failures_are_recognised() {
        assert!(looks_like_auth_failure([
            "Failed to authenticate: OAuth session expired and could not be refreshed"
        ]));
        assert!(looks_like_auth_failure([
            "Not logged in · Please run /login"
        ]));
        for text in [
            "unexpected status 401 Unauthorized: ",
            "Incorrect API key provided: sk-x.",
            "Your access token could not be refreshed because your refresh token was already used. Please log out and sign in again.",
        ] {
            assert!(looks_like_auth_failure([text]), "{text}");
        }
        assert!(!looks_like_auth_failure(["503 Service Unavailable"]));
        assert!(!looks_like_auth_failure([
            "Fertig, ich habe die Datei geschrieben."
        ]));
    }

    #[test]
    fn an_old_login_does_not_count_as_a_new_sign_in() {
        let home = std::env::temp_dir().join(format!("orbitbot-relogin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let file = auth_files("antigravity")[0];
        let write = |text: &[u8]| crate::sandbox::write_auth(&home, file, text).unwrap();
        let none = login_file(&home, "antigravity");
        assert!(!signed_in_since(&none, &home, "antigravity"));
        write(b"old");
        assert!(signed_in_since(&none, &home, "antigravity"));
        let old = login_file(&home, "antigravity");
        assert!(!signed_in_since(&old, &home, "antigravity"));
        write(b"new");
        assert!(signed_in_since(&old, &home, "antigravity"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn terminal_output_is_cleaned() {
        let raw = "\u{1b}[1mBrowser didn't open?\u{1b}[0m Use the url below:\r\n\u{1b}]8;;https://x\u{7}https://claude.ai/oauth/authorize?code=true&client_id=1\u{1b}]8;;\u{7}\r\n";
        let text = plain(raw);
        assert!(!text.contains('\u{1b}'));
        assert_eq!(
            first_url(&text).as_deref(),
            Some("https://claude.ai/oauth/authorize?code=true&client_id=1")
        );
    }

    #[test]
    fn a_hyperlink_split_between_reads_keeps_its_link() {
        let raw = "Open the URL:\r\n \u{1b}]8;id=x;https://accounts.google.com/o/oauth2/auth?state=1\u{7}https://accounts.google.com/o/oauth2/auth?state=1\u{1b}]8;;\u{7}\r\n";
        for split in 1..raw.len() {
            let (mut pending, mut out) = (Vec::new(), String::new());
            for chunk in [&raw.as_bytes()[..split], &raw.as_bytes()[split..]] {
                pending.extend_from_slice(chunk);
                let cut = complete_prefix(&pending);
                out.push_str(&plain(&String::from_utf8_lossy(&pending[..cut])));
                pending.drain(..cut);
            }
            assert_eq!(
                first_url(&out).as_deref(),
                Some("https://accounts.google.com/o/oauth2/auth?state=1"),
                "split at {split}"
            );
        }
    }

    #[test]
    fn docker_steps_become_progress() {
        let out = "#5 [1/4] FROM python\n#6 [internal] load\n#7 [3/4] RUN pip install\nDownloading";
        assert_eq!(build_progress(out), Some(0.625));
        assert_eq!(build_progress("npm install --global x"), None);
        assert_eq!(build_progress("[stage-1 2/3] [9/3]"), None);
    }

    #[test]
    fn device_codes_are_found() {
        let text =
            "Open https://auth.openai.com/codex/device and enter this one-time code: ABCD-12345";
        assert_eq!(device_code(text).as_deref(), Some("ABCD-12345"));
        assert_eq!(device_code("no code here 2026-11-26"), None);
    }
}

#[cfg(test)]
mod account_tests {
    use super::{account_details, google_verify};
    use serde_json::json;

    fn b64url(text: &str) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in text.as_bytes().chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..=chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    #[test]
    fn a_held_back_google_account_is_told_apart_from_a_missing_sign_in() {
        // The last three lines of `agy models` on stderr, as `command_result` keeps them.
        let held = "\nPlease verify your account in your browser to continue:\nhttps://accounts.google.com/v3/signin/continue?plt=TEST-ONLY&flowName=Test";
        assert_eq!(
            google_verify(held),
            Some(Some(
                "https://accounts.google.com/v3/signin/continue?plt=TEST-ONLY&flowName=Test".into()
            ))
        );
        let reason = "Error: Eligibility check failed: Your current account is not eligible for Antigravity.";
        assert_eq!(google_verify(reason), Some(None));
        // A link to anywhere else never passes.
        assert_eq!(
            google_verify("Verify your account: https://evil.example/accounts.google.com/"),
            Some(None)
        );
        assert_eq!(google_verify("You are not logged into Antigravity."), None);
        assert_eq!(google_verify("agy exited with exit status: 1"), None);
    }

    #[test]
    fn the_account_panel_gets_named_facts_and_never_a_token() {
        let home = std::env::temp_dir().join(format!("orbitbot-account-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let write = |file: &str, value: serde_json::Value| {
            let path = home.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value.to_string()).unwrap();
        };
        // As long as a real one: a header, many claims and a 342-character RS256 signature.
        let id_token = format!(
            "{}.{}.{}",
            "h".repeat(110),
            b64url(&json!({"iss":"https://auth.openai.com","aud":["app_x"],"sub":"auth0|0123456789abcdef","email":"codex@example.com","email_verified":true,"https://api.openai.com/auth":{"chatgpt_plan_type":"pro","chatgpt_account_id":"00000000-0000-0000-0000-000000000000","organizations":[{"id":"org-0123456789abcdef","is_default":true,"role":"owner","title":"Personal"}]}}).to_string()),
            "s".repeat(342)
        );
        assert!(id_token.len() > 600, "{}", id_token.len());
        write(
            ".codex/auth.json",
            json!({"auth_mode":"chatgpt","tokens":{"id_token":id_token,"access_token":"SECRET-A","refresh_token":"SECRET-R"}}),
        );
        write(
            ".gemini/antigravity-cli/antigravity-oauth-token",
            json!({"token":{"access_token":"SECRET-A","refresh_token":"SECRET-R"},"auth_method":"consumer","id_token_email":"google@example.com"}),
        );

        // Claude Code says it itself (`claude auth status --json`, 2.1.347); its login is not read.
        let status = json!({"loggedIn":true,"authMethod":"claude.ai","email":"test@example.com","orgId":"o",
            "orgName":"Test Org","subscriptionType":"max","planTier":"max_5x"});
        let claude = account_details(&home, "claude", &status.to_string()).unwrap();
        assert_eq!(
            claude,
            json!({"email":"test@example.com","plan":"Max 5x","organization":"Test Org","method":"claude"})
        );
        let older = json!({"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"pro"});
        assert_eq!(
            account_details(&home, "claude", &older.to_string()),
            Some(json!({"plan":"Pro","method":"claude"}))
        );
        let codex = account_details(&home, "codex", "Logged in using ChatGPT").unwrap();
        assert_eq!(
            codex,
            json!({"email":"codex@example.com","plan":"Pro","method":"chatgpt"})
        );
        let google = account_details(&home, "antigravity", "").unwrap();
        assert_eq!(
            google,
            json!({"email":"google@example.com","method":"google"})
        );
        let cursor = account_details(
            &home,
            "cursor",
            "\u{1b}[32m✓ Logged in as cursor@example.com\u{1b}[0m\n",
        )
        .unwrap();
        assert_eq!(cursor, json!({"email":"cursor@example.com"}));
        assert_eq!(account_details(&home, "cursor", "Logged in"), None);
        for value in [claude, codex, google, cursor] {
            assert!(!value.to_string().contains("SECRET"), "{value}");
        }
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(account_details(&home, "claude", ""), None);
    }
}
