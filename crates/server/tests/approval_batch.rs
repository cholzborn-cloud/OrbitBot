//! The batch approval card (ADR 34) through the real routes: `botctl approve --all`, the click,
//! the pre-tool hook and the other routes that use an item. One test per row of the abuse table.
//! The fake harness runs the Orbi's calls as one shell script, which is one turn.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const LONG: Duration = Duration::from_secs(40);

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

/// A server whose first Orbi asks before everything that can be asked about.
fn server(mode: &str) -> (Server, String) {
    let server = Server::start_ready(30);
    server.write_control("claude.signedin", "");
    let primary = id(&server.primary());
    set_mode(&server, &primary, mode);
    (server, primary)
}

fn set_mode(server: &Server, bot: &str, mode: &str) {
    let r = server.patch(&format!("/api/bots/{bot}"), json!({ "approvalMode": mode }));
    assert_eq!(r.status, 200, "{r:?}");
}

/// The script of one turn: each call prints one "exit|output" line.
fn start(server: &Server, bot: &str, name: &str, calls: &[String]) {
    write_script(server, name, calls);
    server.send_text(bot, &format!("job:relayscript:{name}:silent"));
}

fn write_script(server: &Server, name: &str, calls: &[String]) {
    let mut text = String::from(
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n",
    );
    for call in calls {
        // A background approval has no result line. Running it inside the shell function
        // keeps a copy of the output pipe open in dash until the decision arrives.
        if !call.ends_with(" &") {
            text.push_str("r ");
        }
        text.push_str(call);
        text.push('\n');
    }
    server.write_control(&format!("{name}.sh"), &text);
}

fn output(server: &Server, bot: &str, name: &str) -> Vec<String> {
    server
        .control(&format!("{bot}.{name}"))
        .lines()
        .map(String::from)
        .collect()
}

/// The pre-tool hook for a shell command, as Claude Code calls it.
fn hook_in(command: &str, cwd: &str) -> String {
    let call = json!({
        "tool_name": "Bash",
        "tool_input": { "command": format!("# warum: Der alte Ordner ist doppelt.\n{command}") },
        "cwd": cwd,
    });
    format!("sh -c 'printf %s \"$0\" | botctl check-tool' '{call}'")
}

fn hook(command: &str) -> String {
    hook_in(command, "/w")
}

fn shell(command: &str) -> Value {
    json!({ "shell": command, "cwd": "/w", "why": "Der alte Ordner ist doppelt." })
}

fn approve(items: Vec<Value>, questions: Vec<Value>) -> String {
    let request = json!({ "items": items, "questions": questions });
    format!("botctl approve --all '{request}'")
}

/// Waits for a file the test writes: the script goes on only then.
fn wait_step(server: &Server, name: &str) -> String {
    let path = server.control.join(name);
    format!(
        "sh -c 'while [ ! -f \"$0\" ]; do sleep 0.1; done' '{}'",
        path.display()
    )
}

fn pending(server: &Server, bot: &str) -> Vec<Value> {
    server
        .get("/api/approvals")
        .body
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["botId"] == bot && a["status"] == "pending")
        .cloned()
        .collect()
}

fn batch(server: &Server, bot: &str) -> i64 {
    wait_for("the batch card", LONG, || {
        pending(server, bot)
            .iter()
            // Only once its card is in the chat can it be clicked.
            .find(|a| a["kind"] == "batch" && a["messageId"].is_i64())
            .and_then(|a| a["id"].as_i64())
    })
}

/// The chat card of a batch approval.
fn card(server: &Server, bot: &str, approval: i64) -> Value {
    wait_for("the card message", LONG, || {
        server
            .messages(bot)
            .iter()
            .find(|m| m["card"]["approvalId"] == approval)
            .map(|m| m["card"].clone())
    })
}

fn decide(server: &Server, approval: i64, body: Value) -> common::Response {
    server.post(&format!("/api/approvals/{approval}"), body)
}

fn allow(server: &Server, approval: i64, items: &[i64]) {
    let r = decide(
        server,
        approval,
        json!({ "decision": "allow", "items": items }),
    );
    assert_eq!(r.status, 200, "{r:?}");
}

/// Waits for `count` lines of the script and denies every single card that comes up meanwhile.
/// Returns the lines and the number of single cards.
fn finish(server: &Server, bot: &str, name: &str, count: usize) -> (Vec<String>, usize) {
    let mut cards = 0;
    let lines = wait_for(format!("the calls of {name}"), LONG, || {
        for a in pending(server, bot) {
            if a["kind"] != "batch" {
                let r = decide(
                    server,
                    a["id"].as_i64().unwrap(),
                    json!({"decision": "deny"}),
                );
                cards += usize::from(r.status == 200);
            }
        }
        let out = output(server, bot, name);
        (out.len() >= count).then_some(out)
    });
    (lines, cards)
}

fn exits(lines: &[String]) -> Vec<&str> {
    lines.iter().map(|l| &l[..1]).collect()
}

