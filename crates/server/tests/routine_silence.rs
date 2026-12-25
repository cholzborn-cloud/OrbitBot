//! Routines that found nothing (ADR 39): no message, no "Routine gestartet" line, only the entry in
//! the history. A routine that has to report always reports, and an error is never silent.
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn primary(server: &Server) -> String {
    server.primary()["id"].as_str().unwrap().to_string()
}

/// Makes a routine that only runs when asked and returns its id. `extra` are more fields of it.
fn make(server: &Server, bot: &str, name: &str, instruction: &str, extra: Value) -> String {
    let mut body = json!({"name": name, "cron": "0 0 1 1 *", "instruction": instruction});
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    let made = server.post(&format!("/api/bots/{bot}/routines"), body);
    assert_eq!(made.status, 201, "{}", made.body);
    made.body["id"].as_str().unwrap().to_string()
}

/// Runs the routine as the clock does and returns the record of the finished run.
fn run(server: &Server, id: &str) -> Value {
    let run = server.post(
        &format!("/api/routines/{id}/run?testTrigger=schedule"),
        json!({}),
    );
    assert!(run.status < 300, "{}", run.body);
    wait_for("the run", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] != "queued").then(|| runs[0].clone())
    })
}

fn start() -> Server {
    Server::start_ready_with(30, &[("ORBITBOT_TEST_MODE", "1")])
}

/// What the chat shows of the routine: its start lines and the Orbi's bubbles after `after`.
fn shown(server: &Server, bot: &str, after: i64) -> Vec<String> {
    let list = server.messages(bot).into_iter();
    list.filter(|m| m["id"].as_i64().unwrap() > after)
        .filter(|m| m["role"] == "bot" || m["role"] == "routine")
        .filter(|m| m["cardAnswer"] != true)
        .map(|m| {
            format!(
                "{}:{}",
                m["role"].as_str().unwrap(),
                m["text"].as_str().unwrap()
            )
        })
        .collect()
}

fn newest(server: &Server, bot: &str) -> i64 {
    let ids = server.messages(bot);
    ids.iter()
        .filter_map(|m| m["id"].as_i64())
        .max()
        .unwrap_or(0)
}

#[test]
fn a_clock_routine_without_news_leaves_only_an_entry_in_the_history() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    for job in ["reply:STILL", "saythen:STILL:STILL", "silent", "noanswer"] {
        let id = make(
            &server,
            &bot,
            "Paket",
            &format!("Wenn es da ist: job:{job}"),
            json!({}),
        );
        assert_eq!(run(&server, &id)["status"], "quiet", "{job}");
    }
    server.wait_idle(&bot);
    assert_eq!(shown(&server, &bot, before), Vec::<String>::new());
}

#[test]
fn a_run_with_news_stays_in_the_chat() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    let id = make(
        &server,
        &bot,
        "Paket",
        "job:reply:Dein-Paket-ist-da",
        json!({"report": "news"}),
    );
    assert_eq!(run(&server, &id)["status"], "done");
    let shown = shown(&server, &bot, before);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert!(shown[1].contains("Dein-Paket-ist-da"), "{shown:?}");
}

#[test]
fn a_routine_that_always_reports_is_asked_again_and_then_reports() {
    let server = start();
    let bot = primary(&server);
    let id = make(
        &server,
        &bot,
        "Wasser",
        "job:quietonce:reply:Trink-Wasser",
        json!({"report": "always"}),
    );
    assert_eq!(run(&server, &id)["status"], "done");
    server.wait_message(&bot, "Trink-Wasser", Duration::from_secs(20));
    let prompts = server.prompts(&bot);
    assert!(prompts.contains("meldet sich immer"), "{prompts}");
}

/// Neither the word for silence nor "nothing new" as the closing text gets lost.
#[test]
fn a_routine_that_always_reports_says_that_nothing_is_new() {
    let server = start();
    let bot = primary(&server);
    let id = make(
        &server,
        &bot,
        "Morgenbriefing",
        "job:saythen:STILL:Heute_gibt_es_nichts_Neues.",
        json!({"report": "always"}),
    );
    assert_eq!(run(&server, &id)["status"], "done");
    server.wait_message(&bot, "Heute gibt es nichts Neues.", Duration::from_secs(20));
}

#[test]
fn a_routine_that_always_reports_never_ends_unseen() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    let always = json!({"report": "always"});
    let id = make(&server, &bot, "Erinnerung", "job:reply:STILL", always);
    let run = run(&server, &id);
    assert_eq!(run["status"], "error", "{run}");
    server.wait_idle(&bot);
    let shown = shown(&server, &bot, before);
    assert!(
        shown
            .iter()
            .any(|t| t.starts_with("bot:") && t.contains("Erinnerung")),
        "{shown:?}"
    );
}

