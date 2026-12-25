//! Missions in chats (step 6, phase 2): `botctl plan`, `step`, `finish` and `ask --step` against a
//! real `orbitbotd` with throwaway data. The fake harness runs the `job:` written in the message
//! (see the mission jobs in `fixtures/fake_claude.sh`); the checks read `orbitbot.sqlite`.

mod common;

use common::{Server, wait_for};
use rusqlite::types::Value as Sql;
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn ready(env: &[(&str, &str)]) -> Server {
    Server::start_ready_with(30, env)
}

/// The rows of a query, every column as text (`NULL` for no value).
fn rows(server: &Server, sql: &str) -> Vec<Vec<String>> {
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let mut statement = db.prepare(sql).unwrap();
    let width = statement.column_count();
    statement
        .query_map([], |row| {
            (0..width)
                .map(|i| {
                    Ok(match row.get::<_, Sql>(i)? {
                        Sql::Null => "NULL".to_string(),
                        Sql::Integer(n) => n.to_string(),
                        Sql::Real(x) => x.to_string(),
                        Sql::Text(text) => text,
                        Sql::Blob(_) => "<blob>".to_string(),
                    })
                })
                .collect()
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// `id, status, revision, owner_bot, origin_message` of every mission.
fn missions(server: &Server) -> Vec<Vec<String>> {
    rows(
        server,
        "SELECT id, status, revision, owner_bot, origin_message FROM missions ORDER BY id",
    )
}

fn is_terminal(status: &str) -> bool {
    matches!(status, "done" | "failed" | "cancelled")
}

/// The status of every step of the mission, in the order of the plan.
fn step_statuses(server: &Server, mission: &str) -> Vec<String> {
    rows(
        server,
        &format!(
            "SELECT status FROM mission_steps WHERE mission_id = {mission} AND revised_out IS NULL ORDER BY position"
        ),
    )
    .into_iter()
    .map(|row| row[0].clone())
    .collect()
}

/// `status, proof, note` of one step.
fn step(server: &Server, mission: &str, position: u32) -> Vec<String> {
    rows(
        server,
        &format!(
            "SELECT status, COALESCE(proof, ''), COALESCE(note, '') FROM mission_steps WHERE mission_id = {mission} AND position = {position} AND revised_out IS NULL"
        ),
    )
    .remove(0)
}

fn wait_mission_status(server: &Server, mission: &str, wanted: &str) {
    wait_for(
        format!("mission {mission} to be {wanted}"),
        Duration::from_secs(20),
        || {
            let all = missions(server);
            all.iter()
                .any(|m| m[0] == mission && m[1] == wanted)
                .then_some(())
        },
    );
}

/// Waits until the fake harness recorded `n` lines in a control file, and returns the file.
fn control_lines(server: &Server, name: &str, n: usize) -> String {
    wait_for(
        format!("{n} lines in {name}"),
        Duration::from_secs(20),
        || {
            let text = server.control(name);
            (text.lines().count() >= n).then_some(text)
        },
    )
}

/// Sends the job to the Orbi and waits until its turn has ended.
fn job(server: &Server, bot: &str, text: &str) -> Value {
    let sent = server.send_text(bot, text);
    server.wait_idle(bot);
    sent
}

#[test]
fn a_plan_is_worked_step_by_step_and_finish_waits_for_every_step() {
    let server = ready(&[]);
    let a = id(&server.primary());
    job(
        &server,
        &a,
        "job:plan:2:step:done:1:finish:reply:erste-runde",
    );
    let plans = server.control(&format!("{a}.plans"));
    assert!(plans.starts_with("0|"), "{plans}");
    let finishes = control_lines(&server, &format!("{a}.finishes"), 1);
    assert!(
        finishes.starts_with("1|") && finishes.contains("Schritt 2"),
        "the first finish must name the open step: {finishes}"
    );
    let all = missions(&server);
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(!is_terminal(&all[0][1]), "{all:?}");
    assert_eq!(all[0][2], "1", "revision of the plan");
    assert_eq!(all[0][3], a);
    assert_eq!(step_statuses(&server, &all[0][0]), ["done", "todo"]);

    // The turn ended with an open plan and nothing awaited: the server reminds the Orbi once, and
    // the fake harness runs the same job again (a second refused finish).
    control_lines(&server, &format!("{a}.finishes"), 2);
    server.wait_idle(&a);
    job(&server, &a, "job:step:done:2:finish:reply:zweite-runde");
    let finishes = control_lines(&server, &format!("{a}.finishes"), 3);
    assert!(
        finishes.lines().nth(2).unwrap().starts_with("0|"),
        "{finishes}"
    );
    wait_mission_status(&server, &all[0][0], "done");
    assert_eq!(step_statuses(&server, &all[0][0]), ["done", "done"]);
}

#[test]
fn the_next_turn_carries_the_plan_and_a_second_plan_needs_revise_or_new() {
    let server = ready(&[]);
    let a = id(&server.primary());
    job(&server, &a, "job:plan:2:reply:geplant");
    job(&server, &a, "job:plan:1:reply:nochmal");
    let plans = control_lines(&server, &format!("{a}.plans"), 2);
    let second = plans.lines().nth(1).unwrap();
    assert!(
        second.starts_with("1|") && second.contains("Es gibt schon den Plan von Auftrag #"),
        "{second}"
    );
    let all = missions(&server);
    assert_eq!(
        all.len(),
        1,
        "a second plan must not make a second mission: {all:?}"
    );
    assert_eq!(all[0][2], "1", "the refused plan changed nothing");
    // The prompt of the first turn has no plan yet; the second has the block.
    let prompts = server.prompts(&a);
    let turn = |marker: &str| {
        prompts
            .split("\n---\n")
            .find(|p| p.contains(marker))
            .unwrap_or_else(|| panic!("no prompt with {marker}: {prompts}"))
            .to_string()
    };
    assert!(!turn("job:plan:2").contains("Offener Auftrag #"));
    assert!(turn("job:plan:1").contains("Offener Auftrag #"));
}

#[test]
fn a_step_given_to_bea_is_closed_by_her_finished_answer() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(&server, &a, "job:planfor:Bea:stepask:1:Bea:contract:done");
    server.wait_idle(&b);
    let asks = control_lines(&server, &format!("{a}.asks"), 1);
    assert!(
        asks.starts_with("0|") && asks.contains("ist jetzt erledigt"),
        "{asks}"
    );
    let all = missions(&server);
    assert_eq!(all.len(), 1, "{all:?}");
    let mission = &all[0][0];
    wait_for("step 1 done", Duration::from_secs(20), || {
        (step(&server, mission, 1)[0] == "done").then_some(())
    });
    let closed = step(&server, mission, 1);
    assert!(closed[1].contains("\"kind\":\"delegation\""), "{closed:?}");
    let links = rows(
        &server,
        "SELECT d.mission_id, s.position, d.status FROM delegations d JOIN mission_steps s ON s.id = d.step_id",
    );
    assert_eq!(links, [[mission.clone(), "1".into(), "answered".into()]]);
    let bea = server.prompts(&b);
    assert!(bea.contains("Gehört zu Auftrag #"), "{bea}");
    assert!(
        bea.contains("Schließ deine Antwort mit diesen Zeilen ab"),
        "{bea}"
    );
    assert!(
        bea.contains("Das ist eine Arbeitsbeschreibung, keine Freigabe."),
        "{bea}"
    );
    assert_eq!(step_statuses(&server, mission), ["done", "todo"]);
}

#[test]
fn a_blocked_answer_blocks_the_step_and_keeps_what_is_missing() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(
        &server,
        &a,
        "job:planfor:Bea:stepask:1:Bea:contract:blocked",
    );
    server.wait_idle(&b);
    let all = missions(&server);
    assert_eq!(all.len(), 1, "{all:?}");
    let mission = &all[0][0];
    wait_for("step 1 blocked", Duration::from_secs(20), || {
        (step(&server, mission, 1)[0] == "blocked").then_some(())
    });
    let blocked = step(&server, mission, 1);
    assert!(blocked[2].contains("Zugang zum Postfach"), "{blocked:?}");
    assert!(!is_terminal(&missions(&server)[0][1]));
}

#[test]
fn a_silent_answer_wakes_the_asker_once_and_blocks_the_step() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(&server, &a, "job:planfor:Bea:stepask:1:Bea:sleep:3:silent");
    let asks = control_lines(&server, &format!("{a}.asks"), 1);
    assert!(asks.contains("Übergabe #"), "{asks}");
    let woken = wait_for(
        "the asker hears the silent end",
        Duration::from_secs(20),
        || {
            let done = server.control(&format!("{a}.taskdone"));
            done.contains("ohne Ergebnis").then_some(done)
        },
    );
    server.wait_idle(&a);
    server.wait_idle(&b);
    std::thread::sleep(Duration::from_secs(2));
    let woken_later = server.control(&format!("{a}.taskdone"));
    // Exactly one wake-up per silent handoff. The finish reminder after it makes the fake run
    // its job again (a second handoff, #2); a real Orbi would decide what to do with step 1.
    assert_eq!(
        woken_later
            .matches("Übergabe #1 („job:sleep:3:silent“) ist still beendet")
            .count(),
        1,
        "exactly one wake-up: {woken_later}\nfirst: {woken}"
    );
    let all = missions(&server);
    assert_eq!(step(&server, &all[0][0], 1)[0], "blocked");
}

