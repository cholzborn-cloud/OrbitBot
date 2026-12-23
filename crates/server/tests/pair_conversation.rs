//! The pair page of the app (`GET /api/pairs/:a/:b`): every delegation between two Orbis in both
//! directions, oldest first, as the chat shows it (cleaned brief and answer, never ids or frames).

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn wait_answered(server: &Server, a: &str, b: &str, count: usize) -> Value {
    wait_for(
        format!("{count} answered handoffs"),
        Duration::from_secs(20),
        || {
            let body = server.get(&format!("/api/pairs/{a}/{b}")).body;
            let done = body["handoffs"]
                .as_array()?
                .iter()
                .filter(|h| h["state"] == "replied")
                .count();
            (done >= count).then_some(body)
        },
    )
}

#[test]
fn the_pair_lists_both_directions_oldest_first_and_reads_the_same_from_either_side() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "20")]);
    let primary = server.primary();
    let a = id(&primary);
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:reply:erste");
    server.wait_idle(&a);
    server.send_text(
        &b,
        &format!("job:ask:{}:reply:zweite", primary["name"].as_str().unwrap()),
    );
    server.wait_idle(&b);
    let body = wait_answered(&server, &a, &b, 2);
    let hands = body["handoffs"].as_array().unwrap();
    assert_eq!(hands.len(), 2, "{body}");
    assert_eq!(hands[0]["fromBot"], a.as_str());
    assert_eq!(hands[0]["toBot"], b.as_str());
    assert_eq!(hands[1]["fromBot"], b.as_str());
    assert_eq!(hands[1]["toBot"], a.as_str());
    assert!(hands[0]["createdAt"].as_i64() <= hands[1]["createdAt"].as_i64());
    assert_eq!(hands[0]["reply"], "erste");
    assert_eq!(hands[1]["reply"], "zweite");
    // The same page whichever Orbi is named first.
    let flipped = server.get(&format!("/api/pairs/{b}/{a}")).body;
    let ids = |v: &Value| -> Vec<i64> {
        v["handoffs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["id"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(ids(&body), ids(&flipped));
}

#[test]
fn the_pair_shows_the_cleaned_brief_and_no_frame_or_file_list() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:reply:hallo");
    server.wait_idle(&a);
    let body = wait_answered(&server, &a, &b, 1);
    let text = body.to_string();
    for raw in [
        "Schließ deine Antwort",
        "liegen als Kopie auf deinem Rechner",
    ] {
        assert!(!text.contains(raw), "{raw} leaked: {text}");
    }
    let hand = &body["handoffs"][0];
    assert!(!hand["brief"].as_str().unwrap().trim().is_empty(), "{hand}");
}

/// The names of the files the `n`-th handoff of a pair page lists.
fn files_of(body: &Value, n: usize) -> Vec<String> {
    body["handoffs"][n]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("handoff {n} has no files list: {body}"))
        .iter()
        .map(|file| file["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn an_old_job_keeps_its_files_after_many_newer_messages_and_each_job_lists_its_own() {
    let mut server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:sayfile:alt.diff");
    server.wait_idle(&a);
    let body = wait_answered(&server, &a, &b, 1);
    assert_eq!(files_of(&body, 0), ["alt.diff"], "{body}");
    // Bea chats on: 60 newer messages in her own chat, far more than one page of it. They come
    // after the job ended, so they are none of its files.
    server.restart_after(|data| {
        let db = rusqlite::Connection::open(data.join("orbitbot.sqlite")).unwrap();
        let next: i64 = db
            .query_row(
                "SELECT value FROM meta WHERE key = 'message_id'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
            .parse()
            .unwrap();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        for i in 0..60 {
            let (role, status) = if i % 2 == 0 {
                ("user", Some("done"))
            } else {
                ("bot", None)
            };
            db.execute(
                "INSERT INTO messages (id, bot_id, role, text, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![next + i, b, role, format!("später {i}"), status, at + i],
            )
            .unwrap();
        }
        // Message ids come from this counter: the server goes on after the inserted ones.
        db.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'message_id'",
            [(next + 60).to_string()],
        )
        .unwrap();
    });
    let body = server.get(&format!("/api/pairs/{a}/{b}")).body;
    assert_eq!(
        files_of(&body, 0),
        ["alt.diff"],
        "the old job lost its file: {body}"
    );
    // A newer job lists only its own file; the old one still only its own.
    server.send_text(&a, "job:ask:Bea:sayfile:neu.csv");
    server.wait_idle(&a);
    let body = wait_answered(&server, &a, &b, 2);
    assert_eq!(files_of(&body, 0), ["alt.diff"], "{body}");
    assert_eq!(files_of(&body, 1), ["neu.csv"], "{body}");
}

#[test]
fn a_pair_without_traffic_is_empty_and_an_unknown_orbi_is_not_found() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let body = server.get(&format!("/api/pairs/{a}/{b}")).body;
    assert_eq!(body["handoffs"].as_array().unwrap().len(), 0, "{body}");
    assert_eq!(server.get(&format!("/api/pairs/{a}/nobody")).status, 404);
}
