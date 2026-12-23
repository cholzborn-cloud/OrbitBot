//! The server stops in the middle of an answer, a routine, an approval and a group round, once with a
//! goodbye (SIGTERM) and once without (SIGKILL): afterwards every message is in the chat exactly once.
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const LONG: Duration = Duration::from_secs(30);

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_owned()
}

fn stop(server: &mut Server, crash: bool) {
    if crash {
        server.crash();
    } else {
        server.restart();
    }
}

/// The texts of the Orbis in a chat, in their order.
fn said(messages: &[Value]) -> Vec<String> {
    messages
        .iter()
        .filter(|m| m["role"] == "bot" || m["role"] == "group" && !m["sender"].is_null())
        .filter_map(|m| m["text"].as_str())
        .filter(|text| !text.is_empty() && *text != "fake-ready")
        .map(String::from)
        .collect()
}

fn times(texts: &[String], needle: &str) -> usize {
    texts.iter().filter(|text| text.contains(needle)).count()
}

/// Nothing works or waits any more, and it stays so for a moment.
fn settle(server: &Server, ids: &[&str]) {
    let mut quiet = 0;
    wait_for("everything to end", LONG, || {
        let busy = server.bots().iter().any(|bot| {
            ids.contains(&bot["id"].as_str().unwrap())
                && (bot["working"] == true || bot["queued"].as_i64().unwrap_or(0) > 0)
        });
        quiet = if busy { 0 } else { quiet + 1 };
        (quiet > 15).then_some(())
    });
}

