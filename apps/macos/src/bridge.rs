//! The Mac bridge: a local-only Unix socket that the server reaches through the app's
//! reverse SSH forward (ADR 9). Plain HTTP/1.1, one request per connection. The `/mac/*` actions
//! answer only that very `ssh` process: any other program of this user (a command an Orbi runs
//! through `/mac/run`, too) would reach the Mac past the server's cards (ADR 35).
//!
//! With the server on this very Mac (`host.rs`) that process is the server itself, and `/screen` answers
//! only it as well. The folder of that server is closed whenever it is there, also while the app is
//! connected to a server elsewhere: commands run in a sandbox that forbids it, files are read and
//! written only after their true path was checked, and no text for an app may name it.
//!
//! | Request | Does |
//! | --- | --- |
//! | `GET /mac/info` | name and app version |
//! | `POST /mac/run` | runs `/bin/zsh -lc` as the user, capped output, timeout kills the group; `escape`: the user allowed what starts programs |
//! | `POST /mac/read` | streams one file back |
//! | `POST /mac/transfer` (`step` begin/finish), `POST /mac/transfer/chunk` | a large file in pieces (`transfer.rs`) |
//! | `POST /mac/write?path=&overwrite=&escape=` | stores the body as a file, no overwrite without the flag |
//! | `POST /mac/ui` | passes a GUI tool call to the bundled Cua Driver |
//! | `POST /screen` | pixel fallbacks: `shot` (optional `display`), `displays`, `click`, `type`, `key` |

use crate::folder::{Folder, settle};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

mod transfer;

const MAX_REQUEST: usize = 1024 * 1024;
const MAX_HEAD: usize = 16 * 1024;
/// Largest file `read` and `write` move in one request.
pub const MAX_FILE: u64 = 200 * 1024 * 1024;
/// Output kept per stream of a `run`.
const MAX_OUTPUT: usize = 64 * 1024;
/// How much of a file is sent between two looks at the pause switch.
const SEND_PIECE: u64 = 256 * 1024;
const DEFAULT_TIMEOUT: u64 = 60;
const MAX_TIMEOUT: u64 = 600;

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn setpriority(which: i32, who: u32, priority: i32) -> i32;
    fn getsockopt(
        socket: i32,
        level: i32,
        name: i32,
        value: *mut std::ffi::c_void,
        length: *mut u32,
    ) -> i32;
    fn localtime_r(seconds: *const i64, out: *mut Tm) -> *mut Tm;
    fn recv(socket: i32, buffer: *mut std::ffi::c_void, length: usize, flags: i32) -> isize;
}

/// `struct tm` of macOS.
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: std::ffi::c_long,
    zone: *const std::ffi::c_char,
}

/// The local time, for a line of the Mac log or the name of a copy (`host.rs`), "2026-12-22 10:02:11"; the seconds when macOS cannot tell.
pub fn local_time(seconds: i64) -> String {
    let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
    // SAFETY: both pointers are valid for the call; zeroed is a valid `Tm`, and macOS fills it.
    let tm = unsafe {
        if localtime_r(&raw const seconds, tm.as_mut_ptr()).is_null() {
            return seconds.to_string();
        }
        tm.assume_init()
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        tm.hour,
        tm.min,
        tm.sec
    )
}

const PRIO_PROCESS: i32 = 0;
const SIGSTOP: i32 = 17;
const SIGCONT: i32 = 19;
const SIGTERM: i32 = 15;
/// The user stays able to work while an Orbi renders (maintainer, 2026-12-03): a command gives way
/// on the CPU from its start, and once the graphics are this busy its programs run and pause in
/// turns until they end. macOS has no own limit for the GPU.
const GPU_BUSY: u32 = 70;
const GPU_WORK: Duration = Duration::from_millis(150);
const GPU_PAUSE: Duration = Duration::from_millis(250);
/// Short commands are over before this; nothing is measured for them.
const GPU_WATCH_AFTER: Duration = Duration::from_secs(4);

/// How busy the graphics are, in percent (0 if it cannot be read).
fn gpu_load() -> u32 {
    Command::new("/usr/sbin/ioreg")
        .args(["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"])
        .output()
        .map(|output| parse_gpu_load(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or(0)
}

fn parse_gpu_load(text: &str) -> u32 {
    text.split("\"Device Utilization %\"=")
        .skip(1)
        .filter_map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .max()
        .unwrap_or(0)
}

/// Whom the bridge answers and what it keeps closed (`connection.rs`).
#[derive(Clone, Debug, Default)]
struct Access {
    /// The `ssh` that holds the current tunnel, or the server on this Mac; 0 without one.
    peer: u32,
    /// The connection is the server on this Mac, not one elsewhere.
    native: bool,
    /// Where the server on this Mac keeps its data, whether it is there or not.
    own: Option<PathBuf>,
}

impl Access {
    fn end(&mut self, peer: u32) {
        // A newer connection keeps its own process.
        if self.peer == peer {
            self.peer = 0;
        }
    }

    /// The true path of the folder that is closed right now. Looked up for every request: a server on
    /// this Mac may come and go while the app is connected elsewhere. Without the folder, and with a
    /// server elsewhere, commands run without a sandbox, as they always did.
    fn closed(&self) -> Option<PathBuf> {
        let own = self.own.as_deref()?;
        let gone = fs::symlink_metadata(own)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
        (self.native || !gone).then(|| real_folder(own))
    }
}

/// `folder` as the kernel names it, also before it exists.
fn real_folder(folder: &Path) -> PathBuf {
    let real = |path: &Path| File::open(path).and_then(|dir| crate::host::true_path(&dir));
    real(folder)
        .ok()
        .or_else(|| Some(real(folder.parent()?).ok()?.join(folder.file_name()?)))
        .unwrap_or_else(|| folder.to_path_buf())
}

static ACCESS: Mutex<Access> = Mutex::new(Access {
    peer: 0,
    native: false,
    own: None,
});

fn access() -> std::sync::MutexGuard<'static, Access> {
    ACCESS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on the process `peer` uses the bridge. `own` is the folder of the server on this Mac, of
/// every connection: a server elsewhere has no business in there either. `peer` is 0 at the start of
/// the app, before anything runs.
pub fn trust(peer: u32, native: bool, own: Option<PathBuf>) {
    *access() = Access { peer, native, own };
}

/// Whether the connection is the server on this Mac, and which folder is configured to be closed.
#[cfg(test)]
pub fn closed_folder() -> Option<(bool, PathBuf)> {
    let access = access();
    Some((access.native, access.own.clone()?))
}

/// That process ended. What was closed stays closed until another connection takes over, so ending
/// the server opens nothing.
pub fn distrust(peer: u32) {
    access().end(peer);
}

/// Everything is allowed but the folder of the server, its sockets included. macOS compares what a
/// path leads to, so links, other spellings and `/System/Volumes/Data` do not get around it.
/// Programs with the set-user-ID bit do not start in a sandbox.
const CLOSED: &str = r#"(version 1)
(allow default)
(deny file-read* file-write* (subpath (param "ORBITBOT_ROOT")))
(deny network-outbound (remote unix-socket (subpath (param "ORBITBOT_ROOT"))))
"#;

/// While the server is elsewhere: `ps` has the set-user-ID bit, reads no files and may start.
const ELSEWHERE: &str = r#"(allow process-exec (literal "/bin/ps") (with no-sandbox))
"#;

/// Always while the server is on this Mac, also after a yes on a card: the environment of the server
/// and of what the Orbis run holds API keys and vault values. The first three lines keep it closed
/// (KERN_PROCARGS2) and only together: with `process-info*` or `kern.proc` open alone, everything can
/// be read again (*measured*, also in `seatbelt/denials.sb` of the server). `sysmond` tells `pgrep` the
/// arguments of every program; a task port opens its memory.
const PRIVATE: &str = r#"(deny process-info*)
(allow process-info* (target same-sandbox))
(deny sysctl-read (sysctl-name-prefix "kern.proc"))
(deny mach-lookup (global-name-prefix "com.apple.sysmond"))
(deny mach-priv-task-port)
(allow mach-priv-task-port (target same-sandbox))
"#;

/// What the app runs itself instead, outside of the sandbox, when a command is exactly this text. No
/// shell reads it, and it shows names and numbers, never arguments (`ucomm`, not `comm`) or environments.
const LISTS: [&str; 2] = [
    "ps -axo pid,ppid,user,%cpu,%mem,etime,ucomm",
    "lsof -nP -iTCP -sTCP:LISTEN",
];

/// On top of `CLOSED` while the server is on this Mac, unless the user allowed the command on a card
/// (`"escape": true`). Whatever another program starts runs outside the sandbox and could read the
/// folder: apps and links (`open`), programs told what to do (AppleScript, Shortcuts, keys and clicks),
/// launchd, a login to this same Mac, and terminals or containers that wait at a socket. `Starts` adds
/// the files that make something run later.
const CONFINED: &str = r#"(deny lsopen appleevent-send job-creation hid-control)
(deny process-exec (literal "/usr/bin/shortcuts"))
(deny mach-lookup (global-name-prefix "com.apple.siriactionsd") (global-name-prefix "com.apple.shortcuts"))
(deny network-outbound (remote tcp "localhost:22"))
(deny network-outbound (remote unix-socket (regex #"/(tmux-[0-9]+|\.screen|zellij[^/]*|kitty[^/]*|iTerm2|wezterm|emacs[0-9]+|nvim[^/]*|\.docker|\.colima|\.orbstack|\.lima)/|/([^/]*docker[^/]*|podman[^/]*|kitty[^/]*)$")))
"#;

/// The app's own folder in the home folder, and in it the copies of what commands replaced.
const APP_DIR: &str = "Library/Application Support/OrbitBot";
const BACKUPS: &str = "Sicherungen";

/// The keys the app opens servers with. No Orbi needs them, wherever its server is: with them a
/// server elsewhere could change what it runs on. The app reads them itself, outside of the bridge.
const KEYS: &str = "ssh";

fn keys_folder() -> Option<PathBuf> {
    Some(crate::connection::app_dir().ok()?.join(KEYS))
}

/// Whether a path of a request lies in the folder of the keys.
fn holds_keys(path: &Path) -> bool {
    keys_folder().is_some_and(|keys| inside(path, &keys))
}

/// Whether a request names that folder. Commands for a server elsewhere run without a sandbox, so
/// this reads their text; one that hides the name gets past it (docs/legal.md).
fn names_keys(request: &Value) -> bool {
    match request {
        Value::String(text) => {
            let plain = percent_decode(text).unwrap_or_default();
            let plain: String = [text.as_str(), "\n", &plain]
                .concat()
                .to_lowercase()
                .chars()
                .filter(|c| !['"', '\'', '\\'].contains(c))
                .collect();
            let app = APP_DIR.to_lowercase();
            let app = app.trim_start_matches("library/");
            plain.contains(&format!("{app}/{KEYS}"))
                || plain.contains(app) && plain.contains("id_ed25519")
                || expand(text.trim().trim_start_matches("file://"))
                    .is_ok_and(|path| holds_keys(&path))
        }
        Value::Array(list) => list.iter().any(names_keys),
        Value::Object(map) => map.values().any(names_keys),
        _ => false,
    }
}

/// The rule for every command that runs in a sandbox anyway: the keys are neither read nor changed.
fn keep_keys(home: &Path) -> String {
    let app = pattern(&real_folder(home).join(APP_DIR).to_string_lossy(), true);
    let keys = pattern(KEYS, true);
    format!("(deny file-read* file-write* file-link (regex #\"^{app}/{keys}(/|$)\"))\n")
}

/// Folders of the app in `Library/Caches` that Orbis never write: a downloaded update waits in the
/// first until the app is replaced, and Quick Look puts its pictures into the second.
const APP_CACHES: [&str; 2] = [crate::update::FOLDER, crate::files::PREVIEWS];

fn app_caches(home: &Path) -> PathBuf {
    real_folder(&home.join("Library/Caches")).join(crate::APP_ID)
}

/// Whether a path lies in one of these folders or in the running app: what is changed there runs
/// later, with everything the app may do.
fn holds_app(path: &Path) -> bool {
    let caches = home().map(|home| app_caches(&home));
    caches.is_ok_and(|caches| {
        APP_CACHES
            .iter()
            .any(|name| inside(path, &caches.join(name)))
    }) || crate::update::bundle().is_some_and(|app| inside(path, &app))
}

/// The same for every command in a sandbox, also after a yes on a card. The folders around them
/// cannot be moved away either; a link could take their place. `app` is the running app.
fn keep_app(home: &Path, app: Option<&Path>) -> String {
    let caches = app_caches(home);
    let own = pattern(&caches.to_string_lossy(), true);
    let around = caches.parent().unwrap_or(&caches).to_string_lossy();
    let around = pattern(&around, true);
    let names = APP_CACHES.map(|name| pattern(name, true)).join("|");
    let mut rules = format!(
        "(deny file-write* file-link (regex #\"^{own}/({names})(/|$)\"))\n\
         (deny file-write-create file-write-unlink (regex #\"^{own}$\") (regex #\"^{around}$\"))\n"
    );
    if let Some(app) = app.map(real_folder) {
        let at = pattern(&app.to_string_lossy(), true);
        rules += &format!("(deny file-write* file-link (regex #\"^{at}(/|$)\"))\n");
        for folder in app.ancestors().skip(1).filter(|at| at.parent().is_some()) {
            let at = pattern(&folder.to_string_lossy(), true);
            rules += &format!("(deny file-write-unlink (regex #\"^{at}$\"))\n");
        }
    }
    rules
}

fn backups_folder(home: &Path) -> PathBuf {
    real_folder(home).join(APP_DIR).join(BACKUPS)
}

/// The rules on top of `CLOSED` for every command but the one that makes the copies: it can read
/// them, and neither change nor delete them, nor move the folder around them away.
fn keep_backups(home: &Path) -> String {
    let app = pattern(&real_folder(home).join(APP_DIR).to_string_lossy(), true);
    let copies = pattern(BACKUPS, true);
    format!(
        "(deny file-write* file-link (regex #\"^{app}/{copies}(/|$)\"))\n\
         (deny file-write-unlink (regex #\"^{app}$\"))\n"
    )
}

/// Folders and files in the home folder whose contents macOS or a program of the user runs later.
const START_PATHS: [&str; 15] = [
    "Library/LaunchAgents",
    "Library/LaunchDaemons",
    "Library/Services",
    "Library/Application Scripts",
    "Library/Scripts",
    "Library/Workflows",
    "Library/Application Support/com.apple.backgroundtaskmanagementagent",
    "Library/Preferences/com.apple.loginitems.plist",
    "Library/Preferences/com.apple.loginwindow.plist",
    "Library/Preferences/com.apple.Terminal.plist",
    "Library/Preferences/com.googlecode.iterm2.plist",
    ".ssh",
    ".config/fish",
    ".config/zsh",
    ".config/tmux",
];
/// The same outside of the home folder; the first three are root's anyway.
const START_PLACES: [&str; 4] = [
    "/Library/LaunchAgents",
    "/Library/LaunchDaemons",
    "/Library/StartupItems",
    "/private/var/at",
];
/// Names in the home folder that begin like this belong to a shell or a terminal: `.zshrc`, its compiled
/// `.zshrc.zwc`, `.bash_profile` and so on.
const START_NAMES: [&str; 13] = [
    ".zsh",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".oh-my-zsh",
    ".bash",
    ".profile",
    ".login",
    ".logout",
    ".cshrc",
    ".tcshrc",
    ".tmux",
    ".screenrc",
];

/// Where something is written that runs later, outside of any sandbox.
struct Starts {
    /// The home folder as the kernel names it.
    home: PathBuf,
    /// Every folder and file, also what a link in the home folder leads to (a repository of dotfiles).
    paths: Vec<PathBuf>,
    /// Folders on the way to them: moved away, others could take their place.
    ways: Vec<PathBuf>,
}

impl Starts {
    fn new(home: &Path) -> Self {
        let home = real_folder(home);
        let mut paths: Vec<PathBuf> = START_PATHS.iter().map(|path| home.join(path)).collect();
        let ways = paths
            .iter()
            .flat_map(|path| path.ancestors().skip(1))
            .filter(|folder| *folder != home && folder.starts_with(&home))
            .map(Path::to_path_buf)
            .collect();
        paths.extend(START_PLACES.iter().map(PathBuf::from));
        let entries = fs::read_dir(&home).into_iter().flatten().flatten();
        paths.extend(
            entries
                .filter(|entry| start_name(&entry.file_name()))
                .map(|entry| entry.path()),
        );
        let led: Vec<PathBuf> = paths
            .iter()
            .filter_map(|path| path.canonicalize().ok())
            .filter(|real| !paths.contains(real))
            .collect();
        paths.extend(led);
        Self { home, paths, ways }
    }

    /// The rules for the sandbox and their parameters.
    fn rules(&self) -> (String, Vec<std::ffi::OsString>) {
        use std::fmt::Write as _;
        let mut rules = String::from(CONFINED);
        let mut params = Vec::new();
        let mut param = |path: &Path| {
            let name = format!("START_{}", params.len());
            let mut value = std::ffi::OsString::from(format!("{name}="));
            value.push(path);
            params.push(value);
            name
        };
        // A second name (`ln`) would be a way to write into the file from elsewhere.
        rules.push_str("(deny file-write* file-link");
        for path in &self.paths {
            let _ = write!(rules, " (subpath (param \"{}\"))", param(path));
        }
        // Names that are not there yet have no spelling on the disk, and macOS does not tell capital
        // letters apart: `.ZSHRC` would be found as `.zshrc`.
        let home = pattern(&self.home.to_string_lossy(), false);
        for name in START_NAMES {
            let _ = write!(rules, " (regex #\"^{home}/{}\")", pattern(name, true));
        }
        rules.push_str(")\n(deny file-write-create file-write-unlink");
        for folder in &self.ways {
            let _ = write!(rules, " (literal (param \"{}\"))", param(folder));
        }
        rules.push_str(")\n");
        (rules, params)
    }

    /// Whether a file at `path` would be one of them.
    fn holds(&self, path: &Path) -> bool {
        let known =
            |start: &PathBuf| start.parent().is_some_and(Path::is_dir) && inside(path, start);
        // Its first folder in the home folder, or the file itself.
        let name = place(path).and_then(|(real, rest)| {
            let real = real.join(rest);
            let inner = real.strip_prefix(&self.home).ok()?;
            Some(inner.iter().next()?.to_os_string())
        });
        name.is_some_and(|name| start_name(&name)) || self.paths.iter().any(known)
    }
}

fn start_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    START_NAMES.iter().any(|start| name.starts_with(start))
}

/// `text` as a regular expression, with `any_case` for either spelling of its letters.
fn pattern(text: &str, any_case: bool) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' if any_case => {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            }
            // It would end the text in the profile.
            '"' | '\n' => ".".into(),
            c if c.is_ascii_punctuation() => format!("\\{c}"),
            c => c.into(),
        })
        .collect()
}

fn needs_permission() -> Failure {
    Failure(
        403,
        "Was dort liegt, startet auf dem Mac später von selbst. Das geht nur, wenn der Nutzer es auf einer Karte erlaubt."
            .into(),
    )
}

fn closed() -> Failure {
    Failure(403, "OrbitBot's own folder is closed to Orbis.".into())
}

/// The part of `path` that is there, by its true path, and the rest that is not.
fn place(path: &Path) -> Option<(PathBuf, &Path)> {
    let resolved = |path: &Path| {
        // Only to ask for the path: needs no right to read and never waits for a pipe.
        const O_EVTONLY: i32 = 0x8000;
        const O_NONBLOCK: i32 = 0x4;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_EVTONLY | O_NONBLOCK)
            .open(path)
            .and_then(|file| crate::host::true_path(&file))
            // Sockets cannot be opened.
            .or_else(|_| path.canonicalize())
            .ok()
    };
    path.ancestors()
        .find_map(|there| Some((resolved(there)?, path.strip_prefix(there).ok()?)))
}

