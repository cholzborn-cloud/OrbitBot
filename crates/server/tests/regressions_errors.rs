//! Step 6, phase 0, P9: a failed run says one plain line in the chat; the raw harness text
//! goes into the work log.

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

#[test]
fn p9_raw_error_goes_to_work_log() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:fail:overloaded_error");
    let line = server.wait_message(&id, "überlastet", Duration::from_secs(15));
    assert_eq!(line["error"], true, "{line}");
    assert_eq!(line["card"]["kind"], "error", "{line}");
    assert_eq!(line["card"]["fix"], "retry", "{line}");
    server.wait_idle(&id);
    for m in server.messages(&id).iter().filter(|m| m["role"] == "bot") {
        assert!(
            !m["text"]
                .as_str()
                .unwrap_or("")
                .contains("overloaded_error"),
            "raw text in the chat: {m}"
        );
    }
    let log = wait_for(
        "the raw error in the work log",
        Duration::from_secs(10),
        || {
            let log = server.get(&format!("/api/bots/{id}/log"));
            let text = log.body.to_string();
            text.contains("overloaded_error").then_some(text)
        },
    );
    assert!(log.contains("Fehler: overloaded_error"), "{log}");
}

/// The chat holds the plain line and no bot message with the raw text.
fn assert_no_raw_in_chat(server: &Server, id: &str, raw: &str) {
    for m in server.messages(id).iter().filter(|m| m["role"] == "bot") {
        assert!(
            !m["text"].as_str().unwrap_or("").contains(raw),
            "raw text in the chat: {m}"
        );
    }
}

#[test]
fn p9_error_sent_as_text_and_as_result_is_still_an_error() {
    // Claude Code says some errors twice: as answer text and as a failed result.
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:failtext:overloaded_error");
    let line = server.wait_message(&id, "überlastet", Duration::from_secs(15));
    assert_eq!(line["card"]["fix"], "retry", "{line}");
    server.wait_idle(&id);
    assert_no_raw_in_chat(&server, &id, "overloaded_error");
    let log = server.get(&format!("/api/bots/{id}/log")).body.to_string();
    assert!(log.contains("Fehler: overloaded_error"), "{log}");
}

#[test]
fn p9_login_error_sent_as_text_and_as_result_leads_to_the_login() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:failtext:authentication_error");
    let line = server.wait_message(&id, "abgemeldet", Duration::from_secs(15));
    assert_eq!(line["card"]["fix"], "login", "{line}");
    server.wait_idle(&id);
    assert_no_raw_in_chat(&server, &id, "authentication_error");
    let log = server.get(&format!("/api/bots/{id}/log")).body.to_string();
    assert!(log.contains("Fehler: authentication_error"), "{log}");
}

/// Claude Code gave up before its session began: the same turn starts again, the user sees only
/// the answer. If it never gets ready, one plain line says so.
#[test]
fn p9_a_program_that_is_not_ready_yet_starts_again() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let times = server.control.join("not-ready");
    std::fs::write(&times, "2").unwrap();
    server.send_text(&id, "job:reply:angekommen");
    server.wait_message(&id, "angekommen", Duration::from_secs(30));
    server.wait_idle(&id);
    let failed = |m: &&serde_json::Value| m["card"]["kind"] == "error";
    assert_eq!(server.messages(&id).iter().filter(failed).count(), 0);

    std::fs::write(&times, "9").unwrap();
    server.send_text(&id, "job:reply:nie");
    let line = server.wait_message(&id, "nicht geklappt", Duration::from_secs(30));
    assert_eq!(line["card"]["fix"], "retry", "{line}");
    assert_eq!(std::fs::read_to_string(&times).unwrap(), "6");
    assert_no_raw_in_chat(&server, &id, "organization");
}

/// Signing in again does not help a run that uses the user's own API key.
#[test]
fn a_rejected_api_key_is_called_that_and_leads_to_the_key() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let key = json!({"key":"sk-ant-test-only-0123456789"});
    let saved = server.request("PUT", "/api/harnesses/claude/key", Some(key));
    assert_eq!(saved.status, 200, "{}", saved.body);
    server.send_text(&id, "job:failtext:authentication_error");
    let line = server.wait_message(&id, "wurde abgelehnt", Duration::from_secs(15));
    assert_eq!(line["card"]["fix"], "key", "{line}");
}

#[test]
fn p9_context_too_long_forgets_the_session() {
    // The line promises "ich fange frisch an": the next order must not resume the old session.
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:reply:first");
    server.wait_message(&id, "first", Duration::from_secs(15));
    server.wait_idle(&id);
    server.send_text(&id, "job:fail:context_length_exceeded");
    server.wait_message(&id, "zu lang geworden", Duration::from_secs(15));
    server.wait_idle(&id);
    server.send_text(&id, "job:reply:second");
    server.wait_message(&id, "second", Duration::from_secs(15));
    server.wait_idle(&id);
    let sessions: Vec<String> = server
        .control(&format!("{id}.sessions"))
        .lines()
        .map(str::to_string)
        .collect();
    // The runs up to the failed one share a session; the last run starts a new one.
    let (last, before) = (sessions.last().unwrap(), &sessions[sessions.len() - 2]);
    assert!(sessions.len() >= 3, "{sessions:?}");
    assert_eq!(&sessions[0], before, "{sessions:?}");
    assert_ne!(last, before, "the next turn starts fresh: {sessions:?}");
}

#[test]
fn a_codex_conversation_whose_file_is_gone_starts_afresh() {
    let server = Server::start_ready(30);
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let created = server.post(
        "/api/bots",
        json!({"name": "Cody", "job": "Harmless test worker", "harness": "codex"}),
    );
    let id = created.body["id"].as_str().unwrap().to_string();
    server.wait_message(&id, "codex-answer", Duration::from_secs(15));
    server.wait_idle(&id);
    server.write_control("codex.lost", "");
    let before = server.messages(&id).len();
    server.send_text(&id, "hello");
    wait_for("the answer", Duration::from_secs(15), || {
        let messages = server.messages(&id);
        messages[before..]
            .iter()
            .any(|m| m["role"] == "bot" && m["text"] == "codex-answer" && m["error"] == false)
            .then_some(())
    });
    assert_eq!(server.control("codex.resumes"), "resume\n", "tried once");
}
