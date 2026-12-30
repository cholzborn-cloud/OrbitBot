//! Updates of the app itself (ADR 42): looks at the project's GitHub releases, loads a newer one in the
//! background, checks it and swaps the app when the user says so. The server follows with the next connect.
//!
//! What makes a download trustworthy is the signature: the new app must satisfy [`REQUIREMENT`], the same
//! requirement macOS stores with every permission of the app. The feed only says that there is something newer.

use crate::connection::version;
use crate::{host, lang, provision};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime};

/// Where the files of the newest published release are. A private repository or one without a release
/// answers 404: then there is no update.
const FEED: &str = "https://github.com/cholzborn-cloud/OrbitBot/releases/latest/download/";
/// Another feed for a test, for example a folder served on this Mac. The signature check stays the same.
const FEED_ENV: &str = "ORBITBOT_UPDATE_FEED";
/// The certificate every release is signed with (`sign-local.sh`). An app somebody built and signed
/// themselves does not satisfy it: it gets no updates, they would lose their permissions.
const REQUIREMENT: &str = "identifier \"dev.orbitbot.Orbit\" and certificate leaf = H\"1c6a760430375314864064f85a360546c9ab7d67\"";
/// The clock looks again after this long.
pub const EVERY: Duration = Duration::from_secs(2 * 60 * 60);
/// Opening the app looks, too, but not more often than this: no burst of requests to GitHub.
pub const QUIET: Duration = Duration::from_secs(10 * 60);
const MAX_FEED: u64 = 200_000;
const MAX_DMG: u64 = 2_000_000_000;
/// A disk with less than this counts as full: a file system keeps the last bit for itself.
const SPARE: u64 = 4_000_000;

/// In the cache folder of the app. Commands of Orbis cannot write into it (`bridge.rs`).
pub const FOLDER: &str = "update";
const STAGED: &str = "OrbitBot.app";
const BEFORE: &str = "before.app";
const STARTED: &str = "started";
const FAILED: &str = "failed";
const IMAGE: &str = "image";
const CODESIGN: &str = "/usr/bin/codesign";

/// `update.json` of a release (`share/release/update-json.py`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
struct Release {
    version: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    notes: Notes,
    /// By processor: `aarch64` or `x86_64`.
    files: std::collections::BTreeMap<String, File>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
struct Notes {
    #[serde(default)]
    de: Vec<[String; 2]>,
    #[serde(default)]
    en: Vec<[String; 2]>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
struct File {
    name: String,
    sha256: String,
    size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// No newer version, or nothing known yet.
    None,
    Downloading(Release, u8),
    /// Downloaded; it is checked and unpacked.
    Preparing(Release),
    Ready(Release),
    /// The app cannot be replaced where it lies. `true`: it is in Applications, but belongs to another account;
    /// `false`: on a disk image or in another place without the right to write.
    Move(Release, bool),
    Failed(Release, String),
}

impl State {
    fn json(&self) -> Value {
        let (name, release) = match self {
            Self::None => return json!({"state":"none"}),
            Self::Downloading(release, percent) => {
                return json!({"state":"downloading","version":release.version,"percent":percent});
            }
            Self::Preparing(release) => {
                return json!({"state":"preparing","version":release.version});
            }
            Self::Failed(release, error) => {
                return json!({"state":"error","version":release.version,"error":error});
            }
            Self::Ready(release) => ("ready", release),
            Self::Move(release, _) => ("move", release),
        };
        let notes = if lang::t("de", "en") == "de" {
            &release.notes.de
        } else {
            &release.notes.en
        };
        let foreign = matches!(self, Self::Move(_, true));
        json!({"state":name,"version":release.version,"date":release.date,"notes":notes,"foreign":foreign})
    }
}

pub struct Updater {
    state: Mutex<State>,
    /// Held while one check or installation runs.
    work: Mutex<()>,
    /// The last update did not work and the app before is back: said once.
    came_back: AtomicBool,
    /// When a look was last tried, with or without an answer.
    looked: Mutex<Option<SystemTime>>,
    /// The version that could not be loaded last, and when.
    failed: Mutex<Option<(String, SystemTime)>>,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::None),
            work: Mutex::default(),
            came_back: AtomicBool::new(false),
            looked: Mutex::new(None),
            failed: Mutex::new(None),
        }
    }
}

impl Updater {
    /// Whether the last look is at least `gap` ago; then this one counts as begun. The clock on the wall
    /// counts: a Mac that slept looks again soon. A clock that went back does not stop the looking.
    pub fn due(&self, gap: Duration) -> bool {
        let mut looked = self.looked.lock().unwrap_or_else(|e| e.into_inner());
        let due = looked.is_none_or(|at| at.elapsed().map_or(true, |passed| passed >= gap));
        if due {
            *looked = Some(SystemTime::now());
        }
        due
    }

    /// Whether loading `version` failed less than [`EVERY`] ago.
    fn held_back(&self, version: &str) -> bool {
        let failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        failed.as_ref().is_some_and(|(of, at)| {
            of == version && at.elapsed().is_ok_and(|passed| passed < EVERY)
        })
    }

    pub fn status(&self) -> Value {
        let mut status = self.state.lock().unwrap().json();
        if self.came_back.swap(false, Ordering::Relaxed) {
            status["cameBack"] = json!(true);
        }
        status
    }

    /// At the start: whether the helper had to put this app back.
    pub fn look_back(&self, app_id: &str) {
        if let Ok(dir) = folder(app_id)
            && fs::remove_file(dir.join(FAILED)).is_ok()
        {
            self.came_back.store(true, Ordering::Relaxed);
        }
    }

    fn set(&self, state: State) {
        *self.state.lock().unwrap() = state;
    }

