//! A pause or a takeover of the screen that meets a turn before its program runs, and one that cuts
//! a routine: nothing runs on under it, nothing is lost and nothing runs twice.

mod common;

use common::{Server, read_http_request, wait_for};
use serde_json::{Value, json};
use std::io::Write;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(45);

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_string()
}

fn forget(server: &Server, keys: &str) {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute("DELETE FROM meta WHERE key LIKE ?", [keys])
        .unwrap();
}

/// A server whose turns can be held between the queue and the start of their run: the login check
/// before a run waits while `usage.hang` exists.
fn held_before_the_run() -> (Server, String) {
    let server = Server::start_ready(30);
    let script = server.root.join("bin/script");
    std::fs::write(&script, "#!/bin/sh\nexec sh -c \"$2\"\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let bot = id(&server.primary());
    server.wait_idle(&bot);
    let started = server.post("/api/harnesses/claude/login", json!({}));
    let path = format!("/api/logins/{}", started.body["id"].as_str().unwrap());
    wait_for("the code field", SOON, || {
        (server.get(&path).body["needsCode"] == true).then_some(())
    });
    server.post(&format!("{path}/input"), json!({"text": "right-code"}));
    wait_for("the sign-in", SOON, || {
        (server.get(&path).body["status"] == "done").then_some(())
    });
    server.wait_idle(&bot);
    (server, bot)
}

/// Sends `text` and waits until its turn has left the queue and has no run yet.
fn send_and_hold(server: &Server, bot: &str, text: &str) {
    let checks = || server.control("claude.auth").matches("usage").count();
    server.write_control("usage.hang", "");
    forget(server, "auth_check%");
    let before = if server.control.join("claude.auth").exists() {
        checks()
    } else {
        0
    };
    server.send_text(bot, text);
    wait_for("the turn before its run", SOON, || {
        (checks() > before).then_some(())
    });
}

fn let_go(server: &Server) {
    std::fs::remove_file(server.control.join("usage.hang")).unwrap();
}

/// A server whose runs can be held between their start in the app and their program: the question
/// for the connected apps waits while `hold` is set (the server asks at most 5 seconds).
fn held_before_the_program() -> (Server, String, Arc<AtomicBool>, Arc<AtomicUsize>) {
    let (hold, held) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (hold2, held2) = (hold.clone(), held.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (hold, held) = (hold2.clone(), held2.clone());
            std::thread::spawn(move || {
                let mut stream = stream.unwrap();
                let _ = read_http_request(&mut stream);
                if hold.load(Ordering::SeqCst) {
                    held.fetch_add(1, Ordering::SeqCst);
                    while hold.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{{\"items\":[]}}"
                );
            });
        }
    });
    let server = Server::start_ready_with(30, &[("COMPOSIO_API_URL", url.as_str())]);
    let bot = id(&server.primary());
    let saved = server.request(
        "PUT",
        "/api/setup/composio",
        Some(json!({"key": "ak_test_invented_0000"})),
    );
    assert_eq!(saved.status, 200, "{saved:?}");
    server.wait_idle(&bot);
    (server, bot, hold, held)
}

fn pause(server: &Server, bot: &str, paused: bool) {
    let answer = server.post(&format!("/api/bots/{bot}/pause"), json!({"paused": paused}));
    assert_eq!(answer.status, 200, "{answer:?}");
}

fn take_over(server: &Server, bot: &str, on: bool) {
    let answer = server.post(&format!("/api/bots/{bot}/takeover"), json!({"on": on}));
    assert_eq!(answer.status, 200, "{answer:?}");
}

/// How many turns got `text` as their own words.
fn heard(server: &Server, bot: &str, text: &str) -> usize {
    let all = server.prompts(bot);
    all.split("\n---\n").filter(|p| p.contains(text)).count()
}

/// `text` ran exactly once, as a new order, and nothing else woke the Orbi.
fn ran_once(server: &Server, bot: &str, text: &str) {
    wait_for("the turn to run", SOON, || {
        (heard(server, bot, text) > 0).then_some(())
    });
    server.wait_message(bot, "angekommen", SOON);
    server.wait_idle(bot);
    std::thread::sleep(Duration::from_millis(700));
    server.wait_idle(bot);
    let prompts = server.prompts(bot);
    assert_eq!(heard(server, bot, text), 1, "{prompts}");
    assert!(
        !prompts.contains("Bildschirmübernahme beendet"),
        "{prompts}"
    );
    assert!(
        !prompts.contains("Fortsetzung nach einer Unterbrechung"),
        "nothing of it had run: {prompts}"
    );
}

const ORDER: &str = "job:reply:angekommen";

#[test]
fn a_pause_before_the_run_holds_the_turn() {
    let (server, bot) = held_before_the_run();
    for takeover in [false, true] {
        let text = format!("Auftrag {takeover}: {ORDER}");
        send_and_hold(&server, &bot, &text);
        let hold = |on: bool| {
            if takeover {
                take_over(&server, &bot, on);
            } else {
                pause(&server, &bot, on);
            }
        };
        hold(true);
        let_go(&server);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(heard(&server, &bot, &text), 0, "it ran in the pause");
        assert_eq!(server.bot(&bot)["paused"], true);
        hold(false);
        ran_once(&server, &bot, &text);
    }
}

#[test]
fn a_takeover_given_back_before_the_run_starts_it_once() {
    let (server, bot) = held_before_the_run();
    send_and_hold(&server, &bot, ORDER);
    take_over(&server, &bot, true);
    take_over(&server, &bot, false);
    let_go(&server);
    ran_once(&server, &bot, ORDER);
}

#[test]
fn a_stop_wins_over_a_pause_before_the_run() {
    let (server, bot) = held_before_the_run();
    send_and_hold(&server, &bot, ORDER);
    pause(&server, &bot, true);
    let stopped = server.post(&format!("/api/bots/{bot}/stop"), json!({}));
    assert_eq!(stopped.status, 200, "{stopped:?}");
    let_go(&server);
    server.wait_idle(&bot);
    pause(&server, &bot, false);
    std::thread::sleep(Duration::from_millis(1000));
    server.wait_idle(&bot);
    assert_eq!(heard(&server, &bot, ORDER), 0);
}

/// The note about stopped work is told once. A turn that a pause put back has not told it yet.
#[test]
fn a_turn_put_back_still_hears_of_the_stopped_work() {
    let (server, bot) = held_before_the_run();
    server.send_text(&bot, "job:hang");
    server.wait_control(&format!("{bot}.hang"));
    assert_eq!(
        server
            .post(&format!("/api/bots/{bot}/stop"), json!({}))
            .status,
        200
    );
    server.wait_idle(&bot);
    send_and_hold(&server, &bot, ORDER);
    pause(&server, &bot, true);
    let_go(&server);
    std::thread::sleep(Duration::from_millis(1500));
    pause(&server, &bot, false);
    server.wait_message(&bot, "angekommen", SOON);
    let prompts = server.prompts(&bot);
    let own = prompts
        .split("\n---\n")
        .find(|p| p.contains(ORDER))
        .unwrap();
    assert!(own.contains("mit „Stopp“ beendet"), "{own}");
}

#[test]
fn a_takeover_before_the_program_keeps_the_message() {
    let (server, bot, hold, held) = held_before_the_program();
    // Given back after the cut turn has ended, and at once.
    for quick in [false, true] {
        let text = format!("Auftrag {quick}: {ORDER}");
        forget(&server, "connected_plugins_at");
        let before = held.load(Ordering::SeqCst);
        hold.store(true, Ordering::SeqCst);
        server.send_text(&bot, &text);
        wait_for("the run before its program", SOON, || {
            (held.load(Ordering::SeqCst) > before).then_some(())
        });
        assert_eq!(server.bot(&bot)["working"], true);
        take_over(&server, &bot, true);
        if quick {
            take_over(&server, &bot, false);
        }
        hold.store(false, Ordering::SeqCst);
        if !quick {
            std::thread::sleep(Duration::from_millis(1500));
            assert_eq!(heard(&server, &bot, &text), 0);
            take_over(&server, &bot, false);
        }
        ran_once(&server, &bot, &text);
    }
}

#[test]
fn a_takeover_keeps_the_run_of_a_routine_and_its_hand_over() {
    for wait in [1500, 0] {
        let server = Server::start_ready_with(30, &[("ORBITBOT_TEST_MODE", "1")]);
        let (ava, bea) = (id(&server.primary()), id(&server.create_bot("Bea")));
        server.wait_idle(&ava);
        server.wait_idle(&bea);
        let made = server.post(
            &format!("/api/bots/{ava}/routines"),
            json!({"name": "Preise", "cron": "0 0 1 1 *", "instruction": "job:hangonce",
                "next": [{"botId": bea, "brief": "Prüf sie job:reply:geprueft"}]}),
        );
        assert_eq!(made.status, 201, "{}", made.body);
        let routine = id(&made.body);
        let fired = server.post(
            &format!("/api/routines/{routine}/run?testTrigger=schedule"),
            json!({}),
        );
        assert!(fired.status < 300, "{}", fired.body);
        server.wait_control(&format!("{ava}.hang"));
        let status = || {
            let runs = server.get(&format!("/api/routines/{routine}/runs")).body;
            runs[0]["status"].as_str().unwrap_or_default().to_string()
        };
        take_over(&server, &ava, true);
        std::thread::sleep(Duration::from_millis(wait));
        assert_eq!(status(), "queued", "cut off, not done");
        take_over(&server, &ava, false);
        wait_for("the end of the run", SOON, || {
            (status() != "queued").then_some(())
        });
        assert_eq!(status(), "done");
        server.wait_idle(&ava);
        let prompts = server.prompts(&ava);
        assert_eq!(heard(&server, &ava, "job:hangonce"), 2, "{prompts}");
        assert!(
            !prompts.contains("Bildschirmübernahme beendet"),
            "{prompts}"
        );
        assert_eq!(heard(&server, &bea, "job:reply:geprueft"), 1);
    }
}
