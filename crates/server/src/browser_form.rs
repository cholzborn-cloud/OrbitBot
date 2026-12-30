//! Fills forms in an Orbi's browser: the login (`vault.rs`, `onepassword.rs`) and the card form of a
//! checkout (`shop/pay_own.rs`). One way in for both, because real sites break the simple one: fields
//! sit in frames of another company, in shadow DOM or on a second page that loads late, they format
//! what is typed or ignore a value that is only set, and the button that Enter presses may be
//! "show password".
//!
//! `browser_form/forms.js` runs in the page, finds and marks the fields and says what is there (never a
//! value). This file walks the frames, puts the cursor into a marked field and types like a person
//! (`keyboard type`), then asks the page whether the field took it. Everything goes over stdin of
//! `agent-browser batch`, never into an argument (P0-3). Each step checks the page's origin itself,
//! in the page, right before it types: a page that moved on gets nothing.

use crate::runner::App;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// The page side: `const orbitForms = …`.
pub const FORMS_JS: &str = include_str!("browser_form/forms.js");

/// The longest one batch may take. `open` waits for the page to load, up to 25 s on its own.
const BATCH_LIMIT: Duration = Duration::from_secs(45);

/// The browser of one Orbi, as this module needs it. Tests use a script.
pub trait Driver {
    /// Runs the commands of one `agent-browser batch` and returns the answer of each step that ran
    /// (it stops at the first failure).
    fn batch(&self, commands: &[Value]) -> Result<Vec<Value>, String>;
    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
    /// The turn this works for was stopped, paused or is over: nothing more happens in the browser.
    fn stopped(&self) -> bool {
        false
    }
}

/// What a login answers whose turn ended in the middle of it.
const STOPPED: &str = "Der Zug wurde angehalten.";

/// `agent-browser` with the Orbi's profile and session: in its container, or on this machine.
pub struct OrbiBrowser<'a> {
    app: &'a App,
    bot: &'a str,
    /// `Some`: only as long as this is the running turn (`App::current_turn`).
    turn: Option<Option<i64>>,
}

impl<'a> OrbiBrowser<'a> {
    /// For work that goes on whatever the Orbi does: a payment the user approved.
    pub fn new(app: &'a App, bot: &'a str) -> Self {
        let turn = None;
        Self { app, bot, turn }
    }

    /// For work that ends with the Orbi's `turn`: after it the browser belongs to the next one.
    pub fn in_turn(app: &'a App, bot: &'a str, turn: Option<i64>) -> Self {
        let turn = Some(turn);
        Self { app, bot, turn }
    }
}

/// The arguments of every batch: profile, session and `batch --json`. No value of a field.
pub fn batch_args(base: &[String]) -> Vec<String> {
    let mut args = base.to_vec();
    args.extend(["batch", "--json", "--omit-command", "--bail"].map(String::from));
    args
}

impl Driver for OrbiBrowser<'_> {
    fn stopped(&self) -> bool {
        self.turn.is_some_and(|turn| {
            self.app.run_aborted(self.bot) || self.app.current_turn(self.bot) != turn
        })
    }

    fn batch(&self, commands: &[Value]) -> Result<Vec<Value>, String> {
        // Before the command is made: on a Mac that alone opens a closed browser again.
        if self.stopped() {
            return Err(STOPPED.into());
        }
        let args = batch_args(&self.app.browser_base(self.bot));
        let command = if self.app.pc.uses_containers() {
            self.app
                .pc
                .sandbox
                .stdin_command("agent-browser", &args, self.bot)
        } else {
            let run_for = self.app.pc.is_isolated().then_some(self.bot);
            self.app.pc.command("agent-browser", &args, &[], run_for)
        };
        let stdin = Value::Array(commands.to_vec()).to_string();
        let output = limited_with_stdin(command, stdin.as_bytes(), BATCH_LIMIT)?;
        // Never the raw output in an error: it may echo what was typed.
        match serde_json::from_slice::<Value>(&output.stdout) {
            Ok(Value::Array(steps)) => Ok(steps),
            _ => Err("Der Browser des Orbis hat nicht geantwortet.".into()),
        }
    }
}

