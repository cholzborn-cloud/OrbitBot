//! Folder uploads (ADR 27). The browser sends a folder file by file: it opens an upload, puts
//! each file under its relative path, and finishes. Everything lies in a staging folder
//! `DATA_DIR/uploads/<upload>/` that the Orbi cannot reach; `finish` moves it into the Orbi's
//! `attachments/` in one step. The counters live in memory: a restart ends open uploads.

use crate::attachments::{self, MAX_FOLDER_BYTES, MAX_FOLDER_FILES};
use crate::error::ApiError;
use axum::http::StatusCode;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_OPEN: usize = 16;
/// One chat cannot take all the places, and four Orbis (`botctl app` may open uploads too)
/// cannot fill all 16: the user always finds a free one.
const MAX_OPEN_PER_BOT: usize = 2;
/// An upload that was not touched for this long is dropped (a closed tab, a dead connection).
/// Every file that arrives counts as a touch, so a slow but running upload is never cut off.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// Leftovers on disk that no open upload owns are removed after this long.
pub const STALE: Duration = Duration::from_secs(2 * 60 * 60);

struct Upload {
    bot_id: String,
    id: String,
    name: String,
    dir: PathBuf,
    files: usize,
    bytes: u64,
    paths: HashSet<String>,
    /// Last sign of life: the start, or the last stored file.
    active: Instant,
    /// Files that are being written right now (outside the lock): `finish` waits for them.
    writing: usize,
}

#[derive(Default)]
pub struct Uploads(Mutex<HashMap<String, Upload>>);

#[derive(Debug)]
pub struct Finished {
    pub id: String,
    pub name: String,
    pub files: usize,
    pub bytes: u64,
    pub staged: PathBuf,
}

fn unknown() -> ApiError {
    ApiError::not_found("upload_unknown", "Unknown or finished folder upload")
}

fn staging(data_dir: &Path, upload: &str) -> PathBuf {
    data_dir.join("uploads").join(upload)
}

