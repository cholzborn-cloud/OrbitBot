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

/// The note of an order that still waits for another Orbi is no order for the one that was cut off.
#[test]
fn an_order_cut_off_by_a_restart_does_not_go_on_with_the_note_of_another() {
    let mut server = Server::start_ready(30);
    let me = id(&server.primary());
    server.create_bot("Bea");
    server.send_text(&me, "job:note:angebot:asknowait:Bea:sleep:25:reply:preise");
    wait_for("the ask", LONG, || {
        (!server.control(&format!("{me}.asks")).is_empty()).then_some(())
    });
    server.wait_idle(&me);
    assert_eq!(server.bot(&me)["task"]["goal"], "angebot");
    server.send_text(&me, "job:hangonce");
    server.wait_control(&format!("{me}.hang"));
    server.restart();
    let went_on = wait_for("the order goes on", LONG, || {
        let prompts = server.prompts(&me);
        let last = prompts
            .split("\n---\n")
            .find(|turn| turn.contains("Fortsetzung nach"))?;
        Some(last.to_string())
    });
    assert!(went_on.contains("job:hangonce"), "{went_on}");
    assert!(!went_on.contains("angebot"), "{went_on}");
}

/// Its own note is where it goes on.
#[test]
fn an_order_cut_off_by_a_restart_goes_on_from_its_own_note() {
    let mut server = Server::start_ready(30);
    let me = id(&server.primary());
    server.send_text(&me, "job:note:angebot:hangonce");
    server.wait_control(&format!("{me}.hang"));
    server.restart();
    wait_for("the order goes on", LONG, || {
        let prompts = server.prompts(&me);
        prompts.contains("Ziel: angebot").then_some(())
    });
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

/// The Orbi goes on after the start and asks the same again: it waits for the card that is still
/// there. Another reason is another card.
#[test]
fn a_question_asked_again_after_a_stop_waits_for_the_open_card() {
    for (again, cards) in [("veroeffentlichen", 1), ("loeschen", 2)] {
        let mut server = Server::start_ready(30);
        let me = id(&server.primary());
        server.write_control(
            "blog.sh",
            &format!(
                "reason=veroeffentlichen\n[ -e \"$control/asked\" ] && reason={again}\ntouch \"$control/asked\"\nbotctl approve --reason $reason 'Der Beitrag im Blog' >> \"$control/answers\" 2>&1\n"
            ),
        );
        let open = |server: &Server| {
            let all = server.get("/api/approvals").body;
            let all = all.as_array().unwrap().iter();
            all.filter(|card| card["status"] == "pending")
                .cloned()
                .collect::<Vec<_>>()
        };
        server.send_text(&me, "job:relayscript:blog:silent");
        // Only once it is in the chat is it a card: a stop before that drops it.
        let first = wait_for("the card", LONG, || {
            open(&server)
                .into_iter()
                .find(|card| card["messageId"].is_i64())
        });
        stop(&mut server, true);
        // Not the new turn's prompt: its `botctl approve` comes later. The Orbi shows that it
        // waits only once the question has its card.
        wait_for("the second question to wait", LONG, || {
            (server.bot(&me)["status"] == "Wartet auf dich").then_some(())
        });
        let still = open(&server);
        assert_eq!(still.len(), cards, "{still:#?}");
        assert_eq!(still[0]["id"], first["id"]);
        if cards == 1 {
            let turns = "SELECT COUNT(*) FROM messages WHERE role = 'event'";
            let before = count(&server, turns);
            let path = format!("/api/approvals/{}", first["id"]);
            assert_eq!(server.post(&path, json!({"decision": "allow"})).status, 200);
            settle(&server, &[&me]);
            assert_eq!(server.control("answers").matches("Erlaubt").count(), 1);
            assert_eq!(count(&server, turns), before, "no event beside the answer");
            assert!(open(&server).is_empty());
        }
    }
}

/// The user says yes before the Orbi asked again after the start. That yes is for the same
/// question asked next, once: not for another one, and not a second time.
#[test]
fn a_yes_given_before_the_question_comes_again_answers_it_once() {
    let same = "botctl approve --reason veroeffentlichen 'Der Beitrag im Blog'";
    let other = "botctl approve --reason veroeffentlichen 'Ein anderer Beitrag'";
    for (next, later, cards) in [(same, "", 0), (same, same, 1), (other, "", 1)] {
        let mut server = Server::start_ready(30);
        let me = id(&server.primary());
        server.write_control(
            "blog.sh",
            &format!(
                "[ -e \"$control/asked\" ] || {{ touch \"$control/asked\"; {same}; exit 0; }}\nwhile [ ! -e \"$control/go\" ]; do sleep 0.2; done\n{next} >> \"$control/answers\" 2>&1\n{later}\n"
            ),
        );
        let open = |server: &Server| {
            let all = server.get("/api/approvals").body;
            let all = all.as_array().unwrap().iter();
            all.filter(|card| card["status"] == "pending")
                .cloned()
                .collect::<Vec<_>>()
        };
        server.send_text(&me, "job:relayscript:blog:silent");
        let first = wait_for("the card", LONG, || {
            open(&server)
                .into_iter()
                .find(|card| card["messageId"].is_i64())
        });
        let prompts = server.prompts(&me).len();
        stop(&mut server, true);
        wait_for("the turn that goes on", LONG, || {
            (server.prompts(&me).len() > prompts).then_some(())
        });
        let told = server.prompts(&me).len();
        let path = format!("/api/approvals/{}", first["id"]);
        assert_eq!(server.post(&path, json!({"decision": "allow"})).status, 200);
        server.write_control("go", "");
        if cards == 0 {
            settle(&server, &[&me]);
            assert_eq!(server.control("answers").matches("Erlaubt").count(), 1);
            assert!(open(&server).is_empty(), "{:#?}", open(&server));
            // The answer to the call is the news: no turn of its own tells it once more.
            assert_eq!(server.prompts(&me).len(), told);
        } else {
            wait_for("a card of its own", LONG, || {
                open(&server)
                    .into_iter()
                    .find(|card| card["id"] != first["id"])
            });
        }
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

/// A card that is still open survives the restart: the turn that goes on is told so, and no line
/// under the card asks for a new message (which would close it).
#[test]
fn a_restart_under_an_open_card_names_it_and_asks_for_no_new_message() {
    let mut server = Server::start_ready(30);
    let me = id(&server.primary());
    server.send_text(&me, "job:risky:silent");
    let cards = |server: &Server| {
        let all = server.get("/api/approvals").body;
        let all = all.as_array().unwrap().iter();
        all.filter(|a| a["status"] == "pending").count()
    };
    let turns = |server: &Server| server.prompts(&me).matches("\n---\n").count();
    let asked = |server: &Server, before: usize| {
        wait_for("the turn asks", LONG, || {
            (turns(server) > before && cards(server) > 0).then_some(())
        });
        // The card is asked again only after the turn has read its prompt.
        std::thread::sleep(Duration::from_secs(1));
    };
    asked(&server, 1);
    let before = turns(&server);
    server.restart();
    asked(&server, before);
    let prompts = server.prompts(&me);
    let last = prompts.rsplit("\n---\n").find(|t| !t.is_empty()).unwrap();
    assert!(last.contains("Freigabe-Karten sind noch offen"), "{last}");
    // Cut off twice more: now the work ends and is reported.
    for _ in 0..2 {
        server.restart();
        std::thread::sleep(Duration::from_secs(2));
    }
    let texts = wait_for("the line", LONG, || {
        let texts = said(&server.messages(&me));
        texts
            .iter()
            .any(|t| t.contains("neu gestartet"))
            .then_some(texts)
    });
    assert!(
        texts.contains(&"OrbitBot ist neu gestartet. Die offene Karte gilt weiter.".to_string()),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|t| t.contains("nochmal")), "{texts:?}");
}
