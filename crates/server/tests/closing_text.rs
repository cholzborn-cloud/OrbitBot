//! The closing text of a turn the server started. The rule is `botctl say`, but a model that writes
//! its result as closing text must not lose it (install test 2026-12-22: a routine's result was
//! thrown away, "still beendet"). Silence stays silence, and nothing is said twice.

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::time::Duration;

fn primary(server: &Server) -> String {
    server.primary()["id"].as_str().unwrap().to_string()
}

/// Runs a routine with this job once and waits for its end.
fn routine(server: &Server, bot: &str, job: &str) {
    let made = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Bericht", "cron": "0 0 1 1 *", "instruction": format!("job:{job}"), "report": "news"}),
    );
    assert_eq!(made.status, 201, "{}", made.body);
    let id = made.body["id"].as_str().unwrap();
    let run = server.post(&format!("/api/routines/{id}/run"), json!({}));
    assert!(run.status < 300, "{}", run.body);
    wait_for("the routine", Duration::from_secs(20), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        let status = runs[0]["status"].as_str();
        status
            .is_some_and(|s| ["done", "quiet"].contains(&s))
            .then_some(())
    });
    server.wait_idle(bot);
}

fn bubbles(server: &Server, bot: &str) -> Vec<String> {
    let texts = server.messages(bot).into_iter();
    texts
        .filter(|m| m["role"] == "bot")
        .filter_map(|m| m["text"].as_str().map(str::to_string))
        .filter(|text| !text.is_empty())
        .collect()
}

fn count(server: &Server, bot: &str, text: &str) -> usize {
    bubbles(server, bot).iter().filter(|t| *t == text).count()
}

#[test]
fn a_routine_that_writes_its_result_as_closing_text_reports_it_once() {
    let server = Server::start_ready(30);
    let bot = primary(&server);
    routine(&server, &bot, "reply:Drei-Rechnungen-sind-offen");
    assert_eq!(count(&server, &bot, "Drei-Rechnungen-sind-offen"), 1);
    let log = server.get(&format!("/api/bots/{bot}/log")).body.to_string();
    assert!(log.contains("geantwortet"), "{log}");
}

#[test]
fn a_routine_that_said_its_result_does_not_repeat_its_closing_text() {
    let server = Server::start_ready(30);
    let bot = primary(&server);
    for job in [
        "saythen:Dein_Paket_ist_da:Ich_habe_es_gemeldet.",
        "sayfin:Die_Post_ist_da:reply:Fertig-gemeldet",
    ] {
        routine(&server, &bot, job);
    }
    let said = bubbles(&server, &bot);
    assert!(said.contains(&"Dein Paket ist da".to_string()), "{said:?}");
    assert!(said.contains(&"Die Post ist da".to_string()), "{said:?}");
    assert!(!said.iter().any(|t| t.contains("gemeldet")), "{said:?}");
}

#[test]
fn a_routine_without_news_stays_silent() {
    let server = Server::start_ready(30);
    let bot = primary(&server);
    let before = bubbles(&server, &bot);
    for job in ["silent", "noanswer", "reply:STILL"] {
        routine(&server, &bot, job);
    }
    assert_eq!(bubbles(&server, &bot), before);
}

/// Mia asked Bea; the answer comes back as a turn of its own.
fn handed_on(server: &Server, starter: impl Fn(&str)) -> String {
    let bot = primary(server);
    server.create_bot("Bea");
    server.write_control(
        &format!("taskdone-text.{bot}"),
        "Bea hat vier Abos gefunden.",
    );
    starter(&bot);
    wait_for("the answer of Bea", Duration::from_secs(20), || {
        Some(server.control(&format!("{bot}.taskdone"))).filter(|seen| !seen.is_empty())
    });
    server.wait_idle(&bot);
    bot
}

#[test]
fn the_result_of_a_delegation_as_closing_text_reaches_the_user() {
    let server = Server::start_ready(30);
    let bot = handed_on(&server, |bot| {
        server.send_text(bot, "job:asknowait:Bea:sleep:1:reply:vier-Abos");
    });
    assert_eq!(count(&server, &bot, "Bea hat vier Abos gefunden."), 1);
}

#[test]
fn the_result_of_a_delegation_of_a_routine_reaches_the_user() {
    let server = Server::start_ready(30);
    let bot = handed_on(&server, |bot| {
        routine(&server, bot, "asknowait:Bea:sleep:1:reply:vier-Abos");
    });
    assert_eq!(count(&server, &bot, "Bea hat vier Abos gefunden."), 1);
}

#[test]
fn a_request_that_has_its_answer_gets_no_second_one() {
    let server = Server::start_ready(30);
    let bot = primary(&server);
    server.create_bot("Bea");
    server.write_control(&format!("taskdone-sayfinal.{bot}"), "Vier Abos.");
    server.write_control(
        &format!("taskdone-text.{bot}"),
        "Ich habe die Abos gemeldet.",
    );
    server.send_text(&bot, "job:asknowait:Bea:sleep:1:reply:vier-Abos");
    server.wait_message(&bot, "Vier Abos.", Duration::from_secs(20));
    server.wait_idle(&bot);
    let said = bubbles(&server, &bot);
    assert!(!said.iter().any(|t| t.contains("gemeldet")), "{said:?}");
}

/// A short sentence said with `botctl say` and once more as the closing text is one bubble.
#[test]
fn a_short_sentence_repeated_as_closing_text_comes_once() {
    let server = common::Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:saythen:Ok,_um_halb_fuenf.:Ok,_um_halb_fuenf.");
    server.wait_message(&id, "halb fuenf", std::time::Duration::from_secs(30));
    server.wait_idle(&id);
    let said = server.messages(&id);
    let said = said.iter().filter(|m| {
        m["role"] == "bot" && m["text"].as_str().is_some_and(|t| t.contains("halb fuenf"))
    });
    assert_eq!(said.count(), 1);
}
