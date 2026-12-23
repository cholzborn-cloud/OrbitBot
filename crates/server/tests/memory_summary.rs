//! `POST /api/memory/summary` starts the summary in the background, `GET` reads the last one:
//! which program and model write it, the busy and no-model answers, that the last summary is
//! kept (also over a restart, a failed run and an answer that is too long), that a restart
//! during a run is reported as interrupted, that deleting an Orbi removes the summary, and that
//! vault values never reach the prompt. The fake harnesses answer the summary run (claude:
//! `--no-session-persistence`, codex: `--ephemeral`) and record its prompt and model.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

/// Puts the fake `codex` into the bin folder and restarts, so the server finds it installed.
fn with_codex(server: &mut Server, sol: bool) {
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    server.write_control("codex.signedin", "");
    if sol {
        server.write_control("codex.sol", "");
    }
    server.restart();
}

fn start(server: &Server) -> common::Response {
    server.post("/api/memory/summary", json!({}))
}

fn state(server: &Server) -> Value {
    let r = server.get("/api/memory/summary");
    assert_eq!(r.status, 200, "{r:?}");
    r.body
}

/// The state once no summary runs any more.
fn settled(server: &Server) -> Value {
    wait_for("the summary to finish", Duration::from_secs(20), || {
        let state = state(server);
        (state["running"] == false).then_some(state)
    })
}

/// Starts a summary (202 at once) and waits for it: the stored `{text, model, harness, at}`.
fn summary(server: &Server) -> Value {
    let r = start(server);
    assert_eq!(r.status, 202, "{r:?}");
    assert_eq!(r.body["running"], true, "{r:?}");
    assert!(r.body["startedAt"].as_i64().is_some(), "{r:?}");
    let state = settled(server);
    assert_eq!(state["error"], Value::Null, "{state}");
    state["last"].clone()
}

#[test]
fn sonnet_writes_the_summary_when_claude_is_signed_in() {
    let mut server = Server::start_ready(30);
    with_codex(&mut server, true);
    server.write_control("claude.signedin", "");
    let primary = server.primary();
    let id = primary["id"].as_str().unwrap();
    std::fs::write(
        server.root.join(format!("data/bots/{id}/MEMORY.md")),
        "- Arbeitet an der Steuer\n",
    )
    .unwrap();
    std::fs::write(server.root.join("data/USER.md"), "- Heißt Testnutzer\n").unwrap();
    let empty = server.create_bot("Leer");
    let empty = empty["id"].as_str().unwrap();
    server.wait_idle(empty);
    std::fs::write(server.root.join(format!("data/bots/{empty}/MEMORY.md")), "").unwrap();

    let last = summary(&server);
    assert_eq!(last["harness"], "claude");
    assert_eq!(last["model"], "claude-sonnet-5-6");
    assert_eq!(last["text"], "## Über dich\nfake-summary-claude");
    assert!(last["at"].as_i64().is_some(), "{last}");
    assert_eq!(server.control("summary.model").trim(), "claude-sonnet-5-6");

    // The prompt holds USER.md, every Orbi by name and says when a memory is empty.
    let prompt = server.control("summary.prompt");
    assert!(prompt.contains("Antworte auf Deutsch"), "{prompt}");
    assert!(
        prompt.contains("nicht ein Abschnitt pro Orbi"),
        "one combined summary: {prompt}"
    );
    assert!(prompt.contains("- Heißt Testnutzer"), "{prompt}");
    assert!(
        prompt.contains("„Primary“ =====\n- Arbeitet an der Steuer"),
        "{prompt}"
    );
    assert!(prompt.contains("„Leer“ =====\n(leer)"), "{prompt}");
    // No tools, no session, no settings files: the plain run's flags.
    let args = server.control("summary.args");
    assert!(args.contains("--tools  --strict-mcp-config"), "{args}");
    assert!(!args.contains("--dangerously-skip-permissions"), "{args}");

    // English when the app speaks English.
    let set = server.request("PUT", "/api/settings", Some(json!({"language": "en"})));
    assert_eq!(set.status, 200, "{set:?}");
    summary(&server);
    assert!(
        server
            .control("summary.prompt")
            .contains("Answer in English")
    );
}

