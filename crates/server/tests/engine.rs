//! What the app shows as model and effort is what runs, wherever the order comes from. An Orbi, a
//! group or a routine without a stored model takes the newest of its program (`src/engine.rs`).
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const NEWEST: &str = "claude-opus-5-6[1m]";

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

/// Model and effort of the last start of Claude Code for this Orbi.
fn ran(server: &Server, bot: &str) -> (String, String) {
    let last = |name: &str| {
        let text = server.control(&format!("{bot}.{name}"));
        text.lines().last().unwrap_or_default().to_string()
    };
    let model = last("models").split_once(' ').unwrap().1.to_string();
    (model, last("effort"))
}

fn newest() -> (String, String) {
    (NEWEST.into(), "--effort medium".into())
}

/// The app is told the same; the stored choice stays empty.
fn shows_newest(view: &Value) {
    let engine = json!({"model": NEWEST, "effort": "medium"});
    assert_eq!(view["engine"], engine, "{view}");
    assert_eq!(view["model"], Value::Null, "{view}");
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
fn a_message_and_a_handoff_run_what_the_app_shows() {
    let server = start();
    let bot = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    server.wait_idle(&bea);
    // The first words still come from the small model.
    assert!(ran(&server, &bea).0.contains("haiku"));

    server.send_text(&bot, "job:ask:Bea:reply:fertig");
    server.wait_message(&bot, "asked-0", Duration::from_secs(30));
    server.wait_idle(&bot);
    assert_eq!(ran(&server, &bot), newest(), "the message");
    assert_eq!(ran(&server, &bea), newest(), "the handoff");
    shows_newest(&server.bot(&bot));
    shows_newest(&server.bot(&bea));

    // Only the effort is chosen: it stays and the model is still the newest.
    let version = server.bot(&bea)["version"].clone();
    let set = server.patch(
        &format!("/api/bots/{bea}"),
        json!({"effort": "low", "version": version}),
    );
    assert_eq!(
        set.body["engine"],
        json!({"model": NEWEST, "effort": "low"})
    );
    server.send_text(&bea, "job:reply:sparsam");
    server.wait_message(&bea, "sparsam", Duration::from_secs(20));
    server.wait_idle(&bea);
    assert_eq!(ran(&server, &bea), (NEWEST.into(), "--effort low".into()));

    // A chosen model runs as it is, and the app has nothing to fill in.
    let version = server.bot(&bea)["version"].clone();
    let set = server.patch(
        &format!("/api/bots/{bea}"),
        json!({"model": "claude-sonnet-5-6", "effort": "high", "version": version}),
    );
    assert_eq!(set.body["engine"], Value::Null, "{}", set.body);
    server.send_text(&bea, "job:reply:gewaehlt");
    server.wait_message(&bea, "gewaehlt", Duration::from_secs(20));
    server.wait_idle(&bea);
    assert_eq!(
        ran(&server, &bea),
        ("claude-sonnet-5-6".into(), "--effort high".into())
    );
}

#[test]
fn a_group_without_a_model_runs_what_the_app_shows() {
    let server = start();
    let bot = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    server.wait_idle(&bea);
    let group = server.post(
        "/api/groups",
        json!({"name": "Team", "members": [bot, bea]}),
    );
    shows_newest(&group.body);
    let g = id(&group.body);
    let sent = server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Bea bitte antworte kurz"}),
    );
    assert_eq!(sent.status, 202, "{sent:?}");
    wait_for("the answer", Duration::from_secs(30), || {
        let rows = server.get(&format!("/api/groups/{g}/messages")).body;
        rows.as_array()?
            .iter()
            .any(|m| {
                m["text"]
                    .as_str()
                    .is_some_and(|t| t.contains(&format!("group-answer-{bea}")))
            })
            .then_some(())
    });
    server.wait_idle(&bea);
    assert_eq!(ran(&server, &bea), newest());
    shows_newest(&server.get("/api/groups").body[0]);
}

#[test]
fn a_routine_runs_what_the_app_shows() {
    let mut server = start();
    install_codex(&server);
    server.restart();
    let bot = id(&server.primary());
    let run = |model: Value, text: &str| {
        let made = server.post(
            &format!("/api/bots/{bot}/routines"),
            json!({"name": "R", "cron": "0 0 1 1 *", "instruction": format!("job:reply:{text}"), "model": model}),
        );
        assert_eq!(made.status, 201, "{}", made.body);
        let r = id(&made.body);
        let started = server.post(
            &format!("/api/routines/{r}/run?testTrigger=schedule"),
            json!({}),
        );
        assert!(started.status < 300, "{}", started.body);
        wait_for("the run", Duration::from_secs(30), || {
            let runs = server.get(&format!("/api/routines/{r}/runs")).body;
            (runs[0]["status"] == "done").then_some(())
        });
        server.wait_idle(&bot);
    };
    run(Value::Null, "wie-der-orbi");
    assert_eq!(ran(&server, &bot), newest());
    // Another program without a model: the newest of that one, with its first effort.
    run(json!({"harness": "codex"}), "x");
    let started = server.control("codex.starts");
    assert!(started.contains("fake-codex"), "{started}");
    assert!(
        started.contains("model_reasoning_effort=\"low\""),
        "{started}"
    );
}

/// Without a list the program decides, as before.
#[test]
fn a_program_without_a_model_list_still_works() {
    let mut server = start();
    install_codex(&server);
    server.write_control("models.fail", "");
    server.restart();
    let bot = id(&server.primary());
    let version = server.bot(&bot)["version"].clone();
    let set = server.patch(
        &format!("/api/bots/{bot}"),
        json!({"harness": "codex", "version": version}),
    );
    assert_eq!(set.status, 200, "{}", set.body);
    assert_eq!(set.body["engine"], Value::Null);
    server.send_text(&bot, "job:reply:x");
    server.wait_message(&bot, "codex-answer", Duration::from_secs(30));
    let started = server.control("codex.starts");
    assert!(!started.contains("fake-codex"), "{started}");
}
