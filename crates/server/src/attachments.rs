use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_BYTES: usize = 25 * 1024 * 1024;

pub fn file_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 200
        || matches!(name, "." | "..")
        || name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control())
    {
        return Err("name must be a plain filename with 1 to 200 characters".into());
    }
    Ok(name.into())
}

/// The file name on disk: the id plus the cleaned extension, so tools recognize images.
pub fn stored_name(id: &str, name: &str) -> String {
    let ext: String = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(10)
        .collect::<String>()
        .to_ascii_lowercase();
    if ext.is_empty() {
        id.into()
    } else {
        format!("{id}.{ext}")
    }
}

pub fn media_type(value: Option<&str>) -> String {
    let media = value
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let valid = !media.is_empty()
        && media.len() <= 200
        && media
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"!#$&^_.+-/".contains(&c))
        && media
            .split_once('/')
            .is_some_and(|(kind, sub)| !kind.is_empty() && !sub.is_empty() && !sub.contains('/'));
    if valid {
        media
    } else {
        "application/octet-stream".into()
    }
}

pub fn download_type(media: &str) -> &str {
    if matches!(media, "text/html" | "application/xhtml+xml") {
        "application/octet-stream"
    } else {
        media
    }
}

/// The Content-Security-Policy of a download. Everything is sandboxed and loads nothing, except a PDF: Safari and Chrome
/// show no PDF in a document with `sandbox` (checked in both, 2026-12-08), so it only gets `default-src 'none'`.
pub fn download_csp(media: &str) -> &'static str {
    if media == "application/pdf" {
        "default-src 'none'"
    } else {
        "sandbox; default-src 'none'"
    }
}

/// `Range: bytes=a-b` (also `a-` and `-n`) for a file of `total` bytes → the inclusive byte
/// span, or None (no range, several ranges, or one outside the file: the whole file then).
pub fn byte_range(value: &str, total: usize) -> Option<(usize, usize)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || total == 0 {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    let (start, end) = match (start.trim(), end.trim()) {
        ("", suffix) => {
            let n: usize = suffix.parse().ok()?;
            (total.saturating_sub(n), total - 1)
        }
        (start, "") => (start.parse().ok()?, total - 1),
        (start, end) => (
            start.parse().ok()?,
            end.parse::<usize>().ok()?.min(total - 1),
        ),
    };
    (start <= end && start < total).then_some((start, end))
}

pub fn disposition(name: &str, media: &str) -> String {
    // Shown in the chat (pictures, players, a PDF opened in a tab); everything else downloads.
    let shown = ["image/", "video/", "audio/", "application/pdf"]
        .iter()
        .any(|kind| media.starts_with(kind));
    let kind = if shown && download_type(media) == media {
        "inline"
    } else {
        "attachment"
    };
    let fallback: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let fallback = fallback.trim_matches('_');
    let fallback = if fallback.is_empty() {
        "file"
    } else {
        fallback
    };
    format!(
        "{kind}; filename=\"{fallback}\"; filename*=UTF-8''{}",
        crate::text::percent_encode(name)
    )
}

pub fn ensure_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "attachment folder is not a plain directory",
        ))
    }
}

/// Moves the finished folder `from` (outside any Orbi's reach) into the attachment folder `dir`
/// as `id`. Both folders are opened with `O_NOFOLLOW` and the move is one `renameat`, so the
/// Orbi swapping `dir` for a link between the check and the move leads nowhere.
pub fn move_dir_in(dir: &Path, from: &Path, id: &str) -> std::io::Result<()> {
    use crate::sandbox::at;
    ensure_dir(dir)?;
    let invalid = |why: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
    let (Some(home), Some(folder)) = (dir.parent(), dir.file_name().and_then(|f| f.to_str()))
    else {
        return Err(invalid("attachment folder has no parent"));
    };
    let (Some(src_dir), Some(src_name)) =
        (from.parent(), from.file_name().and_then(|f| f.to_str()))
    else {
        return Err(invalid("source folder has no parent"));
    };
    let to = at::open_dir(&at::open_root(home)?, folder)?;
    at::rename_between(&at::open_root(src_dir)?, src_name, &to, id)
}

