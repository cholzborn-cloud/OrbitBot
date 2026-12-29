//! What a pause, a usage limit, a stop and a retry do with work that is not finished: one test
//! per way it used to get lost, run too late or be booked as done. The fake harness runs the
//! `job:` written in a message (`run_job` in `fixtures/fake_claude.sh`).

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(45);

fn id(value: &Value) -> String {
    value["id"].as_str().unwrap().to_string()
}

fn ready() -> Server {
    Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")])
}

/// The stored turn status of a message (not part of its JSON).
fn status_of(server: &Server, message: &Value) -> String {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row(
        "SELECT COALESCE(status, '') FROM messages WHERE id = ?",
        [message["id"].as_i64().unwrap()],
        |row| row.get(0),
    )
    .unwrap()
}

fn pause(server: &Server, bot: &str, paused: bool) {
    let answer = server.post(&format!("/api/bots/{bot}/pause"), json!({"paused": paused}));
    assert_eq!(answer.status, 200, "{answer:?}");
}

fn wait_stopped_working(server: &Server, bot: &str) {
    wait_for("the Orbi to stop working", SOON, || {
        (server.bot(bot)["working"] == false).then_some(())
    });
}

fn wait_file(server: &Server, name: &str) {
    wait_for(format!("control file {name}"), SOON, || {
        server.control.join(name).exists().then_some(())
    });
}

fn routine(server: &Server, bot: &str, instruction: &str) -> String {
    let made = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Lauf", "instruction": instruction, "cron": "0 0 1 1 *"}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let routine = id(&made.body);
    let run = server.post(&format!("/api/routines/{routine}/run"), json!({}));
    assert!(run.status < 300, "{run:?}");
    routine
}

fn run_status(server: &Server, routine: &str) -> String {
    let runs = server.get(&format!("/api/routines/{routine}/runs")).body;
    runs[0]["status"].as_str().unwrap_or_default().to_string()
}

fn wait_run(server: &Server, routine: &str, status: &str) {
    wait_for(format!("the run to be {status}"), SOON, || {
        (run_status(server, routine) == status).then_some(())
    });
}

/// The [task done] prompts of `bot`.
fn taskdone(server: &Server, bot: &str) -> Vec<String> {
    let all = server.control(&format!("{bot}.taskdone"));
    // The fake writes line by line: a turn counts once its closing line is there.
    let whole = all.rfind("\n---\n").map_or("", |end| &all[..end]);
    whole
        .split("\n---\n")
        .filter(|turn| !turn.trim().is_empty())
        .map(String::from)
        .collect()
}

fn wait_taskdone(server: &Server, bot: &str, n: usize) -> Vec<String> {
    wait_for(format!("{n} [task done] turns"), SOON, || {
        let all = taskdone(server, bot);
        (all.len() >= n).then_some(all)
    })
}

fn delegations(server: &Server) -> Vec<Value> {
    let all = server.get("/api/delegations?limit=1000").body;
    all.as_array().unwrap().clone()
}

/// The delegation from `from` to `to`.
fn delegation(server: &Server, from: &str, to: &str) -> Option<Value> {
    delegations(server)
        .into_iter()
        .find(|d| d["fromBot"] == from && d["toBot"] == to)
}

fn group_texts(server: &Server, group: &str) -> Vec<String> {
    let posts = server.get(&format!("/api/groups/{group}/messages")).body;
    posts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["text"].as_str().map(String::from))
        .collect()
}

#[test]
fn a_paused_routine_goes_on_after_resume() {
    let server = ready();
    let a = id(&server.primary());
    let routine = routine(&server, &a, "job:hangonce");
    wait_file(&server, &format!("{a}.hang"));
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(run_status(&server, &routine), "queued", "cut off, not done");
    pause(&server, &a, false);
    wait_run(&server, &routine, "done");
    let prompts = server.prompts(&a);
    let again = prompts
        .split("\n---\n")
        .filter(|p| {
            p.contains("job:hangonce") && p.contains("Fortsetzung nach einer Unterbrechung")
        })
        .count();
    assert_eq!(again, 1, "{prompts}");
}

