//! Durable delegations between Orbis (`botctl ask`, ADR 14): one test per failure that
//! used to lose, repeat or hang an answer. The fake harness runs the `job:` written in the
//! message (see `run_job` in `fixtures/fake_claude.sh`).

mod common;

use common::{Server, replayed_events, wait_for};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn delegations(server: &Server) -> Vec<Value> {
    server
        .get("/api/delegations?limit=1000")
        .body
        .as_array()
        .unwrap()
        .clone()
}

/// Waits until every delegation has ended and reached its asker, and returns them.
fn wait_settled(server: &Server, timeout: Duration) -> Vec<Value> {
    let deadline = Instant::now() + timeout;
    loop {
        let all = delegations(server);
        let open: Vec<&Value> = all
            .iter()
            .filter(|d| {
                matches!(d["status"].as_str(), Some("queued" | "running"))
                    || d["deliveredAt"].is_null()
            })
            .collect();
        if open.is_empty() {
            return all;
        }
        assert!(
            Instant::now() < deadline,
            "{} of {} delegations did not end or were not delivered: {open:#?}\nOrbis: {:#?}",
            open.len(),
            all.len(),
            server.bots()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until the Orbi's fake harness recorded `n` asks, and returns them.
fn wait_asks(server: &Server, bot: &str, n: usize) -> String {
    wait_for(
        format!("{n} asks of {bot}"),
        Duration::from_secs(20),
        || {
            let asks = server.control(&format!("{bot}.asks"));
            (asks.lines().count() >= n).then_some(asks)
        },
    )
}

fn taskdone(server: &Server, bot: &str) -> String {
    server.control(&format!("{bot}.taskdone"))
}

fn ready(env: &[(&str, &str)]) -> Server {
    Server::start_ready_with(30, env)
}

#[test]
fn a_short_question_to_a_free_orbi_is_answered_in_the_same_turn() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:reply:hallo");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.starts_with("0|hallo"), "{asks}");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["status"], "answered");
    assert_eq!(all[0]["toBot"], b.as_str());
    // Read in the turn: no extra [task done] turn follows.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(taskdone(&server, &a), "");
}

#[test]
fn an_ask_without_waiting_returns_at_once_and_the_answer_comes_later() {
    // `botctl ask --no-wait` lets an Orbi ask several Orbis at the same time (fan-out).
    let server = ready(&[("ASK_WAIT_SECS", "30")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    let started = Instant::now();
    server.send_text(&a, "job:asknowait:Bea:sleep:3:reply:spaeter");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "--no-wait waited: {asks}"
    );
    assert!(
        asks.starts_with("0|") && asks.contains("Übergabe #"),
        "{asks}"
    );
    // The closing text of the turn is a status while Bea still works, not the final answer.
    let closing = wait_for("the closing text", Duration::from_secs(10), || {
        server
            .messages(&a)
            .into_iter()
            .find(|m| m["role"] == "bot" && m["text"] == "asked-0")
    });
    assert_eq!(closing["msgKind"], "interim", "{closing}");
    wait_for("the late answer", Duration::from_secs(20), || {
        taskdone(&server, &a).contains("spaeter").then_some(())
    });
    server.wait_idle(&a);
    assert_eq!(taskdone(&server, &a).matches("[task done]").count(), 1);
}

#[test]
fn the_line_says_when_the_asked_orbi_waits_for_an_approval() {
    // Live test 2026-12-07: Coder waited for a card in its own chat while the asker's line only
    // said "wartet". The line names the open card until it is decided.
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:risky:reply:fertig");
    let approval = wait_for("Bea's approval card", Duration::from_secs(10), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["botId"] == b.as_str() && x["status"] == "pending")
            .cloned()
    });
    let approval_id = approval["id"].as_i64().unwrap();
    let line = |server: &Server| {
        server
            .messages(&a)
            .into_iter()
            .find(|m| m["role"] == "sent")
            .map(|m| m["handoff"].clone())
            .unwrap()
    };
    wait_for("the line names the card", Duration::from_secs(10), || {
        (line(&server)["approval"] == approval_id).then_some(())
    });
    let denied = server.post(
        &format!("/api/approvals/{approval_id}"),
        json!({"decision": "deny"}),
    );
    assert_eq!(denied.status, 200);
    wait_for("the line drops the card", Duration::from_secs(10), || {
        line(&server)["approval"].is_null().then_some(())
    });
    server.wait_idle(&b);
    server.wait_idle(&a);
}

#[test]
fn a_cycle_between_two_or_three_orbis_never_waits_out_the_ask() {
    let server = ready(&[("ASK_WAIT_SECS", "30")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));
    let started = Instant::now();
    // A asks B, and B asks A back while A waits for B.
    server.send_text(&a, "job:ask:Bea:ask:Primary:reply:back");
    wait_for("B's late answer from A", Duration::from_secs(20), || {
        taskdone(&server, &b).contains("back").then_some(())
    });
    // A → B → C → A.
    server.send_text(&a, "job:ask:Bea:ask:Cem:ask:Primary:reply:loop");
    wait_for("C's late answer from A", Duration::from_secs(20), || {
        taskdone(&server, &c).contains("loop").then_some(())
    });
    let all = wait_settled(&server, Duration::from_secs(10));
    assert!(
        started.elapsed() < Duration::from_secs(25),
        "a cycle waited out the ask"
    );
    assert_eq!(all.len(), 5, "{all:#?}");
    for bot in [&a, &b, &c] {
        server.wait_idle(bot);
    }
    // Exactly one [task done] per answer somebody waited for. In the second loop Bea's job
    // waits for Cem's, so Cem's end reaches her as a turn of its own (ADR 14 addendum).
    assert_eq!(taskdone(&server, &b).matches("[task done]").count(), 2);
    assert_eq!(taskdone(&server, &c).matches("[task done]").count(), 1);
}

#[test]
fn stopping_or_deleting_the_asked_orbi_tells_the_asker_once() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));

    server.send_text(&a, "job:ask:Bea:hang");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    assert!(server.control(&format!("{a}.asks")).contains("Übergabe #"));
    let stop = server.post(&format!("/api/bots/{b}/stop"), json!({}));
    assert_eq!(stop.status, 200);
    wait_for(
        "the asker hears about the stop",
        Duration::from_secs(10),
        || taskdone(&server, &a).contains("abgebrochen").then_some(()),
    );
    // A message while that [task done] turn still runs would cut it, and it would run twice.
    server.wait_idle(&a);

    server.send_text(&a, "job:ask:Cem:hang");
    server.wait_control(&format!("{c}.hang"));
    server.wait_idle(&a);
    assert_eq!(server.delete(&format!("/api/bots/{c}")).status, 200);
    wait_for(
        "the asker hears about the deletion",
        Duration::from_secs(10),
        || taskdone(&server, &a).contains("gelöscht").then_some(()),
    );
    let all = wait_settled(&server, Duration::from_secs(10));
    let statuses: Vec<&str> = all.iter().map(|d| d["status"].as_str().unwrap()).collect();
    assert_eq!(statuses, ["failed", "cancelled"]);
    server.wait_idle(&a);
    assert_eq!(taskdone(&server, &a).matches("[task done]").count(), 2);
}

#[test]
fn pausing_the_asked_orbi_ends_its_delegations() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:hang");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    let paused = server.post(&format!("/api/bots/{b}/pause"), json!({"paused": true}));
    assert_eq!(paused.status, 200);
    wait_for(
        "the asker hears about the pause",
        Duration::from_secs(10),
        || taskdone(&server, &a).contains("pausiert").then_some(()),
    );
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all[0]["status"], "cancelled");
}

