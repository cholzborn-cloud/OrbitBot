//! A model of its own for a routine (ADR 39): the chat keeps its model and its conversation, also
//! when the routine runs another program, and a model that is gone gives way to the Orbi's.
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn primary(server: &Server) -> String {
    server.primary()["id"].as_str().unwrap().to_string()
}

fn make(server: &Server, bot: &str, job: &str, model: Value) -> String {
    let made = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Bericht", "cron": "0 0 1 1 *", "instruction": format!("job:{job}"), "model": model}),
    );
    assert_eq!(made.status, 201, "{}", made.body);
    made.body["id"].as_str().unwrap().to_string()
}

fn run(server: &Server, bot: &str, id: &str) -> Value {
    let run = server.post(
        &format!("/api/routines/{id}/run?testTrigger=schedule"),
        json!({}),
    );
    assert!(run.status < 300, "{}", run.body);
    let ended = wait_for("the run", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] != "queued").then(|| runs[0].clone())
    });
    server.wait_idle(bot);
    ended
}

fn lines(server: &Server, name: &str) -> Vec<String> {
    let text = server.control(name);
    text.lines().map(String::from).collect()
}

/// The status lines of the server in the chat.
fn notices(server: &Server, bot: &str) -> Vec<String> {
    let list = server.messages(bot).into_iter();
    list.filter(|m| m["card"]["kind"] == "line")
        .filter_map(|m| m["card"]["text"].as_str().map(String::from))
        .collect()
}

fn install_codex(server: &Server) {
    use std::os::unix::fs::PermissionsExt;
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn start() -> Server {
    Server::start_ready_with(30, &[("ORBITBOT_TEST_MODE", "1")])
}

#[test]
fn a_routine_with_its_own_model_leaves_the_chat_as_it_is() {
    let server = start();
    let bot = primary(&server);
    let before = server.bot(&bot);
    server.send_text(&bot, "job:reply:im-chat");
    server.wait_message(&bot, "im-chat", Duration::from_secs(20));
    server.wait_idle(&bot);
    let id = make(&server, &bot, "reply:Zahlen-da", json!({"model": "haiku"}));
    for _ in 0..2 {
        assert_eq!(run(&server, &bot, &id)["status"], "done");
    }
    server.send_text(&bot, "job:reply:wieder-chat");
    server.wait_message(&bot, "wieder-chat", Duration::from_secs(20));
    server.wait_idle(&bot);

    // Without the greeting of a new Orbi.
    let models = lines(&server, &format!("{bot}.models")).split_off(1);
    let session = lines(&server, &format!("{bot}.sessions")).split_off(1);
    let starts: Vec<&str> = models
        .iter()
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(starts, ["resume", "new", "resume", "resume"], "{models:?}");
    assert!(models[1].ends_with(" claude-haiku-5-5") && models[2].ends_with(" claude-haiku-5-5"));
    assert_eq!(models[0].split(' ').nth(1), models[3].split(' ').nth(1));
    assert_eq!(
        session[0], session[3],
        "the chat went on in its own session"
    );
    assert_eq!(session[1], session[2], "the routine has one, too");
    assert_ne!(session[0], session[1]);
    let after = server.bot(&bot);
    for key in ["harness", "model", "effort"] {
        assert_eq!(after[key], before[key], "{key}");
    }
    // The chat learns once what the routine wrote.
    let prompts = server.control(&format!("{bot}.prompts"));
    let last = prompts.rsplit("\n---\n").nth(1).unwrap();
    assert!(last.contains("Routine „Bericht“: „Zahlen-da“"), "{last}");
}

#[test]
fn a_routine_may_run_another_program_than_its_orbi() {
    let mut server = start();
    install_codex(&server);
    server.restart();
    let bot = primary(&server);
    server.send_text(&bot, "job:reply:im-chat");
    server.wait_message(&bot, "im-chat", Duration::from_secs(20));
    server.wait_idle(&bot);
    let own = json!({"harness": "codex", "model": "fake-codex", "effort": "low"});
    let id = make(&server, &bot, "reply:x", own.clone());
    assert_eq!(run(&server, &bot, &id)["status"], "done");
    server.wait_message(&bot, "codex-answer", Duration::from_secs(5));
    assert_eq!(server.bot(&bot)["harness"], "claude");
    server.send_text(&bot, "job:reply:wieder-chat");
    server.wait_message(&bot, "wieder-chat", Duration::from_secs(20));
    let sessions = lines(&server, &format!("{bot}.sessions"));
    assert_eq!(sessions[0], sessions[1]);
    assert_eq!(
        server.get(&format!("/api/bots/{bot}/routines")).body[0]["model"],
        own
    );

    // The program is gone: the Orbi's own model does it, and says so once.
    server.wait_idle(&bot);
    std::fs::remove_file(server.root.join("bin/codex")).unwrap();
    server.restart();
    for _ in 0..2 {
        let ended = run(&server, &bot, &id);
        assert_eq!(ended["status"], "done");
        let note = ended["note"].as_str().unwrap();
        assert!(note.contains("Codex ist nicht mehr installiert"), "{note}");
    }
    let said = notices(&server, &bot);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("Codex ist nicht mehr installiert"));
}