/// Older work waits behind a group answer, then both are paused and go on (2026-12-25: the two gave
/// way to each other for ever, and two such Orbis took every place).
#[test]
fn a_paused_group_answer_and_the_older_work_behind_it_both_end() {
    let server = ready();
    let (a, b) = (id(&server.create_bot("Ada")), id(&server.create_bot("Ben")));
    server.wait_idle(&a);
    server.wait_idle(&b);
    let group = server.post("/api/groups", json!({"name": "Zwei", "members": [a, b]}));
    let group = id(&group.body);
    server.wait_idle(&a);
    server.wait_idle(&b);
    let routine = routine(&server, &a, "job:hangonce");
    wait_file(&server, &format!("{a}.hang"));
    let sent = server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "@Ada group-slow bitte"}),
    );
    assert!(sent.status < 300, "{sent:?}");
    wait_for("the group turn", SOON, || {
        server
            .prompts(&a)
            .contains("group-slow bitte")
            .then_some(())
    });
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    pause(&server, &a, false);
    let answer = format!("group-slow-{a}");
    wait_for("the group answer", SOON, || {
        group_texts(&server, &group).contains(&answer).then_some(())
    });
    wait_run(&server, &routine, "done");
    server.wait_idle(&a);
    let answers = group_texts(&server, &group);
    let count = answers.iter().filter(|text| **text == answer).count();
    assert_eq!(count, 1, "{answers:?}");
}

#[test]
fn a_paused_task_done_turn_goes_on_after_resume() {
    let server = ready();
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.write_control("taskdone-hang", "");
    server.send_text(&a, "job:asknowait:Bea:sleep:2:reply:die-antwort");
    wait_taskdone(&server, &a, 1);
    wait_file(&server, &format!("{a}.hang"));
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    pause(&server, &a, false);
    let turns = wait_taskdone(&server, &a, 2);
    assert!(turns[1].contains("die-antwort"), "{turns:?}");
    assert!(
        turns[1].contains("Fortsetzung nach einer Unterbrechung"),
        "{turns:?}"
    );
    server.wait_idle(&a);
    assert_eq!(taskdone(&server, &a).len(), 2);
}

#[test]
fn a_message_written_during_a_pause_goes_first_and_gets_the_old_order() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "stop-e2e");
    wait_file(&server, "stop.pid");
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    std::fs::remove_file(server.control.join("stop.pid")).unwrap();
    server.send_text(&a, "job:say:nur-auflisten");
    pause(&server, &a, false);
    server.wait_message(&a, "nur-auflisten", SOON);
    server.wait_idle(&a);
    let prompts = server.prompts(&a);
    let turn = prompts
        .split("\n---\n")
        .find(|p| p.contains("job:say:nur-auflisten"))
        .unwrap();
    assert!(turn.contains("„stop-e2e“"), "{turn}");
    // Nothing was running when it was written: no "antworte zuerst kurz", which made a bubble
    // before the result (first live user test).
    assert!(!turn.contains("Antworte zuerst sofort"), "{turn}");
    assert!(turn.contains("Keine Ankündigung vorab"), "{turn}");
    assert!(
        !server.control.join("stop.pid").exists(),
        "the old order ran again"
    );
}

#[test]
fn stopp_during_a_pause_cancels_what_waits() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "stop-e2e");
    wait_file(&server, "stop.pid");
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    assert_eq!(server.bot(&a)["waiting"], true);
    std::fs::remove_file(server.control.join("stop.pid")).unwrap();
    let stop = server.send_text(&a, "Stopp");
    assert_eq!(status_of(&server, &stop), "done");
    assert_eq!(server.bot(&a)["waiting"], false, "{}", server.bot(&a));
    pause(&server, &a, false);
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !server.control.join("stop.pid").exists(),
        "the order ran again"
    );
}

