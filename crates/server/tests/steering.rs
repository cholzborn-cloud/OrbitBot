//! Direct steer and join notes (ADR 23): a message of the user cuts the running turn off and is
//! answered at once; work for someone else goes on afterwards. A joined ask reaches the working
//! Orbi exactly once as a note.
//! `tool:JOB` in `fixtures/fake_claude.sh` makes a tool call through the hook and records it in
//! `$bot.tools` as "exit|output".

mod common;

use common::{Server, wait_for};
use rusqlite::Connection;
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn db(server: &Server) -> Connection {
    Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap()
}

fn tools(server: &Server, bot: &str) -> Vec<String> {
    server
        .control(&format!("{bot}.tools"))
        .lines()
        .map(String::from)
        .collect()
}

fn settle(server: &Server, bot: &str) {
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
}

#[test]
fn a_new_message_cuts_the_running_turn_and_is_answered_at_once() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // This order never ends by itself: only the steer can free the Orbi.
    server.send_text(&a, "stop-e2e");
    server.wait_control("stop.pid");
    server.send_text(&a, "Wie läuft's? job:reply:bin-dran");
    server.wait_message(&a, "bin-dran", Duration::from_secs(15));
    server.wait_control("stop.terminated");
    settle(&server, &a);
    let prompts = server.prompts(&a);
    assert!(
        prompts.contains("mitten in der Arbeit unterbrochen") && prompts.contains("„stop-e2e“"),
        "the new turn knows the order it goes on with: {prompts}"
    );
    // Only the Orbi's own words are in the chat: no ready-made line of the server.
    let said: Vec<String> = server
        .messages(&a)
        .iter()
        .filter(|m| m["role"] == "bot" || m["role"] == "status")
        .map(|m| m["text"].as_str().unwrap_or_default().to_string())
        // The greeting of the new Orbi may come before all of this.
        .filter(|text| !text.is_empty() && text != "fake-ready")
        .collect();
    assert_eq!(said, ["bin-dran"]);
}

#[test]
fn an_answer_in_between_goes_out_after_a_spent_budget() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // The order has used all four of its interim messages before the user asks.
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sleep:20:reply:zu-spaet",
    );
    server.wait_message(&a, "Zweiter Stand", Duration::from_secs(15));
    server.send_text(&a, "Wie läuft's?");
    // The new turn runs the quoted job again: its first `say` is the answer and has its own budget.
    let says = wait_for("the answer in between", Duration::from_secs(15), || {
        let says = server.control(&format!("{a}.says"));
        (says.lines().count() >= 5).then_some(says)
    });
    assert_eq!(says.lines().nth(4), Some("0|Gesendet."), "{says}");
}

#[test]
fn a_message_during_a_job_for_another_orbi_goes_first_and_the_job_goes_on() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:sleep:4:reply:fertig");
    wait_for("Bea works for Ava", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:4").then_some(())
    });
    server.send_text(&b, "job:reply:sofort");
    server.wait_message(&b, "sofort", Duration::from_secs(15));
    let open = server.get("/api/delegations?limit=100").body;
    assert!(
        ["queued", "running"].contains(&open[0]["status"].as_str().unwrap()),
        "the job is only on hold: {open}"
    );
    wait_for("the answer to Ava", Duration::from_secs(30), || {
        let all = server.get("/api/delegations?limit=100").body;
        (all[0]["status"] == "answered").then_some(())
    });
    assert!(
        server
            .prompts(&b)
            .contains("Fortsetzung nach einer Unterbrechung")
    );
}

