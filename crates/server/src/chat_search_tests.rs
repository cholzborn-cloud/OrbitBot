use super::*;
use crate::runner::test_app;
use crate::sessions::DIRECT;

fn chat() -> (std::sync::Arc<App>, String) {
    let app = test_app();
    let bot = app
        .db
        .create_bot("Orbi", None, "claude", None, None, true)
        .id;
    (app, bot)
}

fn say(app: &App, bot: &str, role: &str, text: &str, card: Option<Value>) -> i64 {
    let status = Some("done");
    let msg = app
        .db
        .add_message(bot, role, text, card.as_ref(), false, status);
    std::thread::sleep(std::time::Duration::from_millis(2)); // a later one is newer
    msg.unwrap().id
}

fn found(app: &App, bot: &str, q: &str) -> Vec<String> {
    let hits = app.search_chat(bot, DIRECT, q, None, HITS, true).unwrap();
    let text = |hit: &Value| hit["text"].as_str().unwrap().to_string();
    hits.iter().map(text).collect()
}

fn headphones() -> Value {
    json!({"kind": "block", "rev": 1, "v": 1, "type": "products", "title": "Kopfhörer", "items": [
        {"name": "Anker Q20", "price": "39,99 €", "image": "https://x.test/a.jpg", "shop": "Alza"},
        {"name": "Sony CH-520", "price": "44,90 €", "url": "https://x.test/b"},
        {"name": "JBL Tune 520", "price": "34,95 €"}]})
}

#[test]
fn a_card_is_found_with_its_order_and_prices() {
    let (app, bot) = chat();
    say(&app, &bot, "user", "Such mir Kopfhörer", None);
    say(
        &app,
        &bot,
        "bot",
        "Meine Empfehlung ist der Sony.",
        Some(headphones()),
    );
    for n in 0..300 {
        say(
            &app,
            &bot,
            "user",
            &format!("Etwas anderes Nummer {n}"),
            None,
        );
    }
    let hits = found(&app, &bot, "Kopfhörer Liste Preis");
    let card = hits.iter().find(|h| h.contains("Karte Produkte")).unwrap();
    assert!(card.contains("1. Anker Q20 · 39,99 €") && card.contains("2. Sony CH-520 · 44,90 €"));
    assert!(card.contains("3. JBL Tune 520 · 34,95 €") && !card.contains("https://"));
    assert!(!card.contains("· 1"), "{card}");
}

#[test]
fn what_the_server_notes_on_a_places_card_is_not_read_out() {
    let card = json!({"type": "places", "day": "2027-01-02", "seenAt": 1_798_671_234_567_i64,
        "items": [{"name": "Tattva"}]});
    assert_eq!(card_words(&card), "[Karte Orte] 1. Tattva");
}

#[test]
fn slips_and_other_forms_are_found_and_the_newer_word_comes_first() {
    let (app, bot) = chat();
    say(
        &app,
        &bot,
        "user",
        "Wir treffen uns in Hamburg am Bahnhof",
        None,
    );
    say(
        &app,
        &bot,
        "user",
        "Die Lieferadresse ist Lindenweg 4",
        None,
    );
    say(
        &app,
        &bot,
        "user",
        "Doch nicht Hamburg, wir treffen uns in Bremen",
        None,
    );
    say(&app, &bot, "user", "Ich habe die Karten bestellt", None);
    let hits = found(&app, &bot, "Treffpunkt Hambrug treffen");
    assert!(
        hits[0].contains("Bremen") && hits[1].contains("Bahnhof"),
        "{hits:?}"
    );
    assert!(found(&app, &bot, "Adresse")[0].contains("Lindenweg"));
    assert!(found(&app, &bot, "Bestellung")[0].contains("Karten bestellt"));
    assert!(found(&app, &bot, "Quantenphysik").is_empty());
}