#[test]
fn stopp_during_a_limit_cancels_the_waiting_order() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "job:limit:5:say:doch-gelaufen");
    server.wait_message(&a, "Limit erreicht", SOON);
    wait_for("the waiting state", SOON, || {
        (server.bot(&a)["waiting"] == true).then_some(())
    });
    let stop = server.send_text(&a, "Stopp");
    assert_eq!(status_of(&server, &stop), "done");
    std::thread::sleep(Duration::from_secs(12));
    server.wait_idle(&a);
    assert!(
        !server
            .messages(&a)
            .iter()
            .any(|m| m["text"] == "doch-gelaufen"),
        "the stopped order ran after the limit"
    );
    let cleared = server.delete(&format!("/api/bots/{a}/messages"));
    assert_eq!(cleared.status, 200, "{cleared:?}");
}

#[test]
fn a_routine_in_a_usage_limit_stays_open_until_its_continuation_ends() {
    let server = ready();
    let a = id(&server.primary());
    let routine = routine(&server, &a, "job:limit:4:say:geliefert");
    server.wait_message(&a, "Limit erreicht", SOON);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(run_status(&server, &routine), "queued");
    server.wait_message(&a, "geliefert", SOON);
    wait_run(&server, &routine, "done");
}

#[test]
fn a_routine_whose_continuation_fails_or_is_stopped_is_not_done() {
    let server = ready();
    let a = id(&server.primary());
    let failing = routine(&server, &a, "job:limit:2:fail:kaputt");
    wait_run(&server, &failing, "error");
    server.wait_idle(&a);
    std::fs::remove_file(server.control.join(format!("{a}.limited"))).unwrap();
    let stopped = routine(&server, &a, "job:limit:60:reply:x");
    wait_file(&server, &format!("{a}.limited"));
    wait_for("the waiting state", SOON, || {
        (server.bot(&a)["waiting"] == true).then_some(())
    });
    server.post(&format!("/api/bots/{a}/stop"), json!({}));
    wait_run(&server, &stopped, "stopped");
}

#[test]
fn switching_the_model_or_program_ends_a_limit_hold() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "job:limit:600:say:fertig-nach-wechsel");
    server.wait_message(&a, "Limit erreicht", SOON);
    let changed = server.patch(&format!("/api/bots/{a}"), json!({"model": "opus"}));
    assert_eq!(changed.status, 200, "{changed:?}");
    server.wait_message(&a, "fertig-nach-wechsel", SOON);
    server.wait_idle(&a);
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let held: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM meta WHERE key LIKE 'limit:%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(held, 0);

    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_file(server.control.join(format!("{a}.limited"))).unwrap();
    server.send_text(&a, "job:limit:600:say:anderes-programm");
    wait_file(&server, &format!("{a}.limited"));
    wait_for("the second hold", SOON, || {
        (server.bot(&a)["waiting"] == true).then_some(())
    });
    let changed = server.patch(&format!("/api/bots/{a}"), json!({"harness": "codex"}));
    assert_eq!(changed.status, 200, "{changed:?}");
    wait_for("the continuation in the new program", SOON, || {
        server
            .control("codex.prompts")
            .contains("anderes-programm")
            .then_some(())
    });
}

#[test]
fn a_result_sent_before_a_limit_reaches_the_asker_with_the_end_of_the_job() {
    let server = ready();
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(
        &a,
        "job:asknowait:Bea:saylimit:das-ergebnis:2:reply:Erledigt",
    );
    // The reply itself: the [task done] turn also quotes the job, with both words in it.
    let reply = wait_for("the answer of Bea", SOON, || {
        let all = delegations(&server);
        all.first()?["reply"].as_str().map(String::from)
    });
    assert!(reply.contains("das-ergebnis"), "{reply}");
    assert!(reply.contains("Erledigt"), "{reply}");
    server.wait_idle(&a);
}

