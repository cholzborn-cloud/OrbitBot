//! Step 6, phase 0, P10: a screen takeover that ends must wake the Orbi at most once, and not
//! at all when nothing was running.

mod common;

use common::Server;
use serde_json::{Value, json};
use std::time::Duration;

fn wakes(messages: &[Value]) -> usize {
    messages
        .iter()
        .filter(|message| {
            let text = message["text"].as_str().unwrap_or("");
            text.starts_with("Bildschirmübernahme beendet")
        })
        .count()
}

#[test]
fn p10_takeover_end_wakes_once() {
    // Variant a: the turn is over, then a takeover starts and ends: nothing ran, so no wake-up.
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "run-stream-e2e");
    server.wait_message(&id, "run-stream-complete", Duration::from_secs(10));
    server.wait_idle(&id);
    let prompts_before = server.prompts(&id);
    let path = format!("/api/bots/{id}/takeover");
    assert_eq!(server.post(&path, json!({"on": true})).status, 200);
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    std::thread::sleep(Duration::from_millis(800));
    server.wait_idle(&id);
    assert_eq!(wakes(&server.messages(&id)), 0, "nothing ran, nobody wakes");
    assert_eq!(server.prompts(&id), prompts_before, "no new harness turn");

    // Variant b: the takeover starts while work runs: exactly one wake-up after it ends.
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "long-pause-e2e");
    server.wait_control("long-pause.pid");
    let path = format!("/api/bots/{id}/takeover");
    assert_eq!(server.post(&path, json!({"on": true})).status, 200);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    server.wait_idle(&id);
    std::thread::sleep(Duration::from_millis(500));
    server.wait_idle(&id);
    let messages = server.messages(&id);
    let continuations = messages
        .iter()
        .filter(|m| {
            m["text"]
                .as_str()
                .unwrap_or("")
                .contains("Fortsetzung nach Pausiert")
        })
        .count();
    assert_eq!(
        wakes(&messages) + continuations,
        1,
        "exactly one wake-up (takeover end or continuation), got {} + {continuations}",
        wakes(&messages)
    );
}

#[test]
fn p10_pause_then_takeover_wakes_once() {
    // A normal pause during long work queues and claims the continuation. A takeover on top of
    // it (which pauses again) must not free that claim: its end would wake the Orbi a second time.
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "long-pause-e2e");
    server.wait_control("long-pause.pid");
    let pause = format!("/api/bots/{id}/pause");
    assert_eq!(server.post(&pause, json!({"paused": true})).status, 200);
    common::wait_for(
        "the paused run's continuation",
        Duration::from_secs(10),
        || {
            server
                .messages(&id)
                .iter()
                .any(|m| {
                    m["text"]
                        .as_str()
                        .is_some_and(|t| t.contains("Fortsetzung nach Pausiert"))
                })
                .then_some(())
        },
    );
    let path = format!("/api/bots/{id}/takeover");
    assert_eq!(server.post(&path, json!({"on": true})).status, 200);
    assert_eq!(server.post(&path, json!({"on": true})).status, 200);
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    std::thread::sleep(Duration::from_millis(800));
    server.wait_idle(&id);
    let messages = server.messages(&id);
    let continuations = messages
        .iter()
        .filter(|m| {
            m["text"]
                .as_str()
                .unwrap_or("")
                .contains("Fortsetzung nach Pausiert")
        })
        .count();
    assert_eq!(
        wakes(&messages) + continuations,
        1,
        "woke {} + {continuations} times",
        wakes(&messages)
    );
}

// The settled branch (open handoff card, idle Orbi: one wake, `picked` = 0) is covered by
// `takeover_settles_a_handoff_without_a_second_resume` in end_to_end.rs.

fn mission_status(server: &Server) -> String {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row(
        "SELECT status FROM missions ORDER BY id DESC LIMIT 1",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn a_takeover_makes_an_open_mission_wait_for_the_user_and_its_end_sets_it_running_again() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:plan:2:reply:geplant");
    server.wait_idle(&id);
    assert_eq!(mission_status(&server), "running");
    let path = format!("/api/bots/{id}/takeover");
    assert_eq!(server.post(&path, json!({"on": true})).status, 200);
    assert_eq!(mission_status(&server), "waiting_user");
    assert_eq!(server.post(&path, json!({"on": false})).status, 200);
    common::wait_for("the mission to run again", Duration::from_secs(5), || {
        (mission_status(&server) == "running").then_some(())
    });
}
