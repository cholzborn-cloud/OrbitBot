//! The data of the app's maps (step 7, D11; since 2026-12-18 vector tiles): the tiles of
//! OpenFreeMap, OpenStreetMap data in the OpenMapTiles schema, free without a key or a limit.
//! Only the server asks for them, so the user's address stays hidden; `map_render.rs` draws them.
//! Tiles are kept on disk for 7 days, and an older one still serves when the service does not answer.

use crate::place::{self, Throttle};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

const OPENFREEMAP: &str = "https://tiles.openfreemap.org";
/// The data end at this zoom; closer views draw the same tiles larger.
pub const MAX_ZOOM: u32 = 14;
/// How long a stored tile counts as fresh.
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// The middle of a large city is about 700 KB; anything beyond this is not a tile.
const MAX_BYTES: usize = 6 * 1024 * 1024;
/// The address of the newest data set is asked again after this.
const SOURCE_AGE: Duration = Duration::from_secs(24 * 3600);

/// The tile folder never grows beyond this; the oldest tiles go first.
const MAX_TOTAL_BYTES: u64 = 400 * 1024 * 1024;
/// Makes every temporary file name unique, so two requests for one tile never share a file.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The service sets no limit; this only keeps a runaway client from flooding it.
static BUCKET: LazyLock<Throttle> =
    LazyLock::new(|| Throttle::new(40.0, Duration::from_millis(100)));
/// When the address was asked, at which service, and the address.
static SOURCE: Mutex<Option<(Instant, String, String)>> = Mutex::new(None);

fn cache_path(data_dir: &Path, z: u32, x: u32, y: u32) -> PathBuf {
    data_dir
        .join("tiles")
        .join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.pbf"))
}

fn is_fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| {
            !SystemTime::now()
                .duration_since(at)
                .is_ok_and(|a| a > MAX_AGE)
        })
}

/// A failed write only costs the next request another fetch.
fn store(path: &Path, bytes: &[u8]) {
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let temp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    if std::fs::write(&temp, bytes).is_ok() && std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

/// One vector tile: from the disk when it is younger than 7 days, else from `upstream` and then
/// stored. `None` when there is none to be had.
pub fn tile(data_dir: &Path, upstream: &str, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    if z > MAX_ZOOM || x >> z != 0 || y >> z != 0 {
        return None;
    }
    let path = cache_path(data_dir, z, x, y);
    if !is_fresh(&path)
        && let Some(bytes) = fetch(upstream, z, x, y)
    {
        store(&path, &bytes);
        return Some(bytes);
    }
    std::fs::read(&path).ok()
}

/// `<base>/planet/<date>/{z}/{x}/{y}.pbf`, from the service's own description of its data.
fn source(upstream: &str) -> Option<String> {
    let mut known = SOURCE.lock().unwrap_or_else(|e| e.into_inner());
    let last = known.as_ref().filter(|(_, base, _)| base == upstream);
    if let Some((at, _, url)) = last
        && at.elapsed() < SOURCE_AGE
    {
        return Some(url.clone());
    }
    let asked = || -> Option<String> {
        let answer: Value = place::client()
            .ok()?
            .get(format!("{upstream}/planet"))
            .send()
            .ok()
            .filter(|r| r.status().is_success())?
            .json()
            .ok()?;
        let url = answer["tiles"][0].as_str()?;
        // Only the service itself, never another host it might name.
        (url.starts_with(&format!("{upstream}/")) && url.contains("{z}/{x}/{y}"))
            .then(|| url.to_string())
    };
    match asked() {
        Some(url) => {
            *known = Some((Instant::now(), upstream.to_string(), url.clone()));
            Some(url)
        }
        // The old address still works for a while.
        None => last.map(|(_, _, url)| url.clone()),
    }
}

fn fetch(upstream: &str, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    if !BUCKET.acquire(Duration::from_secs(5)) {
        return None;
    }
    let url = source(upstream)?
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string());
    let response = place::client().ok()?.get(url).send().ok()?;
    if !response.status().is_success() {
        // The data set may be gone for a newer one: ask for its address again next time.
        *SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return None;
    }
    let bytes = response.bytes().ok()?;
    (bytes.len() <= MAX_BYTES).then(|| bytes.to_vec())
}

/// The upstream base for this process: OpenFreeMap, or the loopback fake of `TRAVEL_UPSTREAM`.
pub fn upstream_base() -> String {
    place::upstream(OPENFREEMAP, "openfreemap")
}

/// The daily tidy: deletes tiles older than [`MAX_AGE`] (and stray temporary files), then the
/// oldest ones until the folder is below [`MAX_TOTAL_BYTES`], and removes empty folders.
/// Returns how many files went.
pub fn prune(data_dir: &Path) -> usize {
    prune_with(data_dir, MAX_AGE, MAX_TOTAL_BYTES)
}

