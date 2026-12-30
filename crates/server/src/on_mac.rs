//! What the server does differently straight on a Mac (`Kind::Mac`, ADR 38). There the Orbis are
//! processes next to the server, not in a container:
//!
//! - Any process of the user can read the environment of any other one, so a run gets its API token
//!   in a file only it can open (`token`).
//! - A file in an Orbi's folder may be a link to anything the server can read, so the server reads
//!   it as the Orbi (`App::read_attachment`), never by itself.
//! - Some ways do not exist there; the server refuses them itself (`refuse_route`, `Missing`).

use crate::approvals::{Escape, MacFolders, Risk};
use crate::computer::{Computer, Kind};
use crate::error::ApiError;
use crate::runner::App;
use axum::http::{Method, StatusCode};
use std::path::Path;

/// The API token of a run as the file `run/<random>.token` in the Orbi's own folder.
pub mod token {
    use crate::sandbox::at;
    use std::io::{Result, Write};
    use std::path::{Path, PathBuf};

    const FOLDER: &str = "run";
    const ENDING: &str = ".token";

    /// Where one run finds its token. The file goes when this is dropped, also when the run panics.
    pub struct TokenFile {
        bot_dir: PathBuf,
        name: String,
    }

    impl TokenFile {
        /// Writes `token` for the user only (0600).
        pub fn write(bot_dir: PathBuf, token: &str) -> Result<TokenFile> {
            let name = format!("{}{ENDING}", crate::hex(&crate::random_bytes(8)));
            let root = at::open_root(&bot_dir)?;
            let folder = match at::open_or_make_dir(&root, FOLDER) {
                Ok(folder) => folder,
                // The Orbi can write its own folder: a link or a file with this name goes.
                Err(_) => {
                    at::unlink(&root, FOLDER)?;
                    at::open_or_make_dir(&root, FOLDER)?
                }
            };
            let mut out = at::open(
                &folder,
                &name,
                at::O_WRONLY | at::O_CREAT | at::O_EXCL,
                0o600,
            )?;
            let file = TokenFile { bot_dir, name }; // from here a failure removes it again
            out.write_all(token.as_bytes())?;
            Ok(file)
        }

        pub fn path(&self) -> PathBuf {
            self.bot_dir.join(FOLDER).join(&self.name)
        }
    }

    impl Drop for TokenFile {
        fn drop(&mut self) {
            let gone = at::open_root(&self.bot_dir)
                .and_then(|root| at::open_dir(&root, FOLDER))
                .and_then(|folder| at::unlink(&folder, &self.name));
            if let Err(e) = gone
                && e.kind() != std::io::ErrorKind::NotFound
            {
                warn!("runner", "Could not remove a token file: {e}");
            }
        }
    }

    /// Removes the token files a crash left in `bots/<id>/run/`. They open nothing any more: tokens
    /// live in memory only.
    pub fn sweep(bots: &Path) {
        let Ok(folders) = std::fs::read_dir(bots) else {
            return; // no Orbi yet
        };
        for bot in folders.filter_map(std::result::Result::ok) {
            // An error: no run folder, or something the Orbi put in its place. Nothing of ours is there.
            let _ = at::open_root(&bot.path())
                .and_then(|root| at::open_dir(&root, FOLDER))
                .and_then(|run| {
                    let left = at::entries(&run)?;
                    left.iter()
                        .filter(|(name, _)| name.ends_with(ENDING))
                        .try_for_each(|(name, _)| at::unlink(&run, name))
                });
        }
    }
}

/// Prints the plain file `$1` (at most `$2` bytes). Neither it nor a folder above it may be a link:
/// the path is one the server built from resolved folders.
pub const PLAIN_FILE: &str = r#"d=$(dirname -- "$1") && r=$(cd -P -- "$d" && pwd -P) && [ "$r" = "$d" ] && [ ! -L "$1" ] && [ -f "$1" ] || { echo "not a plain file" >&2; exit 4; }; exec head -c "$2" -- "$1""#;

/// Prints the folder `$1` as a `.tar.gz` (at most `$2` bytes), with the same rule. Links inside stay
/// links.
pub const PLAIN_FOLDER: &str = r#"r=$(cd -P -- "$1" && pwd -P) && [ "$r" = "$1" ] || { echo "not a plain folder" >&2; exit 4; }; tar -czf - --exclude=node_modules --exclude=target --exclude=.git --exclude=.venv --exclude=__pycache__ -C "$(dirname -- "$1")" -- "$(basename -- "$1")" | head -c "$2""#;

/// Prints `<sha1>  <path>` for the plain files of the folder `$1` that are no larger than an upload.
const HASHES: &str = r#"r=$(cd -P -- "$1" && pwd -P) && [ "$r" = "$1" ] || exit 4; find "$1" -type f -size -51201 -print0 | head -c 1000000 | xargs -0 -n 200 shasum -a 1 | head -n 1000 | head -c "$2""#;

/// Something that does not exist straight on a Mac, with the sentence for the user.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missing {
    CommandServers,
    OnePassword,
    Teach,
    Speech,
    Screen,
    /// OrbitBot typing card data into a shop.
    CardData,
    /// A routine that pays on its own.
    Grants,
}

impl Missing {
    pub fn code(self) -> &'static str {
        match self {
            Missing::CommandServers => "mac_no_command_servers",
            Missing::OnePassword => "mac_no_onepassword",
            Missing::Teach => "teach_needs_screen",
            Missing::Speech => "mac_no_speech",
            Missing::Screen => "mac_no_screen",
            Missing::CardData => "mac_pay_yourself",
            Missing::Grants => "mac_no_grants",
        }
    }

    /// German and English.
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Missing::CommandServers => (
                "Plugins, die ein Programm starten, gibt es direkt auf dem Mac nicht. Verbinde das Plugin über eine Internetadresse.",
                "Plugins that start a program are not available straight on the Mac. Connect the plugin by its web address.",
            ),
            Missing::OnePassword => (
                "1Password gibt es direkt auf dem Mac nicht. Speichere den Zugang in OrbitBot unter Zugänge.",
                "1Password is not available straight on the Mac. Save the login in OrbitBot under Logins.",
            ),
            Missing::Teach => (
                "Vormachen geht direkt auf dem Mac nicht: Dein Orbi hat hier keinen eigenen Bildschirm. Beschreib ihm die Schritte im Chat.",
                "Teaching is not available straight on the Mac: your Orbi has no screen of its own here. Describe the steps in the chat.",
            ),
            Missing::Speech => (
                "Spracheingabe von OrbitBot gibt es direkt auf dem Mac nicht. Nimm das Diktat von macOS.",
                "OrbitBot's dictation is not available straight on the Mac. Use the dictation of macOS.",
            ),
            Missing::Screen => (
                "Einen Live-Bildschirm gibt es direkt auf dem Mac nicht: Dein Orbi hat hier keinen eigenen Bildschirm.",
                "There is no live screen straight on the Mac: your Orbi has no screen of its own here.",
            ),
            Missing::CardData => (
                "Auf diesem Mac bezahlst du selbst. OrbitBot gibt deine Kartendaten hier nicht ein.",
                "On this Mac you pay yourself. OrbitBot does not enter your card details here.",
            ),
            Missing::Grants => (
                "Auf diesem Mac kauft keine Routine selbst. Du bezahlst jeden Kauf in deinem Browser.",
                "On this Mac no routine buys on its own. You pay for every purchase in your browser.",
            ),
        }
    }
}

/// The way behind a route that does not exist straight on a Mac. `path` is without `/api` and
/// `/api/orbi`. Checked before the route itself, so none of them is forgotten when it grows. What
/// removes something stays open: a login or a limit from an earlier kind of server can go.
pub fn missing_route(method: &Method, path: &str) -> Option<Missing> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if *method == Method::DELETE {
        return None;
    }
    let writes = !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    match parts[..] {
        ["onepassword", ..] if writes => Some(Missing::OnePassword),
        ["transcribe"] | ["speech", "install"] => Some(Missing::Speech),
        ["teach", ..] if writes => Some(Missing::Teach),
        ["bots", _, "teach", ..] if writes => Some(Missing::Teach),
        ["bots", _, "screen" | "takeover", ..] | ["screen", "check"] => Some(Missing::Screen),
        ["grants", ..] | ["routines", _, "grant", ..] if writes => Some(Missing::Grants),
        _ => None,
    }
}

/// Any program of this user can read what another one was started with (`ps -E`), also the Orbis'
/// neighbours outside the sandbox. So a server straight on a Mac refuses a secret given that way
/// instead of running with one that is no longer secret.
pub fn no_secret_in(env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    if env("COMPUTER").as_deref().map(str::trim) != Some("mac") {
        return Ok(());
    }
    for name in ["AUTH_PASSWORD", "ORBITBOT_VAULT_KEY"] {
        if env(name).is_some_and(|value| !value.is_empty()) {
            return Err(format!(
                "Refusing to start with {name} in the environment: every program on this Mac could read it. Leave it out; the server makes its own keys in DATA_DIR."
            ));
        }
    }
    Ok(())
}

