//! Large files of an Orbi on their way to the Mac (`botctl mac move`), in pieces that can go on
//! after a break. `begin` says how much is there already, `chunk` adds one piece, `finish` reads
//! the whole part back from the disk and compares size and checksum before the file gets its name.
//! Nothing is ever replaced. The server deletes the Orbi's copy only after `finish` said yes.

use super::{Access, Failure, Head, PAUSED_TEXT, Starts, expand};
use crate::folder::{Folder, settle};
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// The server sends 4 MiB; anything above this is not its piece.
const MAX_CHUNK: usize = 8 * 1024 * 1024;
/// Same ceiling as the server's (`mac_move::MAX_MOVE`).
const MAX_SIZE: u64 = 20_000_000_000;
/// What a transfer leaves free on the Mac, like `mac push`. Small files always pass.
const KEEP_FREE: u64 = 5 * 1024 * 1024 * 1024;
const SMALL: u64 = 10 * 1024 * 1024;
/// How many numbered names (`Film 2.mp4`) are tried beside a name that is taken.
const NAMES: u32 = 99;
const O_NOFOLLOW: i32 = 0x100;
const ENOSPC: i32 = 28;

struct Target {
    /// The checked folder: every file below is reached from it, whatever its path leads to meanwhile.
    folder: Folder,
    /// The file the server asked for, by the true path of the folder.
    path: PathBuf,
    part: OsString,
}

/// The same places as `mac write` (without the card for places that start later: a move never goes
/// there), and a part file named after the job, so a later connection finds it again.
fn target(access: &Access, path: &str, id: &str, make: bool) -> Result<Target, Failure> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Invalid transfer id".into());
    }
    let path = expand(path)?;
    if path.components().any(|part| part == Component::ParentDir) {
        return Err("The path must not contain ..".into());
    }
    let home = super::home()?;
    let own = access.closed();
    let refused = |path: &Path| {
        super::inside(path, &super::backups_folder(&home))
            || super::holds_keys(path)
            || super::holds_app(path)
            || own.as_deref().is_some_and(|own| super::inside(path, own))
    };
    if refused(&path) {
        return Err(super::closed());
    }
    let parent = path.parent().ok_or("The path has no folder")?;
    let name = path.file_name().ok_or("Not a file path")?.to_owned();
    let later = |path: &Path| access.native && Starts::new(&home).holds(path);
    // OrbitBot's own delivery folder is made as needed; every other folder has to be there.
    let folder = if make && parent.starts_with(home.join("OrbitBot")) {
        Folder::open_or_make(parent, &|path| !refused(path) && !later(path))
            .map_err(|error| error.to_string())?
    } else {
        super::open_folder(parent)?
    };
    let path = folder
        .true_path()
        .map_err(|error| error.to_string())?
        .join(&name);
    if refused(&path) {
        return Err(super::closed());
    }
    if later(&path) {
        return Err(super::needs_permission());
    }
    let part = format!(".orbitbot-{id}.part").into();
    Ok(Target { folder, path, part })
}

/// `name.ext`, `name 2.ext`, …
fn candidate(path: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return path.to_path_buf();
    }
    let part = |part: Option<&std::ffi::OsStr>| part.map(|p| p.to_string_lossy().into_owned());
    let stem = part(path.file_stem()).unwrap_or_default();
    let name = match part(path.extension()) {
        Some(extension) => format!("{stem} {number}.{extension}"),
        None => format!("{stem} {number}"),
    };
    path.with_file_name(name)
}

/// SHA-1 of an open file, by the system's tool: it reads in pieces and needs no memory of its own.
fn sha1(file: File) -> Result<String, Failure> {
    let output = Command::new("/usr/bin/shasum")
        .stdin(Stdio::from(file))
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("shasum: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    match text.split_whitespace().next() {
        Some(sum) if output.status.success() && sum.len() == 40 => Ok(sum.to_string()),
        _ => Err("shasum gave no checksum".into()),
    }
}

fn plain(path: &Path) -> Option<File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(path)
        .ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

fn name_of(path: &Path) -> &OsStr {
    path.file_name().unwrap_or_default()
}

