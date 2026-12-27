//! The say gate of ADR 23: at most four interim bubbles (announcement plus three interims) per request, `--final`, the held last
//! text, the replace of a final answer, the shape and the unfinished-answer checks. The fake
//! harness runs the `job:` of the message (`sayrec`, `sayfin`, `saylongfin` in
//! `fixtures/fake_claude.sh`); it records every `botctl say` as "exit|output" in `$bot.says`.

mod common;

use common::{Server, wait_for};
use rusqlite::Connection;
use serde_json::Value;
use std::time::Duration;

/// What `botctl say --final` prints.
const FINAL: &str = "0|Gesendet. Das Ergebnis steht im Chat. Ist damit alles erledigt, beende den Turn ohne weiteren Text, auch wenn du aufgefordert wirst, dich zu melden.";

/// What it prints when the text took the place of another answer.
const REPLACED: &str = "0|Gesendet. Das hat deine vorige Antwort ersetzt, sie ist nicht mehr im Chat. Fehlt jetzt etwas daraus, schick alles zusammen noch einmal mit `botctl say --final`. Das Ergebnis steht im Chat. Ist damit alles erledigt, beende den Turn ohne weiteren Text, auch wenn du aufgefordert wirst, dich zu melden.";

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn db(server: &Server) -> Connection {
    Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap()
}

/// The Orbi's bubbles with a text, oldest first: (text, msg_kind).
fn bubbles(server: &Server, bot: &str) -> Vec<(String, Option<String>)> {
    let db = db(server);
    let mut statement = db
        .prepare("SELECT text, msg_kind FROM messages WHERE bot_id = ? AND role = 'bot' AND text != '' AND id > (SELECT MIN(id) FROM messages WHERE role = 'user' AND text LIKE 'job:%') ORDER BY id")
        .unwrap();
    statement
        .query_map([bot], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn kinds(server: &Server, bot: &str) -> Vec<String> {
    bubbles(server, bot)
        .into_iter()
        .map(|(_, kind)| kind.unwrap_or_else(|| "-".into()))
        .collect()
}

fn says(server: &Server, bot: &str) -> Vec<String> {
    server
        .control(&format!("{bot}.says"))
        .lines()
        .map(String::from)
        .collect()
}

fn settle(server: &Server, bot: &str) {
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(bot);
}

fn count(server: &Server, sql: &str) -> i64 {
    db(server).query_row(sql, [], |r| r.get(0)).unwrap()
}

const EIGHT: &str = "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:sayrec:Fuenfter_Stand_ist_da:sayrec:Sechster_Stand_ist_da:silent";

#[test]
fn eight_says_post_four_then_the_held_last_one() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, EIGHT);
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log.len(), 8, "{log:?}");
    assert!(log[..4].iter().all(|l| l == "0|Gesendet."), "{log:?}");
    assert!(
        log[4..]
            .iter()
            .all(|l| l.starts_with("0|Nicht gesendet:") && l.contains("--final")),
        "{log:?}"
    );
    let shown = bubbles(&server, &a);
    assert_eq!(
        shown,
        [
            ("Plan steht fest".to_string(), Some("interim".to_string())),
            ("Quelle liegt vor".to_string(), Some("interim".to_string())),
            (
                "Erster Stand ist da".to_string(),
                Some("interim".to_string())
            ),
            (
                "Zweiter Stand ist da".to_string(),
                Some("interim".to_string())
            ),
            (
                "Sechster Stand ist da".to_string(),
                Some("final".to_string())
            ),
        ]
    );
    // The held texts are stored, away from the messages, and all released by the one final.
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 4);
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL"
        ),
        0
    );
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM messages WHERE text LIKE 'Dritter%' OR text LIKE 'Vierter%' OR text LIKE 'Fuenfter%'"
        ),
        0
    );
}

#[test]
fn a_final_after_held_interims_arrives_uncapped() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:sayfin:Das_Ergebnis_ist_fertig.:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert!(log[4].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert!(log[5].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert_eq!(log[6], FINAL, "{log:?}");
    assert_eq!(
        kinds(&server, &a),
        ["interim", "interim", "interim", "interim", "final"]
    );
    // The final answer was there: the held text is not posted on top of it.
    assert_eq!(bubbles(&server, &a).len(), 5);
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL"
        ),
        0
    );
}

