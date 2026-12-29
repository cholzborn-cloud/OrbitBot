//! Step 6, phase 0: regressions found in real chats (P1 to P10). Each test names the problem it guards.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn id_of(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

/// A group of the primary Orbi and a helper; returns (group id, primary id, helper id).
fn group_of_two(server: &Server) -> (String, String, String) {
    let primary = id_of(&server.primary());
    let helper = id_of(&server.create_bot("Helper"));
    let group = server.post(
        "/api/groups",
        json!({"name": "Team", "members": [primary, helper]}),
    );
    assert_eq!(group.status, 201, "{group:?}");
    (id_of(&group.body), primary, helper)
}

/// The newest turn prompt of `bot` that contains `needle` (the fake harness logs one per turn).
fn wait_prompt(server: &Server, bot: &str, needle: &str) -> String {
    wait_for(
        format!("a prompt of {bot} with {needle:?}"),
        Duration::from_secs(15),
        || {
            let prompts = server.prompts(bot);
            let turns = prompts.split("\n---\n");
            turns
                .filter(|p| p.contains(needle))
                .last()
                .map(String::from)
        },
    )
}

#[test]
fn p1_group_turn_carries_the_mac_line() {
    let server = Server::start_ready(30);
    let (group, primary, _) = group_of_two(&server);
    server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "@Primary hallo"}),
    );
    let turn = wait_prompt(&server, &primary, "Gruppenchat „");
    assert!(
        turn.contains("Der Mac von Test User:"),
        "a group turn must say whether the Mac is connected: {turn}"
    );
}

#[test]
fn p1_stale_socket_is_not_connected() {
    let dir = std::env::temp_dir().join(format!("ob-p1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    let id = id_of(&server.primary());

    // A file left by a dead connection is not a Mac, whatever its name says.
    std::fs::write(dir.join("old.sock"), b"").unwrap();
    server.send_text(&id, "p1-stale");
    let last = wait_prompt(&server, &id, "p1-stale");
    assert!(
        last.contains("Der Mac von Test User: beim Start dieses Turns nicht erreichbar"),
        "{last}"
    );
    assert!(
        !last.contains("OrbitBot auf dem Mac ist geschlossen"),
        "{last}"
    );
    server.wait_idle(&id);

    // A socket somebody answers on is.
    let listener = std::os::unix::net::UnixListener::bind(dir.join("live.sock")).unwrap();
    std::thread::spawn(move || {
        use std::io::Write;
        for mut stream in listener.incoming().flatten() {
            if common::read_http_request(&mut stream).is_some() {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                );
            }
        }
    });
    server.send_text(&id, "p1-live");
    let last = wait_prompt(&server, &id, "p1-live");
    assert!(last.contains("Der Mac von Test User: verbunden"), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p8_language_setting_reaches_core() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    std::fs::write(
        server.root.join("share/prompts/CORE.md"),
        "Schreib auf {{LANGUAGE}}. Harmless integration test prompt.\n",
    )
    .unwrap();
    server.send_text(&id, "p8-first");
    wait_prompt(&server, &id, "p8-first");
    server.wait_idle(&id);
    assert!(
        server
            .control(&format!("{id}.system"))
            .contains("Schreib auf Deutsch.")
    );

    let put = server.request("PUT", "/api/settings", Some(json!({"language": "en"})));
    assert_eq!(put.status, 200, "{put:?}");
    server.send_text(&id, "p8-second");
    wait_prompt(&server, &id, "p8-second");
    server.wait_idle(&id);
    let system = server.control(&format!("{id}.system"));
    assert!(system.contains("Schreib auf Englisch."), "{system}");
    assert!(!system.contains("{{LANGUAGE}}"), "{system}");
}

#[test]
fn p5_group_limit_notice_once() {
    let server = Server::start_ready(30);
    let (group, primary, helper) = group_of_two(&server);
    server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "@Primary @Helper job:limit:30:reply:x"}),
    );
    for bot in [&primary, &helper] {
        wait_for(
            "both members hit the limit",
            Duration::from_secs(15),
            || {
                server
                    .root
                    .join(format!("control/{bot}.limited"))
                    .exists()
                    .then_some(())
            },
        );
    }
    server.wait_idle(&primary);
    server.wait_idle(&helper);
    std::thread::sleep(Duration::from_millis(500));
    let posts = server.get(&format!("/api/groups/{group}/messages")).body;
    let limits = posts
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["text"] == "Das Nutzungslimit ist erreicht.")
        .count();
    assert_eq!(limits, 1, "{posts}");
}

