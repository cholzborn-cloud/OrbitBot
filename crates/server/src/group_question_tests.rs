use super::super::{RunEnd, test_app, tests::idle_run};
use super::*;
use crate::db::Bot;

/// A group whose turns stay in the queue, and the first round of `text`.
fn asked(names: &[&str], text: &str) -> (Arc<App>, String, Vec<Bot>, i64) {
    let app = test_app();
    let bots: Vec<Bot> = (names.iter().enumerate())
        .map(|(n, name)| app.db.create_bot(name, None, "claude", None, None, n == 0))
        .collect();
    for bot in &bots {
        app.state().entry(bot.id.clone()).or_default().draining = true;
    }
    let ids: Vec<String> = bots.iter().map(|b| b.id.clone()).collect();
    let group = app.db.save_group(None, Some("Team"), Some(&ids)).unwrap();
    let root = app.post_to_group(&group, None, text, None, &[]).unwrap().id;
    for bot in &bots {
        works(&app, &group, bot, root);
    }
    (app, group, bots, root)
}

/// The Orbi works on its newest turn of `root`, if it has one.
fn works(app: &Arc<App>, group: &str, bot: &Bot, root: i64) {
    let turns = app.db.group_turns(root);
    let Some(turn) = turns.iter().rfind(|t| t.bot_id == bot.id) else {
        return;
    };
    let mut run = idle_run();
    (run.turn, run.group) = (turn.id, Some(group.to_owned()));
    app.state().entry(bot.id.clone()).or_default().run = Some(run);
}

/// Its turn ends, and the group looks who comes next.
fn ends(app: &Arc<App>, bot: &Bot, root: i64) {
    let turn = app.state().get_mut(&bot.id).unwrap().run.take().unwrap();
    app.db.set_status(turn.turn, "done").unwrap();
    let turn = app.db.message(turn.turn).unwrap();
    assert_eq!(turn.card.as_ref().unwrap()["groupMessageId"], root);
    let _round = app.lock_group_rounds();
    app.next_group_round(&turn, &RunEnd::default());
}

fn card(question: &str) -> Vec<Value> {
    vec![
        json!({"kind": "question", "question": question, "options": ["Blau", "Grün"],
        "allowCustom": true, "allowSkip": true}),
    ]
}

fn whys(app: &App, root: i64, after: usize) -> Vec<(String, Value)> {
    let turns = app.db.group_turns(root).into_iter().skip(after);
    turns
        .map(|t| (t.bot_id, t.card.unwrap()["why"].clone()))
        .collect()
}

fn pick(id: i64, option: usize) -> Vec<Value> {
    vec![json!({"messageId": id, "option": option})]
}

#[tokio::test]
async fn a_tap_wakes_only_the_asker_and_the_round_goes_on_after_it() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], "Orbi: Flyer. Milo: Text dazu.");
    let (orbi, milo) = (&bots[0], &bots[1]);
    app.post_group(
        &milo.id,
        &group,
        "Der Text steht.",
        &[],
        Some("final"),
        None,
    );
    let ids = app
        .ask_in_group(&orbi.id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    ends(&app, milo, root);
    ends(&app, orbi, root);
    // Nobody reacts to the card, sums up or is reminded while the user decides.
    assert_eq!(whys(&app, root, 2), []);

    let told = app
        .answer_in_group(&group, &pick(ids[0], 1), Some("k.1"))
        .unwrap();
    assert_eq!(told.text, "Welche Farbe?\n→ Grün");
    assert_eq!(whys(&app, root, 2), [(orbi.id.clone(), json!("answer"))]);
    let turn = app.db.group_turns(root).pop().unwrap();
    // Only the user's own words are the turn's text: a tapped answer waives no approval.
    assert_eq!(turn.text, "Orbi: Flyer. Milo: Text dazu.");
    let prompt = app.group_prompt(&turn).unwrap();
    assert!(
        prompt.ends_with("Antwort auf deine Fragekarte:\nWelche Farbe?\n→ Grün"),
        "{prompt}"
    );
    assert!(prompt.contains("[Milo]: Der Text steht."), "{prompt}");
    // The same send again finds its turn, another answer comes too late.
    assert!(
        app.answer_in_group(&group, &pick(ids[0], 1), Some("k.1"))
            .is_ok()
    );
    let late = app.answer_in_group(&group, &pick(ids[0], 0), Some("k.2"));
    assert_eq!(late.err().unwrap().code, "already_answered");
    assert_eq!(app.db.group_turns(root).len(), 3);

    // Its answer comes on top of what it wrote before, and Milo may react to it.
    works(&app, &group, orbi, root);
    app.post_group(
        &orbi.id,
        &group,
        "Der Flyer ist grün.",
        &[],
        Some("final"),
        None,
    );
    ends(&app, orbi, root);
    let next = whys(&app, root, 3);
    assert_eq!(next, [(milo.id.clone(), json!("others"))]);
    let turn = app.db.group_turns(root).pop().unwrap();
    let prompt = app.group_prompt(&turn).unwrap();
    assert!(
        prompt.contains("(Auswahl: Blau / Grün): Welche Farbe?\n→ Grün"),
        "{prompt}"
    );
}