/// Runs `command`, feeds `stdin` and waits at most `limit`; a run past the limit is killed.
pub fn limited_with_stdin(
    mut command: Command,
    stdin: &[u8],
    limit: Duration,
) -> Result<Output, String> {
    use std::io::{Read, Write};
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "agent-browser did not run".to_string())?;
    let mut pipe = child.stdin.take().ok_or("no stdin pipe")?;
    let bytes = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(&bytes);
    });
    let read = |source: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            if let Some(mut source) = source {
                let _ = source.read_to_end(&mut buffer);
            }
            buffer
        })
    };
    let out = read(
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let err = read(
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                return Err("agent-browser took too long".into());
            }
        }
    };
    let _ = writer.join();
    Ok(Output {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

pub fn step_ok(step: &Value) -> bool {
    step.get("success") == Some(&Value::Bool(true)) && step.get("error").is_none_or(Value::is_null)
}

/// What an `eval` of a `JSON.stringify(…)` returned.
pub fn eval_json<T: DeserializeOwned>(step: &Value) -> Option<T> {
    let text = step["result"]["result"].as_str()?;
    serde_json::from_str(text).ok()
}

/// One call into `forms.js`, as an `eval` step.
pub fn call(expression: &str) -> Value {
    json!([
        "eval",
        format!("(() => {{ {FORMS_JS}\nreturn JSON.stringify({expression}); }})()")
    ])
}

/// The steps that select a frame: a path of frame numbers from the main page down.
pub fn enter(path: &[usize]) -> Vec<Value> {
    let mut steps = vec![json!(["frame", "main"])];
    steps.extend(
        path.iter()
            .map(|i| json!(["frame", format!("[data-orbitbot-frame=\"{i}\"]")])),
    );
    steps
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub i: usize,
    pub url: String,
    pub width: i64,
    pub height: i64,
}

/// What one document (the page or a frame in it) answered.
#[derive(Debug, Clone)]
pub struct Seen<T> {
    pub path: Vec<usize>,
    pub look: T,
}

/// Runs `expression` in the page and in its visible frames, two levels deep. A frame that does not
/// answer (still loading, gone) is left out; the page itself must answer.
pub fn look<T: DeserializeOwned>(
    driver: &dyn Driver,
    expression: &str,
    frames_of: fn(&T) -> &[Frame],
) -> Result<Vec<Seen<T>>, String> {
    let at = |path: &[usize]| -> Result<T, String> {
        let mut steps = enter(path);
        steps.push(call(expression));
        let answers = driver.batch(&steps)?;
        answers
            .get(steps.len() - 1)
            .filter(|step| step_ok(step))
            .and_then(eval_json)
            .ok_or_else(|| "Die Seite im Browser war nicht lesbar.".to_string())
    };
    let mut seen = vec![Seen {
        path: vec![],
        look: at(&[])?,
    }];
    let mut next = 0;
    while next < seen.len() && seen.len() < 24 {
        let path = seen[next].path.clone();
        if path.len() < 2 {
            for frame in frames_of(&seen[next].look).to_vec() {
                // Too small to hold a field: a tracking pixel, a helper frame.
                if frame.width < 40 || frame.height < 12 {
                    continue;
                }
                let mut inner = path.clone();
                inner.push(frame.i);
                if let Ok(look) = at(&inner) {
                    seen.push(Seen { path: inner, look });
                }
            }
        }
        next += 1;
    }
    // Later single commands (the Orbi's own) start in the page again.
    if seen.len() > 1 {
        let _ = driver.batch(&enter(&[]));
    }
    Ok(seen)
}

/// The origin of a page or frame address, as `location.origin` writes it.
pub fn page_origin(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// How the page tells whether a field took what was typed.
pub enum Want {
    /// Exactly this many characters (as JavaScript counts them).
    Length(usize),
    /// One of these numbers of digits; the field may add spaces or slashes.
    Digits(Vec<usize>),
}

impl Want {
    pub fn text(value: &str) -> Self {
        Self::Length(value.encode_utf16().count())
    }

    fn json(&self) -> Value {
        match self {
            Self::Length(n) => json!({ "length": n }),
            Self::Digits(counts) => json!({ "digits": counts }),
        }
    }
}

/// A marked field: its mark, the frame it is in and the origin that frame must still have.
#[derive(Debug, Clone, Copy)]
pub struct Spot<'a> {
    pub mark: &'a str,
    pub path: &'a [usize],
    pub origin: &'a str,
}

impl Spot<'_> {
    fn call(&self, function: &str) -> Value {
        call(&format!(
            "orbitForms.{function}({}, {})",
            json!(self.mark),
            json!(self.origin)
        ))
    }
}

/// Writes one value into a marked field: types it, and if the field did not take it, sets it the way
/// a paste does. `Ok(false)`: neither worked. Nothing is pressed.
pub fn write(
    driver: &dyn Driver,
    spot: Spot<'_>,
    value: &str,
    want: &Want,
) -> Result<bool, String> {
    let mut typed = enter(spot.path);
    typed.push(spot.call("focus"));
    typed.push(json!(["keyboard", "type", value]));
    typed.push(check(spot, want));
    if took(&typed, &driver.batch(&typed)?) {
        return Ok(true);
    }
    put(driver, spot, value, want)
}

/// Sets a value the way a paste does (a field that swallows typing, `<input type=month>`).
pub fn put(driver: &dyn Driver, spot: Spot<'_>, value: &str, want: &Want) -> Result<bool, String> {
    let mut put = enter(spot.path);
    put.push(call(&format!(
        "orbitForms.put({}, {}, {})",
        json!(spot.mark),
        json!(spot.origin),
        json!(value)
    )));
    put.push(check(spot, want));
    Ok(took(&put, &driver.batch(&put)?))
}

/// Picks a month or a year from a list.
pub fn choose(driver: &dyn Driver, spot: Spot<'_>, number: &str) -> Result<bool, String> {
    let mut steps = enter(spot.path);
    steps.push(call(&format!(
        "orbitForms.choose({}, {}, {})",
        json!(spot.mark),
        json!(spot.origin),
        json!(number)
    )));
    let answers = driver.batch(&steps)?;
    Ok(answers.len() == steps.len()
        && answers.iter().all(step_ok)
        && answers.last().and_then(eval_json::<bool>) == Some(true))
}

fn check(spot: Spot<'_>, want: &Want) -> Value {
    call(&format!(
        "orbitForms.check({}, {})",
        json!(spot.mark),
        want.json()
    ))
}

/// Whether every step ran and the last one, a `check`, says the field holds its value.
fn took(steps: &[Value], answers: &[Value]) -> bool {
    answers.len() == steps.len()
        && answers.iter().all(step_ok)
        && answers
            .last()
            .and_then(eval_json::<Value>)
            .is_some_and(|answer| answer["ok"] == true)
}

/// How a marked button is pressed, from `ready`: with Enter (a real key, no matter what lies over
/// the button) or with the page's own `click()` for one that takes no cursor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Key,
    Click,
}

