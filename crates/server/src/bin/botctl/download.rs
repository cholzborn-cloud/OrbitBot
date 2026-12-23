//! `botctl browser download` straight on a Mac (ADR 38). `agent-browser download` refuses with a browser
//! it did not start itself, so an Orbi went around the browser with `curl`, without its login. There a
//! click is enough: the file lands in the folder `ORBITBOT_DOWNLOADS`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A click that downloads something shows a file within this time.
const START: Duration = Duration::from_secs(20);
/// A large file may take long, but not for ever.
const END: Duration = Duration::from_secs(10 * 60);
const LOOK: Duration = Duration::from_millis(150);
/// Chrome's name for a file that is not complete yet
const PART: &str = ".crdownload";

/// The link and the file of `download <link> [<file>]`, when that is the command.
pub fn wanted(args: &[String]) -> Option<(&str, Option<&str>)> {
    match args {
        [verb, link] if verb == "download" => Some((link, None)),
        [verb, link, to] if verb == "download" => Some((link, Some(to))),
        _ => None,
    }
}

type Files = HashMap<PathBuf, (u64, Option<SystemTime>)>;

fn files(folder: &Path) -> Files {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            Some((e.path(), (meta.len(), meta.modified().ok())))
        })
        .collect()
}

/// Clicks and waits for the complete file. `start` is how long nothing may happen.
fn fetch(
    folder: &Path,
    start: Duration,
    click: impl FnOnce() -> Result<(), String>,
) -> Result<PathBuf, String> {
    let before = files(folder);
    click()?;
    let clicked = Instant::now();
    loop {
        let now = files(folder);
        let is_part = |path: &PathBuf| path.to_string_lossy().ends_with(PART);
        let loading = now.keys().any(|p| is_part(p) && !before.contains_key(p));
        let done = now
            .iter()
            .find(|(path, seen)| !is_part(path) && before.get(*path) != Some(seen));
        match done {
            // Chrome puts an empty file under the final name first.
            Some((path, _)) if !loading => return Ok(path.clone()),
            _ if clicked.elapsed() > END => {
                return Err("The download is still not complete. Look into downloads/.".into());
            }
            None if !loading && clicked.elapsed() > start => {
                return Err("The click started no download. Look at the page: `botctl browser snapshot -i`.".into());
            }
            _ => std::thread::sleep(LOOK),
        }
    }
}

/// Moves the file where the Orbi wants it; into a folder under its own name.
fn put(file: PathBuf, to: Option<&str>) -> Result<PathBuf, String> {
    let Some(to) = to.map(PathBuf::from) else {
        return Ok(file);
    };
    let to = match file.file_name() {
        Some(name) if to.is_dir() => to.join(name),
        _ => to,
    };
    if let Some(folder) = to.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    // Not only a new name: `$TMPDIR` may lie on another volume.
    std::fs::rename(&file, &to)
        .or_else(|_| std::fs::copy(&file, &to).and_then(|_| std::fs::remove_file(&file)))
        .map_err(|e| format!("The file is in {}. {}: {e}", file.display(), to.display()))?;
    Ok(to)
}

pub fn run(
    folder: &Path,
    to: Option<&str>,
    click: impl FnOnce() -> Result<(), String>,
) -> Result<String, String> {
    let file = put(fetch(folder, START, click)?, to)?;
    Ok(format!("Downloaded to {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("botctl-load-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_download_is_a_download() {
        let args = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(wanted(&args(&["download", "@e1"])), Some(("@e1", None)));
        assert_eq!(
            wanted(&args(&["download", "@e1", "a.pdf"])),
            Some(("@e1", Some("a.pdf")))
        );
        assert_eq!(wanted(&args(&["click", "@e1"])), None);
        assert_eq!(wanted(&args(&["download"])), None);
    }

    #[test]
    fn a_download_is_taken_when_it_is_complete() {
        let dir = folder("whole");
        std::fs::write(dir.join("old.pdf"), "old").unwrap();
        let loads = dir.clone();
        let said = run(&dir, dir.join("mine/new.pdf").to_str(), || {
            std::thread::spawn(move || {
                std::fs::write(loads.join("new.pdf"), "").unwrap();
                std::fs::write(loads.join("new.pdf.crdownload"), "ha").unwrap();
                std::thread::sleep(LOOK * 3);
                std::fs::write(loads.join("new.pdf.crdownload"), "whole").unwrap();
                std::fs::rename(loads.join("new.pdf.crdownload"), loads.join("new.pdf")).unwrap();
            });
            std::thread::sleep(LOOK);
            Ok(())
        });
        assert!(said.unwrap().ends_with("mine/new.pdf"));
        let text = std::fs::read_to_string(dir.join("mine/new.pdf")).unwrap();
        assert_eq!(text, "whole");
        assert!(!dir.join("new.pdf").exists() && dir.join("old.pdf").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_same_name_again_is_a_new_file() {
        let dir = folder("again");
        std::fs::write(dir.join("a.pdf"), "old").unwrap();
        let file = fetch(&dir, LOOK, || {
            std::fs::write(dir.join("a.pdf"), "newer").map_err(|e| e.to_string())
        });
        assert_eq!(file.unwrap(), dir.join("a.pdf"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_click_without_a_download_says_so() {
        let dir = folder("none");
        let said = fetch(&dir, LOOK, || Ok(())).unwrap_err();
        assert!(said.contains("no download"), "{said}");
        assert_eq!(
            fetch(&dir, LOOK, || Err("no such link".into())).unwrap_err(),
            "no such link"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
