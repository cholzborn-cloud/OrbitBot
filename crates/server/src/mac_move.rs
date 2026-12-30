//! `botctl mac move` (ADR 45): a finished file of an Orbi goes to the user's Mac in pieces and the
//! Orbi's copy is deleted only after the Mac has read the same size and checksum from its disk.
//!
//! The rules that keep the only copy safe:
//! - When the job is made, the file gets a second name (a hard link) in `DATA_DIR/outgoing`, out
//!   of the Orbi's reach. Removing or swapping the file in the work folder loses nothing.
//! - That second name goes only once the Mac has confirmed the file. A job that gave up keeps it:
//!   the file may be a temporary one that is tidied later. It is put back where it was, the user is
//!   told in the chat once, and the server tries again every day. Nothing is deleted by age.
//! - A job is a small file beside it, so it survives a restart and waits for the Mac.

use crate::attachments::open_plain;
use crate::db::Report;
use crate::error::ApiError;
use crate::runner::{App, lock};
use crate::sandbox::at;
use crate::{mac, result_files, short_id};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

/// Largest file that goes this way. The memory needed does not grow with the size; the limit is
/// about time and the server's disk: 20 GB take half an hour at 100 Mbit/s and are a fifth of a
/// common 96 GB server. The Mac app has the same number.
pub const MAX_MOVE: u64 = 20_000_000_000;
const CHUNK: usize = 4 * 1024 * 1024;
/// Failed tries before a job gives up (the file stays).
const TRIES: u32 = 3;
/// A job that gave up is tried again after this, and one that still waits after it is told.
const AGAIN: i64 = 24 * 60 * 60;
/// Finished jobs are forgotten after this.
const FORGET_AFTER: i64 = 30 * 24 * 60 * 60;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not on the Mac yet.
    Waiting,
    /// On the Mac and checked; the Orbi's copy goes as soon as the Orbi is idle.
    Verified,
    Done,
    /// Given up; the file stays.
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn of(file: &File) -> io::Result<Stamp> {
        let meta = file.metadata()?;
        Ok(Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

/// One file on its way. This is also what the chat can show it from (`name`, `size`, `sha1`,
/// `path` on the Mac `mac`, `state`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Job {
    pub id: String,
    pub bot: String,
    /// The server folder the file lies under, and the way from there.
    base: PathBuf,
    rel: String,
    /// The path as the Orbi named it.
    pub shown: String,
    /// Where it was asked to go.
    pub target: String,
    pub size: u64,
    pub sha1: Option<String>,
    stamp: Option<Stamp>,
    /// The socket name of the Mac that gets it.
    pub mac: Option<String>,
    pub state: State,
    /// Where it lies on the Mac, once checked.
    pub path: Option<String>,
    /// Why it has not arrived, in words for the Orbi.
    pub note: String,
    failures: u32,
    /// The arrival was logged already: a job can be verified more than once.
    told: bool,
    /// The user was told in the chat that it has not arrived.
    warned: bool,
    /// The chat has its card, or needs none.
    #[serde(default)]
    carded: bool,
    retry_at: i64,
    created: i64,
}

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("outgoing")
}

fn link_of(data_dir: &Path, id: &str) -> PathBuf {
    folder(data_dir).join(id)
}

fn now() -> i64 {
    crate::db::now() / 1000
}

fn save(data_dir: &Path, job: &Job) -> io::Result<()> {
    let dir = folder(data_dir);
    let temp = dir.join(format!("{}.tmp", job.id));
    fs::write(&temp, serde_json::to_vec(job)?)?;
    File::open(&temp)?.sync_all()?;
    fs::rename(temp, dir.join(format!("{}.json", job.id)))
}