impl Uploads {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Upload>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Opens an upload for the Orbi `bot_id`: the id of the upload and of the future attachment.
    pub fn start(
        &self,
        data_dir: &Path,
        bot_id: &str,
        name: &str,
    ) -> Result<(String, String), ApiError> {
        let name =
            attachments::file_name(name).map_err(|e| ApiError::bad("folder_name_invalid", e))?;
        if name.len() > attachments::MAX_NAME_BYTES {
            return Err(ApiError::bad(
                "folder_name_invalid",
                "name is too long for a file system",
            ));
        }
        let mut map = self.map();
        map.retain(|_, u| u.active.elapsed() < IDLE);
        if map.len() >= MAX_OPEN
            || map.values().filter(|u| u.bot_id == bot_id).count() >= MAX_OPEN_PER_BOT
        {
            return Err(ApiError::coded(
                StatusCode::TOO_MANY_REQUESTS,
                "folder_busy",
                "Too many folder uploads are open",
            ));
        }
        let upload = format!("{}{}", crate::short_id(), crate::short_id());
        let id = crate::short_id();
        let dir = staging(data_dir, &upload);
        let folder = name.clone();
        map.insert(
            upload.clone(),
            Upload {
                bot_id: bot_id.into(),
                id: id.clone(),
                name,
                dir,
                files: 0,
                bytes: 0,
                paths: HashSet::new(),
                active: Instant::now(),
                writing: 0,
            },
        );
        drop(map); // the disk is touched without holding the lock
        let made = std::fs::create_dir_all(staging(data_dir, &upload).join(&id).join(&folder));
        if let Err(e) = made {
            self.map().remove(&upload);
            return Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.to_string(),
            ));
        }
        Ok((upload, id))
    }

    /// Stores one file. A path of litter (`.git`, `node_modules`, ...) is answered with `false`
    /// and not stored.
    pub fn put(
        &self,
        bot_id: &str,
        upload: &str,
        path: &str,
        bytes: &[u8],
    ) -> Result<bool, ApiError> {
        self.put_within(
            MAX_FOLDER_FILES,
            MAX_FOLDER_BYTES,
            bot_id,
            upload,
            path,
            bytes,
        )
    }

    fn put_within(
        &self,
        max_files: usize,
        max_bytes: u64,
        bot_id: &str,
        upload: &str,
        path: &str,
        bytes: &[u8],
    ) -> Result<bool, ApiError> {
        let segments = attachments::relative_path(path)
            .map_err(|e| ApiError::bad("folder_path_invalid", e))?;
        if attachments::is_skipped(&segments) {
            return Ok(false);
        }
        let root = {
            let mut map = self.map();
            let u = map
                .get_mut(upload)
                .filter(|u| u.bot_id == bot_id)
                .ok_or_else(unknown)?;
            if u.files >= max_files {
                return Err(ApiError::coded(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "folder_too_many_files",
                    format!("A folder may hold at most {max_files} files"),
                ));
            }
            if u.bytes + bytes.len() as u64 > max_bytes {
                return Err(ApiError::coded(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "folder_too_large",
                    "A folder may hold at most 500 MB",
                ));
            }
            if !u.paths.insert(path.to_string()) {
                return Err(ApiError::conflict(
                    "folder_path_exists",
                    "This path was sent twice",
                ));
            }
            u.files += 1;
            u.bytes += bytes.len() as u64;
            u.writing += 1;
            u.active = Instant::now();
            u.dir.join(&u.id).join(&u.name)
        };
        let written = attachments::write_in_tree(&root, &segments, bytes);
        if let Some(u) = self.map().get_mut(upload) {
            u.writing = u.writing.saturating_sub(1);
            if written.is_err() {
                // Not stored: it does not count, and the same path may be sent again.
                u.files = u.files.saturating_sub(1);
                u.bytes = u.bytes.saturating_sub(bytes.len() as u64);
                u.paths.remove(path);
            }
        }
        written.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                ApiError::conflict("folder_path_exists", "A file or folder is in the way")
            } else {
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("Save file: {e}"))
            }
        })?;
        Ok(true)
    }

    /// Closes the upload; the caller moves `staged` to `attachments/<id>` and removes `dir`.
    pub fn finish(&self, bot_id: &str, upload: &str) -> Result<Finished, ApiError> {
        let mut map = self.map();
        if !map.get(upload).is_some_and(|u| u.bot_id == bot_id) {
            return Err(unknown());
        }
        if map.get(upload).is_some_and(|u| u.writing > 0) {
            // Only a client that finishes before its own files are answered gets here.
            return Err(ApiError::conflict(
                "folder_still_writing",
                "Files of this folder are still being stored",
            ));
        }
        let u = map.remove(upload).ok_or_else(unknown)?;
        if u.files == 0 {
            let _ = std::fs::remove_dir_all(&u.dir);
            return Err(ApiError::bad(
                "folder_empty",
                "The folder holds no files that can be sent",
            ));
        }
        Ok(Finished {
            staged: u.dir.join(&u.id),
            id: u.id,
            name: u.name,
            files: u.files,
            bytes: u.bytes,
        })
    }

    pub fn cancel(&self, data_dir: &Path, bot_id: &str, upload: &str) -> Result<(), ApiError> {
        let mut map = self.map();
        if !map.get(upload).is_some_and(|u| u.bot_id == bot_id) {
            return Err(unknown());
        }
        map.remove(upload);
        let _ = std::fs::remove_dir_all(staging(data_dir, upload));
        Ok(())
    }

    /// Removes leftovers of uploads that were never finished (a restart, a closed tab).
    pub fn sweep(&self, data_dir: &Path) {
        self.map().retain(|_, u| u.active.elapsed() < IDLE);
        let open: HashSet<String> = self.map().keys().cloned().collect();
        let Ok(entries) = std::fs::read_dir(data_dir.join("uploads")) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let old = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age > STALE);
            if old && !open.contains(&*entry.file_name().to_string_lossy()) {
                // Also a single file: a restart in the middle of `sessions::delete`.
                let _ = std::fs::remove_dir_all(entry.path())
                    .or_else(|_| std::fs::remove_file(entry.path()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbitbot-up-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_failed_write_does_not_count_and_the_path_can_be_sent_again() {
        let (data, uploads) = (data_dir(), Uploads::default());
        let (upload, _) = uploads.start(&data, "bot", "Ordner").unwrap();
        assert!(uploads.put("bot", &upload, "a.txt", b"1").unwrap());
        // A file is in the way of the folder `a.txt/`: refused, and nothing is counted for it.
        assert!(uploads.put("bot", &upload, "a.txt/b.txt", b"22").is_err());
        assert!(uploads.put("bot", &upload, "a.txt/b.txt", b"22").is_err());
        let done = uploads.finish("bot", &upload).unwrap();
        assert_eq!((done.files, done.bytes), (1, 1));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn the_limits_hold_without_writing_500_mb() {
        let (data, uploads) = (data_dir(), Uploads::default());
        let (upload, _) = uploads.start(&data, "bot", "Ordner").unwrap();
        let put = |path: &str, body: &[u8]| uploads.put_within(2, 5, "bot", &upload, path, body);
        assert!(put("a", b"123").is_ok());
        assert_eq!(put("b", b"123").unwrap_err().code, "folder_too_large");
        assert!(put("b", b"12").is_ok());
        assert_eq!(put("c", b"").unwrap_err().code, "folder_too_many_files");
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn one_orbi_cannot_take_every_place() {
        let (data, uploads) = (data_dir(), Uploads::default());
        for _ in 0..MAX_OPEN_PER_BOT {
            uploads.start(&data, "greedy", "x").unwrap();
        }
        assert_eq!(
            uploads.start(&data, "greedy", "x").unwrap_err().code,
            "folder_busy"
        );
        assert!(uploads.start(&data, "other", "x").is_ok());
        let long = "ä".repeat(150);
        assert!(uploads.start(&data, "other", &long).is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn finish_waits_for_files_that_are_still_being_written() {
        let (data, uploads) = (data_dir(), Uploads::default());
        let (upload, _) = uploads.start(&data, "bot", "Ordner").unwrap();
        assert!(uploads.put("bot", &upload, "a.txt", b"1").unwrap());
        uploads.map().get_mut(&upload).unwrap().writing = 1; // a put between its count and its write
        assert_eq!(
            uploads.finish("bot", &upload).unwrap_err().code,
            "folder_still_writing"
        );
        uploads.map().get_mut(&upload).unwrap().writing = 0;
        assert_eq!(uploads.finish("bot", &upload).unwrap().files, 1);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn only_an_idle_upload_is_dropped_not_one_that_still_sends() {
        let (data, uploads) = (data_dir(), Uploads::default());
        let (slow, _) = uploads.start(&data, "bot", "a").unwrap();
        let (dead, _) = uploads.start(&data, "bot", "b").unwrap();
        let long_ago = Instant::now() - IDLE - Duration::from_secs(60);
        // Both started long ago; the slow one stored a file just now.
        uploads.map().get_mut(&slow).unwrap().active = long_ago;
        uploads.map().get_mut(&dead).unwrap().active = long_ago;
        assert!(uploads.put("bot", &slow, "x.txt", b"1").unwrap());
        uploads.start(&data, "other", "c").unwrap(); // a start sweeps the idle ones
        assert!(uploads.put("bot", &slow, "y.txt", b"1").unwrap());
        assert_eq!(
            uploads.put("bot", &dead, "x.txt", b"1").unwrap_err().code,
            "upload_unknown"
        );
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn sweep_removes_old_leftovers_but_not_open_or_fresh_uploads() {
        let (data, uploads) = (data_dir(), Uploads::default());
        let (open, _) = uploads.start(&data, "bot", "x").unwrap();
        let old_at = std::time::SystemTime::now() - STALE - Duration::from_secs(60);
        let leftover = |name: &str, old: bool| {
            let dir = data.join("uploads").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if old {
                std::fs::File::open(&dir)
                    .unwrap()
                    .set_modified(old_at)
                    .unwrap();
            }
            dir
        };
        // A restart forgot these: one is old, one is fresh. The open upload is old on disk too.
        let (old, fresh) = (leftover("old", true), leftover("fresh", false));
        std::fs::File::open(staging(&data, &open))
            .unwrap()
            .set_modified(old_at)
            .unwrap();
        let file = data.join("uploads").join("gone-file");
        std::fs::write(&file, "Gespräch").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old_at)
            .unwrap();
        uploads.sweep(&data);
        assert!(!old.exists() && fresh.exists());
        assert!(!file.exists());
        assert!(staging(&data, &open).exists());
        std::fs::remove_dir_all(&data).unwrap();
    }
}
