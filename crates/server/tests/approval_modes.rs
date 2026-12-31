//! The approval modes (ADR 33) through the real routes: the pre-tool hook, `botctl plugin run`,
//! the app bridge and the creation of Orbis. The reviewer is the fake Claude Code.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn server() -> (Server, String) {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let primary = id(&server.primary());
    (server, primary)
}

fn set_mode(server: &Server, bot: &str, mode: &str) {
    let r = server.patch(&format!("/api/bots/{bot}"), json!({ "approvalMode": mode }));
    assert_eq!(r.status, 200, "{r:?}");
}

/// Runs `lines` as a shell script of the Orbi's turn and returns one "exit|output" per call.
fn script(server: &Server, bot: &str, name: &str, calls: &[String]) {
    let mut text = String::from(
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n",
    );
    for call in calls {
        text.push_str(&format!("r {call}\n"));
    }
    server.write_control(&format!("{name}.sh"), &text);
    server.send_text(bot, &format!("job:relayscript:{name}:reply:ok"));
}

fn lines(server: &Server, bot: &str, name: &str, count: usize) -> Vec<String> {
    wait_for("the calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{bot}.{name}"));
        (out.lines().count() >= count).then(|| out.lines().map(String::from).collect())
    })
}

fn hook(tool: &str, input: Value) -> String {
    let call = json!({ "tool_name": tool, "tool_input": input }).to_string();
    format!("sh -c 'printf %s \"$0\" | botctl check-tool' '{call}'")
}

/// A step the reviewer judges in "Auto": deleting and publishing always get a card there
/// (0.5.15), sending does not.
fn send(to: &str) -> String {
    hook(
        "Bash",
        json!({ "command": format!("# warum: Anna soll Bescheid wissen.\nmail -s hi {to}@example.com") }),
    )
}

fn pending_card(server: &Server, bot: &str) -> i64 {
    wait_for("a card", Duration::from_secs(40), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["botId"] == bot && x["status"] == "pending")
            .and_then(|x| x["id"].as_i64())
    })
}

fn deny(server: &Server, card: i64) {
    let r = server.post(
        &format!("/api/approvals/{card}"),
        json!({"decision": "deny"}),
    );
    assert_eq!(r.status, 200, "{r:?}");
}

#[test]
fn the_hook_asks_the_reviewer_and_stops_one_that_hangs() {
    let (server, a) = server();
    script(&server, &a, "allow", &[send("old-a")]);
    let out = lines(&server, &a, "allow", 1);
    assert!(out[0].starts_with("0|"), "{out:?}");
    let prompt = server.control("review.prompt");
    assert!(prompt.contains("old-a"), "out={out:?} prompt={prompt}");
    server.wait_idle(&a);

    server.write_control("review.answer", "ask");
    script(&server, &a, "asked", &[send("old-b")]);
    deny(&server, pending_card(&server, &a));
    let out = lines(&server, &a, "asked", 1);
    assert!(out[0].starts_with("2|"), "{out:?}");
    server.wait_idle(&a);

    server.write_control("review.hang", "");
    script(&server, &a, "hang", &[send("old-c")]);
    let card = pending_card(&server, &a);
    let pid = server.wait_control("review.pid");
    wait_for(
        "the hanging reviewer to be gone",
        Duration::from_secs(5),
        || {
            let alive = std::process::Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            (!alive.success()).then_some(())
        },
    );
    deny(&server, card);
    lines(&server, &a, "hang", 1);
}

#[test]
fn a_deletion_without_a_reason_passes_when_the_mode_allows_it() {
    let (server, a) = server();
    let call = hook("Bash", json!({ "command": "rm -rf old/stuff" }));
    set_mode(&server, &a, "all");
    script(&server, &a, "why", std::slice::from_ref(&call));
    let out = lines(&server, &a, "why", 1);
    assert!(out[0].starts_with("0|"), "{out:?}");
    server.wait_idle(&a);
    // "Auto" cards every deletion (0.5.15), so the reason for the card is wanted.
    set_mode(&server, &a, "auto");
    script(
        &server,
        &a,
        "why2",
        &[hook("Bash", json!({ "command": "rm -rf other" }))],
    );
    let out = lines(&server, &a, "why2", 1);
    assert!(
        out[0].starts_with("2|") && out[0].contains("warum"),
        "{out:?}"
    );
}