#[test]
fn stopping_the_asker_cancels_the_whole_chain_below_it_silently() {
    let server = ready(&[("ASK_WAIT_SECS", "30")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));
    // A waits for B, B waits for C, C works.
    server.send_text(&a, "job:ask:Bea:ask:Cem:hang");
    server.wait_control(&format!("{c}.hang"));
    let stop = server.post(&format!("/api/bots/{a}/stop"), json!({}));
    assert_eq!(stop.status, 200);
    for bot in [&a, &b, &c] {
        server.wait_idle(bot);
    }
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|d| d["status"] == "cancelled"), "{all:#?}");
    std::thread::sleep(Duration::from_secs(1));
    // Nobody is woken: the user stopped the whole task.
    for bot in [&a, &b, &c] {
        assert_eq!(taskdone(&server, bot), "", "{bot} was woken");
    }
}

#[test]
fn queued_and_interrupted_delegations_continue_after_a_restart() {
    // Two deliberately blocked workers and the requester returning from its timed wait.
    let mut server = ready(&[("ASK_WAIT_SECS", "1"), ("MAX_CONCURRENT_RUNS", "3")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let c = id(&server.create_bot("Cem"));
    // B is busy with its own work, so A's job waits in B's queue.
    server.send_text(&b, "job:hangonce");
    server.wait_control(&format!("{b}.hang"));
    server.send_text(&a, "job:ask:Bea:reply:later");
    wait_asks(&server, &a, 1);
    server.wait_idle(&a); // a second message would cut the first turn, and its order would run twice
    // C is in the middle of A's second job when the server restarts.
    server.send_text(&a, "job:ask:Cem:hangonce");
    server.wait_control(&format!("{c}.hang"));
    server.wait_idle(&a);
    server.restart();
    wait_for(
        "the queued job is answered after the restart",
        Duration::from_secs(20),
        || taskdone(&server, &a).contains("later").then_some(()),
    );
    wait_for(
        "the interrupted job continues",
        Duration::from_secs(20),
        || taskdone(&server, &a).contains("went-on-").then_some(()),
    );
    let all = wait_settled(&server, Duration::from_secs(10));
    let mut statuses: Vec<&str> = all.iter().map(|d| d["status"].as_str().unwrap()).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, ["answered", "answered"]);
    server.wait_idle(&a);
    assert_eq!(taskdone(&server, &a).matches("[task done]").count(), 2);
    // B's own interrupted order went on once by itself, as background work.
    let prompts = server.prompts(&b);
    assert_eq!(
        prompts
            .matches("Fortsetzung nach einem Serverneustart")
            .count(),
        1
    );
    assert!(prompts.contains("[event]"), "{prompts}");
}

#[test]
fn a_killed_botctl_that_asks_again_gets_the_same_delegation_and_one_turn() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:askkill:Bea:sleep:3:reply:once");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.starts_with("0|once"), "{asks}");
    server.wait_idle(&a);
    server.wait_idle(&b);
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all.len(), 1, "{all:#?}");
    assert_eq!(server.prompts(&b).matches("reply:once").count(), 1);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(
        taskdone(&server, &a),
        "",
        "the retry already had the answer"
    );
}

#[test]
fn asking_the_same_busy_orbi_again_in_other_words_joins_the_open_delegation() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asktwice:Bea:sleep:3:reply:once");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.starts_with("0|"), "{asks}");
    assert!(asks.contains("schon an Übergabe"), "{asks}");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(20));
    assert_eq!(all.len(), 1, "{all:#?}");
    // One job. The other words reach Bea once more (a note, or the short follow-up turn when no
    // tool call took it): that turn quotes them, so "reply:once" may appear a second time.
    let prompts = server.prompts(&b);
    assert_eq!(
        prompts
            .matches("[agent] Primary hat dir geschrieben")
            .count(),
        1
    );
    assert!(prompts.matches("reply:once").count() <= 2, "{prompts}");
    // The answer arrives once.
    let done = wait_for("the [task done] turn", Duration::from_secs(10), || {
        let done = taskdone(&server, &a);
        (!done.is_empty()).then_some(done)
    });
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(taskdone(&server, &a).matches("---").count(), 1, "{done}");
}