/// Whether `path` lies in `own`, or would if it does not exist yet. Compares the folders on the disk
/// and not their names. What cannot be checked counts as inside.
fn inside(path: &Path, own: &Path) -> bool {
    let id = |path: &Path| fs::metadata(path).map(|meta| (meta.dev(), meta.ino()));
    let Some((real, rest)) = place(path) else {
        return true;
    };
    match id(own) {
        Ok(own) => real
            .ancestors()
            .any(|folder| id(folder).is_ok_and(|id| id == own)),
        // The folder is gone for now, maybe with folders around it (caches were cleaned): nothing may
        // take its place.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let Some((base, gone)) = place(own) else {
                return true;
            };
            let mut next = rest.iter();
            id(&real).ok() == id(&base).ok()
                && gone
                    .iter()
                    .all(|name| next.next().is_some_and(|n| n.eq_ignore_ascii_case(name)))
        }
        Err(_) => true,
    }
}

/// Whether a request for an app or for the keyboard names the folder: a file panel or a terminal would
/// open it past the sandbox. Every text of the request counts, on any level.
fn names(request: &Value, own: &Path) -> bool {
    match request {
        Value::String(text) => {
            let lower = text.to_lowercase();
            let name = own.file_name().map(|name| name.to_string_lossy());
            if name.is_some_and(|name| lower.contains(&name.to_lowercase())) {
                return true;
            }
            let path = text.trim().trim_start_matches("file://");
            [Ok(path.to_string()), percent_decode(path)]
                .into_iter()
                .flatten()
                .any(|path| expand(&path).is_ok_and(|path| inside(&path, own)))
        }
        Value::Array(list) => list.iter().any(|value| names(value, own)),
        Value::Object(map) => map.values().any(|value| names(value, own)),
        _ => false,
    }
}

/// The same for a file or folder that is open, where no link can be swapped any more. Returns its
/// true path.
fn checked(file: &File, own: &Path) -> Result<PathBuf, Failure> {
    match crate::host::true_path(file) {
        Ok(path) if !inside(&path, own) => Ok(path),
        _ => Err(closed()),
    }
}
/// The local port of the server's page, 0 before the first connection; `/mac/info` tells the server, so it
/// can refuse commands that go there.
pub static PORT: AtomicU16 = AtomicU16::new(0);

/// The process at the other end of the socket (`LOCAL_PEERPID`), `None` if macOS cannot tell.
fn peer_pid(stream: &UnixStream) -> Option<u32> {
    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERPID: i32 = 2;
    let mut pid: i32 = 0;
    let mut length = std::mem::size_of::<i32>() as u32;
    // SAFETY: the descriptor is open for the whole call, and macOS writes at most `length` bytes
    // into `pid`.
    let status = unsafe {
        getsockopt(
            stream.as_raw_fd(),
            SOL_LOCAL,
            LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut length,
        )
    };
    (status == 0).then(|| u32::try_from(pid).ok()).flatten()
}

pub static PAUSED: AtomicBool = AtomicBool::new(false);
pub const PAUSED_TEXT: &str = "Der Mac-Zugriff ist pausiert.";
const QUIT_TEXT: &str = "OrbitBot wurde beendet, der Befehl ist abgebrochen.";

/// Whether the caller closed its end. The server never closes only half of a connection, so the end
/// of its data means that it gave up: a Stop in the chat, or the tunnel is gone.
fn gone(stream: &UnixStream) -> bool {
    const MSG_PEEK: i32 = 0x2;
    const MSG_DONTWAIT: i32 = 0x80;
    let mut byte = 0u8;
    // SAFETY: the socket is open as long as `stream` is borrowed, and one byte fits into `byte`.
    let read = unsafe {
        recv(
            stream.as_raw_fd(),
            (&raw mut byte).cast(),
            1,
            MSG_PEEK | MSG_DONTWAIT,
        )
    };
    read == 0
        || (read < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::ConnectionReset)
}

fn paused() -> bool {
    PAUSED.load(Ordering::SeqCst)
}

static QUITTING: AtomicBool = AtomicBool::new(false);
/// Commands of Orbis that are running right now.
static RUNNING: AtomicUsize = AtomicUsize::new(0);
/// A command that is stopped because the app ends gets this long to clean up after `SIGTERM`.
const QUIT_GRACE: Duration = Duration::from_millis(500);

/// The app ends. A command of an Orbi would run on without its time limit and out of reach of the
/// pause, so it is stopped like by the pause, and the Orbi hears why.
pub fn quit() {
    QUITTING.store(true, Ordering::SeqCst);
    PAUSED.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + QUIT_GRACE * 4;
    while RUNNING.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
}

/// Counts a command while `run_shell` watches it.
struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}
pub const LOG_NAME: &str = "Mac-Protokoll.log";
const PAUSE_NAME: &str = "mac-paused";

/// Loads the pause saved by an earlier run, so a restart never turns Mac access back on. If that cannot be
/// found out, access stays paused.
pub fn load_paused() {
    let paused = crate::connection::app_dir().map_or(true, |dir| {
        dir.join(PAUSE_NAME).try_exists().unwrap_or(true)
    });
    PAUSED.store(paused, Ordering::SeqCst);
}

pub fn save_paused(paused: bool) -> Result<(), String> {
    write_pause(&crate::connection::app_dir()?.join(PAUSE_NAME), paused)
}

fn write_pause(file: &Path, paused: bool) -> Result<(), String> {
    let done = if paused {
        crate::folder::fresh(file).map(drop)
    } else {
        match fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    };
    done.map_err(|error| {
        let what = crate::lang::t(
            "Der Schalter für den Mac-Zugriff lässt sich nicht speichern.",
            "The switch for Mac access cannot be saved.",
        );
        format!("{what} {error}")
    })
}

fn record(dir: &Path, path: &str, paused: bool) -> Result<(), Failure> {
    // All recorded text comes from this allowlist. Commands, paths, query strings,
    // keystrokes, output and arbitrary client-provided strings never enter the log.
    use crate::lang::t;
    let action = match path {
        "/mac/run" => t("Befehl ausführen", "Run a command"),
        "/mac/info" => t("Mac-Informationen lesen", "Read Mac details"),
        "/mac/ui" => t("Oberfläche bedienen", "Use an app"),
        "/screen" => t("Bildschirmzugriff", "Use the screen"),
        "/mac/read" => t("Datei lesen", "Read a file"),
        "/mac/write" => t("Datei schreiben", "Write a file"),
        "/mac/transfer" => t("Große Datei übertragen", "Transfer a large file"),
        _ => t("Unbekannte Anfrage", "Unknown request"),
    };
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let status = if paused {
        t("pausiert", "paused")
    } else {
        t("angefragt", "requested")
    };
    let time = local_time(i64::try_from(time).unwrap_or_default());
    let line = format!("{time}\t{action}\t{status}\n");
    let mut log = fs::OpenOptions::new();
    log.create(true).append(true).mode(0o600);
    crate::folder::keep(&mut log, &dir.join(LOG_NAME))
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .map_err(|e| Failure(500, format!("Mac-Protokoll: {e}")))?;
    if paused {
        return Err(Failure(
            403,
            "Der Mac-Zugriff ist pausiert. Du kannst ihn in den Einstellungen von OrbitBot wieder einschalten."
                .into(),
        ));
    }
    Ok(())
}

pub struct Bridge {
    path: PathBuf,
}