#[test]
fn a_search_stays_short_however_long_the_chat_is() {
    let (app, bot) = chat();
    for n in 0..200 {
        let text = format!(
            "{} Projekt Alpha {n}",
            "Einleitung ohne Bedeutung. ".repeat(60)
        );
        say(&app, &bot, "bot", &text, None);
    }
    let hits = app
        .search_chat(&bot, DIRECT, "Alpha", None, 30, true)
        .unwrap();
    let texts: Vec<&str> = hits.iter().map(|h| h["text"].as_str().unwrap()).collect();
    assert!(texts.iter().map(|t| t.chars().count()).sum::<usize>() <= ALL);
    // The place around the word, not the start of the message.
    assert!(texts.iter().all(|t| t.contains("Projekt Alpha")));
}

/// An old list is what was asked for: many newer ones that share a word must not take its room.
#[test]
fn newer_long_cards_do_not_push_out_the_best_hit() {
    let (app, bot) = chat();
    let list = |name: &str| {
        let item = |n| json!({"name": format!("{name} {n}"), "price": format!("{n},90 €"), "shop": "Laden mit einem langen Namen"});
        json!({"kind": "block", "type": "products", "title": name, "items": (1..30).map(item).collect::<Vec<_>>()})
    };
    let old = say(
        &app,
        &bot,
        "bot",
        "Die Kopfhörer im Angebot",
        Some(list("Kopfhörer")),
    );
    for name in ["Lampe", "Tisch", "Stuhl", "Regal", "Teppich", "Vase", "Uhr"] {
        let text = format!("{name} im Angebot");
        say(&app, &bot, "bot", &text, Some(list(name)));
    }
    let hits = app.search_chat(
        &bot,
        DIRECT,
        "Kopfhörer Angebot Laden Namen",
        None,
        HITS,
        true,
    );
    let hits = hits.unwrap();
    assert!(hits.iter().any(|h| h["id"] == old), "{hits:?}");
    // What is shown stands with the newest first.
    assert!(
        hits.windows(2)
            .all(|two| two[0]["at"].as_i64() >= two[1]["at"].as_i64())
    );
}

#[test]
fn notes_of_a_summary_are_found_with_the_day_of_their_message_and_go_with_the_chat() {
    let (app, bot) = chat();
    let id = say(
        &app,
        &bot,
        "user",
        "Ich mag keine Erdnüsse, bitte merk dir das",
        None,
    );
    say(&app, &bot, "user", "Wie wird das Wetter?", None);
    let summary = "## Stand\nNichts offen.\n\n**Merkzettel**\nNeu seit dem letzten Mal:\n- Mag keine Erdnüsse (30.12.)\n- Mag keine Erdnüsse (30.12.)\n\n## Ende\n- keine Notiz";
    assert_eq!(notes_in(summary).len(), 2);
    // A session that no chat has any more keeps nothing.
    assert_eq!(app.keep_notes(&bot, DIRECT, "s1", summary).unwrap(), 0);
    app.db.note_session(&bot, DIRECT, "claude", "s1").unwrap();
    assert_eq!(app.keep_notes(&bot, DIRECT, "s1", summary).unwrap(), 1);
    assert_eq!(app.keep_notes(&bot, DIRECT, "s1", summary).unwrap(), 0);
    let hits = app
        .search_chat(&bot, DIRECT, "Erdnüsse", None, 8, true)
        .unwrap();
    assert!(
        hits.iter()
            .any(|h| h["id"] == id && h["text"].as_str().unwrap().contains("Notiz n"))
    );
    // Not in the work log the user sees, and not for another Orbi.
    assert!(app.db.worklog(&bot, 50).is_empty());
    let others = app
        .search_chat(&bot, DIRECT, "Erdnüsse", None, 8, false)
        .unwrap();
    assert!(
        others
            .iter()
            .all(|h| !h["text"].as_str().unwrap().contains("Notiz"))
    );
    assert!(app.db.clear_messages(&bot).unwrap());
    assert!(found(&app, &bot, "Erdnüsse").is_empty());
}