#[test]
fn an_error_is_never_silent() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    let id = make(
        &server,
        &bot,
        "Paket",
        "job:fail:boom",
        json!({"report": "news"}),
    );
    assert_eq!(run(&server, &id)["status"], "error");
    assert_eq!(shown(&server, &bot, before).len(), 2);
}

/// "Jetzt ausführen" by hand answers: the line stays and says that nothing was new.
#[test]
fn a_run_by_hand_says_that_nothing_was_new() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    let id = make(
        &server,
        &bot,
        "Paket",
        "job:reply:STILL",
        json!({"report": "news"}),
    );
    server.post(&format!("/api/routines/{id}/run"), json!({}));
    wait_for("the run", Duration::from_secs(20), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] == "quiet").then_some(())
    });
    let line = server
        .messages(&bot)
        .into_iter()
        .find(|m| m["role"] == "routine");
    let line = line.expect("the line of the run");
    assert!(line["id"].as_i64().unwrap() > before);
    assert_eq!(line["card"]["quiet"], true, "{line}");
}

#[test]
fn a_group_routine_without_news_leaves_no_message() {
    let server = start();
    let bot = primary(&server);
    let helper = server.create_bot("Helper")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let group = server.post(
        "/api/groups",
        json!({"name": "Team", "members": [bot, helper]}),
    );
    let group = group.body["id"].as_str().unwrap().to_string();
    let texts = |server: &Server| -> Vec<Value> {
        let list = server.get(&format!("/api/groups/{group}/messages")).body;
        let list = list["messages"]
            .as_array()
            .or(list.as_array())
            .unwrap()
            .clone();
        list.into_iter()
            .filter(|m| !m["routine"].is_null())
            .collect()
    };
    let fields = json!({"groupId": group, "report": "news"});
    let id = make(&server, &bot, "Kasse", "job:reply:STILL", fields);
    wait_for("the welcome to end", Duration::from_secs(30), || {
        let run = server.post(
            &format!("/api/routines/{id}/run?testTrigger=schedule"),
            json!({}),
        );
        (run.status < 300).then_some(())
    });
    wait_for("the run", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] == "quiet").then_some(())
    });
    assert_eq!(texts(&server), Vec::<Value>::new());
}

#[test]
fn the_way_a_routine_reports_is_stored_and_never_read_from_its_words() {
    let server = start();
    let bot = primary(&server);
    let words = "Schreib mir jeden Morgen meinen Schlafwert, Tipps nur wenn er unter 70 liegt";
    let id = make(&server, &bot, "Morgenbriefing", words, json!({}));
    let get = |id: &str| {
        let list = server.get(&format!("/api/bots/{bot}/routines")).body;
        let list = list.as_array().unwrap().iter();
        list.clone().find(|r| r["id"] == id).unwrap().clone()
    };
    assert_eq!(get(&id)["report"], "open");
    assert_eq!(get(&id)["reports"], "open");
    let path = format!("/api/routines/{id}");
    assert_eq!(server.patch(&path, json!({"report": "always"})).status, 200);
    assert_eq!(get(&id)["reports"], "always");
    assert_eq!(server.patch(&path, json!({"report": "open"})).status, 200);
    assert_eq!(get(&id)["report"], "open");
    assert_eq!(get(&id)["reports"], "open");
    assert_eq!(server.patch(&path, json!({"report": null})).status, 200);
    assert_eq!(get(&id)["report"], Value::Null);
    assert_eq!(get(&id)["reports"], Value::Null);
    assert_eq!(server.patch(&path, json!({"report": "nie"})).status, 400);
}

/// A routine of 0.5.11 has nothing stored: it hears the old words and nothing of it is hidden,
/// whatever its text reads like.
#[test]
fn a_routine_from_before_runs_as_before() {
    let server = start();
    let bot = primary(&server);
    for (name, words) in [
        (
            "Schlaf",
            "Schreib mir den Schlafwert, Tipps nur wenn er unter 70 liegt.",
        ),
        (
            "Posteingang",
            "Räum den Posteingang auf. Kein Bericht nötig.",
        ),
    ] {
        let id = make(
            &server,
            &bot,
            name,
            &format!("{words} job:reply:STILL"),
            json!({}),
        );
        let old = server.patch(&format!("/api/routines/{id}"), json!({"report": null}));
        assert_eq!(old.status, 200);
        let (before, runs) = (newest(&server, &bot), server.prompts(&bot).len());
        assert_eq!(run(&server, &id)["status"], "done", "{name}");
        server.wait_idle(&bot);
        let shown = shown(&server, &bot, before);
        assert_eq!(shown.len(), 1, "only its start line: {shown:?}");
        let prompts = server.prompts(&bot);
        let prompt = &prompts[runs..];
        let as_before = "botctl say --final \"<Text>\"`, und schreibst danach keinen Schlusstext. Gibt es nach dem Auftrag nichts zu melden, beendest du den Turn ohne Text und ohne `botctl say`, auch ohne einen Satz darüber.";
        assert!(prompt.contains(as_before), "{prompt}");
        assert!(!prompt.contains("das eine Wort STILL"), "{prompt}");
        assert_eq!(prompt.matches("Lauf einer Routine").count(), 1, "one run");
    }
}

