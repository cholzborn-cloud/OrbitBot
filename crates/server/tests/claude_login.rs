//! Claude Code keeps its login itself (ADR 37): OrbitBot starts its sign-in, status and sign-out and
//! names the login folder to the runs. It never reads, copies, stores or renews a token.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn login_file(server: &Server) -> PathBuf {
    server.root.join("data/auth/claude/login/.credentials.json")
}

/// The server starts a sign-in through util-linux `script -qfec LINE /dev/null`; macOS has another one.
fn server() -> Server {
    let server = Server::start_ready(30);
    let script = server.root.join("bin/script");
    std::fs::write(&script, "#!/bin/sh\nexec sh -c \"$2\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    server
}

fn sign_in(server: &Server, code: &str) -> Value {
    let started = server.post("/api/harnesses/claude/login", json!({}));
    assert_eq!(started.status, 200, "{}", started.body);
    let path = format!("/api/logins/{}", started.body["id"].as_str().unwrap());
    let state = wait_for("the code field", Duration::from_secs(10), || {
        Some(server.get(&path).body).filter(|state| state["needsCode"] == true)
    });
    assert!(
        state["url"]
            .as_str()
            .unwrap()
            .starts_with("https://claude.ai/"),
        "{state}"
    );
    server.post(&format!("{path}/input"), json!({"text":code}));
    wait_for("the end of the sign-in", Duration::from_secs(10), || {
        Some(server.get(&path).body).filter(|state| state["status"] != "running")
    })
}

fn claude(server: &Server) -> Value {
    let auth = server.get("/api/harnesses/auth").body;
    let list = auth["harnesses"].as_array().unwrap();
    list.iter()
        .find(|entry| entry["id"] == "claude")
        .unwrap()
        .clone()
}

/// The token variable and the login folder the Orbi's last run got.
fn run_login(server: &Server, id: &str) -> String {
    server.send_text(id, "hello");
    server.wait_idle(id);
    let seen = server.control(&format!("{id}.login"));
    seen.lines().last().unwrap().to_string()
}

/// Every file below `dir` that holds `needle`, without the fake programs themselves.
fn holding(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        if kind.is_dir() && path.file_name().is_some_and(|name| name != "bin") {
            found.extend(holding(&path, needle));
        } else if kind.is_file()
            && std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn an_account_sign_in_stays_with_claude_code() {
    let server = server();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let folder = server.root.join("data/auth/claude/login");
    // A copy that an older version put into the Orbi's home, and a key stored before.
    let copy = server
        .root
        .join(format!("data/bots/{id}/home/.claude/.credentials.json"));
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, "old copy").unwrap();
    let key = json!({"key":"sk-ant-api03-0123456789abcdef"});
    let saved = server.request("PUT", "/api/harnesses/claude/key", Some(key));
    assert_eq!(saved.status, 200, "{}", saved.body);

    // A wrong code changes nothing.
    assert_eq!(sign_in(&server, "wrong-code")["status"], "failed");
    assert_eq!(claude(&server)["via"], "key");
    assert!(copy.exists());

    let done = sign_in(&server, "right-code");
    assert_eq!(done["status"], "done", "{done}");
    // Runs get the folder and no token; the account wins over the key stored before.
    assert_eq!(run_login(&server, &id), format!("|{}", folder.display()));
    let entry = claude(&server);
    assert_eq!(
        (&entry["state"], &entry["keySet"]),
        (&json!("ok"), &json!(false))
    );
    assert_eq!(
        entry["account"],
        json!({"email":"konto@example.com","plan":"Max 5x","organization":"Testfirma","method":"claude"})
    );
    // The token is in Claude Code's own file and nowhere else: no copy, no database, no log, no answer.
    assert!(!copy.exists());
    for secret in ["SECRET-A", "SECRET-R"] {
        assert_eq!(holding(&server.root, secret), [login_file(&server)]);
        assert!(!format!("{done}{entry}").contains(secret));
    }
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);

    // Sign-out goes through Claude Code too.
    let out = server.delete("/api/harnesses/claude/login");
    assert_eq!(out.status, 200, "{}", out.body);
    assert!(server.control("claude.auth").ends_with("logout\n"));
    assert!(!login_file(&server).exists());
    assert_eq!(claude(&server)["state"], "login");
    assert_eq!(run_login(&server, &id), "|");
}