/// Every job, oldest first.
pub fn jobs(data_dir: &Path) -> Vec<Job> {
    let mut jobs: Vec<Job> = fs::read_dir(folder(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|entry| serde_json::from_slice(&fs::read(entry.path()).ok()?).ok())
        .collect();
    jobs.sort_by(|a, b| (a.created, &a.id).cmp(&(b.created, &b.id)));
    jobs
}

fn job(data_dir: &Path, id: &str) -> Option<Job> {
    serde_json::from_slice(&fs::read(folder(data_dir).join(format!("{id}.json"))).ok()?).ok()
}

// ---- Making a job ---------------------------------------------------------------

/// The folders of an Orbi whose files can be moved: how the Orbi names them, the server folder
/// to walk from, and the way below it. Chat attachments and the Orbi's memory are not among them.
fn roots(app: &App, bot: &str) -> Result<Vec<(PathBuf, PathBuf, String)>, ApiError> {
    let own = app.bot_dir(bot);
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut roots = Vec::new();
    if app.pc.uses_containers() {
        let seen = PathBuf::from(app.pc.sandbox.bot_dir());
        for name in ["workspace", "tmp"] {
            roots.push((seen.join(name), own.clone(), name.to_string()));
        }
    } else if app.pc.has_own_programs() {
        let seen = app.pc.mac.orbi(bot).join("workspace");
        roots.push((seen, own, "workspace".into()));
        let tmp = app.pc.mac.tmp.join(bot);
        roots.push((tmp, app.pc.mac.tmp.clone(), bot.to_string()));
    } else if app.pc.kind == crate::computer::Kind::Local {
        let workspace = PathBuf::from(&app.pc.workspace);
        roots.push((workspace.clone(), real(&workspace), String::new()));
    } else {
        return Err(ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "`mac move` geht auf diesem Computer nicht; nutze `botctl mac push`.",
        ));
    }
    Ok(roots)
}

/// The server folder and the way below it of `shown`, a path as the Orbi sees it.
fn locate(app: &App, bot: &str, shown: &str) -> Result<(PathBuf, String), ApiError> {
    let path = Path::new(shown);
    let outside = || {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "Verschieben geht nur mit Dateien aus deinem Arbeitsordner oder `$TMPDIR` (keine Anhänge aus dem Chat).",
        )
    };
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(outside());
    }
    for (seen, base, below) in roots(app, bot)? {
        let rest = [seen.clone(), seen.canonicalize().unwrap_or(seen)]
            .iter()
            .find_map(|seen| path.strip_prefix(seen).ok().map(Path::to_path_buf));
        let Some(rest) = rest else { continue };
        if rest.as_os_str().is_empty() || rest.iter().any(|part| part == "attachments") {
            return Err(outside());
        }
        let rel = Path::new(&below).join(rest);
        return Ok((base, rel.to_str().ok_or_else(outside)?.to_string()));
    }
    Err(outside())
}

/// The file itself, folder by folder, never through a link.
fn open_source(base: &Path, rel: &str) -> io::Result<(File, File, String)> {
    let (dir, name) = at::parent(base, rel, false)?;
    let file = at::open(&dir, &name, at::O_RDONLY | at::O_NONBLOCK, 0)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    Ok((file, dir, name))
}

/// Where a file goes when the Orbi names no place.
pub fn default_target(orbi: &str, file: &str) -> String {
    let safe: String = orbi
        .chars()
        .map(|c| {
            if "/:\\".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let safe = safe.trim().trim_start_matches('.').trim();
    let safe = if safe.is_empty() { "Orbi" } else { safe };
    format!("~/OrbitBot/{safe}/{file}")
}

/// Makes the job for the file at `shown`, or finds the one that is already there for it. The
/// gates of a push are the caller's.
pub fn create(app: &App, bot: &str, shown: &str, target: &str) -> Result<Job, ApiError> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let data = &app.cfg.data_dir;
    let (base, rel) = locate(app, bot, shown)?;
    let known = jobs(data);
    let same = |job: &&Job| job.bot == bot && job.base == base && job.rel == rel;
    let revive = |job: &Job| -> Result<Job, ApiError> {
        let mut job = job.clone();
        if job.state == State::Failed {
            job.state = State::Waiting;
            (job.failures, job.retry_at, job.note) = (0, 0, String::new());
            save(data, &job).map_err(failed)?;
        }
        Ok(job)
    };
    let Ok((file, dir, name)) = open_source(&base, &rel) else {
        // Already gone: it may have arrived, or the server still holds it.
        for job in known.iter().rev().filter(same) {
            if job.state == State::Done {
                return Ok(job.clone());
            }
            if link_of(data, &job.id).is_file() {
                return revive(job);
            }
        }
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            format!("{shown}: keine normale Datei (Verknüpfungen gehen nicht)."),
        ));
    };
    let stamp = Stamp::of(&file).map_err(failed)?;
    if stamp.size > MAX_MOVE {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Die Datei ist größer als 20 GB.",
        ));
    }
    for job in known.iter().filter(same) {
        let of_this_file = fs::symlink_metadata(link_of(data, &job.id))
            .is_ok_and(|m| m.ino() == stamp.ino && m.dev() == stamp.dev);
        if of_this_file && job.target == target && job.state != State::Done {
            return revive(job);
        }
    }
    fs::create_dir_all(folder(data)).map_err(failed)?;
    let id = format!("{}{}", short_id(), short_id());
    let link = link_of(data, &id);
    at::open_root(&folder(data))
        .and_then(|out| at::link_between(&dir, &name, &out, &id))
        .map_err(failed)?;
    // Another file may have taken the name between the look and the second name.
    let linked = fs::symlink_metadata(&link).map_err(failed)?;
    if !linked.is_file() || linked.ino() != stamp.ino || linked.dev() != stamp.dev {
        let _ = fs::remove_file(&link);
        return Err(ApiError::conflict(
            "changed",
            "Die Datei hat sich gerade geändert.",
        ));
    }
    let job = Job {
        id,
        bot: bot.into(),
        base,
        rel,
        shown: shown.into(),
        target: target.into(),
        size: stamp.size,
        sha1: None,
        stamp: None,
        mac: None,
        state: State::Waiting,
        path: None,
        note: String::new(),
        failures: 0,
        told: false,
        warned: false,
        carded: false,
        retry_at: 0,
        created: now(),
    };
    if let Err(error) = save(data, &job) {
        let _ = fs::remove_file(&link);
        return Err(failed(error));
    }
    Ok(job)
}