#[test]
fn a_joined_ask_returns_at_once_and_the_answer_arrives_once() {
    // The first ask waits 3 s and gives up; the joined second ask must not wait for the
    // answer at 4 s and read it as well.
    let server = ready(&[("ASK_WAIT_SECS", "3")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asktwice:Bea:sleep:4:reply:once");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.contains("schon an Übergabe"), "{asks}");
    assert!(!asks.starts_with("0|once"), "a joined ask waited: {asks}");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(20));
    assert_eq!(all.len(), 1, "{all:#?}");
    wait_for("the [task done] turn", Duration::from_secs(10), || {
        (!taskdone(&server, &a).is_empty()).then_some(())
    });
    std::thread::sleep(Duration::from_secs(1));
    let done = taskdone(&server, &a);
    assert_eq!(done.matches("---").count(), 1, "{done}");
    assert!(done.contains("once"), "{done}");
}

#[test]
fn the_same_ask_twice_at_once_gets_the_answer_in_both() {
    // The second identical ask used to replace the first one's waiter: the first returned at
    // once without the answer.
    let server = ready(&[("ASK_WAIT_SECS", "10")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asksame:Bea:sleep:2:reply:same");
    let asks = wait_asks(&server, &a, 2);
    assert_eq!(asks.matches("0|").count(), 2, "{asks}");
    assert_eq!(
        asks.matches("same").count(),
        2,
        "both asks read the answer: {asks}"
    );
    server.wait_idle(&a);
    assert_eq!(wait_settled(&server, Duration::from_secs(20)).len(), 1);
}

#[test]
fn two_reworded_asks_at_the_same_time_share_one_delegation() {
    let server = ready(&[("ASK_WAIT_SECS", "5")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:askpar:Bea:sleep:2:reply:par");
    let asks = wait_asks(&server, &a, 2);
    assert_eq!(asks.matches("schon an Übergabe").count(), 1, "{asks}");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(20));
    assert_eq!(all.len(), 1, "{all:#?}");
    // One job and one turn. The other words are a note (ADR 14 addendum): in front of her queued
    // turn if it had not started, else at her next tool call; never a second turn.
    let prompts = server.prompts(&b);
    assert_eq!(
        prompts
            .matches("[agent] Primary hat dir geschrieben")
            .count(),
        1,
        "{prompts}"
    );
    assert!(prompts.matches("Nachtrag von").count() <= 1, "{prompts}");
}

#[test]
fn a_limit_pushes_the_deadline_of_the_orbis_delegations_past_it() {
    let day = 24 * 3600 * 1000;
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let start = common_now();
    server.send_text(&a, "job:ask:Bea:limit:3600:reply:spaeter");
    server.wait_message(&b, "Limit erreicht", Duration::from_secs(15));
    server.wait_idle(&a);
    // A new ask while Bea is held counts from the end of the limit, too. `--new`: without it
    // the ask of a new message corrects the job that is already open.
    server.send_text(&a, "job:asknew:Bea:reply:auch-spaeter");
    wait_asks(&server, &a, 2);
    let all = delegations(&server);
    assert_eq!(all.len(), 2, "{all:#?}");
    for d in &all {
        assert!(
            d["deadline"].as_i64().unwrap() >= start + 3_590_000 + day,
            "the deadline is in the database, not only in memory: {d:#?}"
        );
    }
}

#[test]
fn botctl_ask_new_starts_a_second_delegation_while_one_is_open() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asknew:Bea:sleep:2:reply:twice");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.starts_with("0|"), "{asks}");
    assert!(!asks.contains("schon an Übergabe"), "{asks}");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(30));
    assert_eq!(all.len(), 2, "{all:#?}");
}

#[test]
fn a_silent_answer_closes_the_delegation_and_adds_nothing_to_the_chat() {
    let server = ready(&[("ASK_WAIT_SECS", "3")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // Answered late, silently, and the user has only read "asked": the asker hears of it once
    // and may leave it at that.
    server.write_control(&format!("taskdone-text.{a}"), "STILL");
    server.send_text(&a, "job:ask:Bea:sleep:5:noanswer");
    wait_asks(&server, &a, 1);
    wait_settled(&server, Duration::from_secs(10));
    wait_for("the word to the asker", Duration::from_secs(10), || {
        taskdone(&server, &a)
            .contains("still beendet")
            .then_some(())
    });
    server.wait_idle(&a);
    let said = |server: &Server| {
        let all = server.messages(&a);
        let bot = |m: &&Value| m["role"] == "bot" && m["text"] != "";
        all.iter().rfind(bot).unwrap()["text"].clone()
    };
    assert_eq!(said(&server), "asked-0");
    let heard = taskdone(&server, &a);
    // Answered in time, silently: the ask says so.
    server.send_text(&a, "job:ask:Bea:silent");
    wait_asks(&server, &a, 2);
    server.wait_idle(&b);
    let all = wait_settled(&server, Duration::from_secs(10));
    assert!(
        all.iter()
            .all(|d| d["status"] == "answered" && d["reply"] == "")
    );
    let asks = server.control(&format!("{a}.asks"));
    assert!(asks.contains("still beendet"), "{asks}");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(taskdone(&server, &a), heard);
    // `botctl say` in an [agent] turn is the answer, not a bubble in B's chat.
    server.send_text(&a, "job:ask:Bea:say:gesagt");
    let asks = wait_asks(&server, &a, 3);
    assert!(
        asks.lines().last().unwrap().starts_with("0|gesagt"),
        "{asks}"
    );
    assert!(
        !server
            .messages(&b)
            .iter()
            .any(|m| m["role"] == "bot" && m["text"] == "gesagt")
    );
}

/// The bubbles (role `bot`) in an Orbi's own chat since its first job from another Orbi (its
/// `peer` row): the greeting and the first cards before it do not count.
fn bubbles(server: &Server, bot: &str) -> Vec<Value> {
    let messages = server.messages(bot);
    let job = messages
        .iter()
        .position(|m| m["role"] == "peer")
        .expect("a job from another Orbi");
    messages
        .into_iter()
        .skip(job)
        .filter(|m| m["role"] == "bot")
        .collect()
}

/// What the fake harness recorded for each `botctl say --here` of an Orbi ("exit|output").
fn heres(server: &Server, bot: &str) -> Vec<String> {
    server
        .control(&format!("{bot}.heres"))
        .lines()
        .map(String::from)
        .collect()
}

const HERE_ONCE: &str = "0|Nicht gesendet: Den Satz zur Übergabe gibt es nur einmal pro Auftrag";

#[test]
fn say_here_is_a_bubble_in_the_asked_orbis_own_chat_not_the_answer() {
    let server = ready(&[("ASK_WAIT_SECS", "10")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // A second sentence in the same turn posts nothing and stays out of the answer too.
    server.send_text(&a, "job:ask:Bea:here:gefragt:here:nochmal:reply:fertig");
    let asks = wait_asks(&server, &a, 1);
    assert!(asks.lines().last().unwrap().contains("fertig"), "{asks}");
    assert!(
        !asks.contains("gefragt") && !asks.contains("nochmal"),
        "{asks}"
    );
    server.wait_idle(&b);
    let calls = heres(&server, &b);
    assert_eq!(calls.len(), 2, "{calls:#?}");
    assert!(calls[0].starts_with("0|"), "{calls:#?}");
    assert!(calls[1].starts_with(HERE_ONCE), "{calls:#?}");
    // One bubble, marked and linked to its delegation, without a handoff line of its own.
    let d = &delegations(&server)[0];
    let shown = bubbles(&server, &b);
    assert_eq!(shown.len(), 1, "{shown:#?}");
    assert_eq!(shown[0]["text"], "gefragt");
    assert_eq!(shown[0]["msgKind"], "here");
    assert_eq!(shown[0]["delegationId"], d["id"]);
    assert!(shown[0].get("handoff").is_none(), "{}", shown[0]);
    // Outside a delegation `--here` is a plain say in the Orbi's own chat.
    server.send_text(&b, "job:here:direkt:silent");
    server.wait_idle(&b);
    assert!(
        bubbles(&server, &b)
            .iter()
            .any(|m| m["text"] == "direkt" && m["msgKind"] != "here")
    );
}

#[test]
fn say_here_is_once_per_delegation_also_in_the_follow_up_turn_of_a_correction() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // Bea makes no tool call after the correction came, so a follow-up turn of the same
    // delegation brings it. That turn runs the job again, its `--here` included.
    server.send_text(&a, "job:asktwice:Bea:here:gefragt:sleep:3:reply:once");
    server.wait_control(&format!("{a}.asks"));
    let all = wait_settled(&server, Duration::from_secs(30));
    assert_eq!(all.len(), 1, "{all:#?}");
    server.wait_idle(&b);
    let prompts = server.prompts(&b);
    assert_eq!(
        prompts.matches("Nachtrag von Primary").count(),
        1,
        "{prompts}"
    );
    let calls = heres(&server, &b);
    assert_eq!(calls.len(), 2, "{calls:#?}");
    assert!(calls[1].starts_with(HERE_ONCE), "{calls:#?}");
    let shown = bubbles(&server, &b);
    assert_eq!(shown.len(), 1, "{shown:#?}");
    assert_eq!(shown[0]["text"], "gefragt");
}

#[test]
fn say_here_is_once_per_delegation_also_after_a_restart() {
    let mut server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // Bea is in the middle of the job when the server restarts; the resumed turn runs it again.
    server.send_text(&a, "job:ask:Bea:here:gefragt:hangonce");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    server.restart();
    wait_for(
        "the job goes on after the restart",
        Duration::from_secs(20),
        || taskdone(&server, &a).contains("went-on-").then_some(()),
    );
    let calls = heres(&server, &b);
    assert_eq!(calls.len(), 2, "{calls:#?}");
    assert!(calls[1].starts_with(HERE_ONCE), "{calls:#?}");
    let shown = bubbles(&server, &b);
    assert_eq!(shown.len(), 1, "{shown:#?}");
    assert_eq!(shown[0]["text"], "gefragt");
}

#[test]
fn say_here_is_short_and_alone_only_as_the_sentence_of_a_delegation() {
    let server = ready(&[("ASK_WAIT_SECS", "10")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let long = "wort_".repeat(70); // a sentence of 350 characters
    // In a delegation turn: at most 300 characters, never with a file, never as the result.
    server.send_text(
        &a,
        &format!(
            "job:ask:Bea:here:{long}:herewith:file:Datei:herewith:final:Ergebnis:reply:fertig"
        ),
    );
    let asks = wait_asks(&server, &a, 1);
    assert!(asks.lines().last().unwrap().contains("fertig"), "{asks}");
    server.wait_idle(&b);
    let calls = heres(&server, &b);
    assert_eq!(calls.len(), 3, "{calls:#?}");
    assert!(calls[0].starts_with("1|Zu lang"), "{calls:#?}");
    for call in &calls[1..] {
        assert!(
            call.starts_with("1|Nicht gesendet")
                && call.contains("ohne `--file` und ohne `--final`"),
            "{calls:#?}"
        );
    }
    // Nothing reached the chat: no bubble, no file.
    assert!(
        bubbles(&server, &b).is_empty(),
        "{:#?}",
        server.messages(&b)
    );
    // Outside a delegation turn `--here` is a plain say, a long one too.
    server.send_text(&b, &format!("job:here:{long}:silent"));
    server.wait_idle(&b);
    let calls = heres(&server, &b);
    assert_eq!(calls.len(), 4, "{calls:#?}");
    assert!(calls[3].starts_with("0|"), "{calls:#?}");
    let text = long.replace('_', " ");
    assert!(
        bubbles(&server, &b)
            .iter()
            .any(|m| m["text"] == text.trim()),
        "{:#?}",
        server.messages(&b)
    );
}

#[test]
fn a_failure_reaches_the_asker_as_a_failure_not_as_an_answer() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:fail:kaputt");
    let asks = server.wait_control(&format!("{a}.asks"));
    assert!(asks.starts_with("1|"), "{asks}");
    assert!(asks.contains("fehlgeschlagen"), "{asks}");
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all[0]["status"], "failed");
    // Bea's error line offers no "Nochmal versuchen": the server would refuse it, the asker knows.
    let line = wait_for("Bea's error line", Duration::from_secs(10), || {
        server
            .messages(&bea)
            .into_iter()
            .find(|m| m["role"] == "bot" && m["error"] == true)
    });
    assert_eq!(line["card"]["kind"], "error", "{line}");
    assert_eq!(line["card"]["fix"], "", "{line}");
}

#[test]
fn a_late_answer_to_a_question_from_a_group_goes_to_that_group() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let c = id(&server.create_bot("Cem"));
    id(&server.create_bot("Bea"));
    std::fs::write(server.control.join("taskdone-say"), "").unwrap();
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, c]}));
    let g = id(&group.body);
    server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Primary job:ask:Bea:sleep:2:reply:für-die-gruppe"}),
    );
    wait_for(
        "the late answer in the group",
        Duration::from_secs(20),
        || {
            server
                .get(&format!("/api/groups/{g}/messages"))
                .body
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["text"] == format!("taskdone-{a}"))
                .then_some(())
        },
    );
    assert!(
        !server
            .messages(&a)
            .iter()
            .any(|m| m["text"] == format!("taskdone-{a}")),
        "the late answer landed in the direct chat"
    );
    assert!(taskdone(&server, &a).contains("für-die-gruppe"));
}

