//! Brand favicons for the chat cards (`core/brand-logos.js`): `GET /api/logos/{domain}` gives the
//! favicon of a shop or airline that has no vendored mark. The server asks the brand's own site
//! (`https://{domain}/favicon.ico`) once, never a third-party favicon service, so no outside service
//! learns which shops the user looks at. The fetch uses the guarded fetcher of the price watch
//! (https only, public addresses only, redirects checked again, size cap). Only ICO, PNG, GIF, JPEG
//! and WebP are kept, recognised by their first bytes; SVG is refused (it can carry script). A
//! picture is kept 30 days, a miss 1 day (an empty file), then removed; the folder stays below 20 MB.
//!
//! The icon in front of a chat link (`core/markdown.js`) and a card logo taken from the card's own
//! `domain` or `url` (`core/brand-logos.js`) ask with `?cached=1` and only get what is already on
//! disk ([`stored`]): a link or a card is written by an Orbi or by whoever slipped it words, so
//! showing it must never make the server call that site. Fresh fetches are left to the sites the
//! client lists itself (airlines, parcel carriers, big shops) and the shop of a pay card, which the server
//! visits anyway to fill the checkout. Otherwise a unique subdomain
//! would tell its owner that the message was read and where the server is, and a long list of
//! sources would use up the budget of the cards.

use crate::place::Throttle;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// A favicon is a few KB; anything beyond this is not one.
pub const MAX_BYTES: usize = 64 * 1024;
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const MISS_AGE: Duration = Duration::from_secs(24 * 3600);
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;
const AGENT: &str = "Mozilla/5.0 (compatible; OrbitBot brand logo)";
/// New sites asked: a burst of 12 (one chat full of cards), then one every 2 seconds.
static BUCKET: LazyLock<Throttle> = LazyLock::new(|| Throttle::new(12.0, Duration::from_secs(2)));
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A lower-case host name with at least one dot and a letter TLD: no IP address, no port, no path.
pub fn valid_domain(domain: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    domain.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_lowercase()))
        && domain != "localhost"
        && !domain.ends_with(".localhost")
        && !domain.ends_with(".local")
        && !domain.ends_with(".internal")
}

/// The content type of a picture by its first bytes, `None` for anything else (SVG, HTML …).
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() > 6 {
        Some("image/x-icon")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if is_avif(bytes) {
        Some("image/avif")
    } else {
        None
    }
}

/// An AVIF names itself in the brands of its first box (a HEIC has the same box with other brands).
fn is_avif(bytes: &[u8]) -> bool {
    let Some(size) = bytes.first_chunk::<4>().map(|b| u32::from_be_bytes(*b)) else {
        return false;
    };
    let end = bytes.len().min(size as usize).min(256);
    bytes.get(4..8) == Some(b"ftyp")
        && bytes
            .get(8..end)
            .is_some_and(|brands| brands.as_chunks::<4>().0.contains(b"avif"))
}

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("logos")
}

/// What the disk says: `Some(Some(bytes))` a fresh picture, `Some(None)` a fresh miss, `None` ask again.
fn cached(path: &Path) -> Option<Option<Vec<u8>>> {
    let meta = std::fs::metadata(path).ok()?;
    let age = SystemTime::now()
        .duration_since(meta.modified().ok()?)
        .unwrap_or_default();
    if meta.len() == 0 {
        return (age < MISS_AGE).then_some(None);
    }
    if age > MAX_AGE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    image_type(&bytes).map(|_| Some(bytes))
}