fn failed(error: io::Error) -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("Verschieben geht nicht: {error}"),
    )
}

// ---- Doing the jobs -------------------------------------------------------------

/// The servers (by data folder) whose jobs are being done right now: one file at a time.
static RUNNING: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

/// Starts the worker unless it runs. Cheap without jobs; the scheduler calls it every tick.
pub fn kick(app: &Arc<App>) {
    let data = app.cfg.data_dir.clone();
    if !folder(&data).is_dir() || !lock(&RUNNING).insert(data.clone()) {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        run_due(&app).await;
        lock(&RUNNING).remove(&data);
    });
}

/// One pass over every job that is due.
pub async fn run_due(app: &Arc<App>) {
    let data = app.cfg.data_dir.clone();
    for mut job in jobs(&data) {
        if !exists(&data, &job.id) {
            continue;
        }
        if job.state != State::Done {
            let warned = job.warned;
            warn_user(app, &mut job);
            if job.warned != warned {
                keep(&data, &job);
            }
        }
        show_card(app, &data, &mut job);
        if job.retry_at > now() {
            continue;
        }
        if job.state == State::Failed {
            job.state = State::Waiting;
            (job.failures, job.note) = (0, String::new());
        }
        match job.state {
            State::Waiting => {
                let mut job = transfer(app, job).await;
                warn_user(app, &mut job);
                keep(&data, &job);
                if job.state == State::Verified && exists(&data, &job.id) {
                    if !job.told {
                        info!(
                            "mac_move",
                            "Orbi {}: {} bytes are on the Mac", job.bot, job.size
                        );
                        job.told = true;
                        keep(&data, &job);
                    }
                    show_card(app, &data, &mut job);
                    job = release(app, job).await;
                    keep(&data, &job);
                }
            }
            State::Verified => {
                let mut job = release(app, job).await;
                warn_user(app, &mut job);
                keep(&data, &job);
            }
            // Its link went with the file; a failed one stays, it may hold the only copy.
            State::Done if now() - job.created > FORGET_AFTER => {
                let _ = fs::remove_file(folder(&data).join(format!("{}.json", job.id)));
            }
            State::Done | State::Failed => {}
        }
    }
}

/// Held while a job file is rewritten or its names change, so a worker never brings back a job
/// the user cancelled, or deletes a file that is being handed back.
static JOBS: Mutex<()> = Mutex::new(());

fn exists(data: &Path, id: &str) -> bool {
    folder(data).join(format!("{id}.json")).is_file()
}

fn keep(data: &Path, job: &Job) {
    let _one = lock(&JOBS);
    // Cancelled or discarded meanwhile.
    if !exists(data, &job.id) {
        return;
    }
    if let Err(error) = save(data, job) {
        warn!("mac_move", "Could not save the job {}: {error}", job.id);
    }
}

/// Once the file is on the Mac the chat gets exactly one card of it (`result_files::show_moved`),
/// also when that was hours after the Orbi's answer. A card the answer already has counts. Who was
/// told that the file is missing reads above the card that it arrived.
fn show_card(app: &Arc<App>, data: &Path, job: &mut Job) {
    let (false, State::Verified | State::Done, Some(path)) = (job.carded, job.state, &job.path)
    else {
        return;
    };
    let words = if job.warned {
        let name = name_of(job);
        app.tr(
            &format!("„{name}“ ist jetzt auf deinem Mac: [{name}](datei:{path})"),
            &format!("“{name}” is on your Mac now: [{name}](datei:{path})"),
        )
        .to_string()
    } else {
        String::new()
    };
    let size = i64::try_from(job.size).unwrap_or(i64::MAX);
    let gone = app.db.bot(&job.bot).is_none();
    if gone
        || result_files::show_moved(app, &job.bot, path, size, job.created * 1000, &words).is_some()
    {
        job.carded = true;
        keep(data, job);
    }
}