/// A file with exactly this content that already carries the name or a numbered one: the answer to
/// a `finish` that was lost on the way.
fn arrived(target: &Target, size: u64, sum: &str) -> Option<PathBuf> {
    (1..=NAMES)
        .map(|number| candidate(&target.path, number))
        .find(|there| {
            target.folder.read(name_of(there)).is_ok_and(|file| {
                file.metadata().is_ok_and(|meta| meta.len() == size)
                    && sha1(file).is_ok_and(|found| found == sum)
            })
        })
}

fn free_space(folder: &Path) -> Option<u64> {
    let output = Command::new("/bin/df")
        .arg("-Pk")
        .arg(folder)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let kib: u64 = text
        .lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

fn full() -> Failure {
    Failure(507, "Der Mac ist fast voll.".into())
}

fn has_room(folder: &Path, more: u64) -> bool {
    free_space(folder).is_none_or(|free| free >= more.saturating_add(KEEP_FREE))
}

struct Request<'a> {
    id: &'a str,
    path: &'a str,
    size: u64,
    sum: &'a str,
}

fn parse(request: &Value) -> Result<Request<'_>, Failure> {
    let text = |key: &str| request[key].as_str().ok_or(format!("{key} is required"));
    let size = request["size"].as_u64().ok_or("size is required")?;
    if size > MAX_SIZE {
        return Err(Failure(413, "The file is larger than 20 GB".into()));
    }
    Ok(Request {
        id: text("id")?,
        path: text("path")?,
        size,
        sum: text("sha1")?,
    })
}

/// `POST /mac/transfer` with `step` = `begin` or `finish`.
pub(super) fn step(
    request: &Value,
    access: &Access,
    paused: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    match request["step"].as_str() {
        Some("begin") => begin(request, access, KEEP_FREE_CHECK),
        Some("finish") => finish(request, access, paused),
        _ => Err("Unknown transfer step".into()),
    }
}

type Room = fn(&Path, u64) -> bool;
const KEEP_FREE_CHECK: Room = has_room;

fn begin(request: &Value, access: &Access, room: Room) -> Result<Value, Failure> {
    let wanted = parse(request)?;
    // Only asks whether the file is there; nothing is made.
    let check = request["check"].as_bool().unwrap_or(false);
    let target = target(access, wanted.path, wanted.id, !check)?;
    if let Some(there) = arrived(&target, wanted.size, wanted.sum) {
        let _ = target.folder.remove(&target.part);
        return Ok(json!({ "done": true, "path": there.display().to_string() }));
    }
    if check {
        return Ok(json!({ "done": false }));
    }
    let folder = target.path.parent().ok_or("The path has no folder")?;
    // The server on this Mac names its file: the same disk can clone it, which takes no room.
    if access.native
        && let Some(source) = request["source"].as_str()
        && let Some(clone) = clone_into(access, source, &target, wanted.size, room)?
    {
        return Ok(clone);
    }
    let there = target
        .folder
        .read(&target.part)
        .and_then(|part| part.metadata());
    let offset = match there {
        Ok(meta) if meta.len() <= wanted.size => meta.len(),
        _ => match target.folder.remove(&target.part) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string().into());
            }
            _ => 0,
        },
    };
    if wanted.size > SMALL && !room(folder, wanted.size - offset) {
        return Err(full());
    }
    Ok(json!({ "offset": offset }))
}

fn clone_into(
    access: &Access,
    source: &str,
    target: &Target,
    size: u64,
    room: Room,
) -> Result<Option<Value>, Failure> {
    let source = expand(source)?;
    // Only a file the server put into its own folder, never a path of an Orbi.
    let Some(own) = access.closed() else {
        return Ok(None);
    };
    let Some(mut file) = plain(&source).filter(|_| super::inside(&source, &own)) else {
        return Ok(None);
    };
    let same_disk = file
        .metadata()
        .ok()
        .zip(target.folder.metadata().ok())
        .is_some_and(|(file, folder)| file.dev() == folder.dev());
    let folder = target.path.parent().ok_or("The path has no folder")?;
    if !same_disk && size > SMALL && !room(folder, size) {
        return Err(full());
    }
    let _ = target.folder.remove(&target.part);
    match target.folder.copy_in(&mut file, &target.part) {
        Ok(_) => Ok(Some(json!({ "offset": size }))),
        Err(error) if error.raw_os_error() == Some(ENOSPC) => {
            let _ = target.folder.remove(&target.part);
            Err(full())
        }
        // The pieces go the usual way then.
        Err(_) => {
            let _ = target.folder.remove(&target.part);
            Ok(None)
        }
    }
}