#[test]
fn what_is_forgotten_is_found_by_nobody_and_stays_in_the_users_chat() {
    let (app, bot) = chat();
    let id = say(&app, &bot, "user", "Mein Türcode ist Regenbogen", None);
    app.db.note_session(&bot, DIRECT, "claude", "s1").unwrap();
    app.keep_notes(&bot, DIRECT, "s1", "Merkzettel\n- Türcode Regenbogen")
        .unwrap();
    assert_eq!(found(&app, &bot, "Regenbogen").len(), 2);
    let log = |text| app.db.add_log(&bot, Some(DIRECT), text).unwrap();
    log("Nachricht von dem Nutzer „Mein Türcode ist Regenbogen“: fertig");
    log("Nachricht von dem Nutzer „Hallo“: fertig");
    assert_eq!(app.db.forget(&bot, DIRECT, &[id], &[]).unwrap(), 1);
    assert_eq!(app.db.worklog(&bot, 10).len(), 1); // nor does the work log quote it
    assert!(found(&app, &bot, "Regenbogen").is_empty());
    assert!(
        app.find_for(None, None, "Regenbogen", 8)
            .unwrap()
            .is_empty()
    );
    assert_eq!(app.db.messages_page(&bot, None, 10, None).len(), 1);
    // Nor does a later summary bring it back.
    let again = app.keep_notes(
        &bot,
        DIRECT,
        "s1",
        "Merkzettel\n- Der Türcode ist Regenbogen",
    );
    assert_eq!(again.unwrap(), 0);
    // Only its own chat.
    let other = app.db.create_bot("B", None, "claude", None, None, false).id;
    let theirs = say(&app, &other, "user", "Geheimtipp Seeblick", None);
    assert_eq!(app.db.forget(&bot, DIRECT, &[theirs], &[]).unwrap(), 0);
}

#[test]
fn what_is_forgotten_in_a_group_is_gone_from_the_notes_of_every_member() {
    let (app, bot) = chat();
    let other = app.db.create_bot("B", None, "claude", None, None, false).id;
    let members = [bot.clone(), other.clone()];
    let group = app
        .db
        .save_group(None, Some("Team"), Some(&members))
        .unwrap();
    let place = crate::sessions::group(&group);
    let said = app
        .db
        .add_group_message(&group, None, "Mein Türcode ist Regenbogen", None)
        .unwrap();
    for (who, session) in [(&bot, "s1"), (&other, "s2")] {
        app.db.note_session(who, &place, "claude", session).unwrap();
        let summary = "Merkzettel\n- Türcode Regenbogen";
        let kept = app.keep_notes(who, &place, session, summary);
        assert_eq!(kept.unwrap(), 1);
        let line = "Nachricht von dem Nutzer „Mein Türcode ist Regenbogen“: fertig";
        app.db.add_log(who, Some(&place), line).unwrap();
    }
    let found = |who: &str| {
        let hits = app.search_chat(who, &place, "Regenbogen", None, 8, true);
        hits.unwrap().len()
    };
    assert_eq!((found(&bot), found(&other)), (2, 2));
    assert_eq!(app.db.forget(&bot, &place, &[said.id], &[]).unwrap(), 1);
    for who in [&bot, &other] {
        assert_eq!(found(who), 0);
        assert!(app.db.worklog(who, 10).is_empty());
    }
}

#[test]
fn the_memory_files_are_part_of_the_search() {
    let (app, bot) = chat();
    let file = app.memory_file(&bot);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "# Gedächtnis\n\n## Regeln\n- Rechnungen immer als PDF\n\n## Arbeitslog\n- Zelt gebucht\n",
    )
    .unwrap();
    assert!(found(&app, &bot, "Rechnung")[0].contains("als PDF"));
    assert!(found(&app, &bot, "Zelt")[0].contains("gebucht"));
}