/// Whether the server moved a file of this Orbi to `path` on the Mac since `since` (milliseconds).
pub fn brought(app: &App, bot: &str, path: &str, since: i64) -> bool {
    jobs(&app.cfg.data_dir).iter().any(|job| {
        job.bot == bot
            && (job.created + 1) * 1000 > since
            && matches!(job.state, State::Verified | State::Done)
            && job
                .path
                .as_deref()
                .is_some_and(|p| result_files::same_place(p, path))
    })
}

fn give_up(mut job: Job, why: &str) -> Job {
    job.state = State::Failed;
    job.note = why.into();
    job.retry_at = now() + AGAIN;
    job
}

/// Given up, and no new try on its own: repeating would undo what the user did on the Mac.
fn give_up_for_good(job: Job, why: &str) -> Job {
    Job {
        retry_at: i64::MAX,
        ..give_up(job, why)
    }
}

fn name_of(job: &Job) -> String {
    Path::new(&job.rel)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// A message of the Orbi's chat from the server itself.
fn tell(app: &App, bot: &str, text: &str) {
    if app.db.bot(bot).is_none() {
        return;
    }
    if let Some(message) = app
        .db
        .add_message(bot, "bot", text, None, true, None)
        .report("tell about a file for the Mac")
    {
        app.push_message(&message);
    }
}

/// Makes a file that has not arrived visible: once a message in the chat, and the file back at
/// its place when the work folder lost it meanwhile. Nothing is replaced.
fn warn_user(app: &App, job: &mut Job) {
    let failed = job.state == State::Failed;
    let waits_long = job.state == State::Waiting && now() - job.created >= AGAIN;
    if job.warned || !(failed || waits_long) {
        return;
    }
    let link = link_of(&app.cfg.data_dir, &job.id);
    if failed
        && link.is_file()
        && let Ok((dir, name)) = at::parent(&job.base, &job.rel, true)
        && at::open(&dir, &name, at::O_RDONLY | at::O_NONBLOCK, 0).is_err()
        && let Ok(out) = at::open_root(&folder(&app.cfg.data_dir))
    {
        // Fails on a name that is taken, also by a link.
        let _ = at::link_between(&out, &job.id, &dir, &name);
    }
    let (name, why) = (name_of(job), job.note.clone());
    let again = if job.retry_at == i64::MAX {
        String::new()
    } else {
        app.tr(
            " Ich versuche es von selbst wieder.",
            " I will try again on my own.",
        )
        .to_string()
    };
    let text = format!(
        "{} {why} {}{again}",
        app.tr(
            &format!("„{name}“ ist noch nicht auf deinem Mac."),
            &format!("“{name}” is not on your Mac yet."),
        ),
        app.tr("Die Datei ist nicht gelöscht.", "The file is not deleted."),
    );
    tell(app, &job.bot, &text);
    job.warned = true;
}

fn later(mut job: Job, seconds: i64, why: &str) -> Job {
    job.retry_at = now() + seconds;
    job.note = why.into();
    job
}

fn count(mut job: Job, why: &str) -> Job {
    job.failures += 1;
    job.sha1 = None;
    if job.failures >= TRIES {
        return give_up(job, why);
    }
    later(job, 60, why)
}

fn mac_said(job: Job, error: mac::MacError) -> Job {
    match error {
        mac::MacError::NotConnected => later(job, 0, "Der Mac ist nicht verbunden."),
        mac::MacError::Timeout | mac::MacError::Io(_) => {
            later(job, 0, "Die Verbindung zum Mac ist abgebrochen.")
        }
        mac::MacError::TooLarge => give_up(job, "Die Datei ist zu groß."),
        mac::MacError::Bridge(404, m) if m == "Unknown bridge request" => later(
            job,
            60 * 60,
            "Die OrbitBot-App auf dem Mac ist zu alt dafür; nach ihrem Update geht es weiter.",
        ),
        mac::MacError::Bridge(507, _) => later(job, 10 * 60, "Der Mac ist fast voll."),
        mac::MacError::Bridge(403, m) if mac::is_pause(&m) => later(job, 0, &m),
        // A place that stays closed. Any other 403 (a tunnel that is just being rebuilt) passes.
        mac::MacError::Bridge(403, m)
            if m.starts_with("OrbitBot's own folder") || m.starts_with("Was dort liegt") =>
        {
            give_up(job, &m)
        }
        mac::MacError::Bridge(403, m) => later(job, 60, &m),
        mac::MacError::Bridge(404, m) => give_up(job, &m),
        mac::MacError::Bridge(_, m) => count(job, &m),
    }
}

/// How long the Mac may take to read a file of this size back and answer.
fn patience(size: u64) -> Duration {
    Duration::from_secs(2 * 60 + size / 50_000_000)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

/// The checksum of the file and how it looked, when it did not change while it was read.
fn measure(link: &Path) -> io::Result<(Stamp, Option<String>)> {
    use sha1::Digest;
    let mut file = open_plain(link)?;
    let before = Stamp::of(&file)?;
    let mut sum = sha1::Sha1::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            n => sum.update(&buffer[..n]),
        }
    }
    let after = Stamp::of(&file)?;
    Ok((
        after,
        (before == after).then(|| crate::hex(&sum.finalize())),
    ))
}