fn bubbles(server: &Server, bot: &str, text: &str) -> usize {
    let bubbles = server.messages(bot);
    let said = |m: &&Value| m["role"] == "bot" && m["text"] == text;
    bubbles.iter().filter(said).count()
}

#[test]
fn p6_second_limit_never_quotes_an_event() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    server.send_text(&id, "job:limitn:2:2:say:fertig bitte");
    wait_for("the order to end", Duration::from_secs(60), || {
        (bubbles(&server, &id, "fertig") == 1).then_some(())
    });
    let prompts = server.prompts(&id);
    let turns: Vec<&str> = prompts
        .split("\n---\n")
        .filter(|p| p.contains("limitn"))
        .collect();
    assert_eq!(turns.len(), 3, "{prompts}");
    let third = turns[2];
    assert!(
        third.contains("„job:limitn:2:2:say:fertig bitte“"),
        "{third}"
    );
    for turn in &turns[1..] {
        // Both continuations carry the user's order, never an earlier continuation.
        assert!(turn.contains("„job:limitn:2:2:say:fertig bitte“"), "{turn}");
        assert!(!turn.contains("Auftrag: \n"), "{turn}");
        assert!(!turn.contains("Ursprünglicher Auftrag"), "{turn}");
        assert!(!turn.contains("Auftrag: [event]"), "{turn}");
        assert!(!turn.contains("„[event]"), "{turn}");
    }
}

#[test]
fn p6_words_during_limit_are_one_turn() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    server.send_text(&id, "job:limit:3:say:fertig bitte");
    // Until the server holds the order: a word sent while the run still ends would cut it off.
    wait_for("the limit", Duration::from_secs(15), || {
        let limited = server.root.join(format!("control/{id}.limited")).exists();
        (limited && server.bot(&id)["waiting"] == true).then_some(())
    });
    server.send_text(&id, "erste Worte");
    server.send_text(&id, "zweite Worte");
    wait_for("the order to end", Duration::from_secs(40), || {
        (bubbles(&server, &id, "fertig") >= 1).then_some(())
    });
    server.wait_idle(&id);
    assert_eq!(bubbles(&server, &id, "fertig"), 1);
    let prompts = server.prompts(&id);
    let with_words: Vec<&str> = prompts
        .split("\n---\n")
        .filter(|p| p.contains("erste Worte"))
        .collect();
    assert_eq!(with_words.len(), 1, "{prompts}");
    assert!(with_words[0].contains("zweite Worte"), "{prompts}");
    // Both are answered: nothing waits for a turn of its own.
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let open: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE role = 'user' AND text LIKE '%Worte' AND status != 'done'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open, 0);
}

/// How often a bot of the fake harness was limited (`limitn`).
fn limits_seen(server: &Server, bot: &str) -> u32 {
    server
        .control(&format!("{bot}.limitn"))
        .trim()
        .parse()
        .unwrap_or(0)
}

fn limit_lines(posts: &Value, text: &str) -> usize {
    let posts = posts.as_array().unwrap();
    posts.iter().filter(|m| m["text"] == text).count()
}

#[test]
fn p6_words_in_both_waits_are_one_turn() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    server.send_text(&id, "job:limitn:2:3:say:fertig bitte");
    // Until the server holds the order: a word sent while the run still ends would cut it off.
    wait_for("the first limit", Duration::from_secs(15), || {
        (limits_seen(&server, &id) == 1 && server.bot(&id)["waiting"] == true).then_some(())
    });
    server.send_text(&id, "worteA");
    // Until the server holds the order: a word sent while the run still ends would cut it off.
    wait_for("the second limit", Duration::from_secs(15), || {
        (limits_seen(&server, &id) == 2 && server.bot(&id)["waiting"] == true).then_some(())
    });
    server.send_text(&id, "worteB");
    wait_for("the order to end", Duration::from_secs(40), || {
        (bubbles(&server, &id, "fertig") >= 1).then_some(())
    });
    server.wait_idle(&id);
    assert_eq!(bubbles(&server, &id, "fertig"), 1);
    let prompts = server.prompts(&id);
    let answering: Vec<&str> = prompts
        .split("\n---\n")
        .filter(|p| p.contains("worteB"))
        .collect();
    assert_eq!(answering.len(), 1, "one turn answers all words: {prompts}");
    let (a, b) = (answering[0].find("worteA"), answering[0].find("worteB"));
    assert!(a.is_some() && a < b, "{}", answering[0]);
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let open: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE role = 'user' AND text LIKE 'worte%' AND status != 'done'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open, 0);
}