/// Whether a marked button can be pressed now, without pressing it.
pub fn ready(driver: &dyn Driver, spot: Spot<'_>) -> Result<Option<Press>, String> {
    let mut steps = enter(spot.path);
    steps.push(spot.call("ready"));
    let answers = driver.batch(&steps)?;
    let how = answers
        .get(steps.len() - 1)
        .filter(|s| step_ok(s))
        .and_then(eval_json::<String>);
    Ok(match how.as_deref() {
        Some("key") => Some(Press::Key),
        Some("click") => Some(Press::Click),
        _ => None,
    })
}

/// Presses a marked button once. `Ok(true)`: it was pressed. `Ok(false)`: surely not (it was gone or
/// off before the key). `Err`: nobody knows.
pub fn press(driver: &dyn Driver, spot: Spot<'_>, how: Press) -> Result<bool, String> {
    let mut steps = enter(spot.path);
    let before = steps.len();
    match how {
        Press::Key => {
            steps.push(spot.call("ready"));
            steps.push(json!(["press", "Enter"]));
        }
        Press::Click => steps.push(spot.call("hit")),
    }
    let answers = driver.batch(&steps)?;
    let fine = answers.iter().filter(|s| step_ok(s)).count();
    let last_before_press = before + usize::from(how == Press::Key);
    if fine == steps.len() {
        Ok(true)
    } else if fine < last_before_press && how == Press::Key {
        Ok(false)
    } else {
        Err("Der Klick wurde nicht bestätigt.".into())
    }
}

// ------------------------------------------------------------------ the login

/// What a document says about signing in (`orbitForms.login()`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoginLook {
    pub url: String,
    pub user: bool,
    pub password: bool,
    /// How many code fields: one, or one per digit.
    pub otp: usize,
    /// The field is the very one the server already filled and sent.
    pub user_sent: bool,
    pub password_sent: bool,
    pub otp_sent: bool,
    pub submit: bool,
    pub busy: bool,
    pub cookie: bool,
    /// A button or link that leads to the form ("Anmelden").
    pub entry: bool,
    pub error: bool,
    /// A visible check for a person that is not solved yet.
    pub captcha: bool,
    pub passkey: bool,
    pub confirm: bool,
    /// A "Bitte warten" page of a protection service.
    pub interstitial: bool,
    pub signed_in: bool,
    pub loading: bool,
    pub frames: Vec<Frame>,
}

impl LoginLook {
    fn form(&self) -> bool {
        self.user || self.password || self.otp > 0
    }
}

pub struct Credentials<'a> {
    pub username: &'a str,
    pub password: &'a str,
    /// The current code, asked at the moment it is typed.
    pub code: &'a dyn Fn() -> Option<String>,
}

/// How a login ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// The form is on this address, which the login is not saved for. Nothing was filled there.
    Foreign(String),
    /// The values were sent and the page has no form any more. `sure`: it also shows "Abmelden".
    Done {
        page: String,
        sure: bool,
    },
    /// Nothing was sent: the page shows "Abmelden".
    AlreadyIn(String),
    /// No login form on the page and nothing that leads to one.
    NoForm,
    /// A captcha or a passkey. `filled`: user name and password are in the form already.
    NeedsUser {
        filled: bool,
    },
    NeedsCode,
    /// The site waits for a tap on the user's phone.
    NeedsConfirm,
    /// The site refused the user name or the password.
    Refused,
    /// A field did not take its value, or the page did not react.
    Stuck,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sent {
    Nothing,
    User,
    Password,
    Code,
}