#[test]
fn count_spans_task_done_and_continuation() {
    // A usage limit ends the first turn; the continuation is the same request.
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:limit:2:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:silent",
    );
    wait_for("the continuation", Duration::from_secs(60), || {
        (says(&server, &a).len() >= 10).then_some(())
    });
    settle(&server, &a);
    let log = says(&server, &a);
    // The continuation runs the job again from the top: the repeats are held as noise, then
    // the fifth bubble of the request already hits the cap.
    assert_eq!(log.len(), 10, "{log:?}");
    assert!(log[4].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert!(log[8].contains("genug Zwischenmeldungen"), "{log:?}");
    assert!(log[9].contains("genug Zwischenmeldungen"), "{log:?}");
    let kinds = kinds(&server, &a);
    assert_eq!(
        kinds.iter().filter(|k| *k == "interim").count(),
        4,
        "{kinds:?}"
    );
    assert_eq!(
        kinds.iter().filter(|k| *k == "final").count(),
        1,
        "{kinds:?}"
    );
}

#[test]
fn the_answer_of_a_handoff_counts_for_the_same_request() {
    // [task done]: the answer turn of the asker belongs to the request of the asked turn.
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    server.create_bot("Bea");
    server.write_control("taskdone-sayrec", "");
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:ask:Bea:sleep:3:reply:spaet",
    );
    wait_for("the [task done] turn", Duration::from_secs(40), || {
        server
            .control(&format!("{a}.taskdone"))
            .contains("[task done]")
            .then_some(())
    });
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log.len(), 6, "{log:?}");
    assert!(log[4].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert!(log[5].starts_with("0|Nicht gesendet:"), "{log:?}");
    let shown = bubbles(&server, &a);
    assert_eq!(
        shown.last().unwrap(),
        &(
            "Vierter Stand ist da".to_string(),
            Some("final".to_string())
        ),
        "{shown:?}"
    );
}

#[test]
fn held_texts_survive_restart() {
    let mut server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:hangonce",
    );
    server.wait_control(&format!("{a}.hang"));
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 2);
    server.restart();
    wait_for(
        "the held text to be posted",
        Duration::from_secs(30),
        || {
            bubbles(&server, &a)
                .iter()
                .any(|(text, kind)| {
                    text == "Vierter Stand ist da" && kind.as_deref() == Some("final")
                })
                .then_some(())
        },
    );
    // The row is marked just after the bubble is saved.
    wait_for(
        "the held row to be released",
        Duration::from_secs(10),
        || {
            (count(
                &server,
                "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL",
            ) == 0)
                .then_some(())
        },
    );
}

#[test]
fn noise_is_held_and_a_warning_never() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Ich_schaue_mal:sayrec:Lage_klar_Seite_laeuft:sayrec:Lage_klar_Seite_laeuft:sayrec:Moment:sayrec:Das_geht_nicht:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log.len(), 5, "{log:?}");
    // The first sentence may be an announcement; the repeat and the one word are noise.
    assert_eq!(log[0], "0|Gesendet.", "{log:?}");
    assert_eq!(log[1], "0|Gesendet.", "{log:?}");
    assert!(log[2].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert!(log[3].starts_with("0|Nicht gesendet:"), "{log:?}");
    assert_eq!(
        log[4], "0|Gesendet.",
        "a failure word is never held: {log:?}"
    );
}

#[test]
fn second_final_replaces_one_bubble() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayfin:Die_Farbe_ist_Blau.:sayfin:Korrigiert~_Die_Farbe_ist_Rot.:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log, [FINAL, REPLACED], "{log:?}");
    let all: Vec<Value> = server
        .messages(&a)
        .into_iter()
        .filter(|m| m["role"] == "bot" && m["requestId"].is_i64())
        .collect();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["text"], "Korrigiert: Die Farbe ist Rot.");
    assert_eq!(all[0]["msgKind"], "final");
    assert!(all[0]["correctedAt"].is_null(), "{}", all[0]);
}