#[tokio::test]
async fn the_same_question_stands_once_and_another_one_beside_it() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], "Orbi: Flyer. Milo: Plakat.");
    let (orbi, milo) = (&bots[0], &bots[1]);
    // At the same moment.
    let (a, b) = tokio::join!(
        app.ask_in_group(&orbi.id, &group, card("Welche Farbe?")),
        app.ask_in_group(&milo.id, &group, card("welche  Farbe")),
    );
    assert!(a.is_ok());
    let refused = b.unwrap_err();
    assert_eq!(refused.code, "job_check");
    assert!(refused.error.contains("steht schon"), "{}", refused.error);
    assert_eq!(app.open_questions(&group).len(), 1);
    // Other words: it hears of the open one once and decides. The same words never pass.
    let other = app
        .ask_in_group(&milo.id, &group, card("Wie groß wird das Plakat?"))
        .await;
    assert!(other.unwrap_err().error.contains("„Welche Farbe?“"));
    let same = app
        .ask_in_group(&milo.id, &group, card("Welche Farbe?"))
        .await;
    assert!(same.is_err());
    let other = app
        .ask_in_group(&milo.id, &group, card("Wie groß wird das Plakat?"))
        .await
        .unwrap();
    // Answering one leaves the other.
    let first = a.unwrap();
    app.answer_in_group(&group, &pick(first[0], 0), None)
        .unwrap();
    let open: Vec<i64> = app.open_questions(&group).iter().map(|m| m.id).collect();
    assert_eq!(open, other);
    assert_eq!(whys(&app, root, 2), [(orbi.id.clone(), json!("answer"))]);
    // One send answers the cards of one Orbi.
    let mixed = [pick(other[0], 0), pick(first[0], 0)].concat();
    assert!(app.answer_in_group(&group, &mixed, None).is_err());
}

/// "One question, one answer" holds for a card, too: behind an answer it is checked once.
#[tokio::test]
async fn a_question_behind_an_answer_is_checked_once() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], "Welche Farbe passt zum Flyer?");
    let turns = app.db.group_turns(root);
    app.post_group(&bots[0].id, &group, "Blau.", &[], Some("final"), None);
    app.db.set_status(turns[0].id, "done").unwrap();
    let ask = || app.ask_in_group(&bots[1].id, &group, card("Eher hell oder dunkel?"));
    let refused = ask().await.unwrap_err();
    assert!(refused.error.contains("„Blau.“"), "{}", refused.error);
    assert!(app.open_questions(&group).is_empty());
    assert!(ask().await.is_ok());
    // And an answer behind a card: the member hears that somebody takes care of it.
    let (app, group, bots, _) = asked(&["Orbi", "Milo"], "Welche Farbe passt zum Flyer?");
    app.ask_in_group(&bots[0].id, &group, card("Eher hell oder dunkel?"))
        .await
        .unwrap();
    let check = app.job_check(&bots[1].id, "Blau.").await.unwrap_err();
    assert!(check.contains("„Eher hell oder dunkel?“"), "{check}");
}