/// The stop ends the wait of `botctl ask` too: the asker must not use that moment to speak.
#[test]
fn a_stopped_group_hears_nothing_from_a_member_that_waited_for_another_orbi() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let c = id(&server.create_bot("Cem"));
    let b = id(&server.create_bot("Bea"));
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, c]}));
    let g = id(&group.body);
    server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Primary job:ask:Bea:sleep:8:reply:zu-spät"}),
    );
    wait_for("Bea at work", Duration::from_secs(20), || {
        (server.bot(&b)["working"] == true).then_some(())
    });
    let stopped = server.post(&format!("/api/groups/{g}/stop"), json!({}));
    assert_eq!(stopped.status, 200, "{stopped:?}");
    for bot in [&a, &b, &c] {
        server.wait_idle(bot);
    }
    let all = server.get(&format!("/api/groups/{g}/messages")).body;
    let said: Vec<&Value> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["sender"] == json!(a) && m["kind"].is_null())
        .collect();
    assert!(said.is_empty(), "{said:#?}");
}

#[test]
fn chains_and_ping_pong_stop_at_their_limits() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    let names = ["Bea", "Cem", "Dan", "Eva", "Fay"];
    let ids: Vec<String> = names.iter().map(|n| id(&server.create_bot(n))).collect();
    // Depth: A → B → C → D → E is four deep; E may not pass it on to F.
    server.send_text(
        &a,
        "job:ask:Bea:ask:Cem:ask:Dan:ask:Eva:ask:Fay:reply:zu-tief",
    );
    let refused = server.wait_control(&format!("{}.asks", ids[3]));
    assert!(refused.starts_with("1|"), "{refused}");
    assert!(refused.contains("Grenze erreicht"), "{refused}");
    assert!(!server.prompts(&ids[4]).contains("zu-tief"));
    server.wait_idle(&a);
    wait_settled(&server, Duration::from_secs(20));
    // Pair: the same two Orbis ask each other at most six times per task.
    server.send_text(&a, "job:askn:7:Bea");
    let codes = wait_for("seven asks", Duration::from_secs(30), || {
        let codes = server.control(&format!("{a}.askn"));
        (codes.lines().count() == 7).then_some(codes)
    });
    assert_eq!(
        codes.lines().collect::<Vec<_>>(),
        ["0", "0", "0", "0", "0", "0", "1"]
    );
}

