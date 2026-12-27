//! How many Orbis work at once, chosen in the app: at once, over a restart, and without moving a
//! server that only has `MAX_CONCURRENT_RUNS`.
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn limit(server: &Server) -> Value {
    let answer = server.get("/api/run-limit");
    assert_eq!(answer.status, 200, "{answer:?}");
    answer.body
}

fn choose(server: &Server, value: Value) -> u16 {
    let body = json!({"maxConcurrentRuns": value});
    server.request("PUT", "/api/settings", Some(body)).status
}

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_owned()
}

fn works(server: &Server, bot: &str, needle: &str) {
    wait_for(needle, Duration::from_secs(20), || {
        server.prompts(bot).contains(needle).then_some(())
    });
}

#[test]
fn a_new_number_counts_at_once_and_after_a_restart() {
    let mut server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));
    for bot in [&a, &b, &c] {
        server.wait_idle(bot);
    }
    server.send_text(&a, "job:hang");
    server.wait_control(&format!("{a}.hang"));
    server.send_text(&b, "job:hang probe-b");
    std::thread::sleep(Duration::from_secs(1));
    assert!(!server.prompts(&b).contains("probe-b"), "one place only");

    // Raised: Bea starts while the first Orbi still works.
    assert_eq!(choose(&server, json!(2)), 200);
    server.wait_control(&format!("{b}.hang"));
    assert_eq!(limit(&server)["limit"], 2);

    // Lowered: both go on working, the third waits.
    assert_eq!(choose(&server, json!(1)), 200);
    server.send_text(&c, "job:reply:ok probe-c");
    std::thread::sleep(Duration::from_secs(1));
    assert!(!server.prompts(&c).contains("probe-c"));
    for bot in [&a, &b] {
        let state = server.get("/api/state").body;
        let shown = state["bots"].as_array().unwrap();
        let shown = shown.iter().find(|x| x["id"] == bot.as_str()).unwrap();
        assert_eq!(shown["working"], true, "lowering stops nothing");
    }
    // One of two ends: still one at work, which is the limit.
    let stop = |bot: &str| {
        server
            .post(&format!("/api/bots/{bot}/stop"), json!({}))
            .status
    };
    assert_eq!(stop(&a), 200);
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(1));
    assert!(!server.prompts(&c).contains("probe-c"));
    assert_eq!(stop(&b), 200);
    works(&server, &c, "probe-c");

    assert_eq!(choose(&server, json!(7)), 200);
    server.restart();
    let after = limit(&server);
    assert_eq!(
        after["limit"], 7,
        "the chosen number wins over the server's"
    );
    assert_eq!(after["chosen"], 7);
    assert_eq!(after["serverDefault"], 1);
}

#[test]
fn a_server_with_its_own_number_keeps_it_until_one_is_chosen() {
    let mut server = Server::start_ready_with(30, &[("MAX_CONCURRENT_RUNS", "4")]);
    for _ in 0..2 {
        let now = limit(&server);
        assert_eq!(now["limit"], 4, "{now}");
        assert_eq!(now["chosen"], Value::Null);
        server.restart();
    }
    // Other settings saved: still the server's number.
    let saved = server.request("PUT", "/api/settings", Some(json!({"theme": "light"})));
    assert_eq!(saved.status, 200);
    server.restart();
    assert_eq!(limit(&server)["limit"], 4);

    for wrong in [json!(0), json!(-1), json!(1.5), json!("3"), json!(true)] {
        assert_eq!(choose(&server, wrong.clone()), 400, "{wrong}");
    }
    // No upper bound; this computer says what it has.
    assert_eq!(choose(&server, json!(100_000)), 200);
    let now = limit(&server);
    assert_eq!(now["limit"], 100_000);
    let recommended = now["recommended"].as_u64().expect("a recommendation");
    assert!(recommended >= 1);
    assert_eq!(now["warnAbove"], recommended * 2);

    assert_eq!(choose(&server, Value::Null), 200);
    assert_eq!(limit(&server)["limit"], 4, "back to the server's number");
}