#[test]
fn joined_ask_stores_and_delivers_note_once() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // The second ask is a correction in other words: it joins the open job.
    server.send_text(&a, "job:asktwice:Bea:sleep:3:tool:tool:reply:once");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.contains("schon an Übergabe"), "{asks}");
    wait_for("both tool calls of Bea", Duration::from_secs(30), || {
        (tools(&server, &b).len() >= 2).then_some(())
    });
    settle(&server, &a);
    let log = tools(&server, &b);
    assert!(
        log[0].starts_with("2|")
            && log[0].contains("Nachtrag von Primary")
            && log[0].contains("keine Freigabe")
            && log[0].contains("other-words"),
        "{log:?}"
    );
    assert!(log[1].starts_with("0|"), "delivered once: {log:?}");
    // One row, delivered; the line of the user shows the correction as handed on.
    let (rows, open): (i64, i64) = db(&server)
        .query_row(
            "SELECT COUNT(*), COUNT(*) - COUNT(delivered_at) FROM delegation_corrections",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, open), (1, 0));
    let line = server
        .messages(&a)
        .into_iter()
        .find(|m| m["role"] == "sent" && m["handoff"].is_object())
        .expect("the handoff line");
    assert_eq!(
        line["handoff"]["noteLabel"], "Korrektur an Bea weitergegeben",
        "{line}"
    );
    assert_eq!(line["handoff"]["notes"][0]["delivered"], true, "{line}");
    // The delegation is still one, and no extra bubble was made for the correction.
    let all = server.get("/api/delegations?limit=100").body;
    assert_eq!(all.as_array().unwrap().len(), 1);
}
#[test]
fn a_correction_that_found_no_tool_call_gets_a_follow_up_turn() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // Bea makes no tool call after the correction came: without a follow-up it never arrives.
    server.send_text(&a, "job:asktwice:Bea:sleep:3:reply:once");
    server.wait_control(&format!("{a}.asks"));
    settle(&server, &a);
    settle(&server, &b);
    // The correction reached Bea in a turn of her own, in her prompt, and only once.
    let prompts = server.prompts(&b);
    assert_eq!(
        prompts.matches("Nachtrag von Primary").count(),
        1,
        "{prompts}"
    );
    let (rows, open): (i64, i64) = db(&server)
        .query_row(
            "SELECT COUNT(*), COUNT(*) - COUNT(delivered_at) FROM delegation_corrections",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, open), (1, 0));
    let line = server
        .messages(&a)
        .into_iter()
        .find(|m| m["role"] == "sent" && m["handoff"].is_object())
        .expect("the handoff line");
    assert_eq!(
        line["handoff"]["noteLabel"], "Korrektur an Bea weitergegeben",
        "{line}"
    );
    // The job is still one delegation and it ended answered, not failed.
    let all = server.get("/api/delegations?limit=100").body;
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["status"], "answered", "{all}");
}

#[test]
fn a_correction_that_came_too_late_says_so_and_never_claims_it_was_passed_on() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asktwice:Bea:hang");
    server.wait_control(&format!("{b}.hang"));
    wait_for("the correction", Duration::from_secs(10), || {
        (db(&server)
            .query_row("SELECT COUNT(*) FROM delegation_corrections", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
            == 1)
            .then_some(())
    });
    // Still waiting for its next tool call: "wird weitergegeben".
    let line = server
        .messages(&a)
        .into_iter()
        .find(|m| m["role"] == "sent" && m["handoff"].is_object())
        .expect("the handoff line");
    assert_eq!(
        line["handoff"]["noteLabel"], "Korrektur an Bea wird weitergegeben",
        "{line}"
    );
    assert_eq!(line["handoff"]["notes"][0]["delivered"], false, "{line}");
    // Bea is stopped before she ever heard it.
    server.post(&format!("/api/bots/{b}/stop"), serde_json::json!({}));
    settle(&server, &b);
    let line = wait_for("the ended line", Duration::from_secs(20), || {
        server.messages(&a).into_iter().find(|m| {
            m["role"] == "sent"
                && m["handoff"]["noteLabel"] == "Korrektur an Bea nicht mehr angekommen"
        })
    });
    assert_eq!(line["handoff"]["notes"][0]["delivered"], false, "{line}");
    let reply = server.get("/api/delegations?limit=100").body;
    assert!(
        reply[0]["reply"]
            .as_str()
            .unwrap_or_default()
            .contains("nicht mehr angekommen"),
        "{reply}"
    );
}

/// After "Stopp" the harness session still holds the unfinished task: the next message of the user
/// says once that it was stopped, so the Orbi does not take it up again (user test, 2026-12-22).
#[test]
fn the_message_after_a_stop_says_that_the_work_was_stopped() {
    const NOTE: &str = "mit „Stopp“ beendet";
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "stop-e2e");
    server.wait_control("stop.pid");
    let stopped = server.post(&format!("/api/bots/{a}/stop"), serde_json::json!({}));
    assert!(stopped.status < 300, "{}", stopped.body);
    server.wait_control("stop.terminated");
    server.send_text(&a, "job:reply:erste");
    server.wait_message(&a, "erste", Duration::from_secs(15));
    settle(&server, &a);
    server.send_text(&a, "job:reply:zweite");
    server.wait_message(&a, "zweite", Duration::from_secs(15));
    settle(&server, &a);
    let prompts = server.prompts(&a);
    assert_eq!(prompts.matches(NOTE).count(), 1, "{prompts}");
    // „mach weiter“ needs to know with what (2026-12-24: the Orbi asked which job was meant).
    let note = prompts.split(NOTE).nth(1).unwrap_or_default();
    assert!(
        note.split("\n---\n").next().unwrap().contains("„stop-e2e“"),
        "{prompts}"
    );
}