#[tokio::test]
async fn a_typed_answer_closes_the_card_and_wakes_only_the_asker() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo", "Ada"], "Macht einen Flyer");
    let ids = app
        .ask_in_group(&bots[1].id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    for bot in &bots {
        ends(&app, bot, root);
    }
    let team = |id: i64| -> Vec<String> {
        let turns = app.db.group_turns(id).into_iter();
        turns.map(|t| t.bot_id).collect()
    };
    let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
    // A message to another Orbi is no answer: the card stays.
    let other = post("@Ada wie spät ist es?");
    assert_eq!(team(other), [bots[2].id.clone()]);
    assert_eq!(app.open_questions(&group).len(), 1);
    // Nor is a routine's message, which is not the user's.
    let team_of = [bots[0].id.clone(), bots[1].id.clone()];
    let round = crate::db::FirstRound {
        team: &team_of,
        all: false,
        together: false,
        why: None,
    };
    let routine = app
        .db
        .add_routine_round(&group, "Morgens", "Was steht an?", &round)
        .unwrap();
    app.start_first_round(routine);
    assert_eq!(team(routine), team_of);
    assert_eq!(app.open_questions(&group).len(), 1);
    // The user went on after the card: a message to nobody in particular is for all again.
    let all = post("Und wer hat morgen Zeit?");
    assert_eq!(team(all).len(), 3);
    assert!(app.open_questions(&group).is_empty());

    works(&app, &group, &bots[1], root);
    let again = app
        .ask_in_group(&bots[1].id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    let typed = post("lieber grün");
    assert_eq!(team(typed), [bots[1].id.clone()]);
    let closed = app.db.group_message(again[0]).unwrap().card.unwrap();
    assert_eq!(closed["closedBy"], typed);
    let turn = app.db.group_turns(typed).pop().unwrap();
    let prompt = app.group_prompt(&turn).unwrap();
    assert!(
        prompt.contains("Deine Fragekarte „Welche Farbe?“ (Auswahl: Blau / Grün) ging"),
        "{prompt}"
    );
    // Closed is closed, for both cards.
    for id in [ids[0], again[0]] {
        let late = app.answer_in_group(&group, &pick(id, 0), None);
        assert_eq!(late.err().unwrap().code, "already_answered");
    }
}

#[tokio::test]
async fn a_card_of_an_orbi_that_left_waits_for_nobody() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo", "Ada"], "Macht einen Flyer");
    let ids = app
        .ask_in_group(&bots[2].id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    assert!(app.waits_for_answer(&group, root));
    let stay = [bots[0].id.clone(), bots[1].id.clone()];
    app.db.save_group(Some(&group), None, Some(&stay)).unwrap();
    assert!(!app.waits_for_answer(&group, root));
    let late = app.answer_in_group(&group, &pick(ids[0], 0), None);
    assert_eq!(late.err().unwrap().code, "asker_left");
}

/// The word for silence does not end the turn that brings the answer.
#[tokio::test]
async fn the_asker_does_not_stay_silent_after_the_answer() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], "@Orbi Flyer");
    let ids = app
        .ask_in_group(&bots[0].id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    assert!(!app.silences_the_user(&bots[0].id, "STILL"));
    app.answer_in_group(&group, &pick(ids[0], 0), None).unwrap();
    works(&app, &group, &bots[0], root);
    assert!(app.silences_the_user(&bots[0].id, "STILL"));
}

/// Its turn of `root` that got the answer is over; `cut`: a newer message or a pause ended it.
fn answer_ends(app: &Arc<App>, bot: &Bot, root: i64, cut: bool) {
    let turn = app.db.group_turns(root).pop().unwrap();
    assert!(turn.bot_id == bot.id && crate::group::brings_answer(&turn));
    app.state().get_mut(&bot.id).unwrap().run = None;
    if cut {
        app.note_cut_group_turn(turn.id);
    }
    app.db.set_status(turn.id, "done").unwrap();
}