#[test]
fn a_limit_in_a_task_done_turn_keeps_the_answer() {
    let server = ready();
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.write_control("taskdone-limit", "");
    server.send_text(&a, "job:asknowait:Bea:sleep:2:reply:die-antwort");
    let turns = wait_taskdone(&server, &a, 2);
    assert!(turns[1].contains("die-antwort"), "{turns:?}");
    server.wait_idle(&a);
}

#[test]
fn a_limit_in_a_task_done_turn_of_a_group_answers_in_the_group() {
    let server = ready();
    let a = id(&server.primary());
    let c = id(&server.create_bot("Cem"));
    id(&server.create_bot("Bea"));
    server.write_control("taskdone-limit", "");
    server.write_control(&format!("taskdone-saytext.{a}"), "das-ergebnis");
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, c]}));
    let g = id(&group.body);
    server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Primary job:asknowait:Bea:sleep:2:reply:für-die-gruppe"}),
    );
    let turns = wait_taskdone(&server, &a, 2);
    assert!(turns[1].contains("für-die-gruppe"), "{turns:?}");
    assert!(turns[1].contains("Gruppenchat „Team“"), "{turns:?}");
    wait_for("the answer in the group", SOON, || {
        group_texts(&server, &g)
            .iter()
            .any(|text| text == "das-ergebnis")
            .then_some(())
    });
    assert!(
        !server
            .messages(&a)
            .iter()
            .any(|m| m["text"] == "das-ergebnis")
    );
}

#[test]
fn a_late_answer_that_names_a_member_wakes_it() {
    let server = ready();
    let a = id(&server.primary());
    let c = id(&server.create_bot("Cem"));
    id(&server.create_bot("Bea"));
    server.write_control(&format!("taskdone-saytext.{a}"), "@Cem job:reply:geprüft");
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, c]}));
    let g = id(&group.body);
    server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Primary job:asknowait:Bea:sleep:3:reply:x"}),
    );
    wait_for("Cem's answer", SOON, || {
        group_texts(&server, &g)
            .iter()
            .any(|text| text == "geprüft")
            .then_some(())
    });
}

/// A asks Bea, Bea asks Cem, and Cem takes longer than the ask waits.
fn chain(server: &Server, cems_job: &str) -> (String, String, String) {
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));
    server.write_control(&format!("taskdone-text.{b}"), "ergebnis-von-bea");
    server.send_text(&a, &format!("job:ask:Bea:ask:Cem:{cems_job}"));
    (a, b, c)
}

fn check_chain_end(server: &Server, a: &str, b: &str) {
    let turns = wait_taskdone(server, a, 1);
    assert!(turns[0].contains("ergebnis-von-bea"), "{turns:?}");
    server.wait_idle(a);
    server.wait_idle(b);
    assert_eq!(taskdone(server, a).len(), 1);
    assert!(
        !server
            .messages(b)
            .iter()
            .any(|m| m["role"] == "bot" && m["text"] == "ergebnis-von-bea"),
        "the result stayed in Bea's own chat"
    );
}

#[test]
fn a_long_chain_brings_the_last_answer_back_to_the_first_orbi() {
    let server = ready();
    let (a, b, c) = chain(&server, "sleep:4:reply:tief");
    wait_for("Cem to work", SOON, || {
        delegation(&server, &b, &c).filter(|d| d["status"] == "running")
    });
    std::thread::sleep(Duration::from_millis(1500));
    let waiting = delegation(&server, &a, &b).unwrap();
    assert_eq!(
        waiting["status"], "running",
        "Bea still waits for Cem: {waiting}"
    );
    check_chain_end(&server, &a, &b);
}