async fn send(
    app: &App,
    socket: &str,
    body: &Value,
    limit: Duration,
) -> Result<Value, mac::MacError> {
    mac::pinned(
        &app.cfg.mac_socket_dir,
        socket,
        "/mac/transfer",
        "application/json",
        body.to_string().as_bytes(),
        limit,
    )
    .await
}

/// As far as it gets now: verified, or waiting with the reason, or given up.
async fn transfer(app: &Arc<App>, mut job: Job) -> Job {
    let data = app.cfg.data_dir.clone();
    let link = link_of(&data, &job.id);
    let Ok(stamp) = open_plain(&link).and_then(|file| Stamp::of(&file)) else {
        return give_up(job, "Die Datei ist nicht mehr da.");
    };
    let dir = &app.cfg.mac_socket_dir;
    let socket = match &job.mac {
        Some(socket) => socket.clone(),
        None => match mac::current(dir).await {
            Some(socket) => socket,
            None => return later(job, 0, "Der Mac ist nicht verbunden."),
        },
    };
    if job.sha1.is_none() || job.stamp != Some(stamp) {
        let path = link.clone();
        match blocking(move || measure(&path)).await {
            Some(Ok((stamp, Some(sum)))) => {
                (job.stamp, job.sha1, job.size) = (Some(stamp), Some(sum), stamp.size);
            }
            Some(Ok(_)) => return later(job, 30, "Die Datei wird noch geschrieben."),
            _ => return count(job, "Die Datei lässt sich nicht lesen."),
        }
        if job.size > MAX_MOVE {
            return give_up(job, "Die Datei ist größer als 20 GB.");
        }
        keep(&data, &job);
    }
    // Not into the Brain folder, like a push: there only `botctl brain write` writes.
    let target = job.target.clone();
    let note: &[&str] = if job.target.to_lowercase().ends_with(".md") {
        &[target.as_str()]
    } else {
        &[]
    };
    let guarded = match crate::approvals::mac_path_exists_script(&job.target) {
        Some(check) => crate::refuse_brain_write(app, &check, None, note).await,
        None => crate::refuse_unread_brain_write(app, note),
    };
    if let Err(error) = guarded {
        return give_up(job, &error.error);
    }
    let size = job.size;
    let sum = job.sha1.clone().unwrap_or_default();
    let mut begin = json!({
        "step": "begin", "id": job.id, "path": job.target, "size": size, "sha1": sum,
    });
    // On this Mac the file is on the same disk: the app clones it instead of taking pieces.
    if app.pc.has_own_programs() {
        begin["source"] = json!(link.display().to_string());
    }
    let answer = match send(app, &socket, &begin, patience(size)).await {
        Ok(answer) => answer,
        Err(error) => return mac_said(job, error),
    };
    job.mac = Some(socket.clone());
    keep(&data, &job);
    if answer["done"] == true {
        return verified(job, &answer);
    }
    let Ok(file) = open_plain(&link).map(Arc::new) else {
        return count(job, "Die Datei lässt sich nicht lesen.");
    };
    let mut offset = answer["offset"].as_u64().unwrap_or(0);
    let path = crate::text::percent_encode(&job.target);
    let mut stuck = 0;
    while offset < size {
        if !exists(&data, &job.id) {
            return job;
        }
        let source = file.clone();
        let want = CHUNK.min(usize::try_from(size - offset).unwrap_or(CHUNK));
        let piece = blocking(move || {
            let mut piece = vec![0u8; want];
            source.read_exact_at(&mut piece, offset).map(|()| piece)
        })
        .await;
        let Some(Ok(piece)) = piece else {
            // Shorter than before: it is being rewritten.
            job.sha1 = None;
            return later(
                job,
                30,
                "Die Datei hat sich während der Übertragung geändert.",
            );
        };
        let route = format!(
            "/mac/transfer/chunk?id={}&path={path}&offset={offset}",
            job.id
        );
        let answer = mac::pinned(
            dir,
            &socket,
            &route,
            "application/octet-stream",
            &piece,
            patience(CHUNK as u64),
        )
        .await;
        match answer {
            Ok(answer) => {
                let there = answer["offset"].as_u64().unwrap_or(0);
                stuck = if there > offset { 0 } else { stuck + 1 };
                offset = there;
                if stuck > 2 {
                    return count(job, "Die Übertragung kommt nicht voran.");
                }
            }
            Err(error) => return mac_said(job, error),
        }
    }
    if open_plain(&link).and_then(|file| Stamp::of(&file)).ok() != job.stamp {
        job.sha1 = None;
        return later(
            job,
            30,
            "Die Datei hat sich während der Übertragung geändert.",
        );
    }
    if !exists(&data, &job.id) {
        return job;
    }
    let finish = json!({
        "step": "finish", "id": job.id, "path": job.target, "size": size, "sha1": sum,
    });
    match send(app, &socket, &finish, patience(size)).await {
        Ok(answer) if answer["done"] == true => verified(job, &answer),
        Ok(_) => count(job, "Der Mac hat die Datei nicht bestätigt."),
        Err(error) => mac_said(job, error),
    }
}

