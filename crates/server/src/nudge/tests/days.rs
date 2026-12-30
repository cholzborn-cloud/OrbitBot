//! Made-up days of a student: what would wake the Orbi, and when.

use super::*;
use crate::nudge::apps;

/// Monday, 2030-06-03, at this time, as Google writes it.
fn stamp(day: u32, hour: u32, minute: u32) -> String {
    Local
        .with_ymd_and_hms(2030, 6, day, hour, minute, 0)
        .unwrap()
        .to_rfc3339()
}

fn event(title: &str, from: (u32, u32, u32), to: (u32, u32, u32)) -> Value {
    json!({"summary": title, "start": {"dateTime": stamp(from.0, from.1, from.2)},
           "end": {"dateTime": stamp(to.0, to.1, to.2)}})
}

fn calendar(t: &Test, events: &[Value], at: i64) {
    let items = apps::events(&json!({"items": events}));
    let saved = json!({"at": at, "items": items});
    t.app
        .db
        .set_meta(apps::EVENTS_KEY, &saved.to_string())
        .unwrap();
}

fn mail(
    key: &str,
    from: &str,
    subject: &str,
    body: &str,
    at: i64,
) -> crate::mail::source::MailItem {
    let data = json!({"messages": [{"messageId": key, "threadId": key, "sender": from,
        "subject": subject, "messageText": body, "messageTimestamp": at}]});
    crate::mail::source::parse_items("gmail", &data).remove(0)
}

#[test]
fn google_events_become_calendar_items() {
    let mut declined = event("Abgesagt", (3, 9, 0), (3, 10, 0));
    declined["attendees"] = json!([{"self": true, "responseStatus": "declined"}]);
    let all_day = json!({"summary": "Ferien", "start": {"date": "2030-06-04"}, "end": {"date": "2030-06-05"}});
    let items = apps::events(&json!({"items": [
        event("Mathe", (3, 9, 0), (3, 10, 30)), declined, all_day,
    ]}));
    assert_eq!(
        items,
        [
            json!({"date": "2030-06-03", "from": "09:00", "to": "10:30", "title": "Mathe"}),
            json!({"date": "2030-06-04", "title": "Ferien"}),
        ]
    );
}

#[test]
fn apple_and_google_appointments_are_said_once() {
    let t = Test::new();
    let start = |hour, minute| at(4, hour, minute).ms / 1000;
    let printed = json!({"items": [
        {"title": "Zahnarzt", "start": start(15, 0), "end": start(16, 0), "allDay": false},
        {"title": "Nachhilfe", "start": start(15, 30), "end": start(17, 0), "allDay": false},
    ]});
    let Some(apps::MacLook::Items(items)) = apps::mac_items(&printed.to_string()) else {
        panic!("no items");
    };
    assert_eq!(items[0]["from"], "15:00");
    assert_eq!(
        apps::mac_items(r#"{"denied":true}"#),
        Some(apps::MacLook::Denied)
    );
    assert_eq!(apps::mac_items("osascript: error"), None);
    let saved = json!({"at": at(3, 8, 0).ms, "items": items});
    t.app
        .db
        .set_meta(apps::MAC_EVENTS_KEY, &saved.to_string())
        .unwrap();
    calendar(
        &t,
        &[event("Zahnarzt", (4, 15, 0), (4, 16, 0))],
        at(3, 8, 0).ms,
    );
    let due = json!({"at": at(3, 8, 0).ms, "items": [{"date": "2030-06-04", "title": "Buch zurückgeben"}]});
    t.app
        .db
        .set_meta(apps::MAC_DUE_KEY, &due.to_string())
        .unwrap();
    let texts: Vec<String> = t.found(&at(3, 8, 0)).into_iter().map(|o| o.text).collect();
    assert_eq!(texts.len(), 2, "{texts:#?}");
    assert!(texts[0].contains("Nachhilfe"), "{texts:#?}");
    assert!(texts[1].contains("Buch zurückgeben"), "{texts:#?}");
}

#[test]
fn a_refused_look_at_apple_calendar_leaves_the_calendar_card() {
    let t = Test::new();
    let card = json!({"kind": "block", "type": "calendar", "rev": 1, "items":
        [{"date": "2030-06-03", "from": "14:00", "title": "Vorstellungsgespräch"}]});
    t.message(&t.orbi, "bot", "", Some(card), at(3, 9, 5).ms);
    let old = json!({"at": at(3, 8, 0).ms, "items": []});
    t.app
        .db
        .set_meta(apps::MAC_EVENTS_KEY, &old.to_string())
        .unwrap();
    let denied = apps::mac_items(r#"{"denied":true}"#).unwrap();
    apps::keep_mac(&t.app, &at(3, 10, 0), apps::MAC_EVENTS_KEY, denied);
    assert_eq!(t.app.db.meta(apps::MAC_EVENTS_KEY), None);
    assert!(t.only(&at(3, 13, 30)).key.starts_with("soon:"));
    // A calendar that was read and is empty is newer than the card, as before.
    let empty = apps::MacLook::Items(Vec::new());
    apps::keep_mac(&t.app, &at(3, 10, 0), apps::MAC_EVENTS_KEY, empty);
    assert_eq!(t.found(&at(3, 13, 30)), []);
}

#[test]
fn an_answer_that_may_have_left_the_full_sent_list_is_not_missed() {
    let now = at(3, 8, 0).ms;
    let ago = |hours: i64| now - hours * HOUR;
    let ask = |hours| {
        [mail(
            "a",
            "kern@schule.example",
            "Referat",
            "Kannst du Mittwoch?",
            ago(hours),
        )]
    };
    // Sent within the last 30 hours, all in other threads.
    let sent: Vec<_> = (0..40)
        .map(|n| {
            let key = format!("s{n}");
            let at = now - n * 45 * MINUTE;
            mail(&key, "ich@example.org", "Re: Anderes", "Ok.", at)
        })
        .collect();
    assert_eq!(apps::unanswered(&ask(40), &sent, now), []);
    assert_eq!(apps::unanswered(&ask(40), &sent[..5], now).len(), 1);
    assert_eq!(apps::unanswered(&ask(20), &sent, now).len(), 1);
}

#[test]
fn only_a_mail_of_a_person_that_asks_and_waits_is_an_occasion() {
    let now = at(3, 8, 0).ms;
    let ago = |hours: i64| now - hours * HOUR;
    let inbox = [
        mail(
            "a",
            "Frau Kern <kern@schule.example>",
            "Referat",
            "Kannst du Mittwoch?",
            ago(20),
        ),
        mail(
            "b",
            "news@shop.example",
            "Angebote",
            "Schon gesehen?",
            ago(20),
        ),
        mail("c", "ben@example.org", "Kino", "Kommst du mit?", ago(20)),
        mail("d", "oma@example.org", "Grüße", "Liebe Grüße.", ago(20)),
        mail("e", "tim@example.org", "Eben", "Hast du kurz Zeit?", ago(0)),
    ];
    let sent = [mail("c", "ich@example.org", "Re: Kino", "Ja!", ago(10))];
    let found = apps::unanswered(&inbox, &sent, now);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].key, "unanswered:a");
    assert!(found[0].text.contains("Kannst du Mittwoch?"));
}

