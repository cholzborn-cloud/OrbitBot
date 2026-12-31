use super::*;
use crate::runner::test_app;

fn seen(first: i64, last: i64) -> Seen {
    let mut seen = Seen::default();
    seen.context(first);
    seen.context(last);
    seen
}

/// A mark whose last run ended just now.
fn ended(mark: Mark) -> Mark {
    Mark { at: 1, ..mark }
}

#[test]
fn a_quick_talk_never_keeps_a_very_long_session_from_its_summary() {
    let pause = |tokens, gave_way| {
        let mark = Mark {
            tokens,
            gave_way,
            ..Mark::default()
        };
        mark.pause()
    };
    assert_eq!(pause(150_000, 0), QUIET[0]);
    assert_eq!(pause(150_000, 9), QUIET[2]);
    assert_eq!(pause(PATIENT_FROM, 0), Duration::ZERO);
    assert_eq!(pause(274_000, 9), Duration::ZERO);
}

#[test]
fn a_new_topic_is_summed_up_much_earlier_than_one_that_goes_on() {
    let long = |tokens, topic| {
        let mark = Mark::default().after(&seen(40_000, tokens), (topic, false));
        ended(mark).is_due(2)
    };
    assert!(!long(119_999, false) && long(120_000, false));
    assert!(!long(59_999, true) && long(60_000, true));
    // A small start: from 50,000 on.
    let small = |tokens| ended(Mark::default().after(&seen(20_000, tokens), (true, false)));
    assert!(!small(49_999).is_due(2) && small(50_000).is_due(2));
}

#[test]
fn the_new_topic_stays_known_until_a_summary() {
    let mark = Mark::default().after(&seen(40_000, 45_000), (true, false));
    assert!(!mark.is_long());
    let mark = mark.after(&seen(46_000, 62_000), (false, false));
    assert!(mark.topic && mark.is_long());
    // The program did it in the middle of the run: it counts from there.
    let mut own = seen(200_000, 268_000);
    own.summed_up();
    own.context(48_000);
    own.context(60_000);
    let mark = mark.after(&own, (false, false));
    assert_eq!(
        (mark.floor, mark.tokens, mark.topic),
        (Some(48_000), 60_000, false)
    );
}

#[test]
fn one_summary_does_not_follow_the_other() {
    // Straight after one the session is large already: only what comes on top counts.
    let mark = Mark::default().after(&seen(110_000, 125_000), (true, false));
    assert!(!mark.is_long());
    assert!(
        mark.after(&seen(126_000, 130_000), (false, false))
            .is_long()
    );
    // It failed at this size: again only when there is more.
    let failed = Mark {
        failed_at: Some(130_000),
        tokens: 149_000,
        floor: Some(40_000),
        ..Mark::default()
    };
    assert!(!failed.is_long());
    assert!(
        Mark {
            tokens: 150_000,
            ..failed
        }
        .is_long()
    );
}

#[test]
fn only_a_session_that_was_just_used_and_ended_well() {
    let mark = Mark {
        tokens: 200_000,
        ..Mark::default()
    };
    assert!(!mark.is_due(5)); // the last run was cut off or failed
    assert!(ended(mark.clone()).is_due(5));
    assert!(!ended(mark).is_due(FRESH + 1));
    let forget = Mark {
        tokens: 41_000,
        forget: true,
        ..Mark::default()
    };
    assert!(ended(forget).is_due(5));
}

#[test]
fn nothing_starts_while_the_orbi_is_held_works_or_has_no_room() {
    let app = test_app();
    let bot = app
        .db
        .create_bot("Orbi", None, "claude", None, None, true)
        .id;
    let mark = Mark {
        harness: "claude".into(),
        ..Mark::default()
    };
    let free = |app: &Arc<App>| app.claim(&bot, &mark).is_some();
    assert!(free(&app) && !app.is_compacting(&bot));
    for hold in [
        |s: &mut BotState| s.paused = true,
        |s: &mut BotState| s.draining = true,
        |s: &mut BotState| s.stopping = 1,
        |s: &mut BotState| s.resetting = true,
        |s: &mut BotState| s.deleting = true,
        |s: &mut BotState| s.limited_until = Some(i64::MAX),
    ] {
        app.with_state(&bot, hold);
        assert!(!free(&app));
        app.state().remove(&bot);
    }
    assert!(app.has_room(&mark));
    let window = |used| crate::limits::Window {
        kind: "session".into(),
        scope: String::new(),
        used_percent: used,
        resets_at: Some(i64::MAX),
        seen_at: crate::db::now(),
    };
    app.note_limit_windows("claude", &[window(89.0)]);
    assert!(app.has_room(&mark));
    app.note_limit_windows("claude", &[window(90.0)]);
    assert!(!app.has_room(&mark));
    app.forget_limit_windows("claude");
    app.mark_auth_failed("claude");
    assert!(!app.has_room(&mark));
}

