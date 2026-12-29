//! "Open with" for an attachment of the server UI (ADR 25): the app fetches the file itself from
//! the server behind the tunnel, saves it in its own cache folder, and asks macOS which apps open
//! it. The page only ever names an attachment id and an entry of the app list this module handed
//! out before. It never sends a path, an app of its own choosing or a command.
//!
//! Only the Rust standard library and tools every Mac has: `osascript` (the app list through
//! `NSWorkspace`), `open` and `qlmanage` (a thumbnail).

use crate::folder::Folder;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The server's own upload limit (`attachments::MAX_BYTES`).
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
const MAX_APPS: usize = 30;
const MAX_NAME: usize = 120;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(10);
/// Kinds "Open with" offers apps for (a positive list, ADR 25): office and iWork, PDF, pictures, audio and video, plain
/// text. Everything else (scripts of any language, apps, installers, disk images, shortcuts, profiles, HTML and SVG ...)
/// only gets "show in Finder": an app macOS lists for it (a script launcher, an interpreter) would run it.
const OPENABLE: [&str; 43] = [
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pages", "numbers", "key", "rtf", "odt", "ods",
    "odp", "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp",
    "avif", "mp4", "mov", "m4v", "webm", "mkv", "avi", "mp3", "m4a", "wav", "aac", "flac", "aiff",
    "txt", "md", "markdown", "csv", "tsv", "json",
];
/// Documents for which the files grid can request a Quick Look thumbnail.
const THUMBNAILABLE: [&str; 14] = [
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pages", "numbers", "key", "rtf", "odt", "ods",
    "odp", "pdf",
];
/// Folders of fetched files nobody touched for this long are removed (the next "Open with" fetches again).
pub const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// The app list handed out is remembered for at most this many files.
const MAX_KNOWN: usize = 200;

/// An app that can open the file, as macOS names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct App {
    pub name: String,
    pub path: String,
    pub default: bool,
    /// The app's icon as a small PNG `data:` URL, or none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// What the page asked for: show the file in Finder, or open it with one app of the list.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    Finder(PathBuf),
    App { app: String, file: PathBuf },
}

impl Choice {
    pub fn file(&self) -> &Path {
        match self {
            Self::Finder(file) | Self::App { file, .. } => file,
        }
    }
}

struct Entry {
    file: PathBuf,
    apps: Vec<App>,
    blocked: bool,
}

/// The files this app fetched and the app lists it handed out, by attachment id.
#[derive(Default)]
pub struct Known {
    entries: Mutex<HashMap<String, Entry>>,
    /// One lock per attachment id: two calls for the same file (a thumbnail and "Open with") take turns fetching it.
    locks: Mutex<HashMap<String, std::sync::Arc<Mutex<()>>>>,
    swept: std::sync::atomic::AtomicBool,
}

/// An attachment id: what the server makes (lowercase hex, also with dashes), nothing that can be a path.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
}

/// A file name that is safe as one path part: no `/`, `\`, `:` or control characters, no leading
/// dots, at most 120 characters (the extension stays), never empty.
pub fn clean_name(raw: &str) -> String {
    let mapped: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Dots and spaces in any order (". .x"): all of them go, so the name is never "." (the folder itself) or hidden.
    let trimmed = mapped
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    let name = if trimmed.chars().count() > MAX_NAME {
        match trimmed.rsplit_once('.') {
            Some((stem, ext)) if (1..=12).contains(&ext.chars().count()) => {
                let keep = MAX_NAME - ext.chars().count() - 1;
                format!("{}.{ext}", stem.chars().take(keep).collect::<String>())
            }
            _ => trimmed.chars().take(MAX_NAME).collect(),
        }
    } else {
        trimmed.to_string()
    };
    if name.is_empty() || name == ".." {
        "file".into()
    } else {
        name
    }
}