#[test]
fn second_final_replaces_quietly_without_a_correction_line() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayfin:Die_Farbe_ist_Blau.:sayfin:Die_Farbe_ist_Rot.:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log, [FINAL, REPLACED], "{log:?}");
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0, "Die Farbe ist Rot.");
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM messages WHERE corrected_at IS NOT NULL"
        ),
        0
    );
}

#[test]
fn replace_after_a_user_message_posts_new() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayfin:Die_Farbe_ist_Blau.:sleep:4:sayfin:Die_Farbe_ist_Rot.:silent",
    );
    wait_for("the first final", Duration::from_secs(20), || {
        (bubbles(&server, &a).len() == 1).then_some(())
    });
    // The user answers the first final answer: it must stay as it was.
    server.send_text(&a, "Danke, gut so");
    wait_for("the second final", Duration::from_secs(30), || {
        (says(&server, &a).len() == 2).then_some(())
    });
    settle(&server, &a);
    let shown: Vec<_> = bubbles(&server, &a)
        .into_iter()
        .filter(|(text, kind)| kind.as_deref() == Some("final") && text.starts_with("Die Farbe"))
        .map(|(text, _)| text)
        .collect();
    assert_eq!(shown, ["Die Farbe ist Blau.", "Die Farbe ist Rot."]);
    let corrected = count(
        &server,
        "SELECT COUNT(*) FROM messages WHERE corrected_at IS NOT NULL",
    );
    assert_eq!(corrected, 0);
}

#[test]
fn a_long_answer_without_headings_is_accepted() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:saylongfin:silent");
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log, [FINAL, FINAL], "{log:?}");
    assert_eq!(bubbles(&server, &a).len(), 1);
}

#[test]
fn unfinished_answer_queues_one_text_check() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayfin:Ich_mache_jetzt_den_Rest.:sayfin:Ich_mache_jetzt_den_Rest.:silent",
    );
    let check = wait_for("the text check", Duration::from_secs(30), || {
        let text = server.control(&format!("{a}.textcheck"));
        (!text.is_empty()).then_some(text)
    });
    settle(&server, &a);
    assert_eq!(check.matches("\n---\n").count(), 1, "{check}");
    let log = says(&server, &a);
    assert!(log[0].contains("noch offen"), "{log:?}");
    assert_eq!(log[1], FINAL, "{log:?}");
    // One event, never a user message: it waives nothing (ADR 16), and the user sees no bubble.
    let card: String = db(&server)
        .query_row(
            "SELECT card FROM messages WHERE role = 'event' ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let card: Value = serde_json::from_str(&card).unwrap();
    assert_eq!(card["textCheck"], true, "{card}");
    assert!(card["continues"].is_i64(), "{card}");
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM messages WHERE role = 'event' AND json_extract(card, '$.textCheck') = 1"
        ),
        1
    );
    assert_eq!(bubbles(&server, &a).len(), 1);
}

#[test]
fn agent_turns_are_not_capped() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.send_text(
        &a,
        "job:ask:Bea:sayrec:Eins_zwei:sayrec:Drei_vier:sayrec:Fuenf_sechs:sayrec:Sieben_acht:reply:fertig",
    );
    wait_for("Bea's says", Duration::from_secs(30), || {
        (says(&server, &b).len() >= 4).then_some(())
    });
    settle(&server, &a);
    let log = says(&server, &b);
    assert!(log.iter().all(|l| l == "0|Gesendet."), "{log:?}");
    // Nothing of an [agent] turn is a bubble of the request.
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 0);
}
// Review fixes of slices 2 and 3.

#[test]
fn the_closing_text_after_interims_is_the_result() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:sayrec:Ich_lege_zwei_Orbis_an:reply:Fertig");
    settle(&server, &a);
    assert_eq!(
        bubbles(&server, &a),
        [
            (
                "Ich lege zwei Orbis an".to_string(),
                Some("interim".to_string())
            ),
            ("Fertig".to_string(), Some("final".to_string())),
        ]
    );
}