fn prune_with(data_dir: &Path, max_age: Duration, max_total: u64) -> usize {
    let root = data_dir.join("tiles");
    let mut files = Vec::new();
    collect(&root, &mut files);
    let now = SystemTime::now();
    let mut removed = 0;
    let mut kept = Vec::new();
    for (path, modified, size) in files {
        let old = now.duration_since(modified).is_ok_and(|a| a > max_age);
        let temp = path.extension().is_some_and(|e| e == "tmp");
        if (old || temp) && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        } else {
            kept.push((path, modified, size));
        }
    }
    let mut total: u64 = kept.iter().map(|k| k.2).sum();
    kept.sort_by_key(|k| k.1);
    for (path, _, size) in kept {
        if total <= max_total {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
            removed += 1;
        }
    }
    remove_empty(&root, true);
    removed
}

fn collect(dir: &Path, out: &mut Vec<(PathBuf, SystemTime, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            collect(&path, out);
        } else if let Ok(modified) = meta.modified() {
            out.push((path, modified, meta.len()));
        }
    }
}

/// Removes empty folders below `dir`; `dir` itself stays when `keep` is set.
fn remove_empty(dir: &Path, keep: bool) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.metadata().is_ok_and(|m| m.is_dir()) {
            remove_empty(&entry.path(), false);
        }
    }
    if !keep {
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TINY: &[u8] = b"a tile";

    /// A loopback OpenFreeMap that counts the tiles it gives; `ok` false makes every tile a 500.
    fn fake(ok: bool) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let (seen, own) = (hits.clone(), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let about = buf[..n].starts_with(b"GET /planet HTTP");
                let body = if about {
                    format!(r#"{{"tiles":["{own}/planet/1/{{z}}/{{x}}/{{y}}.pbf"]}}"#).into_bytes()
                } else {
                    seen.fetch_add(1, Ordering::SeqCst);
                    if ok { TINY.to_vec() } else { Vec::new() }
                };
                let status = if about || ok { "200 OK" } else { "500 Oops" };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (base, hits)
    }

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitbot-tiles-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_tile_outside_the_grid_is_refused() {
        let dir = temp();
        let (base, hits) = fake(true);
        for (z, x, y) in [(15, 0, 0), (2, 4, 0), (2, 0, 4), (0, 1, 0)] {
            assert_eq!(tile(&dir, &base, z, x, y), None, "{z}/{x}/{y}");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_stored_tile_needs_no_upstream() {
        let dir = temp();
        let (base, hits) = fake(true);
        assert_eq!(tile(&dir, &base, 5, 10, 12).unwrap(), TINY);
        assert!(cache_path(&dir, 5, 10, 12).exists());
        assert_eq!(tile(&dir, &base, 5, 10, 12).unwrap(), TINY);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(tile(&dir, "http://127.0.0.1:1", 5, 10, 12).unwrap(), TINY);
    }

    #[test]
    fn an_old_tile_is_fetched_again_and_serves_while_the_upstream_is_broken() {
        let dir = temp();
        let path = cache_path(&dir, 4, 3, 2);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"old").unwrap();
        age(&path, MAX_AGE + Duration::from_secs(3600));
        let (broken, _) = fake(false);
        assert_eq!(tile(&dir, &broken, 4, 3, 2).unwrap(), b"old");
        assert_eq!(tile(&dir, &broken, 4, 3, 3), None);
        let (base, hits) = fake(true);
        assert_eq!(tile(&dir, &base, 4, 3, 2).unwrap(), TINY);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(is_fresh(&path));
    }

    fn age(path: &Path, by: Duration) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - by)
            .unwrap();
    }

    #[test]
    fn prune_drops_old_tiles_and_keeps_fresh_ones() {
        let dir = temp();
        let old = cache_path(&dir, 5, 1, 1);
        let fresh_one = cache_path(&dir, 6, 2, 2);
        for p in [&old, &fresh_one] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, TINY).unwrap();
        }
        age(&old, MAX_AGE + Duration::from_secs(3600));
        assert_eq!(prune(&dir), 1);
        assert!(!old.exists());
        assert!(fresh_one.exists());
        // The emptied folders are gone, the used ones stay.
        assert!(!dir.join("tiles/5").exists());
        assert!(dir.join("tiles/6/2").exists());
    }

    #[test]
    fn prune_caps_the_total_size_oldest_first() {
        let dir = temp();
        let paths: Vec<_> = (0..3).map(|y| cache_path(&dir, 4, 1, y)).collect();
        for (i, p) in paths.iter().enumerate() {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, TINY).unwrap();
            age(p, Duration::from_secs(3600 * (3 - i as u64)));
        }
        let room = (TINY.len() * 2) as u64;
        assert_eq!(prune_with(&dir, MAX_AGE, room), 1);
        assert!(!paths[0].exists());
        assert!(paths[1].exists() && paths[2].exists());
    }

    #[test]
    fn two_fetches_of_one_tile_leave_a_whole_picture() {
        let dir = temp();
        let (base, _) = fake(true);
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let (d, b) = (dir.clone(), base.clone());
                std::thread::spawn(move || tile(&d, &b, 6, 7, 8))
            })
            .collect();
        for h in handles {
            assert_eq!(h.join().unwrap().unwrap(), TINY);
        }
        assert_eq!(std::fs::read(cache_path(&dir, 6, 7, 8)).unwrap(), TINY);
        let left: Vec<_> = std::fs::read_dir(dir.join("tiles/6/7")).unwrap().collect();
        assert_eq!(left.len(), 1, "no temporary file stays behind");
    }
}