#[test]
fn a_limit_of_the_routines_model_never_holds_up_the_chat() {
    let server = start();
    let bot = primary(&server);
    // Once before anything happened, once in the middle of the work.
    let own = json!({"harness": "claude", "model": "haiku"});
    for (job, text) in [
        ("limit:600:reply:sofort", "sofort"),
        ("steps:2:limit:600:reply:mitten", "mitten"),
    ] {
        let _ = std::fs::remove_file(server.control.join(format!("{bot}.limited")));
        let id = make(&server, &bot, job, own.clone());
        let ended = run(&server, &bot, &id);
        assert_eq!(ended["status"], "done", "{ended}");
        let note = ended["note"].as_str().unwrap();
        assert!(
            note.contains("haiku hat gerade sein Limit erreicht"),
            "{note}"
        );
        server.wait_message(&bot, text, Duration::from_secs(5));
    }
    assert!(
        server.bot(&bot)["limitedUntil"].is_null(),
        "{}",
        server.bot(&bot)
    );
    let prompts = server.control(&format!("{bot}.prompts"));
    let took_over = prompts
        .split("\n---\n")
        .filter(|p| p.contains("hat ein anderes Modell angefangen"));
    assert_eq!(took_over.count(), 1);
    let last = prompts
        .rsplit("\n---\n")
        .find(|p| !p.trim().is_empty())
        .unwrap();
    assert!(!last.contains("ihr eigenes Gespräch"), "{last}");
    server.send_text(&bot, "job:reply:chat-geht");
    server.wait_message(&bot, "chat-geht", Duration::from_secs(20));
}

#[test]
fn a_model_that_is_gone_gives_way_to_the_one_of_the_orbi() {
    let server = start();
    let bot = primary(&server);
    let id = make(
        &server,
        &bot,
        "nomodel:claude-haiku-5-5:reply:trotzdem",
        json!({"harness": "claude", "model": "haiku"}),
    );
    for _ in 0..2 {
        let ended = run(&server, &bot, &id);
        assert_eq!(ended["status"], "done", "{ended}");
        assert!(ended["note"].as_str().unwrap().contains("haiku"), "{ended}");
    }
    let texts = server.messages(&bot);
    let answers = texts.iter().filter(|m| m["text"] == "trotzdem").count();
    assert_eq!(answers, 2);
    assert!(texts.iter().all(|m| m["error"] != true), "{texts:?}");
    let said = notices(&server, &bot);
    assert_eq!(said.len(), 1, "{said:?}");
    // It works again: the next time it is gone is news again.
    let fixed = server.patch(
        &format!("/api/routines/{id}"),
        json!({"instruction": "job:reply:da"}),
    );
    assert_eq!(fixed.status, 200);
    assert_eq!(run(&server, &bot, &id)["note"], Value::Null);
    let gone = server.patch(
        &format!("/api/routines/{id}"),
        json!({"instruction": "job:nomodel:claude-haiku-5-5:reply:da"}),
    );
    assert_eq!(gone.status, 200);
    run(&server, &bot, &id);
    assert_eq!(notices(&server, &bot).len(), 2);
}

