//! Step 4 API: settings, looks, chat additions, search, usage and attachments.

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::time::Duration;

#[test]
fn settings_and_instructions_round_trip() {
    let server = Server::start_ready(30);
    let defaults = server.get("/api/settings");
    assert_eq!(defaults.status, 200);
    assert_eq!(defaults.body["name"], "Test User");
    assert_eq!(defaults.body["sidebar"]["width"], 336);

    let changed = server.request(
        "PUT",
        "/api/settings",
        Some(json!({"name": "Anna", "theme": "light", "notifications": {"group": false}})),
    );
    assert_eq!(changed.status, 200, "{changed:?}");
    assert_eq!(changed.body["theme"], "light");
    assert_eq!(changed.body["notifications"]["group"], false);
    assert_eq!(changed.body["notifications"]["direct"], true);
    assert_eq!(server.get("/api/settings").body["theme"], "light");
    assert_eq!(server.get("/api/state").body["me"]["name"], "Anna");

    for bad in [
        json!({"theme": "blue"}),
        json!({"sidebar": {"width": 100}}),
        json!({"pins": ["bot:"]}),
    ] {
        assert_eq!(
            server.request("PUT", "/api/settings", Some(bad)).status,
            400
        );
    }
    assert_eq!(
        server
            .request("PUT", "/api/settings", Some(json!({"pins": ["bot:nope"]})))
            .status,
        404
    );

    // Deleting a pinned Orbi or group removes its pin.
    let bot = server.create_bot("Pinned");
    let other = server.create_bot("Partner");
    let id = bot["id"].as_str().unwrap();
    let group = server.post(
        "/api/groups",
        json!({"name": "Pinned group", "members": [id, other["id"]]}),
    );
    let g_id = group.body["id"].as_str().unwrap();
    let pins = json!({"pins": [format!("group:{g_id}"), format!("bot:{id}")]});
    assert_eq!(
        server.request("PUT", "/api/settings", Some(pins)).status,
        200
    );
    assert_eq!(server.delete(&format!("/api/bots/{id}")).status, 200);
    assert_eq!(
        server.get("/api/settings").body["pins"],
        json!([format!("group:{g_id}")])
    );
    assert_eq!(server.delete(&format!("/api/groups/{g_id}")).status, 200);
    assert_eq!(server.get("/api/settings").body["pins"], json!([]));

    // The field holds only what the user typed: never the shared USER.md the Orbis write to.
    assert_eq!(server.get("/api/instructions").body["text"], "");
    let text = "# Über Anna\n\n- Mag kurze Antworten\n";
    let put = server.request("PUT", "/api/instructions", Some(json!({"text": text})));
    assert_eq!(put.status, 200);
    assert_eq!(server.get("/api/instructions").body["text"], text);
    let too_long = server.request(
        "PUT",
        "/api/instructions",
        Some(json!({"text": "x".repeat(8001)})),
    );
    assert_eq!(too_long.status, 400);
    assert_eq!(server.get("/api/instructions").body["text"], text);
}

#[test]
fn changed_reply_length_reaches_an_existing_session() {
    let server = Server::start_ready(30);
    let primary = server.primary();
    let id = primary["id"].as_str().unwrap();
    server.send_text(id, "Erste Frage");
    server.wait_message(id, "fake-response", Duration::from_secs(10));
    server.wait_idle(id);
    assert!(server.prompts(id).contains("Antwortlänge: Standard"));

    let changed = server.request("PUT", "/api/settings", Some(json!({"replyLength":"short"})));
    assert_eq!(changed.status, 200);
    server.send_text(id, "Zweite Frage");
    let latest = wait_for("the updated turn prompt", Duration::from_secs(10), || {
        let prompts = server.prompts(id);
        prompts.contains("Zweite Frage").then_some(prompts)
    });
    assert!(latest.contains("Erste Frage"));
    let updated = latest
        .rsplit("\n---\n")
        .find(|prompt| prompt.contains("Zweite Frage"))
        .unwrap();
    assert!(updated.contains("Antwortlänge: Kürzer"));
}

#[test]
fn orbi_looks_are_stored_validated_and_migrated_once() {
    let server = Server::start_ready(30);
    assert_eq!(server.primary()["figure"], "strobi");
    let created = server.post(
        "/api/bots",
        json!({"name": "Look", "harness": "claude", "figure": "nova", "color": "#AABBCC"}),
    );
    assert_eq!(created.status, 201);
    assert_eq!(created.body["figure"], "nova");
    assert_eq!(created.body["color"], "#aabbcc");
    let id = created.body["id"].as_str().unwrap();

    let path = format!("/api/bots/{id}");
    assert_eq!(server.patch(&path, json!({"figure": "nope"})).status, 400);
    assert_eq!(server.patch(&path, json!({"color": "red"})).status, 400);
    let cleared = server.patch(&path, json!({"figure": "erdi", "color": null}));
    assert_eq!(cleared.body["figure"], "erdi");
    assert!(cleared.body["color"].is_null());

    let looks = json!({"looks": {
        id: {"shape": "mopsi", "color": "#112233"},
        "gone": {"shape": "nova"},
    }});
    let first = server.post("/api/migrations/browser", looks.clone());
    assert_eq!(first.body["migrated"], true, "{first:?}");
    assert_eq!(server.bot(id)["figure"], "mopsi");
    assert_eq!(server.bot(id)["color"], "#112233");
    let second = server.post("/api/migrations/browser", looks);
    assert_eq!(second.body["migrated"], false);
}