fn verified(mut job: Job, answer: &Value) -> Job {
    job.state = State::Verified;
    job.path = answer["path"].as_str().map(String::from);
    (job.note, job.retry_at, job.failures) = (String::new(), 0, 0);
    job
}

/// Removes the Orbi's copy, when the Mac still has the file and the Orbi does not work just now.
async fn release(app: &Arc<App>, mut job: Job) -> Job {
    let data = app.cfg.data_dir.clone();
    if app.is_held_or_busy(&job.bot) {
        return job;
    }
    // Asked again right before deleting: a restart or hours may lie in between.
    let (Some(socket), Some(path)) = (job.mac.clone(), job.path.clone()) else {
        job.state = State::Waiting;
        return job;
    };
    let check = json!({
        "step": "begin", "check": true, "id": job.id, "path": path,
        "size": job.size, "sha1": job.sha1,
    });
    let gone = match send(app, &socket, &check, patience(job.size)).await {
        Ok(answer) => answer["done"] != true,
        // The whole folder went. A drive under /Volumes may only be unplugged: that one is asked again.
        Err(mac::MacError::Bridge(404, why))
            if why.starts_with("Folder not found") && !path.starts_with("/Volumes/") =>
        {
            true
        }
        Err(_) => return later(job, 30, "Zum Aufräumen fehlt der Mac."),
    };
    if gone {
        return give_up_for_good(
            job,
            "Die Kopie auf dem Mac liegt nicht mehr an ihrem Ort; die Datei bleibt beim Orbi.",
        );
    }
    let bot = job.bot.clone();
    let mut remove = job.clone();
    let removed = app.on_idle_computer(&bot, move || {
        let _one = lock(&JOBS);
        if !exists(&data, &remove.id) {
            return Ok(remove);
        }
        remove_copy(&data, &remove).map(|()| remove.state = State::Done)?;
        Ok::<_, io::Error>(remove)
    });
    match removed {
        None => job,
        Some(Ok(done)) => done,
        // Touched since it was checked: look at it again. The same content is found on the Mac.
        Some(Err(error)) if error.kind() == io::ErrorKind::Other => {
            job.state = State::Waiting;
            job.sha1 = None;
            job
        }
        Some(Err(error)) => later(job, 10 * 60, &format!("Nicht gelöscht: {error}")),
    }
}

