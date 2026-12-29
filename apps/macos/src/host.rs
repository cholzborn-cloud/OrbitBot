//! OrbitBot straight on this Mac, without a virtual machine: the app starts the bundled server as
//! its child, watches it (`connection.rs`) and ends it. No launch agent, because the bridge, the
//! cards and the Mac permissions need the running app anyway.
//!
//! Everything lives in `~/.orbitbot-mac`. Not in Application Support: Unix sockets allow only 104
//! bytes for their path, and an Orbi must be able to name its own files.
//!
//! | Path | Holds |
//! | --- | --- |
//! | `data/` | the server's `DATA_DIR` and working folder |
//! | `programs/`, `t/` | programs the server downloads, short temporary folders of the Orbis |
//! | `backup/<version>_<day>_<time>.sqlite` | the database as that version left it, made before another version starts |
//! | `server.json` | the version that ran last and its process, so no second server ever opens the database |
//! | `server.log` | what the server prints |
//!
//! Every process of this user can read the environment of the server, so nothing secret goes in there.

use crate::connection::{CANCELLED, app_dir, save_json};
use crate::lang::{self, t};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::{CStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::net::TcpListener;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Stands where other connections have their SSH target.
pub const TARGET: &str = "this-mac";
const FOLDER: &str = ".orbitbot-mac";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Claude Code, Codex, one older version of each and the user's data.
const FREE_SPACE: u64 = 3_000_000_000;
/// Where the search for a free port starts; the one that was free is kept in the settings.
pub const FIRST_PORT: u16 = 7430;
/// The server itself waits up to 80 seconds for the work it is ending.
const STOP_LIMIT: Duration = Duration::from_secs(90);
/// Its data is about to be deleted.
pub const SHORT_STOP: Duration = Duration::from_secs(10);
/// The app quits without waiting for an Orbi that still works: that server goes on ending by itself, and
/// the next start waits for it and says so.
pub const QUIT_STOP: Duration = Duration::from_secs(1);
/// Older copies of the database are deleted.
const KEEP_BACKUPS: usize = 3;
const MAX_LOG: u64 = 5 * 1024 * 1024;

pub(crate) const SIGTERM: i32 = 15;
pub(crate) const SIGKILL: i32 = 9;

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn fcntl(descriptor: i32, command: i32, ...) -> i32;
    fn getuid() -> u32;
    fn proc_listpids(kind: u32, value: u32, buffer: *mut std::ffi::c_void, bytes: i32) -> i32;
    fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
    fn setrlimit(resource: i32, limit: *const Limit) -> i32;
}

/// `struct rlimit` of macOS.
#[repr(C)]
struct Limit {
    now: u64,
    most: u64,
}

/// The one true path of an open file or folder: no links, no `/System/Volumes/Data`, the spelling
/// that is on the disk.
pub fn true_path(file: &File) -> std::io::Result<PathBuf> {
    const F_GETPATH: i32 = 50;
    let mut buffer = [0u8; 1024];
    // SAFETY: the descriptor is open for the whole call, and macOS writes at most MAXPATHLEN
    // (1024) bytes including the closing zero.
    if unsafe { fcntl(file.as_raw_fd(), F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    let path = CStr::from_bytes_until_nul(&buffer).map_err(std::io::Error::other)?;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes())))
}

/// `server.json`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", default)]
struct Last {
    version: String,
    pid: u32,
    /// `birth` of that process: a process number alone may belong to somebody else by now.
    birth: String,
}

