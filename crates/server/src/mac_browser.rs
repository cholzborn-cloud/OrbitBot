//! The browser of an Orbi straight on a Mac (ADR 38): the user's Google Chrome without a window, in a
//! sandbox and with a profile of the Orbi, driven by `agent-browser` as in the container.
//!
//! ```text
//! agent-browser ──ws://127.0.0.1:<port>/<token>──▶ this server ──pipe──▶ Google Chrome
//! (sandbox of the Orbi)                                                  (sandbox `browser`)
//! ```
//!
//! Chrome's own debugging port asks nobody who they are: every program on the Mac could take over the
//! logins in that browser. So Chrome opens no port at all (`--remote-debugging-pipe`), and the server
//! passes the messages on, only for the token. The Orbi finds it in a file it can read and not change
//! (`run/browser.json`). `agent-browser` hands it to its background process as a variable; another
//! Orbi can neither read that (`kern.proc` in `seatbelt/denials.sb`) nor reach the port. Web pages are
//! turned away: they send an `Origin`.
//!
//! Chrome starts with the first command and ends when nobody has used it for a while after the run
//! (longer when the page waits for a code), when the Orbi is stopped and with the server. One Chrome per
//! Orbi; several `agent-browser` sessions share it.

use crate::computer::{Jail, MacRoots};
use crate::seatbelt;
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

pub const COMMAND: &str = "agent-browser";
/// In the Orbi's folder. `run` is the one place it can read and not change.
const CONFIG: &str = "run/browser.json";
/// Chrome's profile, in the folder the sandbox gives to the browser
const PROFILE: &str = "browser/chrome";
/// Where downloads land, in the folder of the Orbi. Chrome makes it with the first one.
const DOWNLOADS: &str = "workspace/downloads";
/// What Chrome leaves behind to keep a second one out. After a crash, or when the Mac got a new name,
/// it would refuse to start because of them.
const LOCKS: [&str; 3] = ["SingletonLock", "SingletonCookie", "SingletonSocket"];

/// Without a run, an open browser waits this long for the next one: "log in there, I go on" keeps its
/// page.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// The same when a login waits for a code or a tap on the phone: the page and what it remembers only
/// while it is open are gone with Chrome, and the code is worth nothing then.
const CODE_WAIT: Duration = Duration::from_secs(30 * 60);
/// `agent-browser` stays in the background and ends itself after this time without a command. Longer
/// than `CODE_WAIT`: it holds the page.
const DRIVER_IDLE_MS: &str = "2400000";
/// The first start after an update takes long: macOS checks all of Chrome (17 s on a busy Mac).
/// `agent-browser` waits 30 s for an answer.
const START_LIMIT: Duration = Duration::from_secs(28);
/// What a client may say before Chrome is there
const EARLY_MAX: usize = 64;
/// Chrome writes cookies and logins when it ends; killed at once, a fresh login would be lost.
const END_GRACE: Duration = Duration::from_secs(3);
/// The same for all browsers at the end of the server, which has 5 seconds itself.
const ALL_GRACE: Duration = Duration::from_secs(2);
/// One message, for example a picture of a long page
const MESSAGE_MAX: usize = 128 << 20;

/// Lets Chrome find its two pipes where it looks for them (3 to read, 4 to write) and nothing else.
pub const PIPES: &str = r#"exec 3<&0 4>&1 </dev/null >/dev/null; exec "$0" "$@""#;

/// Google Chrome on this Mac, as the resolved folder of the app.
pub fn chrome() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [Some(PathBuf::from("/")), home]
        .into_iter()
        .flatten()
        .map(|place| place.join("Applications/Google Chrome.app"))
        .find(|app| program(app).is_file())
        .and_then(|app| app.canonicalize().ok())
}

pub fn program(chrome: &Path) -> PathBuf {
    chrome.join("Contents/MacOS/Google Chrome")
}