#[test]
fn only_a_model_that_exists_is_taken_and_never_for_a_group() {
    let server = start();
    let bot = primary(&server);
    let other = server.create_bot("Bea")["id"].as_str().unwrap().to_string();
    let path = format!("/api/bots/{bot}/routines");
    let with = |model: Value| json!({"name": "R", "cron": "0 0 1 1 *", "instruction": "job:reply:x", "model": model});
    for bad in [
        json!({"model": "gibt-es-nicht"}),
        json!({"harness": "codex"}),
        json!({"harness": "nope"}),
        json!("haiku"),
    ] {
        let refused = server.post(&path, with(bad.clone()));
        assert_eq!(refused.status, 400, "{bad}: {}", refused.body);
        assert_eq!(refused.body["code"], "routine_model_invalid", "{bad}");
    }
    let group = server.post(
        "/api/groups",
        json!({"name": "Team", "members": [bot, other]}),
    );
    let g = group.body["id"].as_str().unwrap();
    let mut body = with(json!({"model": "haiku"}));
    body["groupId"] = json!(g);
    assert_eq!(server.post(&path, body).status, 400);
    // A routine that moves into the group loses its model.
    let id = make(&server, &bot, "reply:x", json!({"model": "haiku"}));
    let moved = server.patch(&format!("/api/routines/{id}"), json!({"groupId": g}));
    assert_eq!(moved.status, 200, "{}", moved.body);
    assert_eq!(moved.body["model"], Value::Null);
}

/// A change that names only one field keeps the others: `--effort high` made a routine with a model
/// of its own run on the default of its Orbi's program.
#[test]
fn a_change_of_one_field_keeps_the_rest_of_the_model() {
    let server = start();
    let bot = primary(&server);
    let own = json!({"harness": "claude", "model": "haiku", "effort": "low"});
    let id = make(&server, &bot, "reply:x", own);
    let change = |model: Value| {
        let done = server.patch(&format!("/api/routines/{id}"), json!({"model": model}));
        assert_eq!(done.status, 200, "{}", done.body);
        done.body["model"].clone()
    };
    let after = change(json!({"effort": "high"}));
    assert_eq!(after["model"], "haiku", "{after}");
    assert_eq!(after["effort"], "high", "{after}");
    // The effort belongs to the model it was chosen for.
    let after = change(json!({"model": "opus"}));
    assert_eq!(
        (&after["model"], &after["effort"]),
        (&json!("opus"), &Value::Null)
    );
}

/// "Chat leeren" looks for the files of a session where its program keeps them: a routine that fell
/// back from Codex to the Orbi's Claude leaves a session of Claude in the chat.
#[test]
fn a_session_is_noted_with_the_program_that_made_it() {
    let mut server = start();
    install_codex(&server);
    server.restart();
    let bot = primary(&server);
    // The chat starts a new conversation with this run.
    let cleared = server.delete(&format!("/api/bots/{bot}/messages"));
    assert_eq!(cleared.status, 200, "{}", cleared.body);
    server.write_control("codex.limit", "");
    let own = json!({"harness": "codex", "model": "fake-codex"});
    let id = make(&server, &bot, "reply:trotzdem", own);
    assert_eq!(run(&server, &bot, &id)["status"], "done");
    server.wait_message(&bot, "trotzdem", Duration::from_secs(5));
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let program = |chat: &str| -> String {
        let sql = "SELECT harness FROM chat_sessions WHERE chat = ? AND cleared = 0";
        db.query_row(sql, [chat], |r| r.get(0)).unwrap()
    };
    assert_eq!(program("direct"), "claude");
    assert_eq!(program(&format!("routine:{id}")), "codex");
}