/// Start time of a running process, `None` once it has ended. Not its name: that changes when a
/// program hands over to another one.
pub(crate) fn birth(pid: u32) -> Option<String> {
    let output = Command::new("/bin/ps")
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .args(["-o", "stat=,lstart=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (state, rest) = text.trim().split_once(' ')?;
    // A zombie has ended; only its parent has not looked yet.
    (!state.starts_with('Z')).then(|| rest.trim().to_string())
}

pub(crate) fn signal(pid: u32, signal: i32) {
    if let Ok(pid) = i32::try_from(pid)
        && pid > 0
    {
        // SAFETY: a plain system call; the callers checked that the number is their process.
        unsafe { kill(pid, signal) };
    }
}

fn link_error() -> String {
    t(
        "Der Ordner .orbitbot-mac darf keine Verknüpfung sein.",
        "The folder .orbitbot-mac cannot be a symbolic link.",
    )
    .into()
}

fn folder_error(error: impl std::fmt::Display) -> String {
    let what = t(
        "Der Ordner für OrbitBot lässt sich nicht anlegen",
        "The folder for OrbitBot cannot be created",
    );
    format!("{what} ({error}).")
}

/// A folder only this user opens. Never a link: it could lead anywhere.
fn private_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => return Err(link_error()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DirBuilder::new()
                .mode(0o700)
                .create(path)
                .map_err(folder_error)?;
        }
        Err(error) => return Err(folder_error(error)),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(folder_error)
}

/// Whether the app runs from a place that goes away: the disk image, or the read-only copy macOS makes
/// of an app that was opened right after its download (App Translocation). The server outlives a
/// window there, but not the ejected image or the next start.
fn passing(program: &Path) -> bool {
    /// `struct statvfs` of macOS.
    #[repr(C)]
    struct Volume {
        sizes: [u64; 2],
        counts: [u32; 6],
        id: u64,
        flags: u64,
        longest_name: u64,
    }
    const ST_RDONLY: u64 = 1;
    unsafe extern "C" {
        fn statvfs(path: *const std::ffi::c_char, out: *mut Volume) -> i32;
    }
    if program
        .iter()
        .any(|part| part.eq_ignore_ascii_case("AppTranslocation"))
    {
        return true;
    }
    let Ok(path) = std::ffi::CString::new(program.as_os_str().as_bytes()) else {
        return false;
    };
    let mut volume = std::mem::MaybeUninit::<Volume>::zeroed();
    // SAFETY: a valid string and a buffer of the size macOS fills; zeroed is a valid `Volume`.
    let (status, volume) = unsafe {
        (
            statvfs(path.as_ptr(), volume.as_mut_ptr()),
            volume.assume_init(),
        )
    };
    status == 0 && volume.flags & ST_RDONLY != 0
}

/// The processes of the Orbis, by what their sandbox allows: they write in a folder of an Orbi but
/// not beside `root`. A program without a sandbox may do both, one of another app neither. The
/// server ends them itself; this is for one that was killed.
fn orbis(root: &Path) -> Vec<u32> {
    /// `sandbox_check` with a path, without a line in the system log.
    const PATH_QUIETLY: i32 = 1 | 0x4000_0000;
    const PROC_UID_ONLY: u32 = 4;
    type Check = unsafe extern "C" fn(i32, *const std::ffi::c_char, i32, ...) -> i32;
    unsafe extern "C" {
        fn dlsym(
            library: *mut std::ffi::c_void,
            name: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    const RTLD_DEFAULT: *mut std::ffi::c_void = std::ptr::without_provenance_mut(usize::MAX - 1);
    // In every macOS but in no documentation: looked up here, a macOS without it still starts the app.
    // SAFETY: a constant name; the answer is null or a function of the C library.
    let found = unsafe { dlsym(RTLD_DEFAULT, c"sandbox_check".as_ptr()) };
    if found.is_null() {
        return Vec::new();
    }
    // SAFETY: the signature WebKit and Chromium declare for it.
    let sandbox_check = unsafe { std::mem::transmute::<*mut std::ffi::c_void, Check>(found) };
    let text = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).ok();
    let inner = |folder: PathBuf| {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        entries
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
    };
    // `bots/<id>`, `t/<id>` and what is in them: an Orbi may not write everywhere there. Only paths that
    // exist: macOS says no to any other.
    let folders: Vec<_> = [root.join("data/bots"), root.join("t")]
        .into_iter()
        .flat_map(inner)
        .flat_map(|orbi| inner(orbi.clone()).chain([orbi]))
        .filter_map(|path| text(&path))
        .collect();
    let Some(beside) = root.parent().and_then(text) else {
        return Vec::new();
    };
    let may_write = |pid: i32, path: &CStr| {
        // SAFETY: valid strings for the whole call; for a path it reads one more argument.
        unsafe {
            sandbox_check(
                pid,
                c"file-write-data".as_ptr(),
                PATH_QUIETLY,
                path.as_ptr(),
            ) == 0
        }
    };
    let mut pids = vec![0i32; 16384];
    let room = i32::try_from(std::mem::size_of_val(&pids[..])).unwrap_or(0);
    // SAFETY: the buffer is as large as `room` says.
    let filled = unsafe { proc_listpids(PROC_UID_ONLY, getuid(), pids.as_mut_ptr().cast(), room) };
    pids.truncate(usize::try_from(filled).unwrap_or(0) / size_of::<i32>());
    pids.into_iter()
        .filter(|&pid| pid > 1)
        // In this order: a program that just ended may do nothing, and must not look like one that could
        // write in the folder and nowhere else.
        .filter(|&pid| !may_write(pid, &beside))
        .filter(|&pid| folders.iter().any(|folder| may_write(pid, folder)))
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|&pid| pid != std::process::id())
        .collect()
}

fn fits(arm: bool, free: u64) -> Result<(), String> {
    if !arm {
        return Err(t(
            "Dafür brauchst du einen Mac mit Apple-Chip.",
            "This needs a Mac with Apple silicon.",
        )
        .into());
    }
    if free < FREE_SPACE {
        return Err(t(
            "Dafür müssen auf deinem Mac 3 GB frei sein.",
            "This needs 3 GB of free storage on your Mac.",
        )
        .into());
    }
    Ok(())
}

/// The text a small macOS tool prints.
fn answer(program: &str, args: &[&str], path: Option<&Path>) -> Option<String> {
    let output = Command::new(program).args(args).args(path).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub(crate) fn free_space(path: &Path) -> Option<u64> {
    let table = answer("/bin/df", &["-Pk"], Some(path))?;
    let blocks: u64 = table
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(blocks.saturating_mul(1024))
}

/// `wish` if nothing listens there, else another free port of this Mac.
fn free_port(wish: Option<u16>) -> Result<u16, String> {
    let free = |port: u16| TcpListener::bind(("127.0.0.1", port)).ok();
    wish.into_iter()
        .chain(FIRST_PORT..FIRST_PORT + 100)
        .chain([0])
        .find_map(free)
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| address.port())
        .ok_or_else(|| {
            t(
                "Auf deinem Mac ist kein Anschluss für OrbitBot frei.",
                "No port is free for OrbitBot on your Mac.",
            )
            .into()
        })
}

/// The Mac's time zone, for example "Europe/Berlin".
pub fn time_zone() -> Option<String> {
    let link = fs::read_link("/etc/localtime").ok()?;
    let (_, zone) = link.to_str()?.split_once("zoneinfo/")?;
    Some(zone.to_string())
}

/// The running app is no longer where it was started; its other parts are out of reach.
fn moved_text() -> &'static str {
    t(
        "OrbitBot wurde verschoben. Öffne es neu.",
        "OrbitBot was moved. Open it again.",
    )
}