/// What to do next, from what the page shows and what was sent so far.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    Cookie,
    Entry,
    Fill,
    Code,
    /// The form did not react: Enter in its field, the other way to send it.
    Again,
    End(End),
}

/// The state of one login.
struct Progress {
    sent: Sent,
    /// Milliseconds since the last thing the server did on the page.
    waited: u64,
    /// Looks in a row without any form.
    empty: usize,
    entries: usize,
    cookie: bool,
    again: bool,
}

/// How long a form may take to come, to go or to say no.
const SETTLE_MS: u64 = 15_000;
/// A page that shows a fresh form again has refused the last one, once it stands that long.
const FRESH_MS: u64 = 1_500;
const APPEAR_MS: u64 = 7_000;

fn next_step(p: &Progress, page: &LoginLook, main: &LoginLook) -> Step {
    use Step::*;
    if main.interstitial && !page.form() {
        return if p.waited < SETTLE_MS {
            Wait
        } else {
            End(self::End::NeedsUser { filled: false })
        };
    }
    if main.cookie && !p.cookie {
        return Cookie;
    }
    if page.form() {
        let old = if page.password {
            page.password_sent
        } else if page.user {
            page.user_sent
        } else {
            page.otp_sent
        };
        if old {
            // The form that was sent still stands there.
            if page.error && !page.busy && p.waited >= 400 {
                return End(refused(p.sent));
            }
            if p.waited < SETTLE_MS || (page.busy && p.waited < 2 * SETTLE_MS) {
                return Wait;
            }
            if page.captcha || main.captcha {
                return End(self::End::NeedsUser { filled: true });
            }
            return if p.again {
                End(self::End::Stuck)
            } else {
                Again
            };
        }
        let asked_again = if page.password {
            matches!(p.sent, Sent::Password | Sent::Code)
        } else if page.user {
            p.sent != Sent::Nothing
        } else {
            p.sent == Sent::Code
        };
        if asked_again {
            return if p.waited >= FRESH_MS || page.error {
                End(refused(p.sent))
            } else {
                Wait
            };
        }
        return if page.password || page.user {
            Fill
        } else {
            Code
        };
    }
    // No form on the page.
    if main.loading && p.waited < SETTLE_MS {
        return Wait;
    }
    match p.sent {
        Sent::Password | Sent::Code => {
            if page.error || main.error {
                return End(refused(p.sent));
            }
            if main.confirm && !main.signed_in {
                return if p.waited < 3_000 {
                    Wait
                } else {
                    End(self::End::NeedsConfirm)
                };
            }
            if main.signed_in || (p.empty >= 3 && p.waited >= FRESH_MS && !main.captcha) {
                return End(done(main));
            }
            if p.waited < SETTLE_MS {
                Wait
            } else if main.captcha {
                End(self::End::NeedsUser { filled: false })
            } else {
                End(done(main))
            }
        }
        _ => {
            if p.sent == Sent::Nothing && main.signed_in {
                return End(self::End::AlreadyIn(main.url.clone()));
            }
            if p.sent == Sent::User && main.error {
                return End(refused(p.sent));
            }
            // The form may still come; a button that leads to it is pressed when it does not.
            if p.waited < 1_500 {
                return Wait;
            }
            if main.entry && p.entries < 3 {
                return Entry;
            }
            let patience = if p.sent == Sent::User || p.entries > 0 {
                SETTLE_MS
            } else {
                APPEAR_MS
            };
            if p.waited < patience {
                Wait
            } else if main.captcha || main.passkey {
                End(self::End::NeedsUser { filled: false })
            } else if p.sent == Sent::User {
                End(self::End::Stuck)
            } else {
                End(self::End::NoForm)
            }
        }
    }
}

fn done(main: &LoginLook) -> End {
    End::Done {
        page: main.url.clone(),
        sure: main.signed_in,
    }
}

fn refused(sent: Sent) -> End {
    if sent == Sent::Code {
        End::NeedsCode
    } else {
        End::Refused
    }
}

/// The document with the login form: the one that asks for the most, the page before its frames.
fn with_form(seen: &[Seen<LoginLook>]) -> &Seen<LoginLook> {
    let rank = |s: &Seen<LoginLook>| {
        usize::from(s.look.password) * 4
            + usize::from(s.look.otp > 0) * 2
            + usize::from(s.look.user)
    };
    seen.iter()
        .rev()
        .max_by_key(|s| rank(s))
        .unwrap_or(&seen[0])
}

/// Opens `url`. A page that is slow to finish loading is no failure as long as the browser is on it.
pub fn open(driver: &dyn Driver, url: &str) -> Result<(), String> {
    let answers = driver.batch(&[json!(["open", url])])?;
    if answers.first().is_some_and(step_ok) {
        return Ok(());
    }
    if current_origin(driver).is_some() {
        Ok(())
    } else {
        Err("Die Seite ließ sich nicht öffnen.".into())
    }
}