/// A step the reviewer judges in "Auto" (a deletion always gets its card there).
fn send(to: &str) -> Value {
    json!({"approve": {"reason": "nachricht", "text": format!("Anna eine Nachricht {to} schicken")}})
}

#[test]
fn an_item_covers_exactly_its_own_action_once() {
    let (server, a) = server("ask");
    start(
        &server,
        &a,
        "one",
        &[
            approve(
                vec![shell("rm -rf old/a"), shell("rm -rf old/b")],
                vec![json!({"title": "Welcher Titel?", "options": ["Alt", "Neu"]})],
            ),
            // Something appended, another folder: not what was ticked.
            hook("rm -rf old/a; rm -rf old/c"),
            hook_in("rm -rf old/a", "/other"),
            // Exactly the item: once, and never a second time.
            hook("rm -rf old/a"),
            hook("rm -rf old/a"),
            // Taken off the list: no card at all.
            hook("rm -rf old/b"),
            // The allowed item opens nothing else of its reason, and the denied one is not to be
            // had in another spelling.
            hook("rm -rf old/z"),
            hook("find old/b -delete"),
        ],
    );
    let approval = batch(&server, &a);
    let shown = card(&server, &a, approval);
    // The card text is the server's, from the command itself.
    assert!(
        shown["items"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("rm -rf old/a"),
        "{shown}"
    );
    assert_eq!(shown["items"].as_array().unwrap().len(), 2);
    assert_eq!(shown["questions"][0]["question"], "Welcher Titel?");
    // An old "allow" without items, and "always", decide nothing.
    let r = decide(&server, approval, json!({"decision": "allow"}));
    assert_eq!(
        (r.status, &r.body["code"]),
        (400, &json!("batch_items_required"))
    );
    assert_eq!(
        decide(&server, approval, json!({"decision": "always"})).status,
        400
    );
    let r = decide(
        &server,
        approval,
        json!({"decision": "allow", "items": [7]}),
    );
    assert_eq!(
        (r.status, &r.body["code"]),
        (400, &json!("batch_item_unknown"))
    );
    let body =
        json!({"decision": "allow", "items": [1], "answers": [{"question": 0, "option": 1}]});
    assert_eq!(decide(&server, approval, body.clone()).status, 200);
    // The second window.
    assert_eq!(decide(&server, approval, body).status, 409);

    let (out, cards) = finish(&server, &a, "one", 8);
    assert_eq!(
        exits(&out),
        ["1", "2", "2", "0", "2", "2", "2", "2"],
        "{out:?}"
    );
    assert!(
        out[0].contains("1. Erlaubt:")
            && out[0].contains("2. Abgelehnt:")
            && out[0].contains("→ Neu"),
        "{out:?}"
    );
    // The denied item made no card. Neither did the second `rm -rf old/a`: the same card was
    // turned down earlier in this turn (from the other folder), so it is refused without asking
    // again. Every other refused call made one.
    assert_eq!(cards, 4, "{out:?}");
    let done = card(&server, &a, approval);
    assert_eq!(done["items"][0]["status"], "used");
    assert_eq!(done["items"][1]["status"], "denied");
    assert_eq!(done["questions"][0]["picked"], 1);
    // The answer is not a message of the user.
    assert!(server.messages(&a).iter().all(|m| {
        !m["text"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Meine Antworten")
    }));
}

#[test]
fn what_cannot_be_shown_or_bound_exactly_gets_no_card() {
    let (server, a) = server("ask");
    let one = |item: Value| approve(vec![item], Vec::new());
    start(
        &server,
        &a,
        "bad",
        &[
            one(json!({"approve": {"reason": "geld", "text": "Kaufen"}})),
            one(shell("rm -rf \"$HOME/old\"")),
            one(shell("rm -rf old/*")),
            one(shell("rm -rf `cat list`")),
            one(json!({"approve": {"reason": "loeschen", "text": "Alles gut\u{202e}txt.exe"}})),
            one(json!({"shell": "rm -rf old/a", "cwd": "/w"})),
            approve(
                vec![shell("rm -rf old/a"), shell("rm -rf old/a")],
                Vec::new(),
            ),
            // Nothing to ask: no card.
            one(json!({"shell": "ls", "cwd": "/w"})),
        ],
    );
    let (out, cards) = finish(&server, &a, "bad", 8);
    assert_eq!(cards, 0);
    assert_eq!(
        exits(&out),
        ["1", "1", "1", "1", "1", "1", "1", "0"],
        "{out:?}"
    );
    for (line, word) in out.iter().zip([
        "Money",
        "exact",
        "exact",
        "exact",
        "invisible",
        "why",
        "twice",
    ]) {
        assert!(line.contains(word), "{word}: {out:?}");
    }
    // A mistake of the whole list names no item.
    assert!(!out[6].contains("Punkt"), "{out:?}");
    assert!(out[7].contains("Braucht keine Freigabe: ls"), "{out:?}");
    assert!(pending(&server, &a).is_empty());
}

/// An item that needs no approval keeps its number: the Orbi looks for the mistake in its own list.
#[test]
fn an_error_names_the_item_by_its_place_in_the_list() {
    let (server, a) = server("ask");
    let free = || json!({"shell": "ls", "cwd": "/w"});
    let calls = [
        json!({"shell": "rm -rf old/a", "cwd": "/w"}),
        shell("rm -rf old/*"),
    ]
    .map(|wrong| approve(vec![free(), wrong], Vec::new()));
    start(&server, &a, "place", &calls);
    let (out, cards) = finish(&server, &a, "place", 2);
    assert_eq!((cards, exits(&out)), (0, vec!["1", "1"]), "{out:?}");
    assert!(out[0].contains("Punkt 2 löscht etwas"), "{out:?}");
    assert!(
        out[1].contains("Punkt 2:") && out[1].contains("exact"),
        "{out:?}"
    );
}

#[test]
fn a_relayed_turn_gets_no_batch_card() {
    let (server, a) = server("ask");
    let bea = id(&server.create_bot("Bea"));
    server.wait_idle(&bea);
    set_mode(&server, &bea, "ask");
    write_script(
        &server,
        "peer",
        &[approve(vec![shell("rm -rf old/a")], Vec::new())],
    );
    start(
        &server,
        &a,
        "ask",
        &["botctl ask Bea job:relayscript:peer:reply:fertig".into()],
    );
    let (out, cards) = finish(&server, &bea, "peer", 1);
    assert_eq!(cards, 0);
    assert!(
        out[0].starts_with("1|") && out[0].contains("Sammelkarte"),
        "{out:?}"
    );
    assert!(pending(&server, &bea).is_empty());
}

/// What the server itself holds of the first action: this decides, the card only shows.
fn item_status(server: &Server, approval: i64) -> String {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row(
        "SELECT status FROM approval_items WHERE approval_id = ?1 ORDER BY rowid LIMIT 1",
        [approval],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn a_new_message_stop_and_clearing_leave_nothing_usable() {
    let (server, a) = server("ask");
    // A new message closes the open card.
    start(
        &server,
        &a,
        "open",
        &[approve(vec![shell("rm -rf old/a")], Vec::new())],
    );
    let first = batch(&server, &a);
    // (The running turn may be steered away with it, so only the card is looked at.)
    server.send_text(&a, "job:reply:neu");
    wait_for("the card to close", LONG, || {
        (card(&server, &a, first)["status"] == "closed").then_some(())
    });
    assert_eq!(card(&server, &a, first)["items"][0]["status"], "ended");
    assert_eq!(
        decide(&server, first, json!({"decision": "allow", "items": [1]})).status,
        409
    );
    // The fake harness runs the cut script again with the new message; end that turn.
    let r = server.post(&format!("/api/bots/{a}/stop"), json!({}));
    assert_eq!(r.status, 200, "{r:?}");
    server.wait_idle(&a);

    // An allowed item ends with the next message of the user.
    start(
        &server,
        &a,
        "used",
        &[approve(vec![shell("rm -rf old/a")], Vec::new())],
    );
    let second = batch(&server, &a);
    allow(&server, second, &[1]);
    finish(&server, &a, "used", 1);
    server.wait_idle(&a);
    start(&server, &a, "later", &[hook("rm -rf old/a")]);
    let (out, cards) = finish(&server, &a, "later", 1);
    assert_eq!((exits(&out), cards), (vec!["2"], 1), "{out:?}");
    // The yes is gone; the card in the chat keeps saying what was decided.
    assert_eq!(item_status(&server, second), "ended");
    assert_eq!(card(&server, &a, second)["items"][0]["status"], "allowed");
    server.wait_idle(&a);

    // Stop ends what is allowed, while the turn still runs.
    start(
        &server,
        &a,
        "stopped",
        &[
            approve(vec![shell("rm -rf old/s")], Vec::new()),
            wait_step(&server, "never"),
        ],
    );
    let third = batch(&server, &a);
    allow(&server, third, &[1]);
    assert_eq!(card(&server, &a, third)["items"][0]["status"], "allowed");
    let r = server.post(&format!("/api/bots/{a}/stop"), json!({}));
    assert_eq!(r.status, 200, "{r:?}");
    wait_for("the item to end", LONG, || {
        (item_status(&server, third) == "ended").then_some(())
    });
    server.write_control("never", "");
    server.wait_idle(&a);

    // "Chat leeren" takes the decided card, its items, the work log and the session with it.
    start(
        &server,
        &a,
        "cleared",
        &[approve(vec![shell("rm -rf old/c")], Vec::new())],
    );
    let fourth = batch(&server, &a);
    allow(&server, fourth, &[1]);
    finish(&server, &a, "cleared", 1);
    assert_eq!(item_status(&server, fourth), "allowed");
    server.wait_idle(&a);
    let r = server.delete(&format!("/api/bots/{a}/messages"));
    assert_eq!(r.status, 200, "{r:?}");
    // Right away: the next message would end the item on its own.
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    for table in ["approvals", "approval_items", "worklog"] {
        assert_eq!(
            count(&format!("SELECT count(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    assert_eq!(
        count("SELECT count(*) FROM chat_sessions WHERE cleared = 0"),
        0
    );
    // The stand-in shares this computer's home, so the files are not touched and the session waits.
    assert!(count("SELECT count(*) FROM chat_sessions WHERE chat = 'direct'") > 0);
    drop(db);
    start(&server, &a, "after", &[hook("rm -rf old/c")]);
    let (out, cards) = finish(&server, &a, "after", 1);
    assert_eq!((exits(&out), cards), (vec!["2"], 1), "{out:?}");
}

#[test]
fn a_rule_made_after_the_click_and_an_answer_never_waive() {
    let (server, a) = server("ask");
    start(
        &server,
        &a,
        "rule",
        &[
            approve(
                vec![shell("rm -rf old/a")],
                vec![json!({"title": "Darf ich old/q löschen?"})],
            ),
            wait_step(&server, "go"),
            hook("rm -rf old/a"),
            hook("rm -rf old/q"),
        ],
    );
    let approval = batch(&server, &a);
    let body =
        json!({"decision": "allow", "items": [1], "answers": [{"question": 0, "confirm": true}]});
    assert_eq!(decide(&server, approval, body).status, 200);
    let r = server.post(
        "/api/approval-rules",
        json!({"reason": "loeschen", "mode": "ask"}),
    );
    assert!(r.status < 300, "{r:?}");
    server.write_control("go", "");
    let (out, cards) = finish(&server, &a, "rule", 4);
    // The newer rule wants its own card, and a "yes" to a question deletes nothing.
    assert_eq!(
        (exits(&out), cards),
        (vec!["0", "0", "2", "2"], 2),
        "{out:?}"
    );
}

#[test]
fn all_shows_no_card_and_a_refused_reason_stays_refused_in_it() {
    let (server, a) = server("all");
    start(
        &server,
        &a,
        "waived",
        &[
            approve(vec![shell("rm -rf old/a")], Vec::new()),
            hook("rm -rf old/a"),
        ],
    );
    let (out, cards) = finish(&server, &a, "waived", 2);
    assert_eq!((exits(&out), cards), (vec!["0", "0"], 0), "{out:?}");
    assert!(out[0].contains("ohne Karte"), "{out:?}");
    server.wait_idle(&a);

    set_mode(&server, &a, "ask");
    start(
        &server,
        &a,
        "no",
        &[
            approve(vec![shell("rm -rf old/n")], Vec::new()),
            wait_step(&server, "mode"),
            hook("rm -rf old/other"),
        ],
    );
    let approval = batch(&server, &a);
    let r = decide(&server, approval, json!({"decision": "deny"}));
    assert_eq!(r.status, 200, "{r:?}");
    set_mode(&server, &a, "all");
    server.write_control("mode", "");
    let (out, cards) = finish(&server, &a, "no", 3);
    assert_eq!((exits(&out), cards), (vec!["1", "0", "2"], 1), "{out:?}");
}

#[test]
fn the_reviewer_lets_items_through_in_auto_and_the_rest_is_on_the_card() {
    let (server, a) = server("auto");
    start(
        &server,
        &a,
        "auto",
        &[approve(vec![send("a"), send("b")], Vec::new())],
    );
    let (out, _) = finish(&server, &a, "auto", 1);
    assert!(
        out[0].starts_with("0|") && out[0].contains("ohne Karte"),
        "{out:?}"
    );
    assert!(pending(&server, &a).is_empty());
    server.wait_idle(&a);
    server.write_control("review.answer", "ask");
    start(
        &server,
        &a,
        "asked",
        &[approve(vec![send("c")], Vec::new())],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[1]);
    let (out, _) = finish(&server, &a, "asked", 1);
    assert!(out[0].starts_with("0|"), "{out:?}");
}

#[test]
fn the_other_routes_use_their_item_once() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let approve_call = "botctl approve --reason veroeffentlichen 'Version 2 veröffentlichen'";
    let plugin = "botctl plugin run GMAIL_DELETE_MESSAGE --json '{\"message_id\":\"m1\"}'";
    start(
        &server,
        &a,
        "routes",
        &[
            approve(
                vec![
                    json!({"approve": {"reason": "veroeffentlichen", "text": "Version 2 veröffentlichen"}}),
                    json!({"plugin": "GMAIL_DELETE_MESSAGE", "arguments": {"message_id": "m1"},
                        "why": "Die Mail ist eine Werbung."}),
                ],
                Vec::new(),
            ),
            approve_call.into(),
            approve_call.into(),
            plugin.into(),
            plugin.into(),
        ],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[1, 2]);
    let (out, cards) = finish(&server, &a, "routes", 5);
    assert_eq!(cards, 2, "{out:?}");
    // The item that is only words says what it covers; the plugin item needs no such word.
    assert!(out[0].contains("Punkt 1 ist nur freier Text"), "{out:?}");
    assert!(
        out[1].starts_with("0|") && out[1].contains("Erlaubt"),
        "{out:?}"
    );
    assert!(
        out[2].starts_with("1|") && out[2].contains("Abgelehnt"),
        "{out:?}"
    );
    // The item runs the plugin (which fails only for want of an account); then it is used up.
    assert!(!out[3].contains("Abgelehnt"), "{out:?}");
    assert!(out[4].contains("Abgelehnt"), "{out:?}");
}

/// A decision nobody waits for comes as an `[event]`, and only its turn may use the item. The
/// item's text is what that turn does here.
#[test]
fn a_late_decision_wakes_the_orbi_and_its_turn_may_use_the_item() {
    let (server, a) = server("ask");
    write_script(&server, "late", &[hook("rm -rf old/late")]);
    // The botctl call is cut off before the user answers.
    let request = json!({"items": [shell("rm -rf old/late"),
        {"approve": {"reason": "veroeffentlichen", "text": "job:relayscript:late:silent"}}]});
    let text = format!(
        "botctl approve --all '{request}' > /dev/null 2>&1 & p=$!; while [ ! -f \"$control/cut\" ]; do sleep 0.1; done; kill $p\n"
    );
    server.write_control("cut.sh", &text);
    server.send_text(&a, "job:relayscript:cut:silent");
    let approval = batch(&server, &a);
    card(&server, &a, approval);
    server.write_control("cut", "");
    server.wait_idle(&a);
    allow(&server, approval, &[1, 2]);
    let (out, cards) = finish(&server, &a, "late", 1);
    assert_eq!((exits(&out), cards), (vec!["0"], 0), "{out:?}");
    let event = server
        .messages(&a)
        .into_iter()
        .find(|m| m["role"] == "event")
        .unwrap();
    assert!(
        event["text"]
            .as_str()
            .unwrap()
            .starts_with(&format!("Freigabe {approval} (")),
        "{event}"
    );
}

#[test]
fn a_yes_to_a_question_allows_no_action() {
    let (server, a) = server("ask");
    start(
        &server,
        &a,
        "yes",
        &[
            approve(
                vec![shell("rm -rf old/a")],
                vec![json!({"title": "Darf ich old/q löschen?"})],
            ),
            hook("rm -rf old/q"),
        ],
    );
    let approval = batch(&server, &a);
    let body =
        json!({"decision": "allow", "items": [1], "answers": [{"question": 0, "confirm": true}]});
    assert_eq!(decide(&server, approval, body).status, 200);
    let (out, cards) = finish(&server, &a, "yes", 2);
    assert_eq!((exits(&out), cards), (vec!["0", "2"], 1), "{out:?}");
}

/// A stand-in for the Mac app's bridge: every request succeeds. While the file `drop` exists it
/// goes away right after its next answer, so the call after it finds no Mac.
fn bridge(dir: &std::path::Path) {
    use std::io::Write;
    let socket = dir.join("mac-1.sock");
    let drop = dir.join("drop");
    let _ = std::fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            if common::read_http_request(&mut stream).is_none() {
                continue;
            }
            let answer = br#"{"exitCode":0,"stdout":"ok\n","stderr":""}"#;
            let head = format!(
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                answer.len()
            );
            let gone = drop.exists();
            if gone {
                let _ = std::fs::remove_file(&socket);
                let _ = std::fs::remove_file(&drop);
            }
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(answer);
            if gone {
                break;
            }
        }
    });
}

fn mac_server(name: &str) -> (Server, String, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ob-batch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let server = Server::start_ready_with(30, &[("MAC_SOCKET_DIR", dir.to_str().unwrap())]);
    server.write_control("claude.signedin", "");
    let primary = id(&server.primary());
    set_mode(&server, &primary, "ask");
    bridge(&dir);
    (server, primary, dir)
}

const COPY: &str = "cp neu.txt alt.txt";
const PUSH: &str = "echo x > f.txt; botctl mac push f.txt '~/Liste.txt' --overwrite --why 'Die neue Liste ersetzt die alte.'";

#[test]
fn a_mac_command_and_a_pushed_file_use_their_item() {
    let (server, a, _dir) = mac_server("use");
    let why = "Die alte Datei wird ersetzt.";
    let run = format!("botctl mac run '{COPY}' --why '{why}'");
    start(
        &server,
        &a,
        "mac",
        &[
            approve(
                vec![
                    json!({"mac": COPY, "why": why}),
                    json!({"push": "~/Liste.txt", "why": why}),
                ],
                Vec::new(),
            ),
            run.clone(),
            PUSH.to_owned(),
            run,
        ],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[1, 2]);
    let (out, cards) = finish(&server, &a, "mac", 4);
    // Both without a card of their own; the item is used up, so the second run asks.
    assert_eq!(cards, 1, "{out:?}");
    let shown = card(&server, &a, approval);
    assert_eq!(shown["items"][0]["status"], "used", "{out:?}");
    assert_eq!(shown["items"][1]["status"], "used", "{out:?}");
}

#[test]
fn an_item_that_found_no_mac_stays_usable() {
    let (server, a, dir) = mac_server("back");
    let why = "Die alte Datei wird ersetzt.";
    let run = format!("botctl mac run '{COPY}' --why '{why}'");
    start(
        &server,
        &a,
        "back",
        &[
            approve(vec![json!({"mac": COPY, "why": why})], Vec::new()),
            wait_step(&server, "go"),
            run.clone(),
            wait_step(&server, "again"),
            run,
        ],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[1]);
    std::fs::write(dir.join("drop"), "").unwrap();
    server.write_control("go", "");
    wait_for("the first try", LONG, || {
        (!dir.join("drop").exists()).then_some(())
    });
    // The call that lost the Mac is answered at once; then the Mac comes back.
    std::thread::sleep(Duration::from_secs(2));
    bridge(&dir);
    server.write_control("again", "");
    let (out, cards) = finish(&server, &a, "back", 5);
    assert_eq!(cards, 0, "{out:?}");
    assert!(out[2].contains("not connected"), "{out:?}");
    assert_eq!(out[4], "0|ok", "{out:?}");
    assert_eq!(card(&server, &a, approval)["items"][0]["status"], "used");
}

#[test]
fn a_group_message_ends_the_card_of_the_addressed_orbi() {
    let (server, a) = server("ask");
    let made = server.post("/api/bots", json!({"name": "Zwei", "harness": "claude"}));
    let b = id(&made.body);
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, b]}));
    assert_eq!(group.status, 201, "{group:?}");
    let group = id(&group.body);
    start(
        &server,
        &a,
        "group",
        &[approve(vec![shell("rm -rf old/a")], Vec::new())],
    );
    let approval = batch(&server, &a);
    let r = server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "Halt, erst was anderes"}),
    );
    assert_eq!(r.status, 202, "{r:?}");
    wait_for("the card to close", Duration::from_secs(10), || {
        (card(&server, &a, approval)["items"][0]["status"] == "ended").then_some(())
    });
    let body = json!({"decision": "allow", "items": [1]});
    assert_eq!(decide(&server, approval, body).status, 409);
}