#[test]
fn a_waiting_job_survives_a_restart() {
    let mut server = ready();
    let (a, b, c) = chain(&server, "sleep:5:reply:tief");
    wait_for("Cem to work", SOON, || {
        delegation(&server, &b, &c).filter(|d| d["status"] == "running")
    });
    std::thread::sleep(Duration::from_millis(1500));
    server.restart();
    check_chain_end(&server, &a, &b);
}

#[test]
fn a_silent_answer_at_the_end_of_a_chain_wakes_the_waiting_orbi() {
    let server = ready();
    let (a, b, _) = chain(&server, "sleep:3:silent");
    let turns = wait_taskdone(&server, &b, 1);
    assert!(turns[0].contains("still beendet"), "{turns:?}");
    check_chain_end(&server, &a, &b);
}

#[test]
fn a_loop_back_to_the_asker_does_not_wait_out_the_ask() {
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "60")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    id(&server.create_bot("Cem"));
    server.write_control(&format!("taskdone-text.{b}"), "ergebnis-von-bea");
    server.send_text(&a, "job:ask:Bea:ask:Cem:ask:Primary:reply:x");
    let turns = wait_taskdone(&server, &a, 1);
    assert!(turns[0].contains("ergebnis-von-bea"), "{turns:?}");
}

fn corrections(server: &Server) -> i64 {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row("SELECT COUNT(*) FROM delegation_corrections", [], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn a_correction_in_a_new_message_joins_the_running_job() {
    let server = ready();
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:sleep:8:tool:reply:alt");
    wait_for("Bea to work", SOON, || {
        delegation(&server, &a, &b).filter(|d| d["status"] == "running")
    });
    wait_stopped_working(&server, &a);
    server.send_text(&a, "job:ask:Bea:reply:blau");
    wait_for("the correction", SOON, || {
        (corrections(&server) == 1).then_some(())
    });
    assert_eq!(delegations(&server).len(), 1);
    wait_for("Bea to hear it", SOON, || {
        server
            .control(&format!("{b}.tools"))
            .contains("Nachtrag von Primary")
            .then_some(())
    });
    server.wait_idle(&a);
    server.send_text(&a, "job:asknewt:Bea:reply:anderes");
    wait_for("a second job", SOON, || {
        (delegations(&server).len() == 2).then_some(())
    });
}

#[test]
fn a_stop_drops_an_answer_that_already_arrived() {
    let server = ready();
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:askhang:Bea:reply:schnell");
    let arrived = || {
        delegation(&server, &a, &b)
            .filter(|d| d["status"] == "answered" && d["deliveredAt"].is_null())
    };
    wait_for("Bea's answer during the turn", SOON, arrived);
    server.post(&format!("/api/bots/{a}/stop"), json!({}));
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        taskdone(&server, &a).is_empty(),
        "{:?}",
        taskdone(&server, &a)
    );
    assert!(!delegation(&server, &a, &b).unwrap()["deliveredAt"].is_null());
}

#[test]
fn a_group_stop_drops_an_answer_that_already_arrived() {
    let server = ready();
    let a = id(&server.primary());
    let c = id(&server.create_bot("Cem"));
    let b = id(&server.create_bot("Bea"));
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, c]}));
    let g = id(&group.body);
    server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Primary job:askhang:Bea:reply:schnell"}),
    );
    wait_for("Bea's answer during the turn", SOON, || {
        delegation(&server, &a, &b)
            .filter(|d| d["status"] == "answered" && d["deliveredAt"].is_null())
    });
    server.post(&format!("/api/groups/{g}/stop"), json!({}));
    server.wait_idle(&a);
    let posts = group_texts(&server, &g).len();
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        taskdone(&server, &a).is_empty(),
        "{:?}",
        taskdone(&server, &a)
    );
    assert_eq!(group_texts(&server, &g).len(), posts);
}

fn error_line(server: &Server, bot: &str, after: i64) -> Value {
    wait_for("an error line", SOON, || {
        server
            .messages(bot)
            .into_iter()
            .find(|m| m["card"]["kind"] == "error" && m["id"].as_i64().unwrap() > after)
    })
}