/// The file of the program and when it was written: another one after every update of Chrome.
type Build = (u64, i64);

fn build(chrome: &Path) -> Option<Build> {
    let file = program(chrome).metadata().ok()?;
    Some((file.ino(), file.mtime()))
}

/// No window, no question, no keychain, nothing on the side. `--no-sandbox`: macOS starts no sandbox
/// inside another one; the one around all of Chrome stays (`seatbelt/browser.sb`).
///
/// `locale` is the `LANG` of the server, which the app sets. In the sandbox Chrome cannot read the
/// languages of the user and takes English: shops then answered in English and with other prices.
fn arguments(profile: &Path, locale: &str) -> Vec<String> {
    let mut args: Vec<String> = [
        "--headless=new",
        "--remote-debugging-pipe",
        "--no-sandbox",
        "--no-first-run",
        "--no-default-browser-check",
        "--password-store=basic",
        "--use-mock-keychain",
        "--disable-breakpad",
        "--disable-component-update",
        "--disable-background-networking",
        "--disable-sync",
        "--disable-features=MediaRouter,DialMediaRouteProvider",
        "--hide-crash-restore-bubble",
        "--mute-audio",
        // Chrome takes up to 1 GB for each Orbi otherwise, on the disk of the user.
        "--disk-cache-size=104857600",
        "--window-size=1280,900",
    ]
    .map(String::from)
    .into();
    if let Some((language, region)) = locale.split('.').next().and_then(|l| l.split_once('_')) {
        let english = if language == "en" { "" } else { ",en-US,en" };
        args.push(format!("--lang={language}-{region}"));
        args.push(format!(
            "--accept-lang={language}-{region},{language}{english}"
        ));
    }
    args.push(format!("--user-data-dir={}", profile.display()));
    args.push("about:blank".into());
    args
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The callers come from blocking threads and from tests without a runtime.
fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("browser")
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The browsers of all Orbis of this server. Everything here blocks.
#[derive(Debug)]
pub struct Browsers {
    roots: MacRoots,
    jail: Arc<dyn Jail>,
    find: fn() -> Option<PathBuf>,
    idle: Duration,
    doors: Mutex<HashMap<String, Arc<Door>>>,
    /// One per Orbi as long as the server runs: an `agent-browser` still in the background after its
    /// Chrome ended finds the next one.
    tokens: Mutex<HashMap<String, String>>,
}

impl Browsers {
    pub fn new(roots: MacRoots, jail: Arc<dyn Jail>) -> Browsers {
        Browsers {
            roots,
            jail,
            find: chrome,
            idle: IDLE,
            doors: Mutex::default(),
            tokens: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub fn with(self, idle: Duration, find: fn() -> Option<PathBuf>) -> Browsers {
        Browsers { idle, find, ..self }
    }

    pub fn has_chrome(&self) -> bool {
        (self.find)().is_some()
    }

    /// `agent-browser` is loaded (`programs.rs`).
    pub fn has_driver(&self) -> bool {
        self.roots.programs.join("bin").join(COMMAND).is_file()
    }

    pub fn ready(&self) -> bool {
        self.has_driver() && self.has_chrome()
    }

    fn door(&self, bot: &str) -> Option<Arc<Door>> {
        lock(&self.doors).get(bot).cloned()
    }

    /// There is a way to the Orbi's browser, whether Chrome runs or not.
    pub fn is_open(&self, bot: &str) -> bool {
        self.door(bot).is_some()
    }

    /// Before `Jail::prepare` looks whether somebody else took the Orbi's ports: the server itself is
    /// not somebody else. An open browser stays.
    pub fn before_run(&self, bot: &str) {
        if self.door(bot).is_some_and(|door| !door.is_open()) {
            let door = lock(&self.doors).remove(bot);
            if let Some(door) = door {
                door.release();
            }
        }
    }

    /// Ends the Orbi's Chrome when it was updated since it started: the old one may miss its files. The
    /// next command starts the new one.
    pub fn end_outdated(&self, bot: &str) {
        let now = (self.find)().and_then(|chrome| build(&chrome));
        if let Some(door) = self.door(bot)
            && door.is_open()
            && *lock(&door.started) != now
        {
            self.close(bot);
        }
    }

    /// The Orbi can use its browser from now on. Its folders are there (`Jail::prepare`).
    pub fn open(&self, bot: &str) -> Result<(), String> {
        let mut doors = lock(&self.doors);
        if doors.contains_key(bot) {
            return Ok(());
        }
        let door = Door::open(self, bot)?;
        doors.insert(bot.into(), door);
        Ok(())
    }

    pub fn run_started(&self, bot: &str) {
        if let Some(door) = self.door(bot) {
            door.working.send_replace(true);
            // After `working`, and `end_when_idle` reads them the other way round: otherwise it could
            // see the short time without the run and end the page the Orbi comes back to.
            door.patience.send_replace(door.idle);
        }
    }

    /// The page waits for something only the user has. After this run the browser stays longer than
    /// usual, until the next one starts.
    pub fn wait_for_user(&self, bot: &str) {
        if let Some(door) = self.door(bot) {
            door.patience.send_replace(door.idle.max(CODE_WAIT));
        }
    }

    pub fn run_ended(&self, bot: &str) {
        if let Some(door) = self.door(bot) {
            door.working.send_replace(false);
        }
    }

    /// Ends the Orbi's Chrome and closes the way to it.
    pub fn close(&self, bot: &str) {
        let door = lock(&self.doors).remove(bot);
        if let Some(door) = door {
            door.shut();
        }
    }

    /// Before the server ends: every Chrome gets the chance to write its cookies. Not for long, the
    /// jail ends what is left.
    pub fn close_all(&self) {
        let doors = std::mem::take(&mut *lock(&self.doors));
        let (done, wait) = std::sync::mpsc::channel::<()>();
        for door in doors.into_values() {
            let done = done.clone();
            std::thread::spawn(move || {
                door.shut();
                drop(done);
            });
        }
        drop(done);
        let _ = wait.recv_timeout(ALL_GRACE);
    }

    /// What `agent-browser` needs to know in the Orbi's sandbox; empty as long as nothing is open. No
    /// secret: only where the file with it is.
    pub fn env(&self, bot: &str) -> Vec<(String, String)> {
        let Some(door) = self.door(bot) else {
            return Vec::new();
        };
        let (first, last) = (door.port + 1, door.port + seatbelt::PORTS - 1);
        let text = |path: PathBuf| path.display().to_string();
        vec![
            (
                "AGENT_BROWSER_CONFIG".into(),
                text(self.roots.orbi(bot).join(CONFIG)),
            ),
            // Unix sockets are only allowed there, and only there the path is short enough for one.
            (
                "AGENT_BROWSER_SOCKET_DIR".into(),
                text(self.roots.tmp.join(bot)),
            ),
            (
                "AGENT_BROWSER_IDLE_TIMEOUT_MS".into(),
                DRIVER_IDLE_MS.into(),
            ),
            ("AGENT_BROWSER_NO_VERSION_CHECK".into(), "1".into()),
            // For `botctl browser download` (`bin/botctl/download.rs`)
            (
                "ORBITBOT_DOWNLOADS".into(),
                text(self.roots.orbi(bot).join(DOWNLOADS)),
            ),
            // Where it can start a page of its own and look at it (`modules/computer.md`)
            ("ORBITBOT_PORTS".into(), format!("{first}-{last}")),
        ]
    }
}

/// The way to one Orbi's browser: a port of the Orbi on which the server listens.
#[derive(Debug)]
struct Door {
    bot: String,
    port: u16,
    token: String,
    own: PathBuf,
    jail: Arc<dyn Jail>,
    find: fn() -> Option<PathBuf>,
    idle: Duration,
    /// A run of the Orbi goes on: its browser stays, also while it waits for the user.
    working: watch::Sender<bool>,
    /// How long the browser stays without a run: `idle`, or longer after `wait_for_user`
    patience: watch::Sender<Duration>,
    /// Held while Chrome starts, so two commands at once start one.
    browser: tokio::sync::Mutex<Option<Arc<Browser>>>,
    /// Chrome runs.
    open: AtomicBool,
    /// The Chrome that was started last
    started: Mutex<Option<Build>>,
    /// `None`: closed.
    listener: Mutex<Option<Listener>>,
}

/// The task that holds the port, and how to see that it let go of it.
#[derive(Debug)]
struct Listener {
    task: tokio::task::AbortHandle,
    released: std::sync::mpsc::Receiver<()>,
}

impl Drop for Door {
    fn drop(&mut self) {
        if let Some(listener) = lock(&self.listener).take() {
            listener.task.abort();
        }
    }
}

impl Door {
    fn open(browsers: &Browsers, bot: &str) -> Result<Arc<Door>, String> {
        let port = browsers.jail.browser_port(bot)?;
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| format!("port {port}: {e}"))?;
        let door = Arc::new(Door {
            bot: bot.into(),
            port,
            token: lock(&browsers.tokens)
                .entry(bot.into())
                .or_insert_with(|| crate::hex(&crate::random_bytes(24)))
                .clone(),
            own: browsers.roots.orbi(bot),
            jail: browsers.jail.clone(),
            find: browsers.find,
            idle: browsers.idle,
            working: watch::Sender::new(false),
            patience: watch::Sender::new(browsers.idle),
            browser: Default::default(),
            open: AtomicBool::new(false),
            started: Mutex::default(),
            listener: Mutex::default(),
        });
        let address = format!("ws://127.0.0.1:{port}/{}", door.token);
        let config = json!({ "cdp": address }).to_string();
        seatbelt::write_file(&door.own, CONFIG, config.as_bytes())?;
        let runtime = runtime()?;
        let _inside = runtime.enter();
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        // Weak: a door nobody holds any more closes, instead of being held by its own listener.
        let routes = Router::new()
            .route("/{token}", get(connect))
            .with_state(Arc::downgrade(&door));
        let (holds, released) = std::sync::mpsc::channel::<()>();
        let task = runtime.spawn(async move {
            let _holds = holds; // goes after the listener
            if let Err(e) = axum::serve(listener, routes).await {
                warn!("browser", "The way to a browser ended: {e}");
            }
        });
        *lock(&door.listener) = Some(Listener {
            task: task.abort_handle(),
            released,
        });
        Ok(door)
    }

    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// The running Chrome, or a new one.
    async fn browser(self: &Arc<Self>) -> Result<Arc<Browser>, String> {
        let mut slot = self.browser.lock().await;
        if let Some(browser) = slot.as_ref().filter(|b| !b.is_gone()) {
            return Ok(browser.clone());
        }
        let door = self.clone();
        let command = tokio::task::spawn_blocking(move || door.command())
            .await
            .map_err(|e| e.to_string())??;
        let browser = Browser::start(command, self).await?;
        if lock(&self.listener).is_none() {
            browser.end().await;
            return Err("the Orbi was stopped in the meantime".into());
        }
        *slot = Some(browser.clone());
        Ok(browser)
    }

    /// Looks for Chrome at every start: it may have been updated, moved or deleted since the last one.
    fn command(&self) -> Result<std::process::Command, String> {
        let chrome = (self.find)().ok_or("Google Chrome is not installed")?;
        // One that a crashed server left behind has the profile open.
        self.jail.end_browser(&self.bot)?;
        for file in LOCKS {
            seatbelt::remove_file(&self.own, &format!("{PROFILE}/{file}"))?;
        }
        *lock(&self.started) = build(&chrome);
        let locale = std::env::var("LANG").unwrap_or_default();
        let args = arguments(&self.own.join(PROFILE), &locale);
        self.jail.browser(&self.bot, &chrome, &args)
    }

    /// Lets go of the port. Blocks until it is free: the same Orbi may want it again right away.
    fn release(&self) {
        let listener = lock(&self.listener).take();
        if let Some(listener) = listener {
            listener.task.abort();
            // Nothing is ever sent, the end of the sender is the answer.
            let _ = listener.released.recv_timeout(END_GRACE);
        }
    }

    /// Blocks until Chrome is gone.
    fn shut(&self) {
        self.release();
        // Busy: Chrome is just starting. `browser` sees that the listener is gone and ends it.
        let running = self.browser.try_lock().ok().and_then(|mut s| s.take());
        if let (Some(browser), Ok(runtime)) = (running, runtime()) {
            let (done, wait) = std::sync::mpsc::channel();
            runtime.spawn(async move {
                browser.end().await;
                let _ = done.send(());
            });
            let _ = wait.recv_timeout(END_GRACE * 3);
        }
    }
}

async fn connect(
    State(door): State<Weak<Door>>,
    UrlPath(token): UrlPath<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(door) = door.upgrade() else {
        return StatusCode::GONE.into_response();
    };
    if headers.contains_key(header::ORIGIN) || !same(&token, &door.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if (door.find)().is_none() {
        warn!("browser", "Google Chrome is gone, {} needs it", door.bot);
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    upgrade
        .max_message_size(MESSAGE_MAX)
        .max_frame_size(MESSAGE_MAX)
        .on_upgrade(move |mut socket| async move {
            let bot = door.bot.clone();
            // A task of its own: it goes on when the client leaves, and the next one finds Chrome there.
            let start = tokio::spawn(async move { door.browser().await });
            match wait_for_chrome(&mut socket, start).await {
                Some(Ok((browser, early))) => browser.serve(socket, early).await,
                Some(Err(e)) => warn!("browser", "Google Chrome did not start for {bot}: {e}"),
                None => {}
            }
        })
}

type Started = Result<Arc<Browser>, String>;

/// Chrome and what the client said until it was there; `None` when the client left. `agent-browser` asks
/// for the version first, on a connection of its own, and gives up after 5 seconds. Chrome may need
/// longer to start, so the server says in its place that there is a browser.
async fn wait_for_chrome(
    socket: &mut WebSocket,
    mut start: tokio::task::JoinHandle<Started>,
) -> Option<Result<(Arc<Browser>, Vec<String>), String>> {
    let mut early = Vec::new();
    loop {
        tokio::select! {
            biased;
            started = &mut start => {
                let started = started.unwrap_or_else(|e| Err(e.to_string()));
                return Some(started.map(|browser| (browser, early)));
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Some(answer) = version_answer(text.as_str()) {
                        socket.send(Message::Text(answer.into())).await.ok()?;
                    } else if early.len() < EARLY_MAX {
                        early.push(text.as_str().to_string());
                    } else {
                        return None;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// The answer to `Browser.getVersion` as long as Chrome cannot give it.
fn version_answer(call: &str) -> Option<String> {
    let head: Head = serde_json::from_str(call).ok()?;
    if head.method.as_deref() != Some("Browser.getVersion") {
        return None;
    }
    let version = json!({
        "protocolVersion": "1.3",
        "product": "Chrome",
        "revision": "",
        "userAgent": "",
        "jsVersion": "",
    });
    Some(json!({ "id": head.id?, "result": version }).to_string())
}

/// Waits until Chrome is gone.
async fn ended(gone: &mut watch::Receiver<bool>) {
    let _ = gone.wait_for(|gone| *gone).await;
}

/// Compares in the same time wherever the first difference is.
fn same(given: &str, right: &str) -> bool {
    given.len() == right.len()
        && given
            .bytes()
            .zip(right.bytes())
            .fold(0, |all, (a, b)| all | (a ^ b))
            == 0
}

/// A running Chrome and those who drive it. Chrome's pipe knows one speaker only. So every client gets
/// a DevTools session of its own on the browser (`Target.attachToBrowserTarget`) and numbers that
/// belong to no other one; when it leaves, its session takes everything with it that it opened.
#[derive(Debug)]
struct Browser {
    bot: String,
    jail: Arc<dyn Jail>,
    to_chrome: mpsc::UnboundedSender<String>,
    clients: Mutex<Clients>,
    gone: watch::Sender<bool>,
}

#[derive(Debug, Default)]
struct Clients {
    last_client: u64,
    last_call: u64,
    /// When a client last said something
    used: Option<Instant>,
    /// Calls Chrome has not answered yet
    calls: HashMap<u64, Asked>,
    /// Which client a DevTools session belongs to
    sessions: HashMap<String, u64>,
    open: HashMap<u64, Client>,
}

#[derive(Debug)]
struct Client {
    /// Its session on the browser. The client does not know it: for it, it is the browser itself.
    root: String,
    send: mpsc::UnboundedSender<String>,
}

#[derive(Debug)]
enum Asked {
    Client { client: u64, id: Value },
    Server(oneshot::Sender<Value>),
}

#[derive(Debug)]
enum Goes {
    Client(u64, String),
    Server(oneshot::Sender<Value>),
}

/// The part of a message that says where it goes. The rest is not looked at: pages contain text that is
/// not valid Unicode, and pictures of several megabytes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    id: Option<u64>,
    method: Option<String>,
    session_id: Option<String>,
}

/// A page or a frame that Chrome attached to or detached from.
#[derive(Deserialize)]
struct Child {
    params: ChildSession,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChildSession {
    session_id: String,
}

impl Browser {
    async fn start(
        command: std::process::Command,
        door: &Arc<Door>,
    ) -> Result<Arc<Browser>, String> {
        let mut child = tokio::process::Command::from(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("no pipes".into());
        };
        let (to_chrome, mut messages) = mpsc::unbounded_channel::<String>();
        let browser = Arc::new(Browser {
            bot: door.bot.clone(),
            jail: door.jail.clone(),
            to_chrome,
            clients: Mutex::default(),
            gone: watch::Sender::new(false),
        });
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                let mut bytes = message.into_bytes();
                bytes.push(0);
                if stdin.write_all(&bytes).await.is_err() {
                    break;
                }
            }
        });
        let reader = browser.clone();
        tokio::spawn(async move {
            let mut stdout = BufReader::with_capacity(1 << 16, stdout);
            let mut message = Vec::new();
            while matches!(stdout.read_until(0, &mut message).await, Ok(1..)) {
                if message.last() == Some(&0) {
                    message.pop();
                }
                reader.hear(&String::from_utf8_lossy(&message));
                message.clear();
            }
            reader.gone.send_replace(true); // the pipe ends with Chrome, before `wait` says so
        });
        // Chrome talks a lot on stderr: only what a failed start said is of interest.
        let said = Arc::new(Mutex::new(Vec::new()));
        let hear = said.clone();
        tokio::spawn(async move {
            let mut piece = [0; 4096];
            while let Ok(read @ 1..) = stderr.read(&mut piece).await {
                let mut said = lock(&hear);
                let room = 4096_usize.saturating_sub(said.len());
                said.extend_from_slice(&piece[..read.min(room)]);
            }
        });
        door.open.store(true, Ordering::SeqCst);
        let (watched, owner) = (browser.clone(), Arc::downgrade(door));
        tokio::spawn(async move {
            let _ = child.wait().await;
            watched.gone.send_replace(true);
            if let Some(door) = owner.upgrade() {
                door.open.store(false, Ordering::SeqCst);
            }
        });
        // `agent-browser download` refuses with a browser it did not start itself. So a click on a
        // download is enough: the file lands in the workspace, under its own name.
        let first = browser.ask(json!({
            "method": "Browser.setDownloadBehavior",
            "params": { "behavior": "allow", "downloadPath": door.own.join(DOWNLOADS) },
        }));
        let error = match tokio::time::timeout(START_LIMIT, first).await {
            Ok(Ok(_)) => {
                let (working, patience) = (door.working.subscribe(), door.patience.subscribe());
                tokio::spawn(browser.clone().end_when_idle(working, patience, door.idle));
                return Ok(browser);
            }
            Ok(Err(e)) => e,
            Err(_) => format!("no answer within {START_LIMIT:?}"),
        };
        browser.end().await;
        let said = String::from_utf8_lossy(&lock(&said)).into_owned();
        let last = said.trim_end().lines().last().unwrap_or("");
        Err(format!("{error}: {last}"))
    }

    fn is_gone(&self) -> bool {
        *self.gone.borrow()
    }

    /// Asks Chrome to end, so it saves cookies, and kills it when it does not.
    async fn end(&self) {
        let close = json!({ "id": 0, "method": "Browser.close" });
        let _ = self.to_chrome.send(close.to_string());
        let mut gone = self.gone.subscribe();
        let _ = tokio::time::timeout(END_GRACE, ended(&mut gone)).await;
        // Also when it is gone: a helper process of it may be left.
        let (jail, bot) = (self.jail.clone(), self.bot.clone());
        let done = tokio::task::spawn_blocking(move || jail.end_browser(&bot)).await;
        if let Err(e) = done.unwrap_or_else(|e| Err(e.to_string())) {
            warn!("browser", "Could not end the browser of {}: {e}", self.bot);
        }
    }

    /// Ends Chrome when the Orbi is not working and nobody used the browser for `patience`, which is
    /// `idle` most of the time.
    async fn end_when_idle(
        self: Arc<Self>,
        working: watch::Receiver<bool>,
        patience: watch::Receiver<Duration>,
        idle: Duration,
    ) {
        let mut gone = self.gone.subscribe();
        let mut quiet_since = Instant::now();
        loop {
            let patience = *patience.borrow(); // before `working`, see `run_started`
            // An error means the door is gone, and with it the Orbi's way to this browser.
            if *working.borrow() && working.has_changed().is_ok() {
                quiet_since = Instant::now();
            }
            let used = lock(&self.clients).used;
            let since = used.map_or(quiet_since, |used| used.max(quiet_since));
            if since.elapsed() >= patience {
                return self.end().await;
            }
            let look = (idle / 10).max(Duration::from_millis(50));
            if tokio::time::timeout(look, ended(&mut gone)).await.is_ok() {
                return;
            }
        }
    }

    /// One call of the server itself.
    async fn ask(&self, mut call: Value) -> Result<Value, String> {
        let (send, answer) = oneshot::channel();
        {
            let mut clients = lock(&self.clients);
            clients.last_call += 1;
            let id = clients.last_call;
            call["id"] = json!(id);
            clients.calls.insert(id, Asked::Server(send));
        }
        let gone = || "it ended".to_string();
        self.to_chrome.send(call.to_string()).map_err(|_| gone())?;
        let mut end = self.gone.subscribe();
        tokio::select! {
            answer = answer => answer.map_err(|_| gone()),
            () = ended(&mut end) => Err(gone()),
        }
    }

    /// Passes the messages of one client on until it or Chrome leaves.
    async fn serve(&self, mut socket: WebSocket, early: Vec<String>) {
        let attached = self.ask(json!({ "method": "Target.attachToBrowserTarget" }));
        let Some(root) = attached
            .await
            .ok()
            .and_then(|answer| Some(answer["result"]["sessionId"].as_str()?.to_string()))
        else {
            return;
        };
        let (send, mut messages) = mpsc::unbounded_channel();
        let me = lock(&self.clients).enter(root.clone(), send);
        let pass = |text: &str| {
            let call = lock(&self.clients).call(me, text);
            call.is_none_or(|call| self.to_chrome.send(call).is_ok())
        };
        for text in &early {
            pass(text);
        }
        let mut gone = self.gone.subscribe();
        loop {
            tokio::select! {
                message = messages.recv() => {
                    let Some(message) = message else { break };
                    if socket.send(Message::Text(message.into())).await.is_err() {
                        break;
                    }
                }
                message = socket.recv() => match message {
                    Some(Ok(Message::Text(text))) => {
                        if !pass(text.as_str()) {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                () = ended(&mut gone) => break,
            }
        }
        lock(&self.clients).leave(me);
        let leave = json!({ "method": "Target.detachFromTarget", "params": { "sessionId": root } });
        let _ = tokio::time::timeout(END_GRACE, self.ask(leave)).await;
    }

    /// One message of Chrome.
    fn hear(&self, message: &str) {
        let mut clients = lock(&self.clients);
        match clients.answer(message) {
            Some(Goes::Client(client, message)) => {
                if let Some(client) = clients.open.get(&client) {
                    let _ = client.send.send(message);
                }
            }
            Some(Goes::Server(sender)) => {
                let _ = sender.send(serde_json::from_str(message).unwrap_or(Value::Null));
            }
            None => {}
        }
    }
}

impl Clients {
    fn enter(&mut self, root: String, send: mpsc::UnboundedSender<String>) -> u64 {
        self.last_client += 1;
        self.used = Some(Instant::now());
        self.sessions.insert(root.clone(), self.last_client);
        self.open.insert(self.last_client, Client { root, send });
        self.last_client
    }

    fn leave(&mut self, client: u64) {
        self.open.remove(&client);
        self.sessions.retain(|_, of| *of != client);
        self.calls
            .retain(|_, asked| !matches!(asked, Asked::Client { client: of, .. } if *of == client));
    }

    /// What a client says, as Chrome gets it.
    fn call(&mut self, client: u64, text: &str) -> Option<String> {
        let mut call: Value = serde_json::from_str(text).ok()?;
        let root = &self.open.get(&client)?.root;
        let object = call.as_object_mut()?;
        object.entry("sessionId").or_insert_with(|| json!(root));
        self.used = Some(Instant::now());
        self.last_call += 1;
        let id = object.insert("id".into(), json!(self.last_call))?;
        self.calls
            .insert(self.last_call, Asked::Client { client, id });
        Some(call.to_string())
    }

    /// Whom a message of Chrome is for, and as this one gets it. Chrome writes the number first and the
    /// session last.
    fn answer(&mut self, text: &str) -> Option<Goes> {
        let head: Head = serde_json::from_str(text).ok()?;
        let mut text = text.to_string();
        let client = match head.id {
            Some(number) => match self.calls.remove(&number)? {
                Asked::Server(sender) => return Some(Goes::Server(sender)),
                Asked::Client { client, id } => {
                    let rest = text.strip_prefix(&format!("{{\"id\":{number},"))?;
                    text = format!("{{\"id\":{id},{rest}");
                    client
                }
            },
            None => *self.sessions.get(head.session_id.as_deref()?)?,
        };
        let child = || Some(serde_json::from_str::<Child>(&text).ok()?.params.session_id);
        match head.method.as_deref() {
            Some("Target.attachedToTarget") => {
                self.sessions.insert(child()?, client);
            }
            Some("Target.detachedFromTarget") => {
                self.sessions.remove(&child()?);
            }
            _ => {}
        }
        let root = &self.open.get(&client)?.root;
        if head.session_id.as_ref() == Some(root) {
            let mark = format!(",\"sessionId\":\"{root}\"}}");
            if text.ends_with(&mark) {
                text.truncate(text.len() - mark.len());
                text.push('}');
            }
        }
        Some(Goes::Client(client, text))
    }
}

#[cfg(test)]
mod tests;