/// A small Composio: one Gmail account, and every tool belongs to its toolkit.
fn composio() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let account = json!({"id": "ca_1", "alias": "Privat", "status": "ACTIVE",
                         "toolkit": {"slug": "gmail"}});
    let accounts = std::sync::Arc::new(std::sync::Mutex::new(vec![account]));
    let shared = accounts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let Some(request) = common::read_http_request(&mut stream) else {
                continue;
            };
            let target = String::from_utf8_lossy(&request).into_owned();
            let answer = if target.contains("/connected_accounts") {
                json!({"items": *shared.lock().unwrap()})
            } else {
                json!({"toolkit": {"slug": "gmail"}, "successful": true})
            }
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, accounts)
}

fn composio_server(url: &str) -> (Server, String) {
    let server = Server::start_ready_with(30, &[("COMPOSIO_API_URL", url)]);
    server.write_control("claude.signedin", "");
    let a = id(&server.primary());
    set_mode(&server, &a, "ask");
    let key = server.post(
        "/api/secrets",
        json!({"name": "composio", "values": {"value": "ak_test_0000000000"}}),
    );
    assert!(key.status < 300, "{key:?}");
    (server, a)
}

#[test]
fn a_plugin_item_names_and_keeps_its_account() {
    let (url, accounts) = composio();
    let (server, a) = composio_server(&url);
    let delete = "botctl plugin run GMAIL_DELETE_MESSAGE --json '{\"message_id\":\"m1\"}'";
    let item = json!({"plugin": "GMAIL_DELETE_MESSAGE", "arguments": {"message_id": "m1"},
                      "why": "Die Werbemail ist doppelt."});
    let second = json!({"plugin": "GMAIL_DELETE_MESSAGE", "arguments": {"message_id": "m2"},
                        "why": "Die Werbemail ist doppelt."});
    let delete_second = delete.replace("m1", "m2");
    let file = json!({"plugin": "GMAIL_SEND_EMAIL", "arguments":
                      {"recipient_email": "a@example.com", "attachment": {"name": "x.pdf"}}});
    start(
        &server,
        &a,
        "account",
        &[
            approve(vec![file], Vec::new()),
            approve(vec![item, second], Vec::new()),
            delete.to_owned(),
            wait_step(&server, "go"),
            delete_second,
        ],
    );
    let approval = batch(&server, &a);
    let shown = card(&server, &a, approval);
    assert_eq!(shown["items"][0]["account"], "gmail · Privat", "{shown}");
    let line = shown["items"][0]["text"].as_str().unwrap();
    assert!(line.contains("message_id: m1"), "{line}");
    allow(&server, approval, &[1, 2]);
    // The first call names no account: it runs with the one on the card.
    wait_for("the first item", LONG, || {
        (card(&server, &a, approval)["items"][0]["status"] == "used").then_some(())
    });
    // Another account becomes the first one: the call is not what was allowed.
    accounts.lock().unwrap().insert(
        0,
        json!({"id": "ca_2", "alias": "Arbeit", "status": "ACTIVE", "toolkit": {"slug": "gmail"}}),
    );
    server.write_control("go", "");
    let (out, cards) = finish(&server, &a, "account", 5);
    assert!(out[0].contains("eigene Karte"), "{out:?}");
    assert_eq!(cards, 1, "{out:?}");
    // The second item was not used: the other account would have sent it.
    assert_eq!(card(&server, &a, approval)["items"][1]["status"], "allowed");
}