fn count(server: &Server, sql: &str) -> i64 {
    rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite"))
        .unwrap()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

#[test]
fn an_answer_cut_off_by_a_stop_comes_once() {
    for crash in [false, true] {
        let mut server = Server::start_ready(30);
        let me = id(&server.primary());
        server.send_text(&me, "job:sayrec:Ich_fange_an:hangonce");
        server.wait_control(&format!("{me}.hang"));
        server.send_text(&me, "job:sayfin:Zweite_Antwort:silent");
        stop(&mut server, crash);
        settle(&server, &[&me]);
        let texts = said(&server.messages(&me));
        assert_eq!(times(&texts, "Ich fange an"), 1, "{crash} {texts:#?}");
        assert_eq!(times(&texts, "Zweite Antwort"), 1, "{crash} {texts:#?}");
        // One more start changes nothing: no order is taken up a second time.
        let prompts = server.prompts(&me);
        server.restart();
        settle(&server, &[&me]);
        assert_eq!(said(&server.messages(&me)), texts);
        assert_eq!(server.prompts(&me), prompts);
    }
}

#[test]
fn an_answer_that_is_out_does_not_come_again_after_a_stop() {
    for crash in [false, true] {
        let mut server = Server::start_ready(30);
        let me = id(&server.primary());
        server.send_text(&me, "job:sayfin:Das_ist_das_Ergebnis:hangonce");
        server.wait_control(&format!("{me}.hang"));
        stop(&mut server, crash);
        settle(&server, &[&me]);
        let texts = said(&server.messages(&me));
        assert_eq!(texts, ["Das ist das Ergebnis"], "{crash}");
    }
}

#[test]
fn a_routine_cut_off_by_a_stop_ends_with_one_result() {
    for crash in [false, true] {
        for (before, result) in [
            ("", "went-on-"),
            // The result was already out: the second run has nothing new to say.
            ("sayfin:Das_ist_das_Ergebnis:", "Das ist das Ergebnis"),
        ] {
            let mut server = Server::start_ready(30);
            let me = id(&server.primary());
            let made = server.post(
                &format!("/api/bots/{me}/routines"),
                json!({"name": "Post", "cron": "0 0 1 1 *", "instruction": format!("job:{before}hangonce")}),
            );
            let routine = made.body["id"].as_str().unwrap().to_owned();
            let started = server.post(&format!("/api/routines/{routine}/run"), json!({}));
            assert!(started.status < 300, "{started:?}");
            server.wait_control(&format!("{me}.hang"));
            stop(&mut server, crash);
            settle(&server, &[&me]);
            let texts = said(&server.messages(&me));
            assert_eq!(texts.len(), 1, "{crash} {before}: {texts:#?}");
            assert_eq!(times(&texts, result), 1, "{crash} {before}: {texts:#?}");
            let runs = server.get(&format!("/api/routines/{routine}/runs")).body;
            let runs = runs.as_array().unwrap();
            assert_eq!(runs.len(), 1, "{runs:#?}");
            assert_eq!(runs[0]["status"], "done", "{runs:#?}");
        }
    }
}

#[test]
fn a_card_that_was_open_at_a_stop_still_counts_and_wakes_the_orbi_once() {
    for crash in [false, true] {
        let mut server = Server::start_ready(30);
        let me = id(&server.primary());
        server.write_control(
            "weg.sh",
            "[ -e \"$control/asked\" ] && exit 0\ntouch \"$control/asked\"\nbotctl app DELETE /skills/irgendwas\n",
        );
        server.send_text(&me, "job:relayscript:weg:silent");
        let open = |server: &Server| {
            let all = server.get("/api/approvals").body;
            let all = all.as_array().unwrap().iter();
            all.filter(|card| card["status"] == "pending")
                .cloned()
                .collect::<Vec<_>>()
        };
        let card = wait_for("the card", LONG, || open(&server).first().cloned());
        stop(&mut server, crash);
        settle(&server, &[&me]);
        let still = open(&server);
        assert_eq!(still.len(), 1, "{crash} {still:#?}");
        assert_eq!(still[0]["id"], card["id"]);
        let path = format!("/api/approvals/{}", card["id"]);
        let turns = "SELECT COUNT(*) FROM messages WHERE role = 'event'";
        let before = count(&server, turns);
        assert_eq!(server.post(&path, json!({"decision": "allow"})).status, 200);
        server.post(&path, json!({"decision": "allow"}));
        settle(&server, &[&me]);
        assert_eq!(count(&server, turns), before + 1, "{crash}");
        stop(&mut server, crash);
        settle(&server, &[&me]);
        assert_eq!(count(&server, turns), before + 1, "{crash}");
        assert!(open(&server).is_empty());
    }
}

#[test]
fn a_group_round_cut_off_by_a_stop_has_every_answer_once() {
    for crash in [false, true] {
        let mut server = Server::start_ready(30);
        let a = id(&server.primary());
        let b = id(&server.create_bot("Bea"));
        let c = id(&server.create_bot("Cem"));
        let made = server.post("/api/groups", json!({"name": "Team", "members": [a, b, c]}));
        let path = format!("/api/groups/{}/messages", made.body["id"].as_str().unwrap());
        assert_eq!(
            server
                .post(&path, json!({"text": "@Bea @Cem job:hangonce"}))
                .status,
            202
        );
        // Both are in the middle of it: only the second run of `hangonce` ends.
        server.wait_control(&format!("{b}.hang"));
        server.wait_control(&format!("{c}.hang"));
        stop(&mut server, crash);
        settle(&server, &[&a, &b, &c]);
        let rows = server.get(&path).body;
        let rows = rows.as_array().unwrap();
        let texts: Vec<String> = rows
            .iter()
            .filter(|m| !m["sender"].is_null())
            .filter_map(|m| m["text"].as_str().map(String::from))
            .collect();
        for bot in [&b, &c] {
            assert_eq!(
                times(&texts, &format!("went-on-{bot}")),
                1,
                "{crash} {rows:#?}"
            );
        }
        assert_eq!(
            count(
                &server,
                "SELECT COUNT(*) FROM messages WHERE status IN ('queued', 'running')"
            ),
            0
        );
        server.restart();
        settle(&server, &[&a, &b, &c]);
        assert_eq!(server.get(&path).body.as_array().unwrap().len(), rows.len());
    }
}