#[test]
fn overlaps_and_what_runs_out_tomorrow_are_occasions() {
    let t = Test::new();
    calendar(
        &t,
        &[
            event("Zahnarzt", (4, 15, 0), (4, 16, 0)),
            event("Nachhilfe", (4, 15, 30), (4, 17, 0)),
            event("Abgabe Physikprotokoll", (4, 18, 0), (4, 18, 30)),
        ],
        at(3, 8, 0).ms,
    );
    let texts: Vec<String> = t.found(&at(3, 8, 0)).into_iter().map(|o| o.text).collect();
    assert_eq!(texts.len(), 2, "{texts:#?}");
    assert!(
        texts[0].starts_with("Morgen überschneiden sich"),
        "{texts:#?}"
    );
    assert!(texts[1].contains("Abgabe Physikprotokoll"), "{texts:#?}");
}

#[test]
fn money_put_into_something_is_never_followed_up() {
    assert!(investing("Frist für den ETF-Sparplan"));
    assert!(investing("Depotauszug"));
    assert!(!investing("Netflix kündigen"));
    let once = |name: &str| RoutinePatch {
        name: Some(name.into()),
        once_at: Some(Some(at(3, 10, 0).ms)),
        ..Default::default()
    };
    assert!(only_reminds(&once("Zahnarzt")));
    assert!(!only_reminds(&once("Nach den Aktien sehen")));
}

#[tokio::test]
async fn after_three_messages_of_its_own_only_appointments_come() {
    let t = Test::new();
    for n in 0..3 {
        t.question(&format!("Frage {n}?"), at(2, 8 + n * 2, 0).ms);
        assert!(t.look(&at(3, 8 + n * 2, 0)).await, "{n}");
        speak(&t, "Kurz nachgefragt.", at(3, 8 + n * 2, 1).ms);
    }
    t.question("Noch eine?", at(2, 14, 0).ms);
    assert!(!t.look(&at(3, 16, 0)).await);
}