#[test]
fn p6_a_second_limit_says_its_new_time() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    server.send_text(&id, "job:limitn:2:2:say:fertig bitte");
    wait_for("the order to end", Duration::from_secs(60), || {
        (bubbles(&server, &id, "fertig") == 1).then_some(())
    });
    let said = server.messages(&id);
    let lines = said
        .iter()
        .filter(|m| m["role"] == "bot")
        .filter(|m| {
            m["card"]["title"] == "Limit erreicht"
                && m["card"]["text"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("Geht um "))
        })
        .count();
    assert_eq!(lines, 2, "{said:?}");
}

#[test]
fn p6_english_limit_notices() {
    let server = Server::start_ready(30);
    let put = server.request("PUT", "/api/settings", Some(json!({"language": "en"})));
    assert_eq!(put.status, 200, "{put:?}");
    let id = id_of(&server.primary());
    server.send_text(&id, "job:limit:2:say:fertig bitte");
    wait_for("the order to end", Duration::from_secs(40), || {
        (bubbles(&server, &id, "fertig") == 1).then_some(())
    });
    let said = server.messages(&id);
    let english = said.iter().any(|m| {
        m["card"]["title"] == "Limit reached"
            && m["card"]["text"]
                .as_str()
                .is_some_and(|t| t.starts_with("Continues at "))
    });
    assert!(english, "{said:?}");
    let (group, primary, helper) = group_of_two(&server);
    server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "@Primary @Helper job:limitn:1:30:reply:x"}),
    );
    wait_for("the group notice", Duration::from_secs(15), || {
        let posts = server.get(&format!("/api/groups/{group}/messages")).body;
        (limit_lines(&posts, "The usage limit has been reached.") == 1).then_some(())
    });
    server.wait_idle(&primary);
    server.wait_idle(&helper);
}

#[test]
fn p5_group_limit_line_per_question() {
    let server = Server::start_ready(30);
    let (group, primary, helper) = group_of_two(&server);
    let ask = |extra: &str| {
        server.post(
            &format!("/api/groups/{group}/messages"),
            json!({"text": format!("@Primary @Helper job:limitn:2:30:reply:x {extra}")}),
        );
    };
    ask("eins");
    for bot in [&primary, &helper] {
        wait_for("the first limit", Duration::from_secs(15), || {
            (limits_seen(&server, bot) == 1).then_some(())
        });
    }
    server.wait_idle(&primary);
    server.wait_idle(&helper);
    ask("zwei");
    for bot in [&primary, &helper] {
        wait_for("the second limit", Duration::from_secs(15), || {
            (limits_seen(&server, bot) == 2).then_some(())
        });
    }
    server.wait_idle(&primary);
    server.wait_idle(&helper);
    std::thread::sleep(Duration::from_millis(500));
    let posts = server.get(&format!("/api/groups/{group}/messages")).body;
    assert_eq!(
        limit_lines(&posts, "Das Nutzungslimit ist erreicht."),
        2,
        "{posts}"
    );
}

#[test]
fn p5_group_routine_that_hits_the_limit_is_an_error() {
    let server = Server::start_ready(30);
    let (group, primary, helper) = group_of_two(&server);
    let routines = format!("/api/bots/{primary}/routines");
    let made = server.post(
        &routines,
        json!({"name": "Runde", "cron": "0 0 1 1 *", "instruction": "Besprecht job:limit:30:reply:x", "groupId": group}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let rid = made.body["id"].as_str().unwrap().to_string();
    let run = server.post(&format!("/api/routines/{rid}/run"), json!({}));
    assert!(run.status < 300, "{run:?}");
    let status = wait_for("the routine run to end", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{rid}/runs")).body;
        let status = runs[0]["status"].as_str()?.to_string();
        (status != "queued" && status != "running").then_some(status)
    });
    assert_eq!(status, "error");
    server.wait_idle(&primary);
    server.wait_idle(&helper);
}

#[test]
fn p9_model_change_reaches_next_turn() {
    let server = Server::start_ready(30);
    let id = id_of(&server.primary());
    server.send_text(&id, "p9-before");
    let before = wait_prompt(&server, &id, "p9-before");
    assert!(
        before.contains("Programm und Modell jetzt: Claude Code, claude-opus-5-6[1m]."),
        "{before}"
    );
    server.wait_idle(&id);
    let version = server.bot(&id)["version"].clone();
    let patch = server.patch(
        &format!("/api/bots/{id}"),
        json!({"version": version, "model": "harmless-model"}),
    );
    assert_eq!(patch.status, 200, "{patch:?}");
    server.send_text(&id, "p9-after");
    let after = wait_prompt(&server, &id, "p9-after");
    assert!(
        after.contains("Programm und Modell jetzt: Claude Code, harmless-model."),
        "{after}"
    );
}
