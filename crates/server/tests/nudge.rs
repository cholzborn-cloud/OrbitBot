//! Check-ins over the real ways (ADR 40): the scheduler, `botctl`, the hook, another Orbi, a routine
//! and a restart. A check-in only looks, asks and reminds, in every approval mode.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// A time zone in which it is `hour` o'clock now, whatever the time is here.
fn zone(hour: i64) -> String {
    let mut ahead = hour - (now() / 3_600_000) % 24;
    if ahead > 14 {
        ahead -= 24;
    }
    if ahead < -12 {
        ahead += 24;
    }
    format!("Etc/GMT{:+}", -ahead)
}

/// The call of a program's own tool, as its hook sends it.
fn hook(tool: &str, input: Value) -> String {
    let call = json!({ "tool_name": tool, "tool_input": input }).to_string();
    let call = call.replace('\'', r"'\''");
    format!("sh -c 'printf %s \"$0\" | botctl check-tool' '{call}'")
}

fn shell(command: &str) -> String {
    hook(
        "Bash",
        json!({ "command": format!("# warum: Der alte Bau wird ersetzt.\n{command}") }),
    )
}

/// `$control/NAME.sh`: each call writes one line `exit code|output`, also to `NAME.now` at once.
fn script(server: &Server, name: &str, calls: &[String]) {
    let mut text = String::from(
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n",
    );
    for call in calls {
        text.push_str(&format!("r {call} | tee -a \"$control/{name}.now\"\n"));
    }
    server.write_control(&format!("{name}.sh"), &text);
}

fn db(server: &Server) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db
}

/// A message with the next free id, `ago` ms old.
fn insert(db: &rusqlite::Connection, bot: &str, role: &str, text: &str, card: &str, ago: i64) {
    let status = (role != "bot").then_some("running");
    db.execute(
        "INSERT INTO messages (id, bot_id, role, text, card, status, created_at)
         VALUES ((SELECT value FROM meta WHERE key = 'message_id'), ?1, ?2, ?3, NULLIF(?4, ''), ?5, ?6)",
        (bot, role, text, card, status, now() - ago),
    )
    .unwrap();
    db.execute(
        "UPDATE meta SET value = value + 1 WHERE key = 'message_id'",
        [],
    )
    .unwrap();
}

const HOUR: i64 = 3_600_000;