#[test]
fn a_mail_goes_out_by_mode_but_a_reply_to_a_mail_stays_a_draft() {
    let (server, a) = server();
    set_mode(&server, &a, "all");
    let body = "wir sehen uns am Montag";
    let reply =
        json!({"thread_id": "t1", "recipient_email": "x@example.com", "message_body": body});
    let outlook = json!({"message_id": "m1", "comment": body});
    let mail = json!({"recipient_email": "x@example.com", "subject": "Hallo", "body": body});
    let run = |tool: &str, args: &Value| format!("botctl plugin run {tool} --json '{args}'");
    script(
        &server,
        &a,
        "plugins",
        &[
            run("GMAIL_REPLY_TO_THREAD", &reply),
            run("OUTLOOK_REPLY_EMAIL", &outlook),
            run("GMAIL_SEND_EMAIL", &mail),
            hook("mcp__composio__GMAIL_REPLY_TO_THREAD", reply.clone()),
            hook("mcp__composio__OUTLOOK_REPLY_EMAIL", outlook.clone()),
            hook("mcp__composio__GMAIL_SEND_EMAIL", mail.clone()),
        ],
    );
    let out = lines(&server, &a, "plugins", 6);
    for line in &out[0..2] {
        assert!(line.contains("Entwurf"), "{out:?}");
    }
    // Allowed by the mode: it runs, and fails only because no account is connected here.
    assert!(!out[2].contains("Entwurf"), "{out:?}");
    for line in &out[3..5] {
        assert!(
            line.starts_with("2|") && line.contains("Entwurf"),
            "{out:?}"
        );
    }
    assert!(out[5].starts_with("0|"), "{out:?}");
}

#[test]
fn the_app_bridge_follows_the_mode() {
    let (server, a) = server();
    let b = id(&server.create_bot("Bea"));
    server.wait_idle(&b);
    let clear = format!("botctl app DELETE /bots/{b}/messages");
    set_mode(&server, &a, "all");
    script(&server, &a, "clear", std::slice::from_ref(&clear));
    let out = lines(&server, &a, "clear", 1);
    assert!(out[0].starts_with("0|"), "{out:?}");
    server.wait_idle(&a);
    // "Auto" cards a deletion for good, whatever the reviewer would say.
    set_mode(&server, &a, "auto");
    script(
        &server,
        &a,
        "clear2",
        &[format!("botctl app DELETE /bots/{b}/messages?again=1")],
    );
    deny(&server, pending_card(&server, &a));
    let out = lines(&server, &a, "clear2", 1);
    assert!(!out[0].starts_with("0|"), "{out:?}");
}

#[test]
fn botctl_approve_follows_the_mode() {
    let (server, a) = server();
    let call = |what: &str| format!("botctl approve --reason nachricht '{what}'");
    script(&server, &a, "approve", &[call("Alten Bau entfernen")]);
    let out = lines(&server, &a, "approve", 1);
    assert!(
        out[0].starts_with("0|") && out[0].contains("Erlaubt"),
        "{out:?}"
    );
    assert!(server.control("review.prompt").contains("Alten Bau"));
    server.wait_idle(&a);
    set_mode(&server, &a, "all");
    script(&server, &a, "approve2", &[call("Alte Kopie entfernen")]);
    let out = lines(&server, &a, "approve2", 1);
    assert!(
        out[0].starts_with("0|") && out[0].contains("Erlaubt"),
        "{out:?}"
    );
}