#[test]
fn replies_reactions_search_and_clearing_work_in_direct_and_group_chats() {
    let server = Server::start_ready(30);
    let a = server.create_bot("Alpha");
    let b = server.create_bot("Beta");
    let a_id = a["id"].as_str().unwrap();
    let b_id = b["id"].as_str().unwrap();

    let first = server.send_text(a_id, "findme direct question");
    server.wait_idle(a_id);
    let reply = server.post(
        &format!("/api/bots/{a_id}/messages"),
        json!({"text": "follow up", "replyTo": first["id"]}),
    );
    assert_eq!(reply.status, 202);
    assert_eq!(reply.body["replyTo"], first["id"]);
    wait_for("reply prompt", Duration::from_secs(10), || {
        server
            .prompts(a_id)
            .contains("Antwort auf diese Nachricht: „findme direct question“")
            .then_some(())
    });
    server.wait_idle(a_id);

    let path = format!("/api/messages/{}/reactions", first["id"]);
    let on = server.post(&path, json!({"emoji": "👍"}));
    assert_eq!(
        on.body["reactions"],
        json!([{"emoji": "👍", "count": 1, "me": true}])
    );
    assert_eq!(server.post(&path, json!({"emoji": "abc"})).status, 400);
    assert_eq!(
        server.post(&path, json!({"emoji": "👍"})).body["reactions"],
        json!([])
    );
    assert_eq!(
        server
            .post("/api/messages/999999/reactions", json!({"emoji": "👍"}))
            .status,
        404
    );

    let group = server.post(
        "/api/groups",
        json!({"name": "Team", "members": [a_id, b_id]}),
    );
    assert_eq!(group.status, 201);
    let g_id = group.body["id"].as_str().unwrap();
    let gm = server.post(
        &format!("/api/groups/{g_id}/messages"),
        json!({"text": "findme group note"}),
    );
    assert_eq!(gm.status, 202);
    assert_ne!(gm.body["id"], first["id"], "ids are unique across chats");
    let reacted = server.post(
        &format!("/api/messages/{}/reactions", gm.body["id"]),
        json!({"emoji": "🎉"}),
    );
    assert_eq!(reacted.body["reactions"][0]["emoji"], "🎉");

    let hits = server.get("/api/search?q=FINDME&limit=10").body["hits"]
        .as_array()
        .unwrap()
        .clone();
    let kinds: Vec<_> = hits.iter().map(|h| h["chatType"].clone()).collect();
    assert!(kinds.contains(&json!("bot")) && kinds.contains(&json!("group")));
    assert!(hits.iter().any(|h| h["chatId"] == g_id));
    assert_eq!(server.get("/api/search?q=").status, 400);

    wait_for("group idle", Duration::from_secs(10), || {
        [a_id, b_id]
            .iter()
            .all(|id| server.bot(id)["working"] == false)
            .then_some(())
    });
    std::thread::sleep(Duration::from_millis(300));
    server.wait_idle(a_id);
    assert_eq!(
        server.delete(&format!("/api/bots/{a_id}/messages")).status,
        200
    );
    assert!(server.messages(a_id).is_empty());
    assert!(!server.messages(b_id).is_empty(), "other chats stay");
    // A group with a running turn cannot be cleared, like a direct chat.
    server.post(
        &format!("/api/groups/{g_id}/messages"),
        json!({"text": "@Beta group-slow"}),
    );
    assert_eq!(
        server
            .delete(&format!("/api/groups/{g_id}/messages"))
            .status,
        409
    );
    // Once the turn is over, clearing works.
    wait_for(
        "group clear after the turn",
        Duration::from_secs(15),
        || {
            (server
                .delete(&format!("/api/groups/{g_id}/messages"))
                .status
                == 200)
                .then_some(())
        },
    );
    let group_messages = server.get(&format!("/api/groups/{g_id}/messages"));
    assert!(
        group_messages
            .body
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["id"] != gm.body["id"]),
        "{group_messages:?}"
    );
}

