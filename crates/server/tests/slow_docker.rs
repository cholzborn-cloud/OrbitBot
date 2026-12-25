//! A Docker that does not answer (it hangs, or still unpacks the image of a build that was cut off) must
//! not keep the server from answering: the installer waits for it before it starts the repair.

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

/// Waits while `docker.hang` exists. Else a container is a plain shell, and one old one is listed.
const DOCKER: &str = r#"#!/bin/sh
control=$FAKE_CLAUDE_CONTROL
echo "$*" >> "$control/docker.calls"
while [ -e "$control/docker.hang" ]; do sleep 0.05; done
case "$1" in
  ps) name=${5#name=^}; echo "0ld ${name}0123abcd" ;;
  run) for arg; do :; done; exec sh -c "$arg" ;;
  rm) ;;
  *) exit 1 ;;
esac
"#;

#[test]
fn the_server_answers_while_docker_hangs_and_finds_the_programs_later() {
    let mut server = Server::start_with(&[]);
    let docker = server.root.join("bin/docker");
    std::fs::write(&docker, DOCKER).unwrap();
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
    server.write_control("docker.hang", "");
    // A short name: the path of a socket may have about a hundred characters.
    let data = std::env::temp_dir().join(format!("ob-slow-{}", std::process::id()));
    std::os::unix::fs::symlink(server.root.join("data"), &data).unwrap();

    let started = Instant::now();
    server.restart_with(&[("COMPUTER", "docker"), ("DATA_DIR", data.to_str().unwrap())]);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(15), "{took:?}");
    assert_eq!(server.get("/api/state").body["harnesses"], json!([]));

    // What needs the programs waits for Docker instead of calling them missing.
    std::thread::scope(|scope| {
        let auth = scope.spawn(|| server.get("/api/harnesses/auth"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!auth.is_finished());
        std::fs::remove_file(server.root.join("control/docker.hang")).unwrap();
        let auth = auth.join().unwrap().body;
        let claude = auth["harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "claude")
            .unwrap();
        assert_ne!(claude["state"], "missing", "{auth}");
    });
    assert_eq!(
        server.get("/api/state").body["harnesses"],
        json!(["claude"])
    );
    // The container an earlier run left goes, and only that one.
    wait_for("the old container", Duration::from_secs(10), || {
        let calls = server.control("docker.calls");
        calls.contains("rm --force 0ld\n").then_some(())
    });
    let _ = std::fs::remove_file(data);
}

/// An update restarts the server while Docker is busy: the programs it had are found again during the update.
#[test]
fn programs_docker_did_not_name_are_found_while_the_setup_runs() {
    let mut server = Server::start_with(&[]);
    let docker = server.root.join("bin/docker");
    let refuses = "[ -e \"$control/docker.down\" ] && exit 1\ncase";
    std::fs::write(&docker, DOCKER.replacen("case", refuses, 1)).unwrap();
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
    server.write_control("docker.down", "");
    let data = std::env::temp_dir().join(format!("ob-busy-{}", std::process::id()));
    std::os::unix::fs::symlink(server.root.join("data"), &data).unwrap();
    std::fs::write(data.join("setup.json"), r#"{"state":"running"}"#).unwrap();

    server.restart_with(&[("COMPUTER", "docker"), ("DATA_DIR", data.to_str().unwrap())]);
    wait_for("the first question", Duration::from_secs(30), || {
        server
            .logs()
            .contains("does not say which programs it has")
            .then_some(())
    });
    assert_eq!(server.get("/api/state").body["harnesses"], json!([]));
    std::fs::remove_file(server.root.join("control/docker.down")).unwrap();
    wait_for("the programs", Duration::from_secs(30), || {
        (server.get("/api/state").body["harnesses"] == json!(["claude"])).then_some(())
    });
    assert_eq!(server.get("/api/setup").body["state"], "running");
    let _ = std::fs::remove_file(data);
}

/// A Docker whose image was built anew, with a container of the old image for every Orbi.
const RENEWED: &str = r#"#!/bin/sh
control=$FAKE_CLAUDE_CONTROL
echo "$*" >> "$control/docker.calls"
for last; do :; done
case "$1 $2" in
  "image inspect") echo sha256:new ;;
  *inspect*) [ -e "$control/gone.$last" ] && exit 1 ;;
esac
case "$1 $2" in
  "image inspect") ;;
  "container inspect") case "$*" in *--format*) echo sha256:old ;; esac ;;
  "inspect --format") echo orbitbot ;;
  "rm --force") : > "$control/gone.$3" ;;
  "run --detach") ;;
  run*) for arg; do :; done; exec sh -c "$arg" ;;
  build* | "image prune" | "builder prune") ;;
  *) exit 1 ;;
esac
"#;

/// Docker keeps an image as long as a container uses it, also one that stands still.
#[test]
fn after_the_daily_build_resting_orbis_let_go_of_the_old_image() {
    let mut server = Server::start_ready(30);
    let rests = server.create_bot("Rests")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let used = server.primary()["id"].as_str().unwrap().to_string();
    server.wait_idle(&rests);
    let docker = server.root.join("bin/docker");
    std::fs::write(&docker, RENEWED).unwrap();
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let data = std::env::temp_dir().join(format!("ob-renew-{}", std::process::id()));
    std::os::unix::fs::symlink(server.root.join("data"), &data).unwrap();
    server.restart_with(&[("COMPUTER", "docker"), ("DATA_DIR", data.to_str().unwrap())]);
    server.restart_after(|data| {
        // As after a run in a container.
        std::fs::create_dir_all(data.join("bots").join(&rests).join("home")).unwrap();
        let db = rusqlite::Connection::open(data.join("orbitbot.sqlite")).unwrap();
        db.execute(
            "UPDATE usage_runs SET started_at = started_at - 172800000 WHERE bot_id = ?",
            [&rests],
        )
        .unwrap();
        db.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('program_refresh_day', '2026-01-01')",
            [],
        )
        .unwrap();
    });
    let calls = wait_for("the old images", Duration::from_secs(60), || {
        let calls = server.control("docker.calls");
        calls.contains("image prune").then_some(calls)
    });
    let removed = calls.find(&format!("rm --force orbitbot-{rests}"));
    assert!(removed.is_some_and(|at| at < calls.find("image prune").unwrap()));
    assert!(!calls.contains(&format!("rm --force orbitbot-{used}")));

    // Who looks at the screen of that Orbi, or takes it over, gets a new computer.
    let mut screen = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    let host = format!("127.0.0.1:{}", server.port);
    let open = format!(
        "GET /api/bots/{rests}/screen HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\n{}Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        server.login()
    );
    screen.write_all(open.as_bytes()).unwrap();
    wait_for("the new computer", Duration::from_secs(20), || {
        let calls = server.control("docker.calls");
        calls
            .contains(&format!("--name orbitbot-{rests}"))
            .then_some(())
    });
    let _ = std::fs::remove_file(data);
}