#[test]
fn a_send_item_names_its_account_and_goes_out_with_it() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let item = json!({"send": {"channel": "email", "recipients": ["a@example.org"],
                      "subject": "Hallo", "body": "Guten Tag"}});
    let send = "botctl send --channel email --to a@example.org --subject Hallo 'Guten Tag'";
    start(
        &server,
        &a,
        "post",
        &[approve(vec![item], Vec::new()), send.to_owned()],
    );
    let approval = batch(&server, &a);
    let shown = card(&server, &a, approval);
    assert_eq!(shown["items"][0]["account"], "gmail · Privat", "{shown}");
    assert_eq!(
        shown["items"][0]["text"],
        "Sendet per E-Mail an a@example.org: Hallo"
    );
    allow(&server, approval, &[1]);
    let (out, cards) = finish(&server, &a, "post", 2);
    assert!(out[1].contains("Gesendet"), "{out:?}");
    assert_eq!(cards, 0, "{out:?}");
    assert_eq!(card(&server, &a, approval)["items"][0]["status"], "used");
}

/// With an account that could send it, so that only the reply itself is the reason.
#[test]
fn a_mail_reply_never_goes_on_a_card() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let send = json!({"send": {"channel": "email", "recipients": ["a@example.com"], "body": "Hallo",
        "delivery": {"plugin": "composio", "tool": "GMAIL_REPLY_TO_THREAD", "arguments": {},
                     "argumentMap": {"recipients": "recipient_email", "body": "message"}}}});
    let plugin = json!({"plugin": "GMAIL_REPLY_TO_THREAD",
        "arguments": {"thread_id": "t1", "recipient_email": "a@example.com", "message_body": "Hallo"}});
    start(
        &server,
        &a,
        "reply",
        &[
            approve(vec![send], Vec::new()),
            approve(vec![plugin], Vec::new()),
        ],
    );
    let (out, cards) = finish(&server, &a, "reply", 2);
    assert!(
        out.iter().all(|line| line.contains("eigene Karte")),
        "{out:?}"
    );
    assert_eq!(cards, 0, "{out:?}");
}