/// Moves `entry` from the attachments of the Orbi folder `from` to those of `to`, as it is. False
/// when there is no plain file (or folder) of that name: a link an Orbi put there is never moved.
pub fn move_plain(from: &Path, to: &Path, entry: &str, folder: bool) -> std::io::Result<bool> {
    use crate::sandbox::at;
    use std::os::unix::fs::PermissionsExt;
    const DIR: &str = "attachments";
    if !std::fs::symlink_metadata(from.join(DIR)).is_ok_and(|meta| meta.is_dir()) {
        return Ok(false);
    }
    let source = at::open_dir(&at::open_root(&std::fs::canonicalize(from)?)?, DIR)?;
    let Some((_, listed)) = at::entries(&source)?
        .into_iter()
        .find(|(name, _)| name == entry)
    else {
        return Ok(false);
    };
    let wanted = if folder { at::DT_DIR } else { at::DT_REG };
    let plain = match at::open(&source, entry, at::O_RDONLY | at::O_NONBLOCK, 0) {
        Ok(opened) => {
            let meta = opened.metadata()?;
            if folder && meta.is_dir() {
                // A folder nobody may write cannot change its parent.
                let mode = meta.permissions().mode() | 0o700;
                opened.set_permissions(std::fs::Permissions::from_mode(mode))?;
            }
            if folder {
                meta.is_dir()
            } else {
                meta.is_file()
            }
        }
        // Not to be opened: a link, or a thing without the right to read it.
        Err(_) => listed == wanted,
    };
    if !plain {
        return Ok(false);
    }
    let target = at::open_or_make_dir(&at::open_root(&std::fs::canonicalize(to)?)?, DIR)?;
    at::rename_between(&source, entry, &target, entry).map(|()| true)
}

/// Removes the folder `entry` of the attachment folder `dir`, never through a link: it is first
/// moved with `renameat` into `scratch` (a folder no Orbi can reach) and deleted there.
pub fn remove_dir_plain(dir: &Path, entry: &str, scratch: &Path) -> std::io::Result<()> {
    use crate::sandbox::at;
    let invalid = |why: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
    let (Some(home), Some(folder)) = (dir.parent(), dir.file_name().and_then(|f| f.to_str()))
    else {
        return Err(invalid("attachment folder has no parent"));
    };
    std::fs::create_dir_all(scratch)?;
    let from = at::open_dir(&at::open_root(home)?, folder)?;
    let name = format!("gone-{}", crate::short_id());
    at::rename_between(&from, entry, &at::open_root(scratch)?, &name)?;
    std::fs::remove_dir_all(scratch.join(&name))
}

/// The SHA-1 of a file's bytes as lower-case hex: how a check image is recognised again, also
/// after the Orbi copied it (ADR 23).
pub fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::Digest;
    crate::hex(&sha1::Sha1::digest(bytes))
}

/// Opens `id` inside the attachment folder `dir`, which the Orbi can write: the folder itself
/// is opened relative to its parent with `O_NOFOLLOW`, then the file relative to the folder, so
/// swapping the folder for a link between a check and the use leads nowhere.
fn open_in(dir: &Path, id: &str, flags: i32, mode: u32) -> std::io::Result<std::fs::File> {
    use crate::sandbox::at;
    let (Some(home), Some(folder)) = (dir.parent(), dir.file_name().and_then(|f| f.to_str()))
    else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "attachment folder has no parent",
        ));
    };
    let (folder, name) = at::parent(home, &format!("{folder}/{id}"), false)?;
    at::open(&folder, &name, flags, mode)
}

pub fn write_new(dir: &Path, id: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use crate::sandbox::at;
    let mut file = open_in(dir, id, at::O_WRONLY | at::O_CREAT | at::O_EXCL, 0o666)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = remove_plain(dir, id); // no half file that a retry would meet
        return Err(e);
    }
    Ok(dir.join(id))
}

/// Removes `id` from the attachment folder, never through a link (a missing file is an error
/// the caller may ignore).
pub fn remove_plain(dir: &Path, id: &str) -> std::io::Result<()> {
    use crate::sandbox::at;
    let (Some(home), Some(folder)) = (dir.parent(), dir.file_name().and_then(|f| f.to_str()))
    else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "attachment folder has no parent",
        ));
    };
    let (folder, name) = at::parent(home, &format!("{folder}/{id}"), false)?;
    at::unlink(&folder, &name)
}

/// Open `path` for reading only if it is a plain file, without ever blocking or following a
/// link. The Orbi can write these folders, so the file may be swapped for a link or a FIFO at
/// any moment: `O_NOFOLLOW` refuses a link, `O_NONBLOCK` keeps a FIFO open from hanging, and
/// the type is checked on the opened handle, never on the path.
pub fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a plain file",
        ));
    }
    Ok(file)
}