#[test]
fn a_sign_in_without_a_stored_login_and_a_revoked_one_say_so() {
    let server = server();
    server.write_control("claude.nofile", "");
    let failed = sign_in(&server, "right-code");
    assert_eq!(failed["status"], "failed", "{failed}");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("keine Zugangsdaten")
    );
    std::fs::remove_file(server.root.join("control/claude.nofile")).unwrap();
    assert_eq!(sign_in(&server, "right-code")["status"], "done");
    // Docker is down: no word about the login, so it is not called expired.
    server.write_control("claude.unreachable", "");
    let entry = claude(&server);
    assert_eq!(
        (&entry["state"], &entry["reason"]),
        (&json!("unknown"), &json!("no_answer"))
    );
    std::fs::remove_file(server.root.join("control/claude.unreachable")).unwrap();
    assert_eq!(claude(&server)["state"], "ok");
    server.write_control("claude.revoked", "");
    let entry = claude(&server);
    assert_eq!(
        (&entry["state"], &entry["reason"]),
        (&json!("login"), &json!("expired"))
    );
}

#[test]
fn a_run_lets_claude_code_look_after_its_login_only_when_nobody_did() {
    let server = server();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    assert_eq!(sign_in(&server, "right-code")["status"], "done");
    let checks = || server.control("claude.auth").matches("usage").count();
    for _ in 0..3 {
        run_login(&server, &id);
    }
    let after = checks();
    assert!((1..=3).contains(&after), "{after} checks in three runs"); // the run's own and the tick's
    run_login(&server, &id);
    assert_eq!(checks(), after);
}

#[test]
fn a_failed_login_check_is_not_repeated_by_every_run() {
    let server = server();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.write_control("usage.fail", "");
    assert_eq!(sign_in(&server, "right-code")["status"], "done");
    for _ in 0..3 {
        run_login(&server, &id);
    }
    let checks = server.control("claude.auth").matches("usage").count();
    assert_eq!(checks, 1);
}

/// The check after a run can take as long as Docker needs: the answer does not wait for it.
#[test]
fn a_slow_login_check_after_a_run_holds_neither_the_answer_nor_the_slot() {
    let server = server();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    assert_eq!(sign_in(&server, "right-code")["status"], "done");
    server.send_text(&id, "job:sleep:3:reply:fertig");
    wait_for("the run", Duration::from_secs(20), || {
        server.prompts(&id).contains("sleep:3").then_some(())
    });
    server.write_control("usage.hang", "");
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.execute("DELETE FROM meta WHERE key LIKE 'auth_check%'", [])
        .unwrap();
    server.wait_message(&id, "fertig", Duration::from_secs(10));
    server.wait_idle(&id);
    std::fs::remove_file(server.control.join("usage.hang")).unwrap();
}

#[test]
fn without_work_the_server_does_not_start_claude_code() {
    let mut server = server();
    assert_eq!(sign_in(&server, "right-code")["status"], "done");
    let checks = |server: &Server| server.control("claude.auth").matches("usage").count();
    let before = checks(&server);
    server.restart();
    std::thread::sleep(Duration::from_millis(1500)); // the first tick comes at once
    assert_eq!(checks(&server), before);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    run_login(&server, &id);
    assert_eq!(checks(&server), before + 1);
}

#[test]
fn an_older_login_file_moves_to_claude_code_once_it_finds_it_there() {
    let mut server = server();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let old = server
        .root
        .join("data/auth/claude/home/.claude/.credentials.json");
    let copy = server
        .root
        .join(format!("data/bots/{id}/home/.claude/.credentials.json"));
    for file in [&old, &copy] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "SECRET-OLD").unwrap();
    }
    // Claude Code does not find it in the folder: all stays as it was.
    server.write_control("claude.revoked", "");
    server.restart();
    assert!(old.exists() && copy.exists() && !login_file(&server).exists());
    std::fs::remove_file(server.root.join("control/claude.revoked")).unwrap();
    server.restart();
    assert_eq!(holding(&server.root, "SECRET-OLD"), [login_file(&server)]);
    assert_eq!(claude(&server)["state"], "ok");
}

#[test]
fn a_second_sign_in_tells_the_first_one_why_it_ended() {
    let server = server();
    let first = server.post("/api/harnesses/claude/login", json!({}));
    assert_eq!(first.status, 200, "{}", first.body);
    let second = server.post("/api/harnesses/claude/login", json!({}));
    assert_eq!(second.status, 200, "{}", second.body);
    let state = server.get(&format!(
        "/api/logins/{}",
        first.body["id"].as_str().unwrap()
    ));
    assert_eq!(state.body["status"], "failed", "{}", state.body);
    assert_eq!(
        state.body["error"],
        "Die Anmeldung wurde an anderer Stelle neu gestartet."
    );
    server.delete("/api/harnesses/claude/login");
}