fn extension_in(name: &str, list: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| list.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Whether this kind of file only gets "show in Finder": everything not on the positive list.
pub fn blocked(name: &str) -> bool {
    !extension_in(name, &OPENABLE)
}

/// Whether the preview window may ask for a Quick Look thumbnail of this kind of file.
pub fn thumbnailable(name: &str) -> bool {
    extension_in(name, &THUMBNAILABLE)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(byte) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name from `filename*=UTF-8''…` of a Content-Disposition header, else the plain `filename`.
fn disposition_name(value: &str) -> Option<String> {
    let find = |key: &str| {
        value
            .split(';')
            .map(str::trim)
            .find_map(|part| part.strip_prefix(key))
    };
    if let Some(encoded) = find("filename*=") {
        let encoded = encoded.split_once("''").map_or(encoded, |(_, rest)| rest);
        return Some(percent_decode(encoded));
    }
    find("filename=").map(|plain| plain.trim_matches('"').to_string())
}

/// The cookie the server accepts its login key in (`COOKIE` in the server's `login.rs`).
pub const LOGIN_COOKIE: &str = "orbitbot_login";

const LOGIN_NEEDED: &str = "Der Server verlangt eine Anmeldung. Starte OrbitBot neu. Fragt es dann nach dem Schlüssel des Servers, füge ihn ein.";

/// A JSON answer of the server, asked through the tunnel like the window asks it.
pub fn get_json(port: u16, path: &str, login: Option<&str>) -> Result<serde_json::Value, String> {
    const MOST: u64 = 4 * 1024 * 1024;
    let failed = |_| "Der Server ist nicht erreichbar".to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(failed)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let login = login
        .map(|key| format!("Cookie: {LOGIN_COOKIE}={key}\r\n"))
        .unwrap_or_default();
    // HTTP/1.0: the answer comes in one piece and ends with the connection.
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n{login}Connection: close\r\n\r\n"
    )
    .map_err(failed)?;
    let mut response = Vec::new();
    stream
        .take(MOST)
        .read_to_end(&mut response)
        .map_err(failed)?;
    json_body(&response).ok_or_else(|| "Die Antwort des Servers ist nicht lesbar".into())
}

fn json_body(response: &[u8]) -> Option<serde_json::Value> {
    let split = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let status = response[..split].split(|b| *b == b' ').nth(1)?;
    (status == b"200").then(|| serde_json::from_slice(&response[split + 4..]).ok())?
}

/// `GET /api/attachments/{id}` on the tunnel's local port. Only status 200 counts; at most
/// [`MAX_BYTES`]. Returns the file name from the headers and the bytes. `login` is the server's
/// login key (ADR 35), sent like the window sends it.
pub fn fetch(port: u16, id: &str, login: Option<&str>) -> Result<(String, Vec<u8>), String> {
    if !valid_id(id) {
        return Err("Ungültige Datei-ID".into());
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|_| "Der Server ist nicht erreichbar".to_string())?;
    let _ = stream.set_read_timeout(Some(FETCH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let login = login
        .map(|key| format!("Cookie: {LOGIN_COOKIE}={key}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "GET /api/attachments/{id} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n{login}Connection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| "Der Server ist nicht erreichbar".to_string())?;
    let mut response = Vec::new();
    let read = stream
        .take((MAX_BYTES + 16 * 1024 + 1) as u64)
        .read_to_end(&mut response)
        .map_err(|_| "Die Datei konnte nicht geladen werden".to_string())?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or("Die Antwort des Servers ist unvollständig")?;
    let head = String::from_utf8_lossy(&response[..split]).into_owned();
    let mut lines = head.lines();
    let status = lines.next().unwrap_or_default();
    if status.split_whitespace().nth(1) != Some("200") {
        return Err(match status.split_whitespace().nth(1) {
            Some("401") => LOGIN_NEEDED.into(),
            Some("404") => "Die Datei gibt es nicht mehr".into(),
            _ => "Der Server hat die Datei nicht geliefert".into(),
        });
    }
    let header = |key: &str| {
        lines.clone().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case(key)
                .then(|| value.trim().to_string())
        })
    };
    if header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
        return Err("Die Antwort des Servers wird nicht unterstützt".into());
    }
    let body = response.split_off(split + 4);
    if body.len() > MAX_BYTES || read > MAX_BYTES + head.len() + 4 + 16 * 1024 {
        return Err("Die Datei ist größer als 25 MB".into());
    }
    if let Some(length) = header("content-length").and_then(|value| value.parse::<usize>().ok())
        && length != body.len()
    {
        return Err("Die Übertragung der Datei wurde unterbrochen".into());
    }
    let name = header("content-disposition")
        .and_then(|value| disposition_name(&value))
        .unwrap_or_default();
    Ok((clean_name(&name), body))
}

/// Why a download failed, as a sentence in the language of the app. The errors of [`fetch`] are German,
/// like those of every command.
pub fn reason(error: &str, english: bool) -> String {
    let text = match error {
        _ if !english => error,
        "Der Server ist nicht verbunden" => "The server is not connected",
        "Der Server ist nicht erreichbar" => "The server cannot be reached",
        "Die Datei konnte nicht geladen werden" => "The file could not be loaded",
        "Die Antwort des Servers ist unvollständig" => "The answer of the server is incomplete",
        "Die Antwort des Servers wird nicht unterstützt" => {
            "The answer of the server is not supported"
        }
        "Die Datei gibt es nicht mehr" => "The file no longer exists",
        "Der Server hat die Datei nicht geliefert" => "The server did not deliver the file",
        "Die Datei ist größer als 25 MB" => "The file is larger than 25 MB",
        "Die Übertragung der Datei wurde unterbrochen" => {
            "The transfer of the file was interrupted"
        }
        "Ungültige Datei-ID" => "The file ID is not valid",
        "Der Server ist nicht bekannt" => "The server is not known",
        "Interner Fehler" => "Internal error",
        "Der Ordner für die Datei ist kein normaler Ordner" => {
            "The folder for the file is not a normal folder"
        }
        "Die Datei konnte nicht als heruntergeladen markiert werden" => {
            "The file could not be marked as downloaded"
        }
        "Die App-Liste von macOS ist nicht lesbar" => "The app list of macOS cannot be read",
        "macOS gibt keine App-Liste" => "macOS gives no app list",
        "Der Pfad der Datei ist nicht eindeutig" => "The path of the file is ambiguous",
        "Zu dieser Datei gibt es noch keine App-Liste" => "There is no app list for this file yet",
        "Diese App steht nicht in der Liste für die Datei" => {
            "This app is not in the list for the file"
        }
        "Die Datei konnte nicht geöffnet werden" => "The file could not be opened",
        GONE => "The file is no longer where the Orbi put it",
        "An diesem Ort öffnet OrbitBot keine Dateien" => {
            "OrbitBot does not open files in this place"
        }
        "Das ist nur eine Verknüpfung, OrbitBot öffnet sie nicht" => {
            "This is only a link, OrbitBot does not open it"
        }
        _ if error.starts_with("OrbitBot darf diesen Ordner nicht lesen") => {
            "OrbitBot may not read this folder. Allow it in System Settings under “Privacy & Security”"
        }
        _ if error.starts_with("Der Ordner für die Datei fehlt: ") => {
            "The folder for the file is missing"
        }
        _ if error.starts_with("Die Datei konnte nicht gespeichert werden: ") => {
            "The file could not be saved. Check whether your Mac has free storage"
        }
        _ if error == LOGIN_NEEDED => {
            "The server asks for a login. Restart OrbitBot. If it then asks for the server’s key, paste it."
        }
        other => other,
    };
    format!("{}.", text.trim_end_matches('.'))
}

/// The file of an attachment id that is already on disk: the one the `.saved` note names (never a link). It stays the one
/// the user may have edited with "Open with"; it is never fetched again over it. Other files in the folder (a lock file
/// like `~$bericht.docx` that Word leaves, a "Save as" next to it) are never taken for it. A folder from before the note
/// carried the name (or without a note) counts only when it holds exactly one regular file.
pub fn existing(base: &Path, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let folder = base.join(id);
    if let Some(name) = saved_name(&folder) {
        let file = folder.join(&name);
        return fs::symlink_metadata(&file)
            .is_ok_and(|meta| meta.is_file())
            .then_some(file);
    }
    let mut files = fs::read_dir(&folder)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    let only = files.next()?;
    files.next().is_none().then(|| only.path())
}

/// The note `.saved` of a folder: the stamp line and, since the name is kept, the name of the saved file.
fn read_saved(folder: &Path) -> Option<(String, Option<String>)> {
    let text = fs::read_to_string(folder.join(STAMP)).ok()?;
    let (stamp, name) = match text.split_once('\n') {
        Some((stamp, name)) => (stamp, Some(name)),
        None => (text.as_str(), None),
    };
    Some((
        stamp.to_string(),
        name.filter(|name| !name.is_empty() && clean_name(name) == *name)
            .map(str::to_string),
    ))
}

fn saved_name(folder: &Path) -> Option<String> {
    read_saved(folder)?.1
}

/// Marks the copy of `id` as used just now: [`sweep`] measures its age from the last use, not from the first save.
pub fn touch(base: &Path, id: &str) {
    if !valid_id(id) {
        return;
    }
    touch_folder(&base.join(id));
}

/// [`touch`] for a file that was handed out before: the note sits next to it.
pub fn touch_file(file: &Path) {
    if let Some(folder) = file.parent() {
        touch_folder(folder);
    }
}

fn touch_folder(folder: &Path) {
    if let Ok(note) = Folder::open(folder).and_then(|folder| {
        folder.read(STAMP.as_ref())?;
        folder.write(STAMP.as_ref())
    }) {
        let _ = note.set_modified(std::time::SystemTime::now());
    }
}

/// Writes `bytes` to `base/<id>/<name>`: the folder 0700, the file 0600, nothing followed through a link. The bytes go to a
/// temporary file first (with the quarantine mark), which is then linked to the final name only when nothing is there:
/// a file that already exists (maybe edited in another app) is never replaced, a half-written file never shows up.
pub fn store(base: &Path, id: &str, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("Ungültige Datei-ID".into());
    }
    let name = clean_name(name);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(base)
        .map_err(|error| format!("Der Ordner für die Datei fehlt: {error}"))?;
    let folder = Folder::open(base)
        .and_then(|base| base.inner_or_make(id.as_ref()))
        .map_err(|_| "Der Ordner für die Datei ist kein normaler Ordner")?;
    let file = base.join(id).join(&name);
    let own = OsStr::new(&name);
    if folder.has(own) {
        if folder.read(own).is_ok() {
            return Ok(file);
        }
        folder.remove(own).map_err(|error| error.to_string())?; // a link or the like: never followed, replaced
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let part = std::ffi::OsString::from(format!(
        ".part-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let note = |folder: &Folder| {
        let stamp = folder.read(own).ok().and_then(|file| stamp_of(&file));
        let _ = folder.remove(STAMP.as_ref());
        folder
            .create_new(STAMP.as_ref(), 0o600)?
            .write_all(format!("{}\n{name}", stamp.unwrap_or_default()).as_bytes())
    };
    let written = (|| -> Result<(), String> {
        let mut out = folder
            .create_new(&part, 0o600)
            .map_err(|error| format!("Die Datei konnte nicht gespeichert werden: {error}"))?;
        out.write_all(bytes)
            .map_err(|error| format!("Die Datei konnte nicht gespeichert werden: {error}"))?;
        quarantine(&out)?;
        match folder.link(&part, own) {
            Ok(()) => {
                // What the file looked like when saved and its name: only a copy that still looks so is ever swept away.
                note(&folder).map_err(|error| {
                    let _ = folder.remove(own); // no note, no sweep: better no copy than one nobody cleans up
                    format!("Die Datei konnte nicht gespeichert werden: {error}")
                })
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Another call (or an older run) put a file there first. When the folder has no note yet, write one for the
                // bytes just fetched: a copy that still looks like them is swept later, an edited one stays. Never an error.
                if saved_name(&base.join(id)).is_none() {
                    let _ = note(&folder);
                }
                Ok(())
            }
            Err(error) => Err(format!(
                "Die Datei konnte nicht gespeichert werden: {error}"
            )),
        }
    })();
    let _ = folder.remove(&part);
    written.map(|()| file)
}

/// The attachment a download link of the server UI names: `/api/attachments/{id}` on the tunnel's port, nothing else.
pub fn download_id(url: &tauri::Url, port: Option<u16>) -> Option<String> {
    if crate::access::caller(url, port) != Some(crate::access::Caller::Server) {
        return None;
    }
    let id = url.path().strip_prefix("/api/attachments/")?;
    valid_id(id).then(|| id.to_string())
}

/// Saves a downloaded file in `folder` under its own name, or "name (1).ext" and so on: a file that is
/// there already is never replaced. It gets the quarantine mark first and is not kept half-written.
pub fn save_new(folder: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let name = clean_name(name);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (name.as_str(), String::new()),
    };
    let at = Folder::open(folder).map_err(|error| error.to_string())?;
    for number in 0..1000 {
        let name = match number {
            0 => name.clone(),
            _ => format!("{stem} ({number}){extension}"),
        };
        let mut out = match at.create_new(name.as_ref(), 0o666) {
            Ok(out) => out,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        };
        let written =
            quarantine(&out).and_then(|()| out.write_all(bytes).map_err(|error| error.to_string()));
        if written.is_err() {
            let _ = at.remove(name.as_ref());
        }
        return written.map(|()| folder.join(name));
    }
    Err("Kein freier Name für die Datei".into())
}

/// Size and modification second of a file, as the sidecar `.saved` keeps them.
fn stamp_of(file: &File) -> Option<String> {
    let meta = file.metadata().ok()?;
    let seconds = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{} {seconds}", meta.len()))
}

const STAMP: &str = ".saved";

/// The quarantine mark, so macOS itself warns before it runs anything downloaded. Without it the file is not kept.
fn quarantine(file: &File) -> Result<(), String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let mark = format!("0081;{stamp:x};OrbitBot;");
    crate::folder::set_attribute(file, c"com.apple.quarantine", &mark)
        .map_err(|_| "Die Datei konnte nicht als heruntergeladen markiert werden".into())
}