/// Rewrites a plain text file in place with what `change` makes of it, if anything, through the
/// same checks as `open_plain`. In place, since a container has the file itself mounted.
pub fn change_plain(
    path: &Path,
    change: impl FnOnce(&str) -> Option<String>,
) -> std::io::Result<()> {
    let mut invalid = false;
    change_plain_bytes(path, |bytes| match std::str::from_utf8(bytes) {
        Ok(text) => change(text).map(String::into_bytes),
        Err(_) => {
            invalid = true;
            None
        }
    })?;
    if invalid {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

/// The text of a plain file an Orbi may have written (`open_plain`). A tool that counts bytes
/// (`head -c`) can cut a letter in two: such a spot becomes a replacement sign, the rest stays.
pub fn read_plain_text(path: &Path) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut open_plain(path)?, &mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `change_plain` for a file that may not be whole text. When the new text cannot be written whole
/// (a full disk), the old one is put back: its room is still taken by the file.
pub fn change_plain_bytes(
    path: &Path,
    change: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> std::io::Result<()> {
    change_plain_bytes_by(path, change, |file, text| file.write_all(text))
}

fn change_plain_bytes_by(
    path: &Path,
    change: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    mut write: impl FnMut(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::{Read, Seek};
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut old = Vec::new();
    file.read_to_end(&mut old)?;
    let mut put = |text: &[u8]| {
        file.rewind()?;
        write(&mut file, text)?;
        file.set_len(text.len() as u64)
    };
    if let Some(new) = change(&old)
        && let Err(error) = put(&new)
    {
        if let Err(again) = put(&old) {
            warn!("files", "Could not put {} back: {again}", path.display());
        }
        return Err(error);
    }
    Ok(())
}

// The std library has no names for these flags and the values differ per platform.
#[cfg(target_os = "macos")]
const O_NONBLOCK: i32 = 0x4;
#[cfg(target_os = "macos")]
const O_NOFOLLOW: i32 = 0x100;
#[cfg(not(target_os = "macos"))]
const O_NONBLOCK: i32 = 0o4000;
#[cfg(all(
    not(target_os = "macos"),
    any(target_arch = "aarch64", target_arch = "arm")
))]
const O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(
    not(target_os = "macos"),
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
const O_NOFOLLOW: i32 = 0o400000;

/// Read a whole plain file inside an Orbi-writable folder (see `open_plain`), at most
/// [`MAX_BYTES`]: a larger file is refused with `FileTooLarge`.
pub fn read_plain(dir: &Path, id: &str) -> std::io::Result<Vec<u8>> {
    use crate::sandbox::at;
    use std::io::Read;
    let file = open_in(dir, id, at::O_RDONLY | at::O_NONBLOCK, 0)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a plain file",
        ));
    }
    // No attachment is larger than an upload may be; a bigger file was put there by the Orbi
    // (a sparse file is cheap) and is never read whole into the server's memory. `take` also
    // stops a file that grows while it is read.
    let too_big = || {
        std::io::Error::new(
            std::io::ErrorKind::FileTooLarge,
            "file is larger than an attachment may be",
        )
    };
    if meta.len() > MAX_BYTES as u64 {
        return Err(too_big());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

// Folders (ADR 27): one attachment of the type `inode/directory`. On disk it is the directory
// `attachments/<id>/`, and the folder itself lies inside it as `attachments/<id>/<Name>/`.

pub const FOLDER_TYPE: &str = "inode/directory";
pub const MAX_FOLDER_FILES: usize = 1000;
pub const MAX_FOLDER_BYTES: u64 = 500 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 1024;
const MAX_PATH_DEPTH: usize = 32;
const MAX_SEGMENT_CHARS: usize = 200;
/// What a file system accepts as one name (`NAME_MAX`): 200 characters can be 800 bytes.
pub const MAX_NAME_BYTES: usize = 255;

pub fn is_folder(media: &str) -> bool {
    media == FOLDER_TYPE
}

/// The entry in `attachments/` that belongs to an attachment: the id for a folder (its name may
/// have a dot), else the id with the cleaned extension.
pub fn stored_entry(a: &crate::db::Attachment) -> String {
    if is_folder(&a.media_type) {
        a.id.clone()
    } else {
        stored_name(&a.id, &a.name)
    }
}

/// The line of a prompt that tells the Orbi where an attachment lies. `state_dir` is the Orbi's
/// own folder as the Orbi sees it.
pub fn prompt_line(a: &crate::db::Attachment, state_dir: &str) -> String {
    if is_folder(&a.media_type) {
        format!(
            "\nAnhang: Ordner „{}“ ({} Dateien, {} Bytes): {state_dir}/attachments/{}/{}/",
            a.name,
            a.files.unwrap_or_default(),
            a.size,
            a.id,
            a.name
        )
    } else {
        format!(
            "\nAnhang: {} ({}, {} Bytes): {state_dir}/attachments/{}",
            a.name,
            a.media_type,
            a.size,
            stored_name(&a.id, &a.name)
        )
    }
}

/// Files and folders that are left out of an uploaded folder: version history, dependencies,
/// system litter and the `.env` files that hold credentials.
pub fn is_skipped(segments: &[String]) -> bool {
    segments.iter().any(|s| {
        matches!(
            s.as_str(),
            ".git" | "node_modules" | ".DS_Store" | "__MACOSX" | "Thumbs.db" | ".env"
        ) || s.starts_with(".env.")
    })
}

/// A path inside an uploaded folder, as its segments. Only a plain relative path with `/`
/// passes: no `..`, no absolute path, no backslash, no drive letter, no control characters.
pub fn relative_path(path: &str) -> Result<Vec<String>, String> {
    let refuse = |why: &str| Err(format!("path is not a plain relative path: {why}"));
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return refuse("empty or too long");
    }
    if path.starts_with('/') {
        return refuse("absolute");
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        if segment.is_empty() || matches!(segment, "." | "..") {
            return refuse("empty, . or .. segment");
        }
        if segment.chars().count() > MAX_SEGMENT_CHARS || segment.len() > MAX_NAME_BYTES {
            return refuse("segment too long");
        }
        if segment.chars().any(|c| c == '\\' || c.is_control()) {
            return refuse("backslash or control character");
        }
        segments.push(segment.to_string());
    }
    // Exactly what the browser leaves out too (`[A-Za-z]:`), so both sides agree.
    if segments[0].len() == 2
        && segments[0].ends_with(':')
        && segments[0].as_bytes()[0].is_ascii_alphabetic()
    {
        return refuse("drive letter");
    }
    if segments.len() > MAX_PATH_DEPTH {
        return refuse("too deep");
    }
    Ok(segments)
}

