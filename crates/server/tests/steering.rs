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
fn an_answer_in_between_goes_out_after_two_interim_messages() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // The order has used both of its interim messages before the user asks.
    server.send_text(
        &a,
        "job:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sleep:20:reply:zu-spaet",
    );
    server.wait_message(&a, "Zweiter Stand", Duration::from_secs(15));
    server.send_text(&a, "Wie läuft's?");
    // The new turn runs the quoted job again: its first `say` is the answer and has its own budget.
    let says = wait_for("the answer in between", Duration::from_secs(15), || {
        let says = server.control(&format!("{a}.says"));
        (says.lines().count() >= 3).then_some(says)
    });
    assert_eq!(says.lines().nth(2), Some("0|Gesendet."), "{says}");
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
}