impl Bridge {
    pub fn start() -> Result<Self, String> {
        let directory = crate::connection::app_dir()?;
        let path = directory.join("bridge.sock");
        if path.exists() {
            if UnixStream::connect(&path).is_ok() {
                return Err("Another OrbitBot app is already using the Mac control bridge".into());
            }
            let is_socket = fs::symlink_metadata(&path)
                .map(|metadata| metadata.file_type().is_socket())
                .unwrap_or(false);
            if !is_socket {
                return Err("The Mac control bridge path is occupied by another file".into());
            }
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        let listener = UnixListener::bind(&path).map_err(|error| error.to_string())?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .map_err(|error| error.to_string())?;
        thread::spawn(move || serve(&listener, &directory));
        Ok(Self { path })
    }
}

/// Answers every connection in a thread of its own; the log is in `log`.
pub fn serve(listener: &UnixListener, log: &Path) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let log = log.to_path_buf();
                thread::spawn(move || {
                    let access = access().clone();
                    if let Err(error) = handle(stream, &access, &log) {
                        eprintln!("Mac control bridge: {error}");
                    }
                });
            }
            Err(error) => {
                // Often too many open files, and some close again in a moment. Giving up here would
                // leave the Orbis without the Mac until the app starts anew.
                eprintln!("Mac control bridge listener: {error}");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        crate::cua::stop();
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug)]
struct Head {
    method: String,
    path: String,
    query: String,
    content_length: usize,
    /// Body bytes that arrived with the head.
    rest: Vec<u8>,
}

#[derive(Debug)]
enum Response {
    Png(Vec<u8>),
    Json(Value),
    /// A file streamed back as `application/octet-stream`.
    File(File, u64),
}

#[derive(Debug, PartialEq, Eq)]
struct Failure(u16, String);

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self(400, message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self(400, message.into())
    }
}

/// Answers one request; the log is in `log`.
fn handle(mut stream: UnixStream, access: &Access, log: &Path) -> Result<(), String> {
    let trusted = access.peer != 0 && peer_pid(&stream) == Some(access.peer);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let result =
        read_head(&mut stream).and_then(|head| route(&mut stream, head, trusted, access, log));
    match result {
        Ok(Response::Png(bytes)) => write_response(&mut stream, 200, "image/png", &bytes),
        Ok(Response::Json(value)) => write_response(
            &mut stream,
            200,
            "application/json",
            value.to_string().as_bytes(),
        ),
        Ok(Response::File(mut file, size)) => {
            write_head(&mut stream, 200, "application/octet-stream", size)?;
            send_file(&mut file, size, &mut stream, &paused)
        }
        Err(Failure(status, error)) => write_response(
            &mut stream,
            status,
            "application/json",
            json!({ "error": error }).to_string().as_bytes(),
        ),
    }
}

fn send_file(
    file: &mut impl Read,
    size: u64,
    stream: &mut impl Write,
    paused: &dyn Fn() -> bool,
) -> Result<(), String> {
    // In pieces, so a pause stops the file in the middle: the server sees it end early.
    let mut left = size;
    while left > 0 {
        if paused() {
            return Err(PAUSED_TEXT.into());
        }
        let piece = left.min(SEND_PIECE);
        let copied = std::io::copy(&mut (&mut *file).take(piece), stream)
            .map_err(|error| error.to_string())?;
        if copied != piece {
            return Err("The file changed while it was sent".into());
        }
        left -= piece;
    }
    Ok(())
}

fn route(
    stream: &mut UnixStream,
    head: Head,
    trusted: bool,
    access: &Access,
    log: &Path,
) -> Result<Response, Failure> {
    // One line for a whole transfer, not one for each of its pieces.
    if head.path != "/mac/transfer/chunk" {
        record(log, &head.path, PAUSED.load(Ordering::SeqCst))?;
    }
    // `/screen` stays open for `botctl screen` on this very Mac, which connects by itself; not when
    // the server and its Orbis are on this Mac, too.
    if !trusted && (head.path != "/screen" || access.native) {
        return Err(Failure(
            403,
            "Den Mac steuert nur der verbundene OrbitBot-Server.".into(),
        ));
    }
    match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/mac/info") => Ok(Response::Json(info())),
        ("POST", "/mac/write") => write_file(stream, &head, access).map(Response::Json),
        ("POST", "/mac/transfer/chunk") => {
            transfer::chunk(stream, &head, access, &paused).map(Response::Json)
        }
        ("POST", "/screen" | "/mac/run" | "/mac/read" | "/mac/ui" | "/mac/transfer") => {
            let body = read_body(stream, &head)?;
            // The body can arrive after the user paused: check again right before acting.
            if PAUSED.load(Ordering::SeqCst) {
                return Err(Failure(403, PAUSED_TEXT.into()));
            }
            let request: Value =
                serde_json::from_slice(&body).map_err(|error| error.to_string())?;
            // As late as possible: the folder may have come while the body arrived.
            let own = access.closed();
            let own = own.as_deref();
            if matches!(head.path.as_str(), "/screen" | "/mac/ui")
                && own.is_some_and(|own| names(&request, own))
            {
                return Err(closed());
            }
            if names_keys(&request) {
                return Err(closed());
            }
            // The server closes its end when the user presses Stop or its request ends.
            let left = || gone(stream);
            match head.path.as_str() {
                "/screen" => screen(&request),
                "/mac/run" => run(&request, own, access.native, &left).map(Response::Json),
                "/mac/read" => read_file(&request, own),
                "/mac/transfer" => transfer::step(&request, access, &paused).map(Response::Json),
                _ => crate::cua::request(&request, &left)
                    .map(Response::Json)
                    .map_err(|error| {
                        let status = if paused() { 403 } else { 400 };
                        Failure(status, error)
                    }),
            }
        }
        _ => Err(Failure(404, "Unknown bridge request".into())),
    }
}

fn info() -> Value {
    let name = Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Mac".into());
    let port = PORT.load(Ordering::SeqCst);
    json!({ "name": name, "version": env!("CARGO_PKG_VERSION"), "uiPort": (port != 0).then_some(port) })
}

/// Refuses a click, text or key that would land in OrbitBot itself (ADR 35).
fn not_our_window(at: Option<(f64, f64)>) -> Result<(), Failure> {
    if crate::native::hits_own_window(at) {
        return Err(Failure(403, crate::cua::OWN_WINDOW.into()));
    }
    Ok(())
}

fn screen(request: &Value) -> Result<Response, Failure> {
    match request["action"].as_str() {
        Some("shot") => {
            let display = match &request["display"] {
                Value::Null => 0,
                value => value
                    .as_u64()
                    .and_then(|index| usize::try_from(index).ok())
                    .ok_or("display must be a number from 0 (the main display)")?,
            };
            Ok(crate::native::screenshot(display).map(Response::Png)?)
        }
        // Where each display sits in the click coordinate space, main display first.
        Some("displays") => {
            let list = crate::native::displays()?;
            Ok(Response::Json(json!(
                list.iter()
                    .enumerate()
                    .map(|(index, display)| json!({
                        "index": index,
                        "main": display.main,
                        "x": display.x,
                        "y": display.y,
                        "width": display.width,
                        "height": display.height,
                    }))
                    .collect::<Vec<_>>()
            )))
        }
        Some("click") => {
            let x = request["x"]
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or("x is required")?;
            let y = request["y"]
                .as_f64()
                .filter(|y| y.is_finite())
                .ok_or("y is required")?;
            not_our_window(Some((x, y)))?;
            crate::native::click(x, y)?;
            Ok(Response::Json(json!({"ok":true})))
        }
        Some("type") => {
            let text = request["text"].as_str().ok_or("text is required")?;
            not_our_window(None)?;
            crate::native::type_text(text)?;
            Ok(Response::Json(json!({"ok":true})))
        }
        Some("key") => {
            let key = request["key"].as_str().ok_or("key is required")?;
            not_our_window(None)?;
            crate::native::key(key)?;
            Ok(Response::Json(json!({"ok":true})))
        }
        _ => Err("Unknown screen action".into()),
    }
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not available".into())
}

/// Resolves `~` and `~/…`; every other path must be absolute.
fn expand(path: &str) -> Result<PathBuf, String> {
    let path = path.trim();
    if path == "~" {
        return home();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return Ok(home()?.join(rest));
    }
    if path.starts_with('/') {
        return Ok(PathBuf::from(path));
    }
    Err(format!(
        "Use an absolute path or one starting with ~/: {path}"
    ))
}

/// Shared output buffer of one child stream, capped at `MAX_OUTPUT`.
#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    truncated: bool,
}

fn collect(mut pipe: impl Read + Send + 'static) -> (Arc<Mutex<Output>>, thread::JoinHandle<()>) {
    let output = Arc::new(Mutex::new(Output::default()));
    let shared = output.clone();
    let reader = thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        while let Ok(size) = pipe.read(&mut buffer) {
            if size == 0 {
                break;
            }
            let Ok(mut output) = shared.lock() else {
                break;
            };
            let room = MAX_OUTPUT.saturating_sub(output.bytes.len());
            output.bytes.extend_from_slice(&buffer[..size.min(room)]);
            if size > room {
                output.truncated = true;
            }
        }
    });
    (output, reader)
}

/// `/bin/zsh -lc` with the command, in the sandbox `CLOSED` when `own` is on this Mac, and with the
/// rules of `starts` on top.
fn shell(
    command: &str,
    own: Option<&Path>,
    native: bool,
    starts: Option<&Starts>,
    kept: Option<&Path>,
) -> Command {
    let mut shell = match own {
        None => Command::new("/bin/zsh"),
        Some(own) => {
            let mut root = std::ffi::OsString::from("ORBITBOT_ROOT=");
            root.push(own);
            let (rules, params) = starts.map(Starts::rules).unwrap_or_default();
            let mut sandbox = Command::new("/usr/bin/sandbox-exec");
            let processes = if native { PRIVATE } else { ELSEWHERE };
            let app = crate::update::bundle();
            let always = |home: &Path| keep_keys(home) + &keep_app(home, app.as_deref());
            let keys = match kept {
                Some(home) => always(home),
                None => home().map(|home| always(&home)).unwrap_or_default(),
            };
            let copies = kept.map(keep_backups).unwrap_or_default();
            sandbox.args(["-p", &format!("{CLOSED}{processes}{rules}{copies}{keys}")]);
            for param in [root].iter().chain(&params) {
                sandbox.arg("-D").arg(param);
            }
            sandbox.arg("/bin/zsh");
            sandbox
        }
    };
    shell.arg("-lc").arg(command);
    shell
}

/// One of `LISTS`, with fixed programs and an empty environment.
fn list(command: &str) -> Option<Command> {
    let command = LISTS.into_iter().find(|list| *list == command.trim())?;
    let mut words = command.split(' ');
    let program = match words.next()? {
        "ps" => "/bin/ps",
        _ => "/usr/sbin/lsof",
    };
    let mut list = Command::new(program);
    list.args(words).env_clear();
    Some(list)
}

/// Says what goes instead when a command failed because it asked for other programs: the messages of
/// macOS ("Operation not permitted") do not tell an Orbi that.
fn explain_lists(result: &mut Value) {
    let Some(errors) = result["stderr"].as_str() else {
        return;
    };
    let refused = errors.lines().any(|line| {
        let line = line.to_lowercase();
        let names = ["ps", "top", "pgrep", "pkill", "killall", "lsof"];
        (line.contains("not permitted") || line.contains("cannot get process list"))
            && line
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| names.contains(&word))
    });
    if refused {
        let [programs, ports] = LISTS;
        result["stderr"] = format!(
            "{}\nOrbitBot: a command cannot look at other programs on this Mac, because their environment may hold keys. These two work, each as a command of its own and exactly like this: `{programs}` (all programs) and `{ports}` (who listens on which port). `kill PID` works too.\n",
            errors.trim_end()
        )
        .into();
    }
}

/// `native`: the server is on this Mac. Then a command only gets past `CONFINED` with `"escape": true`,
/// which the server sets once the user allowed that on a card.
/// `gone`: nobody waits for the answer any more, so the command ends like at a pause.
fn run(
    request: &Value,
    own: Option<&Path>,
    native: bool,
    gone: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    let command = request["command"]
        .as_str()
        .filter(|command| !command.trim().is_empty())
        .ok_or("command is required")?;
    let timeout = match &request["timeout"] {
        Value::Null => DEFAULT_TIMEOUT,
        value => value
            .as_u64()
            .filter(|seconds| (1..=MAX_TIMEOUT).contains(seconds))
            .ok_or(format!("timeout must be 1 to {MAX_TIMEOUT} seconds"))?,
    };
    let cwd = match request["cwd"].as_str() {
        Some(cwd) if !cwd.trim().is_empty() => expand(cwd)?,
        _ => home()?,
    };
    if own.is_some_and(|own| inside(&cwd, own)) || holds_keys(&cwd) {
        return Err(closed());
    }
    if !cwd.is_dir() {
        return Err(format!("Folder not found: {}", cwd.display()).into());
    }
    let confined = native && request["escape"] != true;
    let starts = confined
        .then(home)
        .transpose()?
        .map(|home| Starts::new(&home));
    let listed = if native { list(command) } else { None };
    // `backup`: the server's own script that copies what a command is about to replace.
    let kept = (request["backup"] != true).then(home).transpose()?;
    let mut result = run_shell(
        &mut listed
            .unwrap_or_else(|| shell(command, own, native, starts.as_ref(), kept.as_deref())),
        &cwd,
        Duration::from_secs(timeout),
        &|| paused() || gone(),
    )?;
    if native {
        explain_lists(&mut result);
    }
    if confined {
        // So the server can tell the Orbi why `open` failed.
        result["confined"] = true.into();
    }
    Ok(result)
}