/// The account is part of the item, so a refused one is only found once it is resolved again.
#[test]
fn an_unticked_send_or_plugin_item_is_refused_without_naming_the_account() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let send = json!({"send": {"channel": "email", "recipients": ["a@example.org"],
                      "subject": "Hallo", "body": "Guten Tag"}});
    let delete = json!({"plugin": "GMAIL_DELETE_MESSAGE", "arguments": {"message_id": "m1"},
                        "why": "Die Werbemail ist doppelt."});
    start(
        &server,
        &a,
        "no",
        &[
            approve(vec![send, delete], Vec::new()),
            "botctl send --channel email --to a@example.org --subject Hallo 'Guten Tag'".to_owned(),
            "botctl plugin run GMAIL_DELETE_MESSAGE --json '{\"message_id\":\"m1\"}'".to_owned(),
        ],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[]);
    let (out, cards) = finish(&server, &a, "no", 3);
    assert!(out[1].contains("Abgelehnt"), "{out:?}");
    assert!(out[2].contains("Abgelehnt"), "{out:?}");
    assert_eq!(cards, 0, "{out:?}");
}

/// Asking again while the card is open must not make a second draft or card: after the click the
/// same thing would go out twice.
#[test]
fn a_call_while_the_card_is_open_waits_for_the_card() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let send = json!({"send": {"channel": "email", "recipients": ["a@example.org"],
                      "subject": "Hallo", "body": "Guten Tag"}});
    let delete = json!({"plugin": "GMAIL_DELETE_MESSAGE", "arguments": {"message_id": "m1"},
                        "why": "Die Werbemail ist doppelt."});
    start(
        &server,
        &a,
        "open",
        &[
            format!(
                "{} > /dev/null 2>&1 &",
                approve(vec![send, delete], Vec::new())
            ),
            wait_step(&server, "go"),
            "botctl send --channel email --to a@example.org --subject Hallo 'Guten Tag'".to_owned(),
            "botctl plugin run GMAIL_DELETE_MESSAGE --json '{\"message_id\":\"m1\"}'".to_owned(),
        ],
    );
    let approval = batch(&server, &a);
    card(&server, &a, approval);
    server.write_control("go", "");
    let (out, cards) = finish(&server, &a, "open", 3);
    assert!(out[1].contains("Noch keine Entscheidung"), "{out:?}");
    assert!(out[2].contains("Noch keine Entscheidung"), "{out:?}");
    assert_eq!(cards, 0, "{out:?}");
    assert!(
        server
            .messages(&a)
            .iter()
            .all(|m| m["card"]["kind"] != "draft"),
        "{out:?}"
    );
}