/// Removes the folders of files nobody used for `keep` (and left-over thumbnail folders). The age counts from the last
/// "Open with" or preview ([`touch`]). A file that no longer looks as it was saved (edited in another app, even when that
/// app replaced it) stays. A folder whose id is being fetched or opened right now is skipped. Called once per run of the app.
pub fn sweep(base: &Path, keep: Duration, known: &Known) {
    sweep_in(base, "", keep, known);
}

/// The cache of one server lives in a folder `s<16 hex>` ([`server_key`]); copies from before that sit directly in `base`.
pub fn server_key(target: &str) -> String {
    let hash = target
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("s{hash:016x}")
}

fn is_server_key(name: &str) -> bool {
    name.len() == 17 && name.starts_with('s') && name[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn sweep_in(base: &Path, prefix: &str, keep: Duration, known: &Known) {
    // Deleted is only from this folder, wherever its path leads meanwhile.
    let (Ok(entries), Ok(at)) = (fs::read_dir(base), Folder::open(base)) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".thumb") {
            let stale = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|time| {
                    now.duration_since(time)
                        .is_ok_and(|age| age > TOOL_TIMEOUT * 6)
                });
            if stale {
                let _ = at.remove_tree(name.as_ref(), base);
            }
            continue;
        }
        if prefix.is_empty()
            && is_server_key(&name)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            sweep_in(&path, &name, keep, known);
            continue;
        }
        if !valid_id(&name) || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        // Take the turn of this id: a call for it that is in the middle of using the copy is never undercut.
        let lock = known.lock_for(&if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        });
        let Ok(_turn) = lock.try_lock() else {
            continue;
        };
        let Some(file) = existing(base, &name) else {
            continue;
        };
        let untouched = read_saved(&path).is_some_and(|(saved, _)| {
            File::open(&file).is_ok_and(|file| Some(saved) == stamp_of(&file))
        });
        let old = fs::metadata(path.join(STAMP))
            .and_then(|meta| meta.modified())
            .is_ok_and(|used| now.duration_since(used).is_ok_and(|age| age > keep));
        if untouched && old {
            let _ = at.remove_tree(name.as_ref(), base);
        }
    }
}

/// Where the files go: `~/Library/Caches/<app id>/files`. No permission prompt, unlike Downloads. macOS clears
/// caches only when space runs short, so [`sweep`] removes old untouched copies.
pub fn cache_dir(app_id: &str) -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not available")?;
    Ok(PathBuf::from(home)
        .join("Library/Caches")
        .join(app_id)
        .join("files"))
}

/// Where Quick Look puts its pictures, next to the files. Commands of Orbis cannot write into it
/// (`bridge.rs`), so no link there leads the picture elsewhere.
pub const PREVIEWS: &str = "previews";

pub fn previews_dir(app_id: &str) -> Result<PathBuf, String> {
    Ok(cache_dir(app_id)?.with_file_name(PREVIEWS))
}

/// Runs a tool and gives its output, or an error after `limit` (the tool is killed).
pub fn run(command: &mut Command, limit: Duration) -> Result<Vec<u8>, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = reader.join().unwrap_or_default();
                return if status.success() {
                    Ok(out)
                } else {
                    Err(format!("exit {status}"))
                };
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(40)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timeout".into());
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

/// The text of the script is fixed; the file path goes in only as `argv[0]`. macOS also lists apps that
/// are not really installed (copies in build folders, the Trash, mounted disk images, helpers inside
/// other apps): only apps that exist in a programs folder are kept, each name once, with its icon.
const APPS_SCRIPT: &str = r#"ObjC.import('AppKit');
function icon(workspace, path) {
  try {
    const big = workspace.iconForFile(path), small = $.NSImage.alloc.initWithSize($.NSMakeSize(32, 32));
    small.lockFocus;
    big.drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, 32, 32), $.NSZeroRect, 2, 1);
    small.unlockFocus;
    const png = $.NSBitmapImageRep.imageRepWithData(small.TIFFRepresentation).representationUsingTypeProperties(4, $());
    return 'data:image/png;base64,' + ObjC.unwrap(png.base64EncodedStringWithOptions(0));
  } catch (e) { return null; }
}
function run(argv) {
  const workspace = $.NSWorkspace.sharedWorkspace, url = $.NSURL.fileURLWithPath(argv[0]);
  const files = $.NSFileManager.defaultManager, home = ObjC.unwrap($.NSHomeDirectory());
  const roots = ['/Applications/', '/System/Applications/', '/System/Library/CoreServices/', home + '/Applications/'];
  const out = [], seen = {};
  const add = (item, isDefault) => {
    if (!item || item.isNil()) return;
    const path = ObjC.unwrap(item.path);
    if (!path || !roots.some(root => path.startsWith(root)) || path.slice(0, -4).includes('.app/') || !files.fileExistsAtPath(path)) return;
    const name = ObjC.unwrap(item.lastPathComponent).replace(/\.app$/, '');
    if (seen[name]) return;
    seen[name] = true;
    out.push({ name: name, path: path, default: isDefault, icon: icon(workspace, path) });
  };
  add(workspace.URLForApplicationToOpenURL(url), true);
  const all = workspace.URLsForApplicationsToOpenURL(url);
  for (let i = 0; all && i < all.count; i++) add(all.objectAtIndex(i), false);
  return JSON.stringify(out);
}"#;