/// A message the Orbi would send with a click in the browser: it got a draft that could never go out.
#[test]
fn a_message_sent_in_the_browser_is_a_yes_or_no() {
    let (server, a) = server();
    set_mode(&server, &a, "ask");
    for (name, decision, exit) in [("yes", "allow", "0|"), ("no", "deny", "1|")] {
        let call = format!("botctl approve --reason nachricht 'Bin gleich da an Anna, {name}'");
        script(&server, &a, name, &[call]);
        let card = pending_card(&server, &a);
        let r = server.post(
            &format!("/api/approvals/{card}"),
            json!({ "decision": decision }),
        );
        assert_eq!(r.status, 200, "{r:?}");
        let out = lines(&server, &a, name, 1);
        assert!(out[0].starts_with(exit), "{out:?}");
        server.wait_idle(&a);
    }
    let messages = server.messages(&a);
    assert!(messages.iter().all(|m| m["card"]["kind"] != "draft"));
}

#[test]
fn a_new_orbi_of_an_orbi_is_never_freer_than_its_creator() {
    let (server, a) = server();
    set_mode(&server, &a, "ask");
    script(
        &server,
        &a,
        "make",
        &[
            "botctl orbi add Kind1 Helfen".into(),
            "botctl app POST /bots '{\"name\":\"Kind2\"}'".into(),
        ],
    );
    lines(&server, &a, "make", 2);
    for name in ["Kind1", "Kind2"] {
        let bot = server
            .bots()
            .into_iter()
            .find(|b| b["name"] == name)
            .unwrap();
        assert_eq!(bot["approvalMode"], "ask", "{name}");
    }
}

#[test]
fn a_resumed_session_learns_a_changed_mode() {
    let (server, a) = server();
    server.send_text(&a, "job:reply:eins");
    server.wait_message(&a, "eins", Duration::from_secs(20));
    server.wait_idle(&a);
    set_mode(&server, &a, "ask");
    server.send_text(&a, "job:reply:zwei");
    server.wait_message(&a, "zwei", Duration::from_secs(20));
    let prompts = server.prompts(&a);
    let last = prompts
        .rsplit("\n---\n")
        .find(|p| p.contains("zwei"))
        .unwrap();
    assert!(last.contains("Freigabe-Modus jetzt: Nachfragen"), "{last}");
}

#[test]
fn the_reviewers_model_is_chosen_once_for_several_reviews() {
    let (server, a) = server();
    script(&server, &a, "one", &[send("old-1")]);
    lines(&server, &a, "one", 1);
    server.wait_idle(&a);
    let before = server.control("auth.calls").lines().count();
    script(&server, &a, "two", &[send("old-2")]);
    lines(&server, &a, "two", 1);
    server.wait_idle(&a);
    assert_eq!(server.control("auth.calls").lines().count(), before);
}

/// `botctl orbi remove` is the same deletion as `botctl app DELETE /bots/{id}`: the same card,
/// decided by the mode (ADR 33).
#[test]
fn removing_an_orbi_asks_like_the_app_bridge() {
    let (server, a) = server();
    let b = id(&server.create_bot("Bea"));
    server.wait_idle(&b);
    let remove = |server: &Server| {
        let version = server.bot(&b)["version"].as_i64().unwrap();
        format!("botctl orbi remove {b} --version {version}")
    };
    let exists = |server: &Server| server.bots().iter().any(|bot| bot["id"] == b.as_str());

    set_mode(&server, &a, "ask");
    script(&server, &a, "asked", &[remove(&server)]);
    deny(&server, pending_card(&server, &a));
    let out = lines(&server, &a, "asked", 1);
    assert!(!out[0].starts_with("0|") && exists(&server), "{out:?}");
    server.wait_idle(&a);

    // "Auto": a removal is for good, so the card comes though the reviewer would say yes.
    set_mode(&server, &a, "auto");
    script(&server, &a, "auto", &[remove(&server)]);
    deny(&server, pending_card(&server, &a));
    let out = lines(&server, &a, "auto", 1);
    assert!(!out[0].starts_with("0|") && exists(&server), "{out:?}");
    server.wait_idle(&a);

    set_mode(&server, &a, "all");
    script(&server, &a, "allow", &[remove(&server)]);
    let out = lines(&server, &a, "allow", 1);
    assert!(out[0].starts_with("0|") && !exists(&server), "{out:?}");
}