#[test]
fn a_finished_job_nobody_answered_is_followed_up_once_a_day_later() {
    let t = Test::new();
    t.sql(
        "INSERT INTO missions (chat_kind, chat_id, owner_bot, title, status, created_at, updated_at, finished_at)
         VALUES ('direct', ?1, ?1, 'Ferienjobs suchen', 'done', ?2, ?2, ?2)",
        (&t.orbi.id, at(2, 10, 0).ms),
    );
    assert!(t.only(&at(3, 9, 0)).text.contains("Ferienjobs suchen"));
    t.message(&t.orbi, "user", "Danke!", None, at(2, 11, 0).ms);
    assert_eq!(t.found(&at(3, 9, 0)), []);
}

#[tokio::test]
async fn silent_appointment_runs_have_their_cap_with_room_in_the_day() {
    let t = Test::new();
    let times: Vec<Value> = (10..16)
        .map(|h| json!({"date": "2030-06-03", "from": format!("{h}:00"), "title": format!("Termin {h}")}))
        .collect();
    let card = json!({"kind": "block", "type": "calendar", "rev": 1, "items": times});
    t.message(&t.orbi, "bot", "", Some(card), at(1, 9, 0).ms);
    for hour in 10..16 {
        let said = t.look(&at(3, hour - 1, 30)).await;
        assert_eq!(said, hour < 14, "{hour}");
        if said {
            t.went_well();
        }
    }
}

#[test]
fn what_repeats_is_no_news() {
    let t = Test::new();
    let weekly = |title: &str, from: &str, to: &str| json!({"date": "2030-06-04", "from": from, "to": to, "title": title, "repeats": true});
    let saved = json!({"at": at(3, 8, 0).ms,
        "items": [weekly("Sport", "15:00", "16:00"), weekly("Chor", "15:30", "17:00")]});
    t.app
        .db
        .set_meta(apps::MAC_EVENTS_KEY, &saved.to_string())
        .unwrap();
    assert_eq!(t.found(&at(3, 16, 0)), []);
    assert_eq!(t.found(&at(4, 14, 30)), []);
}

/// The Orbi's answer to the last check-in, as `botctl say` leaves it.
fn speak(t: &Test, text: &str, at: i64) {
    let wake: i64 = t
        .app
        .db
        .conn()
        .query_row("SELECT MAX(message_id) FROM nudges", [], |r| r.get(0))
        .unwrap();
    let id = t.message(&t.orbi, "bot", text, None, at);
    t.sql(
        "UPDATE messages SET request_id = ? WHERE id = ?",
        (wake, id),
    );
    t.app.db.nudge_done(wake).unwrap();
    let said = t.app.db.message(id).unwrap();
    assert_eq!(t.app.user_message(&said)["byItself"], true);
}

#[tokio::test]
async fn simulated_day_after() {
    for full in [true, false] {
        let t = Test::new();
        let mut mails = Vec::new();
        if full {
            t.message(
                &t.orbi,
                "user",
                "Such mir ein Restaurant",
                None,
                at(2, 18, 0).ms,
            );
            t.question(
                "Soll ich den Tisch für Freitag reservieren?",
                at(2, 18, 1).ms,
            );
            order(&t, "out_for_delivery", "dhl", at(3, 7, 30).ms);
            calendar(
                &t,
                &[
                    event("Zahnarzt", (4, 15, 0), (4, 16, 0)),
                    event("Nachhilfe", (4, 15, 30), (4, 17, 0)),
                    event("Abgabe Physikprotokoll", (4, 18, 0), (4, 18, 30)),
                ],
                at(3, 8, 0).ms,
            );
            mails = vec![mail(
                "a",
                "kern@schule.example",
                "Referat",
                "Kannst du dein Referat auf Mittwoch vorziehen?",
                at(2, 16, 0).ms,
            )];
        }
        let mut runs = 0;
        println!(
            "== {} Tag (nachher)",
            if full { "voller" } else { "leerer" }
        );
        for step in 0..(24 * 12) {
            let clock = at(3, step / 12, (step % 12) * 5);
            let before = t.wakes().len();
            // As the scheduler does at the two times of the look, with Gmail and Google Calendar.
            let looking = may_write(&t.app, &clock).is_some()
                && clock.look().is_some_and(|key| !t.app.db.nudged(&key));
            let found = if looking {
                apps::unanswered(&mails, &[], clock.ms)
            } else {
                Vec::new()
            };
            if looking {
                settle_look(&t.app, &clock);
            }
            run_seen(
                &t.app,
                &clock,
                apps::Seen {
                    found,
                    rest: Vec::new(),
                },
            );
            while t.app.is_busy(&t.orbi.id) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            if t.wakes().len() > before {
                runs += 1;
                println!(
                    "-- {:02}:{:02}\n{}",
                    step / 12,
                    (step % 12) * 5,
                    t.wakes().last().unwrap()
                );
                t.went_well();
            }
        }
        println!("Läufe: {runs}");
        assert_eq!(runs == 0, !full);
    }
}