#[test]
fn attachments_upload_download_delete_and_reach_the_prompt() {
    let server = Server::start_ready(30);
    let a = server.create_bot("Files");
    let b = server.create_bot("Other");
    let a_id = a["id"].as_str().unwrap();
    let b_id = b["id"].as_str().unwrap();

    // Over axum's 2 MB default body limit.
    let big = vec![7u8; 3 * 1024 * 1024];
    let (status, _, body) = server.raw(
        "POST",
        &format!("/api/bots/{a_id}/attachments?name=Foto%20%C3%BC.png"),
        "image/png",
        &big,
    );
    assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
    let image: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(image["name"], "Foto ü.png");
    assert_eq!(image["mediaType"], "image/png");
    assert_eq!(image["size"], big.len());
    let image_id = image["id"].as_str().unwrap();

    let (status, head, bytes) = server.raw("GET", &format!("/api/attachments/{image_id}"), "", b"");
    assert_eq!(status, 200);
    assert_eq!(bytes, big);
    assert!(head.contains("content-type: image/png"));
    assert!(head.contains("content-disposition: inline;"));
    assert!(head.contains("x-content-type-options: nosniff"));

    let (status, _, body) = server.raw(
        "POST",
        &format!("/api/bots/{a_id}/attachments?name=page.html"),
        "text/html",
        b"<script>alert(1)</script>",
    );
    assert_eq!(status, 201);
    let html: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let (_, head, _) = server.raw(
        "GET",
        &format!("/api/attachments/{}", html["id"].as_str().unwrap()),
        "",
        b"",
    );
    assert!(head.contains("content-type: application/octet-stream"));
    assert!(head.contains("content-disposition: attachment;"));

    // The same file as a running page: sealed off by its own answer, and only for HTML (ADR 51).
    let preview = |id: &str| format!("/api/attachments/{id}/preview");
    let (status, head, body) = server.raw("GET", &preview(html["id"].as_str().unwrap()), "", b"");
    assert_eq!(status, 200);
    assert!(head.contains("content-type: text/html; charset=utf-8"));
    assert!(head.contains(
        "content-security-policy: sandbox allow-forms allow-scripts allow-pointer-lock; default-src 'none';"
    ));
    assert!(!head.contains("allow-same-origin"));
    assert!(body.ends_with(b"<script>alert(1)</script>"));
    let (status, _, _) = server.raw("GET", &preview(image_id), "", b"");
    assert_eq!(status, 400);
    let (status, _, _) = server.raw("GET", &preview("nothing"), "", b"");
    assert_eq!(status, 404);

    for name in ["", "..%2Fx", "a%2Fb"] {
        let (status, _, _) = server.raw(
            "POST",
            &format!("/api/bots/{a_id}/attachments?name={name}"),
            "text/plain",
            b"x",
        );
        assert_eq!(status, 400, "accepted {name:?}");
    }

    let listed = server.get(&format!("/api/bots/{a_id}/attachments")).body;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    assert_eq!(listed[0]["id"], html["id"], "newest first");

    let foreign = server.post(
        &format!("/api/bots/{b_id}/messages"),
        json!({"text": "look", "attachments": [image_id]}),
    );
    assert_eq!(foreign.status, 400);
    let sent = server.post(
        &format!("/api/bots/{a_id}/messages"),
        json!({"text": "see attachment", "attachments": [image_id]}),
    );
    assert_eq!(sent.status, 202);
    assert_eq!(sent.body["attachments"][0]["id"], image_id);
    let path = wait_for("attachment prompt", Duration::from_secs(10), || {
        let prompts = server.prompts(a_id);
        prompts
            .lines()
            .find(|line| line.starts_with("Anhang: Foto ü.png"))
            .map(|line| line.rsplit(": ").next().unwrap().to_string())
    });
    assert!(
        path.ends_with(&format!("attachments/{image_id}.png")),
        "{path}"
    );
    assert_eq!(std::fs::read(&path).unwrap().len(), big.len());

    // In a group, the addressed member gets its own copy and the path in its prompt.
    let group = server.post(
        "/api/groups",
        json!({"name": "Files team", "members": [a_id, b_id]}),
    );
    let g_id = group.body["id"].as_str().unwrap();
    let posted = server.post(
        &format!("/api/groups/{g_id}/messages"),
        json!({"text": "@Other bitte ansehen", "attachments": [image_id]}),
    );
    assert_eq!(posted.status, 202, "{posted:?}");
    let copy = wait_for("group attachment prompt", Duration::from_secs(10), || {
        server
            .prompts(b_id)
            .lines()
            .find(|line| line.starts_with("Anhang: Foto ü.png"))
            .map(|line| line.rsplit(": ").next().unwrap().to_string())
    });
    assert!(copy.contains(b_id), "{copy}");
    assert_eq!(std::fs::read(&copy).unwrap().len(), big.len());
    server.wait_idle(b_id);

    assert_eq!(
        server
            .delete(&format!("/api/attachments/{image_id}"))
            .status,
        200
    );
    assert!(!std::path::Path::new(&path).exists());
    assert_eq!(
        server.get(&format!("/api/attachments/{image_id}")).status,
        404
    );
    // The message keeps its copy of the metadata.
    server.wait_idle(a_id);
    let kept = server
        .messages(a_id)
        .into_iter()
        .find(|m| m["id"] == sent.body["id"])
        .unwrap();
    assert_eq!(kept["attachments"][0]["name"], "Foto ü.png");
}