/// The orders of a deleted Orbi go with it. When the money may still move, a line in the chat of the
/// Orbi that deleted it says so, as the dialog of the app does.
#[test]
fn removing_an_orbi_with_an_open_order_leaves_a_warning() {
    let (server, a) = server();
    set_mode(&server, &a, "all");
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let orbi = |name: &str, shop: Option<&str>| {
        let bot = id(&server.create_bot(name));
        server.wait_idle(&bot);
        if let Some(shop) = shop {
            db.execute(
                "INSERT INTO orders (id, bot_id, idem_key, shop_origin, shop_name, checkout_url,
                 items, items_hash, total_cents, status, created_at)
                 VALUES (?1, ?2, ?1, 'https://shop.example', ?3, 'https://shop.example/c',
                 '[]', 'h', 1200, 'unknown', 1)",
                rusqlite::params![format!("o-{name}"), bot, shop],
            )
            .unwrap();
        }
        bot
    };
    let bea = orbi("Bea", Some("Blumenladen"));
    let cleo = orbi("Cleo", Some("Teeladen"));
    let dora = orbi("Dora", None);
    let remove = |bot: &str| {
        let version = server.bot(bot)["version"].as_i64().unwrap();
        format!("botctl orbi remove {bot} --version {version}")
    };
    let calls = [
        remove(&bea),
        format!("botctl app DELETE /bots/{cleo}"),
        remove(&dora),
    ];
    script(&server, &a, "gone", &calls);
    let out = lines(&server, &a, "gone", 3);
    assert!(out.iter().all(|line| line.starts_with("0|")), "{out:?}");
    let left: Vec<String> = server.bots().iter().map(id).collect();
    for gone in [&bea, &cleo, &dora] {
        assert!(!left.contains(gone), "{left:?}");
    }
    server.wait_idle(&a);

    let warnings: Vec<String> = server
        .messages(&a)
        .iter()
        .filter(|m| m["card"]["title"] == "Bestellung noch offen oder unklar")
        .map(|m| m["card"]["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings[0].contains("Blumenladen") && warnings[0].contains("Bea"),
        "{warnings:?}"
    );
    assert!(
        warnings[1].contains("Teeladen") && warnings[1].contains("Cleo"),
        "{warnings:?}"
    );
}

/// A card nobody answered yet: the command fails, so what hangs on it with `&&` never runs
/// ("Erledigt, ist weg" while the card was still open and the Orbi still there).
#[test]
fn an_open_card_is_no_success() {
    let (server, a) = server();
    let b = id(&server.create_bot("Bea"));
    server.wait_idle(&b);
    set_mode(&server, &a, "ask");
    let version = server.bot(&b)["version"].as_i64().unwrap();
    // The second call meets the open card of the first and returns at once.
    let chain = format!(
        "sh -c 'botctl orbi remove {b} --version {version} > /dev/null 2>&1 & sleep 2; \
         botctl orbi remove {b} --version {version} && echo ERLEDIGT'"
    );
    script(&server, &a, "open", &[chain]);
    let card = pending_card(&server, &a);
    std::thread::sleep(Duration::from_secs(4));
    deny(&server, card);
    let out = lines(&server, &a, "open", 1);
    assert!(out[0].starts_with("1|"), "{out:?}");
    assert!(out[0].contains("Noch nichts passiert"), "{out:?}");
    assert!(
        !out[0].contains("Gelöscht") && !out[0].contains("ERLEDIGT"),
        "{out:?}"
    );
    server.wait_idle(&a);

    script(
        &server,
        &a,
        "send",
        &["sh -c 'botctl send --to anna@example.com Hallo && echo ERLEDIGT'".into()],
    );
    let out = lines(&server, &a, "send", 1);
    assert!(out[0].starts_with("1|Noch nichts gesendet."), "{out:?}");
}