#[test]
fn retry_runs_the_failed_turn_again_once() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "job:failonce:say:jetzt-geklappt");
    let line = error_line(&server, &a, 0);
    server.wait_idle(&a);
    let retry = |message: i64| {
        server.post(
            &format!("/api/bots/{a}/retry"),
            json!({"messageId": message}),
        )
    };
    let message = line["id"].as_i64().unwrap();
    assert_eq!(retry(message + 1000).status, 409);
    let ok = retry(message);
    assert_eq!(ok.status, 200, "{ok:?}");
    assert_eq!(ok.body, json!({"ok": true}));
    server.wait_message(&a, "jetzt-geklappt", SOON);
    server.wait_idle(&a);
    let again = retry(message);
    assert_eq!(again.status, 409, "{again:?}");
    assert_eq!(again.body["code"], "retry_not_possible");
}

#[test]
fn retry_takes_only_the_newest_failure_and_reopens_a_routine_run() {
    let server = ready();
    let a = id(&server.primary());
    server.send_text(&a, "job:fail:erster");
    let first = error_line(&server, &a, 0)["id"].as_i64().unwrap();
    server.wait_idle(&a);
    let routine = routine(&server, &a, "job:failonce:say:routine-geliefert");
    let second = error_line(&server, &a, first)["id"].as_i64().unwrap();
    wait_run(&server, &routine, "error");
    server.wait_idle(&a);
    let retry = |message: i64| {
        server.post(
            &format!("/api/bots/{a}/retry"),
            json!({"messageId": message}),
        )
    };
    assert_eq!(retry(first).status, 409);
    assert_eq!(retry(second).status, 200);
    server.wait_message(&a, "routine-geliefert", SOON);
    wait_run(&server, &routine, "done");
}

#[test]
fn no_two_orbis_share_a_name() {
    let server = ready();
    let bea = server.create_bot("Bea");
    let cem = server.create_bot("Cem");
    let taken = |answer: common::Response| {
        assert_eq!(answer.status, 409, "{answer:?}");
        assert_eq!(answer.body["code"], "name_taken", "{answer:?}");
    };
    taken(server.post("/api/bots", json!({"name": " bea ", "harness": "claude"})));
    taken(server.patch(&format!("/api/bots/{}", id(&cem)), json!({"name": "BEA"})));
    let same = server.patch(
        &format!("/api/bots/{}", id(&bea)),
        json!({"name": "Bea", "job": "Neuer Job"}),
    );
    assert_eq!(same.status, 200, "{same:?}");
}

/// First live user test: a question in between while another Orbi works got a second bubble that
/// only said the job was already running there. Prompt wording did not stop it.
#[test]
fn a_question_while_another_orbi_works_gets_one_bubble() {
    let server = ready();
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asknowait:Bea:sleep:8:reply:die-antwort");
    server.wait_idle(&a);
    server.send_text(
        &a,
        "job:saythen:Die_Hauptstadt_ist_Berlin.:Läuft_schon_bei_Bea.",
    );
    server.wait_message(&a, "Berlin.", SOON);
    server.wait_idle(&a);
    let texts: Vec<String> = server
        .messages(&a)
        .iter()
        .filter(|m| m["role"] == "bot")
        .filter_map(|m| m["text"].as_str().map(str::to_string))
        .collect();
    assert!(
        !texts.iter().any(|t| t.contains("Läuft schon")),
        "{texts:?}"
    );
}

/// Waits for a bubble that starts with `text`.
fn wait_said(server: &Server, bot: &str, text: &str) {
    wait_for(format!("the bubble {text}"), SOON, || {
        server
            .messages(bot)
            .iter()
            .any(|m| m["role"] == "bot" && m["text"].as_str().is_some_and(|t| t.starts_with(text)))
            .then_some(())
    });
}