/// Write one new file under `root` at `segments`, creating the folders on the way. Every folder
/// is checked on disk with `symlink_metadata`, so a link that got in is never followed.
pub fn write_in_tree(root: &Path, segments: &[String], bytes: &[u8]) -> std::io::Result<PathBuf> {
    let Some((file, folders)) = segments.split_last() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty path",
        ));
    };
    let mut dir = root.to_path_buf();
    check_plain_dir(&dir)?;
    for segment in folders {
        dir.push(segment);
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            other => other?,
        }
        check_plain_dir(&dir)?;
    }
    write_new(&dir, file, bytes)
}

fn check_plain_dir(path: &Path) -> std::io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "a file or link is in the way",
        ))
    }
}

/// A folder or file below a trusted folder: `base` is made by the server (the Orbi's own folder,
/// where the Orbi cannot replace it), `rel` is what lies below it and what the Orbi can swap.
pub struct TreeRef<'a> {
    pub base: &'a Path,
    pub rel: &'a [&'a str],
}

/// Copy the plain files of a folder tree (links, FIFOs and other things are left out) and stop
/// with an error when it holds more than `max_files` files or `max_bytes` bytes. The Orbi can
/// swap any folder below `src.base` for a link at any moment, so the tree is read folder by
/// folder through open descriptors (`openat` with `O_NOFOLLOW`): no link is ever followed, not
/// even a part in the middle of a path. The copy is built in `scratch`, a folder no Orbi can
/// reach, and moved to `dst` with one `rename`: the Orbi sees nothing before it is whole and can
/// never redirect the writing. The last part of `dst.rel` is the new name.
pub fn copy_tree_plain(
    src: &TreeRef,
    dst: &TreeRef,
    scratch: &Path,
    max_files: usize,
    max_bytes: u64,
) -> std::io::Result<()> {
    use crate::sandbox::at;
    let invalid = |why: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
    let (name, dst_dirs) = dst
        .rel
        .split_last()
        .ok_or_else(|| invalid("empty destination"))?;
    let mut tree = at::open_root(&std::fs::canonicalize(src.base)?)?;
    for part in src.rel {
        tree = at::open_dir(&tree, part)?;
    }
    std::fs::create_dir_all(scratch)?;
    let work = scratch.join(crate::short_id());
    let copied = std::fs::create_dir(&work).and_then(|()| {
        let (mut files, mut bytes) = (0, 0);
        copy_dir(
            &tree, &work, 0, &mut files, &mut bytes, max_files, max_bytes,
        )?;
        let mut to = at::open_root(&std::fs::canonicalize(dst.base)?)?;
        for part in dst_dirs {
            to = at::open_or_make_dir(&to, part)?;
        }
        let from = at::open_root(scratch)?;
        let work_name = work
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        match at::rename_between(&from, work_name, &to, name) {
            // Someone else finished the same copy first: theirs is whole.
            Err(_) if at::open_dir(&to, name).is_ok() => Ok(()),
            other => other,
        }
    });
    let _ = std::fs::remove_dir_all(&work); // still there only when the copy did not end
    copied
}