#[test]
fn usage_records_each_run_and_sums_providers() {
    let server = Server::start_ready(30);
    let bot = server.create_bot("Counter");
    let id = bot["id"].as_str().unwrap();
    server.send_text(id, "hello");
    server.wait_message(id, "fake-response", Duration::from_secs(10));
    server.wait_idle(id);

    let usage = server.get("/api/usage").body;
    let runs: Vec<_> = usage["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["botId"] == id)
        .cloned()
        .collect();
    assert!(runs.len() >= 2, "first run and hello: {usage}");
    // Onboarding runs on the small model, the user's own turn on the Orbi's own (runs: newest first).
    assert_eq!(runs.last().unwrap()["model"], "claude-haiku-5-5");
    assert_ne!(runs[0]["model"], "claude-haiku-5-5");
    assert_eq!(runs[0]["harness"], "claude");
    assert_eq!(runs[0]["status"], "done");
    assert_eq!(runs[0]["inputTokens"], 10);
    assert_eq!(runs[0]["outputTokens"], 2);
    // The program reports the total of the session: each run has only its own part.
    for run in &runs {
        let cost = run["costUsd"].as_f64().unwrap();
        assert!((cost - 0.001).abs() < 1e-9, "{usage}");
    }
    let claude = usage["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["harness"] == "claude")
        .unwrap()
        .clone();
    assert!(claude["runs"].as_i64().unwrap() >= 2);
    assert!(claude["costUsd"].as_f64().unwrap() > 0.0);
    assert!(claude["limit"].is_null());

    // Only the sums, for the menu that shows one number.
    let sums = server.get("/api/usage?runs=false").body;
    assert!(sums.get("runs").is_none(), "{sums}");
    assert_eq!(sums["providers"], usage["providers"]);
    let future = server.get("/api/usage?from=99999999999999").body;
    assert!(future["runs"].as_array().unwrap().is_empty());
}

#[test]
fn setup_holds_first_greetings_and_panel_data_is_served() {
    let mut server = Server::start_fresh();
    let settings = server.get("/api/settings").body;
    assert_eq!(settings["setupDone"], false, "{settings}");
    assert!(settings["pins"].is_null());
    let primary = server.primary();
    let id = primary["id"].as_str().unwrap().to_string();
    // Setup may rename the primary Orbi first; it greets only once setup is finished.
    std::thread::sleep(Duration::from_millis(800));
    assert!(
        server.messages(&id).iter().all(|m| m["role"] != "wake"),
        "greeting must wait for setup"
    );
    let renamed = server.patch(
        &format!("/api/bots/{id}"),
        json!({"name": "Mira", "version": primary["version"]}),
    );
    assert_eq!(renamed.status, 200, "{renamed:?}");
    server.finish_setup();
    server.wait_message(&id, "fake-ready", Duration::from_secs(30));
    assert!(server.prompts(&id).contains("Rolle: Haupt-Orbi."));
    // A second PUT does not wake again; a restart keeps setupDone.
    server.finish_setup();
    server.wait_idle(&id);
    server.restart();
    assert_eq!(server.get("/api/settings").body["setupDone"], true);
    let wakes = server
        .messages(&id)
        .iter()
        .filter(|m| m["role"] == "wake")
        .count();
    assert_eq!(wakes, 1);

    // Panel data: private memory, server time zone and the last message time.
    let memory = server.get(&format!("/api/bots/{id}/memory"));
    assert_eq!(memory.status, 200, "{memory:?}");
    assert!(memory.body["text"].as_str().unwrap().contains("## Regeln"));
    assert_eq!(server.get("/api/bots/nope/memory").status, 404);
    let state = server.get("/api/state").body;
    assert_eq!(state["tz"], "UTC");
    assert!(
        state["bots"][0]["lastMessageAt"].as_i64().is_some(),
        "{state}"
    );
}

#[test]
fn existing_installation_counts_as_set_up() {
    let mut server = Server::start_ready(30);
    // A server from before step 4: settings without `setupDone`.
    server.restart_after(|data| {
        let db = rusqlite::Connection::open(data.join("orbitbot.sqlite")).unwrap();
        db.execute("DELETE FROM meta WHERE key = 'settings'", [])
            .unwrap();
    });
    assert_eq!(server.get("/api/settings").body["setupDone"], true);
}