/// Kinds an original on the Mac is opened as (ADR 43). Originals get no quarantine mark, so the old
/// macro formats and OpenDocument files are only shown in Finder.
const OPEN_IN_PLACE_NOT: [&str; 6] = ["doc", "xls", "ppt", "odt", "ods", "odp"];

pub fn opens_in_place(name: &str) -> bool {
    !blocked(name) && !extension_in(name, &OPEN_IN_PLACE_NOT)
}

const GONE: &str = "Die Datei liegt nicht mehr dort, wo der Orbi sie abgelegt hat";

/// Where the server says the original of a card lies (`GET /api/attachments/{id}/original`).
pub fn original(port: u16, id: &str, login: Option<&str>) -> Result<String, String> {
    if !valid_id(id) {
        return Err("Ungültige Datei-ID".into());
    }
    let answer = get_json(port, &format!("/api/attachments/{id}/original"), login)?;
    answer["path"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "Die Antwort des Servers ist nicht lesbar".into())
}

/// The app's own check of an original, whatever the server said: inside the home folder, not in a
/// hidden folder or in `Library` (the cloud folders excepted), no link anywhere on the way and a
/// regular file. Nothing is followed.
pub fn check_original(path: &str, home: &Path) -> Result<PathBuf, String> {
    const ELSEWHERE: &str = "An diesem Ort öffnet OrbitBot keine Dateien";
    let file = Path::new(path);
    let inside = file.strip_prefix(home).map_err(|_| ELSEWHERE.to_string())?;
    let parts: Vec<&str> = inside
        .components()
        .map(|part| match part {
            std::path::Component::Normal(name) => name.to_str().ok_or(ELSEWHERE),
            _ => Err(ELSEWHERE),
        })
        .collect::<Result<_, _>>()?;
    let cloud = parts.len() > 1 && matches!(parts[1], "Mobile Documents" | "CloudStorage");
    if parts.is_empty()
        || parts.iter().any(|part| part.starts_with('.'))
        || parts
            .iter()
            .enumerate()
            .any(|(at, part)| part.eq_ignore_ascii_case("Library") && !(at == 0 && cloud))
    {
        return Err(ELSEWHERE.into());
    }
    let mut walked = home.to_path_buf();
    let mut last = None;
    for part in &parts {
        walked.push(part);
        let meta = fs::symlink_metadata(&walked).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "OrbitBot darf diesen Ordner nicht lesen. Erlaube es in den Systemeinstellungen unter „Datenschutz & Sicherheit“"
                }
                _ => GONE,
            }
            .to_string()
        })?;
        if meta.file_type().is_symlink() {
            return Err("Das ist nur eine Verknüpfung, OrbitBot öffnet sie nicht".into());
        }
        last = Some(meta);
    }
    if !last.is_some_and(|meta| meta.is_file()) {
        return Err(GONE.into());
    }
    Ok(walked)
}

/// The link schemes of the map apps the place card knows (`LINKS` in `core/map-apps.js`), Apple Maps first.
pub const MAP_SCHEMES: &[&str] = &[
    "maps",
    "comgooglemaps",
    "waze",
    "om",
    "citymapper",
    "here-route",
    "magicearth",
];

/// Takes the schemes as arguments and gives the app macOS opens each of them with. Fixed text, like [`APPS_SCRIPT`].
const MAP_APPS_SCRIPT: &str = r#"ObjC.import('AppKit');
function icon(workspace, path) {
  try {
    const bitmap = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(null, 64, 64, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
    $.NSGraphicsContext.saveGraphicsState;
    $.NSGraphicsContext.setCurrentContext($.NSGraphicsContext.graphicsContextWithBitmapImageRep(bitmap));
    workspace.iconForFile(path).drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, 64, 64), $.NSZeroRect, 2, 1);
    $.NSGraphicsContext.restoreGraphicsState;
    return 'data:image/png;base64,' + ObjC.unwrap(bitmap.representationUsingTypeProperties(4, $()).base64EncodedStringWithOptions(0));
  } catch (e) { return null; }
}
function run(schemes) {
  const workspace = $.NSWorkspace.sharedWorkspace, files = $.NSFileManager.defaultManager, out = [];
  for (const scheme of schemes) {
    const app = workspace.URLForApplicationToOpenURL($.NSURL.URLWithString(scheme + '://x'));
    if (!app || app.isNil()) continue;
    const path = ObjC.unwrap(app.path);
    const name = ObjC.unwrap(files.displayNameAtPath(path)).replace(/\.app$/, '');
    out.push({ scheme: scheme, name: name, path: path, icon: icon(workspace, path) });
  }
  return JSON.stringify(out);
}"#;

/// A map app of this Mac as the page gets it: the scheme it opens, its name and its icon.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct MapApp {
    pub scheme: String,
    pub name: String,
    pub icon: Option<String>,
}

/// Reads the script's JSON: known schemes of apps that are really installed, each once.
pub fn parse_map_apps(json: &str, home: &str) -> Result<Vec<MapApp>, String> {
    #[derive(serde::Deserialize)]
    struct Raw {
        scheme: String,
        name: String,
        path: String,
        #[serde(default)]
        icon: Option<String>,
    }
    let raw: Vec<Raw> = serde_json::from_str(json.trim())
        .map_err(|_| "Die App-Liste von macOS ist nicht lesbar".to_string())?;
    let mut seen = std::collections::HashSet::new();
    Ok(raw
        .into_iter()
        .filter(|app| {
            MAP_SCHEMES.contains(&app.scheme.as_str())
                && installed_path(&app.path, home)
                && seen.insert(app.scheme.clone())
        })
        .map(|app| MapApp {
            scheme: app.scheme,
            name: app.name.chars().take(80).collect(),
            icon: app.icon.filter(|icon| valid_icon(icon)),
        })
        .collect())
}

/// The map apps of this Mac.
pub fn map_apps() -> Result<Vec<MapApp>, String> {
    let mut command = Command::new("/usr/bin/osascript");
    command
        .args(["-l", "JavaScript", "-e", MAP_APPS_SCRIPT])
        .args(MAP_SCHEMES);
    let out =
        run(&mut command, TOOL_TIMEOUT).map_err(|_| "macOS gibt keine App-Liste".to_string())?;
    let home = std::env::var("HOME").unwrap_or_default();
    parse_map_apps(&String::from_utf8_lossy(&out), &home)
}

/// True for an app in a programs folder (`/Applications`, `/System/Applications`, the system's
/// own apps, `~/Applications`), not for a helper inside another app or a copy anywhere else.
fn installed_path(path: &str, home: &str) -> bool {
    let roots = [
        "/Applications/".to_string(),
        "/System/Applications/".to_string(),
        "/System/Library/CoreServices/".to_string(),
        format!("{}/Applications/", home.trim_end_matches('/')),
    ];
    path.ends_with(".app")
        && !path.contains("/../")
        && !path.contains("/.Trash/")
        && !path[..path.len() - 4].contains(".app/")
        && roots.iter().any(|root| path.starts_with(root.as_str()))
}

/// A small PNG as `data:` URL, nothing else (it goes into an `<img>` of the page).
pub fn valid_icon(icon: &str) -> bool {
    icon.len() <= 200_000
        && icon
            .strip_prefix("data:image/png;base64,")
            .is_some_and(|data| {
                !data.is_empty()
                    && data
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
            })
}