    /// Looks for a newer version and gets it ready. An error names why nothing could be found out;
    /// an update that could not be loaded is a state. The user (`by_hand`) waits for a check that runs, to get
    /// an answer that is true; the clock leaves it to that one.
    pub fn check(&self, app_id: &str, by_hand: bool) -> Result<(), String> {
        let _work = if by_hand {
            self.work.lock().unwrap_or_else(|e| e.into_inner())
        } else if let Ok(work) = self.work.try_lock() {
            work
        } else {
            return Ok(());
        };
        *self.looked.lock().unwrap_or_else(|e| e.into_inner()) = Some(SystemTime::now());
        let bundle = bundle().filter(|path| signed(path)).ok_or_else(own_build)?;
        let dir = folder(app_id)?;
        let feed = std::env::var(FEED_ENV).unwrap_or_else(|_| FEED.into());
        let release = match fetch(&feed)? {
            Some(release) if newer(&release.version, env!("CARGO_PKG_VERSION")) => release,
            _ => {
                self.set(State::None);
                return Ok(());
            }
        };
        if !replaceable(&bundle) {
            let foreign = bundle
                .parent()
                .is_some_and(|dir| dir.ends_with("Applications"));
            self.set(State::Move(release, foreign));
            return Ok(());
        }
        // Loaded before, perhaps by the app before its last quit.
        if verify(&dir.join(STAGED), &release.version).is_ok() {
            self.set(State::Ready(release));
            return Ok(());
        }
        // What was refused stays refused: not the whole download again every few hours.
        if !by_hand && *self.state.lock().unwrap() == State::Failed(release.clone(), damaged()) {
            return Ok(());
        }
        // A broken off download starts from the beginning: not at every opening of the app.
        if !by_hand && self.held_back(&release.version) {
            return Ok(());
        }
        let result = self.prepare(&dir, &feed, &release);
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = result
            .is_err()
            .then(|| (release.version.clone(), SystemTime::now()));
        self.set(match result {
            Ok(()) => State::Ready(release),
            Err(error) => State::Failed(release, error),
        });
        Ok(())
    }

    fn prepare(&self, dir: &Path, feed: &str, release: &Release) -> Result<(), String> {
        let result = self.load(dir, feed, release);
        if result.is_err() {
            // Half an update is of no use, and the space may be what was missing.
            let _ = remove(dir);
        }
        result
    }

    fn load(&self, dir: &Path, feed: &str, release: &Release) -> Result<(), String> {
        let file = release.files.get(std::env::consts::ARCH).ok_or(lang::t(
            "Für diesen Mac gibt es die neue Version nicht als fertige App.",
            "The new version is not available as an app for this Mac.",
        ))?;
        if !plain_name(&file.name) || file.size > MAX_DMG {
            return Err(damaged());
        }
        self.set(State::Downloading(release.clone(), 0));
        // Nothing of an earlier version or of a broken attempt stays.
        remove(dir)?;
        fs::create_dir_all(dir).map_err(|e| or_no_space(e.to_string(), dir, 0))?;
        // The image and the app in it lie side by side for a moment, and the app is almost twice as large
        // (0.5.16: 71 and 124 MB).
        if host::free_space(dir).is_some_and(|free| free < file.size.saturating_mul(3)) {
            return Err(no_space());
        }
        let dmg = dir.join("OrbitBot.dmg");
        download(
            &format!("{feed}{}", file.name),
            &dmg,
            file.size,
            &|percent| self.set(State::Downloading(release.clone(), percent)),
        )
        .map_err(|error| or_no_space(error, dir, 0))?;
        self.set(State::Preparing(release.clone()));
        if provision::checksum(&dmg)? != file.sha256.to_lowercase() {
            return Err(damaged());
        }
        unpack(&dmg, dir)?;
        let _ = fs::remove_file(&dmg);
        verify(&dir.join(STAGED), &release.version)
    }