/// A small fixed-seed random source, so a failing run can be repeated.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// The delegation number each `[task done]` turn of an Orbi brought.
fn delivered_ids(server: &Server, bot: &str, again: bool) -> Vec<i64> {
    taskdone(server, bot)
        .split("\n---\n")
        // Interrupted by the restart and run again on purpose: not a second delivery.
        .filter(|turn| turn.contains("Fortsetzung nach einer Unterbrechung") == again)
        .filter_map(|turn| {
            let at = turn.find("Übergabe #")? + "Übergabe #".len();
            turn[at..]
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
        .collect()
}

#[test]
fn endurance_six_orbis_three_hundred_delegations_with_cycles_stops_and_a_restart() {
    let mut server = ready(&[("ASK_WAIT_SECS", "2"), ("MAX_CONCURRENT_RUNS", "3")]);
    let names = ["Primary", "Bot1", "Bot2", "Bot3", "Bot4", "Bot5"];
    let mut ids = vec![id(&server.primary())];
    for name in &names[1..] {
        ids.push(id(&server.create_bot(name)));
    }
    let mut dice = Dice(20_261_130);
    // Who was stopped when: their queued [task done] turns are dropped on purpose.
    let mut stopped: Vec<(usize, i64)> = Vec::new();
    let mut restart_at = None;
    let started = Instant::now();
    let mut sent = 0;
    while delegations(&server).len() < 300 {
        assert!(
            started.elapsed() < Duration::from_secs(240),
            "too slow to create 300 delegations"
        );
        for _ in 0..6 {
            let from = dice.below(6);
            let mut other = || {
                let to = dice.below(5);
                names[if to >= from { to + 1 } else { to }]
            };
            let (x, y) = (other(), other());
            let token = format!("t{sent}");
            let job = match dice.below(8) {
                0 => format!("ask:{x}:reply:{token}"),
                1 => format!("ask:{x}:sleep:3:reply:{token}"),
                2 => format!("ask:{x}:ask:{y}:reply:{token}"),
                3 => format!("ask:{x}:ask:{}:reply:{token}", names[from]),
                4 => format!("ask:{x}:silent"),
                5 => format!("ask:{x}:fail:{token}"),
                6 => format!("ask:{x}:say:{token}"),
                _ => format!("ask:{x}:ask:{y}:ask:{}:reply:{token}", names[from]),
            };
            server.send_text(&ids[from], &format!("job:{job}"));
            sent += 1;
        }
        std::thread::sleep(Duration::from_millis(700));
        if sent % 48 == 0 {
            let victim = dice.below(6);
            let at = common_now();
            assert_eq!(
                server
                    .post(&format!("/api/bots/{}/stop", ids[victim]), json!({}))
                    .status,
                200
            );
            stopped.push((victim, at));
        }
        if restart_at.is_none() && delegations(&server).len() >= 150 {
            let down_at = common_now();
            server.restart();
            restart_at = Some((down_at, common_now()));
        }
    }
    assert!(restart_at.is_some());
    // Every delegation ends and reaches its asker, without anything hanging.
    let all = wait_settled(&server, Duration::from_secs(300));
    // Queued [task done] turns do not show as working yet: `wait_idle` asks the database.
    for bot in &ids {
        server.wait_idle(bot);
    }
    let all_after = delegations(&server);
    assert_eq!(all.len(), all_after.len(), "new delegations after settling");
    let mut turns: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for bot in &ids {
        for d in delivered_ids(&server, bot, false) {
            *turns.entry(d).or_default() += 1;
        }
    }
    for bot in &ids {
        for d in delivered_ids(&server, bot, true) {
            turns.entry(d).or_insert(1);
        }
    }
    // Display rows for answers the asker read itself (`botctl ask` waited): no turn on purpose.
    let shown: std::collections::HashSet<i64> = ids
        .iter()
        .flat_map(|bot| {
            server
                .get(&format!("/api/bots/{bot}/messages?limit=500"))
                .body
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|m| {
            m["role"] == "reply" && !m["text"].as_str().unwrap_or("").contains("Übergabe #")
        })
        .filter_map(|m| m["id"].as_i64())
        .collect();
    let mut lost = Vec::new();
    let mut dropped_by_stop = 0;
    let mut statuses: std::collections::BTreeMap<String, usize> = Default::default();
    for d in &all_after {
        *statuses
            .entry(d["status"].as_str().unwrap().to_string())
            .or_default() += 1;
        let n = d["id"].as_i64().unwrap();
        let count = turns.get(&n).copied().unwrap_or(0);
        assert!(count <= 1, "delegation {n} was delivered {count} times");
        let read_by_ask = d["replyMessageId"]
            .as_i64()
            .is_some_and(|m| shown.contains(&m));
        if !d["replyMessageId"].is_null() && count == 0 && !read_by_ask {
            // Fine only if the asker was stopped after it had been answered (stop drops the queue).
            let asker = ids.iter().position(|i| d["fromBot"] == i.as_str()).unwrap();
            let finished = d["finishedAt"].as_i64().unwrap_or(0);
            // Or the job the asker asked for was cancelled: a stop further up drops what
            // arrived for it (ADR 14 addendum).
            let job_cancelled = all_after
                .iter()
                .any(|job| job["id"] == d["parentId"] && job["status"] == "cancelled");
            if job_cancelled
                || stopped
                    .iter()
                    .any(|(who, at)| *who == asker && *at + 2_000 >= finished)
            {
                dropped_by_stop += 1;
            } else {
                lost.push(d.clone());
            }
        }
    }
    assert!(
        lost.is_empty(),
        "answers lost: {lost:#?}, stops {stopped:?}, restart {restart_at:?}"
    );
    println!(
        "endurance: {} delegations {statuses:?}, {} [task done] turns, {dropped_by_stop} dropped by a stop of the asker, {:?}",
        all_after.len(),
        turns.len(),
        started.elapsed()
    );
}

fn common_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[test]
fn a_usage_limit_holds_the_orbi_quietly_and_it_goes_on_after_it_lifts() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:limit:2:reply:nach-dem-limit");
    let line = server.wait_message(&b, "Limit erreicht", Duration::from_secs(15));
    assert_eq!(line["error"], false, "a limit is no error bubble");
    // The delegation stays open and the asker is told once.
    assert!(
        delegations(&server)
            .iter()
            .all(|d| matches!(d["status"].as_str(), Some("queued" | "running")))
    );
    wait_for(
        "the asker hears about the limit",
        Duration::from_secs(10),
        || server.prompts(&a).contains("Nutzungslimit").then_some(()),
    );
    // After the limit (2 s plus a margin) the work goes on and answers the delegation.
    wait_for(
        "the answer after the limit",
        Duration::from_secs(30),
        || {
            taskdone(&server, &a)
                .contains("nach-dem-limit")
                .then_some(())
        },
    );
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all[0]["status"], "answered");
    assert!(
        !server
            .messages(&b)
            .iter()
            .any(|m| m["role"] == "bot" && m["error"] == true),
        "no red bubble"
    );
}

#[test]
fn codex_s_real_usage_limit_message_is_a_limit_not_an_error() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let created = server.post(
        "/api/bots",
        json!({"name": "Cody", "job": "Harmless test worker", "harness": "codex"}),
    );
    assert_eq!(created.status, 201, "{created:?}");
    let c = id(&created.body);
    server.wait_control("codex.prompts");
    server.wait_idle(&c);
    std::fs::write(server.control.join("codex.limit"), "").unwrap();
    server.send_text(&a, "job:ask:Cody:reply:egal");
    // Codex said "try again at 9:30 AM": the server's clock (UTC in tests) is 09:30.
    let line = server.wait_message(&c, "Limit erreicht", Duration::from_secs(15));
    assert_eq!(line["error"], false);
    assert!(
        line["card"]["text"].as_str().unwrap().contains("09:30"),
        "{line}"
    );
    let all = delegations(&server);
    assert_eq!(all.len(), 1);
    assert!(matches!(
        all[0]["status"].as_str(),
        Some("queued" | "running")
    ));
    assert!(
        !server
            .messages(&c)
            .iter()
            .any(|m| m["role"] == "bot" && m["error"] == true),
        "no red bubble"
    );
}

#[test]
fn the_task_note_waits_for_open_delegations_and_delegated_work_has_its_own_note_and_session() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    id(&server.create_bot("Cem"));
    let goal = |bot: &str| server.bot(bot)["task"]["goal"].as_str().map(String::from);
    // B tells its user the result, else it would be asked for it (`owed.rs`).
    server.write_control(&format!("taskdone-text.{b}"), "Alles da.");

    // B starts its own task, hands a part to C and ends its turn: the note stays.
    server.send_text(&b, "job:note:b-main:ask:Cem:sleep:6:reply:teil");
    wait_asks(&server, &b, 1);
    server.wait_idle(&b);
    assert_eq!(goal(&b).as_deref(), Some("b-main"));

    // Meanwhile A gives B a job: it has its own note and session and leaves B's note alone.
    server.send_text(&a, "job:ask:Bea:note:peer-ziel:reply:erledigt");
    let asks = wait_asks(&server, &a, 1);
    assert!(asks.starts_with("0|erledigt"), "{asks}");
    server.wait_idle(&b);
    assert_eq!(goal(&b).as_deref(), Some("b-main"));

    // C's answer comes back; B's task is done and its note goes.
    wait_for("B's [task done]", Duration::from_secs(20), || {
        taskdone(&server, &b).contains("teil").then_some(())
    });
    server.wait_idle(&b);
    wait_for("B's note is cleared", Duration::from_secs(10), || {
        goal(&b).is_none().then_some(())
    });

    // Sessions: first run, own job, A's job, [task done]. Only A's job used another session.
    let sessions: Vec<String> = server
        .control(&format!("{b}.sessions"))
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(sessions.len(), 4, "{sessions:?}");
    assert_eq!(sessions[0], sessions[1]);
    assert_ne!(sessions[2], sessions[0]);
    assert_eq!(sessions[3], sessions[0]);
}