/// Reads the script's JSON: only installed apps (see [`installed_path`]), each name once, the default
/// app first, at most 30. `home` is the user's home folder.
pub fn parse_apps(json: &str, home: &str) -> Result<Vec<App>, String> {
    #[derive(serde::Deserialize)]
    struct Raw {
        name: String,
        path: String,
        #[serde(default)]
        default: bool,
        #[serde(default)]
        icon: Option<String>,
    }
    let raw: Vec<Raw> = serde_json::from_str(json.trim())
        .map_err(|_| "Die App-Liste von macOS ist nicht lesbar".to_string())?;
    let mut names = std::collections::HashSet::new();
    let mut apps: Vec<App> = raw
        .into_iter()
        .filter(|app| installed_path(&app.path, home) && names.insert(app.name.clone()))
        .map(|app| App {
            name: app.name.chars().take(80).collect(),
            path: app.path,
            default: app.default,
            icon: app.icon.filter(|icon| valid_icon(icon)),
        })
        .collect();
    apps.sort_by_key(|app| !app.default); // stable: the default app first, macOS's order after it
    apps.truncate(MAX_APPS);
    Ok(apps)
}

/// The apps macOS offers for `file`, the default one first.
pub fn apps_for(file: &Path) -> Result<Vec<App>, String> {
    if !file.is_absolute() {
        return Err("Der Pfad der Datei ist nicht eindeutig".into());
    }
    let mut command = Command::new("/usr/bin/osascript");
    command
        .args(["-l", "JavaScript", "-e", APPS_SCRIPT])
        .arg(file); // an absolute path (the cache folder), so it can never read as an option
    let out =
        run(&mut command, TOOL_TIMEOUT).map_err(|_| "macOS gibt keine App-Liste".to_string())?;
    let home = std::env::var("HOME").unwrap_or_default();
    Ok(parse_apps(&String::from_utf8_lossy(&out), &home)?
        .into_iter()
        .filter(|app| Path::new(&app.path).is_dir()) // really there right now
        .collect())
}

impl Known {
    /// The lock of an attachment id; hold it while fetching and saving the file.
    pub fn lock_for(&self, id: &str) -> std::sync::Arc<Mutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locks.len() > 4 * MAX_KNOWN {
            locks.retain(|_, lock| std::sync::Arc::strong_count(lock) > 1); // none is held: forget them
        }
        locks.entry(id.to_string()).or_default().clone()
    }

    /// True once per run of the app: the moment to [`sweep`] the cache folder.
    pub fn first_sweep(&self) -> bool {
        !self.swept.swap(true, std::sync::atomic::Ordering::Relaxed)
    }

    /// Remembers the file and the app list handed to the page.
    /// `key` is the server folder name ([`server_key`]): an equal id on another server is another file.
    pub fn remember(&self, key: &str, id: &str, file: PathBuf, apps: Vec<App>, blocked: bool) {
        let id = &format!("{key}/{id}");
        if let Ok(mut known) = self.entries.lock() {
            if known.len() >= MAX_KNOWN && !known.contains_key(id) {
                known.clear(); // a long session: the lists are handed out again on the next "Open with"
            }
            known.insert(
                id.to_string(),
                Entry {
                    file,
                    apps,
                    blocked,
                },
            );
        }
    }

    /// Checks a request of the page: `app` is `"finder"` or exactly the path of an app of the list handed
    /// out for this id. Anything else (an id without a list, another path, a blocked kind of file with an app) is refused.
    pub fn choose(&self, key: &str, id: &str, app: &str) -> Result<Choice, String> {
        if !valid_id(id) {
            return Err("Ungültige Datei-ID".into());
        }
        let id = &format!("{key}/{id}");
        let known = self
            .entries
            .lock()
            .map_err(|_| "Interner Fehler".to_string())?;
        let entry = known
            .get(id)
            .filter(|entry| entry.file.is_file())
            .ok_or("Zu dieser Datei gibt es noch keine App-Liste")?;
        if app == "finder" {
            return Ok(Choice::Finder(entry.file.clone()));
        }
        if entry.blocked || !entry.apps.iter().any(|known| known.path == app) {
            return Err("Diese App steht nicht in der Liste für die Datei".into());
        }
        Ok(Choice::App {
            app: app.to_string(),
            file: entry.file.clone(),
        })
    }
}

/// Opens or shows the file. Arguments go to `open` as separate values; the paths are absolute, so none reads as an option.
pub fn perform(choice: &Choice) -> Result<(), String> {
    let (Choice::Finder(file) | Choice::App { file, .. }) = choice;
    if !file.is_absolute() {
        return Err("Der Pfad der Datei ist nicht eindeutig".into());
    }
    let mut command = Command::new("/usr/bin/open");
    match choice {
        Choice::Finder(file) => command.arg("-R").arg(file),
        Choice::App { app, file } => command.arg("-a").arg(app).arg(file),
    };
    run(&mut command, TOOL_TIMEOUT)
        .map(|_| ())
        .map_err(|_| "Die Datei konnte nicht geöffnet werden".into())
}