#[test]
fn a_closing_text_that_repeats_the_interim_takes_its_place() {
    // Prod 0.3.3 (Coder): the whole answer as an interim `say`, then the same answer as the
    // closing text. One bubble, the interim's row, now the final.
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Eine_Variable_ist_ein_benannter_Speicherplatz_im_Programm,_in_dem_ein_Wert_liegt,_zum_Beispiel_alter_=_16._Du_kannst_den_Wert_später_lesen_oder_ändern.:reply:Eine_Variable_ist_ein_benannter_Speicherplatz_im_Programm,_in_dem_ein_Wert_liegt,_zum_Beispiel_`alter_=_16`._Du_kannst_den_Wert_später_lesen_oder_ändern.",
    );
    settle(&server, &a);
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(
        shown[0].0.contains("`alter"),
        "the final text took the place: {shown:?}"
    ); // `reply:` keeps its underscores
    assert_eq!(shown[0].1.as_deref(), Some("final"));
}

#[test]
fn no_closing_text_after_a_final() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:sayfin:Das_ist_das_Ergebnis.:reply:Zweiter_Text");
    settle(&server, &a);
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, "Das ist das Ergebnis.");
}

#[test]
fn no_closing_text_after_a_card() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:card:reply:Ich_habe_dir_eine_Karte_geschickt");
    settle(&server, &a);
    assert!(
        bubbles(&server, &a).is_empty(),
        "{:?}",
        bubbles(&server, &a)
    );
}

#[test]
fn the_closing_text_is_posted_when_nothing_was_shown() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:reply:Fertig");
    settle(&server, &a);
    assert_eq!(
        bubbles(&server, &a)
            .iter()
            .map(|b| b.0.as_str())
            .collect::<Vec<_>>(),
        ["Fertig"]
    );
}

#[test]
fn a_refused_final_is_kept_and_posted_when_nothing_better_follows() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // An interim went out, then a final that sounds unfinished is refused once and never sent again.
    server.send_text(
        &a,
        "job:sayrec:Erster_Stand_ist_da:sayfin:Ich_mache_jetzt_den_Rest.:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert!(log[1].starts_with("1|"), "{log:?}");
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(shown[1].1.as_deref(), Some("final"), "{shown:?}");
    assert_eq!(shown[1].0, "Ich mache jetzt den Rest.", "{shown:?}");
}

#[test]
fn a_better_final_after_a_refused_one_wins() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayfin:Ich_mache_jetzt_den_Rest.:sayfin:Kurz_und_fertig.:silent",
    );
    settle(&server, &a);
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, "Kurz und fertig.");
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL"
        ),
        0
    );
}

#[test]
fn a_failure_report_passes_the_interim_cap() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Das_geht_nicht_der_Zugang_fehlt:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log[4], "0|Gesendet.", "{log:?}");
    let shown = bubbles(&server, &a);
    assert_eq!(shown.len(), 5, "{shown:?}");
    assert_eq!(shown[4].0, "Das geht nicht der Zugang fehlt");
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 0);
}

#[test]
fn a_stopped_turn_drops_its_held_texts_for_good() {
    let mut server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:hang",
    );
    server.wait_control(&format!("{a}.hang"));
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 2);
    assert_eq!(
        server
            .post(&format!("/api/bots/{a}/stop"), serde_json::json!({}))
            .status,
        200
    );
    server.wait_idle(&a);
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id = 0"
        ),
        2,
        "closed without a bubble"
    );
    // A restart days later does not post it as an answer.
    server.restart();
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        bubbles(&server, &a)
            .iter()
            .all(|(text, _)| text != "Vierter Stand ist da"),
        "{:?}",
        bubbles(&server, &a)
    );
}

#[test]
fn a_failed_turn_posts_its_last_held_text_before_the_error_line() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:fail:Boom",
    );
    settle(&server, &a);
    let all = server.messages(&a);
    let held_at = all
        .iter()
        .position(|m| m["text"] == "Vierter Stand ist da" && m["msgKind"] == "final")
        .unwrap_or_else(|| panic!("the held text was posted: {all:?}"));
    let error_at = all
        .iter()
        .position(|m| m["error"] == true)
        .unwrap_or_else(|| panic!("an error line: {all:?}"));
    assert!(held_at < error_at, "{all:?}");
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL"
        ),
        0
    );
}