#[test]
fn the_server_waits_for_the_end_and_a_deletion_ends_it() {
    let app = test_app();
    let bot = app
        .db
        .create_bot("Orbi", None, "claude", None, None, true)
        .id;
    let claim = app.claim(&bot, &Mark::default()).unwrap();
    assert!(!app.is_idle() && app.is_compacting(&bot));
    let it = claim.it.clone();
    let ending = std::thread::spawn(move || {
        while claim.it.abort.borrow().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(claim);
    });
    assert_eq!(
        app.while_idle(&bot, || app.is_compacting(&bot)),
        Some(false)
    );
    ending.join().unwrap();
    assert_eq!(*it.abort.borrow(), Some("stopped"));
    assert!(app.is_idle());
}

/// How often the server ended a program on the Orbi's (Docker) computer, after a newer message cut
/// its turn off once more.
async fn ends_after_a_cut(app: &Arc<App>, bot: &str, dir: &std::path::Path) -> usize {
    app.with_state(bot, |s| s.stopping = 1);
    app.end_cut_run(bot);
    for _ in 0..1000 {
        if app.stopping(bot) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(app.stopping(bot), 0, "its queue goes on");
    let calls = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
    calls.lines().filter(|l| l.contains("run.pid")).count()
}

#[tokio::test]
async fn a_message_that_cuts_off_a_waiting_turn_leaves_the_summary_alone() {
    let (app, bot, dir) = crate::computer_rest::tests::app();
    let claim = app.claim(&bot, &Mark::default()).unwrap();
    assert_eq!(ends_after_a_cut(&app, &bot, &dir).await, 0);
    drop(claim);
    // Without a summary it is the program of the turn.
    assert_eq!(ends_after_a_cut(&app, &bot, &dir).await, 1);
}

#[test]
fn other_programs_are_left_to_themselves() {
    assert!(sums_up("claude"));
    for harness in ["codex", "cursor", "antigravity", "unknown"] {
        assert!(!sums_up(harness), "{harness}");
    }
    assert!(!KEEP.contains('\n'));
}

/// The server's own turn goes on with an order: that order is no answer to a search in it, and
/// "Vergiss, dass ..." is forgotten itself.
#[test]
fn a_turn_that_goes_on_knows_the_message_it_began_with() {
    use crate::sessions::DIRECT;
    let app = test_app();
    let id = app.db.create_bot("A", None, "claude", None, None, false).id;
    let say = |role: &str, text: &str| {
        app.db
            .add_message(&id, role, text, None, false, Some("done"))
            .unwrap()
            .id
    };
    let fact = say("user", "Ich wohne in Regenbogenstadt");
    let order = say("user", "Vergiss, dass ich in Regenbogenstadt wohne");
    let turn = say("event", "Weiter");
    app.pretend_run(&id);
    {
        let mut state = app.state();
        let run = state.get_mut(&id).unwrap().run.as_mut().unwrap();
        (run.turn, run.mac_order) = (turn, Some(order));
    }
    let found = || {
        let hits = app.search_chat(&id, DIRECT, "Regenbogenstadt", None, 8, true);
        let hits = hits.unwrap();
        hits.iter()
            .map(|h| h["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(found(), [fact]);
    app.forget_in_chat(&id, &[fact], &[]).unwrap();
    app.state().get_mut(&id).unwrap().run = None;
    assert!(found().is_empty());
}

#[test]
fn a_chat_that_is_too_large_already_answers_before_it_is_summed_up() {
    let app = test_app();
    let brake = |session| app.may_brake("b", "", session);
    assert!(brake(None)); // a fresh session
    assert!(!brake(Some("s"))); // from before this version: its size is not known
    let mut mark = Mark {
        session: "s".into(),
        tokens: BRAKE_BEGINS - 1,
        ..Mark::default()
    };
    app.save_mark("b", "", &mark);
    assert!(brake(Some("s")) && !brake(Some("other")));
    mark.tokens = BRAKE_BEGINS;
    app.save_mark("b", "", &mark);
    assert!(!brake(Some("s")));
}