/// A PNG thumbnail from Quick Look (`qlmanage -t`), the same picture Finder shows.
pub fn thumbnail(file: &Path, scratch: &Path) -> Result<Vec<u8>, String> {
    if !file.is_absolute() {
        return Err("Der Pfad der Datei ist nicht eindeutig".into());
    }
    let _ = fs::remove_dir_all(scratch);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(scratch)
        .map_err(|error| error.to_string())?;
    let mut command = Command::new("/usr/bin/qlmanage");
    command
        .args(["-t", "-s", "1200", "-o"])
        .arg(scratch)
        .arg(file); // an absolute path, so it can never read as an option
    let result = run(&mut command, TOOL_TIMEOUT).and_then(|_| {
        let name = file.file_name().ok_or("no name")?.to_os_string();
        let mut png = name;
        png.push(".png");
        fs::read(scratch.join(png)).map_err(|error| error.to_string())
    });
    let _ = fs::remove_dir_all(scratch);
    result.map_err(|_| "Für diese Datei gibt es kein Vorschaubild".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn every_video_kind_of_a_card_opens() {
        for name in ["a.mp4", "a.mov", "a.m4v", "a.webm", "a.MKV", "a.avi"] {
            assert!(!blocked(name) && opens_in_place(name), "{name}");
        }
    }

    #[test]
    fn an_original_is_opened_only_as_a_plain_document_inside_the_home() {
        let home = std::env::temp_dir().join(format!("ob-original-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let docs = home.join("Documents/Aktuell /26:27");
        fs::create_dir_all(&docs).unwrap();
        let home = fs::canonicalize(&home).unwrap();
        let docs = home.join("Documents/Aktuell /26:27");
        let file = docs.join("Plan (1).pptx");
        fs::write(&file, "x").unwrap();
        let ok = |path: &Path| check_original(path.to_str().unwrap(), &home);
        assert_eq!(ok(&file).unwrap(), file);
        std::os::unix::fs::symlink(&file, docs.join("link.pptx")).unwrap();
        std::os::unix::fs::symlink(&docs, home.join("Kurz")).unwrap();
        fs::create_dir_all(home.join(".ssh")).unwrap();
        fs::write(home.join(".ssh/a.pdf"), "x").unwrap();
        fs::create_dir_all(home.join("Library/x")).unwrap();
        fs::write(home.join("Library/x/a.pdf"), "x").unwrap();
        let cloud = home.join("Library/Mobile Documents");
        fs::create_dir_all(&cloud).unwrap();
        fs::write(cloud.join("a.pdf"), "x").unwrap();
        assert!(ok(&cloud.join("a.pdf")).is_ok());
        for bad in [
            docs.join("link.pptx"),
            home.join("Kurz/Plan (1).pptx"),
            home.join(".ssh/a.pdf"),
            home.join("Library/x/a.pdf"),
            docs.join("fehlt.pdf"),
            docs.clone(),
            docs.join("../26:27/Plan (1).pptx"),
            PathBuf::from("/etc/hosts"),
        ] {
            assert!(ok(&bad).is_err(), "{}", bad.display());
        }
        // A file swapped for a link after the card was made is refused.
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(home.join(".ssh/a.pdf"), &file).unwrap();
        assert!(ok(&file).is_err());
        for name in [
            "a.command",
            "a.app",
            "a.sh",
            "a.doc",
            "a.xls",
            "a.html",
            "a.docm",
        ] {
            assert!(!opens_in_place(name), "{name}");
        }
        assert!(opens_in_place("a.pptx") && opens_in_place("Film.MP4"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn only_server_made_ids_pass() {
        assert!(valid_id("0a1b2c3d"));
        assert!(valid_id("123e4567-e89b-12d3-a456-426614174000"));
        for bad in [
            "",
            "../x",
            "a/b",
            "A1B2",
            "x y",
            "..",
            "a%2fb",
            &"a".repeat(41),
        ] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn only_attachments_of_the_own_server_are_downloaded() {
        let id = |url: &str, port| download_id(&url.parse().unwrap(), port);
        let own = "http://127.0.0.1:7420/api/attachments/0a1b2c3d";
        assert_eq!(id(own, Some(7420)).as_deref(), Some("0a1b2c3d"));
        assert_eq!(id(own, Some(7421)), None);
        assert_eq!(id(own, None), None);
        for bad in [
            "https://127.0.0.1:7420/api/attachments/0a1b2c3d",
            "http://example.com/api/attachments/0a1b2c3d",
            "tauri://localhost/api/attachments/0a1b2c3d",
            "http://127.0.0.1:7420/api/state",
            "http://127.0.0.1:7420/api/attachments/",
            "http://127.0.0.1:7420/api/attachments/0a/content",
            "http://127.0.0.1:7420/api/attachments/..%2f0a",
        ] {
            assert_eq!(id(bad, Some(7420)), None, "{bad}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_download_keeps_what_is_there_and_is_quarantined() {
        let dir = std::env::temp_dir().join(format!("orbitbot-download-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let first = save_new(&dir, "Plan.md", b"one").unwrap();
        let second = save_new(&dir, "Plan.md", b"two").unwrap();
        assert_eq!(first, dir.join("Plan.md"));
        assert_eq!(second, dir.join("Plan (1).md"));
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        assert_eq!(
            save_new(&dir, "../.zshrc", b"x").unwrap(),
            dir.join("_.zshrc")
        );
        let mark = Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&second)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&mark.stdout).contains("OrbitBot"));
        assert!(save_new(&dir.join("missing"), "a.txt", b"x").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_become_one_safe_path_part() {
        assert_eq!(clean_name("Bericht Q3.docx"), "Bericht Q3.docx");
        assert_eq!(clean_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(clean_name("a/b\\c:d"), "a_b_c_d");
        assert_eq!(clean_name("x\u{0}y\ny"), "x_y_y");
        assert_eq!(clean_name(".hidden"), "hidden");
        assert_eq!(clean_name("..."), "file");
        assert_eq!(clean_name(""), "file");
        assert_eq!(clean_name(".."), "file");
        let long = format!("{}.pdf", "ä".repeat(300));
        let cleaned = clean_name(&long);
        assert_eq!(cleaned.chars().count(), 120);
        assert!(cleaned.ends_with(".pdf"));
        assert!(!clean_name("../../x").contains('/'));
        // Dots and spaces in turns: never the folder itself (".") and never a hidden name.
        assert_eq!(clean_name(". ."), "file");
        assert_eq!(clean_name(" . . "), "file");
        assert_eq!(clean_name(". .bashrc"), "bashrc");
        for raw in [". .", ". . x", " .\t.x", ". ..", ".\u{3000}.pdf"] {
            let name = clean_name(raw);
            assert!(
                !name.starts_with('.') && name != "." && !name.is_empty(),
                "{raw:?} -> {name:?}"
            );
            assert_eq!(clean_name(&name), name, "stable: {raw:?}");
        }
    }

    #[test]
    fn only_listed_kinds_get_an_app_list() {
        for name in [
            "a.docx", "b.PDF", "c.png", "d.mp4", "e.txt", "f.pages", "g.csv", "h.json", "i.m4a",
        ] {
            assert!(!blocked(name), "{name}");
        }
        // Anything an app or interpreter macOS lists would run: scripts, apps, installers, images of disks, profiles,
        // HTML and SVG (a browser runs them), and a file without a kind.
        for name in [
            "a.app",
            "B.COMMAND",
            "x.sh",
            "x.py",
            "x.pyw",
            "x.pl",
            "x.rb",
            "x.php",
            "x.bash",
            "x.csh",
            "x.ksh",
            "x.tcsh",
            "x.fish",
            "x.js",
            "x.jnlp",
            "x.mobileconfig",
            "x.img",
            "x.iso",
            "x.sparseimage",
            "p.pkg",
            "d.dmg",
            "l.webloc",
            "s.scpt",
            "k.shortcut",
            "x.html",
            "x.svg",
            "x.jar",
            "x.exe",
            "noext",
            "x.tar.gz",
        ] {
            assert!(blocked(name), "{name}");
        }
    }

    #[test]
    fn only_office_files_and_pdfs_get_a_thumbnail() {
        for name in ["a.docx", "b.XLSX", "c.pages", "d.key", "d.pdf"] {
            assert!(thumbnailable(name), "{name}");
        }
        for name in ["a.html", "b.svg", "c.png", "e.txt", "noext"] {
            assert!(!thumbnailable(name), "{name}");
        }
    }

    #[test]
    fn the_ids_the_server_makes_pass() {
        // `short_id()` of the server: 4 random bytes as lowercase hex (crates/server/src/main.rs, tested there too).
        for id in ["00000000", "a3f09c1e", "ffffffff", "0123abcd"] {
            assert!(valid_id(id), "{id}");
        }
    }

    #[test]
    fn the_name_comes_from_the_header() {
        let value = "attachment; filename=\"Bild__.png\"; filename*=UTF-8''Bild%20%E2%99%A5.png";
        assert_eq!(disposition_name(value).as_deref(), Some("Bild ♥.png"));
        assert_eq!(
            disposition_name("inline; filename=\"a.txt\"").as_deref(),
            Some("a.txt")
        );
    }

    /// Answers one request with `response`.
    fn serve(response: Vec<u8>) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Some(Ok(mut stream)) = listener.incoming().next() {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(&response);
            }
        });
        port
    }

    #[test]
    fn fetch_reads_the_file_and_its_name() {
        let port = serve(
            b"HTTP/1.0 200 OK\r\nContent-Disposition: inline; filename*=UTF-8''Zahlen%20Q3.csv\r\nContent-Length: 3\r\n\r\na,b"
                .to_vec(),
        );
        let (name, bytes) = fetch(port, "0a1b2c3d", None).unwrap();
        assert_eq!(name, "Zahlen Q3.csv");
        assert_eq!(bytes, b"a,b");
    }

    #[test]
    fn fetch_signs_in_with_the_key_of_the_server() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 1024];
            let size = stream.read(&mut buffer).unwrap();
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\nx");
            String::from_utf8_lossy(&buffer[..size]).into_owned()
        });
        fetch(port, "0a1b2c3d", Some("ab12")).unwrap();
        let request = server.join().unwrap();
        assert!(
            request.contains("\r\nCookie: orbitbot_login=ab12\r\n"),
            "{request}"
        );
    }

    #[test]
    fn fetch_refuses_a_cut_off_transfer() {
        let port = serve(b"HTTP/1.0 200 OK\r\nContent-Length: 10\r\n\r\nabc".to_vec());
        assert!(
            fetch(port, "0a1b2c3d", None)
                .unwrap_err()
                .contains("unterbrochen")
        );
    }

    #[test]
    fn fetch_fails_on_anything_but_200_and_on_bad_ids() {
        let port = serve(b"HTTP/1.0 404 Not Found\r\n\r\nno".to_vec());
        assert!(
            fetch(port, "0a1b2c3d", None)
                .unwrap_err()
                .contains("nicht mehr")
        );
        let port = serve(b"HTTP/1.0 401 Unauthorized\r\n\r\n".to_vec());
        let error = fetch(port, "0a1b2c3d", None).unwrap_err();
        // Not every key can be read by the app itself: it must not promise that.
        assert!(
            error.contains("Schlüssel des Servers") && !error.contains("selbst"),
            "{error}"
        );
        assert!(fetch(1, "../x", None).is_err());
    }

    #[test]
    fn a_failed_download_gives_its_reason_in_both_languages() {
        let mut large = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
        large.extend(std::iter::repeat_n(b'x', MAX_BYTES + 10));
        let mut errors = vec![
            "Der Server ist nicht verbunden".to_string(), // main.rs
            "Die Datei konnte nicht geladen werden".to_string(),
            fetch(1, "0a1b2c3d", None).unwrap_err(),
            fetch(1, "../x", None).unwrap_err(),
            // "Open with" (fetch_file, store, apps_for, choose, perform)
            "Der Server ist nicht bekannt".into(),
            "Interner Fehler".into(),
            "Die App-Liste von macOS ist nicht lesbar".into(),
            "macOS gibt keine App-Liste".into(),
            "Der Pfad der Datei ist nicht eindeutig".into(),
            "Zu dieser Datei gibt es noch keine App-Liste".into(),
            "Diese App steht nicht in der Liste für die Datei".into(),
            "Die Datei konnte nicht geöffnet werden".into(),
            "Die Datei konnte nicht als heruntergeladen markiert werden".into(),
            "Der Ordner für die Datei ist kein normaler Ordner".into(),
            "Der Ordner für die Datei fehlt: No such file or directory".into(),
            "Die Datei konnte nicht gespeichert werden: No space left on device".into(),
        ];
        for answer in [
            &b"HTTP/1.0 404 Not Found\r\n\r\n"[..],
            b"HTTP/1.0 401 Unauthorized\r\n\r\n",
            b"HTTP/1.0 500 Error\r\n\r\n",
            b"HTTP/1.0 200 OK\r\nContent-Length: 10\r\n\r\nabc",
            b"HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"HTTP/1.0 200 OK\r\n",
            &large,
        ] {
            errors.push(fetch(serve(answer.to_vec()), "0a1b2c3d", None).unwrap_err());
        }
        let mut seen = std::collections::HashSet::new();
        for error in errors {
            let (german, english) = (reason(&error, false), reason(&error, true));
            assert_eq!(german.trim_end_matches('.'), error.trim_end_matches('.'));
            assert_ne!(german, english);
            assert!(german.ends_with('.') && english.ends_with('.'));
            assert!(seen.insert(english), "{error}: said twice");
        }
    }

    #[test]
    fn fetch_refuses_a_file_over_25_mb() {
        let mut response = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
        response.extend(std::iter::repeat_n(b'x', MAX_BYTES + 10));
        let port = serve(response);
        assert!(fetch(port, "0a1b2c3d", None).unwrap_err().contains("25 MB"));
    }

    #[test]
    fn store_makes_private_files_and_never_follows_a_link() {
        let base = std::env::temp_dir().join(format!("orbitbot-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = store(&base, "0a1b2c3d", "../evil.txt", b"hello").unwrap();
        assert_eq!(file, base.join("0a1b2c3d").join("_evil.txt"));
        assert_eq!(fs::read(&file).unwrap(), b"hello");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(base.join("0a1b2c3d"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        // A link planted at the target is replaced, the file it pointed to stays as it was.
        let secret = base.join("secret");
        fs::write(&secret, "keep").unwrap();
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&secret, &file).unwrap();
        let again = store(&base, "0a1b2c3d", "../evil.txt", b"new").unwrap();
        assert_eq!(fs::read(&secret).unwrap(), b"keep");
        assert_eq!(fs::read(&again).unwrap(), b"new");
        assert!(store(&base, "../x", "a", b"").is_err());
        // No half-written leftovers stay in the folder.
        let left: Vec<_> = fs::read_dir(base.join("0a1b2c3d"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".part"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_copy_edited_in_another_app_is_never_replaced() {
        let base = std::env::temp_dir().join(format!("orbitbot-edited-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = store(&base, "0a1b2c3d", "bericht.docx", b"from the server").unwrap();
        assert_eq!(existing(&base, "0a1b2c3d").as_deref(), Some(file.as_path()));
        fs::write(&file, "my edits").unwrap(); // Pages saved
        // A later store (a restarted app, a second call) keeps the edits and does not need the server's bytes.
        let again = store(&base, "0a1b2c3d", "bericht.docx", b"from the server").unwrap();
        assert_eq!(again, file);
        assert_eq!(fs::read(&file).unwrap(), b"my edits");
        assert!(existing(&base, "deadbeef").is_none());
        assert!(existing(&base, "../x").is_none());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sweep_removes_old_untouched_copies_and_keeps_edited_ones() {
        let base = std::env::temp_dir().join(format!("orbitbot-sweep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        store(&base, "aaaa1111", "a.docx", b"one").unwrap();
        let edited = store(&base, "bbbb2222", "b.docx", b"two").unwrap();
        fs::write(&edited, "edited and longer").unwrap();
        fs::create_dir_all(base.join("cccc3333.thumb")).unwrap();
        sweep(&base, Duration::from_secs(3600), &Known::default()); // nothing is an hour old yet
        assert!(base.join("aaaa1111/a.docx").exists());
        assert!(base.join("bbbb2222/b.docx").exists());
        sweep(&base, Duration::ZERO, &Known::default()); // everything counts as old
        assert!(!base.join("aaaa1111").exists(), "untouched copy goes");
        assert!(base.join("bbbb2222/b.docx").exists(), "edited copy stays");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_second_file_in_the_folder_is_never_taken_for_the_copy() {
        let base = std::env::temp_dir().join(format!("orbitbot-two-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = store(&base, "0a1b2c3d", "bericht.docx", b"doc").unwrap();
        let folder = base.join("0a1b2c3d");
        for _ in 0..20 {
            fs::write(folder.join("~$bericht.docx"), "lock").unwrap(); // Word's lock file
            fs::write(folder.join("bericht kopie.docx"), "save as").unwrap();
            assert_eq!(existing(&base, "0a1b2c3d").as_deref(), Some(file.as_path()));
            fs::remove_file(folder.join("~$bericht.docx")).unwrap();
            fs::remove_file(folder.join("bericht kopie.docx")).unwrap();
        }
        // Without a note, two files are ambiguous: none is taken (the app fetches again); one alone still counts.
        fs::remove_file(folder.join(STAMP)).unwrap();
        assert_eq!(existing(&base, "0a1b2c3d").as_deref(), Some(file.as_path()));
        fs::write(folder.join("~$bericht.docx"), "lock").unwrap();
        assert!(existing(&base, "0a1b2c3d").is_none());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn using_a_copy_keeps_it_out_of_the_sweep_and_a_busy_id_is_skipped() {
        let base = std::env::temp_dir().join(format!("orbitbot-used-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        store(&base, "aaaa1111", "a.docx", b"one").unwrap();
        store(&base, "bbbb2222", "b.docx", b"two").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        touch(&base, "aaaa1111"); // opened again just now
        let known = Known::default();
        let busy = known.lock_for("bbbb2222");
        let _turn = busy.lock().unwrap(); // another call is using this id right now
        sweep(&base, Duration::from_millis(600), &known);
        assert!(base.join("aaaa1111/a.docx").exists(), "recently used stays");
        assert!(
            base.join("bbbb2222/b.docx").exists(),
            "a busy id is skipped"
        );
        drop(_turn);
        sweep(&base, Duration::from_millis(600), &known);
        assert!(!base.join("bbbb2222").exists(), "idle old copy goes");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn each_server_has_its_own_cache_folder_and_the_sweep_reaches_it() {
        let one = server_key("root@one.example");
        assert_ne!(one, server_key("root@two.example"));
        assert_eq!(one, server_key("root@one.example"));
        assert!(is_server_key(&one) && !valid_id(&one));
        let root = std::env::temp_dir().join(format!("orbitbot-srv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        store(&root.join(&one), "aaaa1111", "a.docx", b"one").unwrap();
        assert!(existing(&root.join(server_key("root@two.example")), "aaaa1111").is_none());
        std::thread::sleep(Duration::from_millis(1200));
        sweep(&root, Duration::from_millis(600), &Known::default());
        assert!(!root.join(&one).join("aaaa1111").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn touching_by_file_renews_the_copy() {
        let base = std::env::temp_dir().join(format!("orbitbot-tf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = store(&base, "aaaa1111", "a.docx", b"one").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        touch_file(&file);
        sweep(&base, Duration::from_millis(600), &Known::default());
        assert!(file.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_lists_apps_and_the_saved_file_carries_the_quarantine_mark() {
        let base = std::env::temp_dir().join(format!("orbitbot-mac-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let file = store(&base, "0a1b2c3d", "notiz.txt", b"hello").unwrap();
        let mark = Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(mark.status.success(), "no quarantine mark");
        assert!(String::from_utf8_lossy(&mark.stdout).starts_with("0081;"));
        // The exact command line `apps_for` uses: the list must not come back empty for a text file.
        let apps = apps_for(&file).unwrap();
        assert!(!apps.is_empty(), "osascript gave no app");
        assert!(apps.iter().all(|app| app.path.ends_with(".app")));
        assert!(apps_for(Path::new("notiz.txt")).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn the_app_list_is_read_default_first_and_capped() {
        let json = r#"[{"name":"TextEdit","path":"/System/Applications/TextEdit.app","default":false},
            {"name":"Pages","path":"/Applications/Pages.app","default":true},
            {"name":"Evil","path":"relative/Evil.app","default":false},
            {"name":"NotApp","path":"/bin/sh","default":false}]"#;
        let apps = parse_apps(json, "/Users/me").unwrap();
        assert_eq!(
            apps.iter().map(|app| app.name.as_str()).collect::<Vec<_>>(),
            ["Pages", "TextEdit"]
        );
        assert!(apps[0].default);
        assert!(parse_apps("nonsense", "/Users/me").is_err());
        let many: Vec<String> = (0..50)
            .map(|i| format!(r#"{{"name":"A{i}","path":"/Applications/A{i}.app"}}"#))
            .collect();
        assert_eq!(
            parse_apps(&format!("[{}]", many.join(",")), "/Users/me")
                .unwrap()
                .len(),
            30
        );
    }

    #[test]
    fn only_installed_apps_are_listed_once_with_a_checked_icon() {
        let json = r#"[
            {"name":"Word","path":"/Applications/Microsoft Word.app","default":true,"icon":"data:image/png;base64,iVBORw0KGgo="},
            {"name":"Word","path":"/Volumes/Office/Microsoft Word.app"},
            {"name":"OrbitBot","path":"/Users/me/Projekte/OrbitBot/target/release/bundle/macos/OrbitBot.app"},
            {"name":"Old","path":"/Users/me/.Trash/Old.app"},
            {"name":"Helper","path":"/Applications/Xcode.app/Contents/Applications/Helper.app"},
            {"name":"Mine","path":"/Users/me/Applications/Mine.app","icon":"javascript:alert(1)"},
            {"name":"Finder","path":"/System/Library/CoreServices/Finder.app"},
            {"name":"Preview","path":"/System/Applications/Preview.app"}]"#;
        let apps = parse_apps(json, "/Users/me").unwrap();
        assert_eq!(
            apps.iter().map(|app| app.name.as_str()).collect::<Vec<_>>(),
            ["Word", "Mine", "Finder", "Preview"]
        );
        assert_eq!(apps[0].path, "/Applications/Microsoft Word.app");
        assert!(apps[0].icon.is_some());
        assert!(
            apps[1].icon.is_none(),
            "only a PNG data: URL goes to the page"
        );
    }

    fn known_with(file: &Path, blocked: bool) -> Known {
        let known = Known::default();
        let apps = vec![App {
            name: "Pages".into(),
            path: "/Applications/Pages.app".into(),
            default: true,
            icon: None,
        }];
        known.remember("s1", "0a1b2c3d", file.to_path_buf(), apps, blocked);
        known
    }

    #[test]
    fn the_page_can_only_pick_what_the_app_handed_out() {
        let dir = std::env::temp_dir().join(format!("orbitbot-known-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.docx");
        fs::write(&file, "x").unwrap();
        let known = known_with(&file, false);
        assert_eq!(
            known
                .choose("s1", "0a1b2c3d", "/Applications/Pages.app")
                .unwrap(),
            Choice::App {
                app: "/Applications/Pages.app".into(),
                file: file.clone()
            }
        );
        assert_eq!(
            known.choose("s1", "0a1b2c3d", "finder").unwrap(),
            Choice::Finder(file.clone())
        );
        // An app that was not in the list, a path, a command.
        for bad in [
            "/Applications/Safari.app",
            "/bin/sh",
            "Pages",
            "",
            "/Applications/Pages.app/../../bin/sh",
        ] {
            assert!(known.choose("s1", "0a1b2c3d", bad).is_err(), "{bad}");
        }
        // An id without a list, and an invalid id.
        assert!(known.choose("s1", "deadbeef", "finder").is_err());
        assert!(known.choose("s1", "../x", "finder").is_err());
        // A blocked kind of file only goes to Finder.
        let blocked_file = known_with(&file, true);
        assert!(
            blocked_file
                .choose("s1", "0a1b2c3d", "/Applications/Pages.app")
                .is_err()
        );
        assert!(blocked_file.choose("s1", "0a1b2c3d", "finder").is_ok());
        // The file is gone: nothing is offered any more.
        fs::remove_file(&file).unwrap();
        assert!(known.choose("s1", "0a1b2c3d", "finder").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_installed_apps_for_known_schemes_are_offered_as_map_apps() {
        let json = r#"[
            {"scheme":"maps","name":"Karten","path":"/System/Applications/Maps.app","icon":"data:image/png;base64,iVBORw0KGgo="},
            {"scheme":"maps","name":"Karten 2","path":"/Applications/Maps.app"},
            {"scheme":"waze","name":"Waze","path":"/Users/u/Downloads/Waze.app"},
            {"scheme":"shell","name":"Böse","path":"/Applications/Evil.app"},
            {"scheme":"om","name":"Organic Maps","path":"/Applications/Organic Maps.app","icon":"javascript:1"}
        ]"#;
        let apps = parse_map_apps(json, "/Users/u").unwrap();
        assert_eq!(
            apps,
            [
                MapApp {
                    scheme: "maps".into(),
                    name: "Karten".into(),
                    icon: Some("data:image/png;base64,iVBORw0KGgo=".into())
                },
                MapApp {
                    scheme: "om".into(),
                    name: "Organic Maps".into(),
                    icon: None
                }
            ]
        );
        assert!(parse_map_apps("nope", "/Users/u").is_err());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn macos_knows_its_own_maps_app() {
        let apps = map_apps().unwrap();
        assert_eq!(apps[0].scheme, "maps");
        assert!(apps[0].icon.is_some());
    }
}