/// Deletes the file in the work folder and the server's second name. `ErrorKind::Other`: the
/// file is not the one that was checked any more, nothing was deleted.
fn remove_copy(data: &Path, job: &Job) -> io::Result<()> {
    let link = link_of(data, &job.id);
    let kept = open_plain(&link)?;
    if Some(Stamp::of(&kept)?) != job.stamp {
        return Err(io::Error::other("changed"));
    }
    let ino = kept.metadata()?.ino();
    let out = at::open_root(&folder(data))?;
    let aside = format!("{}.src", job.id);
    // Left by a stop between the two steps below.
    if fs::symlink_metadata(folder(data).join(&aside)).is_ok_and(|m| m.ino() == ino) {
        at::unlink(&out, &aside)?;
    }
    // Gone, moved or replaced meanwhile: only the second name goes then, the newer file stays.
    if let Ok((source, dir, name)) = open_source(&job.base, &job.rel)
        && source.metadata()?.ino() == ino
    {
        // Out of the Orbi's reach first, then looked at again, then deleted.
        at::rename_between(&dir, &name, &out, &aside)?;
        if fs::symlink_metadata(folder(data).join(&aside))?.ino() != ino {
            // Another file took the name in that instant: it goes back, without replacing.
            at::link_between(&out, &aside, &dir, &name)?;
            at::unlink(&out, &aside)?;
            return Err(io::Error::other("changed"));
        }
        at::unlink(&out, &aside)?;
    }
    fs::remove_file(link)
}

// ---- What the user decides about a file that has not arrived ------------------------

/// The moves that are not finished, for the settings. `orbi` is null once the Orbi is deleted.
/// With `only`, those of that Orbi.
pub fn pending(app: &App, only: Option<&str>) -> Vec<Value> {
    jobs(&app.cfg.data_dir)
        .into_iter()
        .filter(|job| job.state != State::Done && only.is_none_or(|bot| job.bot == bot))
        .map(|job| {
            json!({
                "id": job.id, "orbi": app.db.bot(&job.bot).map(|bot| bot.name),
                "name": name_of(&job), "size": job.size, "state": job.state, "note": job.note,
            })
        })
        .collect()
}

fn open_job(data: &Path, id: &str) -> Result<Job, ApiError> {
    Some(id)
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .and_then(|id| job(data, id))
        .filter(|job| job.state != State::Done)
        .ok_or_else(no_job)
}

fn no_job() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "Diese Übertragung gibt es nicht mehr.",
    )
}

/// An Orbi decides only about its own moves: another's, also a deleted one's, is not there for it.
pub fn need_own(app: &App, bot: &str, id: &str) -> Result<(), ApiError> {
    if open_job(&app.cfg.data_dir, id)?.bot == bot {
        return Ok(());
    }
    Err(no_job())
}

/// Tries now. For a deleted Orbi this is "save the file on the Mac".
pub fn retry(app: &Arc<App>, id: &str) -> Result<(), ApiError> {
    let data = &app.cfg.data_dir;
    {
        let _one = lock(&JOBS);
        let mut job = open_job(data, id)?;
        if job.state == State::Failed {
            job.state = State::Waiting;
        }
        (job.failures, job.retry_at, job.note) = (0, 0, String::new());
        // The Mac that was asked first may be gone for good: the one connected now takes it. Before
        // a deletion the pin stays, the check there depends on it.
        if job.state != State::Verified {
            (job.mac, job.path) = (None, None);
        }
        save(data, &job).map_err(failed)?;
    }
    kick(app);
    Ok(())
}

/// Stops a move; the file stays with the Orbi. Returns the name it has there.
pub fn cancel(app: &App, id: &str) -> Result<String, ApiError> {
    let data = &app.cfg.data_dir;
    let _one = lock(&JOBS);
    let job = open_job(data, id)?;
    if app.db.bot(&job.bot).is_none() {
        return Err(ApiError::conflict(
            "orbi_gone",
            "Diesen Orbi gibt es nicht mehr.",
        ));
    }
    let (base, rel) = keep_place(app, &job);
    let kept = hand_back(data, &job, &base, &rel).map_err(failed)?;
    drop_job(data, &job.id).map_err(failed)?;
    Ok(kept)
}

/// Removes the file of a deleted Orbi, after the user confirmed it. Never while the Orbi lives.
pub fn discard(app: &App, id: &str) -> Result<(), ApiError> {
    let data = &app.cfg.data_dir;
    let _one = lock(&JOBS);
    let job = open_job(data, id)?;
    if app.db.bot(&job.bot).is_some() {
        return Err(ApiError::conflict(
            "orbi_there",
            "Die Datei gehört einem Orbi und wird nicht gelöscht.",
        ));
    }
    drop_job(data, &job.id).map_err(failed)
}

