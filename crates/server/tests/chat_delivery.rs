mod common;

use common::Server;
use serde_json::json;

#[test]
fn a_group_waits_for_the_single_worker_and_a_stop_survives_restart() {
    let mut server = Server::start_ready_with(1, &[("MAX_CONCURRENT_RUNS", "1")]);
    let first = server.primary()["id"].as_str().unwrap().to_owned();
    let second = server.create_bot("Second")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let group = server.post(
        "/api/groups",
        json!({"name":"Team","members":[first,second]}),
    );
    let path = format!(
        "/api/groups/{}/messages",
        group.body["id"].as_str().unwrap()
    );
    server.wait_idle(&first);
    server.wait_idle(&second);
    server.send_text(&first, "job:hangonce");
    server.wait_control(&format!("{first}.hang"));
    assert_eq!(
        server
            .post(&path, json!({"text":"@Second slot-probe"}))
            .status,
        202
    );
    assert_eq!(server.delete(&path).status, 409);
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT status FROM messages WHERE role='group' AND bot_id=? ORDER BY id DESC LIMIT 1",
            [&second],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "queued"
    );
    assert_eq!(
        server
            .post(&format!("/api/bots/{first}/stop"), json!({}))
            .status,
        200
    );
    server.wait_idle(&second);
    assert!(server.prompts(&second).contains("slot-probe"));
    server.restart();
    server.wait_idle(&first);
    assert_eq!(server.prompts(&first).matches("job:hangonce").count(), 1);
}

#[test]
fn retries_survive_parallel_posts_and_restarts_and_do_not_run_twice() {
    let mut server = Server::start_ready(1);
    let id = server.primary()["id"].as_str().unwrap().to_owned();
    let path = format!("/api/bots/{id}/messages");
    let body = json!({"text":"delivery probe", "clientId":"one-click"});
    let first = std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| server.post(&path, body.clone())))
            .collect();
        let ids: Vec<_> = attempts
            .into_iter()
            .map(|r| {
                let response = r.join().unwrap();
                assert_eq!(response.status, 202);
                response.body["id"].as_i64().unwrap()
            })
            .collect();
        assert!(ids.iter().all(|i| *i == ids[0]));
        ids[0]
    });
    server.wait_idle(&id);
    // A window that never got the answer finds its send in the list, by the id it gave and without the stored fingerprint.
    let list = server.get(&path).body;
    let sent = |list: &serde_json::Value| {
        let of = |m: &&serde_json::Value| m["clientId"] == "one-click";
        list.as_array().unwrap().iter().filter(of).count()
    };
    assert_eq!(sent(&list), 1);
    server.restart();
    assert_eq!(server.post(&path, body.clone()).body["id"], first);
    let other = server.create_bot("Second");
    let group = server.post(
        "/api/groups",
        json!({"name":"Team", "members":[id,other["id"]]}),
    );
    let group_path = format!(
        "/api/groups/{}/messages",
        group.body["id"].as_str().unwrap()
    );
    let g = server.post(&group_path, body.clone());
    assert_eq!(g.status, 202);
    assert_ne!(g.body["id"], first);
    assert_eq!(server.post(&group_path, body).body["id"], g.body["id"]);
    assert_eq!(
        server
            .get(&group_path)
            .body
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["text"] == "delivery probe" && m["sender"].is_null())
            .count(),
        1
    );
}

#[test]
fn clear_rejects_a_paused_queue_and_only_reports_success_after_commit() {
    let server = Server::start_ready(1);
    let id = server.primary()["id"].as_str().unwrap().to_owned();
    let base = format!("/api/bots/{id}");
    let messages = format!("{base}/messages");
    server.post(&format!("{base}/pause"), json!({"paused":true}));
    server.send_text(&id, "paused request");
    assert_eq!(server.delete(&messages).status, 409);
    assert!(
        server
            .messages(&id)
            .iter()
            .any(|m| m["text"] == "paused request")
    );
    server.post(&format!("{base}/stop"), json!({}));
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.execute_batch("UPDATE bots SET unread=1, session_id='previous'; CREATE TRIGGER fail_reset BEFORE UPDATE OF session_id ON bots BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
    assert_eq!(server.delete(&messages).status, 500);
    assert!(!server.messages(&id).is_empty());
    db.execute_batch("DROP TRIGGER fail_reset").unwrap();
    assert_eq!(server.delete(&messages).status, 200);
    assert!(server.messages(&id).is_empty());
    assert_eq!(server.bot(&id)["unread"], 0);
    assert!(
        db.query_row(
            "SELECT session_id IS NULL FROM bots WHERE id=?",
            [id],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
}