/// `POST /mac/transfer/chunk?id=&path=&offset=`: one piece at its place. Answers with how much is
/// there now; a piece for another place changes nothing.
pub(super) fn chunk(
    stream: &mut impl Read,
    head: &Head,
    access: &Access,
    paused: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    if head.content_length > MAX_CHUNK {
        return Err(Failure(413, "The piece is too large".into()));
    }
    // Taken whole before any answer: else the sender only sees a broken pipe.
    let mut data = head.rest[..head.rest.len().min(head.content_length)].to_vec();
    let missing = (head.content_length - data.len()) as u64;
    let got = stream
        .take(missing)
        .read_to_end(&mut data)
        .map_err(|error| error.to_string())?;
    if got as u64 != missing {
        return Err("The upload ended early".into());
    }
    let (mut id, mut path, mut offset) = (String::new(), String::new(), None);
    for pair in head.query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "id" => id = value.to_string(),
            "path" => path = super::percent_decode(value)?,
            "offset" => offset = value.parse::<u64>().ok(),
            _ => {}
        }
    }
    let offset = offset.ok_or("offset is required")?;
    let target = target(access, &path, &id, true)?;
    if paused() {
        return Err(Failure(403, PAUSED_TEXT.into()));
    }
    let mut part = target
        .folder
        .write(&target.part)
        .map_err(|error| error.to_string())?;
    let there = part.metadata().map_err(|error| error.to_string())?.len();
    if there != offset || offset.saturating_add(data.len() as u64) > MAX_SIZE {
        return Ok(json!({ "offset": there }));
    }
    let written = part
        .seek(SeekFrom::Start(offset))
        .and_then(|_| part.write_all(&data));
    if let Err(error) = written {
        if error.raw_os_error() == Some(ENOSPC) {
            // A part that cannot go on only takes room.
            let _ = target.folder.remove(&target.part);
            return Err(full());
        }
        let _ = part.set_len(offset);
        return Err(error.to_string().into());
    }
    Ok(json!({ "offset": offset + data.len() as u64 }))
}

fn finish(request: &Value, access: &Access, paused: &dyn Fn() -> bool) -> Result<Value, Failure> {
    let wanted = parse(request)?;
    let target = target(access, wanted.path, wanted.id, false)?;
    let done = |path: &Path| {
        Ok(json!({ "done": true, "path": path.display().to_string(), "bytes": wanted.size }))
    };
    if let Some(there) = arrived(&target, wanted.size, wanted.sum) {
        let _ = target.folder.remove(&target.part);
        return done(&there);
    }
    let Ok(part) = target.folder.read(&target.part) else {
        return Err(Failure(
            409,
            "Nothing was received for this transfer".into(),
        ));
    };
    // On the disk first, then read back from it.
    settle(&part).map_err(|error| error.to_string())?;
    let meta = part.metadata().map_err(|error| error.to_string())?;
    let same = meta.len() == wanted.size
        && sha1(part.try_clone().map_err(|error| error.to_string())?)? == wanted.sum;
    if !same {
        let _ = target.folder.remove(&target.part);
        return Err(Failure(
            422,
            "Size or checksum differ; the piece was thrown away".into(),
        ));
    }
    if paused() {
        return Err(Failure(403, PAUSED_TEXT.into()));
    }
    // A drive without rights must not stop a file that is there and checked.
    let _ = part.set_permissions(fs::Permissions::from_mode(0o644));
    for number in 1..=NAMES {
        let name = candidate(&target.path, number);
        if target.folder.has(name_of(&name)) {
            continue;
        }
        match super::link_new(&target.folder, &target.part, name_of(&name), Folder::link) {
            Ok(()) => {
                let _ = target.folder.remove(&target.part);
                // The name, too, on the disk: the server deletes its copy after this answer.
                target.folder.sync().map_err(|error| error.to_string())?;
                return done(&name);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string().into()),
        }
    }
    Err(Failure(409, "Too many files of this name".into()))
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