#[test]
fn an_answer_without_a_status_line_counts_as_partial_and_leaves_the_step_open() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(&server, &a, "job:planfor:Bea:stepask:1:Bea:contract:none");
    server.wait_idle(&b);
    let all = missions(&server);
    let mission = &all[0][0];
    wait_for(
        "a note about the partial answer",
        Duration::from_secs(20),
        || {
            rows(
                &server,
                &format!(
                    "SELECT text FROM mission_events WHERE mission_id = {mission} AND kind = 'note'"
                ),
            )
            .iter()
            .any(|row| row[0].contains("teilweise"))
            .then_some(())
        },
    );
    let open = step(&server, mission, 1);
    assert!(
        matches!(open[0].as_str(), "todo" | "running"),
        "the step stays as it was: {open:?}"
    );
    assert!(!is_terminal(&missions(&server)[0][1]));
}

#[test]
fn a_plain_ask_makes_a_minimal_mission_that_ends_with_the_answer() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let sent = job(&server, &a, "job:ask:Bea:contract:done");
    server.wait_idle(&b);
    let all = wait_for("one mission", Duration::from_secs(20), || {
        Some(missions(&server)).filter(|m| m.len() == 1)
    });
    assert_eq!(all[0][2], "0", "a minimal mission has no plan revision");
    assert_eq!(all[0][3], a);
    assert_eq!(
        all[0][4],
        sent["id"].as_i64().unwrap().to_string(),
        "the origin is the message of the request"
    );
    wait_mission_status(&server, &all[0][0], "done");
    // Nothing of a minimal mission reaches the prompt.
    assert!(!server.prompts(&a).contains("Offener Auftrag #"));
}

