//! What a chat that goes on gets to know: the model of the run and what changed since its start.

mod common;

use common::Server;
use serde_json::json;

fn set_model(server: &Server, id: &str, model: serde_json::Value) {
    let version = server.bot(id)["version"].clone();
    let changed = server.patch(
        &format!("/api/bots/{id}"),
        json!({"model": model, "version": version}),
    );
    assert_eq!(changed.status, 200, "{changed:?}");
}

/// The greeting runs on the small model and its session goes on: without a named model the program
/// would stay on the small one for good.
#[test]
fn the_small_model_of_the_greeting_does_not_stay_for_the_chat() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let turn = |text: &str| {
        server.send_text(&id, text);
        common::wait_for(text, std::time::Duration::from_secs(30), || {
            server.prompts(&id).contains(text).then_some(())
        });
        server.wait_idle(&id);
        let models = server.control(&format!("{id}.models"));
        models.lines().last().unwrap().to_string()
    };
    assert_eq!(
        server.control(&format!("{id}.models")).lines().next(),
        Some("new claude-haiku-5-5")
    );
    assert_eq!(turn("erste Frage"), "resume claude-opus-5-6[1m]");
    set_model(&server, &id, json!("claude-sonnet-5-6"));
    assert_eq!(turn("zweite Frage"), "resume claude-sonnet-5-6");
    set_model(&server, &id, json!(null));
    assert_eq!(turn("dritte Frage"), "resume claude-opus-5-6[1m]");
}

/// Claude Code keeps the system prompt of the session's start: what the user changed since comes with
/// the turn, once.
#[test]
fn a_running_claude_chat_hears_what_changed_since_it_started() {
    let server = Server::start_ready(30);
    let bot = server.create_bot("Koch");
    let id = bot["id"].as_str().unwrap().to_string();
    let turn = |text: &str| {
        server.send_text(&id, text);
        common::wait_for(text, std::time::Duration::from_secs(30), || {
            server.prompts(&id).contains(text).then_some(())
        });
        server.wait_idle(&id);
        let all = server.prompts(&id);
        let last = all.rsplit("\n---\n").find(|p| !p.is_empty()).unwrap();
        last.to_string()
    };
    let news = "Seit dem Stand zu Beginn dieses Gesprächs";
    turn("erste Frage");
    assert!(!turn("zweite Frage").contains(news), "nothing changed");

    let version = server.bot(&id)["version"].clone();
    let job = server.patch(
        &format!("/api/bots/{id}"),
        json!({"job": "Rezepte immer mit Kalorien", "name": "Smutje", "version": version}),
    );
    assert_eq!(job.status, 200, "{job:?}");
    let skill = server.post(
        "/api/skills",
        json!({"name": "menueplan", "description": "Nur Montag bis Freitag", "body": "Suppe"}),
    );
    assert_eq!(skill.status, 201, "{skill:?}");
    server.create_bot("Kellner");
    let memory = server.root.join(format!("data/bots/{id}/MEMORY.md"));
    std::fs::write(
        &memory,
        "# Gedächtnis\n\n## Regeln\n\n- Jonas isst wieder Fleisch\n",
    )
    .unwrap();
    let own = server.request(
        "PUT",
        "/api/instructions",
        Some(json!({"text": "Sag immer Käptn zu mir."})),
    );
    assert_eq!(own.status, 200, "{own:?}");

    let third = turn("dritte Frage");
    for new in [
        "Name: Smutje",
        "Job: Rezepte immer mit Kalorien",
        "menueplan: Nur Montag bis Freitag",
        "Kellner",
        "Jonas isst wieder Fleisch",
        "Sag immer Käptn zu mir.",
    ] {
        assert!(third.contains(new), "{new} is missing: {third}");
    }
    let fourth = turn("vierte Frage");
    assert!(!fourth.contains(news), "said once: {fourth}");
    assert!(!fourth.contains("Jonas"), "{fourth}");
}