/// The origin of the page the browser shows, if it shows a web page.
pub fn current_origin(driver: &dyn Driver) -> Option<String> {
    let answers = driver.batch(&[json!(["get", "url"])]).ok()?;
    let step = answers.first().filter(|step| step_ok(step))?;
    page_origin(step["result"]["url"].as_str()?)
}

/// Signs in on the page the browser shows. `foreign` says whether the login may not be filled on an
/// address; it is asked for the page and for the frame of the form, before every value.
pub fn login(
    driver: &dyn Driver,
    login: &Credentials<'_>,
    foreign: &dyn Fn(&str) -> bool,
) -> Result<End, String> {
    let mut p = Progress {
        sent: Sent::Nothing,
        waited: 0,
        empty: 0,
        entries: 0,
        cookie: false,
        again: false,
    };
    let mut unread = 0;
    let mut since = Instant::now();
    let mut slept = 0;
    // The limit is only the last resort: every branch of `next_step` ends by its own time.
    for _ in 0..400 {
        // Not a page that cannot be read for a moment: nothing is tried again.
        if driver.stopped() {
            return Err(STOPPED.into());
        }
        let seen = match look::<LoginLook>(driver, "orbitForms.login()", |l| &l.frames) {
            Ok(seen) => seen,
            // Between two pages there is nothing to read.
            Err(error) => {
                unread += 1;
                if unread > 12 {
                    return Err(error);
                }
                driver.sleep(Duration::from_millis(700));
                slept += 700;
                continue;
            }
        };
        unread = 0;
        let main = &seen[0].look;
        let form = with_form(&seen);
        p.empty = if form.look.form() { 0 } else { p.empty + 1 };
        // The clock, and in tests (which do not wait) the time that would have passed.
        p.waited = slept.max(u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX));
        let step = next_step(&p, &form.look, main);
        if !matches!(step, Step::Wait) {
            since = Instant::now();
            slept = 0;
        }
        let origin = page_origin(&form.look.url);
        let main_origin = page_origin(&main.url);
        match step {
            Step::Wait => {
                driver.sleep(Duration::from_millis(500));
                slept += 500;
            }
            Step::End(end) => {
                if matches!(end, End::Refused | End::Stuck) {
                    forget_password(driver, form);
                }
                return Ok(end);
            }
            Step::Cookie => {
                p.cookie = true;
                if let Some(origin) = &main_origin {
                    push(driver, "cookie", &[], origin);
                }
            }
            Step::Entry => {
                p.entries += 1;
                if let Some(origin) = &main_origin {
                    push(driver, "entry", &[], origin);
                }
            }
            Step::Again => {
                p.again = true;
                let mark = if form.look.password {
                    "password"
                } else {
                    "user"
                };
                if let Some(origin) = &origin {
                    enter_in(driver, mark, &form.path, origin);
                }
            }
            Step::Fill | Step::Code => {
                for url in [&main.url, &form.look.url] {
                    if foreign(url) {
                        return Ok(End::Foreign(url.clone()));
                    }
                }
                let origin = origin
                    .ok_or("Der Browser zeigt keine Webseite; es wurde nichts eingetragen.")?;
                match fill_page(driver, login, form, main, &origin, &mut p)? {
                    Some(end) => {
                        if end == End::Stuck {
                            forget_password(driver, form);
                        }
                        return Ok(end);
                    }
                    None => continue,
                }
            }
        }
    }
    Ok(End::Stuck)
}

