//! The steps line (D5): what an Orbi did in a turn is kept as plain sentences, and the last bubble
//! of the finished turn carries "14 Schritte · 3 min". The fake harness `steps:N:JOB` makes N tool
//! calls with changing sentences (see `fixtures/fake_claude.sh`).

mod common;

use common::Server;
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

/// The user's message of the turn and the bot bubbles after it.
fn turn_of(server: &Server, bot: &str, text: &str) -> (i64, Vec<Value>) {
    let messages = server.messages(bot);
    let user = messages
        .iter()
        .find(|m| m["role"] == "user" && m["text"] == text)
        .expect("the user's message");
    let turn = user["id"].as_i64().unwrap();
    let bubbles = messages
        .into_iter()
        .filter(|m| m["role"] == "bot" && m["id"].as_i64().unwrap() > turn)
        .collect();
    (turn, bubbles)
}

#[test]
fn a_turn_records_its_steps_masked() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let job = "job:steps:5:sayfin:Fertig:silent";
    server.send_text(&a, job);
    server.wait_message(&a, "Fertig", Duration::from_secs(10));
    server.wait_idle(&a);
    let (turn, _) = turn_of(&server, &a, job);
    let steps = server.get(&format!("/api/turns/{turn}/steps")).body;
    let list = steps["steps"].as_array().unwrap();
    assert_eq!(list.len(), 5, "{steps}");
    assert_eq!(steps["summary"]["count"], 5);
    for step in list {
        let label = step["label"].as_str().unwrap();
        // The sentence of the live line: a file name at most, never a path or a tool call.
        assert!(!label.contains("/w/"), "{label}");
        assert_eq!(step["kind"], "tool");
        assert!(step["endedAt"].is_number(), "the turn is over: {step}");
    }
}

#[test]
fn the_last_bubble_carries_the_steps_summary_after_the_turn() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let job = "job:steps:4:say:Zwischenstand";
    server.send_text(&a, job);
    server.wait_message(&a, "Zwischenstand", Duration::from_secs(10));
    server.wait_idle(&a);
    let (turn, bubbles) = turn_of(&server, &a, job);
    let last = bubbles.last().expect("a bubble");
    assert_eq!(last["steps"]["turn"], turn, "{last}");
    assert_eq!(last["steps"]["count"], 4, "{last}");
    assert!(last["steps"]["ms"].is_number());
    // Only one bubble per turn carries the line.
    let with: Vec<_> = bubbles
        .iter()
        .filter(|m| m.get("steps").is_some())
        .collect();
    assert_eq!(with.len(), 1, "{bubbles:?}");
    // The user's own message never does.
    let user = server
        .messages(&a)
        .into_iter()
        .find(|m| m["id"] == turn)
        .unwrap();
    assert!(user.get("steps").is_none());
}

#[test]
fn a_turn_without_tools_has_no_line() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:say:Hallo");
    server.wait_message(&a, "Hallo", Duration::from_secs(10));
    server.wait_idle(&a);
    let (turn, bubbles) = turn_of(&server, &a, "job:say:Hallo");
    assert!(bubbles.iter().all(|m| m.get("steps").is_none()));
    let steps = server.get(&format!("/api/turns/{turn}/steps")).body;
    assert_eq!(steps["steps"].as_array().unwrap().len(), 0);
    assert!(steps["summary"].is_null());
}

#[test]
fn a_check_image_goes_to_the_steps_not_the_chat() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let job = "job:steps:1:shot:silent";
    server.send_text(&a, job);
    server.wait_control(&format!("{a}.shots"));
    std::thread::sleep(Duration::from_millis(800));
    server.wait_idle(&a);
    let (turn, bubbles) = turn_of(&server, &a, job);
    let steps = server.get(&format!("/api/turns/{turn}/steps")).body;
    let images: Vec<&Value> = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "image")
        .collect();
    assert_eq!(images.len(), 1, "{steps}");
    let thumbnail = images[0]["attachmentId"].as_str().expect("its file");
    // The picture is no work step: the count stays at the one tool call.
    assert_eq!(steps["summary"]["count"], 1, "{steps}");
    // The kept file is in no chat bubble; the one posted with `--show` is another upload.
    let in_chat: Vec<String> = bubbles
        .iter()
        .flat_map(|m| m["attachments"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f["id"].as_str().map(str::to_string))
        .collect();
    assert_eq!(in_chat.len(), 1, "{bubbles:?}");
    assert!(!in_chat.iter().any(|id| id == thumbnail), "{in_chat:?}");
    // The thumbnail is served like any attachment.
    let (status, ..) = server.raw(
        "GET",
        &format!("/api/attachments/{thumbnail}"),
        "text/plain",
        b"",
    );
    assert_eq!(status, 200);
}
