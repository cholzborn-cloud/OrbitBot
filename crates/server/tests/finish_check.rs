//! The finish reminder (night plan N2-B1): a turn of the owner of an open plan ends and nothing is
//! awaited, so the server wakes the Orbi once with what the gate misses (at most twice, the second
//! only after a step moved). In a group the owner of the plan gets a `finish` turn. The fake
//! harness runs `job:` from the message; `onnudge:` jobs run only in the reminder turn.

mod common;

use common::{Server, wait_for};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::time::Duration;

const MARK: &str = "[Auftrag offen]";

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn query<T: rusqlite::types::FromSql>(server: &Server, sql: &str) -> T {
    Connection::open(server.root.join("data/orbitbot.sqlite"))
        .unwrap()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

fn status(server: &Server) -> String {
    Connection::open(server.root.join("data/orbitbot.sqlite"))
        .unwrap()
        .query_row(
            "SELECT status FROM missions ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap_or_default()
}

/// How many turns of the Orbi carried the reminder.
fn reminders(server: &Server, bot: &str) -> usize {
    server.prompts(bot).matches(MARK).count()
}

fn wait_status(server: &Server, wanted: &str) {
    wait_for(
        format!("the mission to be {wanted}"),
        Duration::from_secs(20),
        || (status(server) == wanted).then_some(()),
    );
}

/// Waits for a turn that is queued behind this one, too: nothing is left to run.
fn settle(server: &Server, bot: &str) {
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
}

#[test]
fn a_quiet_turn_with_an_open_plan_is_reminded_once_and_the_orbi_finishes() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:plan:2:onnudge:step:done:1:step:done:2:finish:reply:fertig",
    );
    wait_status(&server, "done");
    settle(&server, &a);
    assert_eq!(reminders(&server, &a), 1, "{}", server.prompts(&a));
    // The reminder is an event that names the order and the gate; nothing waives an approval.
    let (text, card): (String, String) = (
        query(
            &server,
            "SELECT text FROM messages WHERE role = 'event' ORDER BY id LIMIT 1",
        ),
        query(
            &server,
            "SELECT card FROM messages WHERE role = 'event' ORDER BY id LIMIT 1",
        ),
    );
    assert!(
        text.contains("Schritt 1") && text.contains("keine neue Freigabe"),
        "{text}"
    );
    let card: Value = serde_json::from_str(&card).unwrap();
    assert!(
        card["continues"].is_i64() && card["finishCheck"].is_i64(),
        "{card}"
    );
}

#[test]
fn a_second_reminder_needs_progress_and_there_are_never_more_than_two() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    // No step moves in the reminder turn: no second reminder.
    server.send_text(&a, "job:plan:2:onnudge:silent");
    settle(&server, &a);
    assert_eq!(reminders(&server, &a), 1);
    assert_eq!(status(&server), "running");

    // One step moves in each reminder turn (the second one fails: it is done already).
    let b = id(&server.create_bot("Bea"));
    server.send_text(&b, "job:plan:3:onnudge:step:skip:1:silent");
    wait_for("two reminders", Duration::from_secs(20), || {
        (reminders(&server, &b) >= 2).then_some(())
    });
    settle(&server, &b);
    assert_eq!(reminders(&server, &b), 2, "the cap is two");
}

#[test]
fn the_reminder_does_not_waive_an_approval() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    // The words of the user would cover this action in the turn of the user (ADR 16).
    server.send_text(&a, "job:plan:2:onnudge:approve:silent\nJa, kauf die Domain");
    wait_for("the approval card", Duration::from_secs(20), || {
        let all = server.get("/api/approvals").body;
        all.as_array()
            .unwrap()
            .iter()
            .find(|c| c["text"] == "Nudge fixture")
            .cloned()
    });
    assert_eq!(reminders(&server, &a), 1);
    assert!(
        !server
            .control(&format!("{a}.approves"))
            .contains("deckt das ab"),
        "{}",
        server.control(&format!("{a}.approves"))
    );
}

#[test]
fn the_owner_of_a_groups_open_plan_gets_a_finish_turn_and_the_group_reaches_done() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let group = id(&server
        .post("/api/groups", json!({"name": "Team", "members": [a, b]}))
        .body);
    server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "@Primary job:planfor:Bea:sayok:onnudge:step:done:1:step:done:2:finish:silent"}),
    );
    wait_status(&server, "done");
    settle(&server, &a);
    assert_eq!(reminders(&server, &a), 1, "{}", server.prompts(&a));
    assert_eq!(reminders(&server, &b), 0);
    // The finish turn has its own prompt: nobody says "all are done" to the owner.
    assert!(
        !server.prompts(&a).contains("Alle sind fertig"),
        "{}",
        server.prompts(&a)
    );
    let why: String = query(
        &server,
        "SELECT json_extract(card, '$.why') FROM messages WHERE role = 'group' AND json_extract(card, '$.why') = 'finish'",
    );
    assert_eq!(why, "finish");
    let report: Option<String> = query(
        &server,
        "SELECT report_text FROM missions ORDER BY id DESC LIMIT 1",
    );
    assert!(report.is_some_and(|r| !r.trim().is_empty()));
}