#[test]
fn sol_writes_the_summary_without_a_signed_in_claude() {
    let mut server = Server::start_ready(30);
    with_codex(&mut server, true);
    let last = summary(&server);
    assert_eq!(last["harness"], "codex");
    assert_eq!(last["model"], "gpt-6.2-sol");
    assert_eq!(last["text"], "## Über dich\nfake-summary-codex");
    let args = server.control("summary.args");
    assert!(args.contains("--sandbox read-only"), "{args}");
    assert!(!args.contains("--dangerously-bypass"), "{args}");
}

#[test]
fn without_sonnet_or_sol_the_answer_is_no_model() {
    let mut server = Server::start_ready(30);
    // Codex is signed in but has no Sol, Claude is not signed in.
    with_codex(&mut server, false);
    let r = start(&server);
    assert_eq!(r.status, 503, "{r:?}");
    assert_eq!(r.body["code"], "summary_no_model");
    assert!(
        r.body["error"].as_str().unwrap().contains("Modell"),
        "{r:?}"
    );
    assert_eq!(server.control("summary.prompt"), "", "no run started");
    // Nothing runs and nothing is stored: the next start may come at once. The failed start is
    // the error, so another window that saw it running learns why it ended.
    let state = state(&server);
    assert_eq!(state["running"], false, "{state}");
    assert_eq!(state["last"], Value::Null, "{state}");
    assert_eq!(state["error"]["code"], "summary_no_model", "{state}");
}

#[test]
fn the_summary_runs_in_the_background_and_a_second_start_is_busy() {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    assert_eq!(state(&server)["last"], Value::Null, "no summary yet");
    server.write_control("summary.hang", "");
    // The start answers at once, while the program still works.
    let first = start(&server);
    assert_eq!(first.status, 202, "{first:?}");
    server.wait_control("summary.prompt");
    let running = state(&server);
    assert_eq!(running["running"], true, "{running}");
    assert_eq!(running["startedAt"], first.body["startedAt"], "{running}");
    let second = start(&server);
    assert_eq!(second.status, 409, "{second:?}");
    assert_eq!(second.body["code"], "summary_busy");
    std::fs::remove_file(server.control.join("summary.hang")).unwrap();
    let done = settled(&server);
    assert_eq!(done["last"]["text"], "## Über dich\nfake-summary-claude");
    assert_eq!(done["startedAt"], Value::Null, "{done}");
    // Free again once the first one is done.
    summary(&server);
}

#[test]
fn the_last_summary_stays_over_a_restart_and_a_failed_run() {
    let mut server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let first = summary(&server);
    server.restart();
    let kept = state(&server);
    assert_eq!(kept["last"], first, "kept over the restart: {kept}");
    assert_eq!(kept["running"], false, "{kept}");
    assert_eq!(
        kept["error"],
        Value::Null,
        "a finished run leaves no start: {kept}"
    );

    // A failed run says why and keeps the last good summary.
    server.write_control("summary.fail", "");
    assert_eq!(start(&server).status, 202);
    let failed = settled(&server);
    assert_eq!(failed["error"]["code"], "summary_failed", "{failed}");
    assert!(
        failed["error"]["error"]
            .as_str()
            .unwrap()
            .contains("fehlgeschlagen"),
        "{failed}"
    );
    assert_eq!(failed["last"], first, "{failed}");

    // The next good run clears the error and replaces the summary.
    std::fs::remove_file(server.control.join("summary.fail")).unwrap();
    let second = summary(&server);
    assert!(second["at"].as_i64() >= first["at"].as_i64(), "{second}");
    assert_eq!(state(&server)["error"], Value::Null);
}