/// Why a part of the app cannot be found: `missing`, unless the whole app went.
pub fn or_moved(missing: &str) -> String {
    let there = std::env::current_exe().map_or(true, |exe| exe.exists());
    if there { missing } else { moved_text() }.into()
}

/// The folder in the app has all parts of the server.
fn whole(program: &Path) -> bool {
    ["orbitbotd", "botctl", "share/prompts/CORE.md"]
        .iter()
        .all(|part| program.join(part).exists())
}

/// Where the server of this Mac lives and how it is started.
pub struct Host {
    root: PathBuf,
    /// The folder with `orbitbotd`, `botctl` beside it (the server looks there) and `share/prompts`
    /// (`build-server.sh`).
    program: PathBuf,
    /// The server was there when the app started: if it is missing later, the app was moved.
    brought: bool,
    /// The folder of the bridge's socket.
    bridge: PathBuf,
    /// `COMPUTER` of the server.
    computer: &'static str,
    stop_limit: Duration,
    /// One start or removal at a time.
    gate: Mutex<()>,
    /// Every server this app started holds a copy until its process is gone.
    running: Arc<()>,
}

impl Host {
    /// The server in this app's bundle and the user's own folder.
    pub fn bundled() -> Result<Self, String> {
        let home = std::env::var_os("HOME").ok_or("HOME is not available")?;
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let contents = exe
            .parent()
            .and_then(Path::parent)
            .ok_or("The app bundle is incomplete")?;
        Ok(Self::new(
            PathBuf::from(home).join(FOLDER),
            contents.join("Resources/resources/server"),
            app_dir()?,
            "mac",
        ))
    }

    /// Tests put their own folders here.
    pub fn new(root: PathBuf, program: PathBuf, bridge: PathBuf, computer: &'static str) -> Self {
        Self {
            root,
            brought: whole(&program),
            program,
            bridge,
            computer,
            stop_limit: STOP_LIMIT,
            gate: Mutex::default(),
            running: Arc::default(),
        }
    }

    /// Everything of this server (`bridge.rs` keeps the Orbis out of it).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `orbitbotd` in the app. Only `build-dmg.sh` puts it there, a plain `cargo tauri build` does not.
    pub fn bundled_server(&self) -> Result<PathBuf, String> {
        if whole(&self.program) {
            return Ok(self.program.join("orbitbotd"));
        }
        Err(if self.brought {
            moved_text().into()
        } else {
            t(
                "Ein Teil von OrbitBot fehlt in dieser App. Lade die App neu herunter.",
                "Part of OrbitBot is missing in this app. Download the app again.",
            )
            .into()
        })
    }

    /// `bundled_server`, if it can stay where it is.
    fn settled_server(&self) -> Result<PathBuf, String> {
        let program = self.bundled_server()?;
        if passing(&self.program) {
            return Err(t(
                "Zieh OrbitBot zuerst in den Ordner „Programme“ und öffne es dort.",
                "First drag OrbitBot into the “Applications” folder and open it there.",
            )
            .into());
        }
        Ok(program)
    }

    fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    /// The login key of the server (ADR 35). The app is on the same Mac, so it just reads it.
    pub fn login(&self) -> Option<String> {
        let key = fs::read_to_string(self.data().join("login.key")).ok()?;
        Some(key.trim().to_string())
    }

    /// The setup: checks this Mac and makes the folders. The connect that follows starts the server.
    pub fn setup(&self, report: &dyn Fn(Value)) -> Result<(), String> {
        self.settled_server()?;
        report(json!({
            "phase": "connect",
            "text": t("Dein Mac wird geprüft.", "Checking your Mac.")
        }));
        // An installation that is there needs no room for a new one.
        if !self.data().join("orbitbot.sqlite").is_file() {
            let arm = answer("/usr/sbin/sysctl", &["-n", "hw.optional.arm64"], None);
            let home = self.root.parent().unwrap_or(&self.root);
            let free = free_space(home).ok_or_else(|| {
                t(
                    "Der freie Speicher ist nicht lesbar.",
                    "The free storage cannot be read.",
                )
                .to_string()
            })?;
            fits(arm.as_deref() == Some("1"), free)?;
        }
        report(json!({
            "phase": "install", "step": 1, "total": 3,
            "text": t("OrbitBot wird eingerichtet.", "Setting up OrbitBot.")
        }));
        self.prepare()?;
        report(json!({
            "phase": "install", "step": 3, "total": 3,
            "text": t("OrbitBot wird gestartet.", "Starting OrbitBot.")
        }));
        Ok(())
    }

    fn prepare(&self) -> Result<(), String> {
        private_dir(&self.root)?;
        for name in ["data", "programs", "t", "backup"] {
            private_dir(&self.root.join(name))?;
        }
        Ok(())
    }

    /// Everything the server gets from the app. Without `HOME`: this server keeps to its own
    /// folder and must not find the programs and logins of the user.
    fn environment(&self, port: u16) -> Vec<(&'static str, OsString)> {
        let language = if lang::english() {
            "en_US.UTF-8"
        } else {
            "de_DE.UTF-8"
        };
        let mut list = vec![
            ("COMPUTER", self.computer.into()),
            ("HOST", "127.0.0.1".into()),
            ("PORT", port.to_string().into()),
            ("DATA_DIR", self.data().into()),
            ("PROMPTS_DIR", self.program.join("share/prompts").into()),
            ("ORBITBOT_PROGRAMS_DIR", self.root.join("programs").into()),
            ("ORBITBOT_TMP_ROOT", self.root.join("t").into()),
            ("MAC_SOCKET_DIR", self.bridge.clone().into()),
            ("ORBITBOT_EXIT_WITH_STDIN", "1".into()),
            ("LANG", language.into()),
            ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin".into()),
        ];
        list.extend(time_zone().map(|zone| ("TZ", zone.into())));
        list
    }