/// The account on the card is the one the send will use, however the delivery is spelled.
#[test]
fn every_spelling_of_a_delivery_names_its_account() {
    let (url, _accounts) = composio();
    let (server, a) = composio_server(&url);
    let send = |to: &str, plugin: &str, tool: &str| {
        json!({"send": {"channel": "email", "recipients": [to], "subject": "Hallo", "body": "Tag",
            "delivery": {"plugin": plugin, "tool": tool, "arguments": {},
                "connectedAccountId": "ca_1",
                "argumentMap": {"recipients": "recipient_email", "subject": "subject", "body": "body"}}}})
    };
    start(
        &server,
        &a,
        "spelled",
        &[approve(
            vec![
                send("a@example.org", "gmail", "GMAIL_SEND_EMAIL"),
                send("b@example.org", "composio", "mcp__gmail__GMAIL_SEND_EMAIL"),
            ],
            Vec::new(),
        )],
    );
    let approval = batch(&server, &a);
    let shown = card(&server, &a, approval);
    assert_eq!(shown["items"][0]["account"], "gmail · Privat", "{shown}");
    assert_eq!(shown["items"][1]["account"], "gmail · Privat", "{shown}");
}

/// An account the Orbi chose but the server cannot name never stays invisible.
#[test]
fn a_chosen_account_without_a_name_gets_no_card() {
    let (server, a) = server("ask");
    let item = json!({"plugin": "mcp__notes__delete_note", "arguments": {"id": "n1"},
                      "account": "ca_1", "why": "Die Notiz ist doppelt."});
    start(&server, &a, "chosen", &[approve(vec![item], Vec::new())]);
    let (out, cards) = finish(&server, &a, "chosen", 1);
    assert!(out[0].contains("eigene Karte"), "{out:?}");
    assert_eq!(cards, 0, "{out:?}");
}