#[test]
fn the_restart_continuation_belongs_to_its_order_and_names_it_once() {
    let mut server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(
        &a,
        "job:sayrec:Plan_steht_fest:sayrec:Quelle_liegt_vor:sayrec:Erster_Stand_ist_da:sayrec:Zweiter_Stand_ist_da:sayrec:Dritter_Stand_ist_da:sayrec:Vierter_Stand_ist_da:hangonce",
    );
    server.wait_control(&format!("{a}.hang"));
    let order: i64 = count(
        &server,
        "SELECT MIN(id) FROM messages WHERE role = 'user' AND text LIKE 'job:%'",
    );
    server.restart();
    wait_for("the continuation to end", Duration::from_secs(30), || {
        (count(
            &server,
            "SELECT COUNT(*) FROM messages WHERE role = 'event' AND status = 'done'",
        ) >= 1)
            .then_some(())
    });
    server.wait_idle(&a);
    let (text, card): (String, String) = db(&server)
        .query_row(
            "SELECT text, card FROM messages WHERE role = 'event' AND json_extract(card, '$.continues') IS NOT NULL ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("a continuation with a card");
    let card: Value = serde_json::from_str(&card).unwrap();
    assert_eq!(card["continues"], order, "{card}");
    // The turn quotes the order once (the reminder); the text of the event does not.
    assert!(!text.contains("Auftrag:"), "{text}");
    let prompts = server.prompts(&a);
    assert_eq!(
        prompts.matches("Dazu gehört dieser Auftrag").count(),
        1,
        "{prompts}"
    );
    // One answer: the held text went out as the final of the same request, once.
    let finals = bubbles(&server, &a)
        .into_iter()
        .filter(|(text, kind)| text == "Vierter Stand ist da" && kind.as_deref() == Some("final"))
        .count();
    assert_eq!(finals, 1);
}

#[test]
fn a_say_of_an_older_botctl_is_never_gated() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // No feature header: five says all reach the chat as before, none is held, none is "interim".
    server.send_text(
        &a,
        "job:oldsay:Eins_zwei:oldsay:Drei_vier:oldsay:Fuenf_sechs:oldsay:Sieben_acht:oldsay:Neun_zehn:silent",
    );
    settle(&server, &a);
    let log = says(&server, &a);
    assert_eq!(log.len(), 5, "{log:?}");
    assert!(log.iter().all(|l| !l.contains("Nicht gesendet")), "{log:?}");
    assert_eq!(bubbles(&server, &a).len(), 5);
    assert_eq!(count(&server, "SELECT COUNT(*) FROM held_says"), 0);
    // The next turn tells the Orbi that its `botctl` does not know `--final`.
    server.send_text(&a, "job:silent");
    settle(&server, &a);
    assert!(
        server.prompts(&a).contains("kennt `--final` noch nicht"),
        "{}",
        server.prompts(&a)
    );
}

#[test]
fn a_current_botctl_is_not_told_it_lacks_final() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:sayfin:Alles_fertig_so.:silent");
    settle(&server, &a);
    server.send_text(&a, "job:silent");
    settle(&server, &a);
    assert!(
        !server.prompts(&a).contains("kennt `--final` noch nicht"),
        "{}",
        server.prompts(&a)
    );
}

#[test]
fn a_final_answer_waits_while_an_asked_orbi_still_works() {
    // Live test 2026-12-07: "Research arbeitet noch" went out as the final answer.
    let server = Server::start_ready_with(30, &[("ASK_WAIT_SECS", "1")]);
    let a = id(&server.primary());
    server.create_bot("Bea");
    server.create_bot("Cem");
    server.send_text(
        &a,
        "job:fanfin:Bea:+Cem:Coder_meldet_42,_Research_kommt_noch.",
    );
    let mut said = Vec::new();
    for _ in 0..100 {
        said = says(&server, &a);
        if said.len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].starts_with("1|") && said[0].contains("arbeitet noch"),
        "{said:?}"
    );
    // Sent again on purpose: it goes through once.
    assert!(said[1].starts_with("0|"), "{said:?}");
}

