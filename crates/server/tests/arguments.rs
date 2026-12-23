//! `orbitbotd` with an argument answers or fails, and never becomes a server: nothing is made on disk.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Runs the program in an empty folder with a data folder that does not exist yet. A server that
/// starts all the same is ended after a while instead of blocking the test.
fn run(name: &str, args: &[&str]) -> (Output, Vec<PathBuf>) {
    let root = std::env::temp_dir().join(format!("orbitbot-args-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_orbitbotd"))
        .args(args)
        .current_dir(&root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &root)
        .env("DATA_DIR", root.join("data"))
        .env("HOST", "127.0.0.1")
        .env("PORT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > end {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let left = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let _ = std::fs::remove_dir_all(&root);
    (output, left)
}

#[test]
fn version_and_help_answer_and_start_nothing() {
    for flag in ["--version", "-V"] {
        let (output, left) = run("version", &[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!("orbitbotd {}", env!("CARGO_PKG_VERSION"))
        );
        assert!(left.is_empty(), "{flag}: {left:?}");
    }
    for flag in ["--help", "-h"] {
        let (output, left) = run("help", &[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("--version"));
        assert!(left.is_empty(), "{flag}: {left:?}");
    }
}

#[test]
fn an_unknown_argument_fails_and_starts_nothing() {
    for args in [&["--verison"][..], &["serve"], &["--version", "x"], &[""]] {
        let (output, left) = run("unknown", args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("unknown argument"));
        assert!(left.is_empty(), "{args:?}: {left:?}");
    }
}
