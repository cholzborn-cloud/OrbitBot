//! The server renews the Codex login itself (`refresh.rs`), against a fake provider. Claude Code renews
//! its own (tests/claude_login.rs).

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A tiny HTTP provider that answers with `token_answer` (status, body). Records every request body.
fn provider(status: u16, token_answer: Value) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap_or_default();
            log.lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap_or(Value::Null));
            let answer = token_answer.to_string();
            let mut stream = reader.into_inner();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (base, seen)
}

fn login_file(server: &Server) -> std::path::PathBuf {
    server.root.join("data/auth/codex/home/.codex/auth.json")
}

/// A server whose Codex was last renewed long ago, and an Orbi that uses it.
fn start(base: &str) -> (Server, String) {
    let token = format!("{base}/token");
    let server = Server::start_ready_with(30, &[("OAUTH_CODEX_TOKEN_URL", token.as_str())]);
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    server.write_control("codex.signedin", "");
    let file = login_file(&server);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let login = json!({"auth_mode":"chatgpt","tokens":{"id_token":"i-old","access_token":"a-old",
        "refresh_token":"r-old","account_id":"acc-me"},"last_refresh":"2020-01-01T00:00:00.000000Z"});
    std::fs::write(&file, login.to_string()).unwrap();
    let created = server.post(
        "/api/bots",
        json!({"name": "Cody", "job": "Harmless test worker", "harness": "codex"}),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let id = created.body["id"].as_str().unwrap().to_string();
    // Tests run without a sandbox: give the Orbi the home a real one has.
    std::fs::create_dir_all(server.root.join(format!("data/bots/{id}/home"))).unwrap();
    server.wait_idle(&id);
    (server, id)
}

#[test]
fn the_server_renews_a_due_login_stores_it_and_hands_it_to_the_orbis() {
    let (base, seen) = provider(
        200,
        json!({"id_token":"i-new","access_token":"a-new","refresh_token":"r-new"}),
    );
    let (server, id) = start(&base);
    server.send_text(&id, "hello");
    server.wait_idle(&id);
    let orbi_copy = server
        .root
        .join(format!("data/bots/{id}/home/.codex/auth.json"));
    let stored = wait_for("the renewed login", Duration::from_secs(10), || {
        let read = |file| serde_json::from_slice::<Value>(&std::fs::read(file).ok()?).ok();
        let (login, copy) = (read(login_file(&server))?, read(orbi_copy.clone())?);
        (login["tokens"]["refresh_token"] == "r-new" && copy["tokens"]["refresh_token"] == "r-new")
            .then_some(login)
    });
    assert_eq!(stored["tokens"]["access_token"], "a-new");
    assert_eq!(stored["tokens"]["account_id"], "acc-me", "the rest stays");
    // The request is the one Codex sends; one renewal, not one per sync.
    server.send_text(&id, "again");
    server.wait_idle(&id);
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["grant_type"], "refresh_token");
    assert_eq!(requests[0]["refresh_token"], "r-old");
    assert_eq!(requests[0]["client_id"], "app_EMoamEEZ73f0CkXaXp7hrann");
}

#[test]
fn a_refused_login_asks_for_a_new_sign_in_once_and_is_not_retried_in_a_loop() {
    let (base, seen) = provider(400, json!({"error":"invalid_grant"}));
    let (server, id) = start(&base);
    for text in ["one", "two", "three"] {
        server.send_text(&id, text);
        server.wait_idle(&id);
    }
    wait_for("the refusal", Duration::from_secs(10), || {
        (!seen.lock().unwrap().is_empty()).then_some(())
    });
    assert_eq!(seen.lock().unwrap().len(), 1, "backs off after a refusal");
    // The login file is untouched and the program is marked for a new sign-in.
    let login: Value =
        serde_json::from_slice(&std::fs::read(login_file(&server)).unwrap()).unwrap();
    assert_eq!(login["tokens"]["refresh_token"], "r-old");
    let auth = server.get("/api/harnesses/auth").body.to_string();
    assert!(auth.contains("\"login\""), "{auth}");
}