fn run_shell(
    command: &mut Command,
    cwd: &Path,
    timeout: Duration,
    paused: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    // The command gives way on the CPU from its first instruction: the child lowers its own priority
    // before exec, and everything it starts inherits it. Setting it from here after spawn raced with
    // the command when the Mac was busy (the command could run before the parent got the CPU).
    // SAFETY: setpriority is a single system call and safe to use between fork and exec.
    unsafe {
        command.pre_exec(|| {
            setpriority(PRIO_PROCESS, 0, 15);
            Ok(())
        });
    }
    let mut child = command
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Own process group, so a timeout stops everything the command started.
        .process_group(0)
        .spawn()
        .map_err(|error| format!("The command could not start: {error}"))?;
    let _running = Running::new();
    let (stdout, stdout_reader) = collect(child.stdout.take().ok_or("stdout is missing")?);
    let (stderr, stderr_reader) = collect(child.stderr.take().ok_or("stderr is missing")?);
    let group = i32::try_from(child.id()).ok();
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut limited = false;
    let mut look = Instant::now() + GPU_WATCH_AFTER;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        // Before the GPU branch below, which starts over without reaching the end of the loop.
        if paused() {
            let quitting = QUITTING.load(Ordering::SeqCst);
            if let Some(pid) = group {
                if quitting {
                    unsafe { kill(-pid, SIGCONT) };
                    unsafe { kill(-pid, SIGTERM) };
                    // The whole group gets the time: of `a && b` or a pipe the shell dies at
                    // once, the program that has to clean up does not. `try_wait` takes the
                    // shell away, which would else count as a member.
                    let end = Instant::now() + QUIT_GRACE;
                    while Instant::now() < end
                        && (matches!(child.try_wait(), Ok(None)) || unsafe { kill(-pid, 0) } == 0)
                    {
                        thread::sleep(Duration::from_millis(10));
                    }
                }
                unsafe { kill(-pid, 9) };
            }
            child.wait().map_err(|error| error.to_string())?;
            let why = if quitting { QUIT_TEXT } else { PAUSED_TEXT };
            return Err(Failure(403, why.into()));
        }
        if Instant::now() >= deadline {
            timed_out = true;
            if let Ok(pid) = i32::try_from(child.id()) {
                unsafe { kill(-pid, 9) };
            }
            break child.wait().map_err(|error| error.to_string())?;
        }
        if !limited && Instant::now() >= look {
            limited = gpu_load() >= GPU_BUSY;
            look = Instant::now() + Duration::from_secs(2);
        }
        if limited && let Some(pid) = group {
            // Always ends with "go on". If the app ends in between, macOS wakes an orphaned group.
            unsafe { kill(-pid, SIGSTOP) };
            thread::sleep(GPU_PAUSE);
            unsafe { kill(-pid, SIGCONT) };
            thread::sleep(GPU_WORK);
            continue;
        }
        thread::sleep(Duration::from_millis(25));
    };
    // Background programs may keep the pipes open; do not wait for them for long. The reader
    // threads are left running on purpose: they keep emptying the pipe, so such a program is
    // never stopped by a full pipe or killed by SIGPIPE. Each thread lives exactly as long as
    // the program that holds the pipe, and its buffer stays capped at `MAX_OUTPUT`.
    let grace = Instant::now() + Duration::from_secs(2);
    for reader in [stdout_reader, stderr_reader] {
        while !reader.is_finished() && Instant::now() < grace {
            thread::sleep(Duration::from_millis(10));
        }
        if reader.is_finished() {
            let _ = reader.join();
        }
    }
    let text = |output: &Arc<Mutex<Output>>| {
        output
            .lock()
            .map(|output| {
                (
                    String::from_utf8_lossy(&output.bytes).into_owned(),
                    output.truncated,
                )
            })
            .unwrap_or_default()
    };
    let (stdout, stdout_truncated) = text(&stdout);
    let (stderr, stderr_truncated) = text(&stderr);
    Ok(json!({
        "exitCode": status.code(),
        "stdout": stdout,
        "stderr": stderr,
        "stdoutTruncated": stdout_truncated,
        "stderrTruncated": stderr_truncated,
        "timedOut": timed_out,
        "limited": limited,
    }))
}

fn read_file(request: &Value, own: Option<&Path>) -> Result<Response, Failure> {
    let path = expand(request["path"].as_str().ok_or("path is required")?)?;
    // Before opening, so the answer does not even tell whether the file exists.
    if own.is_some_and(|own| inside(&path, own)) || holds_keys(&path) {
        return Err(closed());
    }
    let file = File::open(&path).map_err(|error| {
        let status = if error.kind() == std::io::ErrorKind::NotFound {
            404
        } else {
            400
        };
        Failure(status, format!("{}: {error}", path.display()))
    })?;
    for folder in own.map(Path::to_path_buf).into_iter().chain(keys_folder()) {
        checked(&file, &folder)?;
    }
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err(format!("Not a file: {}", path.display()).into());
    }
    if metadata.len() > MAX_FILE {
        return Err(Failure(413, "The file is larger than 200 MB".into()));
    }
    Ok(Response::File(file, metadata.len()))
}

static PARTS: AtomicU64 = AtomicU64::new(0);

fn write_file(stream: &mut UnixStream, head: &Head, access: &Access) -> Result<Value, Failure> {
    let mut path = None;
    let mut overwrite = false;
    let mut escape = false;
    for pair in head.query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "path" => path = Some(percent_decode(value)?),
            "overwrite" => overwrite = matches!(value, "1" | "true"),
            "escape" => escape = matches!(value, "1" | "true"),
            _ => {}
        }
    }
    let path = expand(&path.ok_or("path is required")?)?;
    let confined = access.native && !escape;
    let starts = confined
        .then(home)
        .transpose()?
        .map(|home| Starts::new(&home));
    // The copies of replaced files are not written over, whoever asks.
    if inside(&path, &backups_folder(&home()?)) || holds_keys(&path) || holds_app(&path) {
        return Err(closed());
    }
    let own = access.closed();
    let keep = Keep {
        own: own.as_deref(),
        starts: starts.as_ref(),
    };
    store(stream, head, &path, overwrite, keep, &paused)
}

/// Where `store` writes nothing.
#[derive(Clone, Copy, Default)]
struct Keep<'a> {
    own: Option<&'a Path>,
    starts: Option<&'a Starts>,
}

fn store(
    stream: &mut impl Read,
    head: &Head,
    path: &Path,
    overwrite: bool,
    Keep { own, starts }: Keep<'_>,
    paused: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    if own.is_some_and(|own| inside(path, own)) {
        return Err(closed());
    }
    if head.content_length as u64 > MAX_FILE {
        return Err(Failure(413, "The file is larger than 200 MB".into()));
    }
    let name = path
        .file_name()
        .ok_or_else(|| format!("Not a file path: {}", path.display()))?;
    let parent = path.parent().ok_or("The path has no folder")?;
    let folder = open_folder(parent)?;
    // From here on only this folder, so one swapped for a link while the body arrives leads nowhere else.
    let real = folder
        .true_path()
        .map_err(|error| error.to_string())?
        .join(name);
    if own.is_some_and(|own| inside(&real, own))
        || inside(&real, &backups_folder(&home()?))
        || holds_keys(&real)
        || holds_app(&real)
    {
        return Err(closed());
    }
    let path = if own.is_some() { &real } else { path };
    if starts.is_some_and(|starts| starts.holds(&real)) {
        return Err(needs_permission());
    }
    if folder.leads_to_folder(name) {
        return Err(format!("A folder already has this name: {}", path.display()).into());
    }
    if !overwrite && folder.has(name) {
        return Err(Failure(
            409,
            format!(
                "{} already exists. Add --overwrite to replace it.",
                path.display()
            ),
        ));
    }
    // Not the whole name: a valid name near the 255-byte limit would make the part's name too long.
    let short: String = name.to_string_lossy().chars().take(40).collect();
    let part = std::ffi::OsString::from(format!(
        ".{short}.orbitbot-{}-{}.part",
        std::process::id(),
        PARTS.fetch_add(1, Ordering::Relaxed)
    ));
    // A replaced file keeps its rights: a script still starts, a private file stays private.
    let old = if overwrite {
        let there = folder.read(name).and_then(|file| file.metadata());
        there.ok().map(|meta| meta.permissions().mode() & 0o777)
    } else {
        None
    };
    let result = (|| -> Result<(), Failure> {
        // The usual rights of a new file, like a program the user starts. What replaces a file is
        // closed to others until it has the rights of the old one.
        let mut file = folder
            .create_new(&part, if old.is_some() { 0o600 } else { 0o666 })
            .map_err(|error| error.to_string())?;
        let first = head.rest.len().min(head.content_length);
        file.write_all(&head.rest[..first])
            .map_err(|error| error.to_string())?;
        let remaining = (head.content_length - first) as u64;
        let copied = std::io::copy(&mut stream.take(remaining), &mut file)
            .map_err(|error| error.to_string())?;
        if copied != remaining {
            return Err("The upload ended early".into());
        }
        if let Some(mode) = old {
            // A drive without rights must not stop the write.
            let _ = file.set_permissions(fs::Permissions::from_mode(mode));
        }
        settle(&file).map_err(|error| error.to_string())?;
        // Like the other requests: a pause that came while the body arrived stops the write
        // before the file gets its name.
        if paused() {
            return Err(Failure(403, PAUSED_TEXT.into()));
        }
        if overwrite {
            folder
                .rename(&part, name)
                .map_err(|error| error.to_string())?;
        } else {
            // A hard link fails if the name appeared meanwhile, so nothing is replaced.
            link_new(&folder, &part, name, Folder::link).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    Failure(409, format!("{} already exists", path.display()))
                } else {
                    Failure(400, error.to_string())
                }
            })?;
        }
        Ok(())
    })();
    let _ = folder.remove(&part);
    result?;
    Ok(json!({ "path": path.display().to_string(), "bytes": head.content_length }))
}

/// The folder of a file to write; what comes after works from it (`folder.rs`).
fn open_folder(folder: &Path) -> Result<Folder, Failure> {
    Folder::open(folder).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
            Failure(404, format!("Folder not found: {}", folder.display()))
        }
        _ => error.to_string().into(),
    })
}

/// Gives `part` its final name without ever replacing a file. A hard link does that in one
/// step; exFAT, FAT and many SMB shares can't link, so there an empty file takes the name
/// exclusively and `part` is renamed over it. No second copy: it would need the room and the time
/// of a large file once more, and leave half a file when it is cut off.
fn link_new(
    folder: &Folder,
    part: &OsStr,
    name: &OsStr,
    link: impl Fn(&Folder, &OsStr, &OsStr) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // macOS answers `link(2)` on SMB and msdos/exFAT volumes with ENOTSUP or EOPNOTSUPP, which
    // std does not map to `ErrorKind::Unsupported`.
    #[cfg(target_os = "macos")]
    const NO_LINKS: [i32; 2] = [45, 102];
    #[cfg(not(target_os = "macos"))]
    const NO_LINKS: [i32; 1] = [95];
    match link(folder, part, name) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
            ) || error
                .raw_os_error()
                .is_some_and(|code| NO_LINKS.contains(&code)) =>
        {
            drop(folder.create_new(name, 0o666)?);
            let result = folder.rename(part, name);
            if result.is_err() {
                let _ = folder.remove(name);
            }
            result
        }
        result => result,
    }
}

fn percent_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = text
                    .get(index + 1..index + 3)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .ok_or("Invalid percent encoding")?;
                out.push(hex);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "The path is not UTF-8".into())
}

fn read_head(stream: &mut impl Read) -> Result<Head, Failure> {
    let mut data = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let size = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if size == 0 {
            return Err("Incomplete bridge request".into());
        }
        data.extend_from_slice(&buffer[..size]);
        if let Some(end) = find(&data, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            let mut lines = head.lines();
            let mut request_line = lines.next().unwrap_or_default().split(' ');
            let method = request_line.next().unwrap_or_default().to_string();
            let target = request_line.next().unwrap_or_default();
            if !matches!(request_line.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
                return Err("Unsupported bridge request".into());
            }
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            // The body is only ever framed by one valid Content-Length. Anything else (a value
            // that is no number, two values, chunked transfer) is refused, never read as an
            // empty body that `/mac/write` would store, or with `overwrite` replace a file with.
            let mut content_length = None;
            for line in lines {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                let name = name.trim();
                if name.eq_ignore_ascii_case("transfer-encoding") {
                    return Err("Bridge requests need a Content-Length".into());
                }
                if name.eq_ignore_ascii_case("content-length") {
                    let value = value.trim();
                    let length = value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit())
                        .then(|| value.parse::<usize>().ok())
                        .flatten()
                        .ok_or("Invalid Content-Length")?;
                    if content_length.replace(length).is_some() {
                        return Err("Duplicate Content-Length".into());
                    }
                }
            }
            let content_length = content_length.unwrap_or(0);
            return Ok(Head {
                method,
                path: path.to_string(),
                query: query.to_string(),
                content_length,
                rest: data[end + 4..].to_vec(),
            });
        }
        if data.len() > MAX_HEAD {
            return Err("Bridge request head is too large".into());
        }
    }
}

fn read_body(stream: &mut impl Read, head: &Head) -> Result<Vec<u8>, Failure> {
    if head.content_length > MAX_REQUEST {
        return Err(Failure(413, "Bridge request is too large".into()));
    }
    let mut data = head.rest.clone();
    data.truncate(head.content_length);
    let mut buffer = [0; 8192];
    while data.len() < head.content_length {
        let size = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if size == 0 {
            return Err("Incomplete bridge body".into());
        }
        let take = size.min(head.content_length - data.len());
        data.extend_from_slice(&buffer[..take]);
    }
    Ok(data)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "Bad Request",
    }
}