    /// Hands the swap to a helper that waits for the end of this app; the caller then quits the app.
    /// `ready` is asked before, with the new version and its app: one that its server would refuse is not
    /// installed. The helper checks the signature once more, before the swap and in place.
    pub fn install(
        &self,
        app_id: &str,
        ready: &dyn Fn(&str, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        // A look started by opening the app may be running: wait for it. Two clicks are kept apart by the caller.
        // But not for a download it began: that takes minutes, and the card is locked for as long as this runs.
        let _work = loop {
            match self.work.try_lock() {
                Ok(work) => break work,
                Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => {}
            }
            if matches!(
                *self.state.lock().unwrap(),
                State::Downloading(..) | State::Preparing(_)
            ) {
                return Err(busy());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let State::Ready(release) = self.state.lock().unwrap().clone() else {
            return Err(busy());
        };
        let bundle = bundle().filter(|path| signed(path)).ok_or_else(own_build)?;
        let dir = folder(app_id)?;
        // Again, and not only when it was unpacked: hours may lie between.
        if let Err(error) = verify(&dir.join(STAGED), &release.version) {
            self.set(State::Failed(release, error.clone()));
            return Err(error);
        }
        ready(&release.version, &dir.join(STAGED))?;
        for left in [STARTED, FAILED] {
            let _ = fs::remove_file(dir.join(left));
        }
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        let program = program.file_name().ok_or_else(own_build)?;
        helper(
            &bundle,
            &dir,
            std::process::id(),
            Path::new(program),
            &release.version,
            &Tools {
                open: Path::new("/usr/bin/open"),
                codesign: Path::new(CODESIGN),
                osascript: Path::new("/usr/bin/osascript"),
            },
        )
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
    }
}

/// Ticks shortly after the start and then every five minutes; `tick` asks [`Updater::due`] whether
/// [`EVERY`] has passed.
pub fn watch(tick: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        loop {
            tick();
            std::thread::sleep(Duration::from_secs(300));
        }
    });
}

/// The helper of the swap waits for this sign: the new app runs and shows a page. Without an update it does
/// nothing.
pub fn started(app_id: &str) {
    if let Ok(dir) = folder(app_id)
        && dir.join(BEFORE).exists()
    {
        let _ = crate::folder::fresh(&dir.join(STARTED)).and_then(|mut file| {
            std::io::Write::write_all(&mut file, env!("CARGO_PKG_VERSION").as_bytes())
        });
    }
}

/// The new app is connected: the one before is not needed any more.
pub fn settle(app_id: &str) {
    if let Ok(dir) = folder(app_id)
        && dir.join(BEFORE).exists()
        && let Err(error) = remove(&dir)
    {
        eprintln!("The app before the update stays in the cache: {error}");
    }
}

/// What the click on "Update" stands for: this version on this server. The new app then updates an older
/// server without asking again.
pub fn server_marker(version: &str, target: &str) -> String {
    format!("{version} {target}")
}

pub fn newer(offered: &str, current: &str) -> bool {
    version(offered).is_some_and(|offered| Some(offered) > version(current))
}

/// `Library/Caches/<app>/update`, next to the loaded files.
fn folder(app_id: &str) -> Result<PathBuf, String> {
    Ok(crate::files::cache_dir(app_id)?.with_file_name(FOLDER))
}

/// "OrbitBot entfernen" deletes the whole cache folder: an image that is still mounted in it would stop that.
pub fn let_go(app_id: &str) {
    if let Ok(dir) = folder(app_id) {
        detach(&dir.join(IMAGE));
    }
}

fn detach(mount: &Path) {
    // A folder of another disk than its parent is a mounted one.
    let disk = |path: &Path| fs::metadata(path).map(|at| at.dev()).ok();
    let end = Instant::now() + Duration::from_secs(20);
    while disk(mount).is_some() && disk(mount) != mount.parent().and_then(disk) {
        let done = quiet(
            Command::new("/usr/bin/hdiutil")
                .args(["detach", "-quiet", "-force"])
                .arg(mount),
        );
        if done || Instant::now() > end {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn remove(path: &Path) -> Result<(), String> {
    // The app was quit while it unpacked: the image of that time is still there.
    detach(&path.join(IMAGE));
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// The running `OrbitBot.app`; `cargo run` has none.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.ancestors().nth(3)?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// macOS runs an app it does not trust yet from a hidden read-only copy, and a disk image is read-only,
/// too: only an app the user owns, in a folder they may write to, can be replaced.
fn replaceable(bundle: &Path) -> bool {
    let path = bundle.to_string_lossy();
    if path.contains("/AppTranslocation/") || path.starts_with("/Volumes/") {
        return false;
    }
    let Some(parent) = bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".orbitbot-{}", std::process::id()));
    if fs::create_dir(&probe).is_err() {
        return false;
    }
    let mine = fs::metadata(&probe).map(|probe| probe.uid()).ok();
    let _ = fs::remove_dir(&probe);
    mine.is_some() && fs::metadata(bundle).map(|app| app.uid()).ok() == mine
}

fn signed(bundle: &Path) -> bool {
    quiet(
        Command::new(CODESIGN)
            .args(["--verify", "--strict", "--deep"])
            .arg(format!("-R={REQUIREMENT}"))
            .arg(bundle),
    )
}

/// The app at `path` is complete, signed like this one and really the announced version: an older one that
/// was signed long ago does not pass as an update.
fn verify(path: &Path, version: &str) -> Result<(), String> {
    if !path.is_dir() || !signed(path) {
        return Err(damaged());
    }
    let found = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
        .arg(path.join("Contents/Info.plist"))
        .output()
        .map_err(|e| e.to_string())?;
    if String::from_utf8_lossy(&found.stdout).trim() == version
        && newer(version, env!("CARGO_PKG_VERSION"))
    {
        Ok(())
    } else {
        Err(damaged())
    }
}

/// A file name of the feed goes into a URL: nothing that leads elsewhere.
fn plain_name(name: &str) -> bool {
    name.ends_with(".dmg")
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

/// `None` without a published release.
fn fetch(feed: &str) -> Result<Option<Release>, String> {
    let mut child = curl(feed)
        .args(["--max-time", "30", "-w", "\n%{http_code}"])
        .arg(format!("{feed}update.json"))
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut text = Vec::new();
    if let Some(out) = child.stdout.take() {
        // Past the limit nobody reads on: curl then ends by itself.
        out.take(MAX_FEED)
            .read_to_end(&mut text)
            .map_err(|e| e.to_string())?;
    }
    let done = child.wait().map_err(|e| e.to_string())?.success();
    let text = String::from_utf8_lossy(&text);
    match text.rsplit_once('\n') {
        Some((_, "404")) if done => Ok(None),
        Some((body, "200")) if done => parse(body).map(Some),
        _ => Err(offline()),
    }
}

fn parse(body: &str) -> Result<Release, String> {
    let mut release: Release = serde_json::from_str(body).map_err(|_| offline())?;
    if version(&release.version).is_none() {
        return Err(offline());
    }
    for notes in [&mut release.notes.de, &mut release.notes.en] {
        notes.truncate(8);
        for text in notes.iter_mut().flatten() {
            *text = crate::clip(text, 400);
        }
    }
    release.date = crate::clip(&release.date, 10);
    Ok(release)
}

pub fn curl(feed: &str) -> Command {
    // Plain http only for a feed on this Mac.
    let protocols = if feed.starts_with("http://127.0.0.1:") {
        "=http"
    } else {
        "=https"
    };
    let mut curl = Command::new("/usr/bin/curl");
    // `-q` first: not the settings of `~/.curlrc`.
    curl.args(["-q", "-sSL", "--proto", protocols])
        .args(["--proto-redir", protocols])
        .args(["--connect-timeout", "20", "-A", "OrbitBot"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    curl
}

fn download(url: &str, to: &Path, size: u64, report: &dyn Fn(u8)) -> Result<(), String> {
    let mut child = curl(url)
        .args(["-f", "--retry", "4", "--retry-all-errors"])
        .args(["--speed-limit", "1", "--speed-time", "60"])
        .args(["--max-filesize", &size.to_string(), "-o"])
        .arg(to)
        .arg(url)
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        let loaded = fs::metadata(to).map_or(0, |file| file.len());
        report((loaded.min(size) * 100 / size.max(1)) as u8);
        std::thread::sleep(Duration::from_millis(500));
    };
    if status.success() {
        Ok(())
    } else {
        Err(offline())
    }
}

/// Copies the app out of the disk image. It is mounted where nobody sees it and always let go again.
fn unpack(dmg: &Path, dir: &Path) -> Result<(), String> {
    let mount = dir.join(IMAGE);
    fs::create_dir_all(&mount).map_err(|e| or_no_space(e.to_string(), dir, 0))?;
    let mounted = quiet(
        Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-quiet",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(dmg),
    );
    let (app, staged) = (mount.join("OrbitBot.app"), dir.join(STAGED));
    // `ditto` only tells how the last file went (*measured* on a full disk): count what arrived.
    let copied = mounted
        && quiet(Command::new("/usr/bin/ditto").arg(&app).arg(&staged))
        && contents(&app) == contents(&staged);
    let result = if copied {
        Ok(())
    } else {
        let missing = if mounted {
            disk_use(&app).saturating_sub(disk_use(&staged))
        } else {
            0
        };
        Err(or_no_space(damaged(), dir, missing))
    };
    detach(&mount);
    let _ = fs::remove_dir(&mount);
    result
}

/// How many files, links and folders lie under `path`, and how many bytes the files hold.
fn contents(path: &Path) -> (u64, u64) {
    let (mut count, mut bytes) = (0, 0);
    let mut open = vec![path.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            count += 1;
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => open.push(entry.path()),
                Ok(meta) if meta.is_file() => bytes += meta.len(),
                _ => {}
            }
        }
    }
    (count, bytes)
}

/// What a file or folder takes on the disk, 0 when it is not there.
fn disk_use(path: &Path) -> u64 {
    let output = Command::new("/usr/bin/du")
        .arg("-sk")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let text = output.map_or(String::new(), |output| {
        String::from_utf8_lossy(&output.stdout).into_owned()
    });
    let blocks = text.split_whitespace().next().and_then(|n| n.parse().ok());
    blocks.unwrap_or(0u64).saturating_mul(1024)
}

/// Why writing into `dir` did not work: `error`, unless the disk has no room for the `missing` bytes. Only for
/// steps that write. What a checksum or a signature refuses is never a matter of space.
fn or_no_space(error: String, dir: &Path, missing: u64) -> String {
    // The folder itself may be what could not be made.
    let there = dir.ancestors().find(|path| path.exists());
    match there.and_then(host::free_space) {
        Some(free) if free < missing.saturating_add(SPARE) => no_space(),
        _ => error,
    }
}

/// Whether the tool did its work. One that hangs is ended after five minutes: no update waits for ever.
fn quiet(command: &mut Command) -> bool {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// $1 the app that quits, $2 its bundle, $3 the update folder, $4 the program in the bundle, $5 `open`,
/// $6 `codesign`, $7 what the new app must satisfy, $8 what the old one, $9 `osascript`, then title and text
/// of the message when neither may be put in place.
/// The old app comes back when the swap fails or the new one does not start. Without the copy of the old app
/// (the new one is connected and has removed it) there is nothing to go back to, and nothing is touched.
/// The update folder is writable for every program of the user, and a command of an Orbi may be one of them. So
/// each app is checked where it will run, after it was moved there and before it is opened: what is exchanged
/// in the folder at any moment is noticed. Tools go by their full path, `PATH` belongs to the user, too.
const SWAP: &str = r#"
pid=$1 app=$2 dir=$3 program=$4 open=$5 codesign=$6 want=$7 was=$8 tell=$9; shift 9; title=$1 text=$2
new=$dir/OrbitBot.app old=$dir/before.app started=$dir/started failed=$dir/failed refused=$dir/refused
n=0; while kill -0 "$pid" 2>/dev/null; do n=$((n+1)); [ $n -gt 3000 ] && exit 1; /bin/sleep 0.1; done
ok() { [ ! -L "$1" ] && "$codesign" --verify --strict --deep "-R=$2" "$1" 2>/dev/null; }
stay() { : > "$failed"; "$open" "$app"; exit 1; }
aside() { /bin/rm -rf "$refused"; /bin/mkdir -p "$dir"; /bin/mv "$app" "$refused" || /bin/rm -rf "$app"; }
refuse() {
  "$tell" -e 'on run {title, body}' -e 'activate' -e 'display alert title message body as critical' -e 'end run' "$title" "$text"
  exit 1
}
back() {
  if [ ! -d "$old" ]; then
    ok "$app" "$want" && exit 0
    aside; refuse
  fi
  /bin/rm -rf "$new"; /bin/mv "$app" "$new"; /bin/rm -rf "$app"
  /bin/mv "$old" "$app"
  if ok "$app" "$was"; then /bin/rm -rf "$new"; stay; fi
  aside
  /bin/mv "$new" "$app" && ok "$app" "$want" || /bin/rm -rf "$app"
  refuse
}
ok "$new" "$want" || stay
/bin/rm -rf "$old"
/bin/mv "$app" "$old" || stay
/bin/mv "$new" "$app" || back
ok "$app" "$want" || back
"$open" "$app" || back
n=0; while [ $n -lt 60 ]; do [ -e "$started" ] || [ ! -d "$old" ] && exit 0; n=$((n+1)); /bin/sleep 1; done
/bin/ps -axo comm= | /usr/bin/grep -qxF -- "$app/Contents/MacOS/$program" || back
"#;

/// [`REQUIREMENT`] and exactly this version: an old release is signed, too, and must not slip in.
fn sealed(version: &str) -> String {
    format!("{REQUIREMENT} and info [CFBundleShortVersionString] = \"{version}\"")
}

/// The programs the helper calls; a test gives its own.
struct Tools<'a> {
    open: &'a Path,
    codesign: &'a Path,
    osascript: &'a Path,
}

fn helper(
    bundle: &Path,
    dir: &Path,
    pid: u32,
    program: &Path,
    version: &str,
    tools: &Tools,
) -> Command {
    // `-p`: no functions out of the environment, one called `[` or `kill` would run instead of the real one.
    // The script is an argument, not a file somebody could change.
    let mut helper = Command::new("/bin/sh");
    helper
        .args(["-p", "-c", SWAP, "orbitbot-update", &pid.to_string()])
        .args([bundle, dir, program, tools.open, tools.codesign])
        .args([sealed(version), sealed(env!("CARGO_PKG_VERSION"))])
        .arg(tools.osascript)
        .args([
            lang::t(
                "OrbitBot muss neu installiert werden",
                "OrbitBot has to be installed again",
            ),
            lang::t(
                "Das Update hat nicht geklappt. Die Sicherung der bisherigen App wurde verändert und deshalb nicht verwendet.\n\nLade OrbitBot von github.com/cholzborn-cloud/OrbitBot/releases und ziehe es in den Ordner „Programme“. Deine Orbis, Chats und Einstellungen bleiben erhalten.",
                "The update did not work. The copy of the app before was changed, so it was not used.\n\nDownload OrbitBot from github.com/cholzborn-cloud/OrbitBot/releases and drag it into the Applications folder. Your Orbis, chats and settings stay.",
            ),
        ])
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own group: what ends together with the app does not end the helper.
        .process_group(0);
    helper
}

fn own_build() -> String {
    lang::t(
        "Diese OrbitBot-App ist selbst gebaut. Neue Versionen baust du aus dem Quelltext.",
        "This OrbitBot app is your own build. You build new versions from the source code.",
    )
    .into()
}

fn damaged() -> String {
    lang::t(
        "Das Update ist beschädigt oder nicht echt und wurde nicht installiert.",
        "The update is damaged or not genuine and was not installed.",
    )
    .into()
}

fn no_space() -> String {
    lang::t(
        "Auf deinem Mac ist kein Platz mehr für das Update. Lösche große Dateien, OrbitBot versucht es später noch einmal.",
        "There is no room left on your Mac for the update. Delete large files, OrbitBot tries again later.",
    )
    .into()
}

fn offline() -> String {
    lang::t(
        "GitHub ist gerade nicht erreichbar. Prüfe deine Internetverbindung und versuche es noch einmal.",
        "GitHub cannot be reached right now. Check your internet connection and try again.",
    )
    .into()
}

fn busy() -> String {
    lang::t(
        "Das Update ist noch nicht bereit. Versuche es gleich noch einmal.",
        "The update is not ready yet. Try again in a moment.",
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbitbot-upd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn feed(version: &str) -> String {
        json!({
            "version": version, "date": "2027-01-02",
            "notes": {"de": [["Neu", "Etwas"]], "en": [["New", "Something"]]},
            "files": {"aarch64": {"name": "OrbitBot-9.9.9-arm64.dmg", "sha256": "ab", "size": 5}},
        })
        .to_string()
    }

    #[test]
    fn a_failed_download_is_tried_again_after_the_long_gap_only() {
        let updater = Updater::default();
        assert!(!updater.held_back("1.0.0"));
        *updater.failed.lock().unwrap() = Some(("1.0.0".into(), SystemTime::now()));
        assert!(updater.held_back("1.0.0"));
        assert!(!updater.held_back("1.0.1"), "a newer one is loaded at once");
        *updater.failed.lock().unwrap() = Some(("1.0.0".into(), SystemTime::now() - EVERY));
        assert!(!updater.held_back("1.0.0"));
    }

    #[test]
    fn many_openings_look_once_and_the_clock_looks_again_later() {
        let updater = Updater::default();
        assert!(updater.due(QUIET), "the first look");
        assert!(!updater.due(QUIET), "opened again right away");
        assert!(!updater.due(EVERY));
        *updater.looked.lock().unwrap() = Some(SystemTime::now() - QUIET);
        assert!(updater.due(QUIET));
        *updater.looked.lock().unwrap() = Some(SystemTime::now() - EVERY);
        assert!(updater.due(EVERY));
        // The clock was set back: look, do not wait for hours.
        *updater.looked.lock().unwrap() = Some(SystemTime::now() + EVERY);
        assert!(updater.due(EVERY));
    }

    #[test]
    fn only_a_higher_version_is_an_update() {
        assert!(newer("0.5.14", "0.5.13"));
        assert!(newer("0.6.0", "0.5.99"));
        for no in [
            "0.5.13",
            "0.5.12",
            "0.4.99",
            "v0.5.14",
            "0.5.14-beta",
            "",
            "9",
        ] {
            assert!(!newer(no, "0.5.13"), "{no}");
        }
    }

    #[test]
    fn the_feed_is_read_and_bounded() {
        let release = parse(&feed("9.9.9")).unwrap();
        assert_eq!(release.files["aarch64"].size, 5);
        assert_eq!(State::Ready(release).json()["version"], "9.9.9");
        for bad in ["", "{}", "[]", &feed("latest"), &feed("1.2")] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let long = json!({
            "version": "9.9.9", "files": {},
            "notes": {"de": vec![["x".repeat(5000), "y".repeat(5000)]; 50]},
        });
        let release = parse(&long.to_string()).unwrap();
        assert_eq!(release.notes.de.len(), 8);
        assert!(release.notes.de[0][1].chars().count() <= 401);
    }

    #[test]
    fn a_file_name_never_leads_elsewhere() {
        assert!(plain_name("OrbitBot-0.5.14-arm64.dmg"));
        for bad in [
            "../x.dmg",
            "a/b.dmg",
            ".x.dmg",
            "x.zip",
            "x.dmg?y=.dmg",
            "a b.dmg",
            "",
        ] {
            assert!(!plain_name(bad), "{bad}");
        }
    }

    /// A small web server for one test: name, status and body of each file; everything else is a 404.
    fn serve(answers: Vec<(&'static str, u16, Vec<u8>)>) -> String {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let (status, body) = answers
                    .iter()
                    .find(|(name, ..)| path.strip_prefix('/') == Some(name))
                    .map_or((404, &[][..]), |(_, status, body)| (*status, body));
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        url
    }

    #[test]
    fn no_release_is_no_error_and_a_broken_answer_is_one() {
        assert_eq!(fetch(&serve(vec![])), Ok(None));
        let good = serve(vec![("update.json", 200, feed("9.9.9").into_bytes())]);
        assert_eq!(fetch(&good).unwrap().unwrap().version, "9.9.9");
        for (status, body) in [(500, ""), (200, "<html>"), (403, "{}")] {
            let url = serve(vec![("update.json", status, body.into())]);
            assert!(fetch(&url).is_err(), "{status}");
        }
        let huge = serve(vec![("update.json", 200, vec![b' '; 400_000])]);
        assert!(fetch(&huge).is_err());
        assert!(fetch("http://127.0.0.1:1/").is_err());
        assert!(fetch("http://example.invalid/").is_err(), "no plain http");
    }

    #[test]
    fn a_wrong_checksum_and_a_strange_file_are_refused() {
        let dir = dir("damaged");
        let body = b"not a disk image".to_vec();
        let url = serve(vec![("x.dmg", 200, body.clone())]);
        let release = |sha: &str, size: usize| -> Release {
            serde_json::from_value(json!({"version": "9.9.9", "files": {
                std::env::consts::ARCH: {"name": "x.dmg", "sha256": sha, "size": size}
            }}))
            .unwrap()
        };
        let updater = Updater::default();
        let folder = dir.join("update");
        let wrong = updater.prepare(&folder, &url, &release(&"0".repeat(64), body.len()));
        assert_eq!(wrong, Err(damaged()));
        // The right checksum does not help something that is no app of ours.
        let file = dir.join("copy");
        fs::write(&file, &body).unwrap();
        let sha = provision::checksum(&file).unwrap();
        let strange = updater.prepare(&folder, &url, &release(&sha, body.len()));
        assert_eq!(strange, Err(damaged()));
        // More than announced is not loaded to the end, and a missing file is no update.
        assert!(updater.prepare(&folder, &url, &release(&sha, 3)).is_err());
        let gone = serve(vec![]);
        assert!(updater.prepare(&folder, &gone, &release(&sha, 16)).is_err());
        let none: Release =
            serde_json::from_value(json!({"version": "9.9.9", "files": {}})).unwrap();
        assert!(updater.prepare(&folder, &url, &none).is_err());
        assert!(!folder.join("image").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    /// Runs `hdiutil` and says what went wrong.
    fn hdiutil(command: &mut Command) {
        let output = command.output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{error}");
    }

    #[test]
    fn a_full_disk_is_no_damaged_update_and_is_tried_again() {
        let dir = dir("full");
        // An app of 30 MB in a small image, and a disk of 16 MB for the update.
        let app = dir.join("content/OrbitBot.app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("large"), vec![0; 30_000_000]).unwrap();
        // `ditto` copies this one last and calls it a success.
        fs::write(app.join("small"), "x").unwrap();
        let (image, disk, mount) = (
            dir.join("x.dmg"),
            dir.join("disk.dmg"),
            dir.join("disk-mounted"),
        );
        fs::create_dir(&mount).unwrap();
        let create = ["create", "-quiet", "-fs", "HFS+", "-volname", "t"];
        hdiutil(
            Command::new("/usr/bin/hdiutil")
                .args(create)
                .args(["-format", "UDZO", "-srcfolder"])
                .args([&dir.join("content"), &image]),
        );
        hdiutil(
            Command::new("/usr/bin/hdiutil")
                .args(create)
                .args(["-size", "16m"])
                .arg(&disk),
        );
        hdiutil(
            Command::new("/usr/bin/hdiutil")
                .args([
                    "attach",
                    "-quiet",
                    "-nobrowse",
                    "-noautoopen",
                    "-mountpoint",
                ])
                .args([&mount, &disk]),
        );
        let body = fs::read(&image).unwrap();
        let sha = provision::checksum(&image).unwrap();
        let release = |sha: &str, size: u64| -> Release {
            serde_json::from_value(json!({"version": "9.9.9", "files": {
                std::env::consts::ARCH: {"name": "x.dmg", "sha256": sha, "size": size}
            }}))
            .unwrap()
        };
        let folder = mount.join("update");
        let url = serve(vec![("x.dmg", 200, body.clone())]);
        let size = body.len() as u64;
        let updater = Updater::default();
        // The image fits, the app in it does not.
        let unpacked = updater.prepare(&folder, &url, &release(&sha, size));
        let cleared = !folder.exists();
        // Not even the image fits: known before it is loaded.
        let loaded = updater.prepare(&folder, &url, &release(&sha, 20_000_000));
        // Something wrong stays wrong, also on a disk without room.
        fs::write(mount.join("fill"), vec![0; 9_000_000]).unwrap();
        let wrong = updater.prepare(&folder, &url, &release(&"0".repeat(64), size));
        detach(&mount);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(unpacked, Err(no_space()));
        assert!(cleared, "the half update still takes the space");
        assert_eq!(loaded, Err(no_space()));
        assert_eq!(wrong, Err(damaged()));
    }

    #[test]
    fn an_app_without_the_certificate_never_passes() {
        let dir = dir("sign");
        let app = dir.join("OrbitBot.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::copy("/usr/bin/true", app.join("Contents/MacOS/orbitbot-mac")).unwrap();
        fs::write(
            app.join("Contents/Info.plist"),
            "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
             <string>dev.orbitbot.Orbit</string><key>CFBundleExecutable</key><string>orbitbot-mac</string>\
             <key>CFBundleShortVersionString</key><string>9.9.9</string></dict></plist>",
        )
        .unwrap();
        assert!(quiet(
            Command::new("/usr/bin/codesign")
                .args([
                    "--force",
                    "--sign",
                    "-",
                    "--identifier",
                    "dev.orbitbot.Orbit"
                ])
                .arg(&app)
        ));
        assert_eq!(verify(&app, "9.9.9"), Err(damaged()));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Two folders as apps; "open" is a script that writes down what it was asked to open and fails for the
    /// new one unless it `starts`.
    fn stage(name: &str, starts: bool) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = dir(name);
        let (app, update) = (dir.join("My Apps/OrbitBot.app"), dir.join("update"));
        for (path, text) in [(&app, "old"), (&update.join(STAGED), "new")] {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join("name"), text).unwrap();
        }
        let then = if starts {
            format!("touch '{}'", update.join(STARTED).display())
        } else {
            "[ \"$(cat \"$1/name\")\" = old ]".into()
        };
        let open = dir.join("open");
        fs::write(
            &open,
            format!(
                "#!/bin/sh\ncat \"$1/name\" >> '{}'\n{then}\n",
                dir.join("opened").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        (dir, app, update, open)
    }

    fn yes() -> &'static Path {
        Path::new("/usr/bin/true")
    }

    fn tools<'a>(open: &'a Path, codesign: &'a Path) -> Tools<'a> {
        let osascript = yes();
        Tools {
            open,
            codesign,
            osascript,
        }
    }

    fn script(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs the swap to 9.9.9 while a foreign program does `evil` at the moment the new app is opened; the new
    /// app does not start. "codesign" passes "old" as this version and "new" as 9.9.9, nothing else.
    fn attacked(test: &str, evil: &str) -> (PathBuf, PathBuf, PathBuf, String) {
        let (dir, app, update, open) = stage(test, false);
        script(
            &open,
            &format!(
                "cat \"$1/name\" >> '{0}/opened'; [ \"$(cat \"$1/name\")\" = new ] || exit 0\n\
                 cd '{0}'; mkdir evil; echo evil > evil/name\n{evil}\nexit 1",
                dir.display()
            ),
        );
        let (codesign, osascript) = (dir.join("codesign"), dir.join("osascript"));
        script(
            &codesign,
            &format!(
                "for app; do :; done\ncase \"$(cat \"$app/name\") $*\" in \"new \"*'\"9.9.9\"'*|\"old \"*'\"{}\"'*) ;; *) exit 3;; esac",
                env!("CARGO_PKG_VERSION")
            ),
        );
        script(
            &osascript,
            &format!("echo \"$*\" > '{}'", dir.join("told").display()),
        );
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let tools = Tools {
            open: &open,
            codesign: &codesign,
            osascript: &osascript,
        };
        let mut helper = super::helper(&app, &update, gone.id(), Path::new("x"), "9.9.9", &tools)
            .spawn()
            .unwrap();
        assert!(!helper.wait().unwrap().success());
        let opened = fs::read_to_string(dir.join("opened")).unwrap();
        (dir, app, update, opened)
    }

    #[test]
    fn an_exchanged_copy_of_the_old_app_is_never_put_back() {
        // The whole copy, a link to a folder that can change later, and one file inside.
        for (test, evil) in [
            (
                "copy",
                "rm -rf update/before.app; mv evil update/before.app",
            ),
            (
                "link",
                "mv update/before.app real; echo old > evil/name; ln -s \"$PWD/evil\" update/before.app",
            ),
            ("inside", "echo evil > update/before.app/name"),
        ] {
            let (dir, app, update, opened) = attacked(test, evil);
            assert_eq!(opened, "new", "{test}: nothing foreign is opened");
            // The new app is genuine: better than none, and the user hears what to do.
            assert_eq!(name(&app), "new", "{test}");
            assert!(fs::symlink_metadata(update.join("refused")).is_ok());
            let told = fs::read_to_string(dir.join("told")).unwrap();
            assert!(told.contains("cholzborn-cloud/OrbitBot/releases"));
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn the_genuine_old_app_comes_back_and_nobody_is_alarmed() {
        let (dir, app, update, opened) = attacked("genuine", ":");
        assert_eq!((opened.as_str(), name(&app).as_str()), ("newold", "old"));
        assert!(!dir.join("told").exists() && !update.join(STAGED).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_app_exchanged_between_check_and_move_is_not_opened() {
        let (dir, app, update, open) = stage("between", true);
        // The first look still sees the genuine one; right after it another one lies there.
        let codesign = dir.join("codesign");
        script(
            &codesign,
            &format!(
                "for app; do :; done\nn=$(cat \"$app/name\")\n[ \"$n\" = new ] && echo evil > '{}/name'\n[ \"$n\" != evil ]",
                update.join(STAGED).display()
            ),
        );
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let tools = tools(&open, &codesign);
        let mut helper = super::helper(&app, &update, gone.id(), Path::new("x"), "9.9.9", &tools)
            .spawn()
            .unwrap();
        assert!(!helper.wait().unwrap().success());
        assert_eq!(name(&app), "old");
        assert_eq!(fs::read_to_string(dir.join("opened")).unwrap(), "old");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_environment_brings_no_tools_into_the_helper() {
        let (dir, app, update, open) = stage("env", true);
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        // The new app is not genuine; a function in the place of `[` and a `mv` of its own would hide it.
        script(&dir.join("mv"), &format!("touch '{}/evil'", dir.display()));
        let evil = format!("() {{ : > '{}/evil'; }}", dir.display());
        let tools = tools(&open, Path::new("/usr/bin/false"));
        let mut helper = super::helper(&app, &update, gone.id(), Path::new("x"), "9.9.9", &tools);
        for name in ["[", "kill", "mv"] {
            helper.env(format!("BASH_FUNC_{name}%%"), &evil);
            helper.env(format!("BASH_FUNC_{name}()"), &evil);
        }
        helper.env("PATH", &dir);
        assert!(!helper.status().unwrap().success());
        assert!(!dir.join("evil").exists());
        assert_eq!(name(&app), "old");
        fs::remove_dir_all(dir).unwrap();
    }

    /// The helper asks for the version of this app before it puts it back.
    #[test]
    fn the_bundle_has_the_version_of_the_program() {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["version"], env!("CARGO_PKG_VERSION"));
        let parsed = Command::new("/usr/bin/csreq")
            .arg(format!("-r={}", sealed("1.2.3")))
            .arg("-t")
            .output()
            .unwrap();
        assert!(parsed.status.success(), "codesign understands it");
    }

    fn name(app: &Path) -> String {
        fs::read_to_string(app.join("name")).unwrap()
    }

    #[test]
    fn the_swap_waits_for_the_old_app_and_keeps_a_copy() {
        let (dir, app, update, open) = stage("swap", true);
        let mut running = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut helper = super::helper(
            &app,
            &update,
            running.id(),
            Path::new("x"),
            "9.9.9",
            &tools(&open, yes()),
        )
        .spawn()
        .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(name(&app), "old");
        running.kill().unwrap();
        running.wait().unwrap();
        assert!(helper.wait().unwrap().success());
        assert_eq!(name(&app), "new");
        assert_eq!(name(&update.join(BEFORE)), "old");
        assert_eq!(fs::read_to_string(dir.join("opened")).unwrap(), "new");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_app_that_does_not_open_gives_way_to_the_old_one() {
        let (dir, app, update, open) = stage("back", false);
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let mut helper = super::helper(
            &app,
            &update,
            gone.id(),
            Path::new("x"),
            "9.9.9",
            &tools(&open, yes()),
        )
        .spawn()
        .unwrap();
        assert!(!helper.wait().unwrap().success());
        assert_eq!(name(&app), "old");
        assert_eq!(fs::read_to_string(dir.join("opened")).unwrap(), "newold");
        assert!(update.join(FAILED).exists(), "the app that is back says so");
        // Without a new app nothing changes, either.
        let mut helper = super::helper(
            &app,
            &update,
            gone.id(),
            Path::new("x"),
            "9.9.9",
            &tools(&open, yes()),
        )
        .spawn()
        .unwrap();
        assert!(!helper.wait().unwrap().success());
        assert_eq!(name(&app), "old");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_was_exchanged_after_the_check_is_not_installed() {
        let (dir, app, update, open) = stage("exchanged", true);
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let real = tools(&open, Path::new(CODESIGN));
        let mut helper = super::helper(&app, &update, gone.id(), Path::new("x"), "9.9.9", &real)
            .spawn()
            .unwrap();
        assert!(!helper.wait().unwrap().success());
        assert_eq!(name(&app), "old");
        assert_eq!(fs::read_to_string(dir.join("opened")).unwrap(), "old");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_app_that_settled_at_once_is_never_taken_away() {
        let (dir, app, update, open) = stage("settled", true);
        // The new app connects, removes the copy of the old one and is quit, all within one look.
        fs::write(&open, format!("#!/bin/sh\nrm -rf '{}'\n", update.display())).unwrap();
        let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
        gone.wait().unwrap();
        let mut helper = super::helper(
            &app,
            &update,
            gone.id(),
            Path::new("x"),
            "9.9.9",
            &tools(&open, yes()),
        )
        .spawn()
        .unwrap();
        assert!(helper.wait().unwrap().success());
        assert_eq!(name(&app), "new");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_disk_image_and_a_hidden_copy_are_no_place_for_an_update() {
        assert!(!replaceable(Path::new("/Volumes/OrbitBot/OrbitBot.app")));
        assert!(!replaceable(Path::new(
            "/private/var/folders/x/AppTranslocation/y/d/OrbitBot.app"
        )));
        assert!(!replaceable(Path::new("/System/Applications/Notes.app")));
        let dir = dir("place");
        let app = dir.join("OrbitBot.app");
        fs::create_dir(&app).unwrap();
        assert!(replaceable(&app));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Calls `install` on another thread while the test holds `work`, as a running check does.
    fn install_beside(updater: &Arc<Updater>) -> mpsc::Receiver<Result<(), String>> {
        let (done, result) = mpsc::channel();
        let updater = Arc::clone(updater);
        std::thread::spawn(move || {
            let _ = done.send(updater.install("dev.orbitbot.test", &|_, _| Ok(())));
        });
        result
    }

    #[test]
    fn an_install_does_not_wait_for_a_download() {
        let release: Release = serde_json::from_str(&feed("9.9.9")).unwrap();
        for state in [
            State::Downloading(release.clone(), 5),
            State::Preparing(release),
        ] {
            let updater = Arc::new(Updater::default());
            updater.set(state);
            let work = updater.work.lock().unwrap();
            let result = install_beside(&updater).recv_timeout(Duration::from_secs(2));
            drop(work);
            assert_eq!(result, Ok(Err(busy())));
        }
    }

    #[test]
    fn an_install_waits_for_a_look_that_only_looks() {
        let updater = Arc::new(Updater::default());
        updater.set(State::Ready(serde_json::from_str(&feed("9.9.9")).unwrap()));
        let work = updater.work.lock().unwrap();
        let result = install_beside(&updater);
        assert!(result.recv_timeout(Duration::from_millis(200)).is_err());
        drop(work);
        let answer = result.recv_timeout(Duration::from_secs(10)).unwrap();
        // Past the wait it fails for another reason: a test program is no signed app.
        assert_ne!(answer, Err(busy()));
        assert!(answer.is_err());
    }

    #[test]
    fn nothing_happens_without_a_finished_download() {
        let updater = Updater::default();
        assert_eq!(updater.status()["state"], "none");
        assert!(
            updater
                .install("dev.orbitbot.test", &|_, _| Ok(()))
                .is_err()
        );
        assert!(
            updater.check("dev.orbitbot.test", true).is_err(),
            "an own build"
        );
    }
}