// ---- The handoff line (ADR 23) -------------------------------------------------------------------

/// The `sent` rows of an Orbi's chat, as the user's history shows them.
fn sent_rows(server: &Server, bot: &str) -> Vec<Value> {
    server
        .messages(bot)
        .into_iter()
        .filter(|message| message["role"] == "sent")
        .collect()
}

/// The `sent` row of delegation `id` and its `handoff`.
fn line(server: &Server, bot: &str, id: i64) -> Value {
    sent_rows(server, bot)
        .into_iter()
        .find(|message| message["delegationId"] == id)
        .unwrap_or_else(|| panic!("no handoff line for delegation {id}"))
}

#[test]
fn one_handoff_line_per_delegation_even_on_retry_and_join() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    // The same ask again (a retry, another sentence) finds the same delegation.
    server.send_text(
        &a,
        "job:asksay2:Ich_frage_Bea.:Anderer_Satz.:Bea:reply:eins",
    );
    server.wait_idle(&a);
    // Reworded while the first still runs: it joins the open one.
    server.send_text(&a, "job:asktwice:Bea:sleep:3:reply:zwei");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(15));
    let rows = sent_rows(&server, &a);
    assert_eq!(all.len(), rows.len(), "{all:#?}\n{rows:#?}");
    for d in &all {
        let own: Vec<&Value> = rows
            .iter()
            .filter(|row| row["delegationId"] == d["id"])
            .collect();
        assert_eq!(own.len(), 1, "delegation {}: {rows:#?}", d["id"]);
    }
    let first = all.iter().min_by_key(|d| d["id"].as_i64()).unwrap();
    assert_eq!(
        first["say"], "Ich frage Bea.",
        "the retry's sentence is not stored"
    );
}

#[test]
fn a_fast_answer_read_by_ask_is_on_the_line() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asksay:Ich_frage_Bea.:Bea:reply:hallo-zurueck");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    let d = all[0]["id"].as_i64().unwrap();
    // The asker read the answer in its own turn: one display row for the "Nachricht von" line,
    // linked to the handoff, and no [task done] turn.
    let replies: Vec<_> = server
        .messages(&a)
        .into_iter()
        .filter(|m| m["role"] == "reply")
        .collect();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0]["delegationId"], d);
    let handoff = &line(&server, &a, d)["handoff"];
    assert_eq!(handoff["state"], "replied", "{handoff}");
    assert_eq!(handoff["reply"], "hallo-zurueck");
    assert_eq!(handoff["say"], "Ich frage Bea.");
    assert_eq!(handoff["id"], d);
}

#[test]
fn the_line_lists_the_files_the_worker_showed() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:asksay:Ich_frage_Bea.:Bea:sayfile:fix.diff");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    let d = all[0]["id"].as_i64().unwrap();
    let files = line(&server, &a, d)["handoff"]["files"].clone();
    // The diff Bea made is a card inside the opened line.
    assert_eq!(files[0]["name"], "fix.diff", "{files}");
    assert_eq!(files[0]["mediaType"], "text/x-diff", "{files}");
}

/// B006 and B016: Bea still made a private table for the user while Ava's job waited for her. The
/// table went along with Ava's job, and its line named a card of the user's own order.
#[test]
fn what_the_user_asked_for_meanwhile_stays_out_of_the_job() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&b, "job:sleep:3:risky:sayfile:privat.csv");
    wait_for("Bea to work", Duration::from_secs(10), || {
        (server.bot(&b)["working"] == true).then_some(())
    });
    server.send_text(&a, "job:asknowait:Bea:sayfile:fuer-ava.diff");
    let approval = wait_for(
        "the card of the user's order",
        Duration::from_secs(15),
        || {
            let all = server.get("/api/approvals").body;
            let card = all.as_array()?.iter().find(|x| x["status"] == "pending")?;
            card["id"].as_i64()
        },
    );
    let d = delegations(&server)[0]["id"].as_i64().unwrap();
    assert!(
        line(&server, &a, d)["handoff"]["approval"].is_null(),
        "a card of the user's own order"
    );
    server.post(
        &format!("/api/approvals/{approval}"),
        json!({"decision": "deny"}),
    );
    wait_settled(&server, Duration::from_secs(20));
    server.wait_idle(&a);
    let names = |files: &Value| -> Vec<String> {
        let list = files.as_array().unwrap().iter();
        list.map(|f| f["name"].as_str().unwrap().to_string())
            .collect()
    };
    let files = line(&server, &a, d)["handoff"]["files"].clone();
    assert_eq!(names(&files), ["fuer-ava.diff"]);
    let pair = server.get(&format!("/api/pairs/{a}/{b}")).body;
    assert_eq!(names(&pair["handoffs"][0]["files"]), ["fuer-ava.diff"]);
    // The user got the table all the same.
    let table = server.messages(&b).into_iter().find(|m| {
        m["attachments"]
            .as_array()
            .is_some_and(|f| f.iter().any(|f| f["name"] == "privat.csv"))
    });
    assert!(table.is_some());
}

#[test]
fn a_late_answer_links_its_reply_row() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:sleep:3:reply:spaet");
    wait_for("the late answer", Duration::from_secs(20), || {
        server
            .messages(&a)
            .into_iter()
            .find(|m| m["role"] == "reply")
    });
    let d = wait_settled(&server, Duration::from_secs(10))[0]["id"]
        .as_i64()
        .unwrap();
    let reply = server
        .messages(&a)
        .into_iter()
        .find(|m| m["role"] == "reply")
        .unwrap();
    assert_eq!(reply["delegationId"], d);
    assert_eq!(line(&server, &a, d)["handoff"]["state"], "replied");
}

