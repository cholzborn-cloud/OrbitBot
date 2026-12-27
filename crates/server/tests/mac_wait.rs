//! Step 6 night, package B3: an Orbi that misses the Mac while it works for the user is woken
//! once when the Mac is back, and one Orbi at a time drives the Mac UI. Against a real
//! `orbitbotd` with throwaway data, the fake harness and a stand-in for the Mac app's bridge.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// What the stand-in for the Mac does with everything but `GET /mac/info`.
#[derive(Clone, Copy, PartialEq)]
enum Mac {
    Works,
    /// The user switched the access off: this answers `/mac/info`, too.
    Paused,
    /// Takes the request and closes without an answer, like a tunnel that breaks.
    Breaks,
    /// Works on it until the server hangs up.
    Busy,
}

struct Stand {
    mode: Mutex<Mac>,
    /// The paths that came, without `/mac/info`.
    asked: Mutex<Vec<String>>,
    /// When the server hung up on a `Busy` Mac.
    left: Mutex<Option<Instant>>,
}

const PAUSED: &str = r#"{"error":"Der Mac-Zugriff ist pausiert. Du kannst ihn in den Einstellungen unter „Mac und Diktieren“ wieder einschalten."}"#;

fn stand(socket: &Path, mode: Mac) -> Arc<Stand> {
    let stand = Arc::new(Stand {
        mode: Mutex::new(mode),
        asked: Mutex::default(),
        left: Mutex::default(),
    });
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let mac = stand.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mac = mac.clone();
            std::thread::spawn(move || {
                let Some(request) = common::read_http_request(&mut stream) else {
                    return;
                };
                let text = String::from_utf8_lossy(&request);
                let path = text.split_whitespace().nth(1).unwrap_or_default();
                // Only what the Orbi asked for, not the looks of the server around it.
                let own = path != "/mac/info"
                    && !text.contains("list_apps")
                    && !text.contains("list_windows");
                if own {
                    mac.asked.lock().unwrap().push(path.to_owned());
                }
                let mode = *mac.mode.lock().unwrap();
                let (status, answer) = match mode {
                    Mac::Paused => (403, PAUSED),
                    Mac::Breaks if own => return,
                    Mac::Busy if own => {
                        let _ = stream.read(&mut [0u8; 1]);
                        *mac.left.lock().unwrap() = Some(Instant::now());
                        return;
                    }
                    _ => (
                        200,
                        r#"{"exitCode":0,"stdout":"ok\n","stderr":"","apps":[]}"#,
                    ),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            });
        }
    });
    stand
}

/// Lets the Orbi run `command` in a turn for the user; its output comes with [`said`].
fn try_it(server: &Server, bot: &str, name: &str, command: &str) {
    server.write_control(
        &format!("{name}.sh"),
        &format!("out=$({command} 2>&1); printf '%s|%s\\n' \"$?\" \"$out\"\n"),
    );
    server.send_text(bot, &format!("job:relayscript:{name}:silent"));
}

fn said(server: &Server, bot: &str, name: &str) -> String {
    wait_for("the answer of the command", Duration::from_secs(40), || {
        Some(server.control(&format!("{bot}.{name}"))).filter(|out| !out.is_empty())
    })
}

fn wakes(server: &Server, bot: &str) -> usize {
    events(server, bot)
        .iter()
        .filter(|e| {
            e["text"]
                .as_str()
                .unwrap()
                .contains("Der Mac ist wieder verbunden")
        })
        .count()
}