/// The order card and the pay card are the card of a buying wish: no "you showed no card" turn
/// after `botctl order create`.
#[test]
fn an_order_counts_as_the_card_of_a_buying_wish() {
    let server = Server::start_ready_with(30, &[("SHOP_TEST_ORIGIN", "http://127.0.0.1:4242")]);
    let a = id(&server.primary());
    // Without an address the order is refused and an address form appears instead.
    let saved = server.post(
        "/api/secrets",
        serde_json::json!({"name": "Zuhause", "kind": "address", "values": {"name": "Anna Muster", "street": "Weg 1", "zip": "80331", "city": "München", "country": "DE"}}),
    );
    assert!(saved.status < 300, "{}", saved.body);
    server.write_control(
        "order.sh",
        r#"cd "$(mktemp -d)" && printf '%s' '{"checkoutUrl":"http://127.0.0.1:4242/checkout","items":[{"name":"Kaffeebohnen","qty":1}],"totalCents":1290,"idemKey":"k1"}' > o.json && botctl order create --json o.json --text "Der Kaffee kostet 12,90 €.""#,
    );
    server.send_text(
        &a,
        "job:relayscript:order:sayfin:Die_Bezahlkarte_liegt_hier.:silent kauf mir neue Schuhe",
    );
    settle(&server, &a);
    let output = server.control(&format!("{a}.order"));
    assert!(output.contains("Die Bezahlkarte ist im Chat"), "{output}");
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM messages WHERE role = 'event' AND json_extract(card, '$.textCheck') = 1"
        ),
        0
    );
    // One sentence above the cards; the text the Orbi sent under them did not get through.
    let with_text = |text: &str| {
        count(
            &server,
            &format!("SELECT COUNT(*) FROM messages WHERE role = 'bot' AND text LIKE '{text}%'"),
        )
    };
    assert_eq!(with_text("Der Kaffee kostet"), 1);
    assert_eq!(with_text("Die%Bezahlkarte"), 0);
}

/// A final of a later turn (here: after another Orbi's answer) with other words is a new bubble:
/// the first result must not vanish before the user saw it (user test, 2026-12-22).
#[test]
fn a_final_of_a_later_turn_leaves_the_earlier_result_standing() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.create_bot("Bea");
    server.write_control(&format!("taskdone-sayfinal.{a}"), "Die Routine ist weg.");
    server.write_control(
        "two.sh",
        r#"botctl say --final "Nichts wurde geloescht oder verschickt." >/dev/null; botctl ask --no-wait Bea job:reply:erledigt >/dev/null"#,
    );
    server.send_text(&a, "job:relayscript:two:silent");
    let texts = || {
        bubbles(&server, &a)
            .into_iter()
            .map(|b| b.0)
            .collect::<Vec<_>>()
    };
    for _ in 0..200 {
        if texts().iter().any(|t| t == "Die Routine ist weg.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    settle(&server, &a);
    let shown = texts();
    assert_eq!(
        shown,
        [
            "Nichts wurde geloescht oder verschickt.",
            "Die Routine ist weg."
        ],
        "says: {:?}",
        says(&server, &a)
    );
}

/// A result held after an earlier one of the same request (here: the answer after a handoff, sent
/// without `--final` when the in-between texts are used up) reaches the chat, not the void.
#[test]
fn a_held_result_after_an_earlier_one_still_reaches_the_chat() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.create_bot("Bea");
    server.write_control(
        &format!("taskdone-saytext.{a}"),
        "Die Fluege kosten jetzt 300 Euro.",
    );
    server.send_text(
        &a,
        "job:sayrec:Ich_suche_zuerst_die_Hotels:sayrec:Ich_pruefe_noch_die_Bahn:sayfin:Die_Hotels_sind_gefunden.:asknowait:Bea:reply:Preise",
    );
    server.wait_message(&a, "Die Fluege kosten", Duration::from_secs(30));
    settle(&server, &a);
    let said = bubbles(&server, &a);
    let said: Vec<&str> = said.iter().map(|(text, _)| text.as_str()).collect();
    assert!(said.contains(&"Die Hotels sind gefunden."), "{said:?}");
    assert_eq!(
        said.iter().filter(|t| t.contains("Die Fluege")).count(),
        1,
        "{said:?}"
    );
    assert_eq!(
        count(
            &server,
            "SELECT COUNT(*) FROM held_says WHERE released_message_id IS NULL"
        ),
        0
    );
}
