//! The quiet summary of a long session (ADR 50), with the real server and the fake program: the
//! answer comes first, nothing of it shows, and no message is lost or runs beside it.
mod common;

use common::{Server, replayed_events, wait_for};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

const LONG: Duration = Duration::from_secs(20);

fn start() -> (Server, String) {
    let server = Server::start_ready_with(30, &[("ORBITBOT_COMPACT_QUIET_MS", "300")]);
    let me = server.primary()["id"].as_str().unwrap().to_owned();
    server.wait_idle(&me);
    (server, me)
}

/// The size of the session after the next call.
fn size(server: &Server, me: &str, tokens: i64) {
    server.write_control(&format!("{me}.context"), &tokens.to_string());
}

/// The first turn begins a session of 40,000; the next one makes it `tokens` long.
fn long_session(server: &Server, me: &str, tokens: i64) {
    size(server, me, 40_000);
    server.send_text(me, "job:reply:Erste");
    server.wait_message(me, "Erste", LONG);
    server.wait_idle(me);
    size(server, me, tokens);
}

/// What the program did since then: `turn`, `begin <session>`, `cut`, `failed`, `end`.
fn steps(server: &Server, me: &str) -> Vec<String> {
    let all = server.control(&format!("{me}.compacts"));
    let mut lines: Vec<String> = all.lines().map(String::from).collect();
    if let Some(first) = lines.iter().position(|line| line.starts_with("begin")) {
        lines.drain(..first);
    } else {
        lines.clear();
    }
    let bare = |line: String| line.split(' ').next().unwrap().to_string();
    lines.into_iter().map(bare).collect()
}

fn wait_step(server: &Server, me: &str, step: &str) {
    wait_for(format!("the step {step}"), LONG, || {
        steps(server, me).iter().any(|s| s == step).then_some(())
    });
}

fn hang(server: &Server) -> PathBuf {
    server.write_control("compact.hang", "");
    server.control.join("compact.hang")
}

fn sessions(server: &Server, me: &str) -> Vec<String> {
    let all = server.control(&format!("{me}.sessions"));
    all.lines().map(String::from).collect()
}

fn db(server: &Server) -> rusqlite::Connection {
    rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap()
}