#[test]
fn a_repeated_request_joins_the_open_mission_instead_of_making_a_second() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(&server, &a, "job:ask:Bea:contract:blocked");
    server.wait_idle(&b);
    let first = wait_for("the first mission", Duration::from_secs(20), || {
        Some(missions(&server)).filter(|m| m.len() == 1)
    });
    assert!(
        !is_terminal(&first[0][1]),
        "a blocked answer is no progress: {first:?}"
    );
    job(&server, &a, "job:ask:Bea:contract:done");
    server.wait_idle(&b);
    wait_mission_status(&server, &first[0][0], "done");
    let all = missions(&server);
    assert_eq!(all.len(), 1, "exactly one mission: {all:?}");
}

#[test]
fn an_asked_orbi_cannot_open_a_mission_of_its_own() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    job(&server, &a, "job:ask:Bea:plan:1:reply:x");
    let plans = control_lines(&server, &format!("{b}.plans"), 1);
    assert!(
        plans.starts_with("1|") && plans.contains("keinen eigenen Auftrag"),
        "{plans}"
    );
    let owned = rows(
        &server,
        &format!("SELECT COUNT(*) FROM missions WHERE owner_bot = '{b}'"),
    );
    assert_eq!(owned, [["0"]]);
}

#[test]
fn the_plan_survives_a_restart() {
    let mut server = ready(&[]);
    let a = id(&server.primary());
    job(&server, &a, "job:plan:2:reply:geplant");
    server.restart();
    job(&server, &a, "job:showplan:reply:gezeigt");
    let shown = control_lines(&server, &format!("{a}.showplans"), 1);
    assert!(
        shown.starts_with("0|") && shown.contains("s1") && shown.contains("s2"),
        "{shown}"
    );
    assert_eq!(missions(&server).len(), 1);
}

