//! Step 6 night, package B3: an Orbi that misses the Mac while it works for the user is woken
//! once when the Mac is back, and one Orbi at a time drives the Mac UI. Against a real
//! `orbitbotd` with throwaway data, the fake harness and a stand-in for the Mac app's bridge.

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

/// An empty folder for the Mac sockets; the server looks there for the bridge.
fn socket_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ob-macwait-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A bridge that answers every request with an empty JSON object.
fn bridge(socket: &Path) {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // A bare connect (the server checking for the Mac) sends nothing.
            if common::read_http_request(&mut stream).is_none() {
                continue;
            }
            let answer = br#"{"exitCode":0,"stdout":"ok\n","stderr":"","apps":[]}"#;
            let head = format!(
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                answer.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(answer);
        }
    });
}

fn mission_status(server: &Server) -> String {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row("SELECT status FROM missions", [], |row| row.get(0))
        .unwrap()
}

fn events(server: &Server, bot: &str) -> Vec<Value> {
    server
        .messages(bot)
        .into_iter()
        .filter(|m| m["role"] == "event")
        .collect()
}

#[test]
fn an_orbi_that_missed_the_mac_is_woken_once_when_it_is_back() {
    let dir = socket_dir("wake");
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    let order = server.send_text(&a, "job:plan:1:macui:silent");
    server.wait_idle(&a);

    let tried = server.control(&format!("{a}.macui"));
    assert!(tried.starts_with("1|"), "{tried}");
    assert!(tried.contains("Mac not connected"), "{tried}");
    assert!(tried.contains("weckt dich"), "{tried}");
    assert_eq!(mission_status(&server), "waiting_mac");
    assert!(events(&server, &a).is_empty());

    bridge(&dir.join("mac-1.sock"));
    let wake = wait_for("the wake-up", Duration::from_secs(25), || {
        events(&server, &a).into_iter().next()
    });
    server.wait_idle(&a);
    // An event of the server that continues the order: no word of the user, no approval waived.
    assert!(
        wake["text"]
            .as_str()
            .unwrap()
            .contains("Der Mac ist wieder verbunden"),
        "{wake}"
    );
    assert_eq!(wake["card"]["continues"], order["id"]);
    assert_eq!(mission_status(&server), "running");

    // The watcher ticks again and finds nobody to wake. (The plan is still open after the silent
    // turn, so a finish reminder may follow: that is another event.)
    std::thread::sleep(Duration::from_secs(12));
    let wakes = events(&server, &a)
        .into_iter()
        .filter(|e| {
            e["text"]
                .as_str()
                .unwrap()
                .contains("Der Mac ist wieder verbunden")
        })
        .count();
    assert_eq!(wakes, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_wake_up_when_the_user_wrote_in_the_meantime() {
    let dir = socket_dir("user");
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    server.send_text(&a, "job:macui:silent");
    server.wait_idle(&a);
    assert!(server.control(&format!("{a}.macui")).contains("weckt dich"));

    server.send_text(&a, "job:reply:ok");
    server.wait_idle(&a);
    bridge(&dir.join("mac-1.sock"));
    std::thread::sleep(Duration::from_secs(12));
    assert!(events(&server, &a).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_orbi_at_a_time_drives_the_mac_ui() {
    let dir = socket_dir("lease");
    bridge(&dir.join("mac-1.sock"));
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Ben"));

    server.send_text(&a, "job:macui:silent");
    server.wait_idle(&a);
    assert!(server.control(&format!("{a}.macui")).starts_with("0|"));

    // Another Orbi is told to wait; `run` is no UI call and goes through.
    server.send_text(&b, "job:macui:macrun:silent");
    server.wait_idle(&b);
    let busy = server.control(&format!("{b}.macui"));
    assert!(busy.starts_with("1|"), "{busy}");
    assert!(busy.contains("Den Mac bedient gerade"), "{busy}");
    assert!(
        server.control(&format!("{b}.macrun")).starts_with("0|"),
        "run is not locked"
    );

    // The holder renews its lease with every call.
    server.send_text(&a, "job:macui:silent");
    server.wait_idle(&a);
    assert_eq!(
        server.control(&format!("{a}.macui")).lines().count(),
        2,
        "{}",
        server.control(&format!("{a}.macui"))
    );
    assert!(
        server
            .control(&format!("{a}.macui"))
            .lines()
            .all(|l| l.starts_with("0|"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a sleeping or offline Mac looks like until sshd drops the session: the socket accepts
/// and nothing ever comes back.
fn silent_bridge(socket: &Path) {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            held.extend(stream);
        }
    });
}

#[test]
fn a_mac_that_accepts_and_stays_silent_is_not_connected() {
    let dir = socket_dir("silent");
    let socket = dir.join("mac-1.sock");
    silent_bridge(&socket);
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    let started = std::time::Instant::now();
    server.send_text(&a, "job:macui:silent");
    let tried = wait_for("the Mac answer", Duration::from_secs(30), || {
        Some(server.control(&format!("{a}.macui"))).filter(|out| !out.is_empty())
    });
    assert!(tried.contains("Mac not connected"), "{tried}");
    assert!(tried.contains("weckt dich"), "{tried}");
    assert!(started.elapsed() < Duration::from_secs(30), "{tried}");
    server.wait_idle(&a);
    assert_eq!(server.get("/api/mac").body["connected"], false);

    // The watcher ticks: the silent socket wakes nobody.
    std::thread::sleep(Duration::from_secs(12));
    assert!(events(&server, &a).is_empty());

    std::fs::remove_file(&socket).unwrap();
    bridge(&socket);
    wait_for("the wake-up", Duration::from_secs(25), || {
        events(&server, &a).into_iter().next()
    });
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(12));
    let wakes = events(&server, &a)
        .into_iter()
        .filter(|e| {
            e["text"]
                .as_str()
                .unwrap()
                .contains("Der Mac ist wieder verbunden")
        })
        .count();
    assert_eq!(wakes, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `botctl mac push` of a large file the Mac refuses at once (the file exists): the whole way
/// back says so, not "Broken pipe".
#[test]
fn a_big_push_the_mac_refuses_says_why() {
    use std::io::{Read, Write};
    let dir = socket_dir("early");
    let listener = std::os::unix::net::UnixListener::bind(dir.join("mac-1.sock")).unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let (status, body) = if buf[..n].starts_with(b"GET /mac/info") {
                ("200 OK", "{}")
            } else {
                ("409 X", r#"{"error":"already exists"}"#)
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    let big = server.control.join("big.bin");
    std::fs::write(&big, vec![0u8; 60 * 1024 * 1024]).unwrap();
    server.write_control(
        "push.sh",
        &format!(
            "out=$(botctl mac push '{}' '~/x' 2>&1); printf '%s|%s\\n' \"$?\" \"$out\"\n",
            big.display()
        ),
    );
    server.send_text(&a, "job:relayscript:push:silent");
    let out = wait_for("the push", Duration::from_secs(60), || {
        Some(server.control(&format!("{a}.push"))).filter(|out| !out.is_empty())
    });
    assert!(out.starts_with("1|already exists"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