#[test]
fn a_restart_during_a_run_is_reported_as_interrupted_and_keeps_the_last_summary() {
    let mut server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let first = summary(&server);
    std::fs::remove_file(server.control.join("summary.prompt")).unwrap();
    server.write_control("summary.hang", "");
    let started = start(&server);
    assert_eq!(started.status, 202, "{started:?}");
    server.wait_control("summary.prompt");
    // Every deploy: the server stops while the program still works.
    server.restart();
    std::fs::remove_file(server.control.join("summary.hang")).unwrap(); // the orphan may end
    let after = state(&server);
    assert_eq!(after["running"], false, "{after}");
    assert_eq!(after["startedAt"], Value::Null, "{after}");
    assert_eq!(after["error"]["code"], "summary_interrupted", "{after}");
    assert_eq!(
        after["error"]["error"], "Die Zusammenfassung wurde unterbrochen. Starte sie neu.",
        "{after}"
    );
    assert_eq!(after["last"], first, "the older summary stays: {after}");

    // Reported once: the boot after that finds no start left over.
    server.restart();
    assert_eq!(state(&server)["error"], Value::Null);
    let second = summary(&server);
    assert!(second["at"].as_i64() > first["at"].as_i64(), "{second}");
}

#[test]
fn an_answer_that_is_too_long_fails_and_keeps_the_last_summary() {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let first = summary(&server);
    // A short text block, then more text than the server takes: the run is stopped, and the
    // short block is only the start of an answer.
    server.write_control("summary.long", "");
    assert_eq!(start(&server).status, 202);
    let failed = settled(&server);
    assert_eq!(failed["error"]["code"], "summary_failed", "{failed}");
    assert_eq!(failed["last"], first, "{failed}");
}

#[test]
fn deleting_an_orbi_removes_the_summary_and_what_a_running_one_would_store() {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let mila = server.create_bot("Mila");
    let mila = mila["id"].as_str().unwrap();
    summary(&server);
    assert!(server.control("summary.prompt").contains("„Mila“"));
    let deleted = server.delete(&format!("/api/bots/{mila}"));
    assert_eq!(deleted.status, 200, "{deleted:?}");
    // What Mila knew goes with her: the app offers "Zusammenfassen" again.
    let after = state(&server);
    assert_eq!(after["last"], Value::Null, "{after}");
    assert_eq!(after["error"], Value::Null, "{after}");

    // A run that works while an Orbi is deleted has that Orbi in its prompt: it stores nothing.
    let ben = server.create_bot("Ben");
    let ben = ben["id"].as_str().unwrap();
    std::fs::remove_file(server.control.join("summary.prompt")).unwrap();
    server.write_control("summary.hang", "");
    assert_eq!(start(&server).status, 202);
    assert!(server.wait_control("summary.prompt").contains("„Ben“"));
    let deleted = server.delete(&format!("/api/bots/{ben}"));
    assert_eq!(deleted.status, 200, "{deleted:?}");
    std::fs::remove_file(server.control.join("summary.hang")).unwrap();
    let ended = settled(&server);
    assert_eq!(ended["error"]["code"], "summary_interrupted", "{ended}");
    assert_eq!(ended["last"], Value::Null, "{ended}");

    // The next run is made without them and is kept again.
    let last = summary(&server);
    assert_eq!(last["text"], "## Über dich\nfake-summary-claude");
    let prompt = server.control("summary.prompt");
    assert!(
        !prompt.contains("„Ben“") && !prompt.contains("„Mila“"),
        "{prompt}"
    );
}

#[test]
fn vault_values_are_masked_in_the_prompt() {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let secret = "streng-geheim-4711-abc";
    let saved = server.post(
        "/api/secrets",
        json!({"name":"bank","kind":"login","values":{"username":"u","password":secret}}),
    );
    assert_eq!(saved.status, 201, "{saved:?}");
    let id = server.primary()["id"].as_str().unwrap().to_string();
    std::fs::write(
        server.root.join(format!("data/bots/{id}/MEMORY.md")),
        format!("- Bank-PIN ist {secret}\n"),
    )
    .unwrap();
    std::fs::write(
        server.root.join("data/USER.md"),
        format!("- Passwort {secret}\n"),
    )
    .unwrap();

    summary(&server);
    let prompt = server.control("summary.prompt");
    assert!(!prompt.contains(secret), "{prompt}");
    assert!(prompt.contains("- Bank-PIN ist ••••••"), "{prompt}");
    assert!(prompt.contains("- Passwort ••••••"), "{prompt}");
}