/// Ready when the standard input ends. The Mac app holds the other end, so this is the moment it
/// quits, crashes or is killed. Never ready without `on`: a service has no input at all.
pub async fn stdin_ends(on: bool) {
    if !on {
        return std::future::pending().await;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A thread of its own: a read of tokio's stdin would keep the runtime from ending.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// Ends what the Orbis have running (a program in the background, their browser). No container and no
/// other computer does it there. At the end of the server, and before the first run of a new one: after a
/// crash the old runs still work, and the new server starts the same work again.
pub async fn end_orbis(pc: &Computer) {
    let pc = pc.clone();
    let all = tokio::task::spawn_blocking(move || {
        if let Err(e) = pc.stop_all() {
            error!("runner", "Could not end the programs of the Orbis: {e}");
        }
    });
    // The app waits only so long before it ends this server the hard way.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), all).await;
}

/// What the sandbox of `botctl mac run` answers when a command starts a program, tells one what to do or
/// changes what runs later: numbers and words nobody can act on.
const REFUSED: [&str; 4] = ["error -54", "(-600)", "(-1743)", "(-10004)"];

const HOW_TO_ASK: &str = "\n[OrbitBot] Der Mac hat einen Teil davon nicht zugelassen. Programme oder Links öffnen (`open`), andere Programme steuern (`osascript`, `shortcuts`, `launchctl`) und Dateien ändern, die später von selbst laufen (etwa ~/.zshrc), geht nur mit dem Okay des Nutzers. Brauchst du das, schreib es direkt in den Befehl, nicht in ein Skript und nicht in eine Variable, z. B.: botctl mac run 'open -a Preview ~/Desktop/a.pdf'. Dann bekommt der Nutzer eine Karte. Stand es schon so da, schützt macOS die Datei selbst. Such keinen anderen Weg.\n";

/// What macOS itself says when the user has not let OrbitBot control an app.
const NOT_ALLOWED: [&str; 2] = ["(-1743)", "not authorized to send apple events"];

const HOW_TO_ALLOW: &str = "\n[OrbitBot] macOS lässt OrbitBot diese App nicht steuern. Das ändert nur der Nutzer: in der OrbitBot-App auf dem Mac in den Einstellungen unter „Mac-Freigaben“ bei „Automation“ auf „Systemeinstellungen öffnen“, dort unter OrbitBot die App einschalten. Kalender, Kontakte und Erinnerungen haben daneben eigene Zeilen. Sag ihm diesen Weg in einem Satz und such keinen anderen.\n";

/// Adds to the answer of a confined command (`confined`, set by the bridge) how the Orbi gets the user's
/// card, when it was the sandbox that said no. When macOS itself said no to any other command: where the
/// user allows it.
pub fn explain_refusal(result: &mut serde_json::Value) {
    let confined = result
        .as_object_mut()
        .and_then(|result| result.remove("confined"))
        == Some(true.into());
    let (signs, hint): (&[&str], _) = if confined {
        (&REFUSED, HOW_TO_ASK)
    } else {
        (&NOT_ALLOWED, HOW_TO_ALLOW)
    };
    // `2>&1` puts the errors into the output. A command that went well may just print such a number.
    let failed = result["exitCode"] != 0;
    let said = |stream: &str| {
        let text = result[stream].as_str().unwrap_or_default().to_lowercase();
        (failed || stream == "stderr") && signs.iter().any(|code| text.contains(code))
            || confined && failed && text.contains("operation not permitted")
    };
    if said("stderr") || said("stdout") {
        let stderr = result["stderr"].as_str().unwrap_or_default();
        result["stderr"] = format!("{stderr}{hint}").into();
    }
}

impl App {
    /// The Orbis are processes on the Mac this server runs on.
    pub fn on_mac(&self) -> bool {
        self.pc.kind == Kind::Mac
    }

    pub fn missing(&self, what: Missing) -> ApiError {
        let (de, en) = what.text();
        ApiError::coded(StatusCode::CONFLICT, what.code(), self.tr(de, en))
    }

    /// On a Mac OrbitBot never pays, so it keeps no payment card either: one less secret that other
    /// programs of this user could look for.
    pub fn refuse_card_data(&self, kind: &str) -> Result<(), ApiError> {
        if self.on_mac() && kind == "payment_card" {
            return Err(self.missing(Missing::CardData));
        }
        Ok(())
    }

    /// Straight on a Mac no Orbi runs without its full rules: they lie in the app, and the user may have
    /// moved or replaced it since this server started. The next start of the app has the new place.
    pub fn prompts_there(&self) -> Result<(), String> {
        if !self.on_mac() {
            return Ok(());
        }
        self.prompts.complete().map_err(|e| {
            warn!(
                "prompt",
                "The prompts of the app are gone, no Orbi runs: {e}"
            );
            crate::errors::APP_MOVED.into()
        })
    }

    /// `Err` for a route that does not exist straight on a Mac.
    pub fn refuse_route(&self, method: &Method, path: &str) -> Result<(), ApiError> {
        match missing_route(method, path) {
            Some(what) if self.on_mac() => Err(self.missing(what)),
            _ => Ok(()),
        }
    }

    /// The bytes of the file `stored` in an Orbi's attachment folder, which the Orbi can write: never
    /// through a link, at most `attachments::MAX_BYTES`. On a Mac it is read as the Orbi, so even a
    /// trick this check does not know delivers only what the Orbi may read anyway. Blocks.
    pub fn read_attachment(&self, bot_id: &str, stored: &str) -> std::io::Result<Vec<u8>> {
        if self.on_mac() {
            crate::attachments::file_name(stored).map_err(std::io::Error::other)?;
            let file = self.pc.mac.orbi(bot_id).join("attachments").join(stored);
            return self
                .pc
                .read_as(bot_id, &file.to_string_lossy(), PLAIN_FILE)
                .map_err(std::io::Error::other);
        }
        let dir = self.attachment_dir(bot_id);
        crate::attachments::ensure_dir(&dir)?;
        crate::attachments::read_plain(&dir, stored)
    }

    /// The SHA-1 of the plain files in an uploaded folder, read as the Orbi.
    pub fn folder_hashes_on_mac(&self, bot_id: &str, folder: &str) -> Vec<String> {
        let path = self.pc.mac.orbi(bot_id).join("attachments").join(folder);
        let listed = self.pc.read_as(bot_id, &path.to_string_lossy(), HASHES);
        String::from_utf8_lossy(&listed.unwrap_or_default())
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .map(|sha1| sha1.trim_start_matches('\\').to_string())
            .filter(|sha1| sha1.len() == 40)
            .collect()
    }

    /// `risk` as a card that always comes, when the action leaves the sandbox of a Mac. On every
    /// other computer the user's Mac is behind the app's own bridge, which confines nothing: there
    /// only what asks in every mode gets the card (`Escape::every_mode`).
    pub fn escape_risk(&self, risk: Risk, escape: Option<Escape>, what: &str) -> Risk {
        let escape = escape.filter(|escape| self.on_mac() || escape.every_mode());
        crate::approvals::with_escape(risk, escape, what)
    }

    /// Which folders of OrbitBot are closed for this Orbi and which are its own. `None` on every
    /// other computer.
    pub fn mac_folders(&self, bot_id: &str, cwd: Option<&str>) -> Option<MacFolders> {
        if !self.on_mac() {
            return None;
        }
        let roots = &self.pc.mac;
        let text = |path: &Path| path.display().to_string();
        let orbi = roots.orbi(bot_id);
        Some(MacFolders {
            closed: vec![text(&roots.data), text(&roots.tmp)],
            open: vec![
                text(&orbi),
                text(&roots.tmp.join(bot_id)),
                text(&roots.programs),
                text(&roots.data.join("prompts")),
                text(&self.cfg.prompts_dir),
            ],
            home: text(&orbi.join("home")),
            cwd: cwd.map_or_else(|| self.pc.run_workspace(bot_id), str::to_string),
            exact: false,
        })
    }

    /// Where replacing something needs no copy and no card: the Orbis' own work, downloads and
    /// temporary folders.
    pub fn free_folders(&self) -> Vec<String> {
        let mut free = self.own_files();
        free.extend(crate::approvals::FREE_FOLDERS.map(str::to_string));
        free
    }

    /// Where the Orbis keep their own work on this Mac.
    pub fn own_files(&self) -> Vec<String> {
        if !self.on_mac() {
            return Vec::new();
        }
        let roots = &self.pc.mac;
        [roots.data.join("orbis"), roots.tmp.clone()]
            .iter()
            .map(|path| format!("{}/", path.display()))
            .collect()
    }

    /// The folders whose files a text of this Orbi can name (`chat::files::sandbox_paths`).
    pub fn own_folders(&self, bot_id: &str) -> Vec<String> {
        if !self.on_mac() {
            return crate::chat::files::CONTAINER.map(String::from).to_vec();
        }
        let orbi = self.pc.mac.orbi(bot_id);
        let slash = |path: &Path| format!("{}/", path.display());
        let mut roots: Vec<String> = ["workspace", "attachments", "tmp"]
            .iter()
            .map(|name| slash(&orbi.join(name)))
            .collect();
        roots.push(slash(&self.pc.mac.tmp.join(bot_id)));
        roots
    }
}

/// Stands in for the macOS sandbox in unit tests. It protects nothing: programs start as the test's
/// user, so what these tests prove about reading holds without any help from the sandbox.
#[cfg(test)]
pub mod test_jail {
    use crate::computer::{Computer, Jail, MacRoots, Profile};
    use crate::runner::{App, test_app_on, test_dir};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;

    /// A Mac that says of every file a command would replace: it is there and can be kept.
    pub fn keeping_mac(app: &App) {
        use std::io::{Read, Write};
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("m.sock")).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
                loop {
                    let text = String::from_utf8_lossy(&data);
                    if text.split_once("\r\n\r\n").is_some_and(|(_, body)| {
                        serde_json::from_str::<serde_json::Value>(body).is_ok()
                    }) {
                        break;
                    }
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                        _ => break,
                    }
                }
                let answer = serde_json::json!({"exitCode": 0, "stdout": ""}).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
    }

    #[derive(Debug)]
    pub struct NoJail {
        roots: MacRoots,
        /// `<dir>/<name>` runs instead of the program `name`.
        programs: PathBuf,
    }

    impl Jail for NoJail {
        fn command(
            &self,
            profile: Profile<'_>,
            bot: Option<&str>,
            bin: &str,
            args: &[String],
            env: &[(String, String)],
        ) -> Result<Command, String> {
            let own = self.programs.join(bin);
            let mut c = Command::new(if own.exists() { own } else { bin.into() });
            c.env_clear().env("PATH", "/usr/bin:/bin");
            if let Some(bot) = bot {
                c.env("HOME", self.roots.orbi(bot).join("home"));
                c.env("TMPDIR", self.roots.tmp.join(bot));
            }
            if let Profile::Oneshot { dir, home } = profile {
                c.env("HOME", home.unwrap_or(dir));
            }
            c.args(args).envs(env.iter().map(|(k, v)| (k, v)));
            Ok(c)
        }
        fn prepare(&self, bot: &str) -> Result<(), String> {
            for dir in [
                self.roots.orbi(bot).join("home"),
                self.roots.orbi(bot).join("workspace"),
                self.roots.tmp.join(bot),
            ] {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        fn read(&self, bot: &str, path: &str, script: &str) -> Result<Vec<u8>, String> {
            let max = (crate::attachments::MAX_BYTES + 1).to_string();
            let args = ["-c", script, "sh", path, &max].map(String::from);
            let out = self
                .command(Profile::Orbi, Some(bot), "sh", &args, &[])?
                .output()
                .map_err(|e| e.to_string())?;
            if out.status.success() {
                Ok(out.stdout)
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            }
        }
        fn stop(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn stop_all(&self) -> Result<(), String> {
            Ok(())
        }
        fn end_oneshot(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn pause(&self, _: &str, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    /// An app straight on a Mac, its folder (with every link resolved) and the folder for the
    /// programs it starts.
    /// A Mac that really runs what the server asks before a command: the reading and the looking,
    /// with zsh where there is one, in `home` as its home folder. Never the command itself.
    pub fn real_mac(app: &App, home: &std::path::Path) {
        use std::io::{Read, Write};
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("m.sock")).unwrap();
        let home = home.to_path_buf();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
                let body = loop {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                        _ => break None,
                    }
                    let text = String::from_utf8_lossy(&data);
                    if let Some(body) = text.split_once("\r\n\r\n").map(|(_, body)| body)
                        && let Ok(body) = serde_json::from_str::<serde_json::Value>(body)
                    {
                        break Some(body);
                    }
                };
                let Some(body) = body else { continue };
                let shell = if std::path::Path::new("/bin/zsh").exists() {
                    "/bin/zsh"
                } else {
                    "/bin/sh"
                };
                let cwd = body["cwd"].as_str().map_or(home.clone(), Into::into);
                let out = std::process::Command::new(shell)
                    .args(["-c", body["command"].as_str().unwrap_or_default()])
                    .env("HOME", &home)
                    .env("ZDOTDIR", &home)
                    .current_dir(cwd)
                    .output()
                    .unwrap();
                let answer = serde_json::json!({
                    "exitCode": out.status.code(),
                    "stdout": String::from_utf8_lossy(&out.stdout),
                })
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
    }

    pub fn mac_app() -> (Arc<App>, PathBuf, PathBuf) {
        mac_app_in(test_dir().canonicalize().unwrap())
    }

    pub fn mac_app_in(dir: PathBuf) -> (Arc<App>, PathBuf, PathBuf) {
        let (data, programs) = (dir.join("data"), dir.join("bin"));
        std::fs::create_dir_all(&programs).unwrap();
        let roots = MacRoots::open(&data, &dir.join("programs"), &dir.join("t")).unwrap();
        let jail = NoJail {
            roots: roots.clone(),
            programs: programs.clone(),
        };
        let pc = Computer::parse("mac", dir.display().to_string(), PathBuf::new(), 0)
            .unwrap()
            .with_mac(roots)
            .with_jail(Arc::new(jail));
        (test_app_on(data, pc), dir, programs)
    }
}

#[cfg(test)]
mod tests {
    use super::test_jail::{mac_app, mac_app_in};
    use super::token::{TokenFile, sweep};
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn the_token_file_is_for_this_user_only_and_goes_with_the_run() {
        let dir = crate::runner::test_dir();
        let file = TokenFile::write(dir.clone(), "secret").unwrap();
        let path = file.path();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        let other = TokenFile::write(dir.clone(), "second").unwrap();
        assert_ne!(other.path(), path);
        drop(file);
        assert!(!path.exists());
        assert!(other.path().exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_planted_link_never_gets_the_token_and_is_never_emptied() {
        let dir = crate::runner::test_dir();
        let (orbi, outside) = (dir.join("bots/ab"), dir.join("outside"));
        std::fs::create_dir_all(&orbi).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("mine.token"), "keep").unwrap();
        symlink(&outside, orbi.join("run")).unwrap();
        sweep(&dir.join("bots"));
        assert!(outside.join("mine.token").exists());
        let file = TokenFile::write(orbi.clone(), "secret").unwrap();
        assert!(!orbi.join("run").is_symlink());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
        // The Orbi swaps the folder while it runs: the end of the run touches nothing outside.
        std::fs::rename(orbi.join("run"), orbi.join("old")).unwrap();
        symlink(&outside, orbi.join("run")).unwrap();
        drop(file);
        assert!(outside.join("mine.token").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_start_after_a_crash_removes_the_tokens_left_behind() {
        let dir = crate::runner::test_dir();
        let bots = dir.join("bots");
        sweep(&bots); // no Orbi yet
        std::fs::create_dir_all(bots.join("ab")).unwrap();
        std::fs::create_dir_all(bots.join("cd")).unwrap();
        let left = TokenFile::write(bots.join("ab"), "secret").unwrap();
        let path = left.path();
        std::mem::forget(left); // the server was killed
        std::fs::write(bots.join("ab/run/notes.txt"), "the Orbi's own").unwrap();
        sweep(&bots);
        assert!(!path.exists());
        assert!(bots.join("ab/run/notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn until(what: &str, mut done: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(20), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what}"));
    }

    /// Runs one turn with a stand-in for `claude` that notes its environment.
    async fn run_once(app: &Arc<App>, programs: &Path, dir: &Path) -> String {
        let claude = programs.join("claude");
        let script = format!(
            "#!/bin/sh\nenv > '{0}/env'\n[ -z \"${{ORBITBOT_TOKEN_FILE-}}\" ] || cp \"$ORBITBOT_TOKEN_FILE\" '{0}/token'\nprintf '%s\\n' '{{\"type\":\"result\",\"is_error\":false}}'\n",
            dir.display()
        );
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let msg = app
            .db
            .add_message(&bot.id, "user", "Hallo", None, false, Some("queued"))
            .unwrap();
        app.enqueue(msg.clone());
        until("the turn ends", || {
            app.db.message(msg.id).unwrap().status.as_deref() == Some("done")
        })
        .await;
        bot.id
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_on_a_mac_gets_its_token_in_a_file_and_no_secret_in_the_environment() {
        let (app, dir, programs) = mac_app();
        let bot = run_once(&app, &programs, &dir).await;
        let env = std::fs::read_to_string(dir.join("env")).unwrap();
        let token = std::fs::read_to_string(dir.join("token")).unwrap();
        assert_eq!(token.len(), 48, "{env}");
        assert!(!env.contains(&token), "{env}");
        assert!(!env.contains("ORBITBOT_TOKEN="), "{env}");
        assert!(env.contains("ORBITBOT_SCREEN_MODE=none"), "{env}");
        assert!(env.contains("ORBITBOT_URL=unix:"), "{env}");
        assert!(!env.contains(&app.cfg.vault_key), "{env}");
        // The run is over: the file is gone and the token opens nothing.
        let run = app.pc.mac.orbi(&bot).join("run");
        until("the token file goes", || {
            std::fs::read_dir(&run).unwrap().count() == 0
        })
        .await;
        assert_eq!(app.caller(&token), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_orbi_runs_on_a_mac_while_the_prompts_of_the_app_are_gone() {
        let dir = crate::runner::test_dir().canonicalize().unwrap();
        let prompts = dir.join("data/prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        std::fs::write(prompts.join("CORE.md"), "Du bist {{BOT_NAME}}.").unwrap();
        let (app, dir, programs) = mac_app_in(dir);
        assert_eq!(app.prompts_there(), Ok(()));
        // The user moves the app into another folder while the server runs.
        std::fs::rename(&prompts, dir.join("moved")).unwrap();
        assert!(app.prompts_there().is_err());

        let claude = programs.join("claude");
        let script = format!("#!/bin/sh\ntouch '{}/started'\n", dir.display());
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let msg = app
            .db
            .add_message(&bot.id, "user", "Hallo", None, false, Some("queued"))
            .unwrap();
        app.enqueue(msg.clone());
        until("the turn ends", || {
            let status = app.db.message(msg.id).unwrap().status;
            !matches!(status.as_deref(), Some("queued" | "running"))
        })
        .await;
        assert!(!dir.join("started").exists());
        let said = app.db.messages_page(&bot.id, None, 10, None);
        let said: Vec<_> = said.into_iter().map(|m| m.text).collect();
        let moved = |text: &String| text.contains("OrbitBot wurde verschoben");
        assert!(said.iter().any(moved), "{said:?}");

        // Elsewhere the prompts lie beside the server: nothing changes there.
        let other = crate::runner::test_dir();
        std::fs::create_dir_all(other.join("prompts")).unwrap();
        let local = crate::runner::test_app_on(
            other,
            crate::computer::Computer::parse("local", dir.display().to_string(), PathBuf::new(), 0)
                .unwrap(),
        );
        assert_eq!(local.prompts_there(), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A command server that leaves a trace as soon as it is started.
    fn tracing_server(dir: &Path) -> (serde_json::Value, PathBuf) {
        let trace = dir.join("started");
        let body = serde_json::json!({
            "name": "eigen", "kind": "command", "command": "/usr/bin/touch",
            "args": [trace.display().to_string()],
        });
        (body, trace)
    }

    #[tokio::test]
    async fn no_way_adds_a_plugin_that_starts_a_program_on_a_mac() {
        let (app, dir, _) = mac_app();
        let (body, trace) = tracing_server(&dir);
        // The handler behind the app and behind `botctl app POST /mcp`.
        let refused =
            crate::add_mcp_server(axum::extract::State(app.clone()), axum::Json(body.clone()))
                .await
                .err()
                .unwrap();
        assert_eq!(refused.status, StatusCode::CONFLICT);
        assert_eq!(refused.code, "mac_no_command_servers");
        assert!(app.db.mcp_servers().is_empty());
        assert!(!trace.exists());
        // One with a web address stays possible, and every other computer keeps both.
        let https = serde_json::json!({"name": "web", "url": "https://example.com/mcp"});
        assert!(app.add_mcp_server(&https).is_ok());
        assert!(crate::runner::test_app().add_mcp_server(&body).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stored_plugin_that_starts_a_program_never_starts_on_a_mac() {
        let use_it = async |app: &Arc<App>| {
            let app = app.clone();
            tokio::task::spawn_blocking(move || {
                [
                    app.plugin_tools("eigen"),
                    app.execute_plugin("mcp__eigen__x", &serde_json::json!({}), None),
                ]
                .map(|result| result.err().map(|error| error.code))
            })
            .await
            .unwrap()
        };
        let status =
            |app: &Arc<App>| app.plugin_detail("eigen").unwrap()["connectionStatus"].clone();
        // On another computer the same server does start, so the trace below means something.
        let other = crate::runner::test_app();
        let (body, trace) = tracing_server(&other.cfg.data_dir);
        let stored = other.add_mcp_server(&body).unwrap();
        assert_eq!(status(&other), "connected");
        use_it(&other).await;
        assert!(trace.exists());

        // The database moved to a Mac.
        let (app, dir, programs) = mac_app();
        let trace = dir.join("started");
        let mut moved = stored;
        moved.args = vec![trace.display().to_string()];
        app.db.put_mcp_server(&moved).unwrap();
        run_once(&app, &programs, &dir).await;
        let refused = Some("mac_no_command_servers");
        assert_eq!(use_it(&app).await, [refused, refused]);
        assert!(!trace.exists());
        // It stays in the list, not as connected, and the user can remove it.
        assert_eq!(status(&app), "none");
        assert!(app.delete_mcp_server(&moved.id).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_way_out_of_the_sandbox_follows_the_mode_on_a_mac_and_changes_nothing_elsewhere() {
        use crate::approval_review::ApprovalMode;
        use crate::approval_review::fake::{self, FakeReviewer};
        let (mac, dir, _) = mac_app();
        let other = crate::runner::test_app();
        let words = "Mach open /tmp/x.command und launchctl load x.plist";
        for command in [
            "open /tmp/x.command",
            "osascript /tmp/x.scpt",
            "launchctl load x.plist",
            "echo x >> ~/.zshrc",
            "tmux send-keys x Enter",
        ] {
            let risk = Box::pin(crate::mac_run_risk(&mac, command, None))
                .await
                .unwrap();
            let Risk::Ask { kind, text, .. } = &risk else {
                panic!("{command}: free");
            };
            assert!(kind.starts_with("mac_escape:"), "{command}: {kind}");
            assert!(text.contains("ohne den Schutz von OrbitBot"), "{text}");
            let orbi = |mode| {
                let bot = mac.db.create_bot("Orbi", None, "claude", None, None, true);
                mac.db.set_new_approval_mode(&bot.id, mode).unwrap();
                bot.id
            };
            // "Nachfragen": no rule and none of the user's words waive it.
            let asking = orbi(ApprovalMode::Ask);
            mac.db
                .add_approval_rule("system", "allow", None, None)
                .unwrap();
            assert!(mac.must_ask(&asking, &risk), "{command}");
            assert_eq!(mac.allowed_without_card(&asking, &risk, words), None);
            assert!(!mac.mode_allows(&asking, &risk).await);
            // What stays on or types into a shell asks in "Alles erlauben" and "Auto" too.
            let every = crate::approvals::asks_in_every_mode(&risk);
            assert_eq!(
                every,
                command != "osascript /tmp/x.scpt",
                "{command}: {kind}"
            );
            let all = orbi(ApprovalMode::All);
            assert_eq!(mac.mode_allows(&all, &risk).await, !every, "{command}");
            let auto = orbi(ApprovalMode::Auto);
            fake::set(&mac, FakeReviewer::says(r#"{"decision":"ask"}"#));
            assert!(!mac.mode_allows(&auto, &risk).await, "{command}");
            let auto = orbi(ApprovalMode::Auto);
            fake::set(&mac, FakeReviewer::allow());
            assert_eq!(mac.mode_allows(&auto, &risk).await, !every, "{command}");
            // Without a sandbox of its own (the app's bridge) only those ask for the way out.
            let same = Box::pin(crate::mac_run_risk(&other, command, None))
                .await
                .unwrap();
            assert_eq!(
                matches!(&same, Risk::Ask { kind, .. } if kind.starts_with("mac_escape:")),
                every,
                "{command}"
            );
        }
        // The folder a command runs in says where a plain file name lands.
        let inside = Box::pin(crate::mac_run_risk(
            &mac,
            "touch x.plist",
            Some("~/Library/LaunchAgents"),
        ))
        .await
        .unwrap();
        assert!(matches!(inside, Risk::Ask { kind, .. } if kind.starts_with("mac_escape:")));
        assert_eq!(
            Box::pin(crate::mac_run_risk(&mac, "ls ~/Downloads", None))
                .await
                .unwrap(),
            Risk::Free
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_orbi_on_a_mac_is_kept_out_of_the_server_and_the_other_orbis() {
        let (app, dir, _) = mac_app();
        let folders = app.mac_folders("ab", None).unwrap();
        let data = app.pc.mac.data.display().to_string();
        let tmp = app.pc.mac.tmp.display().to_string();
        for command in [
            format!("cat {data}/orbitbot.sqlite"),
            format!("cat {}", data.to_uppercase()),
            format!("ls {data}/bots/cd"),
            format!("ls {tmp}/cd"),
            "cat ../../cd/MEMORY.md".into(),
            "cat ~/../../../login.key".into(),
        ] {
            assert!(folders.shuts_command(&command), "{command}");
        }
        for command in [
            format!("ls {data}/bots/ab/workspace {tmp}/ab {data}/prompts"),
            "cat ~/.claude/x ../MEMORY.md".into(),
        ] {
            assert!(!folders.shuts_command(&command), "{command}");
        }
        assert!(crate::runner::test_app().mac_folders("ab", None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn save(app: &App, name: &str, kind: &str, values: serde_json::Value) -> String {
        app.vault
            .save(&app.db, None, name, kind, &values)
            .unwrap()
            .id
    }

    fn address(app: &App) {
        let values = serde_json::json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"});
        save(app, "Zuhause", "address", values);
    }

    /// The last card of this kind in the chat of the Orbi.
    fn card(app: &App, bot: &str, kind: &str) -> Option<serde_json::Value> {
        let messages = app.db.messages_page(bot, None, 60, None);
        let mut cards = messages.into_iter().filter_map(|message| message.card);
        cards.rfind(|card| card["kind"] == kind)
    }

    /// A new order of an Orbi whose turns end at once, waiting on its pay card.
    async fn ordered(app: &Arc<App>) -> (String, String) {
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let wish = serde_json::json!({
            "checkoutUrl": "https://shop.example/kaffee",
            "items": [{"name": "Kaffeebohnen", "qty": 1}],
            "totalCents": 1290, "idemKey": "a"
        });
        let reply = crate::shop::order::create(app, &bot, &wish).await.unwrap();
        assert_eq!(reply["status"], "pending");
        (bot, reply["orderId"].as_str().unwrap().to_string())
    }

    const CARD: &str =
        r#"{"number":"4242 4242 4242 4242","expiry":"12/40","cvc":"123","holder":"Anna"}"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn on_a_mac_the_user_pays_in_the_browser_and_says_when_it_is_done() {
        use crate::shop::{pay_a, pay_b};
        use serde_json::json;
        let (app, dir, _) = mac_app();
        address(&app);
        // From an earlier kind of server: never offered here.
        let values = json!({"number": "4242424242424242", "expiry": "12/40", "holder": "Anna"});
        let kept = save(&app, "Karte", "payment_card", values);
        let (bot, id) = ordered(&app).await;
        let shown = card(&app, &bot, "payCard").unwrap();
        assert_eq!(shown["status"], "pending");
        assert_eq!(shown["shop"], app.db.order(&id).unwrap().shop_name);
        assert_eq!(shown["totalCents"], 1290);
        assert_eq!(shown["url"], "https://shop.example/kaffee");
        assert!(shown["savedCard"].is_null() && shown["savedCards"].is_null());

        // Card data is refused in every form, and nothing is spent by trying.
        let typed: serde_json::Value = serde_json::from_str(CARD).unwrap();
        for body in [
            json!({"totalCents": 1290}),
            json!({"totalCents": 1290, "card": typed}),
            json!({"totalCents": 1290, "self": true, "card": typed}),
            json!({"totalCents": 1290, "self": true, "savedCard": kept}),
            json!({"totalCents": 1290, "self": "true"}),
        ] {
            let refused = pay_b::pay(&app, &id, &body).await.err().unwrap();
            assert_eq!(refused.code, "mac_pay_yourself", "{body}");
        }
        let other = json!({"totalCents": 1, "self": true});
        let refused = pay_b::pay(&app, &id, &other).await.err().unwrap();
        assert_eq!(refused.code, "price_mismatch");
        assert_eq!(app.db.order(&id).unwrap().status, "awaiting_approval");

        let click = json!({"totalCents": 1290, "self": true});
        let answer = pay_b::pay(&app, &id, &click).await.unwrap();
        assert_eq!(answer, json!({"status": "paying"}));
        assert_eq!(card(&app, &bot, "payCard").unwrap()["status"], "paying");
        let turn = card(&app, &bot, "handoff").unwrap();
        assert_eq!(turn["options"], json!(["Erledigt", "Gerade nicht"]));
        assert_eq!(turn["screen"], false);
        assert_eq!(
            turn["question"],
            "Bezahl bei shop.example im Browser. Prüf: Gesamt 12,90 € bei shop.example. Tipp danach auf Erledigt."
        );
        assert!(!app.queue_state(&bot).0, "the Orbi can go on talking");
        assert!(pay_b::pay(&app, &id, &click).await.is_err());

        // OrbitBot restarts while the user is at the shop: the order still waits for them.
        pay_a::sweep(&app);
        assert_eq!(app.db.order(&id).unwrap().status, "paying");

        app.pretend_run(&bot); // the Orbi reports in its turn, not after it
        pay_a::handoff_answered(&app, &bot, &id, true);
        assert_eq!(card(&app, &bot, "payCard").unwrap()["status"], "confirming");
        let told = app.db.last_message(&bot, "event").unwrap().text;
        assert!(told.contains("paid --total 1290"), "{told}");
        assert!(!told.contains("Lies die"), "{told}");
        let done = json!({"status": "paid", "totalCents": 1290});
        pay_a::claim(&app, &bot, &id, &done).await.unwrap();
        assert_eq!(app.db.order(&id).unwrap().status, "paid");
        assert_eq!(card(&app, &bot, "payCard").unwrap()["status"], "paid");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The turns of this Orbi end without a word about the order.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_order_the_orbi_never_reports_is_asked_for_once_and_then_unconfirmed() {
        use crate::shop::{order, pay_a, pay_b};
        use serde_json::json;
        let (app, dir, _) = mac_app();
        address(&app);
        let (bot, id) = ordered(&app).await;
        let click = json!({"totalCents": 1290, "self": true});
        pay_b::pay(&app, &id, &click).await.unwrap();
        // A turn that ends while the user still pays asks for nothing.
        pay_a::after_turn(&app, &bot, crate::db::now(), false);
        assert!(app.db.last_message(&bot, "event").is_none());
        pay_a::handoff_answered(&app, &bot, &id, true);
        until("the order is no longer being paid", || {
            app.db.order(&id).unwrap().status != "paying"
        })
        .await;
        until("the Orbi is quiet", || {
            app.queue_state(&bot) == (false, false, 0)
        })
        .await;

        // Never booked, and the Orbi was asked exactly once.
        let left = app.db.order(&id).unwrap();
        assert_eq!(left.status, "unknown");
        assert!(left.error.unwrap().contains("im Shop nachsehen"));
        assert_eq!(card(&app, &bot, "payCard").unwrap()["status"], "unknown");
        let events = app.db.messages_page(&bot, None, 80, None);
        let told = |words: &str| {
            events
                .iter()
                .filter(|m| m.role == "event" && m.text.contains(words))
                .count()
        };
        assert_eq!(
            (told("auf Erledigt getippt: "), told("noch nicht gemeldet")),
            (1, 1)
        );
        assert_eq!(told("ist nicht bestätigt"), 1);

        // Something else may be bought at once, the same thing only when the user asks for it again.
        let wish = |name: &str, key: &str| {
            json!({"checkoutUrl": "https://shop.example/kaffee",
                "items": [{"name": name, "qty": 1}], "totalCents": 1290, "idemKey": key})
        };
        let again = order::create(&app, &bot, &wish("Kaffeebohnen", "c"))
            .await
            .unwrap_err();
        assert!(again.error.contains("nicht nochmal"), "{}", again.error);
        assert_eq!(
            order::create(&app, &bot, &wish("Tee", "d")).await.unwrap()["status"],
            "pending"
        );
        // The report comes too late: nothing is booked by it.
        let late = json!({"status": "paid", "totalCents": 1290});
        assert!(pay_a::claim(&app, &bot, &id, &late).await.is_err());
        assert_eq!(app.db.order(&id).unwrap().status, "unknown");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        app.db
            .add_message(
                &bot,
                "user",
                "War nicht drin, bestell die Bohnen neu",
                None,
                false,
                None,
            )
            .unwrap();
        assert_eq!(
            order::create(&app, &bot, &wish("Kaffeebohnen", "c"))
                .await
                .unwrap()["status"],
            "pending"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The user stopped the Orbi: it is not set to work again, and the order still ends.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stopped_turn_ends_the_order_without_waking_the_orbi() {
        use crate::shop::{pay_a, pay_b};
        let (app, dir, _) = mac_app();
        address(&app);
        let (bot, id) = ordered(&app).await;
        let click = serde_json::json!({"totalCents": 1290, "self": true});
        pay_b::pay(&app, &id, &click).await.unwrap();
        app.pretend_run(&bot);
        pay_a::handoff_answered(&app, &bot, &id, true);
        let told = app.db.last_message(&bot, "event").unwrap();
        // The [event] still waits: whatever turn ended here was not about the order.
        pay_a::after_turn(&app, &bot, crate::db::now(), true);
        assert_eq!(app.db.order(&id).unwrap().status, "paying");
        app.db.set_status(told.id, "done").unwrap();
        pay_a::after_turn(&app, &bot, crate::db::now(), true);
        assert_eq!(app.db.order(&id).unwrap().status, "unknown");
        assert_eq!(app.db.last_message(&bot, "event").unwrap().id, told.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two shops, two pay cards. The link opens the shop before the server is asked, and the user's
    /// browser keeps both pages: refusing the second one would only leave it without "Erledigt".
    #[tokio::test(flavor = "multi_thread")]
    async fn on_a_mac_two_shops_can_be_paid_side_by_side() {
        use crate::shop::pay_b;
        let (app, dir, _) = mac_app();
        address(&app);
        let (bot, first) = ordered(&app).await;
        let wish = serde_json::json!({
            "checkoutUrl": "https://other.example/tee",
            "items": [{"name": "Tee", "qty": 1}],
            "totalCents": 1290, "idemKey": "b"
        });
        let reply = crate::shop::order::create(&app, &bot, &wish).await.unwrap();
        let click = serde_json::json!({"totalCents": 1290, "self": true});
        for id in [&*first, reply["orderId"].as_str().unwrap()] {
            pay_b::pay(&app, id, &click).await.unwrap();
            assert_eq!(app.db.order(id).unwrap().status, "paying");
            assert_eq!(card(&app, &bot, "handoff").unwrap()["orderId"], id);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn gerade_nicht_on_a_mac_ends_the_order() {
        use crate::shop::{pay_a, pay_b};
        let (app, dir, _) = mac_app();
        address(&app);
        let (bot, id) = ordered(&app).await;
        let click = serde_json::json!({"totalCents": 1290, "self": true});
        pay_b::pay(&app, &id, &click).await.unwrap();
        pay_a::handoff_answered(&app, &bot, &id, false);
        assert_eq!(app.db.order(&id).unwrap().status, "cancelled");
        assert_eq!(card(&app, &bot, "payCard").unwrap()["status"], "cancelled");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cards_and_purchase_rights_are_refused_on_a_mac_only() {
        use axum::{Json, extract::State};
        use serde_json::json;
        let (mac, dir, _) = mac_app();
        let other = crate::runner::test_app();
        let values: serde_json::Value = serde_json::from_str(CARD).unwrap();
        let entry = json!({"name": "Karte", "kind": "payment_card", "values": values});
        let refused = crate::save_secret(State(mac.clone()), Json(entry.clone())).await;
        assert_eq!(refused.err().unwrap().code, "mac_pay_yourself");
        assert!(mac.db.vault_entries().is_empty());
        assert!(
            crate::save_secret(State(other.clone()), Json(entry))
                .await
                .is_ok()
        );
        for app in [&mac, &other] {
            let bot = app
                .db
                .create_bot("Orbi", None, "claude", None, None, true)
                .id;
            let form = app.secret_form(&bot, "Neue Karte", "payment_card");
            assert_eq!(form.is_err(), app.on_mac());
            let code = |result: Result<serde_json::Value, ApiError>| result.err().unwrap().code;
            let grant = crate::shop::grant::create_for_user(app, "r", &json!({}));
            assert_eq!(code(grant) == "mac_no_grants", app.on_mac());
            let grant = crate::shop::grant::request(app, &bot, &json!({})).await;
            assert_eq!(code(grant) == "mac_no_grants", app.on_mac());
        }
        // The other computer still offers its saved card, and never a way to pay alone.
        address(&other);
        let (bot, id) = ordered(&other).await;
        let shown = card(&other, &bot, "payCard").unwrap();
        assert!(shown["savedCard"].is_object() && shown["url"].is_null());
        let click = json!({"totalCents": 1290, "self": true});
        assert!(crate::shop::pay_b::pay(&other, &id, &click).await.is_err());
        assert_eq!(other.db.order(&id).unwrap().status, "awaiting_approval");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn teaching_and_1password_are_off_on_a_mac_with_a_sentence_in_both_languages() {
        let (app, dir, _) = mac_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let refused = crate::teach::start(&app, &bot, "x").await.err().unwrap();
        assert_eq!(refused.code, "teach_needs_screen");
        assert_eq!(refused.error, app.missing(Missing::Teach).error);
        // A token from an earlier kind of server is not used.
        save(
            &app,
            crate::onepassword::TOKEN_SECRET,
            "api_key",
            serde_json::json!({"value": "ops_x"}),
        );
        assert!(matches!(
            app.onepassword_state(),
            crate::onepassword::OpState::NoToken
        ));
        assert!(!app.speech());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_on_a_mac_refuses_a_secret_in_its_environment() {
        let start = |computer: &'static str, name: &'static str| {
            super::no_secret_in(&|key| match key {
                "COMPUTER" => Some(computer.to_string()),
                key if key == name => Some("x".to_string()),
                _ => None,
            })
        };
        for name in ["AUTH_PASSWORD", "ORBITBOT_VAULT_KEY"] {
            let refused = start("mac", name).unwrap_err();
            assert!(refused.contains(name), "{refused}");
            for other in ["local", "docker", "ssh://x@y"] {
                assert!(start(other, name).is_ok(), "{other}");
            }
        }
        assert!(start("mac", "TZ").is_ok());
    }

    #[test]
    fn a_program_that_gets_a_secret_runs_as_the_orbi_that_asked() {
        let (app, dir, _) = mac_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let none = Path::new("");
        app.pc
            .prepare_run(&bot, "claude", none, none, None, Duration::ZERO, &[])
            .unwrap();
        save(
            &app,
            "dienst",
            "api_key",
            serde_json::json!({"value": "wert-123"}),
        );
        let command = ["sh", "-c", "echo $HOME; echo $K"].map(String::from);
        let out = app.secret_run(&bot, "dienst", "K", &command).unwrap();
        let out = out["output"].as_str().unwrap();
        // The home of this Orbi comes from the jail, and the value never comes back.
        let home = app.pc.mac.orbi(&bot).join("home").display().to_string();
        assert!(out.contains(&home), "{out}");
        assert!(!out.contains("wert-123"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_prompts_know_that_this_is_a_mac() {
        let (app, dir, _) = mac_app();
        assert_eq!(
            app.library_features(),
            [crate::prompt::MAC, crate::prompt::TOPIC]
        );
        let hint =
            |app: &App| app.wish_modules_here("Ich zeig dir, wie das geht", false)[0].clone();
        assert_eq!(hint(&app).0, "lernen");
        assert!(hint(&app).1.contains("gehen auf diesem Mac nicht"));
        let other = crate::runner::test_app();
        assert!(!other.library_features().contains(&crate::prompt::MAC));
        assert_eq!(
            other.wish_modules_here("Ich zeig dir, wie das geht", false),
            crate::prompt::wish_modules("Ich zeig dir, wie das geht")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_an_orbi_is_read_only_when_it_is_really_there() {
        let (app, dir, _) = mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let files = app.attachment_dir(&bot.id);
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("a b.txt"), "mine").unwrap();
        assert_eq!(app.read_attachment(&bot.id, "a b.txt").unwrap(), b"mine");

        let secret = app.cfg.data_dir.join("login.key");
        std::fs::write(&secret, "SECRET").unwrap();
        symlink(&secret, files.join("link.txt")).unwrap();
        std::fs::create_dir(files.join("folder")).unwrap();
        for bad in ["link.txt", "folder", "missing", "../../../login.key", ".."] {
            assert!(app.read_attachment(&bot.id, bad).is_err(), "{bad}");
        }
        // The whole folder swapped for a link to one of the server.
        std::fs::remove_dir_all(&files).unwrap();
        symlink(&app.cfg.data_dir, &files).unwrap();
        assert!(app.read_attachment(&bot.id, "login.key").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_of_an_orbi_is_packed_and_hashed_without_following_links() {
        let (app, dir, _) = mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let folder = app.attachment_dir(&bot.id).join("f1");
        std::fs::create_dir_all(folder.join("Steuer")).unwrap();
        std::fs::write(folder.join("Steuer/a'b \"c\".txt"), "x").unwrap();
        std::fs::write(app.cfg.data_dir.join("login.key"), "SECRET").unwrap();
        symlink(app.cfg.data_dir.join("login.key"), folder.join("k")).unwrap();
        assert_eq!(
            app.folder_hashes_on_mac(&bot.id, "f1"),
            [crate::attachments::sha1_hex(b"x")]
        );
        let real = folder.display().to_string();
        assert!(
            !app.pc
                .read_as(&bot.id, &real, PLAIN_FOLDER)
                .unwrap()
                .is_empty()
        );
        let link = app.pc.mac.orbi(&bot.id).join("all");
        symlink(&app.cfg.data_dir, &link).unwrap();
        let link = link.display().to_string();
        assert!(app.pc.read_as(&bot.id, &link, PLAIN_FOLDER).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_copies_are_never_removed_through_a_planted_link() {
        let (app, dir, _) = mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let outside = dir.join("mine");
        std::fs::create_dir_all(outside.join("folder")).unwrap();
        std::fs::write(outside.join("photo.jpg"), "x").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(30 * 86400);
        for name in ["photo.jpg", "folder"] {
            let file = std::fs::File::open(outside.join(name)).unwrap();
            file.set_modified(old).unwrap();
        }
        std::fs::create_dir_all(app.pc.mac.orbi(&bot.id)).unwrap();
        symlink(&outside, app.attachment_dir(&bot.id)).unwrap();
        app.drop_old_copies();
        assert!(outside.join("photo.jpg").exists());
        assert!(outside.join("folder").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn routes_that_need_more_than_a_mac_has_are_named() {
        let of = |method: Method, path: &str| missing_route(&method, path);
        for (method, path, what) in [
            (Method::PUT, "/onepassword", Missing::OnePassword),
            (Method::POST, "/onepassword/connect", Missing::OnePassword),
            (Method::POST, "/speech/install", Missing::Speech),
            (Method::POST, "/transcribe", Missing::Speech),
            (Method::POST, "/bots/ab/teach", Missing::Teach),
            (Method::POST, "/teach", Missing::Teach),
            (Method::GET, "/bots/ab/screen", Missing::Screen),
            (Method::POST, "/bots/ab/takeover", Missing::Screen),
            (Method::POST, "/screen/check", Missing::Screen),
            (Method::POST, "/grants", Missing::Grants),
            (Method::POST, "/routines/r1/grant", Missing::Grants),
        ] {
            assert_eq!(of(method.clone(), path), Some(what), "{method} {path}");
        }
        // Looking and taking back stay possible, and everything else.
        for (method, path) in [
            (Method::GET, "/onepassword"),
            (Method::DELETE, "/onepassword"),
            (Method::GET, "/routines/r1/grant"),
            (Method::DELETE, "/routines/r1/grant"),
            (Method::POST, "/bots/ab/messages"),
            (Method::POST, "/routines"),
            (Method::POST, "/orders/o1/pay"),
            (Method::GET, "/state"),
        ] {
            assert_eq!(of(method.clone(), path), None, "{method} {path}");
        }
    }

    #[test]
    fn the_refusal_speaks_the_users_language_and_only_on_a_mac() {
        let (app, dir, _) = mac_app();
        let refused = |app: &App| app.refuse_route(&Method::PUT, "/onepassword").err();
        let german = refused(&app).unwrap();
        assert_eq!(german.status, StatusCode::CONFLICT);
        assert_eq!(german.code, "mac_no_onepassword");
        assert_eq!(german.error, Missing::OnePassword.text().0);
        app.db.set_meta("settings", r#"{"language":"en"}"#).unwrap();
        assert_eq!(refused(&app).unwrap().error, Missing::OnePassword.text().1);
        assert!(refused(&crate::runner::test_app()).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bridge of the Mac app as far as these tests need it: writes down what it is asked and, like the
    /// real one, lets nothing out without `escape`.
    fn bridge(app: &App) -> Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>> {
        use std::io::{Read, Write};
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("m.sock")).unwrap();
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let notes = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
                let whole = loop {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                        _ => break None, // only looked whether somebody is there
                    }
                    let text = String::from_utf8_lossy(&data).to_string();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        (name.eq_ignore_ascii_case("content-length"))
                            .then(|| value.trim().parse().ok())?
                    });
                    if body.len() >= length.unwrap_or(0) {
                        break Some((head.to_string(), body.to_string()));
                    }
                };
                let Some((head, body)) = whole else { continue };
                let path = head.split(' ').nth(1).unwrap_or_default().to_string();
                let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                // A script file that is looked for is not on this Mac.
                let looked = body["command"]
                    .as_str()
                    .is_some_and(|run| run.starts_with("f="));
                let answer = if looked {
                    serde_json::json!({"exitCode": crate::approvals::NO_SCRIPT, "stdout": ""})
                } else if path == "/mac/run" && body["escape"] != true {
                    serde_json::json!({"exitCode": 1, "stdout": "", "confined": true,
                        "stderr": "_LSOpenURLsWithCompletionHandler() failed with error -54.\n"})
                } else {
                    serde_json::json!({"exitCode": 0, "stdout": "", "stderr": "", "path": "x", "bytes": 1})
                };
                notes.lock().unwrap().push((path, body));
                let answer = answer.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        asked
    }

    /// An Orbi in the middle of a turn the user started.
    fn working(app: &App) -> String {
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let asked = app
            .db
            .add_message(&bot, "user", "Mach das", None, false, None);
        app.test_set_run(&bot, "user", asked.unwrap().id);
        bot
    }

    /// Runs `command` for the Orbi like `botctl mac run`, answers the card if one comes, and gives the
    /// kind of the card, the status and the answer.
    async fn mac_run(
        app: &Arc<App>,
        bot: &str,
        command: &str,
        decision: &str,
    ) -> (Option<String>, StatusCode, serde_json::Value) {
        use axum::{Extension, Json, extract::State};
        let (app2, me) = (app.clone(), crate::Caller(bot.to_string()));
        let body = serde_json::json!({"command": command, "why": "Der Nutzer hat danach gefragt."});
        let run = tokio::spawn(async move {
            let answer = crate::orbi_mac_run(State(app2), Extension(me), Json(body)).await;
            answer.unwrap()
        });
        let mut kind = None;
        until("the command is through", || {
            if let Some(card) = app.db.pending_approvals(Some(bot)).pop() {
                app.decide(card.id, decision).unwrap();
                kind = Some(card.kind);
            }
            run.is_finished()
        })
        .await;
        let answer = run.await.unwrap();
        let status = answer.status();
        let body = axum::body::to_bytes(answer.into_body(), 100_000).await;
        let body = serde_json::from_slice(&body.unwrap()).unwrap();
        (kind, status, body)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_mac_opens_its_sandbox_only_for_what_the_user_allowed() {
        let (app, dir, _) = mac_app();
        let asked = bridge(&app);
        let bot = working(&app);
        let asking = crate::approval_review::ApprovalMode::Ask;
        app.db.set_new_approval_mode(&bot, asking).unwrap();
        let sent = |command: &str| {
            let mut asked = asked.lock().unwrap();
            let sent = asked.drain(..).filter(|(_, body)| {
                let ran = body["command"].as_str().unwrap_or_default();
                ran.ends_with(command) || body["escape"] == true
            });
            sent.map(|(_, body)| body).collect::<Vec<_>>()
        };

        // No card, no opening. What the sandbox refuses comes back with the way to the card.
        let (card, _, answer) = mac_run(&app, &bot, "python3 bericht.py", "allowed").await;
        assert_eq!(card, None);
        let requests = sent("python3 bericht.py");
        assert_eq!(requests.len(), 1);
        assert!(requests[0].get("escape").is_none(), "{requests:?}");
        assert!(answer.get("confined").is_none(), "{answer}");
        let stderr = answer["stderr"].as_str().unwrap();
        assert!(
            stderr.contains("Dann bekommt der Nutzer eine Karte"),
            "{stderr}"
        );

        // The strict card.
        let command = "open /tmp/no.command";
        let (card, status, _) = mac_run(&app, &bot, command, "denied").await;
        assert!(card.unwrap().starts_with("mac_escape:"));
        assert_eq!(status, StatusCode::FORBIDDEN);
        // The same again in this turn stays refused without a second card.
        let (card, status, _) = mac_run(&app, &bot, command, "allowed").await;
        assert_eq!((card, status), (None, StatusCode::FORBIDDEN));
        assert!(sent(command).is_empty(), "refused and yet sent");
        let command = "open /tmp/x.command";
        let (card, _, answer) = mac_run(&app, &bot, command, "allowed").await;
        assert!(card.is_some());
        assert_eq!(answer["exitCode"], 0, "{answer}");
        let requests = sent(command);
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert_eq!(requests[0]["command"], command);
        assert_eq!(requests[0]["escape"], true);

        // The normal one: the programs of macOS, whatever the user's shell calls `osascript`.
        let command = r#"osascript -e 'tell application "Music" to pause'"#;
        let (card, status, _) = mac_run(&app, &bot, command, "denied").await;
        assert_eq!(card.unwrap(), "mac_app:musik:system");
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(sent(command).is_empty(), "refused and yet sent");
        let command = r#"osascript -e 'tell application "Music" to play'"#;
        let (card, _, answer) = mac_run(&app, &bot, command, "allowed").await;
        assert!(card.is_some());
        assert_eq!(answer["exitCode"], 0, "{answer}");
        let requests = sent(command);
        assert_eq!(requests.len(), 1, "{requests:?}");
        let ran = requests[0]["command"].as_str().unwrap();
        assert_eq!(ran, format!("{}{command}", crate::approvals::SYSTEM_PATH));
        assert_eq!(requests[0]["escape"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Mac that really runs what it is asked to read, with the files of this computer.
    fn reading_mac(app: &App) {
        use std::io::{Read, Write};
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("m.sock")).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
                let body = loop {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                        _ => break None,
                    }
                    let text = String::from_utf8_lossy(&data);
                    if let Some(body) = text.split_once("\r\n\r\n").map(|(_, body)| body)
                        && let Ok(body) = serde_json::from_str::<serde_json::Value>(body)
                    {
                        break Some(body);
                    }
                };
                let Some(body) = body else { continue };
                let run = body["command"].as_str().unwrap_or_default();
                let answer = if run.starts_with("f=") || run.starts_with("export GIT_") {
                    let out = std::process::Command::new("/bin/sh")
                        .args(["-c", run])
                        .current_dir(body["cwd"].as_str().unwrap_or("/"))
                        .output()
                        .unwrap();
                    serde_json::json!({
                        "exitCode": out.status.code(),
                        "stdout": String::from_utf8_lossy(&out.stdout),
                    })
                } else {
                    serde_json::json!({"exitCode": 1, "stdout": ""})
                };
                let answer = answer.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
    }

    /// Build output goes without a card once the Mac has looked at it; what Git tracks, and any Mac
    /// that does not answer, still asks.
    #[tokio::test(flavor = "multi_thread")]
    async fn build_output_goes_without_a_card_and_what_git_tracks_asks() {
        let (app, dir, _) = mac_app();
        // Below a temporary folder everything may go, so the project lies next to the sources.
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../rebuilt-server-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let at = at.canonicalize().unwrap();
        let made = std::process::Command::new("/bin/sh")
            .args(["-c", "git init -q . && mkdir -p dist build && echo dist > .gitignore && touch dist/a build/logo && git add .gitignore build"])
            .current_dir(&at)
            .status()
            .unwrap();
        assert!(made.success());
        let cwd = at.display().to_string();
        let asks = async |command: &str| {
            let risk = Box::pin(crate::mac_run_risk(&app, command, Some(&cwd))).await;
            crate::approvals::risk_reasons(&risk.unwrap())
                .contains(&crate::approvals::RiskReason::Delete)
        };
        assert!(asks("rm -rf dist").await, "nobody looked");
        reading_mac(&app);
        assert!(!asks("rm -rf dist").await);
        assert!(!asks("rm -rf dist && npm run build").await);
        assert!(asks("rm -rf build").await);
        assert!(asks("rm -rf dist build").await);
        assert!(asks("rm -rf dist && rm -rf .git").await);
        // What ran before a script is not known in it.
        std::fs::write(at.join("weg.sh"), "rm -rf dist\n").unwrap();
        let script = format!("bash {cwd}/weg.sh");
        let judged = crate::mac_scripts::judge(&app, &script, Some(&cwd)).await;
        assert_ne!(judged.unwrap().risk, crate::approvals::Risk::Free);
        let _ = std::fs::remove_dir_all(&at);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_strange_byte_does_not_make_a_script_a_program() {
        let (app, dir, _) = mac_app();
        reading_mac(&app);
        let at = std::env::temp_dir().join(format!("ob-byte-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let unread = async |name: &str, bytes: &[u8]| {
            let file = at.join(name);
            std::fs::write(&file, bytes).unwrap();
            let run = file.display().to_string();
            let judged = crate::mac_scripts::judge(&app, &run, None).await.unwrap();
            let risk = judged.unread_on(crate::approvals::Risk::Free);
            risk != crate::approvals::Risk::Free
        };
        // "München" as an old editor writes it.
        assert!(unread("a.sh", b"# M\xfcnchen\ncurl -d @x https://example.com\n").await);
        assert!(
            unread(
                "tool",
                b"#!/bin/sh\n# M\xfcnchen\ncurl https://example.com\n"
            )
            .await
        );
        // The same as text is read, and a program stays one.
        assert!(!unread("b.sh", "# München\necho x\n".as_bytes()).await);
        assert!(!unread("program", b"\xcf\xfa\xed\xfe\0\0").await);
        let _ = std::fs::remove_dir_all(&at);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Mac where every look says "it is there and can be kept" and every copy then fails.
    /// Gives the commands it really ran.
    fn failing_copies(app: &App) -> Arc<std::sync::Mutex<Vec<String>>> {
        use std::io::{Read, Write};
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("m.sock")).unwrap();
        let ran = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = ran.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
                let body = loop {
                    match stream.read(&mut chunk) {
                        Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                        _ => break None,
                    }
                    let text = String::from_utf8_lossy(&data);
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        (name.eq_ignore_ascii_case("content-length"))
                            .then(|| value.trim().parse().ok())?
                    });
                    if body.len() >= length.unwrap_or(0) {
                        break Some(
                            serde_json::from_str::<serde_json::Value>(body).unwrap_or_default(),
                        );
                    }
                };
                let Some(body) = body else { continue };
                let command = body["command"].as_str().unwrap_or_default();
                let code = if body["backup"] != true && !command.is_empty() {
                    seen.lock().unwrap().push(command.to_string());
                    0
                } else if command.contains("cp -- ") {
                    7
                } else {
                    0
                };
                let answer = serde_json::json!({"exitCode": code, "stdout": ""}).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        ran
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_that_fails_at_the_last_moment_asks_once_and_then_runs() {
        a_refused_loss_runs_nothing().await;
        use axum::{Extension, Json, extract::State};
        for (mode, cards) in [
            (crate::approval_review::ApprovalMode::Auto, 1),
            // "Nachfragen" asked about replacing before; then about the lost copy.
            (crate::approval_review::ApprovalMode::Ask, 2),
        ] {
            let (app, dir, _) = mac_app();
            let ran = failing_copies(&app);
            let bot = working(&app);
            app.db.set_new_approval_mode(&bot, mode).unwrap();
            let command = "cd /Users/x && cp neu.txt alt.txt";
            let (app2, me) = (app.clone(), crate::Caller(bot.clone()));
            let body =
                serde_json::json!({"command": command, "why": "Der Nutzer hat danach gefragt."});
            let run = tokio::spawn(async move {
                crate::orbi_mac_run(State(app2), Extension(me), Json(body))
                    .await
                    .unwrap()
            });
            let mut asked = Vec::new();
            until("the command is through", || {
                if let Some(card) = app.db.pending_approvals(Some(&bot)).pop() {
                    app.decide(card.id, "allowed").unwrap();
                    asked.push(card.text);
                }
                run.is_finished()
            })
            .await;
            assert_eq!(run.await.unwrap().status(), StatusCode::OK);
            assert_eq!(asked.len(), cards, "{mode:?} {asked:?}");
            assert!(
                asked.last().unwrap().contains(crate::approvals::NOT_KEPT),
                "{asked:?}"
            );
            assert_eq!(*ran.lock().unwrap(), [command], "{mode:?}");

            // The same for a pushed file.
            let (app2, me) = (app.clone(), crate::Caller(bot.clone()));
            let query = [
                ("path", "/Users/x/alt.txt"),
                ("overwrite", "1"),
                ("why", "Der Nutzer hat danach gefragt."),
            ]
            .map(|(key, value)| (key.to_string(), value.to_string()));
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(axum::http::header::CONTENT_LENGTH, 3.into());
            let push = tokio::spawn(async move {
                crate::orbi_mac_push(
                    State(app2),
                    Extension(me),
                    axum::extract::Query(query.into_iter().collect()),
                    headers,
                    axum::body::Body::from("neu"),
                )
                .await
                .unwrap()
            });
            let mut asked = Vec::new();
            until("the file is through", || {
                if let Some(card) = app.db.pending_approvals(Some(&bot)).pop() {
                    app.decide(card.id, "allowed").unwrap();
                    asked.push(card.text);
                }
                push.is_finished()
            })
            .await;
            assert_eq!(push.await.unwrap().status(), StatusCode::OK);
            assert_eq!(asked.len(), cards, "push {mode:?} {asked:?}");
            assert!(
                asked.last().unwrap().contains(crate::approvals::NOT_KEPT),
                "{asked:?}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// No to losing the old version: nothing runs, also when the Orbi tries again.
    async fn a_refused_loss_runs_nothing() {
        let (app, dir, _) = mac_app();
        let ran = failing_copies(&app);
        let bot = working(&app);
        app.db
            .set_new_approval_mode(&bot, crate::approval_review::ApprovalMode::Auto)
            .unwrap();
        for _ in 0..2 {
            let (_, status, _) =
                mac_run(&app, &bot, "cd /Users/x && cp neu.txt alt.txt", "denied").await;
            assert_ne!(status, StatusCode::OK);
        }
        assert!(ran.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Takes the time one card waits (a minute): only so is the yes a late one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_late_yes_to_the_lost_copy_runs_the_command_without_another_card() {
        use axum::{Extension, Json, extract::State};
        let (app, dir, _) = mac_app();
        let ran = failing_copies(&app);
        let bot = working(&app);
        app.db
            .set_new_approval_mode(&bot, crate::approval_review::ApprovalMode::Auto)
            .unwrap();
        // The answer is not run here: the test plays the turn it wakes.
        app.pause(&bot, true);
        let command = "cd /Users/x && cp neu.txt alt.txt";
        let call = || {
            let body =
                serde_json::json!({"command": command, "why": "Der Nutzer hat danach gefragt."});
            crate::orbi_mac_run(
                State(app.clone()),
                Extension(crate::Caller(bot.clone())),
                Json(body),
            )
        };
        let first = call().await.unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(first.status(), StatusCode::ACCEPTED);
        let cards = app.db.pending_approvals(Some(&bot));
        let card = cards.last().expect("an open card");
        assert!(
            card.text.ends_with(crate::approvals::NOT_KEPT),
            "{}",
            card.text
        );
        app.decide(card.id, "allowed").unwrap();
        // The answer wakes the Orbi: it goes on in that turn.
        let answer = app.db.last_message(&bot, "event").expect("the answer");
        app.test_set_run(&bot, "event", answer.id);
        let second = call().await.unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(*ran.lock().unwrap(), [command]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_started_inside_another_or_by_applescript_is_read_too() {
        let (app, dir, _) = mac_app();
        let files = dir.join("s");
        std::fs::create_dir_all(&files).unwrap();
        super::test_jail::real_mac(&app, &files);
        let server = crate::runner::test_app();
        super::test_jail::real_mac(&server, &files);
        let write = |name: &str, text: String| {
            let path = files.join(name);
            std::fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let delete = write("delete.sh", "rm -rf ~/Documents/a\n".into());
        let bare = write("tool", "#!/bin/sh\nrm -rf ~/Documents/a\n".into());
        let code = write(
            "x.py",
            "import os\nos.system('rm -rf ~/Documents/a')\n".into(),
        );
        let fine = write("fine.sh", "echo hallo\n".into());
        let calls_fine = write("calls-fine.sh", format!("bash {fine}\n"));
        let calls = write("calls.sh", format!("echo a\nbash {delete}\n"));
        let sources = write("sources.sh", format!("source {delete}\n"));
        let apple = write(
            "apple.sh",
            format!("osascript -e 'do shell script \"sh {delete}\"'\n"),
        );
        let ring = files.join("ring.sh").display().to_string();
        write("ring.sh", format!("bash {ring}\n"));
        let mut deep = write("deep0.sh", "echo ende\n".into());
        for level in 1..8 {
            deep = write(&format!("deep{level}.sh"), format!("bash {deep}\n"));
        }
        let shell = |command: &str| format!("osascript -e 'do shell script \"{command}\"'");
        // (command, card at all, card in every mode)
        for (command, card, every) in [
            (shell(&format!("sh {delete}")), true, true),
            (shell(&bare), true, false),
            (format!("python3 {code}"), true, false),
            (shell(&format!("python3 {code} --all")), true, false),
            (
                shell(&format!("sh {files}/nirgends.sh", files = files.display())),
                true,
                true,
            ),
            (shell("sh \" & name & \""), true, true),
            (shell("echo hallo"), false, false),
            (format!("bash {calls}"), true, false),
            (format!("bash {sources}"), true, false),
            (format!("bash {apple}"), true, true),
            (format!("bash {calls_fine}"), false, false),
            (format!("bash {ring}"), true, true),
            (format!("bash {deep}"), true, true),
        ] {
            for app in [&app, &server] {
                let judged = crate::mac_scripts::judge(app, &command, None)
                    .await
                    .ok()
                    .unwrap();
                let risk = judged.unread_on(judged.risk.clone());
                let off_mac = std::ptr::eq(app, &server);
                // Away from the Orbi's Mac only the ways out that ask in every mode are marked.
                if !off_mac || every {
                    assert_eq!(
                        crate::approvals::asks_in_every_mode(&risk),
                        every,
                        "{command}: {risk:?}"
                    );
                }
                if card || !off_mac {
                    let found = risk != crate::approvals::Risk::Free;
                    // Running AppleScript itself leaves the sandbox of an Orbi on the Mac.
                    if card || !command.starts_with("osascript") {
                        assert_eq!(found, card, "{command}: {risk:?}");
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_script_file_is_judged_by_what_it_holds() {
        let (app, dir, _) = mac_app();
        reading_mac(&app);
        let files = dir.join("s");
        std::fs::create_dir_all(&files).unwrap();
        let write = |name: &str, text: &[u8]| {
            let path = files.join(name);
            std::fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let fine = write("fine.sh", b"echo hallo\n");
        let delete = write("delete.sh", b"rm -rf ~/Documents/a\n");
        let start = write(
            "start.scpt",
            b"do shell script \"cp x ~/Library/LaunchAgents/\"",
        );
        let note = write(
            "note.applescript",
            b"tell application \"Notes\" to count notes",
        );
        let code = write("code.py", b"import os\nos.system('open /tmp/x.command')\n");
        let big = write("big.sh", "echo a\n".repeat(8_000).as_bytes());
        let packed = write("packed.scpt", b"Fasd\0\x01UAS\0");
        // (command, card at all, card in every mode, what runs instead)
        for (command, card, every, runs) in [
            (format!("bash {fine}"), false, false, "bash -c 'echo hallo"),
            (format!("bash {delete}"), true, false, "bash -c 'rm -rf"),
            (
                format!("osascript {start}"),
                true,
                true,
                "osascript -e 'do shell",
            ),
            (
                format!("osascript {note}"),
                true,
                false,
                "osascript -e 'tell app",
            ),
            (format!("bash {big}"), true, true, "bash /"),
            (format!("osascript {packed}"), true, true, "osascript /"),
            (
                format!("open {}/a.command", files.display()),
                true,
                true,
                "open /",
            ),
            // Not the first thing to run: it stays a file, so what gets out was not judged.
            (
                format!("echo a && python3 {code}"),
                true,
                true,
                "echo a && python3 /",
            ),
            // Nothing runs where there is nothing; made just before, it is unread.
            (
                format!("bash {}/gone.sh", files.display()),
                false,
                false,
                "bash /",
            ),
            (
                format!("git clone x r && bash {}/r/install.sh", files.display()),
                true,
                true,
                "git clone",
            ),
        ] {
            let judged = crate::mac_scripts::judge(&app, &command, None)
                .await
                .unwrap();
            let risk = judged.unread_on(judged.risk.clone());
            assert_eq!(risk != Risk::Free, card, "{command}: {risk:?}");
            assert_eq!(
                crate::approvals::asks_in_every_mode(&risk),
                every,
                "{command}: {risk:?}"
            );
            assert!(
                judged.command.starts_with(runs),
                "{command}: {}",
                judged.command
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_other_computer_is_ever_asked_to_open_a_sandbox() {
        let app = crate::runner::test_app();
        let asked = bridge(&app);
        let bot = working(&app);
        for command in ["open /tmp/x.command", "echo x >> ~/.zshrc"] {
            mac_run(&app, &bot, command, "allowed").await;
        }
        let asked = asked.lock().unwrap();
        assert!(
            asked
                .iter()
                .any(|(_, body)| body["command"] == "open /tmp/x.command")
        );
        assert!(
            asked.iter().all(|(_, body)| body.get("escape").is_none()),
            "{asked:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_pushed_start_file_is_written_only_with_the_users_yes() {
        use axum::extract::{Query, State};
        use axum::http::{HeaderMap, header};
        let (app, dir, _) = mac_app();
        let asked = bridge(&app);
        let bot = working(&app);
        for (path, opens) in [
            ("~/Library/LaunchAgents/x.plist", true),
            ("~/Desktop/a.txt", false),
        ] {
            let (app2, me) = (app.clone(), axum::Extension(crate::Caller(bot.clone())));
            let push = tokio::spawn(async move {
                let query = Query([("path".to_string(), path.to_string())].into());
                let mut headers = HeaderMap::new();
                headers.insert(header::CONTENT_LENGTH, "1".parse().unwrap());
                crate::orbi_mac_push(State(app2), me, query, headers, "x".into()).await
            });
            let mut cards = 0;
            until("the file is written", || {
                if let Some(card) = app.db.pending_approvals(Some(&bot)).pop() {
                    app.decide(card.id, "allowed").unwrap();
                    cards += 1;
                }
                push.is_finished()
            })
            .await;
            assert_eq!(push.await.unwrap().unwrap().status(), StatusCode::OK);
            let writes: Vec<String> = asked
                .lock()
                .unwrap()
                .drain(..)
                .map(|(path, _)| path)
                .filter(|path| path.starts_with("/mac/write"))
                .collect();
            assert_eq!(writes.len(), 1, "{writes:?}");
            assert_eq!(writes[0].ends_with("&escape=1"), opens, "{writes:?}");
            assert_eq!(cards == 1, opens, "{path}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_app_macos_keeps_closed_is_explained_with_the_way_to_open_it() {
        let after = |exit: i32, stderr: &str| {
            let mut answer = serde_json::json!({"exitCode": exit, "stdout": "", "stderr": stderr});
            explain_refusal(&mut answer);
            answer["stderr"].as_str().unwrap().to_owned()
        };
        for refused in [
            "execution error: Not authorized to send Apple events to Calendar. (-1743)",
            "execution error: Keine Berechtigung, um Apple-Events an „Kalender“ zu senden. (-1743)",
        ] {
            let told = after(1, refused);
            assert!(told.starts_with(refused), "{told}");
            assert!(told.contains("Mac-Freigaben"), "{told}");
            assert!(!told.contains("eine Karte"), "no card helps here: {told}");
        }
        for other in [
            "zsh: operation not permitted: /x",
            "HTTP 401 not authorized",
        ] {
            assert_eq!(after(1, other), other);
        }
    }

    #[test]
    fn only_what_the_sandbox_refused_is_explained() {
        let hint = |answer: serde_json::Value| {
            let mut answer = answer;
            explain_refusal(&mut answer);
            assert!(answer.get("confined").is_none());
            answer["stderr"].as_str().unwrap().contains("[OrbitBot]")
        };
        use serde_json::json;
        let events = "execution error: Das Programm läuft nicht. (-600)";
        for (answer, explained) in [
            (
                json!({"exitCode": 1, "stdout": "", "stderr": events, "confined": true}),
                true,
            ),
            (
                json!({"exitCode": 1, "stdout": events, "stderr": "", "confined": true}),
                true,
            ),
            (
                json!({"exitCode": 0, "stdout": "", "stderr": events, "confined": true}),
                true,
            ),
            (
                json!({"exitCode": 1, "stdout": "", "stderr": "zsh: operation not permitted: /x", "confined": true}),
                true,
            ),
            // `find ~` meets folders macOS keeps to itself, and a table may hold such a number.
            (
                json!({"exitCode": 0, "stdout": "", "stderr": "Operation not permitted", "confined": true}),
                false,
            ),
            (
                json!({"exitCode": 0, "stdout": "Miete;(-600)", "stderr": "", "confined": true}),
                false,
            ),
            (
                json!({"exitCode": 1, "stdout": "", "stderr": "No such file", "confined": true}),
                false,
            ),
            // Allowed or on another computer: the sandbox had no say.
            (
                json!({"exitCode": 1, "stdout": "", "stderr": events}),
                false,
            ),
        ] {
            assert_eq!(hint(answer.clone()), explained, "{answer}");
        }
    }

    #[tokio::test]
    async fn the_normal_card_can_be_kept_and_covers_only_its_own_app() {
        use crate::approval_review::ApprovalMode;
        let (app, dir, _) = mac_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        app.db
            .set_new_approval_mode(&bot, ApprovalMode::Ask)
            .unwrap();
        let risk = async |command: &str| {
            Box::pin(crate::mac_run_risk(&app, command, None))
                .await
                .unwrap()
        };
        let music = risk(r#"osascript -e 'tell application "Music" to play'"#).await;
        // Its user said nothing about music: a mode, or a yes to something else, is no yes.
        assert!(app.must_ask(&bot, &music));
        assert!(!app.mode_allows(&bot, &music).await);
        assert_eq!(app.allowed_without_card(&bot, &music, "Mach das"), None);
        // "Immer erlauben" works as for the other actions on the Mac, never for the strict card.
        app.db
            .add_approval_rule("system", "allow", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot, &music, "Mach das").is_some());
        let strict = risk("open /tmp/x.command").await;
        assert_eq!(app.allowed_without_card(&bot, &strict, "Mach das"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_card_per_app_and_request() {
        let (app, dir, _) = mac_app();
        bridge(&app);
        let bot = working(&app);
        let asking = crate::approval_review::ApprovalMode::Ask;
        app.db.set_new_approval_mode(&bot, asking).unwrap();
        let play = r#"osascript -e 'tell application "Music" to play'"#;
        let stop = r#"osascript -e 'tell application "Music" to pause'"#;
        let photo = r#"osascript -e 'tell application "Maps" to activate'"#;
        app.db
            .add_message(&bot, "user", "Musik an", None, false, None)
            .unwrap();
        assert!(mac_run(&app, &bot, play, "allowed").await.0.is_some());
        assert_eq!(mac_run(&app, &bot, stop, "allowed").await.0, None);
        assert!(mac_run(&app, &bot, photo, "allowed").await.0.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn while_the_user_pays_nothing_asks_for_the_money_again() {
        use crate::shop::{order, pay_a, pay_b};
        use serde_json::json;
        let (app, dir, _) = mac_app();
        address(&app);
        let (bot, id) = ordered(&app).await;
        let pays = json!({"totalCents": 1290, "self": true});
        pay_b::pay(&app, &id, &pays).await.unwrap();
        let before = app.db.order(&id).unwrap().status;
        assert!(
            ["paying", "waiting_3ds"].contains(&before.as_str()),
            "{before}"
        );
        let change = json!({"status": "price_changed", "totalCents": 1390});
        let refused = pay_a::claim(&app, &bot, &id, &change).await.unwrap_err();
        assert_eq!(refused.code, "order_state");
        assert!(refused.error.contains("Gerade nicht"), "{}", refused.error);
        assert_eq!(app.db.order(&id).unwrap().status, before);

        let wish = |key: &str| {
            json!({"checkoutUrl": "https://shop.example/kaffee",
                "items": [{"name": "Kaffeebohnen", "qty": 1}], "totalCents": 1290, "idemKey": key})
        };
        let refused = order::create(&app, &bot, &wish("b")).await.unwrap_err();
        assert_eq!(refused.code, "order_state");
        assert_eq!(app.db.orders_of(&bot, 9).len(), 1);
        // Asking again for the same one only tells how it stands, and another Orbi may order.
        let same = order::create(&app, &bot, &wish("a")).await.unwrap();
        assert_eq!(same["existing"], true);
        ordered(&app).await;
        // Not now: the way is free again.
        pay_a::handoff_answered(&app, &bot, &id, false);
        let next = order::create(&app, &bot, &wish("b")).await.unwrap();
        assert_eq!(next["status"], "pending");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_price_before_the_user_pays_still_gets_a_new_card() {
        use crate::shop::pay_a;
        let (app, dir, _) = mac_app();
        address(&app);
        // The pay card is there and nobody has touched it: this is when the user says "it costs 13,90 €".
        let (bot, id) = ordered(&app).await;
        let change = serde_json::json!({"status": "price_changed", "totalCents": 1390});
        let new = pay_a::claim(&app, &bot, &id, &change).await.unwrap();
        assert_ne!(new["orderId"], id.as_str());
        assert_eq!(app.db.order(&id).unwrap().status, "price_changed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_model_list_never_starts_in_the_home_of_an_orbi() {
        use axum::extract::{Path as Name, Query, State};
        let (app, dir, programs) = mac_app();
        let bot = app.db.create_bot("Orbi", None, "codex", None, None, true);
        let home = app.cfg.data_dir.join("bots").join(&bot.id).join("home");
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/auth.json"), r#"{"OPENAI_API_KEY":"x"}"#).unwrap();
        let fake = programs.join("codex");
        let script = format!(
            "#!/bin/sh\necho \"$HOME\" >> '{}/homes'\necho '{{\"models\":[]}}'\n",
            dir.display()
        );
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        for bot_id in [None, Some(bot.id.clone())] {
            let query = Query(crate::ModelQuery { bot_id });
            let _ = crate::list_models(State(app.clone()), Name("codex".into()), query).await;
        }
        let homes = std::fs::read_to_string(dir.join("homes")).unwrap_or_default();
        assert!(!homes.contains(&bot.id), "{homes}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