/// The position of each text in the chat of `bot`, to compare what came first.
fn place(server: &Server, bot: &str, text: &str) -> usize {
    server
        .messages(bot)
        .iter()
        .position(|m| m["role"] == "bot" && m["text"].as_str().is_some_and(|t| t.starts_with(text)))
        .unwrap_or_else(|| panic!("{text} is not in the chat: {:?}", server.messages(bot)))
}

#[test]
fn a_message_written_during_a_limit_goes_before_a_waiting_routine() {
    let server = ready();
    let a = id(&server.primary());
    let routine = routine(&server, &a, "job:limit:4:say:alte-aktion");
    server.wait_message(&a, "Limit erreicht", SOON);
    server.send_text(&a, "job:say:nein-nicht-tun");
    wait_said(&server, &a, "alte-aktion");
    server.wait_message(&a, "nein-nicht-tun", SOON);
    assert!(place(&server, &a, "nein-nicht-tun") < place(&server, &a, "alte-aktion"));
    wait_run(&server, &routine, "done");
}

#[test]
fn a_message_written_during_a_limit_goes_before_a_waiting_task_done() {
    let server = ready();
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.write_control("taskdone-limit", "");
    server.write_control("taskdone-say", "");
    server.send_text(&a, "job:asknowait:Bea:reply:die-antwort");
    server.wait_message(&a, "Limit erreicht", SOON);
    server.send_text(&a, "job:say:nein-nicht-tun");
    let old = format!("taskdone-{a}");
    server.wait_message(&a, &old, SOON);
    server.wait_message(&a, "nein-nicht-tun", SOON);
    assert!(place(&server, &a, "nein-nicht-tun") < place(&server, &a, &old));
}

#[test]
fn a_restart_during_a_limit_keeps_the_new_message_first() {
    let mut server = ready();
    let a = id(&server.primary());
    let routine = routine(&server, &a, "job:limit:8:say:alte-aktion");
    server.wait_message(&a, "Limit erreicht", SOON);
    server.send_text(&a, "job:say:nein-nicht-tun");
    server.restart();
    wait_said(&server, &a, "alte-aktion");
    server.wait_message(&a, "nein-nicht-tun", SOON);
    assert!(place(&server, &a, "nein-nicht-tun") < place(&server, &a, "alte-aktion"));
    wait_run(&server, &routine, "done");
}

#[test]
fn two_waiting_turns_make_way_for_a_message_written_during_a_pause() {
    let server = ready();
    let a = id(&server.primary());
    let first = routine(&server, &a, "job:hangonce");
    wait_file(&server, &format!("{a}.hang"));
    let second = routine(&server, &a, "job:say:zweite");
    pause(&server, &a, true);
    wait_stopped_working(&server, &a);
    server.send_text(&a, "job:say:zuerst");
    pause(&server, &a, false);
    server.wait_message(&a, "zuerst", SOON);
    server.wait_message(&a, "zweite", SOON);
    wait_run(&server, &first, "done");
    wait_run(&server, &second, "done");
    assert!(place(&server, &a, "zuerst") < place(&server, &a, "zweite"));
}

/// A reminder that meets the usage limit is named on the line, so the user knows what waits.
#[test]
fn a_routine_that_meets_the_limit_is_named_on_the_line() {
    let server = common::Server::start_ready(30);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let made = server.post(
        &format!("/api/bots/{bot}/routines"),
        serde_json::json!({"name": "Tee", "instruction": "job:limit:60:silent", "cron": "0 0 1 1 *"}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let routine = made.body["id"].as_str().unwrap().to_string();
    let run = server.post(
        &format!("/api/routines/{routine}/run"),
        serde_json::json!({}),
    );
    assert!(run.status < 300, "{run:?}");
    let line = server.wait_message(&bot, "Limit erreicht", std::time::Duration::from_secs(20));
    let text = line["card"]["text"].as_str().unwrap();
    assert!(text.starts_with("„Tee“ geht "), "{line}");
}