#[test]
fn silent_failed_and_stopped_lines_give_a_reason() {
    let server = ready(&[("ASK_WAIT_SECS", "2")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:silent");
    server.wait_idle(&a);
    server.send_text(&a, "job:ask:Bea:fail:kaputt");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    // Newest first.
    let state_of = |n: usize| {
        let d = all[all.len() - 1 - n]["id"].as_i64().unwrap();
        line(&server, &a, d)["handoff"].clone()
    };
    let quiet = state_of(0);
    assert_eq!(quiet["state"], "quiet", "{quiet}");
    assert!(quiet["reply"].is_null() && quiet["reason"].as_str().unwrap().contains("Bea"));
    let failed = state_of(1);
    assert_eq!(failed["state"], "failed", "{failed}");
    assert!(
        failed["reason"].as_str().unwrap().contains("kaputt"),
        "{failed}"
    );

    server.send_text(&a, "job:ask:Bea:hang");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    let hung = wait_for("the open delegation", Duration::from_secs(10), || {
        delegations(&server)
            .into_iter()
            .find(|d| matches!(d["status"].as_str(), Some("queued" | "running")))
    });
    let open = line(&server, &a, hung["id"].as_i64().unwrap());
    assert!(matches!(
        open["handoff"]["state"].as_str(),
        Some("asked" | "working")
    ));
    assert!(open["handoff"]["reason"].is_null());
    assert_eq!(
        server
            .post(&format!("/api/bots/{b}/stop"), json!({}))
            .status,
        200
    );
    let stopped = wait_for("the stopped line", Duration::from_secs(10), || {
        let row = line(&server, &a, hung["id"].as_i64().unwrap());
        (row["handoff"]["state"] == "stopped").then_some(row)
    });
    assert!(
        stopped["handoff"]["reason"]
            .as_str()
            .unwrap()
            .contains("Bea")
    );
}

#[test]
fn the_line_is_pushed_again_on_every_state_change() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:sleep:2:reply:fertig-jetzt");
    server.wait_idle(&a);
    let d = wait_settled(&server, Duration::from_secs(10))[0]["id"]
        .as_i64()
        .unwrap();
    // Both lines change, one event after the other.
    let events = wait_for("both lines", Duration::from_secs(20), || {
        let events = replayed_events(&server, "\"state\":\"replied\"");
        let done = |role: &str| {
            events.iter().any(|e| {
                e["message"]["role"] == role && e["message"]["handoff"]["state"] == "replied"
            })
        };
        (done("sent") && done("peer")).then_some(events)
    });
    let states: Vec<String> = events
        .iter()
        .filter(|e| e["type"] == "message" && e["message"]["role"] == "sent")
        .filter(|e| e["message"]["delegationId"] == d)
        .map(|e| {
            e["message"]["handoff"]["state"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    // Asked, then working, then answered: the same row, new state each time. No new event type.
    let mut it = states.iter();
    for want in ["asked", "working", "replied"] {
        assert!(it.any(|s| s == want), "{want} missing in {states:?}");
    }
    let last = events
        .iter()
        .rfind(|e| {
            e["type"] == "message"
                && e["message"]["role"] == "peer"
                && e["message"]["delegationId"] == d
        })
        .unwrap();
    assert_eq!(last["message"]["handoff"]["state"], "replied");
}

#[test]
fn brief_and_reply_never_show_frame_or_file_list() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    // A step of a plan: the server appends the answer-format frame to the text the Orbi gets.
    server.send_text(&a, "job:plan:1:stepask:1:Bea:reply:fertig");
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    let d = all[0]["id"].as_i64().unwrap();
    assert!(
        all[0]["brief"]
            .as_str()
            .unwrap()
            .contains("Schließ deine Antwort"),
        "the stored brief keeps its frame: {}",
        all[0]["brief"]
    );
    let shown = line(&server, &a, d);
    let text = shown["handoff"].to_string();
    for forbidden in ["Schließ deine Antwort", "Dateien von", "Ziel des Auftrags"] {
        assert!(!text.contains(forbidden), "{forbidden:?} in {text}");
    }
    assert!(
        shown["handoff"]["brief"]
            .as_str()
            .unwrap()
            .starts_with("job:reply:fertig"),
        "{}",
        shown["handoff"]["brief"]
    );
    assert!(!shown["handoff"]["brief"].as_str().unwrap().contains("---"));
}

#[test]
fn say_is_stored_masked_and_not_part_of_the_key() {
    let server = ready(&[("ASK_WAIT_SECS", "20")]);
    let a = id(&server.primary());
    id(&server.create_bot("Bea"));
    let secret = "geheimes-passwort-xyz";
    let created = server.post(
        "/api/secrets",
        json!({"name":"mail","kind":"login","values":{"username":"u","password":secret}}),
    );
    assert_eq!(created.status, 201, "{created:?}");
    server.send_text(&a, &format!("job:asksay:{secret}:Bea:reply:ok"));
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    assert_eq!(all.len(), 1);
    assert!(
        !all[0]["say"].to_string().contains(secret),
        "{}",
        all[0]["say"]
    );
    assert!(
        !server
            .messages(&a)
            .iter()
            .any(|m| m.to_string().contains(secret))
    );
    // Another sentence for the same job is the same ask (see the retry test), and 400 characters is the limit,
    // with "…" where it was cut.
    server.send_text(
        &a,
        &format!("job:asksay:{}:Bea:reply:lang", "x".repeat(500)),
    );
    server.wait_idle(&a);
    let all = wait_settled(&server, Duration::from_secs(10));
    let long = all
        .iter()
        .find(|d| d["brief"].as_str().unwrap().contains("lang"))
        .unwrap();
    assert_eq!(
        long["say"].as_str().unwrap(),
        format!("{}…", "x".repeat(400))
    );
}

#[test]
fn preview_never_shows_a_brief() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = server.primary();
    let b = id(&server.create_bot("Bea"));
    server.send_text(&id(&a), "job:ask:Bea:hang");
    server.wait_control(&format!("{b}.hang"));
    let preview = server.bot(&b)["preview"].as_str().unwrap().to_string();
    assert_eq!(
        preview,
        format!("Auftrag von {}", a["name"].as_str().unwrap())
    );
    assert!(!preview.contains("job:hang"));
}

// ---- A middle Orbi that waits for a delegation of its own ----------------------------------------

/// Primary asks Bea for `job` without waiting; Bea and Cem exist.
fn chain(server: &Server, job: &str) -> (String, String, String) {
    let a = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    let cem = id(&server.create_bot("Cem"));
    server.send_text(&a, &format!("job:asknowait:Bea:{job}"));
    (a, bea, cem)
}

#[test]
fn a_silent_follow_up_turn_answers_with_what_the_first_turn_had() {
    let server = ready(&[]);
    let (a, _, _) = chain(&server, "sayask:Zwischen_stand:Cem:sleep:2:reply:von-cem");
    wait_settled(&server, Duration::from_secs(45));
    wait_for(
        "the [task done] of Primary",
        Duration::from_secs(30),
        || {
            taskdone(&server, &a)
                .contains("Zwischen stand")
                .then_some(())
        },
    );
}

#[test]
fn a_failing_follow_up_turn_keeps_what_the_first_turn_had() {
    let server = ready(&[]);
    let a = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    server.create_bot("Cem");
    server.write_control(&format!("taskdone-fail.{bea}"), "");
    server.send_text(
        &a,
        "job:asknowait:Bea:sayask:Zwischen_stand:Cem:sleep:2:reply:von-cem",
    );
    wait_for(
        "the [task done] of Primary",
        Duration::from_secs(45),
        || {
            let all = taskdone(&server, &a);
            (all.contains("nicht weitergekommen") && all.contains("Zwischen stand")).then_some(())
        },
    );
}

#[test]
fn stopping_a_waiting_orbi_keeps_what_it_had() {
    let server = ready(&[]);
    let (a, bea, cem) = chain(&server, "sayask:Zwischen_stand:Cem:sleep:30:reply:x");
    wait_chain_waits(&server, &bea, &cem);
    server.post(&format!("/api/bots/{bea}/stop"), json!({}));
    wait_for(
        "the [task done] of Primary",
        Duration::from_secs(30),
        || {
            let all = taskdone(&server, &a);
            (all.contains("wurde gestoppt") && all.contains("Zwischen stand")).then_some(())
        },
    );
}

/// `wait_settled` once both jobs of the chain exist.
fn settled_chain(server: &Server) -> Vec<Value> {
    wait_for("both jobs", Duration::from_secs(30), || {
        (delegations(server).len() == 2).then_some(())
    });
    wait_settled(server, Duration::from_secs(45))
}

/// Waits until Bea has asked Cem and its own turn is over.
fn wait_chain_waits(server: &Server, bea: &str, cem: &str) {
    wait_for("Bea to wait for Cem", Duration::from_secs(30), || {
        (delegations(server).iter().any(|d| d["toBot"] == *cem)
            && server.bot(bea)["working"] == false)
            .then_some(())
    });
    // `working` ends a moment before the server has kept what Bea said in that turn.
    std::thread::sleep(Duration::from_millis(500));
}

#[test]
fn files_of_the_first_turn_stay_on_the_handoff_line() {
    let server = ready(&[]);
    let (a, _, _) = chain(&server, "filesayask:Hier:Cem:sleep:2:reply:von-cem");
    let done = settled_chain(&server);
    let outer = done.iter().find(|d| d["fromBot"] == a.as_str()).unwrap();
    let shown = line(&server, &a, outer["id"].as_i64().unwrap());
    assert!(shown.to_string().contains("beleg.txt"), "{shown}");
}

#[test]
fn a_correction_reaches_an_orbi_that_only_waits_for_another() {
    let server = ready(&[]);
    let (a, bea, cem) = chain(&server, "asknowait:Cem:sleep:40:reply:x");
    wait_chain_waits(&server, &bea, &cem);
    server.send_text(&a, "job:asknowait:Bea:nimm-blau");
    wait_for(
        "Bea to hear the correction",
        Duration::from_secs(20),
        || server.prompts(&bea).contains("nimm-blau").then_some(()),
    );
    server.wait_idle(&bea);
    let all = delegations(&server);
    let outer: Vec<&Value> = all.iter().filter(|d| d["toBot"] == bea.as_str()).collect();
    assert_eq!(outer.len(), 1, "{all:?}");
    assert!(
        matches!(outer[0]["status"].as_str(), Some("queued" | "running")),
        "it still waits for Cem: {outer:?}"
    );
    let heard = server
        .prompts(&bea)
        .split("\n---\n")
        .filter(|p| p.contains("nimm-blau"))
        .count();
    assert_eq!(heard, 1);
}

#[test]
fn a_question_of_the_user_does_not_join_the_job_of_a_routine() {
    let server = ready(&[]);
    let a = id(&server.primary());
    let bea = id(&server.create_bot("Bea"));
    let made = server.post(
        &format!("/api/bots/{a}/routines"),
        json!({"name": "Morgen", "instruction": "job:asknowait:Bea:sleep:8:reply:morgenbericht", "cron": "0 0 1 1 *"}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let run = server.post(&format!("/api/routines/{}/run", id(&made.body)), json!({}));
    assert!(run.status < 300, "{run:?}");
    wait_for("the routine's job", Duration::from_secs(30), || {
        (delegations(&server).len() == 1).then_some(())
    });
    server.wait_idle(&a);
    server.send_text(&a, "job:asknowait:Bea:reply:andere-frage");
    wait_for("a job of its own", Duration::from_secs(30), || {
        (delegations(&server)
            .iter()
            .filter(|d| d["toBot"] == bea.as_str())
            .count()
            == 2)
            .then_some(())
    });
}

/// Bea works on a job of the main Orbi and hangs in the middle of it.
fn working_for_another(server: &Server) -> (String, String) {
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(&a, "job:ask:Bea:hangonce");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    (a, b)
}

fn take_over(server: &Server, bot: &str, on: bool) {
    let path = format!("/api/bots/{bot}/takeover");
    assert_eq!(server.post(&path, json!({ "on": on })).status, 200);
}

#[test]
fn a_takeover_keeps_the_job_of_another_orbi_and_it_goes_on_afterwards() {
    // With and without a pause between the two taps.
    for wait in [1500, 0] {
        let server = ready(&[("ASK_WAIT_SECS", "1")]);
        let (a, b) = working_for_another(&server);
        take_over(&server, &b, true);
        std::thread::sleep(Duration::from_millis(wait));
        let status = delegations(&server)[0]["status"].clone();
        assert!(status == "running" || status == "queued", "{status}");
        take_over(&server, &b, false);
        let all = wait_settled(&server, Duration::from_secs(20));
        assert_eq!(all[0]["status"], "answered", "{all:#?}");
        server.wait_idle(&a);
        assert!(taskdone(&server, &a).contains("went-on-"));
        // Only the job went on: no turn of the direct chat, no second one of the job.
        assert_eq!(server.prompts(&b).matches("[agent]").count(), 2);
        assert!(!server.prompts(&b).contains("[event]"));
    }
}

#[test]
fn a_stop_during_a_takeover_ends_the_job_of_another_orbi() {
    let server = ready(&[("ASK_WAIT_SECS", "1")]);
    let (_, b) = working_for_another(&server);
    take_over(&server, &b, true);
    std::thread::sleep(Duration::from_millis(1000));
    let stopped = server.post(&format!("/api/bots/{b}/stop"), json!({}));
    assert_eq!(stopped.status, 200, "{stopped:?}");
    take_over(&server, &b, false);
    let all = wait_settled(&server, Duration::from_secs(20));
    assert_ne!(all[0]["status"], "answered", "{all:#?}");
    assert!(!server.prompts(&b).contains("went-on-"));
}

#[test]
fn a_restart_during_a_takeover_keeps_the_job_of_another_orbi() {
    let mut server = ready(&[("ASK_WAIT_SECS", "1")]);
    let (a, b) = working_for_another(&server);
    take_over(&server, &b, true);
    std::thread::sleep(Duration::from_millis(1000));
    server.restart();
    take_over(&server, &b, false);
    let all = wait_settled(&server, Duration::from_secs(20));
    assert_eq!(all[0]["status"], "answered", "{all:#?}");
    server.wait_idle(&a);
    assert!(taskdone(&server, &a).contains("went-on-"));
}

#[test]
fn a_correction_heard_before_a_restart_is_told_again() {
    let mut server = ready(&[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    // Bea hears the correction with a tool call, then hangs.
    server.send_text(&a, "job:asktwice:Bea:sleep:4:tool:hangonce");
    server.wait_control(&format!("{b}.hang"));
    server.wait_idle(&a);
    let before = server.prompts(&b).len();
    server.restart();
    wait_settled(&server, Duration::from_secs(30));
    let after = server.prompts(&b)[before..].to_string();
    assert!(
        after.contains("other-words"),
        "the correction is gone: {after}"
    );
    assert!(after.contains("tool:hangonce"), "the job is gone: {after}");
}

#[test]
fn codex_hears_changed_instructions_of_the_user_once_in_a_running_session() {
    let server = ready(&[]);
    let bin = server.root.join("bin/codex");
    std::fs::write(&bin, include_str!("fixtures/fake_codex.sh")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let created = server.post(
        "/api/bots",
        json!({"name": "Cody", "job": "Harmless test worker", "harness": "codex"}),
    );
    let c = id(&created.body);
    server.wait_control("codex.prompts");
    server.wait_idle(&c);
    let turn = |text: &str| {
        let before = server.control("codex.prompts").len();
        server.send_text(&c, text);
        wait_for("the turn of Cody", Duration::from_secs(15), || {
            let turn = server.control("codex.prompts")[before..].to_string();
            turn.contains(text).then_some(turn)
        })
    };
    let set = |text: &str| {
        let saved = server.request("PUT", "/api/instructions", Some(json!({ "text": text })));
        assert_eq!(saved.status, 200, "{saved:?}");
    };
    let done = || server.wait_idle(&c);
    assert!(!turn("eins").contains("igene Anweisungen"));
    done();
    set("Antworte in Reimen.");
    let changed = turn("zwei");
    assert!(changed.contains("Antworte in Reimen."), "{changed}");
    assert!(
        changed.contains("ersetzt alle früher genannten"),
        "{changed}"
    );
    done();
    assert!(!turn("drei").contains("Reimen"), "told once is enough");
    done();
    set("");
    let gone = turn("vier");
    assert!(
        gone.contains("gilt nicht mehr") && !gone.contains("Reimen"),
        "{gone}"
    );
}