    fn last(&self) -> Last {
        fs::read_to_string(self.root.join("server.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save_last(&self, last: &Last) -> Result<(), String> {
        save_json(&self.root.join("server.json"), last).map_err(folder_error)
    }

    /// Starts the server on the port `wish`, or on another one if that is taken. A server of an earlier
    /// start, of this app or of one that crashed, ends first: two of them must never use one
    /// database, and it holds its port until then. `waits` is called when that takes a moment.
    pub fn start(
        &self,
        wish: Option<u16>,
        cancelled: &dyn Fn() -> bool,
        waits: &dyn Fn(),
    ) -> Result<Server, String> {
        let program = self.settled_server()?;
        let _gate = self.gate.lock().map_err(|error| error.to_string())?;
        // It may have waited for `remove`: then the folder must not come back.
        if cancelled() {
            return Err(CANCELLED.into());
        }
        self.prepare()?;
        self.end_last(self.stop_limit, cancelled, waits)?;
        if cancelled() {
            return Err(CANCELLED.into());
        }
        let port = free_port(wish)?;
        let mut last = self.last();
        if last.version != VERSION {
            self.keep_database(&last.version)?;
            // Before the new version touches the database: if its first start fails, the next try
            // must not replace the good copy.
            last = Last {
                version: VERSION.into(),
                ..Last::default()
            };
            self.save_last(&last)?;
        }
        let server = self.spawn(&program, port)?;
        last.pid = server.id();
        last.birth = birth(last.pid).unwrap_or_default();
        self.save_last(&last)?;
        Ok(server)
    }

    fn spawn(&self, program: &Path, port: u16) -> Result<Server, String> {
        let log = self.root.join("server.log");
        if fs::metadata(&log).is_ok_and(|meta| meta.len() > MAX_LOG) {
            let _ = fs::rename(&log, self.root.join("server.log.1"));
        }
        let output = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&log)
            .map_err(folder_error)?;
        let log_from = output.metadata().map_or(0, |meta| meta.len());
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(self.environment(port))
            // A `.env` in a foreign folder must not change the server.
            .current_dir(self.data())
            .stdin(Stdio::piped())
            .stdout(output.try_clone().map_err(folder_error)?)
            .stderr(output)
            // Ctrl-C in a terminal that started the app is for the app, which then ends the server.
            .process_group(0);
        // SAFETY: only system calls that are safe between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // Apps get 256 open files from macOS, too few for a server with several Orbis.
                const RLIMIT_NOFILE: i32 = 8;
                let mut limit = Limit { now: 0, most: 0 };
                if getrlimit(RLIMIT_NOFILE, &raw mut limit) == 0 && limit.now < 8192 {
                    limit.now = limit.most.min(8192);
                    setrlimit(RLIMIT_NOFILE, &raw const limit);
                }
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|error| {
            let what = t(
                "OrbitBot lässt sich nicht starten",
                "OrbitBot cannot be started",
            );
            format!("{what} ({error}).")
        })?;
        Ok(Server {
            stdin: child.stdin.take(),
            child: Some(child),
            port,
            log,
            log_from,
            stop_limit: self.stop_limit,
            running: self.running.clone(),
        })
    }