/// The bridge ends a command when the server hangs up, so a Stop has to get that far.
#[test]
fn stop_in_the_chat_hangs_up_on_the_mac() {
    let dir = socket_dir("stop");
    let mac = stand(&dir.join("mac-1.sock"), Mac::Busy);
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    for (name, command, path) in [
        ("run", "botctl mac run 'sleep 60'", "/mac/run"),
        ("ui", "botctl mac ui call get_screen_size '{}'", "/mac/ui"),
    ] {
        mac.asked.lock().unwrap().clear();
        *mac.left.lock().unwrap() = None;
        try_it(&server, &a, name, command);
        wait_for("the command on the Mac", Duration::from_secs(30), || {
            let asked = mac.asked.lock().unwrap();
            asked.iter().any(|p| p == path).then_some(())
        });
        assert!(mac.left.lock().unwrap().is_none(), "{name}");
        let stop = Instant::now();
        let r = server.post(&format!("/api/bots/{a}/stop"), json!({}));
        assert_eq!(r.status, 200, "{}", r.body);
        let left = wait_for("the end of the request", Duration::from_secs(20), || {
            *mac.left.lock().unwrap()
        });
        assert!(left - stop < Duration::from_secs(3), "{name}");
        server.wait_idle(&a);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mac_that_leaves_while_the_card_is_open_wakes_the_orbi_later() {
    let dir = socket_dir("card");
    let socket = dir.join("mac-1.sock");
    stand(&socket, Mac::Works);
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    // "Auto" replaces a file without a card (0.5.15).
    let asks = server.patch(&format!("/api/bots/{a}"), json!({"approvalMode": "ask"}));
    assert_eq!(asks.status, 200, "{}", asks.body);
    try_it(
        &server,
        &a,
        "card",
        "botctl mac run 'cp neu.txt alt.txt' --why 'Die alte Datei wird ersetzt.'",
    );
    let card = wait_for("the card", Duration::from_secs(30), || {
        server
            .messages(&a)
            .into_iter()
            .find_map(|m| m["card"]["approvalId"].as_i64())
    });
    std::fs::remove_file(&socket).unwrap();
    let r = server.post(
        &format!("/api/approvals/{card}"),
        json!({"decision": "allow"}),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    let out = said(&server, &a, "card");
    assert!(out.contains("Mac not connected"), "{out}");
    assert!(out.contains("weckt dich"), "{out}");
    assert!(!out.contains("Vielleicht schon geschehen"), "{out}");
    server.wait_idle(&a);
    stand(&socket, Mac::Works);
    wait_for("the wake-up", Duration::from_secs(25), || {
        (wakes(&server, &a) == 1).then_some(())
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_answer_says_that_it_may_have_happened() {
    let dir = socket_dir("unclear");
    stand(&dir.join("mac-1.sock"), Mac::Breaks);
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    for (name, command, acts) in [
        ("run", "botctl mac run 'touch neu.txt'", true),
        ("ui", "botctl mac ui call set_volume '{}'", true),
        (
            "push",
            "echo x > f.txt; botctl mac push f.txt '~/f.txt'",
            true,
        ),
        ("look", "botctl mac ui call get_screen_size '{}'", false),
        ("pull", "botctl mac pull '~/f.txt' .", false),
    ] {
        try_it(&server, &a, name, command);
        let out = said(&server, &a, name);
        assert!(out.starts_with("1|"), "{name}: {out}");
        assert!(out.contains("Mac connection failed"), "{name}: {out}");
        assert_eq!(
            out.contains("Vielleicht schon geschehen"),
            acts,
            "{name}: {out}"
        );
        server.wait_idle(&a);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_paused_mac_counts_as_away_until_it_is_switched_on() {
    let dir = socket_dir("paused");
    let mac = stand(&dir.join("mac-1.sock"), Mac::Paused);
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let a = id(&server.primary());
    let begin = Instant::now();
    try_it(&server, &a, "run", "botctl mac run ls");
    let out = said(&server, &a, "run");
    assert!(out.contains("pausiert"), "{out}");
    assert!(out.contains("weckt dich"), "{out}");
    assert!(begin.elapsed() < Duration::from_secs(9), "no waiting");
    assert!(mac.asked.lock().unwrap().is_empty(), "nothing was sent");
    let info = server.get("/api/mac").body;
    assert_eq!(info["connected"], true, "{info}");
    assert_eq!(info["paused"], true, "{info}");
    server.wait_idle(&a);
    // The watcher ticks: a paused Mac wakes nobody.
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(wakes(&server, &a), 0);

    *mac.mode.lock().unwrap() = Mac::Works;
    wait_for("the wake-up", Duration::from_secs(25), || {
        (wakes(&server, &a) == 1).then_some(())
    });
    assert_eq!(server.get("/api/mac").body["paused"], false);
    let _ = std::fs::remove_dir_all(&dir);
}
