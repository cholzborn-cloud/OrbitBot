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