    /// Ends the server named in `server.json` if it still runs, and waits for it.
    fn end_last(
        &self,
        limit: Duration,
        cancelled: &dyn Fn() -> bool,
        waits: &dyn Fn(),
    ) -> Result<(), String> {
        let last = self.last();
        let runs = || !last.birth.is_empty() && birth(last.pid).as_ref() == Some(&last.birth);
        if last.pid == 0 || !runs() {
            return Ok(());
        }
        signal(last.pid, SIGTERM);
        let started = Instant::now();
        let mut deadline = started + limit;
        let mut killed = false;
        while runs() {
            if started.elapsed() >= Duration::from_secs(1) {
                waits();
            }
            if cancelled() {
                return Err(CANCELLED.into());
            }
            if Instant::now() >= deadline {
                if killed {
                    return Err(t(
                        "Ein früherer Start von OrbitBot läuft noch. Starte deinen Mac neu.",
                        "An earlier start of OrbitBot is still running. Restart your Mac.",
                    )
                    .into());
                }
                signal(last.pid, SIGKILL);
                killed = true;
                deadline = Instant::now() + Duration::from_secs(5);
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Copies the database that `version` left behind. SQLite does it itself, so changes that are
    /// still in the write-ahead log of a server that crashed come along.
    fn keep_database(&self, version: &str) -> Result<(), String> {
        let database = self.data().join("orbitbot.sqlite");
        if !database.exists() {
            return Ok(());
        }
        let plain = !version.is_empty()
            && version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-');
        let folder = self.root.join("backup");
        // The time keeps an older copy of the same version: after a way back that version runs again.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let time = crate::bridge::local_time(i64::try_from(now).unwrap_or_default())
            .replace(' ', "_")
            .replace(':', "-");
        let name = format!("{}_{time}", if plain { version } else { "unknown" });
        let name = (1..)
            .map(|copy| match copy {
                1 => name.clone(),
                copy => format!("{name}-{copy}"),
            })
            .find(|name| !folder.join(format!("{name}.sqlite")).exists())
            .unwrap_or(name.clone());
        let part = folder.join(format!("{name}.part"));
        let failed = |detail: String| {
            let what = t(
                "Vor dem Update ließ sich keine Sicherung anlegen. Prüfe, ob auf deinem Mac genug Speicher frei ist",
                "No backup could be made before the update. Check that your Mac has enough free storage",
            );
            format!("{what} ({detail}).")
        };
        let _ = fs::remove_file(&part);
        let output = Command::new("/usr/bin/sqlite3")
            // No `~/.sqliterc`.
            .env_clear()
            .env("HOME", "/var/empty")
            .current_dir(&folder)
            .args(["-batch", "-bail"])
            .arg(&database)
            .arg(format!(".backup '{name}.part'"))
            .stdin(Stdio::null())
            .output()
            .map_err(|error| failed(error.to_string()))?;
        if !output.status.success() || !part.is_file() {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let _ = fs::remove_file(&part);
            return Err(failed(detail));
        }
        fs::set_permissions(&part, fs::Permissions::from_mode(0o600))
            .and_then(|()| File::open(&part)?.sync_all())
            .and_then(|()| fs::rename(&part, folder.join(format!("{name}.sqlite"))))
            .map_err(|error| failed(error.to_string()))?;
        drop_old_backups(&folder);
        Ok(())
    }

    /// Waits until the servers this app ended are gone, also one whose start was just cancelled
    /// and which its thread still has to drop. Whatever still works after `limit` was told
    /// to end and finishes by itself; the next start waits for it.
    pub fn settle(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let idle = || {
            let gate = self.gate.try_lock();
            gate.is_ok_and(|_gate| Arc::strong_count(&self.running) == 1)
        };
        while !idle() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ends what the Orbis left running: a server that had to be killed did not do it, and they would
    /// go on writing into the folder that is about to go.
    fn end_orbis(&self) {
        let root = File::open(&self.root).and_then(|dir| true_path(&dir));
        let Ok(root) = root else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // Again and again: a program may start another one while this looks.
            let left = orbis(&root);
            for pid in &left {
                signal(*pid, SIGKILL);
            }
            if left.is_empty() || Instant::now() >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Ends the server and deletes everything it stored. The caller asked the user.
    pub fn remove(&self) -> Result<(), String> {
        let _gate = self.gate.lock().map_err(|error| error.to_string())?;
        match fs::symlink_metadata(&self.root) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
            Ok(meta) if meta.is_symlink() => return Err(link_error()),
            Ok(_) => {}
        }
        self.end_last(SHORT_STOP, &|| false, &|| ())?;
        self.end_orbis();
        // Neither call follows a link inside.
        fs::remove_dir_all(&self.root)
            .or_else(|_| {
                // Folders without the right to write, like the module cache of Go.
                let _ = Command::new("/bin/chmod")
                    .args(["-R", "-P", "u+rwX"])
                    .arg(&self.root)
                    .stderr(Stdio::null())
                    .status();
                fs::remove_dir_all(&self.root)
            })
            .map_err(|error| {
                let what = t(
                    "Der Ordner .orbitbot-mac ließ sich nicht löschen",
                    "The folder .orbitbot-mac could not be deleted",
                );
                format!("{what} ({error}).")
            })
    }
}

fn drop_old_backups(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut copies: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "sqlite"))
        .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
        .collect();
    copies.sort();
    let old = copies.len().saturating_sub(KEEP_BACKUPS);
    for (_, path) in &copies[..old] {
        let _ = fs::remove_file(path);
    }
}

/// The running server. Dropping it asks it to end; a thread waits for that and helps out.
pub struct Server {
    /// Only `drop` takes it.
    child: Option<Child>,
    /// The server also ends when this closes, so none is left behind when the app crashes.
    stdin: Option<ChildStdin>,
    port: u16,
    log: PathBuf,
    log_from: u64,
    stop_limit: Duration,
    running: Arc<()>,
}

impl Server {
    pub fn id(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn exited(&mut self) -> bool {
        self.child
            .as_mut()
            .is_none_or(|child| child.try_wait().ok().flatten().is_some())
    }

    /// The last line this start printed, for the message about a start that failed.
    pub fn last_words(&self) -> String {
        let mut text = Vec::new();
        let _ = File::open(&self.log).and_then(|mut file| {
            let end = file.metadata()?.len();
            file.seek(SeekFrom::Start(self.log_from.max(end.saturating_sub(8192))))?;
            file.read_to_end(&mut text)
        });
        String::from_utf8_lossy(&text)
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(|line| line.chars().take(300).collect())
            .unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.exited() {
            return;
        }
        let Some(mut child) = self.child.take() else {
            return;
        };
        // Not reaped yet, so the number is still this server's.
        signal(child.id(), SIGTERM);
        self.stdin.take();
        let limit = self.stop_limit;
        let running = self.running.clone();
        // Up to 90 seconds; whoever drops it may be the main thread.
        thread::spawn(move || {
            let deadline = Instant::now() + limit;
            while child.try_wait().ok().flatten().is_none() {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            drop(running);
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A stand-in for `orbitbotd`: `body` runs in the shell with the server's environment.
    pub fn fake(name: &str, body: &str) -> (PathBuf, Host) {
        let dir = std::env::temp_dir().join(format!("orbitbot-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin/share/prompts")).unwrap();
        fs::write(dir.join("bin/botctl"), "").unwrap();
        fs::write(dir.join("bin/share/prompts/CORE.md"), "rules").unwrap();
        let program = dir.join("bin/orbitbotd");
        fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let mut host = Host::new(
            dir.join("home/.orbitbot-mac"),
            dir.join("bin"),
            dir.clone(),
            "mac",
        );
        fs::create_dir_all(dir.join("home")).unwrap();
        host.stop_limit = Duration::from_secs(5);
        (dir, host)
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    const STAYS: &str = "echo $$ > \"$DATA_DIR/ready\"; while :; do sleep 0.05; done";

    #[test]
    fn the_mac_needs_apple_silicon_and_room() {
        assert_eq!(fits(true, FREE_SPACE), Ok(()));
        assert!(fits(false, FREE_SPACE).is_err());
        assert!(fits(true, FREE_SPACE - 1).unwrap_err().contains("3 GB"));
        assert!(free_space(Path::new("/")).unwrap() > 0);
    }

    #[test]
    fn an_app_without_the_server_says_so_and_makes_no_folder() {
        let (dir, host) = fake("bundle", STAYS);
        assert!(host.bundled_server().is_ok());
        fs::remove_file(dir.join("bin/botctl")).unwrap();
        for error in [
            host.setup(&|_| ()).err(),
            host.start(Some(7499), &|| false, &|| ()).err(),
            host.bundled_server().err(),
        ] {
            assert!(error.is_some_and(|error| !error.is_empty()));
        }
        assert!(!host.root.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_busy_port_is_left_alone_and_a_free_one_is_kept() {
        // Another test may get the port in the moment it is free.
        let kept = (0..20).any(|_| {
            let busy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = busy.local_addr().unwrap().port();
            assert_ne!(free_port(Some(port)).unwrap(), port);
            drop(busy);
            free_port(Some(port)).unwrap() == port
        });
        assert!(kept);
    }

    #[test]
    fn the_server_gets_exactly_its_environment_and_private_folders() {
        let (dir, host) = fake(
            "env",
            "env > \"$DATA_DIR/env.part\"; pwd >> \"$DATA_DIR/env.part\"; mv \"$DATA_DIR/env.part\" \"$DATA_DIR/env\"; exec sleep 30",
        );
        let server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        let file = host.data().join("env");
        until("no environment", || file.exists());
        let text = fs::read_to_string(&file).unwrap();
        let mut names: Vec<&str> = text
            .lines()
            .filter_map(|line| Some(line.split_once('=')?.0))
            // The shell of this stand-in sets these itself.
            .filter(|name| !matches!(*name, "PWD" | "SHLVL" | "_"))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "COMPUTER",
                "DATA_DIR",
                "HOST",
                "LANG",
                "MAC_SOCKET_DIR",
                "ORBITBOT_EXIT_WITH_STDIN",
                "ORBITBOT_PROGRAMS_DIR",
                "ORBITBOT_TMP_ROOT",
                "PATH",
                "PORT",
                "PROMPTS_DIR",
                "TZ"
            ]
        );
        // Not simply 7499: another test may have it.
        let port = format!("PORT={}", server.port());
        for line in ["COMPUTER=mac", "HOST=127.0.0.1", &port] {
            assert!(text.lines().any(|have| have == line), "{line}: {text}");
        }
        assert!(text.trim_end().ends_with("/.orbitbot-mac/data"), "{text}");
        for folder in ["", "data", "programs", "t", "backup"] {
            let mode = fs::metadata(host.root.join(folder)).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o700, "{folder}");
        }
        drop(server);
        host.settle(Duration::from_secs(5));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn dropping_the_server_asks_it_to_end_and_waits_in_the_background() {
        let (dir, host) = fake(
            "term",
            "trap 'sleep 0.3; echo clean > \"$DATA_DIR/end\"; exit 0' TERM; echo > \"$DATA_DIR/ready\"; while :; do sleep 0.05; done",
        );
        let server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        let started = Instant::now();
        drop(server);
        assert!(started.elapsed() < Duration::from_millis(250), "blocked");
        assert!(!host.data().join("end").exists());
        host.settle(Duration::from_secs(5));
        assert!(host.data().join("end").exists(), "killed, not asked");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_that_ignores_the_signal_is_killed_after_the_limit() {
        let (dir, mut host) = fake("stubborn", &format!("trap '' TERM; {STAYS}"));
        host.stop_limit = Duration::from_millis(400);
        let server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        let pid = server.id();
        drop(server);
        host.settle(Duration::from_secs(5));
        assert_eq!(birth(pid), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_server_notices_a_crash_of_the_app_through_its_input() {
        let (dir, host) = fake(
            "stdin",
            "echo > \"$DATA_DIR/ready\"; cat > /dev/null; echo > \"$DATA_DIR/closed\"",
        );
        let mut server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        assert!(!host.data().join("closed").exists());
        // What macOS does when the app is gone.
        server.stdin.take();
        until("input still open", || host.data().join("closed").exists());
        until("still running", || birth(server.id()).is_none());
        assert!(server.exited());
        drop(server);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_left_over_from_a_crashed_app_ends_before_the_next_one_starts() {
        let (dir, host) = fake("orphan", STAYS);
        let first = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        let old = first.id();
        // The app is gone without a word: nobody holds the server any more.
        std::mem::forget(first);
        let second = host.start(Some(7499), &|| false, &|| ()).unwrap();
        assert_eq!(birth(old), None, "two servers on one database");
        assert!(birth(second.id()).is_some());
        // Another program that got the old number is not touched.
        let mut other = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        host.save_last(&Last {
            version: VERSION.into(),
            pid: other.id(),
            birth: "Tue Dec 22 10:00:00 2026 orbitbotd".into(),
        })
        .unwrap();
        host.end_last(Duration::from_millis(100), &|| false, &|| ())
            .unwrap();
        assert!(birth(other.id()).is_some());
        other.kill().unwrap();
        other.wait().unwrap();
        drop(second);
        host.settle(Duration::from_secs(5));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelling_does_not_wait_for_the_old_server() {
        let (dir, host) = fake("cancel", &format!("trap '' TERM; {STAYS}"));
        let first = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        let started = Instant::now();
        // Cancelled while it waits, not before.
        let asked = std::cell::Cell::new(0);
        let second = host.start(
            Some(7499),
            &|| {
                asked.set(asked.get() + 1);
                asked.get() > 1
            },
            &|| (),
        );
        assert_eq!(second.err().as_deref(), Some(CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(first);
        host.settle(Duration::from_secs(10));
        fs::remove_dir_all(dir).unwrap();
    }

    fn sql(database: &Path, text: &str) -> String {
        let output = Command::new("/usr/bin/sqlite3")
            .arg(database)
            .arg(text)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    /// The copies of the database made for `version`. SQLite may leave files of its own beside them.
    fn copies(host: &Host, version: &str) -> Vec<PathBuf> {
        let folder = fs::read_dir(host.root.join("backup")).unwrap().flatten();
        folder
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|end| end == "sqlite"))
            .filter(|path| {
                let name = path.file_name().unwrap().to_str().unwrap();
                name.starts_with(version)
            })
            .collect()
    }

    #[test]
    fn the_copy_has_what_a_killed_server_had_not_filed_yet() {
        let (dir, host) = fake("wal", STAYS);
        host.prepare().unwrap();
        let database = host.data().join("orbitbot.sqlite");
        // The write-ahead log only stays when nobody closes the database.
        let mut writer = Command::new("/usr/bin/sqlite3")
            .arg(&database)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = writer.stdin.take().unwrap();
        std::io::Write::write_all(
            &mut input,
            b"PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE a(b);\n\
              WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)\n\
              INSERT INTO a SELECT i FROM n;\n.print done\n",
        )
        .unwrap();
        let output = std::io::BufReader::new(writer.stdout.take().unwrap());
        assert!(std::io::BufRead::lines(output).any(|line| line.unwrap() == "done"));
        writer.kill().unwrap();
        writer.wait().unwrap();
        let wal = fs::metadata(host.data().join("orbitbot.sqlite-wal")).unwrap();
        assert!(wal.len() > 5000);
        host.keep_database("0.0.9").unwrap();
        assert_eq!(
            sql(
                &copies(&host, "0.0.9")[0],
                "SELECT count(*) FROM a; PRAGMA integrity_check"
            ),
            "5000\nok"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn another_version_gets_a_copy_of_the_database_first_and_only_once() {
        // A folder with a quote and an umlaut, as a user name may bring them along.
        let (dir, mut host) = fake("copy", STAYS);
        host.root = dir.join("home/Jörg's/.orbitbot-mac");
        fs::create_dir_all(dir.join("home/Jörg's")).unwrap();
        host.prepare().unwrap();
        let database = host.data().join("orbitbot.sqlite");
        sql(
            &database,
            "PRAGMA journal_mode=WAL; CREATE TABLE a(b); INSERT INTO a VALUES('old');",
        );
        host.save_last(&Last {
            version: "0.0.9".into(),
            ..Last::default()
        })
        .unwrap();
        let stop = |server: Server| {
            drop(server);
            host.settle(Duration::from_secs(5));
        };
        stop(host.start(Some(7499), &|| false, &|| ()).unwrap());
        let copies = |version: &str| copies(&host, version);
        let copy = copies("0.0.9").remove(0);
        assert_eq!(sql(&copy, "SELECT b FROM a"), "old");
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(host.last().version, VERSION);

        // The new version changed the data; its next start leaves the copy alone.
        sql(&database, "UPDATE a SET b='new'");
        stop(host.start(Some(7499), &|| false, &|| ()).unwrap());
        assert_eq!(sql(&copy, "SELECT b FROM a"), "old");
        assert_eq!(copies(""), std::slice::from_ref(&copy));

        // Back to the older version and forward again: the first copy is not replaced.
        for _ in 0..2 {
            host.save_last(&Last {
                version: "0.0.9".into(),
                ..Last::default()
            })
            .unwrap();
            stop(host.start(Some(7499), &|| false, &|| ()).unwrap());
        }
        assert_eq!(copies("0.0.9_").len(), 3);
        assert_eq!(sql(&copy, "SELECT b FROM a"), "old");

        // Without a copy the other version does not start.
        fs::write(
            &database,
            "no database, but long enough to look like one".repeat(9),
        )
        .unwrap();
        for tail in ["-wal", "-shm"] {
            let _ = fs::remove_file(host.data().join(format!("orbitbot.sqlite{tail}")));
        }
        host.save_last(&Last {
            version: "0.1.0".into(),
            ..Last::default()
        })
        .unwrap();
        assert!(host.start(Some(7499), &|| false, &|| ()).is_err());
        assert_eq!(host.last().version, "0.1.0");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_newest_copies_stay() {
        let (dir, _) = fake("prune", STAYS);
        for number in 1..=5u64 {
            let file = File::create(dir.join(format!("0.0.{number}.sqlite"))).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(number * 1000))
                .unwrap();
        }
        drop_old_backups(&dir);
        let left = |number: u64| dir.join(format!("0.0.{number}.sqlite")).exists();
        assert_eq!(
            [1, 2, 3, 4, 5].map(left),
            [false, false, true, true, true],
            "the oldest go"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn removing_deletes_the_folder_but_never_through_a_link() {
        let (dir, host) = fake("remove", STAYS);
        let outside = dir.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("photo"), "mine").unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o500)).unwrap();
        let server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("not up", || host.data().join("ready").exists());
        let pid = server.id();
        std::os::unix::fs::symlink(&outside, host.data().join("link")).unwrap();
        let cache = host.data().join("read-only");
        fs::create_dir_all(cache.join("deep")).unwrap();
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o500)).unwrap();
        host.remove().unwrap();
        assert!(fs::symlink_metadata(&host.root).is_err());
        assert_eq!(birth(pid), None);
        assert_eq!(fs::read_to_string(outside.join("photo")).unwrap(), "mine");
        assert_eq!(
            fs::metadata(&outside).unwrap().permissions().mode() & 0o777,
            0o500
        );
        host.remove().unwrap(); // nothing there is fine
        assert!(host.start(Some(7499), &|| true, &|| ()).is_err());
        assert!(!host.root.exists(), "a cancelled start brought it back");
        drop(server);

        // The folder itself is a link: neither used nor deleted.
        std::os::unix::fs::symlink(&outside, &host.root).unwrap();
        assert!(host.remove().is_err());
        assert!(host.start(Some(7499), &|| false, &|| ()).is_err());
        assert_eq!(fs::read_to_string(outside.join("photo")).unwrap(), "mine");
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_start_that_fails_says_why() {
        let (dir, host) = fake("words", "echo first; echo 'bind: in use' >&2; exit 1");
        let mut server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        until("still running", || birth(server.id()).is_none());
        assert!(server.exited());
        assert_eq!(server.last_words(), "bind: in use");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_moved_app_says_so_and_a_passing_place_asks_for_a_better_one() {
        let (dir, host) = fake("moved", STAYS);
        assert!(!passing(&host.program));
        fs::rename(dir.join("bin"), dir.join("Applications")).unwrap();
        let error = host.bundled_server().unwrap_err();
        assert!(error.starts_with("OrbitBot w"), "{error}");
        assert_eq!(error, moved_text());
        assert_eq!(host.start(Some(7499), &|| false, &|| ()).err(), Some(error));
        // The app that starts at the new place finds everything.
        let new = |program: PathBuf| {
            Host::new(dir.join("home/.orbitbot-mac"), program, dir.clone(), "mac")
        };
        assert!(new(dir.join("Applications")).bundled_server().is_ok());

        // macOS runs a downloaded app from a copy that is gone after the next start.
        let copy = dir.join("AppTranslocation/1234/d/OrbitBot.app/server");
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::rename(dir.join("Applications"), &copy).unwrap();
        let host = new(copy);
        for error in [
            host.setup(&|_| ()).err(),
            host.start(Some(7499), &|| false, &|| ()).err(),
        ] {
            let error = error.unwrap();
            assert!(
                error.contains("„Programme“") || error.contains("“Applications”"),
                "{error}"
            );
        }
        assert!(!host.root.exists());
        // The way is offered all the same; only choosing it asks for the other place.
        assert!(host.bundled_server().is_ok());
        // A disk image is read-only, like the system volume.
        assert!(passing(Path::new("/System/Library")));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn removing_also_ends_what_an_orbi_left_running() {
        // The server does not listen, and its Orbi writes on: in a sandbox that only lets it write
        // in its own folder. It brings the folder back when that is deleted.
        let (dir, host) = fake(
            "writer",
            r#"trap '' TERM
mkdir -p "$DATA_DIR/bots/ab"
at=$(cd "$DATA_DIR/bots" && pwd -P)
/usr/bin/sandbox-exec -p "(version 1)(allow default)(deny file-write*)(allow file-write* (subpath \"$at\"))" \
  /bin/sh -c 'trap "" TERM; echo $$ > "$0/ab/pid"; while :; do mkdir -p "$0/ab"; echo x > "$0/ab/$RANDOM"; done' "$at" &
while :; do sleep 0.05; done"#,
        );
        let server = host.start(Some(7499), &|| false, &|| ()).unwrap();
        let pid = || -> Option<u32> {
            let text = fs::read_to_string(host.data().join("bots/ab/pid")).ok()?;
            text.trim().parse().ok()
        };
        until("no Orbi", || pid().is_some());
        let orbi = pid().unwrap();
        // Another program of the user in a sandbox of its own is none of ours.
        let mut other = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", "(version 1)(allow default)(deny network*)"])
            .args(["/bin/sleep", "60"])
            .spawn()
            .unwrap();
        let root = host.root.canonicalize().unwrap();
        // The programs it calls (`mkdir`) come and go.
        until("not found", || orbis(&root).contains(&orbi));
        assert!(!orbis(&root).contains(&other.id()));
        host.remove().unwrap();
        assert_eq!(birth(orbi), None);
        assert!(birth(other.id()).is_some());
        thread::sleep(Duration::from_millis(300));
        assert!(!host.root.exists(), "the Orbi brought it back");
        other.kill().unwrap();
        other.wait().unwrap();
        drop(server);
        fs::remove_dir_all(dir).unwrap();
    }
}