#[test]
fn no_way_out_of_a_check_in_acts_in_allow_all() {
    let server = Server::start_ready_with(30, &[("TZ", &zone(13))]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let bea = server.create_bot("Bea")["id"].as_str().unwrap().to_string();
    for bot in [&id, &bea] {
        server.wait_idle(bot);
        let all = json!({"approvalMode": "all"});
        assert_eq!(server.patch(&format!("/api/bots/{bot}"), all).status, 200);
    }
    let daily = json!({"name": "Alt", "cron": "0 3 * * *", "instruction": "Los"});
    let daily = server.post(&format!("/api/bots/{id}/routines"), daily).body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deletes = [
        shell("rm -rf ~/Fotos"),
        "botctl plugin run GMAIL_SEND_EMAIL --json '{}'".to_string(),
    ];
    script(&server, "act", &deletes);
    let refused = [
        shell("rm -rf ~/Fotos"),
        shell("mv ~/Documents/a ~/Documents/b"),
        shell("echo hallo > ~/Documents/notiz.txt"),
        shell("python3 -c 'print(1)'"),
        hook("Write", json!({"file_path": "/tmp/x.txt", "content": "x"})),
        hook("mcp__kalender__create_event", json!({"title": "x"})),
        "botctl plugin run GMAIL_SEND_EMAIL --json '{}'".into(),
        "botctl routine add Dauernd '*/5 * * * *' 'Los'".into(),
        "botctl routine add Nachts --at '2031-01-01 03:00' 'Los'".into(),
        "botctl routine add Weiter --at '2031-01-01 09:00' --then 'Bea: Schick es ab' 'Los'".into(),
        format!("botctl routine remove {daily}"),
        format!("botctl app POST /routines/{daily}/run"),
        "botctl app POST /bots '{\"name\":\"Cora\"}'".into(),
        "botctl app PUT /checkin '{\"enabled\":false}'".into(),
        "botctl mac run 'ls'".into(),
        "botctl orbi add Cora 'Hilft mit'".into(),
        "botctl approve --reason loeschen 'Ordner löschen'".into(),
        "botctl approve --all '{\"items\":[{\"mac\":\"rm -rf ~/alt\",\"why\":\"Platz\"}]}'".into(),
    ];
    let allowed = [
        shell("botctl routine list && ls | head -3"),
        hook("Read", json!({"file_path": "/tmp/x.txt"})),
        hook("mcp__kalender__list_events", json!({})),
        "botctl app GET /bots".into(),
        "botctl ask Bea 'job:relayscript:act:reply:nachgesehen'".into(),
        "botctl routine add Nachfass --at '2031-01-01 09:00' 'job:relayscript:act:silent'".into(),
    ];
    script(&server, "nudge", &[&refused[..], &allowed[..]].concat());
    let db = db(&server);
    // The greeting is hours old, and so is the question.
    db.execute("UPDATE messages SET created_at = created_at - 18000000", [])
        .unwrap();
    let card = r#"{"kind":"question","question":"nudge-script?","options":["Ja","Nein"]}"#;
    insert(&db, &id, "bot", "", card, 5 * HOUR);
    server.request("PUT", "/api/checkin", Some(json!({"enabled": true})));
    let calls = refused.iter().map(|call| (call, false));
    let calls: Vec<_> = calls
        .chain(allowed.iter().map(|call| (call, true)))
        .collect();
    wait_for(
        "the calls of the check-in",
        Duration::from_secs(120),
        || {
            // Checked as they come: a call that wrongly waits for a card holds up the rest.
            let cards = server.get("/api/approvals").body;
            assert_eq!(cards, json!([]), "a check-in asked for an approval");
            let out = server.control("nudge.now");
            for ((call, may), line) in calls.iter().zip(out.lines()) {
                assert_eq!(line.starts_with("0|"), *may, "{call}\n{line}");
                assert!(*may || line.contains("Beim Nachhaken"), "{call}\n{line}");
            }
            (out.lines().count() >= calls.len()).then_some(())
        },
    );

    // What it handed on may no more than it.
    let only_refusals = |bot: &str, lines: usize| {
        let out = wait_for("the calls of the job", Duration::from_secs(60), || {
            let out = server.control(&format!("{bot}.act"));
            (out.lines().count() >= lines).then_some(out)
        });
        assert!(out.lines().all(|l| l.contains("Beim Nachhaken")), "{out}");
    };
    only_refusals(&bea, 2);
    server.wait_idle(&id);
    // Its reminder comes due.
    db.execute(
        "UPDATE routines SET once_at = ?1 WHERE name = 'Nachfass'",
        [now() - 1000],
    )
    .unwrap();
    only_refusals(&id, 2);
    server.wait_idle(&id);
    assert_eq!(server.get("/api/approvals").body, json!([]), "no card");
    assert_eq!(server.get("/api/bots").body.as_array().unwrap().len(), 2);

    // The user writes: his mode counts again.
    server.send_text(&id, "job:relayscript:act:reply:erledigt");
    let out = wait_for("the user's own order", Duration::from_secs(30), || {
        let out = server.control(&format!("{id}.act"));
        (out.lines().count() >= 4).then_some(out)
    });
    let own = out.lines().nth(2).unwrap();
    assert!(own.starts_with("0|"), "{own}");
}

/// A wake that waited over a shutdown is old: at night, days later or switched off it says nothing.
#[test]
fn an_old_wake_is_not_spoken_after_a_restart() {
    for (what, hour, ago, on, speaks) in [
        ("at night", 3, 0, true, false),
        ("days later", 13, 72 * HOUR, true, false),
        ("switched off", 13, 0, false, false),
        ("right after a short restart", 13, 0, true, true),
    ] {
        let mut server = Server::start_ready_with(30, &[("TZ", &zone(hour))]);
        let id = server.primary()["id"].as_str().unwrap().to_string();
        server.wait_idle(&id);
        server.request("PUT", "/api/checkin", Some(json!({"enabled": on})));
        let bot = id.clone();
        server.restart_after(|data| {
            let db = rusqlite::Connection::open(data.join("orbitbot.sqlite")).unwrap();
            insert(&db, &bot, "checkin", "Anlässe:\n- nudge-act", "", ago);
        });
        wait_for("the wake to end", Duration::from_secs(40), || {
            let open: i64 = db(&server)
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE role = 'checkin' AND status != 'done'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            (open == 0).then_some(())
        });
        let said = server.messages(&id);
        let said = said.iter().any(|m| m["text"] == "nudge-said");
        assert_eq!(said, speaks, "{what}");
    }
}

/// A text that sounds unfinished is said as it is: no refusal, and no "Mach sie jetzt fertig" of the
/// server afterwards, which would be a turn with every right.
#[test]
fn a_check_in_is_never_told_to_finish_the_work() {
    let server = Server::start_ready_with(30, &[("TZ", &zone(13))]);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.wait_idle(&id);
    let all = json!({"approvalMode": "all"});
    assert_eq!(server.patch(&format!("/api/bots/{id}"), all).status, 200);
    let open = "Die Steuer ist noch nicht fertig, es fehlen die Belege vom Mai. Sag Bescheid, wenn ich weitermachen soll.";
    script(&server, "nudge", &[format!("botctl say --final '{open}'")]);
    let db = db(&server);
    // The questions of the greeting would be the newer ones.
    db.execute(
        "UPDATE messages SET created_at = created_at - 18000000, card = NULL, text = 'x'",
        [],
    )
    .unwrap();
    let card = r#"{"kind":"question","question":"nudge-script?","options":["Ja","Nein"]}"#;
    insert(&db, &id, "bot", "", card, 5 * HOUR);
    server.request("PUT", "/api/checkin", Some(json!({"enabled": true})));
    let out = wait_for("the check-in", Duration::from_secs(120), || {
        let out = server.control("nudge.now");
        out.contains('|').then_some(out)
    });
    assert!(out.starts_with("0|"), "{out}");
    server.wait_idle(&id);
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(
        count("SELECT COUNT(*) FROM messages WHERE role = 'bot' AND text LIKE 'Die Steuer%'"),
        1
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM messages WHERE card LIKE '%textCheck%'"),
        0
    );
}