#[test]
fn the_answer_comes_first_and_nobody_sees_the_summary() {
    let (server, me) = start();
    long_session(&server, &me, 130_000);
    let hang = hang(&server);
    server.send_text(&me, "job:sayfin:Die_Antwort:silent");
    server.wait_message(&me, "Die Antwort", LONG);
    wait_step(&server, &me, "begin");
    // It runs now, and the answer is there: the Orbi rests for everybody who looks.
    let (bot, messages) = (server.bot(&me), server.messages(&me));
    assert_eq!(
        (&bot["working"], &bot["waiting"]),
        (&json!(false), &json!(false))
    );
    std::fs::remove_file(hang).unwrap();
    wait_step(&server, &me, "end");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(steps(&server, &me), ["begin", "end"]);
    assert_eq!(server.messages(&me), messages);
    let after = server.bot(&me);
    for field in ["working", "unread", "preview", "lastMessageAt", "waiting"] {
        assert_eq!(after[field], bot[field], "{field}");
    }
    // After the event that ended the turn the app heard nothing at all of this Orbi.
    server.post("/api/bots", json!({"name": "Zeuge"}));
    let events = replayed_events(&server, "Zeuge");
    let last = events
        .iter()
        .rposition(|e| e["type"] == "message" && e.to_string().contains("Die Antwort"));
    let later: Vec<&Value> = events[last.unwrap()..]
        .iter()
        .filter(|e| e["type"] == "status" && e["botId"] == me.as_str())
        .collect();
    assert!(later.iter().all(|e| e["working"] == false), "{later:?}");
    assert!(
        !format!("{events:?}{messages:?}")
            .to_lowercase()
            .contains("fasst")
    );
    // Counted as usage, with what the program read for it; no run of the Orbi.
    let usage = server.get("/api/usage").body;
    let row = usage["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["status"] == "compact");
    let row = row.expect("a row for the summary");
    assert_eq!(
        (&row["inputTokens"], &row["outputTokens"]),
        (&json!(130_000), &json!(900))
    );
    // Its tokens count, but it is no task (the page shows this number as one).
    let tasks = usage["runs"].as_array().unwrap().len() - 1;
    let of = |p: &&Value| p["harness"] == "claude";
    let provider = usage["providers"].as_array().unwrap().iter().find(of);
    assert_eq!(provider.unwrap()["runs"], tasks);
    // The session goes on, and one summary is enough.
    size(&server, &me, 45_000);
    server.send_text(&me, "job:reply:Danach");
    server.wait_message(&me, "Danach", LONG);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(steps(&server, &me), ["begin", "end", "turn"]);
    let sessions = sessions(&server, &me);
    assert_eq!(sessions[sessions.len() - 1], sessions[sessions.len() - 2]);
}

#[test]
fn a_new_topic_is_enough_for_a_summary_and_the_same_topic_is_not() {
    let (server, me) = start();
    long_session(&server, &me, 70_000);
    server.send_text(&me, "job:sayfin:Dasselbe:silent");
    server.wait_message(&me, "Dasselbe", LONG);
    std::thread::sleep(Duration::from_millis(1200));
    assert!(steps(&server, &me).is_empty());
    server.send_text(&me, "job:topic:Neues");
    server.wait_message(&me, "Neues", LONG);
    wait_step(&server, &me, "end");
}

#[test]
fn a_message_meanwhile_ends_it_and_is_answered_in_the_same_session() {
    let (server, me) = start();
    long_session(&server, &me, 130_000);
    let hang = hang(&server);
    server.send_text(&me, "job:reply:Zweite");
    wait_step(&server, &me, "begin");
    server.send_text(&me, "job:reply:Dritte");
    server.wait_message(&me, "Dritte", LONG);
    // Never two at once: its end stands before the next turn.
    assert_eq!(steps(&server, &me)[..3], ["begin", "cut", "turn"]);
    let sessions = sessions(&server, &me);
    assert_eq!(sessions[sessions.len() - 1], sessions[sessions.len() - 2]);
    // Afterwards it is made up for.
    std::fs::remove_file(hang).unwrap();
    wait_step(&server, &me, "end");
}

#[test]
fn a_very_long_session_lets_the_summary_finish_first() {
    let (server, me) = start();
    long_session(&server, &me, 210_000);
    let hang = hang(&server);
    server.send_text(&me, "job:reply:Zweite");
    wait_step(&server, &me, "begin");
    server.send_text(&me, "job:reply:Dritte");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(server.bot(&me)["working"], true);
    // An open app hears it, too: it shows the live line and the stop button while the turn waits.
    server.post("/api/bots", json!({"name": "Zeuge"}));
    let events = replayed_events(&server, "Zeuge");
    let asked = events
        .iter()
        .rposition(|e| e["type"] == "message" && e.to_string().contains("Dritte"));
    assert!(
        events[asked.unwrap()..]
            .iter()
            .any(|e| e["type"] == "status" && e["botId"] == me.as_str() && e["working"] == true),
        "{events:?}"
    );
    assert_eq!(steps(&server, &me), ["begin"]);
    std::fs::remove_file(hang).unwrap();
    server.wait_message(&me, "Dritte", LONG);
    assert_eq!(steps(&server, &me)[..3], ["begin", "end", "turn"]);
}

#[test]
fn a_second_message_meanwhile_does_not_end_the_summary_of_a_very_long_session() {
    let (server, me) = start();
    long_session(&server, &me, 210_000);
    let hang = hang(&server);
    server.send_text(&me, "job:reply:Zweite");
    wait_step(&server, &me, "begin");
    // Without a job: the turn of the next message quotes it, and the fake program does the last job it reads.
    server.send_text(&me, "Dritte");
    std::thread::sleep(Duration::from_millis(300));
    server.send_text(&me, "job:reply:Vierte");
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(steps(&server, &me), ["begin"]);
    std::fs::remove_file(hang).unwrap();
    server.wait_message(&me, "Vierte", LONG);
    assert!(
        server.prompts(&me).contains("„Dritte“"),
        "no message is lost"
    );
    let steps = steps(&server, &me);
    assert_eq!(steps[..3], ["begin", "end", "turn"]);
    assert!(!steps.contains(&"cut".into()), "{steps:?}");
}

#[test]
fn a_failure_is_only_in_the_log_and_not_tried_again_at_once() {
    let (server, me) = start();
    long_session(&server, &me, 130_000);
    server.write_control("compact.fail", "");
    server.send_text(&me, "job:reply:Zweite");
    wait_step(&server, &me, "failed");
    let messages = server.messages(&me);
    server.send_text(&me, "job:reply:Dritte");
    server.wait_message(&me, "Dritte", LONG);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(steps(&server, &me), ["begin", "failed", "turn"]);
    assert_eq!(server.messages(&me)[..messages.len()], messages[..]);
    assert!(server.logs().contains("was not summed up"));
    assert!(server.messages(&me).iter().all(|m| m["error"] != true));
}

#[test]
fn a_restart_and_a_crash_meanwhile_leave_the_session_as_it_was() {
    for crash in [false, true] {
        let (mut server, me) = start();
        long_session(&server, &me, 130_000);
        let hang = hang(&server);
        server.send_text(&me, "job:reply:Zweite");
        wait_step(&server, &me, "begin");
        if crash {
            server.crash();
        } else {
            server.restart();
            assert!(steps(&server, &me).contains(&"cut".into()));
        }
        let _ = std::fs::remove_file(hang);
        server.send_text(&me, "job:reply:Dritte");
        server.wait_message(&me, "Dritte", LONG);
        let sessions = sessions(&server, &me);
        assert_eq!(sessions[sessions.len() - 1], sessions[sessions.len() - 2]);
        let said = server.messages(&me);
        assert_eq!(said.iter().filter(|m| m["text"] == "Zweite").count(), 1);
        assert!(said.iter().all(|m| m["error"] != true));
    }
}

#[test]
fn stop_a_cleared_chat_and_a_deletion_end_it() {
    let (server, me) = start();
    let begin = |bot: &str| {
        long_session(&server, bot, 130_000);
        server.send_text(bot, "job:reply:Zweite");
        wait_for("a summary", LONG, || {
            let all = server.control(&format!("{bot}.compacts"));
            all.trim_end()
                .lines()
                .last()
                .is_some_and(|l| l.starts_with("begin"))
                .then_some(())
        });
    };
    let _hang = hang(&server);
    begin(&me);
    server.post(&format!("/api/bots/{me}/stop"), json!({}));
    wait_step(&server, &me, "cut");
    // "Neu anfangen": the notes of the old talk do not come back either.
    let other = server.create_bot("Zweiter")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    server.wait_idle(&other);
    begin(&other);
    let cleared = server.delete(&format!("/api/bots/{other}/messages"));
    assert_eq!(cleared.status, 200, "{cleared:?}");
    wait_step(&server, &other, "cut");
    server.send_text(&other, "job:reply:Neu");
    server.wait_message(&other, "Neu", LONG);
    let used = sessions(&server, &other);
    assert_ne!(used[used.len() - 1], used[used.len() - 2]);
    let third = server.create_bot("Dritter")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    server.wait_idle(&third);
    begin(&third);
    let gone = server.delete(&format!("/api/bots/{third}"));
    assert_eq!(gone.status, 200, "{gone:?}");
    wait_step(&server, &third, "cut");
}

#[test]
fn what_lasts_is_put_away_and_found_and_can_be_forgotten() {
    let (server, me) = start();
    server.send_text(&me, "Ich esse keine Erdnüsse job:reply:Gemerkt");
    server.wait_message(&me, "Gemerkt", LONG);
    long_session(&server, &me, 130_000);
    server.write_control(
        "compact.summary",
        "Nichts offen.\\n\\n## Merkzettel\\n- Keine Erdnüsse essen (30.12.)",
    );
    server.send_text(&me, "job:reply:Zweite");
    wait_step(&server, &me, "end");
    // Asked in German, with the way the server wants it kept.
    let asked = server.control("compact.prompt");
    assert!(asked.starts_with("/compact ") && asked.contains("Merkzettel"));
    wait_for("the note", LONG, || {
        let count = "SELECT COUNT(*) FROM worklog WHERE note = 1";
        let count: i64 = db(&server).query_row(count, [], |r| r.get(0)).unwrap();
        (count == 1).then_some(())
    });
    size(&server, &me, 45_000);
    server.send_text(&me, "job:find:Erdnus");
    server.wait_message(&me, "gefunden", LONG);
    let found = server.control(&format!("{me}.found"));
    assert!(
        found.contains("Ich esse keine") && found.contains("Notiz n"),
        "{found}"
    );
    // Its prompt carries none of it along.
    assert!(!server.control(&format!("{me}.system")).contains("Erdnüsse"));
    let before = steps(&server, &me).iter().filter(|s| *s == "end").count();
    server.send_text(&me, "job:forget:Erdnus");
    server.wait_message(&me, "vergessen", LONG);
    // Out of the session, too, although it is short.
    wait_for("a second summary", LONG, || {
        let now = steps(&server, &me).iter().filter(|s| *s == "end").count();
        (now > before).then_some(())
    });
    server.send_text(&me, "job:find:Erdnus");
    server.wait_idle(&me);
    let found = server.control(&format!("{me}.found"));
    assert!(!found.contains("Erdn"), "{found}");
    assert!(
        server
            .messages(&me)
            .iter()
            .any(|m| m["text"].as_str().unwrap().contains("Erdnüsse"))
    );
}

/// A module goes into a session once, and again when nobody knows whether the session still holds it.
#[test]
fn a_module_goes_along_once_until_the_session_is_summed_up_or_another() {
    let (server, me) = start();
    let modules = server.root.join("share/prompts/modules");
    std::fs::create_dir_all(&modules).unwrap();
    let file = modules.join("alltag.md");
    std::fs::write(&file, "# Alltag\nREGEL-EINS\n").unwrap();
    let ask = |name: &str| {
        server.send_text(
            &me,
            &format!("Wie wird das Wetter morgen? job:reply:{name}"),
        );
        server.wait_message(&me, name, LONG);
        server.wait_idle(&me);
        let prompts = server.prompts(&me);
        // Not the server's reminder of the missing card.
        let turns = prompts
            .split("\n---\n")
            .filter(|p| !p.starts_with("[event]"));
        let turn = turns
            .filter(|p| p.contains(&format!("job:reply:{name}")))
            .last();
        turn.unwrap().to_owned()
    };
    size(&server, &me, 40_000);
    let first = ask("Eins");
    assert!(first.contains("REGEL-EINS"), "{first}");
    let again = ask("Zwei");
    assert!(!again.contains("REGEL-EINS"), "{again}");
    // Its name, where it stands and how the wish is fulfilled stay in every turn.
    assert!(again.contains("Modul `alltag.md`") && again.contains("/modules/alltag.md"));
    assert!(again.contains("botctl weather"), "{again}");
    // A changed text is a new one.
    std::fs::write(&file, "# Alltag\nREGEL-ZWEI\n").unwrap();
    assert!(ask("Drei").contains("REGEL-ZWEI"));
    // Summed up: whole again, once.
    size(&server, &me, 130_000);
    assert!(!ask("Vier").contains("REGEL-ZWEI"));
    wait_step(&server, &me, "end");
    size(&server, &me, 45_000);
    assert!(ask("Fuenf").contains("REGEL-ZWEI"));
    assert!(!ask("Sechs").contains("REGEL-ZWEI"));
    // So is it after Claude Code summed up by itself in the middle of a run.
    server.write_control(&format!("{me}.boundary"), "");
    assert!(!ask("Mitten").contains("REGEL-ZWEI"));
    assert!(ask("Danach").contains("REGEL-ZWEI"));
    // A new session knows nothing.
    server.delete(&format!("/api/bots/{me}/messages"));
    assert!(ask("Sieben").contains("REGEL-ZWEI"));
}