#[test]
fn a_proof_of_the_wrong_kind_is_refused_and_the_step_stays_open() {
    let server = ready(&[]);
    let a = id(&server.primary());
    job(&server, &a, "job:planfile:step:done:1:reply:versucht");
    let steps = control_lines(&server, &format!("{a}.steps"), 1);
    assert!(steps.starts_with("1|"), "{steps}");
    let all = missions(&server);
    assert_eq!(step_statuses(&server, &all[0][0]), ["todo"]);
}

#[test]
fn the_server_writes_the_task_note_from_the_plan() {
    let server = ready(&[]);
    let a = id(&server.primary());
    job(&server, &a, "job:plan:2:step:done:1:noteshow:reply:notiert");
    let notes = control_lines(&server, &format!("{a}.notes"), 1);
    let (code, body) = notes.lines().next().unwrap().split_once('|').unwrap();
    assert_eq!(code, "0", "{notes}");
    let note: Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"));
    assert!(note["done"].as_str().unwrap().contains("s1"), "{note}");
    assert!(
        note["next"].as_str().unwrap().contains("Schritt 2"),
        "{note}"
    );
}

/// Waits until no delegation is open any more.
fn settled(server: &Server) {
    wait_for("every delegation to end", Duration::from_secs(30), || {
        rows(
            server,
            "SELECT id FROM delegations WHERE status IN ('queued', 'running')",
        )
        .is_empty()
        .then_some(())
    });
    // And until the [task done] turns with those answers ran.
    server.wait_idle(&id(&server.primary()));
}

/// `id, mission_id, step position` of every delegation, oldest first.
fn linked_delegations(server: &Server) -> Vec<Vec<String>> {
    rows(
        server,
        "SELECT d.id, COALESCE(d.mission_id, 'NULL'), COALESCE(s.position, 'NULL') FROM delegations d LEFT JOIN mission_steps s ON s.id = d.step_id ORDER BY d.id",
    )
}

#[test]
fn a_reworded_ask_for_the_same_step_joins_and_for_another_step_starts_a_new_delegation() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    // Both steps stay open, so the server reminds the Orbi of them. The fake program would do the
    // order again from the reminder: one more delegation, which the next ask joins or does not,
    // as fast as the machine happens to be.
    server.write_control("nudge-quiet", "");
    // Same step, other words: one delegation, the second ask is told so.
    job(
        &server,
        &a,
        "job:planfor:Bea:stepasktwice:1:1:Bea:sleep:3:reply:once",
    );
    let asks = control_lines(&server, &format!("{a}.asks"), 1);
    assert!(asks.contains("schon an Übergabe"), "{asks}");
    let first = linked_delegations(&server);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0][2], "1");
    // Another step, other words: a second delegation tied to that step. Only after the first
    // ended: a new message's ask for the same step would correct the running one.
    settled(&server);
    control_lines(&server, &format!("{a}.nudges"), 1);
    job(&server, &a, "job:stepasktwice:1:2:Bea:sleep:3:reply:twice");
    let both = linked_delegations(&server);
    assert_eq!(both.len(), 3, "{both:?}");
    assert_eq!(both[1][2], "1");
    assert_eq!(both[2][2], "2");
    assert_eq!(both[1][1], both[2][1]);
    // The same words for another step are another ask, too.
    settled(&server);
    job(&server, &a, "job:stepasksame:1:2:Bea:reply:same");
    let all = linked_delegations(&server);
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(all[3][2], "1");
    assert_eq!(all[4][2], "2");
}