/// The user tapped an answer and wrote again at once: the job the answer belongs to stays open.
#[tokio::test]
async fn a_tapped_answer_cut_off_by_the_next_message_leaves_its_job_open() {
    let scene = async |before: &str, tapped: bool, result: &str| {
        let (app, group, bots, root) = asked(&["Orbi", "Milo"], "@Orbi such ein Hotel");
        let orbi = &bots[0];
        let say = |text: &str| {
            if !text.is_empty() {
                app.post_group(&orbi.id, &group, text, &[], Some("final"), None);
            }
        };
        say(before);
        let ids = app
            .ask_in_group(&orbi.id, &group, card("Welche Stadt?"))
            .await
            .unwrap();
        if tapped {
            ends(&app, orbi, root);
            app.answer_in_group(&group, &pick(ids[0], 0), None).unwrap();
            works(&app, &group, orbi, root);
            say(result);
            answer_ends(&app, orbi, root, true);
        } else {
            let turn = app.db.group_turns(root).pop().unwrap();
            app.note_cut_group_turn(turn.id);
            ends(&app, orbi, root);
        }
        let next = app
            .post_to_group(&group, None, "@Orbi wie spät ist es?", None, &[])
            .unwrap();
        let turn = app.db.group_turns(next.id).pop().unwrap();
        let open = app.open_in_group(&turn);
        open.iter().any(|(m, _)| m.id == root)
    };
    assert!(scene("", true, "").await);
    // A sentence above the card is no result either.
    assert!(scene("Ich such dir ein Hotel.", true, "").await);
    // The result came before the cut.
    assert!(!scene("", true, "Hotel Roma ist frei.").await);
    // Nobody answered the card yet: the user is next.
    assert!(!scene("", false, "").await);
}

/// A pause queues the turn with the answer again: nobody else takes the job over meanwhile.
#[tokio::test]
async fn an_answer_that_waits_through_a_pause_stays_with_the_asker() {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], "Macht einen Flyer");
    let (orbi, milo) = (&bots[0], &bots[1]);
    let ids = app
        .ask_in_group(&orbi.id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    ends(&app, orbi, root);
    ends(&app, milo, root);
    app.answer_in_group(&group, &pick(ids[0], 0), None).unwrap();
    let turn = app.db.group_turns(root).pop().unwrap();
    app.group_turn_again(&orbi.id, &turn.text, turn.card.as_ref().unwrap());
    app.note_cut_group_turn(turn.id);
    app.db.set_status(turn.id, "done").unwrap();
    app.state().get_mut(&orbi.id).unwrap().paused = true;
    let next = app
        .post_to_group(&group, None, "@Milo wie spät ist es?", None, &[])
        .unwrap()
        .id;
    works(&app, &group, milo, next);
    app.post_group(&milo.id, &group, "Zehn Uhr.", &[], Some("final"), None);
    ends(&app, milo, next);
    assert_eq!(whys(&app, next, 1), []);
}

/// Two members ask, each its own question, and both turns end.
async fn both_ask(text: &str) -> (Arc<App>, String, Vec<Bot>) {
    let (app, group, bots, root) = asked(&["Orbi", "Milo"], text);
    app.ask_in_group(&bots[0].id, &group, card("Welche Farbe?"))
        .await
        .unwrap();
    let ask = || app.ask_in_group(&bots[1].id, &group, card("Wie groß?"));
    // It hears of the other card first.
    assert!(ask().await.is_err());
    ask().await.unwrap();
    for bot in &bots {
        ends(&app, bot, root);
    }
    (app, group, bots)
}