/// A long order (a pasted mail) with its last words at the very end.
fn long_order() -> String {
    format!("Mail: {}ENDE-MARKER", "Wort ".repeat(1000))
}

#[test]
fn a_long_order_reaches_the_next_turn_whole_with_the_message_it_answered() {
    let server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let a = id(&server.primary());
    let greeting = server.wait_message(&a, "fake-ready", Duration::from_secs(20));
    let b = id(&server.create_bot("Bea"));
    settle(&server, &b);
    // Bea has the only place, so the orders of the first Orbi wait and become one turn.
    server.send_text(&b, "job:sleep:6:reply:bea-fertig");
    wait_for("Bea works", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:6").then_some(())
    });
    server.send_text(&a, &long_order());
    let answer = serde_json::json!({"text": "Mach daraus eine Liste", "replyTo": greeting["id"]});
    let sent = server.post(&format!("/api/bots/{a}/messages"), answer);
    assert!(sent.status < 300, "{sent:?}");
    server.send_text(&a, "Uebersetz das bitte job:reply:zweite");
    server.wait_message(&a, "zweite", Duration::from_secs(40));
    settle(&server, &a);
    let prompts = server.prompts(&a);
    let turn = prompts
        .split("\n---\n")
        .find(|turn| turn.contains("Uebersetz das"))
        .unwrap();
    assert!(turn.contains("ENDE-MARKER"), "the order is cut: {turn}");
    assert!(!turn.contains("Gekürzt"), "{turn}");
    let quoted = turn.find("Mach daraus eine Liste").unwrap();
    assert!(
        turn[quoted..].contains("fake-ready"),
        "the words the order answers are lost: {turn}"
    );
}

#[test]
fn a_message_too_long_for_a_program_starts_cut_and_says_where_the_rest_is() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    settle(&server, &a);
    let before = server.prompts(&a).len();
    // Two bytes per letter: far more than Linux takes as one argument (128 KiB).
    let text = format!("job:reply:lang {}", "Привет мир ".repeat(6500));
    server.send_text(&a, &text);
    server.wait_message(&a, "lang", Duration::from_secs(20));
    let turn = &server.prompts(&a)[before..];
    assert!(turn.len() < 100_000, "{} bytes", turn.len());
    assert!(turn.contains("[Gekürzt: ") && turn.contains("botctl history --before"));
    // Even longer is refused, in a sentence, and nothing is silently dropped.
    let refused = server.post(
        &format!("/api/bots/{a}/messages"),
        serde_json::json!({"text": "x".repeat(100_001)}),
    );
    assert_eq!(refused.status, 413, "{refused:?}");
    assert_eq!(refused.body["code"], "text_too_long");
}

#[test]
fn a_say_that_could_not_be_saved_is_not_reported_as_sent() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    settle(&server, &a);
    let db = db(&server);
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.role = 'bot'
         BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END;",
    )
    .unwrap();
    server.send_text(&a, "job:sayrec:Die_Antwort_ist_42:silent");
    let says = server.wait_control(&format!("{a}.says"));
    db.execute_batch("DROP TRIGGER full").unwrap();
    assert!(!says.starts_with("0|"), "{says}");
    assert!(says.contains("noch einmal"), "{says}");
}