/// A password the page refused or did not take does not stay in it: the Orbi looks at the page next.
fn forget_password(driver: &dyn Driver, form: &Seen<LoginLook>) {
    if form.look.password {
        let mut steps = enter(&form.path);
        steps.push(call(r#"orbitForms.clear(["password"])"#));
        let _ = driver.batch(&steps);
    }
}

/// Fills what the page asks for and sends it. `Some`: the login ends here.
fn fill_page(
    driver: &dyn Driver,
    login: &Credentials<'_>,
    form: &Seen<LoginLook>,
    main: &LoginLook,
    origin: &str,
    p: &mut Progress,
) -> Result<Option<End>, String> {
    let page = &form.look;
    let spot = |mark: &'static str| Spot {
        mark,
        path: &form.path,
        origin,
    };
    let mut last = "user";
    if page.user && !page.user_sent && !login.username.is_empty() {
        let want = Want::text(login.username);
        if !write(driver, spot("user"), login.username, &want)? {
            return Ok(Some(End::Stuck));
        }
    } else if page.user && !page.password {
        return Ok(Some(End::Stuck)); // the page asks for a name the entry does not have
    }
    if page.password {
        last = "password";
        if !write(
            driver,
            spot("password"),
            login.password,
            &Want::text(login.password),
        )? {
            return Ok(Some(End::Stuck));
        }
    }
    if page.otp > 0 {
        let Some(code) = (login.code)() else {
            return Ok(Some(End::NeedsCode));
        };
        let boxes: Vec<String> = if page.otp == 1 {
            vec![code]
        } else {
            code.chars().map(String::from).collect()
        };
        for (i, part) in boxes.iter().enumerate().take(page.otp) {
            let mark = format!("otp{i}");
            let spot = Spot {
                mark: &mark,
                path: &form.path,
                origin,
            };
            // The last digit may send the form by itself; then the field is gone and that is fine.
            if !write(driver, spot, part, &Want::text(part))? && i + 1 < boxes.len() {
                return Ok(Some(End::Stuck));
            }
        }
        last = "otp0";
    }
    if page.captcha || main.captcha {
        // Some checks solve themselves within seconds; the others need the user.
        let mut solved = false;
        for _ in 0..8 {
            driver.sleep(Duration::from_millis(1000));
            let open = look::<LoginLook>(driver, "orbitForms.login()", |l| &l.frames)?;
            if !open.iter().any(|s| s.look.captcha) {
                solved = true;
                break;
            }
        }
        if !solved {
            return Ok(Some(End::NeedsUser { filled: true }));
        }
    }
    let mut steps = enter(&form.path);
    steps.push(call("orbitForms.sent()"));
    let _ = driver.batch(&steps);
    p.sent = if page.otp > 0 && !page.password && !page.user {
        Sent::Code
    } else if page.password {
        Sent::Password
    } else {
        Sent::User
    };
    p.again = false;
    // The form's own button; Enter in the field when there is none (or it stays off).
    if !(page.submit && push(driver, "submit", &form.path, origin)) {
        enter_in(driver, last, &form.path, origin);
    }
    Ok(None)
}

/// Presses a marked button, waiting up to two seconds for one that is switched off.
fn push(driver: &dyn Driver, mark: &str, path: &[usize], origin: &str) -> bool {
    let spot = Spot { mark, path, origin };
    for _ in 0..5 {
        if let Ok(Some(how)) = ready(driver, spot) {
            // An unclear press counts as pressed: it must not happen twice.
            return press(driver, spot, how).unwrap_or(true);
        }
        driver.sleep(Duration::from_millis(400));
    }
    false
}

/// Enter in a marked field.
fn enter_in(driver: &dyn Driver, mark: &str, path: &[usize], origin: &str) {
    let mut steps = enter(path);
    steps.push(Spot { mark, path, origin }.call("focus"));
    steps.push(json!(["press", "Enter"]));
    let _ = driver.batch(&steps);
}

#[cfg(test)]
pub mod lab;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A browser that answers from a list of pages; typed text and keys are written down.
    pub(crate) struct Script {
        pub(crate) pages: RefCell<Vec<Value>>,
        pub(crate) log: RefCell<Vec<String>>,
    }

    impl Script {
        pub(crate) fn new(pages: Vec<Value>) -> Self {
            Self {
                pages: RefCell::new(pages),
                log: RefCell::new(vec![]),
            }
        }

        pub(crate) fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl Driver for Script {
        fn batch(&self, commands: &[Value]) -> Result<Vec<Value>, String> {
            let fine = |v: Value| json!({"success": true, "error": null, "result": {"result": v.to_string()}});
            Ok(commands
                .iter()
                .map(|step| {
                    let word = step[0].as_str().unwrap();
                    let text = step[1].as_str().unwrap_or_default();
                    if word == "get" {
                        // Tests of a whole login: the page after `open`.
                        let mut pages = self.pages.borrow_mut();
                        let page = if pages.len() > 1 { pages.remove(0) } else { pages[0].clone() };
                        return json!({"success": true, "error": null, "result": {"url": page["url"]}});
                    }
                    if word != "eval" {
                        if word != "frame" {
                            let said = step[2].as_str().unwrap_or(text);
                            self.log.borrow_mut().push(format!("{word} {said}"));
                        }
                        return fine(json!(true));
                    }
                    let asked = text.rsplit("JSON.stringify(").next().unwrap();
                    if asked.starts_with("orbitForms.login()") {
                        let mut pages = self.pages.borrow_mut();
                        let page = if pages.len() > 1 {
                            pages.remove(0)
                        } else {
                            pages[0].clone()
                        };
                        return fine(page);
                    }
                    let name = asked.split(['.', '(']).nth(1).unwrap();
                    let mark = asked.split('"').nth(1).unwrap_or_default();
                    if ["focus", "ready", "hit"].contains(&name) {
                        self.log.borrow_mut().push(format!("{name} {mark}"));
                    }
                    fine(match name {
                        "check" => json!({"ok": true}),
                        "ready" => json!("key"),
                        _ => json!(true),
                    })
                })
                .collect())
        }

        fn sleep(&self, _: Duration) {}
    }

    /// A `Script` whose password field takes nothing, or whose turn ends in the middle.
    struct Trouble {
        script: Script,
        refuses: bool,
        /// The turn is stopped after so many looks at the page.
        stops_after: usize,
        looks: Cell<usize>,
        /// How often the password was taken out of the page
        cleared: Cell<usize>,
    }

    impl Trouble {
        fn new(pages: Vec<Value>) -> Self {
            Self {
                script: Script::new(pages),
                refuses: false,
                stops_after: usize::MAX,
                looks: Cell::new(0),
                cleared: Cell::new(0),
            }
        }

        fn login(&self) -> Result<End, String> {
            let anna = Credentials {
                username: "anna",
                password: "geheim",
                code: &|| None,
            };
            login(self, &anna, &|_| false)
        }
    }

    impl Driver for Trouble {
        fn batch(&self, commands: &[Value]) -> Result<Vec<Value>, String> {
            let mut answers = self.script.batch(commands)?;
            for (step, answer) in commands.iter().zip(answers.iter_mut()) {
                let text = step[1].as_str().unwrap_or_default();
                let asked = text.rsplit("JSON.stringify(").next().unwrap_or_default();
                if asked.starts_with("orbitForms.login()") {
                    self.looks.set(self.looks.get() + 1);
                } else if asked.starts_with(r#"orbitForms.clear(["password"])"#) {
                    self.cleared.set(self.cleared.get() + 1);
                } else if self.refuses && asked.starts_with(r#"orbitForms.check("password""#) {
                    answer["result"]["result"] = json!(r#"{"ok":false}"#);
                }
            }
            Ok(answers)
        }

        fn sleep(&self, _: Duration) {}

        fn stopped(&self) -> bool {
            self.looks.get() >= self.stops_after
        }
    }

    const SITE: &str = "https://shop.example/login";

    fn run(pages: Vec<Value>, code: Option<&str>) -> (End, Vec<String>) {
        let script = Script::new(pages);
        let code = code.map(String::from);
        let end = login(
            &script,
            &Credentials {
                username: "anna",
                password: "geheim",
                code: &|| code.clone(),
            },
            &|url| !url.starts_with("https://shop.example"),
        )
        .unwrap();
        (end, script.log())
    }

    fn home() -> End {
        End::Done {
            page: "https://shop.example/home".into(),
            sure: true,
        }
    }

    fn page(more: Value) -> Value {
        let mut page = json!({"url": SITE});
        for (key, value) in more.as_object().unwrap() {
            page[key] = value.clone();
        }
        page
    }

    #[test]
    fn a_form_on_one_page_is_filled_and_sent_with_its_own_button() {
        let (end, log) = run(
            vec![
                page(json!({"user": true, "password": true, "submit": true})),
                json!({"url": "https://shop.example/home", "signedIn": true}),
            ],
            None,
        );
        assert_eq!(end, home());
        assert_eq!(
            log,
            [
                "focus user",
                "keyboard anna",
                "focus password",
                "keyboard geheim",
                "ready submit",
                "ready submit",
                "press Enter"
            ]
        );
    }

    #[test]
    fn a_password_page_that_comes_late_is_waited_for() {
        let mut pages = vec![page(json!({"user": true, "submit": true}))];
        pages.extend(vec![page(json!({})); 9]);
        pages.push(page(json!({"password": true, "submit": true})));
        pages.push(json!({"url": "https://shop.example/home", "signedIn": true}));
        let (end, log) = run(pages, None);
        assert_eq!(end, home());
        assert!(log.contains(&"keyboard geheim".to_string()), "{log:?}");
    }

    #[test]
    fn a_page_without_a_form_is_never_called_signed_in() {
        let (end, log) = run(vec![page(json!({}))], None);
        assert_eq!(end, End::NoForm);
        assert!(log.is_empty());
        let (end, _) = run(vec![page(json!({"signedIn": true}))], None);
        assert_eq!(end, End::AlreadyIn(SITE.into()));
    }

    #[test]
    fn a_slow_answer_is_no_wrong_password() {
        let form = page(json!({"user": true, "password": true, "submit": true}));
        let sent = page(
            json!({"user": true, "password": true, "submit": true, "userSent": true, "passwordSent": true, "busy": true}),
        );
        let mut pages = vec![form.clone()];
        pages.extend(vec![sent.clone(); 14]);
        pages.push(json!({"url": "https://shop.example/home", "signedIn": true}));
        assert_eq!(run(pages, None).0, home());
        // The same form with an error, or a fresh empty one, is a refusal.
        let mut wrong = sent.clone();
        wrong["error"] = json!(true);
        wrong["busy"] = json!(false);
        assert_eq!(run(vec![form.clone(), sent, wrong], None).0, End::Refused);
        assert_eq!(run(vec![form], None).0, End::Refused);
    }

    #[test]
    fn nothing_is_typed_on_a_foreign_page_or_frame() {
        let (end, log) = run(
            vec![json!({"url": "https://boese.example/x", "user": true, "password": true})],
            None,
        );
        assert_eq!(end, End::Foreign("https://boese.example/x".into()));
        assert!(log.is_empty());
        // The page is fine, the form is in a frame of somebody else.
        let main = page(
            json!({"frames": [{"i": 0, "url": "https://sso.example/f", "width": 300, "height": 300}]}),
        );
        let frame = json!({"url": "https://sso.example/f", "user": true, "password": true});
        let (end, log) = run(vec![main, frame], None);
        assert_eq!(end, End::Foreign("https://sso.example/f".into()));
        assert!(log.is_empty());
    }

    #[test]
    fn the_code_is_typed_when_the_entry_has_one_and_asked_for_when_not() {
        let pages = || {
            vec![
                page(json!({"user": true, "password": true, "submit": true})),
                page(json!({"otp": 6, "submit": true})),
                json!({"url": "https://shop.example/home", "signedIn": true}),
            ]
        };
        let (end, log) = run(pages(), Some("492817"));
        assert_eq!(end, home());
        assert!(log.contains(&"focus otp5".into()) && log.contains(&"keyboard 7".into()));
        assert_eq!(run(pages(), None).0, End::NeedsCode);
    }

    #[test]
    fn a_visible_check_gets_the_filled_form_and_then_the_user() {
        let captcha =
            page(json!({"user": true, "password": true, "submit": true, "captcha": true}));
        let (end, log) = run(vec![captcha], None);
        assert_eq!(end, End::NeedsUser { filled: true });
        assert!(log.contains(&"keyboard geheim".into()));
        assert!(!log.contains(&"press Enter".into()));
        assert_eq!(
            run(vec![page(json!({"passkey": true}))], None).0,
            End::NeedsUser { filled: false }
        );
    }

    #[test]
    fn a_password_the_page_did_not_take_does_not_stay_in_it() {
        let form = page(json!({"user": true, "password": true, "submit": true}));
        let site = Trouble {
            refuses: true,
            ..Trouble::new(vec![form])
        };
        assert_eq!(site.login(), Ok(End::Stuck));
        let log = site.script.log();
        assert!(log.contains(&"keyboard geheim".into()), "{log:?}");
        assert!(!log.contains(&"press Enter".into()), "{log:?}");
        assert_eq!(site.cleared.get(), 1);
        // Whoever goes on with the form still needs it there: with a code, or after a captcha.
        let code = page(json!({"password": true, "otp": 6, "submit": true}));
        let site = Trouble::new(vec![code]);
        assert_eq!(site.login(), Ok(End::NeedsCode));
        assert_eq!(site.cleared.get(), 0);
        let captcha = page(json!({"password": true, "submit": true, "captcha": true}));
        let site = Trouble::new(vec![captcha]);
        assert_eq!(site.login(), Ok(End::NeedsUser { filled: true }));
        assert_eq!(site.cleared.get(), 0);
    }

    #[test]
    fn a_stopped_turn_types_and_presses_nothing_more() {
        let pages = || {
            vec![
                page(json!({})),
                page(json!({"user": true, "password": true, "submit": true})),
                json!({"url": "https://shop.example/home", "signedIn": true}),
            ]
        };
        let site = Trouble {
            stops_after: 1,
            ..Trouble::new(pages())
        };
        assert_eq!(site.login(), Err(STOPPED.into()));
        assert_eq!(site.looks.get(), 1);
        assert!(site.script.log().is_empty());
        assert_eq!(Trouble::new(pages()).login(), Ok(home()));
    }

    #[test]
    fn a_button_that_leads_to_the_form_is_pressed() {
        let start = page(json!({"entry": true}));
        let (end, log) = run(
            vec![
                start.clone(),
                start.clone(),
                start.clone(),
                start,
                page(json!({"user": true, "password": true, "submit": true})),
                json!({"url": "https://shop.example/home", "signedIn": true}),
            ],
            None,
        );
        assert_eq!(end, home());
        assert_eq!(log[0], "ready entry");
    }

    #[test]
    fn values_are_only_on_stdin() {
        let args = batch_args(&["--profile".to_string(), "/p".into()]);
        assert_eq!(args[2..], ["batch", "--json", "--omit-command", "--bail"]);
    }

    #[test]
    fn a_browser_that_hangs_is_stopped_at_the_limit() {
        let mut slow = Command::new("sleep");
        slow.arg("5");
        let started = Instant::now();
        assert!(limited_with_stdin(slow, b"", Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
        let output =
            limited_with_stdin(Command::new("cat"), b"[1]", Duration::from_secs(5)).unwrap();
        assert_eq!(output.stdout, b"[1]");
    }

    #[test]
    fn an_origin_is_written_like_the_page_writes_it() {
        assert_eq!(
            page_origin("https://a.example:443/x?y"),
            Some("https://a.example".into())
        );
        assert_eq!(
            page_origin("http://127.0.0.1:4300/x"),
            Some("http://127.0.0.1:4300".into())
        );
        assert_eq!(page_origin("about:blank"), None);
        assert_eq!(page_origin("data:text/html,x"), None);
    }
}
