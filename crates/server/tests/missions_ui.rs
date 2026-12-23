//! Missions in the chat surface (step 6, phase 3, package A): the user routes `GET /api/missions`
//! (and that `/status` is gone) against a real `orbitbotd` with throwaway data. The fake harness runs the `job:`
//! written in the message (see `fixtures/fake_claude.sh`).

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn missions_of(server: &Server, bot: &str) -> Vec<Value> {
    server
        .get(&format!("/api/missions?chat=bot:{bot}"))
        .body
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_plan_a_step_and_finish_show_up_with_a_report_after_the_closing_bubble() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:plan:1:step:done:1:finish:reply:abschlusswort-zeigen",
    );
    server.wait_idle(&a);
    let view = wait_for("the saved report", Duration::from_secs(20), || {
        missions_of(&server, &a)
            .into_iter()
            .find(|m| m["card"]["status"] == "done" && !m["report"].is_null())
    });
    assert_eq!(view["chatKey"], format!("bot:{a}"));
    assert_eq!(view["minimal"], false);
    assert!(view["lanes"].as_array().unwrap().is_empty());
    let report = &view["report"];
    assert!(
        report["result"]
            .as_str()
            .unwrap()
            .contains("abschlusswort-zeigen"),
        "{report}"
    );
    let bubble = server.wait_message(&a, "abschlusswort-zeigen", Duration::from_secs(5));
    assert!(
        view["reportAt"].as_i64().unwrap() > bubble["at"].as_i64().unwrap(),
        "the report card sits after the closing bubble"
    );
    assert!(
        !view.to_string().contains('#'),
        "no ids in the view: {view}"
    );
    // The same view by id; the list needs a chat.
    let mission = view["id"].as_i64().unwrap();
    assert_eq!(server.get(&format!("/api/missions/{mission}")).status, 200);
    assert_eq!(server.get("/api/missions").status, 400);
}

#[test]
fn the_status_route_is_gone() {
    let server = Server::start_ready_with(30, &[]);
    assert_eq!(server.get("/api/missions/1/status").status, 404);
}

#[test]
fn an_orbi_token_gets_403_on_the_mission_routes() {
    let server = Server::start_ready_with(30, &[]);
    let a = id(&server.primary());
    let script = "base=${ORBITBOT_URL}\n\
        curl -s -o /dev/null -w 'list=%{http_code}\\n' -H \"Authorization: Bearer $ORBITBOT_TOKEN\" \"$base/api/missions\"\n\
        curl -s -o /dev/null -w 'one=%{http_code}\\n' -H \"Authorization: Bearer $ORBITBOT_TOKEN\" \"$base/api/missions/1\"\n";
    std::fs::write(server.control.join("mac-m.sh"), script).unwrap();
    server.send_text(&a, "mac-e2e-m");
    server.wait_message(&a, "mac-done-m", Duration::from_secs(20));
    server.wait_idle(&a);
    let out = server.control("mac-m.out");
    assert!(out.contains("list=403"), "{out}");
    assert!(out.contains("one=403"), "{out}");
}