/// Small models end a background turn with the word for silence whatever they wrote before it.
#[test]
fn what_went_wrong_reaches_the_chat_with_the_word_for_silence_next_to_it() {
    let server = start();
    let bot = primary(&server);
    server.write_control(
        "mitstill.sh",
        "botctl say --final \"$(printf 'Die Seite war nicht erreichbar.\\n\\nSTILL')\"",
    );
    server.write_control("nurstill.sh", "botctl say --final STILL");
    for job in ["relayscript:mitstill:silent", "reply:Fehler-503.\\nSTILL"] {
        for report in ["news", "open", "always"] {
            let before = newest(&server, &bot);
            let fields = json!({"report": report});
            let id = make(&server, &bot, "Preis", &format!("job:{job}"), fields);
            assert_eq!(run(&server, &id)["status"], "done", "{job} {report}");
            server.wait_idle(&bot);
            let shown = shown(&server, &bot, before);
            assert_eq!(shown.len(), 2, "{job} {report}: {shown:?}");
            let said = ["bot:Die Seite war nicht erreichbar.", "bot:Fehler-503."];
            assert!(said.contains(&shown[1].as_str()), "{shown:?}");
        }
    }
    // Only the word: nothing goes out, and the Orbi hears that.
    let fields = json!({"report": "news"});
    let id = make(
        &server,
        &bot,
        "Preis",
        "job:relayscript:nurstill:silent",
        fields,
    );
    assert_eq!(run(&server, &id)["status"], "quiet");
    let heard = server.control(&format!("{bot}.nurstill"));
    assert!(heard.contains("Nichts gesendet"), "{heard}");
}

/// A routine whose words name the weather or appointments gets the module along, like the same wish
/// in the chat (a morning overview gave up without a try, 2026-12-25). What a webhook sent does not count.
#[test]
fn a_routine_brings_the_module_of_its_wish() {
    let server = start();
    let bot = primary(&server);
    let modules = server.root.join("share/prompts/modules");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("alltag.md"), "# Alltag\n").unwrap();
    let id = make(
        &server,
        &bot,
        "Morgens",
        "Wetter und Termine heute job:reply:ok",
        json!({}),
    );
    run(&server, &id);
    server.wait_idle(&bot);
    let prompts = server.prompts(&bot);
    assert!(prompts.contains("Das Modul `alltag.md`"), "{prompts}");

    // A reminder names a meeting, it does not ask for the calendar.
    let words = "Erinnere Anna an den Termin mit Tom um 15 Uhr job:reply:erinnert";
    let id = make(&server, &bot, "Tom", words, json!({}));
    run(&server, &id);
    server.wait_idle(&bot);
    let prompts = server.prompts(&bot);
    let turn = prompts
        .split("\n---\n")
        .find(|p| p.contains("[routine]") && p.contains("Termin mit Tom"));
    assert!(
        !turn
            .expect("the turn of the reminder")
            .contains("Das Modul `alltag.md`")
    );

    let fields = json!({"webhook": true});
    let id = make(&server, &bot, "Haus", "job:reply:von-aussen", fields);
    let list = server.get(&format!("/api/bots/{bot}/routines")).body;
    let mut list = list.as_array().unwrap().iter();
    let key = list.find(|r| r["id"] == id.as_str()).unwrap()["webhookKey"].clone();
    let sent = server.post_with_bearer(
        &format!("/hooks/routines/{id}"),
        key.as_str(),
        r#"{"text": "Wie wird das Wetter morgen?"}"#,
    );
    assert_eq!(sent.status, 202, "{sent:?}");
    server.wait_message(&bot, "von-aussen", Duration::from_secs(20));
    let prompts = server.prompts(&bot);
    let turn = prompts
        .split("\n---\n")
        .find(|p| p.contains("[routine]") && p.contains("Wie wird das Wetter morgen?"));
    assert!(
        !turn
            .expect("the turn of the webhook")
            .contains("Das Modul `alltag.md`")
    );
}