/// A second message while the Orbi waits for a place: it keeps its turn in line, and nothing is
/// called "interrupted" that never began.
#[test]
fn a_second_message_while_waiting_for_a_place_costs_no_place_in_line() {
    let server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    settle(&server, &b);
    let c = id(&server.create_bot("Cem"));
    settle(&server, &c);
    server.send_text(&b, "job:sleep:5:reply:bea-fertig");
    wait_for("Bea works", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:5").then_some(())
    });
    server.send_text(&a, "Bau mir einen Spickzettel");
    server.send_text(&c, "job:sleep:5:reply:cem-fertig");
    server.send_text(&a, "wie weit bist du? job:reply:spickzettel");
    server.wait_message(&a, "spickzettel", Duration::from_secs(40));
    let done = |id: &str, text: &str| {
        let said = |m: &serde_json::Value| m["role"] == "bot" && m["text"].as_str() == Some(text);
        server.messages(id).iter().any(said)
    };
    assert!(!done(&c, "cem-fertig"), "Cem went first");
    let prompts = server.prompts(&a);
    let turn = prompts
        .split("\n---\n")
        .find(|turn| turn.contains("wie weit bist du?"))
        .unwrap();
    assert!(turn.contains("hat noch nicht begonnen"), "{turn}");
    assert!(
        !turn.contains("mitten in der Arbeit unterbrochen"),
        "{turn}"
    );
    assert!(turn.contains("Spickzettel"), "{turn}");
    server.wait_message(&c, "cem-fertig", Duration::from_secs(40));
}

/// A typed "stopp" while the Orbi only waits for a place ends the waiting order at once, like the
/// stop button, without a run of its own.
#[test]
fn a_typed_stop_ends_an_order_that_waits_for_a_place() {
    let server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    settle(&server, &b);
    server.send_text(&b, "job:sleep:5:reply:bea-fertig");
    wait_for("Bea works", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:5").then_some(())
    });
    server.send_text(&a, "Schreib ein langes Gedicht");
    assert_eq!(server.bot(&a)["working"], true, "{}", server.bot(&a));
    let before = server.messages(&a).len();
    server.send_text(&a, "stopp");
    // What the app sees is the same as after stopping a running order (ADR 23): the line
    // "waits" is gone at once, one quiet line says "Angehalten", and the server writes nothing in
    // the Orbi's name.
    assert_ne!(server.bot(&a)["working"], true, "{}", server.bot(&a));
    let messages = server.messages(&a);
    let mut new: Vec<&str> = messages[before..]
        .iter()
        .map(|m| m["msgKind"].as_str().or(m["role"].as_str()).unwrap())
        .collect();
    new.sort_unstable();
    assert_eq!(new, ["stopped", "user"], "{messages:?}");
    // Bea still has the only place: nothing is left to do for the first Orbi.
    let db = db(&server);
    let open: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE bot_id = ?1 AND status IN ('queued', 'running')",
            [&a],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open, 0);
    server.wait_message(&b, "bea-fertig", Duration::from_secs(40));
    settle(&server, &a);
    let prompts = server.prompts(&a);
    assert!(
        !prompts.contains("Gedicht") && !prompts.contains("stopp"),
        "{prompts}"
    );
}

/// The greeting of a new Orbi waits for a place; the user writes first and gets an answer. Then no
/// introduction follows in mid-conversation.
#[test]
fn a_greeting_overtaken_by_the_conversation_is_not_said() {
    let server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let b = id(&server.create_bot("Bea"));
    settle(&server, &b);
    server.send_text(&b, "job:sleep:5:reply:bea-fertig");
    wait_for("Bea works", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:5").then_some(())
    });
    let made = server.post(
        "/api/bots",
        serde_json::json!({"name": "Cem", "harness": "claude"}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let c = id(&made.body);
    server.send_text(&c, "job:reply:hallo-zurueck");
    server.wait_message(&c, "hallo-zurueck", Duration::from_secs(40));
    settle(&server, &c);
    let prompts = server.prompts(&c);
    assert!(!prompts.contains("[first run]"), "{prompts}");
}

/// "In 4 Minuten" counts from when it was sent: a message that waited says when that was.
#[test]
fn a_message_that_waited_says_when_it_was_written() {
    let server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    settle(&server, &b);
    server.send_text(&b, "job:sleep:4:reply:bea-fertig");
    wait_for("Bea works", Duration::from_secs(20), || {
        server.prompts(&b).contains("sleep:4").then_some(())
    });
    server.send_text(&a, "Erinner mich in 4 Minuten job:reply:ok-mach-ich");
    // As if it had waited for ten minutes.
    db(&server)
        .execute(
            "UPDATE messages SET created_at = created_at - 600000 WHERE bot_id = ?1 AND status = 'queued'",
            [&a],
        )
        .unwrap();
    server.wait_message(&a, "ok-mach-ich", Duration::from_secs(40));
    let prompts = server.prompts(&a);
    let turn = prompts
        .split("\n---\n")
        .find(|turn| turn.contains("Erinner mich"))
        .unwrap();
    assert!(turn.contains("geschrieben"), "{turn}");
}
