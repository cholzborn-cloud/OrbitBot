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
    bridge_with(socket, Arc::new(Mutex::new(window())))
}

/// The same with a window that changes.
fn bridge_with(socket: &Path, shown: Arc<Mutex<Value>>) -> Calls {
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
            let (title, here) = {
                let shown = shown.lock().unwrap();
                (shown["window_title"].clone(), shown["here"] != false)
            };
            let answer = match call["tool"].as_str() {
                Some("list_apps") => json!({"apps": [
                    {"pid": 70, "name": "Chatter"},
                    {"pid": 80, "name": "Terminal", "bundle_id": "com.apple.Terminal"},
                    {"pid": 81, "name": "iTerm2", "bundle_id": "com.googlecode.iterm2"},
                    {"pid": 82, "name": "Ghostty", "bundle_id": "com.mitchellh.ghostty"},
                    {"pid": 83, "name": "TextEdit", "bundle_id": "com.apple.TextEdit"},
                    {"pid": 84, "name": "Slack", "bundle_id": "com.tinyspeck.slackmacgap"}]}),
                Some("list_windows") => json!({"windows": [
                    {"pid": 70, "window_id": 9, "app_name": "Chatter", "title": title},
                    {"pid": 84, "window_id": 10, "app_name": "Slack", "title": title, "is_on_screen": here}]}),
                Some("get_window_state") => shown.lock().unwrap().clone(),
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

fn socket_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ob-macseen-{name}-{}", std::process::id()));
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

/// The approval cards in the chat whose time ran out: nobody waits for a click any more.
fn ran_out(server: &Server, id: &str) -> Vec<Value> {
    let messages = server.get(&format!("/api/bots/{id}/messages")).body;
    messages
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["card"].clone())
        .filter(|card| card["kind"] == "approval" && card["status"] == "expired")
        .collect()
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
    let dir = socket_dir("send");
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
        let old = ran_out(&server, &id).len();
        let out = orbi_runs(&server, &id, round, &click(args));
        assert!(out.contains("exit=1"), "{round}: {out}");
        let cards = &ran_out(&server, &id)[old..];
        assert_eq!(cards.len(), 1, "{round}: {cards:?}");
        assert_eq!(cards[0]["reason"], "nachricht");
        assert_eq!(
            cards[0]["text"],
            "Sendet oder postet in deinem Namen: „Senden“ (Fenster ansehen)"
        );
        assert_eq!(
            tools(&calls).iter().filter(|t| *t == "click").count(),
            before,
            "nothing reached the Mac"
        );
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
        let old = ran_out(&server, &id).len();
        let script =
            format!("botctl mac ui call {call} --purpose 'Fenster ansehen'; echo \"exit=$?\"\n");
        let out = orbi_runs(&server, &id, round, &script);
        assert!(out.contains("exit=1"), "{round}: {out}");
        let cards = &ran_out(&server, &id)[old..];
        assert_eq!(cards.len(), 1, "{round}: {cards:?}");
        assert_eq!(cards[0]["reason"], reason);
        assert_eq!(cards[0]["text"], text);
        assert_eq!(calls.lock().unwrap().len(), before);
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

#[test]
fn a_terminal_is_closed_for_single_calls_and_typing_says_where_to() {
    let dir = socket_dir("term");
    let calls = bridge(&dir.join("mac-1.sock"));
    let server = Server::start_ready_with(0, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let call = |tool: &str, args: &str| {
        format!("botctl mac ui call {tool} '{args}' --purpose 'Text eingeben'; echo \"exit=$?\"\n")
    };

    let mut script = String::new();
    for pid in [80, 81, 82] {
        script += &call("type_text", &format!(r#"{{"pid":{pid},"text":"ls"}}"#));
        script += &call("press_key", &format!(r#"{{"pid":{pid},"key":"return"}}"#));
    }
    script += &call("launch_app", r#"{"name":"Terminal"}"#);
    let out = orbi_runs(&server, &id, "terminal", &script);
    assert_eq!(out.matches("exit=1").count(), 7, "{out}");
    assert_eq!(out.matches("botctl mac run").count(), 7, "{out}");

    // Without a number, or with one the Mac does not know, it can be a terminal.
    let script = call("type_text", r#"{"scope":"desktop","text":"ls"}"#)
        + &call("press_key", r#"{"key":"return"}"#)
        + &call("type_text", r#"{"pid":999,"text":"ls"}"#);
    let out = orbi_runs(&server, &id, "nowhere", &script);
    assert_eq!(out.matches("exit=1").count(), 3, "{out}");
    assert_eq!(out.matches("window_id").count(), 3, "{out}");
    let listed = |tool: &String| tool == "list_apps" || tool == "list_windows";
    assert!(tools(&calls).iter().all(listed), "{:?}", tools(&calls));

    // Looking is free, and so is typing anywhere else.
    let script = call("get_window_state", r#"{"pid":80,"window_id":11}"#)
        + &call("type_text", r#"{"pid":83,"text":"Hallo"}"#)
        + &call("press_key", r#"{"pid":83,"key":"return"}"#);
    let out = orbi_runs(&server, &id, "editor", &script);
    assert_eq!(out.matches("exit=0").count(), 3, "{out}");
    assert!(cards(&server).is_empty());

    // Return in a chat program sends: one card, and nothing reached the Mac.
    let before = tools(&calls).iter().filter(|t| *t == "press_key").count();
    let script = call("type_text", r#"{"pid":84,"text":"Hallo"}"#)
        + &call("press_key", r#"{"pid":84,"key":"return"}"#);
    let out = orbi_runs(&server, &id, "chat", &script);
    assert_eq!(out.matches("exit=0").count(), 1, "{out}");
    let cards = ran_out(&server, &id);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0]["text"],
        "Sendet oder postet in deinem Namen: Return (Text eingeben)"
    );
    let pressed = tools(&calls).iter().filter(|t| *t == "press_key").count();
    assert_eq!(pressed, before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window with other ids, as a driver that was started again counts them.
fn window_again(title: &str, rows: &[(u8, &str)]) -> Value {
    let mut window = window();
    window["snapshot_id"] = json!("s00000007");
    window["window_title"] = json!(title);
    window["elements"] = rows
        .iter()
        .map(|(row, label)| {
            json!({
                "element_index": row, "element_token": format!("s00000007:{row}"),
                "role": if *row == 0 { "AXWindow" } else { "AXButton" }, "label": label,
                "screenshot_frame": {"x": u16::from(*row) * 100, "y": 0, "w": 100, "h": 40},
            })
        })
        .collect();
    window["tree_markdown"] = json!("");
    window
}

/// The user answers a card after a while: the action hits what the card said, or nothing.
#[test]
fn after_a_slow_yes_the_element_is_looked_up_again() {
    let dir = socket_dir("slow");
    let shown = Arc::new(Mutex::new(window()));
    let calls = bridge_with(&dir.join("mac-1.sock"), shown.clone());
    let server = Server::start_ready_with(60, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let run_from = |first: Value, round: &str, tool: &str, args: &str, then: Value| {
        *shown.lock().unwrap() = first;
        let script = format!(
            "botctl mac ui call get_window_state '{{\"pid\":70,\"window_id\":9}}'\nbotctl mac ui call {tool} '{args}' --purpose 'Nachricht abschicken'; echo \"exit=$?\"\n"
        );
        server.write_control(&format!("mac-{round}.sh"), &script);
        server.send_text(&id, &format!("mac-e2e-{round}"));
        let begun = std::time::Instant::now();
        while cards(&server).is_empty() {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "{round}: no card"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let from = calls.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(3_300));
        *shown.lock().unwrap() = then;
        let card = cards(&server)[0]["id"].as_i64().unwrap();
        let card = format!("/api/approvals/{card}");
        assert_eq!(server.post(&card, json!({"decision": "allow"})).status, 200);
        server.wait_message(&id, &format!("mac-done-{round}"), Duration::from_secs(20));
        server.wait_idle(&id);
        assert!(cards(&server).is_empty(), "{round}: one card is enough");
        let done = calls.lock().unwrap()[from..].to_vec();
        // The driver takes a token or a picture only in the session that looked.
        let looked = done
            .iter()
            .find(|call| call["tool"] == "get_window_state" && call["args"]["session"].is_string())
            .map(|call| call["args"]["session"].clone());
        let acted: Vec<Value> = done
            .into_iter()
            .filter(|call| call["tool"] == tool)
            .collect();
        for call in acted.iter().filter(|_| tool == "click") {
            assert_eq!(Some(&call["args"]["session"]), looked.as_ref(), "{round}");
            assert!(call["args"]["capture_id"].is_null(), "{round}");
        }
        (server.control(&format!("mac-{round}.out")), acted)
    };
    let run = |round: &str, tool: &str, args: &str, then: Value| {
        run_from(window(), round, tool, args, then)
    };
    let token = r#"{"element_token":"s00000001:1"}"#;
    let point = r#"{"pid":70,"window_id":9,"x":50,"y":20}"#;

    // The button stands somewhere else and has another number: the click goes there.
    let moved = || window_again("(2) Mama", &[(0, "Mama"), (3, "Senden"), (4, "Neuer Chat")]);
    let named = r#"{"element_token":"s00000001:1","session":"run-1"}"#;
    let pictured = r#"{"pid":70,"window_id":9,"x":50,"y":20,"capture_id":"c1"}"#;
    for (round, args) in [
        ("token", token),
        ("point", point),
        ("named", named),
        ("pictured", pictured),
    ] {
        let (out, acted) = run(round, "click", args, moved());
        assert!(out.contains("exit=0"), "{round}: {out}");
        assert_eq!(acted.len(), 1, "{round}");
        assert_eq!(acted[0]["args"]["element_token"], "s00000007:3", "{round}");
        assert!(acted[0]["args"]["x"].is_null(), "{round}");
        if round == "named" {
            assert_eq!(acted[0]["args"]["session"], "run-1");
        }
    }

    // Nothing moved: the point stays a point.
    let (out, acted) = run("still", "click", pictured, window());
    assert!(out.contains("exit=0"), "{out}");
    assert_eq!(acted[0]["args"]["x"], 50);

    // The window keeps its name and the button too, but another text would go out.
    let draft = |text: &str| {
        let mut window = window();
        let field = json!({"element_index": 5, "element_token": "s00000001:5",
            "role": "AXTextArea", "value": text});
        window["elements"].as_array_mut().unwrap().push(field);
        window
    };
    for (round, then, exit, clicks) in [
        ("draft", draft("Hallo Mama"), "exit=0", 1),
        ("chef", draft("Hallo Chef"), "exit=1", 0),
    ] {
        let (out, acted) = run_from(draft("Hallo Mama"), round, "click", token, then);
        assert!(out.contains(exit), "{round}: {out}");
        assert_eq!(acted.len(), clicks, "{round}");
    }

    // Another chat, no button, two of them: nothing is clicked.
    for (round, args, then) in [
        (
            "other",
            point,
            window_again("Papa", &[(0, "Papa"), (1, "Senden")]),
        ),
        (
            "gone",
            token,
            window_again("Mama", &[(0, "Mama"), (1, "Anrufen")]),
        ),
        (
            "two",
            token,
            window_again("Mama", &[(0, "Mama"), (1, "Senden"), (2, "Senden")]),
        ),
    ] {
        let (out, acted) = run(round, "click", args, then);
        assert!(out.contains("exit=1"), "{round}: {out}");
        assert!(out.contains("get_window_state"), "{round}: {out}");
        assert!(acted.is_empty(), "{round}: {acted:?}");
    }

    // A key without an element goes to the window the card was about, or nowhere.
    let key = r#"{"pid":84,"key":"return"}"#;
    let (out, acted) = run(
        "key",
        "press_key",
        key,
        window_again("Mama", &[(0, "Mama")]),
    );
    assert!(out.contains("exit=0"), "{out}");
    assert_eq!(acted.len(), 1);
    let (out, acted) = run(
        "elsewhere",
        "press_key",
        key,
        window_again("Papa", &[(0, "Papa")]),
    );
    assert!(out.contains("exit=1"), "{out}");
    assert!(acted.is_empty(), "{acted:?}");
    // On another desktop it is the same window, and one that was there already is compared too.
    let hidden = |title: &str| {
        let mut window = window_again(title, &[(0, title)]);
        window["here"] = json!(false);
        window
    };
    let (out, acted) = run("hidden", "press_key", key, hidden("Mama"));
    assert!(out.contains("exit=0"), "{out}");
    assert_eq!(acted.len(), 1);
    let (out, acted) = run_from(hidden("Mama"), "away", "press_key", key, hidden("Papa"));
    assert!(out.contains("exit=1"), "{out}");
    assert!(acted.is_empty(), "{acted:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same click a minute later sends another text to somebody else, and the same key goes to
/// another program: an open card nobody waits for is never taken up for it.
#[test]
fn an_open_card_for_a_click_or_a_key_is_never_taken_up_again() {
    let dir = socket_dir("again");
    let shown = Arc::new(Mutex::new(window()));
    let calls = bridge_with(&dir.join("mac-1.sock"), shown);
    // Approval timeout 0: every card is left open at once.
    let server = Server::start_ready_with(0, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let steps = [
        r#"botctl mac ui call click '{"pid":70,"window_id":9,"x":50,"y":20}' --purpose 'Nachricht abschicken'"#,
        r#"botctl mac ui call press_key '{"pid":84,"key":"return"}' --purpose 'Nachricht abschicken'"#,
        "ORBITBOT_SCREEN_MODE=x11 botctl screen key cmd+option+delete",
    ]
    .map(|step| format!("{step}; echo \"exit=$?\"\n"))
    .concat();
    let look = r#"botctl mac ui call get_window_state '{"pid":70,"window_id":9}' > /dev/null"#;
    let out = orbi_runs(
        &server,
        &id,
        "again",
        &format!("{look}\n{steps}{look}\n{steps}"),
    );
    assert_eq!(out.matches("exit=1").count(), 6, "{out}");
    // A yes to it would do nothing any more, so none stays open and the Orbi hears why.
    assert_eq!(out.matches("Karte ist abgelaufen").count(), 6, "{out}");
    assert!(cards(&server).is_empty());
    let cards = ran_out(&server, &id);
    assert_eq!(cards.len(), 6, "{cards:?}");
    for card in &cards {
        let late = server.post(
            &format!("/api/approvals/{}", card["approvalId"]),
            json!({ "decision": "allow" }),
        );
        assert_ne!(late.status, 200, "{late:?}");
    }
    assert!(
        !tools(&calls)
            .iter()
            .any(|tool| tool == "click" || tool == "press_key")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