const GAVE_UP: &str = "job:saythen:Ich_konnte_in_diesem_Lauf_nichts_abrufen.:STILL";

/// A run that only says that it could not get anything, and used nothing, is asked once to try.
#[test]
fn a_routine_that_gives_up_without_a_try_is_asked_once_to_try() {
    let server = start();
    let bot = primary(&server);
    let before = newest(&server, &bot);
    for how in ["always", "news", "open"] {
        let id = make(&server, &bot, "Morgens", GAVE_UP, json!({"report": how}));
        assert_eq!(run(&server, &id)["status"], "done", "{how}");
        server.wait_idle(&bot);
    }
    let prompts = server.prompts(&bot);
    let asked = prompts
        .matches("Du hast gemeldet, dass etwas nicht abrufbar war")
        .count();
    assert_eq!(asked, 3, "once for each run: {prompts}");
    // It tried again in vain: the chat says so once for each run.
    let shown = shown(&server, &bot, before);
    let told = shown.iter().filter(|t| t.starts_with("bot:")).count();
    assert_eq!(told, 3, "{shown:?}");
}

/// A weather card is no try for the calendar and the mails (a morning overview on 2026-12-25).
#[test]
fn a_card_does_not_count_as_a_try_for_the_missing_parts() {
    let server = start();
    let bot = primary(&server);
    server.write_control(
        "karte.sh",
        r#"printf '{"type":"weather","city":"Köln","icon":"cloud","temp":4,"cond":"Bewölkt"}' > wetter.json
botctl show wetter.json --text "Das Wetter ist da."
botctl say --final "Die Termine und Mails konnte ich nicht abrufen.""#,
    );
    let always = json!({"report": "always"});
    let id = make(
        &server,
        &bot,
        "Morgens",
        "job:relayscript:karte:silent",
        always,
    );
    assert_eq!(run(&server, &id)["status"], "done");
    server.wait_idle(&bot);
    let prompts = server.prompts(&bot);
    let asked = prompts
        .matches("Du hast gemeldet, dass etwas nicht abrufbar war")
        .count();
    assert_eq!(asked, 1, "{prompts}");

    // Only the weather, without a word about the calendar: asked too, and the order stands again
    // behind the module it brought.
    let modules = server.root.join("share/prompts/modules");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("alltag.md"), "# Alltag\n").unwrap();
    let words = "Wetter und Termine aus meinem Kalender job:reply:Heute-12-Grad";
    let id = make(&server, &bot, "Früh", words, json!({"report": "always"}));
    assert_eq!(run(&server, &id)["status"], "done");
    server.wait_idle(&bot);
    let prompts = server.prompts(&bot);
    let asked = prompts
        .matches("Zum Auftrag dieser Routine gehören Termine oder Mails")
        .count();
    assert_eq!(asked, 1, "{prompts}");
    let turn = prompts
        .split("\n---\n")
        .find(|p| p.contains("[routine]") && p.contains("aus meinem Kalender"))
        .expect("the turn of the routine");
    let (_, after) = turn
        .split_once("Hier endet die Anleitung.")
        .expect("the end");
    assert!(after.contains(words), "{after}");
}

/// What the second try brings is the answer, also when it is only the closing text.
#[test]
fn the_second_try_of_a_routine_reaches_the_chat() {
    for job in ["reply:Heute-12-Grad", "sayfin:Heute-12-Grad:silent"] {
        let server = start();
        let bot = primary(&server);
        let always = json!({"report": "always"});
        let id = make(
            &server,
            &bot,
            "Morgens",
            &format!("job:refuseonce:{job}"),
            always,
        );
        assert_eq!(run(&server, &id)["status"], "done");
        server.wait_message(&bot, "Heute-12-Grad", Duration::from_secs(20));
    }
}

/// A result, and a page that is down, are no reason to ask.
#[test]
fn a_routine_with_a_result_is_not_asked_to_try() {
    let server = start();
    let bot = primary(&server);
    for text in ["Heute_12_Grad.", "Die_Seite_war_nicht_erreichbar."] {
        let job = format!("job:saythen:{text}:STILL");
        let id = make(&server, &bot, "Morgens", &job, json!({"report": "always"}));
        assert_eq!(run(&server, &id)["status"], "done");
    }
    server.wait_idle(&bot);
    let prompts = server.prompts(&bot);
    assert!(
        !prompts.contains("Du hast gemeldet, dass etwas"),
        "{prompts}"
    );
}