fn copy_dir(
    src: &std::fs::File,
    dst: &Path,
    depth: usize,
    files: &mut usize,
    bytes: &mut u64,
    max_files: usize,
    max_bytes: u64,
) -> std::io::Result<()> {
    use crate::sandbox::at;
    use std::io::Read;
    let too_big = || std::io::Error::other("folder is too big to copy");
    if depth > MAX_PATH_DEPTH {
        return Err(too_big());
    }
    for (name, kind) in at::entries(src)? {
        let to = dst.join(&name);
        let unknown = kind != at::DT_DIR && kind != at::DT_REG;
        if kind == at::DT_DIR || unknown {
            // Swapped for a link meanwhile: refused by the open, and left out.
            if let Ok(sub) = at::open_dir(src, &name) {
                std::fs::create_dir(&to)?;
                copy_dir(&sub, &to, depth + 1, files, bytes, max_files, max_bytes)?;
                continue;
            }
        }
        if kind == at::DT_REG || unknown {
            // `O_NONBLOCK` keeps a FIFO open from hanging; the type is checked on the handle.
            let Ok(file) = at::open(src, &name, at::O_RDONLY | at::O_NONBLOCK, 0) else {
                continue;
            };
            if !file.metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            *files += 1;
            if *files > max_files {
                return Err(too_big());
            }
            let mut data = Vec::new();
            file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
            *bytes += data.len() as u64;
            if data.len() > MAX_BYTES || *bytes > max_bytes {
                return Err(too_big());
            }
            write_new(dst, &name, &data)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_move_and_vanish_without_following_links() {
        let root = std::env::temp_dir().join(format!("orbitbot-att-{}", crate::short_id()));
        let (bot, other, stage) = (
            root.join("bot/attachments"),
            root.join("other"),
            root.join("stage"),
        );
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(stage.join("up/f")).unwrap();
        move_dir_in(&bot, &stage.join("up"), "id1").unwrap();
        assert!(bot.join("id1/f").is_dir());
        std::fs::remove_dir_all(&bot).unwrap();
        std::os::unix::fs::symlink(&other, &bot).unwrap();
        std::fs::create_dir_all(stage.join("up2")).unwrap();
        assert!(move_dir_in(&bot, &stage.join("up2"), "id2").is_err());
        assert!(std::fs::read_dir(&other).unwrap().next().is_none());
        std::fs::create_dir_all(other.join("id3")).unwrap();
        assert!(remove_dir_plain(&bot, "id3", &stage).is_err());
        assert!(other.join("id3").is_dir());
        std::fs::remove_file(&bot).unwrap();
        std::fs::create_dir_all(bot.join("id4/x")).unwrap();
        remove_dir_plain(&bot, "id4", &stage).unwrap();
        assert!(!bot.join("id4").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_plain_file_or_folder_moves_to_another_orbi() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = std::env::temp_dir().join(format!("orbitbot-att-{}", crate::short_id()));
        let (a, b) = (root.join("a"), root.join("b"));
        let own = a.join("attachments");
        std::fs::create_dir_all(own.join("f1/Bau")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(own.join("t1.txt"), "Vertrag").unwrap();
        std::fs::set_permissions(own.join("f1"), std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(move_plain(&a, &b, "f1", true).unwrap());
        assert!(move_plain(&a, &b, "t1.txt", false).unwrap());
        assert!(b.join("attachments/f1/Bau").is_dir() && !own.join("f1").exists());
        assert!(b.join("attachments/t1.txt").is_file());
        symlink("/etc", own.join("f2")).unwrap();
        symlink("/etc/hosts", own.join("t2")).unwrap();
        std::fs::create_dir(own.join("t3")).unwrap();
        for (entry, folder) in [("f2", true), ("t2", false), ("t3", false), ("weg", false)] {
            assert!(!move_plain(&a, &b, entry, folder).unwrap(), "{entry}");
            assert!(std::fs::symlink_metadata(b.join("attachments").join(entry)).is_err());
        }
        std::fs::remove_dir_all(&own).unwrap();
        symlink(b.join("attachments"), &own).unwrap();
        assert!(!move_plain(&a, &b, "f1", true).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn byte_ranges_for_video_players() {
        assert_eq!(byte_range("bytes=0-1", 10), Some((0, 1)));
        assert_eq!(byte_range("bytes=4-", 10), Some((4, 9)));
        assert_eq!(byte_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(byte_range("bytes=2-99", 10), Some((2, 9)));
        assert_eq!(byte_range("bytes=10-12", 10), None);
        assert_eq!(byte_range("bytes=0-1,4-5", 10), None);
        assert_eq!(byte_range("items=0-1", 10), None);
        assert!(disposition("a.mp4", "video/mp4").starts_with("inline"));
        assert!(disposition("a.pdf", "application/pdf").starts_with("inline"));
        assert!(disposition("a.zip", "application/zip").starts_with("attachment"));
        assert!(disposition("a.html", "text/html").starts_with("attachment"));
    }

    #[test]
    fn filenames_and_media_types_are_safe() {
        assert_eq!(file_name(" Bild ♥.png ").unwrap(), "Bild ♥.png");
        for name in ["", "../secret", "a/b", "a\\b", "a\nb"] {
            assert!(file_name(name).is_err(), "accepted {name:?}");
        }
        assert_eq!(media_type(Some("image/PNG; charset=binary")), "image/png");
        assert_eq!(media_type(Some("bad type")), "application/octet-stream");
        assert_eq!(download_type("text/html"), "application/octet-stream");
        assert_eq!(stored_name("ab12", "Foto.JPEG"), "ab12.jpeg");
        assert_eq!(stored_name("ab12", "x.p/n?g"), "ab12");
        assert_eq!(stored_name("ab12", "README"), "ab12");
    }

    #[test]
    fn only_a_pdf_is_served_without_sandbox() {
        assert_eq!(download_csp("application/pdf"), "default-src 'none'");
        for media in ["text/html", "image/svg+xml", "application/octet-stream"] {
            assert!(download_csp(media).starts_with("sandbox;"), "{media}");
        }
    }

    #[test]
    fn disposition_is_ascii_and_never_executes_html_inline() {
        let image = disposition("Bild ♥.png", "image/png");
        assert!(image.starts_with("inline; filename=\"Bild__.png\""));
        assert!(image.contains("Bild%20%E2%99%A5.png"));
        let html = disposition("x.html", "text/html");
        assert!(html.starts_with("attachment;"));
        assert!(html.is_ascii());
    }

    #[test]
    fn read_plain_refuses_links_and_fifos_without_hanging() {
        let dir = std::env::temp_dir().join(format!("orbitbot-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("secret"), "host data").unwrap();
        std::fs::write(dir.join("plain"), "ok").unwrap();
        std::os::unix::fs::symlink(dir.join("secret"), dir.join("link")).unwrap();
        assert!(
            std::process::Command::new("mkfifo")
                .arg(dir.join("pipe"))
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(read_plain(&dir, "plain").unwrap(), b"ok");
        assert!(read_plain(&dir, "link").is_err());
        // A FIFO has no writer: a plain open would block here for ever.
        assert!(read_plain(&dir, "pipe").is_err());
        assert!(read_plain(&dir, "missing").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_plain_refuses_a_file_beyond_the_upload_limit() {
        // The Orbi can write its attachment folder: it may swap a file for a huge (sparse) one.
        // The server must not read it whole into memory.
        let dir = std::env::temp_dir().join(format!("orbitbot-big-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok"), vec![7u8; 10]).unwrap();
        let file = std::fs::File::create(dir.join("huge")).unwrap();
        file.set_len(MAX_BYTES as u64 + 1).unwrap();
        drop(file);
        let full = std::fs::File::create(dir.join("full")).unwrap();
        full.set_len(MAX_BYTES as u64).unwrap();
        drop(full);
        assert_eq!(read_plain(&dir, "ok").unwrap().len(), 10);
        assert_eq!(read_plain(&dir, "full").unwrap().len(), MAX_BYTES);
        let err = read_plain(&dir, "huge").map(|b| b.len()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::FileTooLarge);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_media_type_needs_a_type_and_a_subtype() {
        for bad in ["/", "image/", "/png", "a/b/c"] {
            assert_eq!(media_type(Some(bad)), "application/octet-stream", "{bad}");
        }
        assert_eq!(media_type(Some("video/mp4")), "video/mp4");
    }

    #[test]
    fn a_folder_swapped_for_a_link_is_never_followed() {
        let base = std::env::temp_dir().join(format!("orbitbot-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let elsewhere = base.join("elsewhere");
        let dir = base.join("bot").join("attachments");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(base.join("bot")).unwrap();
        std::fs::write(elsewhere.join("keep.txt"), "host data").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
        assert!(write_new(&dir, "new.txt", b"x").is_err());
        assert!(!elsewhere.join("new.txt").exists());
        assert!(read_plain(&dir, "keep.txt").is_err());
        assert!(remove_plain(&dir, "keep.txt").is_err());
        assert!(elsewhere.join("keep.txt").exists());
        // A plain folder still works, for all three.
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        write_new(&dir, "a.txt", b"hi").unwrap();
        assert!(write_new(&dir, "a.txt", b"again").is_err());
        assert_eq!(read_plain(&dir, "a.txt").unwrap(), b"hi");
        remove_plain(&dir, "a.txt").unwrap();
        assert!(!dir.join("a.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn relative_paths_stay_inside_the_folder() {
        assert_eq!(
            relative_path("src/Büro ♥/a.rs").unwrap(),
            ["src", "Büro ♥", "a.rs"]
        );
        let long = "a".repeat(201);
        let deep = vec!["d"; 33].join("/");
        for path in [
            "",
            ".",
            "..",
            "../x",
            "a/../x",
            "a/./b",
            "/etc/passwd",
            "a//b",
            "a/",
            "a\\b",
            "a\0b",
            "a\nb",
            "C:/x",
            &long,
            &deep,
        ] {
            assert!(relative_path(path).is_err(), "accepted {path:?}");
        }
        assert!(relative_path(&"x/".repeat(600)).is_err());
    }

    #[test]
    fn litter_and_secrets_are_skipped() {
        let skip = |p: &str| is_skipped(&relative_path(p).unwrap());
        for path in [
            ".git/config",
            "a/node_modules/x.js",
            ".DS_Store",
            "a/__MACOSX/x",
            "Thumbs.db",
            ".env",
            "app/.env.local",
        ] {
            assert!(skip(path), "{path}");
        }
        for path in ["src/main.rs", "environment.md", "a/.gitignore", "env"] {
            assert!(!skip(path), "{path}");
        }
    }

    #[test]
    fn a_folder_is_stored_under_its_id_even_with_a_dot_in_the_name() {
        let a = |media: &str| crate::db::Attachment {
            id: "ab12".into(),
            bot_id: "b".into(),
            name: "Projekt.v2".into(),
            media_type: media.into(),
            size: 1,
            files: None,
            created_at: 0,
            mac_path: None,
            only_on_mac: false,
        };
        assert_eq!(stored_entry(&a(FOLDER_TYPE)), "ab12");
        assert_eq!(stored_entry(&a("text/plain")), "ab12.v2");
    }

    #[test]
    fn writing_into_a_tree_never_follows_a_link() {
        let tmp = std::env::temp_dir().join(format!("orbitbot-tree-{}", crate::short_id()));
        let root = tmp.join("root");
        let outside = tmp.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let seg = |p: &str| relative_path(p).unwrap();
        write_in_tree(&root, &seg("a/b/c.txt"), b"x").unwrap();
        assert_eq!(std::fs::read(root.join("a/b/c.txt")).unwrap(), b"x");
        // The same path twice, and a file where a folder is needed, are refused.
        assert!(write_in_tree(&root, &seg("a/b/c.txt"), b"y").is_err());
        assert!(write_in_tree(&root, &seg("a/b/c.txt/d"), b"y").is_err());
        // A link that got into the tree is not followed, as folder or as file.
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        assert!(write_in_tree(&root, &seg("link/x.txt"), b"y").is_err());
        std::os::unix::fs::symlink(outside.join("t.txt"), root.join("f.txt")).unwrap();
        assert!(write_in_tree(&root, &seg("f.txt"), b"y").is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// `bots/<from>/attachments/<id>/` with files, copied to `bots/<to>/attachments/<id>`.
    struct Rig {
        tmp: PathBuf,
    }

    impl Rig {
        fn new() -> Self {
            let tmp = std::env::temp_dir().join(format!("orbitbot-copy-{}", crate::short_id()));
            std::fs::create_dir_all(tmp.join("bots/a/attachments/id1/sub")).unwrap();
            std::fs::create_dir_all(tmp.join("bots/b")).unwrap();
            std::fs::write(tmp.join("bots/a/attachments/id1/a.txt"), "aa").unwrap();
            std::fs::write(tmp.join("bots/a/attachments/id1/sub/b.txt"), "bbb").unwrap();
            std::fs::write(tmp.join("secret.txt"), "s").unwrap();
            Self { tmp }
        }

        fn copy(&self, max_files: usize, max_bytes: u64) -> std::io::Result<()> {
            let (a, b) = (self.tmp.join("bots/a"), self.tmp.join("bots/b"));
            copy_tree_plain(
                &TreeRef {
                    base: &a,
                    rel: &["attachments", "id1"],
                },
                &TreeRef {
                    base: &b,
                    rel: &["attachments", "id1"],
                },
                &self.tmp.join("uploads"),
                max_files,
                max_bytes,
            )
        }

        fn target(&self) -> PathBuf {
            self.tmp.join("bots/b/attachments/id1")
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.tmp);
        }
    }

    fn count(path: &Path) -> usize {
        std::fs::read_dir(path).map_or(0, Iterator::count)
    }

    #[test]
    fn copying_a_tree_leaves_out_links_and_keeps_the_limits() {
        let rig = Rig::new();
        let src = rig.tmp.join("bots/a/attachments/id1");
        std::os::unix::fs::symlink(rig.tmp.join("secret.txt"), src.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&rig.tmp, src.join("dirlink")).unwrap();
        assert!(rig.copy(1, 100).is_err());
        assert!(rig.copy(10, 3).is_err());
        assert!(!rig.target().exists(), "a failed copy leaves nothing");
        rig.copy(10, 100).unwrap();
        let to = rig.target();
        assert_eq!(std::fs::read(to.join("sub/b.txt")).unwrap(), b"bbb");
        assert!(!to.join("link.txt").exists() && !to.join("dirlink").exists());
        // Done twice (a second member, a retry): the whole copy stays.
        rig.copy(10, 100).unwrap();
        assert_eq!(count(&rig.tmp.join("bots/b/attachments")), 1, "no .partial");
        assert_eq!(count(&rig.tmp.join("uploads")), 0, "scratch is cleaned");
    }

    #[test]
    fn a_link_anywhere_on_the_source_path_is_never_followed() {
        // attachments/<id> replaced by a link out of the Orbi's folder, and `attachments` itself.
        let rig = Rig::new();
        let a = rig.tmp.join("bots/a/attachments");
        std::fs::remove_dir_all(a.join("id1")).unwrap();
        std::os::unix::fs::symlink("../../..", a.join("id1")).unwrap();
        assert!(rig.copy(10, 1000).is_err());
        std::fs::remove_file(a.join("id1")).unwrap();
        std::fs::rename(&a, rig.tmp.join("bots/a/real")).unwrap();
        std::os::unix::fs::symlink(rig.tmp.join("bots/a/real"), &a).unwrap();
        assert!(rig.copy(10, 1000).is_err());
        assert!(!rig.target().exists());
    }

    #[test]
    fn a_folder_swapped_for_a_link_after_listing_copies_nothing_from_outside() {
        // What the Orbi can do while the server copies: the files are read through the opened
        // folder, so replacing its name by a link changes nothing. Here the swap is done before
        // the read, so `sub` is a link and is left out; the host files never arrive.
        let rig = Rig::new();
        let sub = rig.tmp.join("bots/a/attachments/id1/sub");
        std::fs::remove_dir_all(&sub).unwrap();
        std::os::unix::fs::symlink("../../../..", &sub).unwrap();
        rig.copy(10, 1000).unwrap();
        let to = rig.target();
        assert_eq!(count(&to), 1);
        assert!(!to.join("sub").exists());
    }

    #[test]
    fn the_target_cannot_be_redirected_by_a_link() {
        // `attachments` of the receiving Orbi is a link to the host: nothing may be written there.
        let rig = Rig::new();
        let outside = rig.tmp.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, rig.tmp.join("bots/b/attachments")).unwrap();
        assert!(rig.copy(10, 1000).is_err());
        assert_eq!(count(&outside), 0);
        assert_eq!(count(&rig.tmp.join("uploads")), 0);
    }

    #[test]
    fn names_fit_the_file_system_and_only_real_drive_letters_are_refused() {
        let long = "ä".repeat(150); // 150 characters, 300 bytes
        assert!(relative_path(&format!("a/{long}")).is_err());
        assert!(relative_path(&format!("a/{}", "ä".repeat(100))).is_ok());
        assert!(relative_path("C:/x").is_err());
        assert!(relative_path("1:/x").is_ok());
    }

    /// Bringing a note back makes the memory longer; the disk is full in the middle of it.
    #[test]
    fn a_change_that_does_not_fit_on_the_disk_leaves_the_old_text() {
        let path = std::env::temp_dir().join(format!("ob-full-{}", crate::short_id()));
        let old = "- Äpfel gekauft\n- zuletzt: Öl bestellt\n";
        let new = format!("- zurückgeholt: Übung am Montag\n{old}");
        for room in 0..new.len() {
            std::fs::write(&path, old).unwrap();
            let changed = change_plain_bytes_by(
                &path,
                |_| Some(new.clone().into_bytes()),
                |file, text| {
                    if text.len() <= old.len() {
                        return file.write_all(text);
                    }
                    file.write_all(&text[..room])?;
                    Err(std::io::ErrorKind::StorageFull.into())
                },
            );
            assert!(changed.is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), old, "{room}");
        }
        let _ = std::fs::remove_file(path);
    }
}