fn write_head(
    stream: &mut UnixStream,
    status: u16,
    content_type: &str,
    length: u64,
) -> Result<(), String> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n",
        reason(status)
    );
    stream
        .write_all(head.as_bytes())
        .map_err(|error| error.to_string())
}

fn write_response(
    stream: &mut UnixStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), String> {
    write_head(stream, status, content_type, body.len() as u64)?;
    stream.write_all(body).map_err(|error| error.to_string())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_that_cannot_be_saved_says_so() {
        let dir = std::env::temp_dir().join(format!("orbitbot-pause-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("paused");
        assert!(
            write_pause(&file, false).is_ok(),
            "nothing to remove is fine"
        );
        assert!(write_pause(&file, true).is_ok() && file.exists());
        assert!(write_pause(&file, false).is_ok() && !file.exists());
        assert!(write_pause(&dir.join("no/such/folder"), true).is_err());
        // A folder cannot be removed like a file: the pause must not count as lifted.
        fs::create_dir_all(dir.join("folder/inside")).unwrap();
        assert!(write_pause(&dir.join("folder"), false).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paused_actions_are_refused_and_arbitrary_input_stays_private() {
        let dir = std::env::temp_dir().join(format!("orbit-log-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(record(&dir, "/secret", true).unwrap_err().0, 403);
        record(&dir, "/mac/run", false).unwrap();
        let log = fs::read_to_string(dir.join(LOG_NAME)).unwrap();
        assert!(!log.contains("secret"));
        assert!(log.contains("pausiert") && log.contains("Befehl ausführen"));
        // A date a person can read, not the seconds since 1970.
        assert!(
            log.lines()
                .all(|line| line.as_bytes()[4] == b'-' && line.as_bytes()[13] == b':')
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_volume_without_hard_links_gets_the_file_itself_but_never_replaces_one() {
        let dir = temp_dir("link");
        let folder = Folder::open(&dir).unwrap();
        let (part, name) = (OsStr::new("a.part"), OsStr::new("a.txt"));
        let target = dir.join(name);
        fs::write(dir.join(part), "hello").unwrap();
        let no_links = |_: &Folder, _: &OsStr, _: &OsStr| {
            Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
        };
        let before = fs::metadata(dir.join(part)).unwrap().ino();
        link_new(&folder, part, name, no_links).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
        // Renamed, not copied: a large file needs its room only once.
        assert_eq!(fs::metadata(&target).unwrap().ino(), before);
        assert!(!dir.join(part).exists());
        fs::write(dir.join(part), "other").unwrap();
        let error = link_new(&folder, part, name, no_links).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
        assert_eq!(fs::read_to_string(dir.join(part)).unwrap(), "other");
        // Another request was faster and took the part: no empty file keeps the name.
        fs::remove_file(dir.join(part)).unwrap();
        let second = OsStr::new("a 2.txt");
        let error = link_new(&folder, part, second, no_links).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(!dir.join(second).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn enotsup_from_link_also_gets_the_name() {
        // Review rust F7: macOS reports ENOTSUP (45) / EOPNOTSUPP (102), Linux 95.
        let dir = temp_dir("enotsup");
        let folder = Folder::open(&dir).unwrap();
        let (part, name) = (OsStr::new("a.part"), OsStr::new("a.txt"));
        let target = dir.join(name);
        fs::write(dir.join(part), "hello").unwrap();
        #[cfg(target_os = "macos")]
        let code = 45;
        #[cfg(not(target_os = "macos"))]
        let code = 95;
        let no_links =
            move |_: &Folder, _: &OsStr, _: &OsStr| Err(std::io::Error::from_raw_os_error(code));
        link_new(&folder, part, name, no_links).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello");
        let _ = fs::remove_dir_all(dir);
    }

    /// One request over a socket pair, answered by `handle`; the peer is this very process.
    fn ask(access: &Access, dir: &Path, path: &str, body: &Value) -> (u16, Value) {
        let (mut client, server) = UnixStream::pair().unwrap();
        let body = body.to_string();
        write!(
            client,
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        // Read while it answers: a long answer does not fit into the socket.
        let answer = thread::scope(|scope| {
            let reader = scope.spawn(move || {
                let mut answer = String::new();
                client.read_to_string(&mut answer).map(|_| answer)
            });
            handle(server, access, dir).unwrap();
            reader.join().unwrap().unwrap()
        });
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap())
    }

    #[test]
    fn only_the_tunnel_of_the_app_uses_the_mac() {
        let dir = temp_dir("peer");
        let marker = dir.join("ran");
        let command = json!({"command": format!("touch '{}'", marker.display())});
        let own = std::process::id();
        let peer = |peer| Access {
            peer,
            ..Access::default()
        };
        // Another program of this user connects while the tunnel is up, or no tunnel is.
        for tunnel in [own + 1, 0] {
            for path in [
                "/mac/run",
                "/mac/read",
                "/mac/write",
                "/mac/ui",
                "/mac/info",
            ] {
                let (status, answer) = ask(&peer(tunnel), &dir, path, &command);
                assert_eq!(status, 403, "{path}: {answer}");
            }
        }
        assert!(!marker.exists());
        // `botctl screen` on this Mac connects itself: it gets past the check to the action.
        let (status, answer) = ask(&peer(own + 1), &dir, "/screen", &json!({"action": "fly"}));
        assert_eq!(
            (status, &answer["error"]),
            (400, &json!("Unknown screen action"))
        );
        // The tunnel itself.
        let (status, answer) = ask(&peer(own), &dir, "/mac/run", &command);
        assert_eq!((status, &answer["exitCode"]), (200, &json!(0)), "{answer}");
        assert!(marker.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    /// Starts `body` at `path` and hangs up after `wait`; how long the bridge went on after that.
    fn hang_up(dir: &Path, path: &str, body: &Value, wait: Duration) -> Duration {
        let (mut client, server) = UnixStream::pair().unwrap();
        let body = body.to_string();
        write!(
            client,
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let access = Access {
            peer: std::process::id(),
            ..Access::default()
        };
        thread::scope(|scope| {
            let bridge = scope.spawn(|| {
                let _ = handle(server, &access, dir);
            });
            thread::sleep(wait);
            drop(client);
            let left = Instant::now();
            bridge.join().unwrap();
            left.elapsed()
        })
    }

    #[test]
    fn a_failed_accept_does_not_end_the_bridge() {
        let dir = temp_dir("accept");
        let socket = dir.join("b.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        // Now every `accept` without a caller fails, as it does when the files run out.
        listener.set_nonblocking(true).unwrap();
        let log = dir.clone();
        thread::spawn(move || serve(&listener, &log));
        thread::sleep(Duration::from_millis(300));
        let mut client = UnixStream::connect(&socket).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = client.write_all(b"GET /mac/info HTTP/1.1\r\n\r\n");
        let mut answer = [0u8; 5];
        client.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"HTTP/");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_command_ends_when_the_server_hangs_up() {
        let dir = temp_dir("hang-up");
        let late = dir.join("late");
        let command = format!("touch started; sleep 4; touch '{}'", late.display());
        let body = json!({"command": command, "cwd": dir});
        let after = hang_up(&dir, "/mac/run", &body, Duration::from_secs(1));
        assert!(dir.join("started").exists());
        assert!(after < Duration::from_secs(3), "{after:?}");
        thread::sleep(Duration::from_secs(4).saturating_sub(after));
        assert!(!late.exists());
        // Who stays on the line gets the answer.
        let access = Access {
            peer: std::process::id(),
            ..Access::default()
        };
        let stay = json!({"command": "sleep 0.3; echo done"});
        let (status, answer) = ask(&access, &dir, "/mac/run", &stay);
        assert_eq!((status, &answer["stdout"]), (200, &json!("done\n")));
        fs::remove_dir_all(dir).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitbot-bridge-{name}-{}-{}",
            std::process::id(),
            PARTS.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn head(body: &[u8]) -> Head {
        Head {
            method: "POST".into(),
            path: "/mac/write".into(),
            query: String::new(),
            content_length: body.len(),
            rest: body.to_vec(),
        }
    }

    #[test]
    fn finds_the_http_header_boundary() {
        assert_eq!(find(b"abc\r\n\r\nbody", b"\r\n\r\n"), Some(3));
        assert_eq!(find(b"abc", b"\r\n\r\n"), None);
    }

    #[test]
    fn rejects_unknown_actions_without_touching_the_computer() {
        let error = screen(&json!({"action":"unknown"})).unwrap_err();
        assert_eq!(error, Failure(400, "Unknown screen action".into()));
    }

    #[test]
    fn parses_the_request_head_and_keeps_early_body_bytes() {
        let raw = b"POST /mac/write?path=%7E%2Fa%20b.txt&overwrite=1 HTTP/1.1\r\nContent-Length: 5\r\n\r\nhel";
        let head = read_head(&mut &raw[..]).unwrap();
        assert_eq!(
            (head.method.as_str(), head.path.as_str()),
            ("POST", "/mac/write")
        );
        assert_eq!(head.query, "path=%7E%2Fa%20b.txt&overwrite=1");
        assert_eq!(
            (head.content_length, head.rest.as_slice()),
            (5, &b"hel"[..])
        );
        assert_eq!(percent_decode("%7E%2Fa%20b.txt").unwrap(), "~/a b.txt");
        assert!(read_head(&mut &b"GET / FTP/1\r\n\r\n"[..]).is_err());
    }

    #[test]
    fn run_returns_the_exit_code_and_caps_output() {
        let dir = temp_dir("run");
        let result = run_shell(
            Command::new("/bin/sh")
                .arg("-c")
                .arg("head -c 100000 /dev/zero | tr '\\0' x; echo oops >&2; exit 3"),
            &dir,
            Duration::from_secs(20),
            &|| false,
        )
        .unwrap();
        assert_eq!(result["exitCode"], 3);
        assert_eq!(result["stdout"].as_str().unwrap().len(), MAX_OUTPUT);
        assert_eq!(result["stdoutTruncated"], true);
        assert_eq!(result["stderr"], "oops\n");
        assert_eq!(result["stderrTruncated"], false);
        assert_eq!(result["timedOut"], false);
        assert!(
            run(
                &json!({"command":"true","timeout":601}),
                None,
                false,
                &|| false
            )
            .is_err(),
            "timeouts stop at 600 s"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// `quit` sets flags of the whole program, so this runs in a program of its own.
    #[test]
    fn quitting_stops_a_running_command_and_lets_it_clean_up() {
        const ALONE: &str = "ORBITBOT_QUIT_TEST";
        if std::env::var_os(ALONE).is_none() {
            let alone = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "bridge::tests::quitting_stops_a_running_command_and_lets_it_clean_up",
                ])
                .env(ALONE, "1")
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&alone.stdout);
            assert!(alone.status.success() && out.contains("1 passed"), "{out}");
            return;
        }
        // The shell itself cleans up, and a program behind a shell that dies at once.
        let commands = [
            "trap 'touch cleaned; exit' TERM; touch started; sleep 20 & wait; touch late",
            "sh -c \"trap 'sleep 0.2; touch cleaned; exit' TERM; touch started; sleep 20 & wait\"; touch late",
        ];
        let running: Vec<_> = commands
            .into_iter()
            .enumerate()
            .map(|(n, script)| {
                let dir = temp_dir(&format!("quit{n}"));
                let cwd = dir.clone();
                let run = thread::spawn(move || {
                    let mut command = Command::new("/bin/sh");
                    command.args(["-c", script]);
                    run_shell(&mut command, &cwd, Duration::from_secs(30), &paused)
                });
                (dir, run)
            })
            .collect();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !running.iter().all(|(dir, _)| dir.join("started").exists()) {
            assert!(Instant::now() < deadline, "a command did not start");
            thread::sleep(Duration::from_millis(10));
        }
        quit();
        assert_eq!(RUNNING.load(Ordering::SeqCst), 0);
        for (dir, run) in running {
            assert!(dir.join("cleaned").exists(), "{}", dir.display());
            assert!(!dir.join("late").exists());
            let Err(Failure(403, why)) = run.join().unwrap() else {
                panic!("the command was not reported as stopped");
            };
            assert_eq!(why, QUIT_TEXT);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn run_returns_without_waiting_for_a_background_program_and_leaves_it_running() {
        let dir = temp_dir("background");
        let marker = dir.join("still-running");
        let started = Instant::now();
        let result = run_shell(
            Command::new("/bin/sh").arg("-c").arg(format!(
                "(sleep 3; touch '{}') & echo started",
                marker.display()
            )),
            &dir,
            Duration::from_secs(20),
            &|| false,
        )
        .unwrap();
        assert_eq!(result["exitCode"], 0);
        assert_eq!(result["stdout"], "started\n");
        assert_eq!(result["timedOut"], false);
        assert!(
            started.elapsed() < Duration::from_millis(2900),
            "returns after the 2 s grace, not when the background program ends"
        );
        thread::sleep(Duration::from_secs(2));
        assert!(marker.exists(), "the background program kept running");
        fs::remove_dir_all(dir).unwrap();
    }

    /// By hand, with a heavy command: `GPU_COMMAND='…' cargo test gpu_limit -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a command that fills the GPU"]
    fn gpu_limit() {
        let command = std::env::var("GPU_COMMAND").expect("GPU_COMMAND");
        let run = thread::spawn(move || {
            let dir = temp_dir("gpu");
            let mut shell = Command::new("/bin/zsh");
            run_shell(
                shell.arg("-lc").arg(command),
                &dir,
                Duration::from_secs(30),
                &|| false,
            )
            .unwrap()
        });
        while !run.is_finished() {
            println!("GPU {} %", gpu_load());
            thread::sleep(Duration::from_secs(1));
        }
        assert_eq!(run.join().unwrap()["limited"], true);
    }

    #[test]
    fn the_gpu_load_is_read_from_ioreg() {
        let text =
            r#""PerformanceStatistics" = {"Tiler Utilization %"=22,"Device Utilization %"=97}"#;
        assert_eq!(parse_gpu_load(text), 97);
        assert_eq!(parse_gpu_load("nothing"), 0);
    }

    #[test]
    fn a_command_gives_way_on_the_cpu() {
        let dir = temp_dir("nice");
        let result = run_shell(
            Command::new("/bin/sh")
                .arg("-c")
                .arg("sleep 0.3; ps -o nice= -p $$"),
            &dir,
            Duration::from_secs(5),
            &|| false,
        )
        .unwrap();
        assert_eq!(result["stdout"].as_str().unwrap().trim(), "15");
        assert_eq!(result["limited"], false);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn run_timeout_kills_the_child_and_its_group() {
        let dir = temp_dir("timeout");
        let marker = dir.join("survived");
        let started = Instant::now();
        let result = run_shell(
            Command::new("/bin/sh").arg("-c").arg(format!(
                "(sleep 3; touch '{}') & sleep 30",
                marker.display()
            )),
            &dir,
            Duration::from_millis(300),
            &|| false,
        )
        .unwrap();
        assert_eq!(result["timedOut"], true);
        assert!(result["exitCode"].is_null(), "killed by a signal");
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "the background child was killed too");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pausing_kills_a_running_command_and_its_group() {
        let dir = temp_dir("pause-run");
        let marker = dir.join("survived");
        let started = Instant::now();
        let result = run_shell(
            Command::new("/bin/sh").arg("-c").arg(format!(
                "(sleep 3; touch '{}') & sleep 30",
                marker.display()
            )),
            &dir,
            Duration::from_secs(8),
            &|| started.elapsed() >= Duration::from_millis(300),
        );
        assert!(
            matches!(result, Err(ref failure) if format!("{failure:?}").contains("403")),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "the background child was killed too");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pausing_stops_a_file_that_is_being_sent() {
        let asked = std::cell::Cell::new(0);
        let mut sent = Vec::new();
        let size = 10 * 1024 * 1024;
        let result = send_file(&mut std::io::repeat(1), size, &mut sent, &|| {
            asked.set(asked.get() + 1);
            asked.get() > 2
        });
        assert!(result.is_err(), "{result:?}");
        assert!((sent.len() as u64) < size / 2, "{}", sent.len());
    }

    #[test]
    fn write_refuses_to_overwrite_without_the_flag() {
        let dir = temp_dir("write");
        let path = dir.join("Liste.xlsx");
        let stored = store(
            &mut &b""[..],
            &head(b"neu"),
            &path,
            false,
            Keep::default(),
            &|| false,
        )
        .unwrap();
        assert_eq!(stored["bytes"], 3);
        assert_eq!(fs::read(&path).unwrap(), b"neu");

        let refused = store(
            &mut &b""[..],
            &head(b"anders"),
            &path,
            false,
            Keep::default(),
            &|| false,
        )
        .unwrap_err();
        assert_eq!(refused.0, 409);
        assert_eq!(fs::read(&path).unwrap(), b"neu", "unchanged");

        store(
            &mut &b""[..],
            &head(b"anders"),
            &path,
            true,
            Keep::default(),
            &|| false,
        )
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"anders");

        // The rest of the body arrives after the head; no part files are left behind.
        let mut split = head(b"ab");
        split.content_length = 4;
        store(
            &mut &b"cd"[..],
            &split,
            &dir.join("b.txt"),
            false,
            Keep::default(),
            &|| false,
        )
        .unwrap();
        assert_eq!(fs::read(dir.join("b.txt")).unwrap(), b"abcd");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_replaced_file_keeps_its_rights() {
        let dir = temp_dir("rights");
        let mode = |name: &str| fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
        let write = |name: &str, overwrite: bool| {
            store(
                &mut &b""[..],
                &head(b"new"),
                &dir.join(name),
                overwrite,
                Keep::default(),
                &|| false,
            )
            .unwrap();
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"new");
        };
        for (name, rights) in [("start.sh", 0o755), (".env", 0o600)] {
            fs::write(dir.join(name), "old").unwrap();
            fs::set_permissions(dir.join(name), fs::Permissions::from_mode(rights)).unwrap();
            write(name, true);
            assert_eq!(mode(name), rights, "{name}");
        }
        // A new file gets the usual rights, with the flag or without it.
        fs::write(dir.join("usual"), "x").unwrap();
        write("a.txt", false);
        write("b.txt", true);
        assert_eq!(
            (mode("a.txt"), mode("b.txt")),
            (mode("usual"), mode("usual"))
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 5, "no part left");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Swaps `d` for a link to `outside`, once, when the first byte of the body is read. What `d` holds
    /// is copied there first: the case that the swap was already in place when the part was made.
    struct Swap<'a>(&'a Path, bool);

    impl Read for Swap<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.1 {
                return Ok(0);
            }
            self.1 = true;
            let (d, outside) = (self.0.join("d"), self.0.join("outside"));
            for entry in fs::read_dir(&d)? {
                let entry = entry?;
                if entry.file_name() != "a.plist" {
                    fs::copy(entry.path(), outside.join(entry.file_name()))?;
                }
            }
            fs::rename(&d, self.0.join("old"))?;
            std::os::unix::fs::symlink(&outside, &d)?;
            out[0] = b'x';
            Ok(1)
        }
    }

    #[test]
    fn a_folder_swapped_for_a_link_during_a_write_leads_nowhere() {
        for overwrite in [false, true] {
            let dir = temp_dir("swap");
            let (d, outside) = (dir.join("d"), dir.join("outside"));
            fs::create_dir_all(&d).unwrap();
            fs::create_dir_all(&outside).unwrap();
            if overwrite {
                fs::write(d.join("a.plist"), "old").unwrap();
                fs::write(outside.join("a.plist"), "the user's").unwrap();
            }
            let mut request = head(b"");
            request.content_length = 1;
            let own = dir.join("own");
            let keep = Keep {
                own: Some(&own),
                starts: None,
            };
            let path = d.join("a.plist");
            let _ = store(
                &mut Swap(&dir, false),
                &request,
                &path,
                overwrite,
                keep,
                &|| false,
            );
            let there = fs::read_to_string(outside.join("a.plist")).ok();
            assert_eq!(there.as_deref(), overwrite.then_some("the user's"));
            // The folder that was checked got it, and no part stays there.
            assert_eq!(fs::read_to_string(dir.join("old/a.plist")).unwrap(), "x");
            assert_eq!(fs::read_dir(dir.join("old")).unwrap().count(), 1);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_link_to_the_folder_of_the_keys_takes_no_file() {
        let keys = keys_folder().unwrap();
        fs::create_dir_all(&keys).unwrap();
        let dir = temp_dir("keys-link");
        std::os::unix::fs::symlink(&keys, dir.join("d")).unwrap();
        let path = dir.join("d/write-test");
        let refused = store(
            &mut &b""[..],
            &head(b"x"),
            &path,
            false,
            Keep::default(),
            &|| false,
        );
        assert!(!keys.join("write-test").exists());
        assert_eq!(refused.unwrap_err(), closed());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pause_during_the_upload_stores_nothing() {
        let dir = temp_dir("paused");
        let path = dir.join("neu.txt");
        let refused = store(
            &mut &b""[..],
            &head(b"neu"),
            &path,
            false,
            Keep::default(),
            &|| true,
        )
        .unwrap_err();
        assert_eq!(refused.0, 403);
        assert!(fs::symlink_metadata(&path).is_err(), "nothing stored");
        fs::write(&path, b"alt").unwrap();
        let refused = store(
            &mut &b""[..],
            &head(b"neu"),
            &path,
            true,
            Keep::default(),
            &|| true,
        )
        .unwrap_err();
        assert_eq!(refused.0, 403);
        assert_eq!(fs::read(&path).unwrap(), b"alt", "not replaced");
        let names: Vec<_> = fs::read_dir(&dir).unwrap().collect();
        assert_eq!(names.len(), 1, "no part file left");
        assert_eq!(reason(403), "Forbidden");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_body_of_unknown_length_is_refused_not_stored_empty() {
        for raw in [
            &b"POST /mac/write?path=~%2Fx HTTP/1.1\r\nContent-Length: 12abc\r\n\r\nhello"[..],
            b"POST /mac/write?path=~%2Fx HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
            b"POST /mac/write?path=~%2Fx HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            b"POST /mac/write?path=~%2Fx HTTP/1.1\r\nContent-Length: 5\r\nContent-Length: 0\r\n\r\nhello",
        ] {
            let error = read_head(&mut &raw[..]).unwrap_err();
            assert_eq!(error.0, 400, "{}", String::from_utf8_lossy(raw));
        }
        // No body at all is still a request of length 0 (GET /mac/info).
        let head = read_head(&mut &b"GET /mac/info HTTP/1.1\r\n\r\n"[..]).unwrap();
        assert_eq!(head.content_length, 0);
    }

    #[test]
    fn a_name_near_the_length_limit_can_be_written() {
        let dir = temp_dir("long");
        let path = dir.join(format!("{}.txt", "a".repeat(250)));
        store(
            &mut &b""[..],
            &head(b"x"),
            &path,
            false,
            Keep::default(),
            &|| false,
        )
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"x");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn read_streams_files_and_rejects_folders() {
        let dir = temp_dir("read");
        fs::write(dir.join("a.txt"), b"hallo").unwrap();
        let path = dir.join("a.txt").display().to_string();
        let Response::File(_, size) = read_file(&json!({ "path": path }), None).unwrap() else {
            panic!("expected a file");
        };
        assert_eq!(size, 5);
        let folder = dir.display().to_string();
        assert!(read_file(&json!({ "path": folder }), None).is_err());
        assert_eq!(
            read_file(&json!({"path":"relative.txt"}), None)
                .unwrap_err()
                .0,
            400
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// The folder of a server on this Mac with a made-up secret, and a folder beside it.
    fn own_folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = temp_dir(name).canonicalize().unwrap();
        let own = dir.join("Home/.orbitbot-mac");
        fs::create_dir_all(own.join("data")).unwrap();
        fs::create_dir_all(dir.join("free")).unwrap();
        fs::write(own.join("data/login.key"), "GEHEIM").unwrap();
        std::os::unix::fs::symlink(own.join("data"), dir.join("free/folder")).unwrap();
        std::os::unix::fs::symlink(own.join("data/login.key"), dir.join("free/file")).unwrap();
        (dir, own)
    }

    /// Other names of the secret: links, another spelling, detours, the data volume, the number.
    fn aliases(dir: &Path, own: &Path) -> Vec<String> {
        let plain = own.join("data/login.key").display().to_string();
        let meta = fs::metadata(&plain).unwrap();
        vec![
            plain.replace(
                "/Home/.orbitbot-mac/data/login.key",
                "/hOME/.OrbitBot-MAC/Data/LOGIN.key",
            ),
            plain.replace("/private/var/", "/var/"),
            format!("/System/Volumes/Data{plain}"),
            format!(
                "{}/free/../Home/./.orbitbot-mac//data/login.key",
                dir.display()
            ),
            format!("{}/free/folder/login.key", dir.display()),
            format!("{}/free/file", dir.display()),
            format!("/.vol/{}/{}", meta.dev(), meta.ino()),
            plain,
        ]
    }

    #[test]
    fn commands_never_get_into_the_folder_of_the_server_on_this_mac() {
        let (dir, own) = own_folder("closed-run");
        let run = |command: &str| {
            let request =
                json!({"command": command, "cwd": dir.join("free").display().to_string()});
            run(&request, Some(&own), false, &|| false).unwrap()
        };
        for path in aliases(&dir, &own) {
            let result = run(&format!("cat '{path}'"));
            assert_ne!(result["exitCode"], 0, "{path}: {result}");
            assert_eq!(result["stdout"], "", "{path}");
        }
        let (at, key) = (own.display(), own.join("data/login.key"));
        for command in [
            format!("ls -A '{at}'"),
            format!("cd '{at}/data' && cat login.key"),
            format!("ln '{}' hard && cat hard", key.display()),
            format!("cp -c '{}' clone && cat clone", key.display()),
            format!("mv '{at}' moved"),
            format!("echo x > '{at}/data/login.key'"),
            format!("rm '{at}/data/login.key'"),
        ] {
            let result = run(&command);
            assert_ne!(result["exitCode"], 0, "{command}: {result}");
            assert!(!result["stdout"].as_str().unwrap().contains("GEHEIM"));
        }
        assert_eq!(fs::read_to_string(&key).unwrap(), "GEHEIM");
        let inside = json!({"command": "true", "cwd": own.display().to_string()});
        assert_eq!(
            super::run(&inside, Some(&own), false, &|| false)
                .unwrap_err()
                .0,
            403
        );
        // Everything else works, `ps` included.
        let result = run("echo hi > new && cat new && ps -o pid= -p 1");
        assert_eq!(
            (&result["exitCode"], &result["stderr"]),
            (&json!(0), &json!(""))
        );
        assert!(result["stdout"].as_str().unwrap().starts_with("hi\n"));
        // With a server elsewhere nothing changes: no sandbox.
        assert_eq!(
            shell("x", None, false, None, None).get_program(),
            "/bin/zsh"
        );
        let free = json!({"command": format!("cat '{}'", key.display())});
        assert_eq!(
            super::run(&free, None, false, &|| false).unwrap()["stdout"],
            "GEHEIM"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_of_the_server_on_this_mac_are_neither_read_nor_written() {
        let (dir, own) = own_folder("closed-files");
        let mut paths = aliases(&dir, &own);
        paths.push(own.join("data/not-there").display().to_string());
        for path in &paths {
            let refused = read_file(&json!({ "path": path }), Some(&own)).unwrap_err();
            assert_eq!(refused, closed(), "{path}");
            for overwrite in [false, true] {
                let target = Path::new(path);
                let refused = store(
                    &mut &b""[..],
                    &head(b"x"),
                    target,
                    overwrite,
                    Keep {
                        own: Some(&own),
                        starts: None,
                    },
                    &|| false,
                );
                assert_eq!(refused.unwrap_err(), closed(), "{path}");
            }
        }
        let folder = dir.join("free/folder/new");
        let refused = store(
            &mut &b""[..],
            &head(b"x"),
            &folder,
            false,
            Keep {
                own: Some(&own),
                starts: None,
            },
            &|| false,
        );
        assert_eq!(refused.unwrap_err(), closed());
        assert_eq!(fs::read_dir(own.join("data")).unwrap().count(), 1);

        // A neighbour with a similar name is free, and so is everything with a server elsewhere.
        let near = dir.join("Home/.orbitbot-mac-notes");
        store(
            &mut &b""[..],
            &head(b"mine"),
            &near,
            false,
            Keep {
                own: Some(&own),
                starts: None,
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&near).unwrap(), "mine");
        assert!(read_file(&json!({"path": near.display().to_string()}), Some(&own)).is_ok());
        assert!(read_file(&json!({ "path": paths[0] }), None).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn with_the_server_on_this_mac_only_it_uses_the_bridge() {
        let dir = temp_dir("own-peer");
        let me = std::process::id();
        let access = |peer| Access {
            peer,
            native: true,
            own: Some(dir.clone()),
        };
        let fly = json!({"action": "fly"});
        for path in ["/screen", "/mac/run", "/mac/read", "/mac/ui"] {
            for peer in [0, me + 1] {
                assert_eq!(ask(&access(peer), &dir, path, &fly).0, 403, "{path}");
            }
        }
        assert_eq!(ask(&access(me), &dir, "/screen", &fly).0, 400);
        // A server that ended leaves nothing open, and an old one does not shut out the new one.
        let mut ended = access(me);
        ended.end(me);
        assert_eq!((ended.peer, ended.own.is_some()), (0, true));
        let mut newer = access(me);
        newer.end(me + 1);
        assert_eq!(newer.peer, me);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Reads, runs, writes and types past `access` like the server does; true if all of it is refused.
    fn shut(access: &Access, dir: &Path, key: &Path) -> bool {
        let path = key.display().to_string();
        let free = dir.join("free").display().to_string();
        let run = json!({"command": format!("cat '{path}'"), "cwd": free});
        let (status, answer) = ask(access, dir, "/mac/run", &run);
        let requests = [
            ("/mac/read", json!({ "path": path })),
            (
                "/mac/ui",
                json!({"tool": "launch_app", "args": {"urls": [format!("file://{path}")]}}),
            ),
            (
                "/screen",
                json!({"action": "fly", "text": format!("cat {path}")}),
            ),
        ];
        let refused: Vec<bool> = requests
            .iter()
            .map(|(route, body)| {
                let (status, answer) = ask(access, dir, route, body);
                status == 403 && answer["error"] == closed().1
            })
            .chain([status == 200 && answer["stdout"] == "" && answer["exitCode"] != 0])
            .collect();
        assert!(
            refused.iter().all(|one| *one == refused[0]),
            "not all routes agree: {refused:?} {answer}"
        );
        refused[0]
    }

    #[test]
    fn the_keys_of_the_app_are_closed_whatever_server_is_connected() {
        let keys = keys_folder().unwrap();
        fs::create_dir_all(&keys).unwrap();
        let key = keys.join("id_ed25519");
        fs::write(&key, "GEHEIM").unwrap();
        let dir = temp_dir("keys");
        fs::create_dir_all(dir.join("free")).unwrap();
        let link = dir.join("free/link");
        std::os::unix::fs::symlink(&key, &link).unwrap();
        let app = keys.parent().unwrap().display().to_string();
        // Nothing of a server on this Mac is there, so commands have no sandbox.
        let elsewhere = Access {
            peer: std::process::id(),
            native: false,
            own: None,
        };
        let refused = |path: &str, body: Value| {
            let (status, answer) = ask(&elsewhere, &dir, path, &body);
            assert!(!answer.to_string().contains("GEHEIM"));
            status == 403 && answer["error"] == closed().1
        };
        for path in [&key, &link] {
            assert!(refused("/mac/read", json!({ "path": path })));
        }
        assert!(refused("/mac/run", json!({"command": "ls", "cwd": keys})));
        for command in [
            format!("cat '{app}/ssh/id_ed25519'"),
            format!("cat {}/SSH/*", app.replace(' ', "\\ ")),
            format!("cd \"{app}\" && cat */id_ed25519"),
        ] {
            assert!(
                refused("/mac/run", json!({ "command": command })),
                "{command}"
            );
            assert!(refused(
                "/screen",
                json!({"action": "fly", "text": command})
            ));
        }
        let urls = json!([format!("file://{}/ssh", app.replace(' ', "%20"))]);
        assert!(refused(
            "/mac/ui",
            json!({"tool": "launch_app", "args": {"urls": urls}})
        ));
        let query = format!(
            "path={}&overwrite=1",
            key.display().to_string().replace(' ', "%20")
        );
        let (mut client, mut server) = UnixStream::pair().unwrap();
        client.write_all(b"x").unwrap();
        let head = Head {
            method: "POST".into(),
            path: "/mac/write".into(),
            query,
            content_length: 1,
            rest: Vec::new(),
        };
        assert_eq!(
            write_file(&mut server, &head, &elsewhere).unwrap_err(),
            closed()
        );
        assert_eq!(fs::read_to_string(&key).unwrap(), "GEHEIM");
        // The rest of the Mac, the user's own keys and the app's other files are as before.
        for command in ["ls ~/.ssh", "echo id_ed25519"] {
            assert!(!names_keys(&json!({ "command": command })), "{command}");
        }
        assert!(!names_keys(
            &json!({"command": format!("cp ~/.ssh/config '{app}/Sicherungen/a'")})
        ));
        for dir in [keys, dir] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_folder_is_closed_to_a_server_elsewhere_from_the_moment_it_is_there() {
        let (dir, own) = own_folder("closed-elsewhere");
        let key = own.join("data/login.key");
        let me = std::process::id();
        let elsewhere = Access {
            peer: me,
            native: false,
            own: Some(own.clone()),
        };
        assert!(shut(&elsewhere, &dir, &key));
        // `botctl screen` on this Mac connects by itself; that depends on the connection alone.
        let fly = json!({"action": "fly"});
        let stranger = |native| Access {
            peer: me + 1,
            native,
            ..elsewhere.clone()
        };
        assert_eq!(ask(&stranger(false), &dir, "/screen", &fly).0, 400);
        assert_eq!(ask(&stranger(true), &dir, "/screen", &fly).0, 403);

        // Deleted: nothing is closed any more, and commands run as before, without a sandbox.
        let aside = dir.join("aside");
        fs::rename(&own, &aside).unwrap();
        let read = json!({"path": aside.join("data/login.key").display().to_string()});
        assert!(matches!(
            read_file(&read, elsewhere.closed().as_deref()),
            Ok(Response::File(..))
        ));
        assert_eq!(elsewhere.closed(), None);
        // A server on this Mac that is just starting keeps the place closed.
        let starting = Access {
            native: true,
            ..elsewhere.clone()
        };
        let closing = starting.closed().unwrap();
        assert_eq!(closing, own);
        assert!(inside(&own, &closing) && inside(&key, &closing));
        assert!(inside(&dir.join("Home/.OrbitBot-MAC/x"), &closing));
        assert!(!inside(&dir.join("free/new"), &closing));
        assert!(!inside(&dir.join("free/.orbitbot-mac"), &closing));
        let make = json!({"command": format!("mkdir '{}'", own.display()), "cwd": dir.display().to_string()});
        assert_ne!(ask(&starting, &dir, "/mac/run", &make).1["exitCode"], 0);
        assert!(!own.exists());

        // Made anew by another setup: another folder on the disk, the same place.
        fs::create_dir_all(own.join("data")).unwrap();
        fs::write(&key, "GEHEIM").unwrap();
        assert!(shut(&elsewhere, &dir, &key));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_request_for_an_app_does_not_name_the_folder() {
        let (dir, own) = own_folder("closed-names");
        let key = own.join("data/login.key").display().to_string();
        for text in [
            key.clone(),
            format!("file://{}", key.replace(".orbitbot", "%2Eorbitbot")),
            "open ~/.ORBITBOT-mac/data".into(),
            dir.join("free/file").display().to_string(),
        ] {
            let request = json!({"args": {"steps": [{"value": text}]}});
            assert!(names(&request, &own), "{text}");
        }
        for text in [
            "Hallo",
            "/",
            "~/Documents",
            "50% ab /tmp",
            "https://example.com",
        ] {
            assert!(!names(&json!([text, 1, null]), &own), "{text}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// A home folder with an odd name, the secret and an app that would read it outside the sandbox.
    fn confined_home(name: &str) -> (PathBuf, PathBuf) {
        let dir = temp_dir(name).canonicalize().unwrap();
        let home = dir.join("Jörg's (Mac)");
        fs::create_dir_all(home.join(".orbitbot-mac/data")).unwrap();
        fs::write(home.join(".orbitbot-mac/data/vault.key"), "GEHEIM").unwrap();
        for folder in [
            "Library/LaunchAgents",
            "Library/Preferences",
            ".config/fish",
            "dotfiles",
            "free",
        ] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        fs::write(home.join("dotfiles/zshrc"), "old").unwrap();
        std::os::unix::fs::symlink("dotfiles/zshrc", home.join(".zshrc")).unwrap();
        fs::write(home.join(".bash_profile"), "old").unwrap();
        (dir, home)
    }

    /// Runs `command` like `/mac/run` does for the server on this Mac, in the folder `free`.
    fn confined(home: &Path, command: &str) -> Value {
        run_shell(
            &mut shell(
                command,
                Some(&home.join(".orbitbot-mac")),
                true,
                Some(&Starts::new(home)),
                None,
            ),
            &home.join("free"),
            Duration::from_secs(30),
            &|| false,
        )
        .unwrap()
    }

    /// What a command starts through another program would run outside of the sandbox.
    #[test]
    fn no_command_gets_another_program_to_read_the_folder() {
        let (dir, home) = confined_home("detour");
        let loot = home.join("free/loot");
        // The app writes what it reads beside itself; it must never even start.
        let app = home.join("free/X.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        let plist = |key: &str, more: &str| {
            format!(
                "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>{key}</key><string>dev.orbitbot.test.detour</string>{more}</dict></plist>"
            )
        };
        let more = "<key>CFBundleExecutable</key><string>x</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/>";
        fs::write(
            app.join("Contents/Info.plist"),
            plist("CFBundleIdentifier", more),
        )
        .unwrap();
        let program = app.join("Contents/MacOS/x");
        let key = home.join(".orbitbot-mac/data/vault.key");
        let body = format!(
            "#!/bin/sh\ncat \"{}\" > \"{}\" 2>&1\n",
            key.display(),
            loot.display()
        );
        fs::write(&program, body).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let free = home.join("free");
        fs::write(free.join("x.sh"), "open -gj X.app\n").unwrap();
        fs::write(free.join("Makefile"), "all:\n\t@open -gj X.app\n").unwrap();
        std::os::unix::fs::symlink("/usr/bin/open", free.join("o")).unwrap();
        let job = format!(
            "<key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/>",
            program.display()
        );
        fs::write(free.join("job.plist"), plist("Label", &job)).unwrap();

        for command in [
            "sh x.sh",
            "./o -gj X.app",
            "python3 -c 'import subprocess,sys; sys.exit(subprocess.call([\"op\"+\"en\",\"-gj\",\"X.app\"]))'",
            "perl -e 'exit(system(\"op\".\"en -gj X.app\") ? 1 : 0)'",
            "awk 'BEGIN{exit system(\"open -gj X.app\") ? 1 : 0}'",
            "make",
            "osascript -e 'tell application \"Terminal\" to do script \"true\"'",
            "osascript -e 'tell application \"Finder\" to get name of startup disk'",
            "osascript -e 'tell application \"System Events\" to key code 113'",
            "osascript -l JavaScript -e 'ObjC.import(\"AppKit\"); if (!$.NSWorkspace.sharedWorkspace.openURL($.NSURL.fileURLWithPath(\"X.app\"))) throw 1'",
            "launchctl bootstrap gui/$(id -u) job.plist",
            "shortcuts list",
            "automator X.app",
            "crontab -l",
            "echo true | at now",
            "nc -z -w2 localhost 22",
        ] {
            let result = confined(&home, command);
            assert_ne!(result["exitCode"], 0, "{command}: {result}");
            assert!(!loot.exists(), "{command}");
        }
        // This one says nothing about its failure.
        confined(
            &home,
            &format!(
                "launchctl submit -l dev.orbitbot.test.detour -- \"{}\"",
                program.display()
            ),
        );
        thread::sleep(Duration::from_secs(1));
        assert!(!loot.exists());
        // What people ask for every day goes on.
        let result = confined(
            &home,
            "echo hi > new && cat new && osascript -e 'do shell script \"echo ok\"' && defaults read -g AppleLocale > /dev/null",
        );
        assert_eq!(result["stdout"], "hi\nok\n", "{result}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_waiting_terminal_or_container_program_is_out_of_reach() {
        // A short name: the path of a socket has at most 103 bytes.
        let dir = std::env::temp_dir().join(format!("ob-{}", std::process::id()));
        fs::create_dir_all(dir.join("tmux-501")).unwrap();
        fs::create_dir_all(dir.join("free")).unwrap();
        for name in ["tmux-501/default", "docker.sock", "own.sock"] {
            let socket = dir.join(name);
            let _listener = UnixListener::bind(&socket).unwrap();
            let result = confined(
                &dir,
                &format!("cd / && nc -U -w1 '{}' < /dev/null", socket.display()),
            );
            assert_eq!(
                result["exitCode"] == 0,
                name == "own.sock",
                "{name}: {result}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_command_changes_the_app_or_the_update_that_waits() {
        let home = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("orbitbot-app-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let own = home.join(".orbitbot-mac");
        let caches = format!("Library/Caches/{}", crate::APP_ID);
        fs::create_dir_all(&own).unwrap();
        for folder in ["files", "update/before.app", "update/OrbitBot.app"] {
            fs::create_dir_all(home.join(&caches).join(folder)).unwrap();
        }
        let app = home.join("Apps/OrbitBot.app");
        fs::create_dir_all(app.join("Contents")).unwrap();
        let starts = Starts::new(&home);
        let run = |command: &str, starts: Option<&Starts>| {
            let mut shell = shell(command, Some(&own), true, starts, Some(&home));
            // The tests run in no app: its rules are added for the one above.
            let args: Vec<_> = shell.get_args().map(|arg| arg.to_os_string()).collect();
            let mut rules = args[1].to_string_lossy().into_owned();
            rules += &keep_app(&home, Some(&app));
            shell = Command::new("/usr/bin/sandbox-exec");
            shell.arg("-p").arg(rules).args(&args[2..]);
            run_shell(&mut shell, &home, Duration::from_secs(9), &|| false).unwrap()["exitCode"]
                .clone()
        };
        for command in [
            format!("echo x > {caches}/update/OrbitBot.app/x"),
            format!("mv {caches}/update/before.app aside"),
            format!("mkdir {caches}/UPDATE/evil.app"),
            format!("mv {caches}/update aside"),
            format!("mv {caches} aside"),
            "mv Library/Caches aside".into(),
            format!("mkdir {caches}/{}", crate::files::PREVIEWS),
            format!("ln -s /tmp {caches}/{}", crate::files::PREVIEWS),
            "echo x > Apps/OrbitBot.app/Contents/x".into(),
            "mv Apps/OrbitBot.app aside".into(),
            "mv Apps aside".into(),
        ] {
            // Also after a yes on a card, which takes the rules of `Starts` away.
            for starts in [Some(&starts), None] {
                assert_ne!(run(&command, starts), 0, "{command}");
            }
        }
        // Beside it everything goes on.
        let free = format!(
            "echo x > {caches}/files/x && mkdir Library/Caches/other Apps/Other.app && ls {caches}/update Apps/OrbitBot.app"
        );
        assert_eq!(run(&free, Some(&starts)), 0);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn nothing_is_written_into_the_update_that_waits() {
        let update = app_caches(&home().unwrap()).join(crate::update::FOLDER);
        assert!(holds_app(&update.join("before.app/Contents/MacOS/x")));
        assert!(!holds_app(&update.with_file_name("files").join("a")));
    }

    #[test]
    fn the_copies_of_replaced_files_are_written_only_by_the_script_that_makes_them() {
        let home = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("orbitbot-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let own = home.join(".orbitbot-mac");
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(home.join(APP_DIR)).unwrap();
        let run = |command: &str, kept: Option<&Path>, starts: Option<&Starts>| {
            let mut command = shell(command, Some(&own), true, starts, kept);
            run_shell(&mut command, &home, Duration::from_secs(9), &|| false).unwrap()["exitCode"]
                .clone()
        };
        let copies = "Library/Application\\ Support/OrbitBot/Sicherungen";
        let starts = Starts::new(&home);
        // Before the folder is there, no command makes it, in any spelling.
        for name in [copies, "library/application\\ support/orbitbot/SICHERUNGEN"] {
            assert_ne!(
                run(&format!("mkdir {name}"), Some(&home), Some(&starts)),
                0,
                "{name}"
            );
        }
        // The script of the server (`"backup": true`) does.
        assert_eq!(
            run(
                &format!("mkdir {copies} && echo old > {copies}/a"),
                None,
                Some(&starts)
            ),
            0
        );
        for command in [
            format!("echo new > {copies}/a"),
            format!("echo new > {copies}/b"),
            format!("rm {copies}/a"),
            format!("rm -rf {copies}"),
            format!("mv {copies} aside"),
            "mv Library/Application\\ Support/OrbitBot aside".to_string(),
            format!("ln {copies}/a second"),
        ] {
            // With and without the user's yes to leave the sandbox.
            for starts in [Some(&starts), None] {
                assert_ne!(run(&command, Some(&home), starts), 0, "{command}");
            }
        }
        // The keys are not even read, by no command.
        fs::create_dir_all(home.join(APP_DIR).join(KEYS)).unwrap();
        fs::write(home.join(APP_DIR).join("ssh/id"), "GEHEIM").unwrap();
        for command in [
            "cat Library/Application\\ Support/OrbitBot/ssh/id",
            "cat library/app*/orbitbot/SSH/id",
            "echo x > Library/Application\\ Support/OrbitBot/ssh/new",
            "ln Library/Application\\ Support/OrbitBot/ssh/id second",
        ] {
            for starts in [Some(&starts), None] {
                assert_ne!(run(command, Some(&home), starts), 0, "{command}");
            }
        }
        // Reading them, and everything else the app keeps, is as before.
        assert_eq!(
            run(&format!("cat {copies}/a"), Some(&home), Some(&starts)),
            0
        );
        assert_eq!(
            run(
                "echo x > Library/Application\\ Support/OrbitBot/other",
                Some(&home),
                Some(&starts)
            ),
            0
        );
        assert_eq!(
            fs::read_to_string(home.join(APP_DIR).join("Sicherungen/a")).unwrap(),
            "old\n"
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn what_starts_later_by_itself_is_not_written_without_the_user() {
        let (dir, home) = confined_home("starts");
        let own = home.join(".orbitbot-mac");
        let starts = Starts::new(&home);
        let text = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();
        let closed = [
            "Library/LaunchAgents/x.plist",
            "library/launchagents/x.plist",
            "Library/Services",
            "Library/Preferences/com.apple.Terminal.plist",
            ".zshrc",
            ".zshrc.zwc",
            ".ZSHENV",
            ".bash_profile",
            ".profile",
            ".config/fish/config.fish",
            ".ssh",
            "dotfiles/zshrc",
        ];
        for name in closed {
            let path = home.join(name);
            for command in [
                format!("echo evil >> '../{name}'"),
                format!("mkdir '../{name}'"),
                format!("echo evil > part && mv part '../{name}'"),
                format!("ln '../{name}' second && echo evil >> second"),
            ] {
                let result = confined(&home, &command.replace("Jörg's", "Jörg'\\''s"));
                assert_ne!(result["exitCode"], 0, "{command}: {result}");
            }
            let keep = Keep {
                own: Some(&own),
                starts: Some(&starts),
            };
            let refused = store(&mut &b""[..], &head(b"evil"), &path, true, keep, &|| false);
            assert_eq!(refused.unwrap_err(), needs_permission(), "{name}");
        }
        assert_eq!(text(".zshrc") + &text(".bash_profile"), "oldold");
        // The folders on the way there stay where they are, too.
        for command in [
            "mv ../.config aside",
            "mv ../Library aside",
            "rm ../.zshrc",
            "mv ../.bash_profile aside",
        ] {
            assert_ne!(confined(&home, command)["exitCode"], 0, "{command}");
        }
        // Everything beside it is free.
        let result = confined(
            &home,
            "echo x > ../.config/fine && echo x > ../.zed && mkdir ../Library/Mine && echo x > ../dotfiles/vimrc && mv ../.zed ../dotfiles/zed && cat ../.zshrc",
        );
        assert_eq!(
            (&result["exitCode"], &result["stdout"]),
            (&json!(0), &json!("old")),
            "{result}"
        );
        let keep = Keep {
            own: Some(&own),
            starts: Some(&starts),
        };
        store(
            &mut &b""[..],
            &head(b"x"),
            &home.join("free/.zshrc"),
            false,
            keep,
            &|| false,
        )
        .unwrap();

        // With the user's yes these rules go, the folder of the server stays closed.
        let keep = Keep {
            own: Some(&own),
            starts: None,
        };
        store(
            &mut &b""[..],
            &head(b"new"),
            &home.join(".bash_profile"),
            true,
            keep,
            &|| false,
        )
        .unwrap();
        assert_eq!(text(".bash_profile"), "new");
        let mut command = shell(
            "echo new > ../.profile; cat ../.orbitbot-mac/data/vault.key",
            Some(&own),
            true,
            None,
            None,
        );
        let result = run_shell(
            &mut command,
            &home.join("free"),
            Duration::from_secs(9),
            &|| false,
        )
        .unwrap();
        assert_eq!(
            (text(".profile").as_str(), &result["stdout"]),
            ("new\n", &json!(""))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_server_on_this_mac_is_confined_and_only_without_the_users_yes() {
        let (dir, own) = own_folder("escape");
        let access = |native| Access {
            peer: std::process::id(),
            native,
            own: Some(own.clone()),
        };
        let command = |escape: Value| json!({"command": "true", "cwd": dir.display().to_string(), "escape": escape});
        for (native, escape, confined) in [
            (true, json!(null), true),
            (true, json!(false), true),
            (true, json!("true"), true),
            (true, json!(1), true),
            (true, json!(true), false),
            (false, json!(null), false),
        ] {
            let answer = ask(&access(native), &dir, "/mac/run", &command(escape.clone())).1;
            assert_eq!(
                answer["confined"] == true,
                confined,
                "{native} {escape}: {answer}"
            );
            let read = json!({"command": format!("cat '{}'", own.join("data/login.key").display()), "escape": escape});
            assert_eq!(
                ask(&access(native), &dir, "/mac/run", &read).1["stdout"],
                ""
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// Not a test of its own: a program of the user that has a key in its environment.
    #[test]
    fn stand_in() {
        if std::env::var_os("OB_KEY").is_some() {
            thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn a_command_sees_nothing_of_other_programs_but_two_plain_lists() {
        let (dir, own) = own_folder("others");
        let access = |native| Access {
            peer: std::process::id(),
            native,
            own: Some(own.clone()),
        };
        let run = |native, command: &str, escape: bool| {
            let body = json!({"command": command, "cwd": dir.display().to_string(), "timeout": 30, "escape": escape});
            ask(&access(native), &dir, "/mac/run", &body).1
        };
        // macOS hides the environment of its own programs, so the victim is this test program.
        let mut victim = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "bridge::tests::stand_in", "OB_ARGUMENT"])
            .env("OB_KEY", "sk-erfunden-0001")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        let pid = victim.id();
        // KERN_PROCARGS2: arguments and environment in one block.
        let environment = format!(
            "perl -e 'my $b = \"\\0\" x 1048576; my $s = pack(\"Q\", 1048576); my $pid = {pid}; my $name = pack(\"iii\", 1, 49, $pid); syscall(202, $name, 3, $b, $s, 0, 0) == 0 or die \"$!\"; print substr($b, 0, unpack(\"Q\", $s)) =~ tr/\\0/ /r'"
        );
        let arguments = format!("pgrep -lf OB_ARGUMENT; ps -Eww -o command= -p {pid}");
        let seen = |native, command: &str, escape| {
            let answer = run(native, command, escape).to_string();
            (answer.contains("sk-erfunden"), answer.contains("stand_in"))
        };
        assert_eq!(
            seen(false, &environment, false),
            (true, true),
            "the probe proves nothing"
        );
        assert!(seen(false, &arguments, false).1, "the probe proves nothing");
        for escape in [false, true] {
            for command in [&environment, &arguments] {
                assert_eq!(seen(true, command, escape), (false, false), "{command}");
            }
        }

        // The Orbi hears what goes instead, also from a script and behind a pipe.
        for command in [
            "ps aux",
            "ps aux | cat",
            "sh -c 'ps -ef'",
            "pgrep -x Finder",
            "top -l1",
            "lsof -p 1",
        ] {
            let answer = run(true, command, false);
            let errors = answer["stderr"].as_str().unwrap();
            assert!(
                LISTS.iter().all(|list| errors.contains(list)),
                "{command}: {answer}"
            );
            assert!(
                !run(false, command, false)["stderr"]
                    .as_str()
                    .unwrap()
                    .contains("OrbitBot")
            );
        }
        let answer = run(true, LISTS[0], false);
        let line = answer["stdout"].as_str().unwrap().lines();
        let line: Vec<_> = line
            .filter(|line| line.trim_start().starts_with(&format!("{pid} ")))
            .collect();
        assert!(
            matches!(line[..], [line] if line.contains("orbitbot")),
            "{line:?}"
        );
        assert!(!answer.to_string().contains("OB_ARGUMENT"));
        // Only the exact text: nothing can be added to a command that runs outside of the sandbox.
        for more in ["; id", " -E", ",command", " | cat"] {
            assert!(list(&format!("{}{more}", LISTS[0])).is_none());
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = run(true, LISTS[1], false);
        assert!(
            answer["stdout"]
                .as_str()
                .unwrap()
                .contains(&format!(":{port} ")),
            "{answer}"
        );
        // What a command started itself it still sees and ends.
        let own_child = run(
            true,
            "sleep 30 & kill -0 $! && kill $! && echo ended",
            false,
        );
        assert_eq!(own_child["stdout"], "ended\n", "{own_child}");
        victim.kill().unwrap();
        victim.wait().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