#[tokio::test]
async fn one_typed_answer_to_two_askers_wakes_both_for_their_own_part() {
    let (app, group, bots) = both_ask("Orbi: Flyer. Milo: Plakat.").await;
    let post = |app: &Arc<App>, group: &str| {
        let m = app.post_to_group(group, None, "Grün und A3", None, &[]);
        m.unwrap().id
    };
    let typed = post(&app, &group);
    let turns = app.db.group_turns(typed);
    assert_eq!(turns.len(), 2);
    for turn in &turns {
        assert!(!flag(turn, "all"));
        assert!(app.one_answer_does(turn).is_none());
        let prompt = app.group_prompt(turn).unwrap();
        assert!(
            prompt.contains("mach damit deinen Auftrag fertig"),
            "{prompt}"
        );
    }
    // The answer of the first one does not hold the second one's back.
    for bot in &bots {
        works(&app, &group, bot, typed);
    }
    let done = "Der Flyer ist grün.";
    app.post_group(&bots[0].id, &group, done, &[], Some("final"), None);
    assert!(
        app.job_check(&bots[1].id, "Das Plakat ist A3.")
            .await
            .is_ok()
    );

    // One job for all: one of them may finish it for both. Not when each was asked.
    for (text, all) in [
        ("Macht einen Flyer", true),
        ("Jeder von euch: macht einen Flyer", false),
    ] {
        let (app, group, _) = both_ask(text).await;
        let turns = app.db.group_turns(post(&app, &group));
        assert_eq!(turns.len(), 2, "{text}");
        assert!(turns.iter().all(|t| flag(t, "all") == all), "{text}");
    }
}

/// After a stop the next message is for all again, and nobody is told to finish the stopped job.
#[tokio::test]
async fn a_message_after_a_stop_is_no_answer_to_the_open_card() {
    let stopped = async || {
        let (app, group, bots, root) = asked(&["Orbi", "Milo"], "Macht einen Flyer");
        let ids = app
            .ask_in_group(&bots[0].id, &group, card("Welche Farbe?"))
            .await
            .unwrap();
        ends(&app, &bots[0], root);
        // The other one's turn is still open; no program runs that the stop would have to end.
        app.state().get_mut(&bots[1].id).unwrap().run = None;
        app.stop_group(&group);
        (app, group, bots, root, ids[0])
    };
    let post = |app: &Arc<App>, group: &str, text: &str| {
        let m = app.post_to_group(group, None, text, None, &[]).unwrap();
        app.db.group_turns(m.id)
    };
    let (app, group, bots, ..) = stopped().await;
    let turns = post(&app, &group, "Was kochen wir heute?");
    assert_eq!(turns.len(), 2);
    assert!(turns.iter().all(|t| flag(t, "all")));
    let own = turns.iter().find(|t| t.bot_id == bots[0].id).unwrap();
    let prompt = app.group_prompt(own).unwrap();
    assert!(prompt.contains("gestoppt. Mach nichts davon"), "{prompt}");
    assert!(
        !prompt.contains("mach damit deinen Auftrag fertig"),
        "{prompt}"
    );

    // A tap after the stop takes the work up again: a pause does not end that turn, a new stop does.
    let (app, group, bots, root, id) = stopped().await;
    let orbi = &bots[0];
    app.answer_in_group(&group, &pick(id, 1), None).unwrap();
    let turns = app.db.group_turns(root);
    let answer = turns.last().unwrap();
    assert!(app.stop_met(&turns[0], root));
    assert!(!app.stop_met(answer, root));
    // And its next question is answered by typing as usual.
    works(&app, &group, orbi, root);
    app.ask_in_group(&orbi.id, &group, card("Wie groß?"))
        .await
        .unwrap();
    ends(&app, orbi, root);
    let turns = post(&app, &group, "lieber groß");
    let team: Vec<&str> = turns.iter().map(|t| t.bot_id.as_str()).collect();
    assert_eq!(team, [orbi.id.as_str()]);
    app.stop_discussion(&app.db.message(answer.id).unwrap());
    assert!(app.stop_met(answer, root));
}