fn store(data_dir: &Path, domain: &str, bytes: &[u8]) {
    let dir = folder(data_dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let temp = dir.join(format!(
        "{domain}.{}.tmp",
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    if std::fs::write(&temp, bytes).is_ok() && std::fs::rename(&temp, dir.join(domain)).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    prune(&dir, MAX_TOTAL_BYTES);
}

/// Removes what is past its time (a picture after 30 days, a miss after 1 day: nothing else would,
/// since an empty miss weighs nothing), then keeps the folder below `max_total` bytes; the oldest
/// files go first.
fn prune(dir: &Path, max_total: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut files: Vec<(PathBuf, SystemTime, u64)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((e.path(), meta.modified().ok()?, meta.len()))
        })
        .filter(|(path, modified, size)| {
            let keep = if *size == 0 { MISS_AGE } else { MAX_AGE };
            let expired = now.duration_since(*modified).is_ok_and(|age| age > keep);
            !(expired && std::fs::remove_file(path).is_ok())
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.2).sum();
    files.sort_by_key(|f| f.1);
    for (path, _, size) in files {
        if total <= max_total {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

/// The favicon of `domain` and its content type, only from disk: never asks the site. `None` for an
/// unknown site, a stored miss or a name that is not a plain domain.
pub fn stored(data_dir: &Path, domain: &str) -> Option<(Vec<u8>, &'static str)> {
    if !valid_domain(domain) {
        return None;
    }
    let bytes = cached(&folder(data_dir).join(domain))??;
    let kind = image_type(&bytes)?;
    Some((bytes, kind))
}

/// The favicon of `domain` and its content type, from disk or fetched once; `None` when the site
/// has none we accept, or when too many new sites were asked just now (then nothing is stored).
pub async fn logo(data_dir: &Path, domain: &str) -> Option<(Vec<u8>, &'static str)> {
    if !valid_domain(domain) {
        return None;
    }
    let path = folder(data_dir).join(domain);
    if let Some(hit) = cached(&path) {
        let bytes = hit?;
        let kind = image_type(&bytes)?;
        return Some((bytes, kind));
    }
    BUCKET.reserve(Instant::now(), Duration::ZERO)?;
    let fetched =
        crate::shop::watch::fetch_bytes(&format!("https://{domain}/favicon.ico"), MAX_BYTES, AGENT)
            .await
            .ok()
            .filter(|b| image_type(b).is_some());
    let dir = data_dir.to_path_buf();
    let name = domain.to_string();
    let keep = fetched.clone().unwrap_or_default();
    let _ = tokio::task::spawn_blocking(move || store(&dir, &name, &keep)).await;
    let bytes = fetched?;
    let kind = image_type(&bytes)?;
    Some((bytes, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_public_host_names_are_domains() {
        for ok in [
            "zalando.de",
            "eurowings.com",
            "shop.example.co.uk",
            "gls-pakete.de",
        ] {
            assert!(valid_domain(ok), "{ok}");
        }
        for bad in [
            "localhost",
            "127.0.0.1",
            "10.0.0.1",
            "[::1]",
            "example",
            "Example.com",
            "example.com:8080",
            "example.com/x",
            "../etc/passwd",
            "..",
            ".example.com",
            "-a.com",
            "a.local",
            "metadata.google.internal",
            "",
        ] {
            assert!(!valid_domain(bad), "{bad}");
        }
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes_and_svg_is_refused() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(
            image_type(&[0, 0, 1, 0, 1, 0, 16, 16]),
            Some("image/x-icon")
        );
        assert_eq!(image_type(b"GIF89a.."), Some("image/gif"));
        assert_eq!(image_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        for avif in [
            &b"\0\0\0\x14ftypavif\0\0\0\0mif1"[..],
            b"\0\0\0\x18ftypmif1\0\0\0\0mif1avif",
        ] {
            assert_eq!(image_type(avif), Some("image/avif"));
        }
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heicavif";
        assert_eq!(image_type(heic), None);
        assert_eq!(image_type(b"\0\0\0\x02ftyp"), None);
        assert_eq!(
            image_type(b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>"),
            None
        );
        assert_eq!(image_type(b"<!DOCTYPE html>"), None);
        assert_eq!(image_type(b""), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitbot-logos-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn a_stored_picture_and_a_stored_miss_are_answered_from_disk() {
        let dir = temp_dir("disk");
        store(&dir, "shop.example", b"\x89PNG\r\n\x1a\nxx");
        store(&dir, "none.example", b"");
        let (bytes, kind) = logo(&dir, "shop.example").await.unwrap();
        assert_eq!(kind, "image/png");
        assert!(bytes.starts_with(b"\x89PNG"));
        assert!(logo(&dir, "none.example").await.is_none());
        assert!(logo(&dir, "127.0.0.1").await.is_none());
        assert_eq!(stored(&dir, "shop.example").unwrap().1, "image/png");
        assert!(stored(&dir, "none.example").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stored_only_lookup_of_an_unknown_site_writes_nothing() {
        let dir = temp_dir("stored");
        assert!(stored(&dir, "unknown.example").is_none());
        assert!(stored(&dir, "../etc/passwd").is_none());
        assert!(!folder(&dir).exists());
    }

    #[test]
    fn the_folder_stays_below_its_cap_oldest_first() {
        let dir = temp_dir("cap");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..5 {
            std::fs::write(dir.join(format!("s{i}.example")), vec![1u8; 100]).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
        prune(&dir, 250);
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().all(|n| n == "s3.example" || n == "s4.example"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expired_pictures_and_misses_leave_the_disk() {
        // The folder says which shops the user looked at: what is no longer used goes.
        let dir = temp_dir("expire");
        std::fs::create_dir_all(&dir).unwrap();
        let aged = |name: &str, bytes: &[u8], by: Duration| {
            std::fs::write(dir.join(name), bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(dir.join(name))
                .unwrap()
                .set_modified(SystemTime::now() - by)
                .unwrap();
        };
        let png = b"\x89PNG\r\n\x1a\nxx";
        aged("old.example", png, MAX_AGE + Duration::from_secs(60));
        aged("miss.example", b"", MISS_AGE + Duration::from_secs(60));
        aged("young.example", png, MISS_AGE + Duration::from_secs(60));
        aged("fresh-miss.example", b"", Duration::from_secs(60));
        prune(&dir, MAX_TOTAL_BYTES);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["fresh-miss.example", "young.example"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
