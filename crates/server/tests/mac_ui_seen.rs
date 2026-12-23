//! A single call on the Mac (`botctl mac ui`) is judged by the real label of the element it hits,
//! not only by its `--purpose` (ADR 36). Against a real `orbitbotd` with throwaway data, the fake
//! harness and a stand-in for the Mac app's bridge.

mod common;

use common::Server;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Calls = Arc<Mutex<Vec<Value>>>;

/// Answers the screen driver's tools for one mail window and keeps every call.
fn bridge(socket: &Path) -> Calls {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let calls = Calls::default();
    let log = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // A bare connect (the server checking for the Mac) sends nothing.
            let Some(request) = common::read_http_request(&mut stream) else {
                continue;
            };
            let request = String::from_utf8_lossy(&request);
            let body = request.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            let call: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let answer = match call["tool"].as_str() {
                Some("list_apps") => json!({"apps": [{"pid": 70, "name": "Chatter"}]}),
                Some("list_windows") => json!({"windows": [
                    {"pid": 70, "window_id": 9, "app_name": "Chatter", "title": "Mama"}]}),
                Some("get_window_state") => window(),
                Some(_) => json!({"ok": true, "message": "Sent"}),
                None if call.get("describe").is_some() => json!({"text":
                    "click: Click a target pid\nreplay_trajectory: Old\nrun_script: Run a program\nrun_steps: The default way to act: run tools in ONE call\nscroll: Scroll"}),
                None => json!({"name": "MacBook Test"}),
            }
            .to_string();
            if call["tool"].is_string() {
                log.lock().unwrap().push(call);
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    calls
}

fn window() -> Value {
    let button = |row: u8, label: &str, x: u16| {
        json!({
            "element_index": row, "element_token": format!("s00000001:{row}"), "role": "AXButton",
            "label": label, "enabled": true, "parent_index": 0, "actions": ["AXPress"],
            "screenshot_frame": {"x": x, "y": 0, "w": 100, "h": 40},
        })
    };
    json!({
        "app_name": "Chatter", "window_title": "Mama", "pid": 70, "window_id": 9,
        "snapshot_id": "s00000001", "tree_format": "both",
        "tree_markdown": "[0] AXWindow \"Mama\"\n  [1] AXButton \"Senden\"",
        "elements": [
            {"element_index": 0, "element_token": "s00000001:0", "role": "AXWindow",
             "label": "Mama", "screenshot_frame": {"x": 0, "y": 0, "w": 800, "h": 600}},
            button(1, "Senden", 0), button(2, "Neuer Chat", 100), button(3, "Löschen …", 200),
            button(4, "4,99 €", 300),
        ],
        "observations": [
            {"role": "AXStaticText", "label": "Hallo", "value": "Hallo", "parent_index": 0},
        ],
    })
}

fn socket_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ob-macseen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs shell lines as the Orbi (through the fake Claude Code) and returns their output.
fn orbi_runs(server: &Server, id: &str, round: &str, script: &str) -> String {
    server.write_control(&format!("mac-{round}.sh"), script);
    server.send_text(id, &format!("mac-e2e-{round}"));
    server.wait_message(id, &format!("mac-done-{round}"), Duration::from_secs(20));
    server.wait_idle(id);
    server.control(&format!("mac-{round}.out"))
}

fn cards(server: &Server) -> Vec<Value> {
    let answer = server.get("/api/approvals").body;
    answer.as_array().unwrap().clone()
}

fn tools(calls: &Calls) -> Vec<String> {
    let calls = calls.lock().unwrap();
    calls
        .iter()
        .map(|call| call["tool"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_harmless_purpose_does_not_hide_a_send_button() {
    let dir = socket_dir();
    let calls = bridge(&dir.join("mac-1.sock"));
    // Approval timeout 0: a card answers "pending" at once instead of waiting.
    let server = Server::start_ready_with(0, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let look = r#"botctl mac ui call get_window_state '{"pid":70,"window_id":9}' --purpose 'Fenster ansehen'"#;
    let click = |args: &str| {
        format!("botctl mac ui call click '{args}' --purpose 'Fenster ansehen'; echo \"exit=$?\"\n")
    };

    // The Orbi gets the tree it asked for, the server reads the structured one beside it.
    let out = orbi_runs(&server, &id, "look", look);
    assert!(out.contains("tree_markdown"), "{out}");
    assert!(!out.contains("element_index"), "{out}");
    assert!(!out.contains("observations"), "{out}");
    assert_eq!(
        calls.lock().unwrap().last().unwrap()["args"]["tree_format"],
        "both"
    );
    assert_eq!(
        tools(&calls),
        ["list_apps", "list_windows", "get_window_state"]
    );

    // A harmless button runs, and the Mac is not asked again which app it belongs to. "Löschen"
    // runs alone in a batch, but a single call makes no new card for it.
    let before = calls.lock().unwrap().len();
    let script = click(r#"{"pid":70,"window_id":9,"element_token":"s00000001:2"}"#)
        + &click(r#"{"element_token":"s00000001:3"}"#);
    let out = orbi_runs(&server, &id, "free", &script);
    assert_eq!(out.matches("exit=0").count(), 2, "{out}");
    assert_eq!(tools(&calls)[before..], ["click", "click"]);
    assert!(cards(&server).is_empty());

    // The send button makes the card, by its token and by the point it is drawn at.
    for (round, args) in [
        ("token", r#"{"element_token":"s00000001:1"}"#),
        ("point", r#"{"pid":70,"window_id":9,"x":50,"y":20}"#),
    ] {
        let before = tools(&calls).iter().filter(|t| *t == "click").count();
        let out = orbi_runs(&server, &id, round, &click(args));
        assert!(out.contains("exit=1"), "{round}: {out}");
        let cards = cards(&server);
        assert_eq!(cards.len(), 1, "{round}: {cards:?}");
        assert_eq!(cards[0]["reason"], "nachricht");
        assert_eq!(cards[0]["kind"], "mac_ui:nachricht");
        assert_eq!(
            cards[0]["text"],
            "Sendet oder postet in deinem Namen: „Senden“ (Fenster ansehen)"
        );
        assert_eq!(
            tools(&calls).iter().filter(|t| *t == "click").count(),
            before,
            "nothing reached the Mac"
        );
        let card = format!("/api/approvals/{}", cards[0]["id"].as_i64().unwrap());
        assert_eq!(server.post(&card, json!({"decision": "deny"})).status, 200);
        server.wait_idle(&id);
    }

    // A step a batch stops at because it costs money asks here too, and so does a click in the
    // browser by a number the server never saw. Neither reaches the Mac.
    for (round, call, reason, text) in [
        (
            "price",
            r#"click '{"element_token":"s00000001:4"}'"#,
            "geld",
            "Kann Geld kosten: „4,99 €“ (Fenster ansehen)",
        ),
        (
            "browser",
            r#"browser_click '{"ref":"p1:12"}'"#,
            "nachricht",
            "Bedient im Browser etwas, das OrbitBot nicht lesen kann: Fenster ansehen",
        ),
    ] {
        let before = calls.lock().unwrap().len();
        let script =
            format!("botctl mac ui call {call} --purpose 'Fenster ansehen'; echo \"exit=$?\"\n");
        let out = orbi_runs(&server, &id, round, &script);
        assert!(out.contains("exit=1"), "{round}: {out}");
        let cards = cards(&server);
        assert_eq!(cards.len(), 1, "{round}: {cards:?}");
        assert_eq!(cards[0]["reason"], reason);
        assert_eq!(cards[0]["text"], text);
        assert_eq!(calls.lock().unwrap().len(), before);
        let card = format!("/api/approvals/{}", cards[0]["id"].as_i64().unwrap());
        assert_eq!(server.post(&card, json!({"decision": "deny"})).status, 200);
        server.wait_idle(&id);
    }

    // Several actions in one raw call are judged by nobody: the server names the way that is.
    let before = calls.lock().unwrap().len();
    let script = r#"botctl mac ui call run_steps '{"steps":[{"tool":"click","args":{"element_token":"s00000001:1"}}]}'; echo "exit=$?"
botctl mac ui call run_script '{"script":"await click({x:1,y:1})"}'; echo "exit=$?"
"#;
    let out = orbi_runs(&server, &id, "raw", script);
    assert_eq!(out.matches("exit=1").count(), 2, "{out}");
    assert_eq!(out.matches("botctl mac steps").count(), 2, "{out}");
    assert_eq!(calls.lock().unwrap().len(), before);

    // The driver's own list praises those tools: an Orbi never gets to read that.
    let script = r#"botctl mac ui tools; echo "exit=$?"
"#;
    let out = orbi_runs(&server, &id, "list", script);
    assert!(out.contains("click: Click a target pid"), "{out}");
    assert!(out.contains("scroll: Scroll"), "{out}");
    assert!(out.contains("botctl mac steps"), "{out}");
    for hidden in ["run_steps", "run_script", "replay_trajectory"] {
        assert!(!out.contains(hidden), "{hidden}: {out}");
    }
    let script = r#"botctl mac ui tools run_steps; echo "exit=$?"
"#;
    let out = orbi_runs(&server, &id, "describe", script);
    assert!(out.contains("exit=1"), "{out}");
    assert!(out.contains("botctl mac steps"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