/// Where a cancelled file stays. `$TMPDIR` is tidied when the disk is short, so a file from there
/// goes into the work folder.
fn keep_place(app: &App, job: &Job) -> (PathBuf, String) {
    let rel = Path::new(&job.rel);
    let from_tmp = if app.pc.uses_containers() {
        rel.strip_prefix("tmp")
            .ok()
            .map(|rest| (job.base.clone(), rest))
    } else if app.pc.has_own_programs() && job.base == app.pc.mac.tmp {
        let rest = rel.strip_prefix(&job.bot).ok();
        rest.map(|rest| (app.bot_dir(&job.bot), rest))
    } else {
        None
    };
    from_tmp.map_or_else(
        || (job.base.clone(), job.rel.clone()),
        |(base, rest)| {
            let rel = Path::new("workspace").join(rest);
            (base, rel.to_string_lossy().into_owned())
        },
    )
}

/// Makes sure the Orbi's folder holds the file the server holds, without replacing anything:
/// at `rel` below `base`, or beside it under a numbered name.
fn hand_back(data: &Path, job: &Job, base: &Path, rel: &str) -> io::Result<String> {
    let link = link_of(data, &job.id);
    let ino = match open_plain(&link) {
        Ok(kept) => kept.metadata()?.ino(),
        // Nothing is held, so nothing can get lost.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(name_of(job)),
        Err(error) => return Err(error),
    };
    // Walked without following links: a folder swapped for one does not count.
    let there = |rel: &str| {
        open_source(base, rel).is_ok_and(|(file, ..)| file.metadata().is_ok_and(|m| m.ino() == ino))
    };
    // The opened folder takes the file: a folder swapped for a link meanwhile leads nowhere.
    let (dir, _) = at::parent(base, rel, true)?;
    let out = at::open_root(&folder(data))?;
    let wanted = Path::new(rel);
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let ext = wanted
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    for n in 1..100 {
        let candidate = if n == 1 {
            rel.to_string()
        } else {
            wanted
                .with_file_name(format!("{stem} {n}{ext}"))
                .to_string_lossy()
                .into_owned()
        };
        let name = Path::new(&candidate)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let linked = there(&candidate)
            || match at::link_between(&out, &job.id, &dir, &name) {
                Ok(()) if there(&candidate) => true,
                Ok(()) => return Err(io::Error::other("the folder changed")),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
                Err(error) => return Err(error),
            };
        if linked {
            return Ok(name);
        }
    }
    Err(io::Error::other("no free name"))
}

/// Forgets a job and the server's second name.
fn drop_job(data: &Path, id: &str) -> io::Result<()> {
    let gone = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    // `.src` is left only by a stop in the middle of `remove_copy`. It goes only as a further name of
    // the held file, never as the only name of another one.
    let aside = folder(data).join(format!("{id}.src"));
    let ino = |path: &Path| fs::symlink_metadata(path).map(|m| m.ino()).ok();
    if ino(&aside).is_some() && ino(&aside) == ino(&link_of(data, id)) {
        fs::remove_file(aside)?;
    }
    gone(fs::remove_file(link_of(data, id)))?;
    gone(fs::remove_file(folder(data).join(format!("{id}.json"))))
}

/// What `botctl mac move` says about a job.
pub fn answer(job: &Job) -> Value {
    let on_mac = job.path.as_deref().unwrap_or(&job.target);
    let message = match job.state {
        State::Verified | State::Done => {
            let after = if job.state == State::Done {
                "Deine Kopie ist gelöscht."
            } else {
                "Deine Kopie räumt der Server nach deinem Auftrag weg; lösch sie nicht selbst."
            };
            format!(
                "Auf dem Mac gespeichert und geprüft: {on_mac} ({} Bytes). {after}",
                job.size
            )
        }
        State::Waiting => {
            let why = if job.note.is_empty() {
                "Die Übertragung läuft."
            } else {
                &job.note
            };
            format!(
                "Noch nicht auf dem Mac: {why} Der Server macht allein weiter, auch nach deinem Auftrag, und löscht deine Kopie erst nach der Prüfung. Ziel: {on_mac}. Sag nicht, die Datei liege schon dort."
            )
        }
        State::Failed => format!("Nicht übertragen: {} Die Datei bleibt bei dir.", job.note),
    };
    json!({ "state": job.state, "path": job.path, "message": message })
}

/// Waits a while for the job, as long as something is happening.
pub async fn wait(app: &Arc<App>, id: &str, at_most: Duration) -> Option<Job> {
    let until = tokio::time::Instant::now() + at_most;
    loop {
        let job = job(&app.cfg.data_dir, id)?;
        let waits = job.state == State::Waiting && job.note.is_empty();
        if !waits || tokio::time::Instant::now() >= until {
            return Some(job);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[cfg(test)]
#[path = "mac_move_tests.rs"]
mod tests;