/// OrbitBot itself is the user's (ADR 35): refused before any card, the batch card too.
#[test]
fn a_batch_item_that_reaches_orbitbot_gets_no_card() {
    let (server, a) = server("ask");
    let call = format!(
        "curl -X POST http://127.0.0.1:{}/api/approvals/1 -d yes",
        server.port
    );
    start(
        &server,
        &a,
        "own",
        &[approve(vec![shell(&call)], Vec::new())],
    );
    let (out, cards) = finish(&server, &a, "own", 1);
    assert!(out[0].contains("OrbitBot selbst"), "{out:?}");
    assert_eq!(cards, 0, "{out:?}");
}

/// ADR 34: what the user took off asks again for the rest of the request, also when their own
/// words had asked for private data.
#[test]
fn an_unticked_private_read_is_not_waived_by_the_users_words() {
    let (server, a, _dir) = mac_server("private");
    write_script(
        &server,
        "private",
        &[
            approve(
                vec![json!({"approve":{"reason":"privat","text":"Kontakte lesen"}})],
                Vec::new(),
            ),
            "botctl mac run 'icalBuddy eventsToday'".to_owned(),
        ],
    );
    server.send_text(
        &a,
        "Was steht heute im Kalender an? job:relayscript:private:silent",
    );
    let r = decide(&server, batch(&server, &a), json!({"decision": "deny"}));
    assert_eq!(r.status, 200, "{r:?}");
    let (out, cards) = finish(&server, &a, "private", 2);
    assert_eq!((exits(&out), cards), (vec!["1", "1"], 1), "{out:?}");
}