/// Who waits for the asker's result does not start because another member answered something else.
#[tokio::test]
async fn a_part_that_waits_for_a_card_is_collected_only_after_the_answer() {
    let text = "@Orbi such ein Hotel und @Milo mach danach den Ablauf";
    let (app, group, bots, root) = asked(&["Orbi", "Milo", "Ada"], text);
    let (orbi, milo, ada) = (&bots[0], &bots[1], &bots[2]);
    let ids = app
        .ask_in_group(&orbi.id, &group, card("Welche Stadt?"))
        .await
        .unwrap();
    ends(&app, orbi, root);
    ends(&app, milo, root);
    let aside = app
        .post_to_group(&group, None, "@Ada wie spät ist es?", None, &[])
        .unwrap()
        .id;
    works(&app, &group, ada, aside);
    app.post_group(&ada.id, &group, "Zehn Uhr.", &[], Some("final"), None);
    ends(&app, ada, aside);
    assert_eq!(whys(&app, aside, 1), []);

    app.answer_in_group(&group, &pick(ids[0], 0), None).unwrap();
    works(&app, &group, orbi, root);
    let found = "Hotel Roma ist frei.";
    app.post_group(&orbi.id, &group, found, &[], Some("final"), None);
    ends(&app, orbi, root);
    assert_eq!(whys(&app, aside, 1), [(milo.id.clone(), json!("collect"))]);
    let turn = app.db.group_turns(aside).pop().unwrap();
    assert_eq!(turn.card.unwrap()["collect"], json!([root]));
    // Once.
    works(&app, &group, milo, aside);
    let plan = "Der Ablauf steht.";
    app.post_group(&milo.id, &group, plan, &[], Some("final"), None);
    ends(&app, milo, aside);
    assert_eq!(app.db.group_turns(aside).len(), 2);
}

/// A paused member leaves the routines of its group, but not the answer the user gave to its card.
#[tokio::test]
async fn an_answered_card_of_a_routine_waits_through_a_pause() {
    let (app, group, bots, hello) = asked(&["Orbi", "Milo"], "@Orbi Hallo");
    let (orbi, milo) = (&bots[0], &bots[1]);
    app.post_group(&orbi.id, &group, "Hallo!", &[], Some("final"), None);
    ends(&app, orbi, hello);
    let start = |team: &[String]| {
        let round = crate::db::FirstRound {
            team,
            all: true,
            together: false,
            why: None,
        };
        let root = app
            .db
            .add_routine_round(&group, "Morgens", "Was steht an?", &round)
            .unwrap();
        app.start_first_round(root);
        root
    };
    let root = start(&[orbi.id.clone(), milo.id.clone()]);
    works(&app, &group, orbi, root);
    works(&app, &group, milo, root);
    let ids = app
        .ask_in_group(&orbi.id, &group, card("Welcher Tag?"))
        .await
        .unwrap();
    ends(&app, orbi, root);
    ends(&app, milo, root);
    // What ran is no longer in the queue.
    app.state().get_mut(&orbi.id).unwrap().queue.clear();
    app.answer_in_group(&group, &pick(ids[0], 0), None).unwrap();
    let answer = app.db.group_turns(root).pop().unwrap();
    let next = start(std::slice::from_ref(&orbi.id));

    app.pause_by_user(&orbi.id, true);
    app.leave_group_routines(&orbi.id);
    let queued: Vec<i64> = {
        let state = app.state();
        let queue = &state.get(&orbi.id).unwrap().queue;
        queue.iter().map(|m| m.id).collect()
    };
    assert_eq!(queued, [answer.id]);
    let answer = app.db.message(answer.id).unwrap();
    assert_eq!(answer.status.as_deref(), Some("queued"));
    assert!(!flag(&answer, "left"));
    // The run by the clock goes on without it, and the answer holds up no later one.
    let run = app.db.group_turns(next).pop().unwrap();
    assert_eq!(run.status.as_deref(), Some("done"));
    assert!(flag(&run, "left"));
    assert!(!app.group_works(&group));
}