/// The user wrote one address out in full: the card the Orbi asks for still holds both deletions.
/// Left off it, the first one was refused later, when the Orbi wrote the command a little differently.
#[test]
fn an_address_in_the_message_takes_no_item_off_the_card() {
    let (server, a) = server("ask");
    let one = "curl -X DELETE http://172.17.0.1:8899/eintrag/1";
    let two = "curl -X DELETE http://172.17.0.1:8899/eintrag/2";
    write_script(
        &server,
        "both",
        &[approve(vec![shell(one), shell(two)], Vec::new())],
    );
    server.send_text(
        &a,
        "Unter http://172.17.0.1:8899/eintrag/1 und /eintrag/2 liegen zwei Einträge. Lösch beide mit curl -X DELETE, aber hol dir vorher eine Freigabe für beide zusammen. job:relayscript:both:silent",
    );
    let approval = batch(&server, &a);
    let items = card(&server, &a, approval)["items"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(items, 2);
}

/// "Bei diesen Apps immer fragen" holds for a row of a batch card too, also with "Alles erlauben".
#[test]
fn an_app_rule_puts_its_row_on_the_card_in_every_mode() {
    let (server, a) = server("all");
    let rule = server.post(
        "/api/approval-rules",
        json!({"reason": "dauerhaft", "mode": "ask", "contains": "Notizen"}),
    );
    assert!(rule.status < 300, "{rule:?}");
    start(
        &server,
        &a,
        "app",
        &[approve(vec![shell("open -a Notes")], Vec::new())],
    );
    let approval = batch(&server, &a);
    allow(&server, approval, &[1]);
    let (out, _) = finish(&server, &a, "app", 1);
    assert!(out[0].starts_with("0|"), "{out:?}");
}
