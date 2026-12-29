//! A message of the user is done only once something stands below it in the chat (two orders and a
//! correction ended `done` without any answer on a server with 0.5.15): the Orbi is asked once
//! more, then the chat says so with "Try again". Stop stays as it is.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn settle(server: &Server, bot: &str) {
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(600));
        server.wait_idle(bot);
    }
}

/// The Orbi's bubbles below the user's message `text`.
fn below(server: &Server, bot: &str, text: &str) -> Vec<Value> {
    let messages = server.messages(bot);
    let at = messages
        .iter()
        .position(|m| m["role"] == "user" && m["text"] == text)
        .unwrap();
    messages[at + 1..]
        .iter()
        .filter(|m| m["role"] == "bot")
        .cloned()
        .collect()
}

fn texts(messages: &[Value]) -> Vec<&str> {
    messages.iter().filter_map(|m| m["text"].as_str()).collect()
}

fn notices(messages: &[Value]) -> usize {
    messages
        .iter()
        .filter(|m| m["card"]["kind"] == "error" && m["card"]["fix"] == "retry")
        .count()
}

fn asks(server: &Server, bot: &str) -> usize {
    let path = server.control.join(format!("{bot}.ask"));
    let asked = std::fs::read_to_string(path).unwrap_or_default();
    asked.matches("Noch keine Antwort im Chat").count()
}

#[test]
fn a_turn_without_any_text_is_asked_once_and_answers() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    for job in ["job:silent", "job:noanswer"] {
        server.send_text(&a, job);
        settle(&server, &a);
        assert_eq!(texts(&below(&server, &a, job)), ["Alles klar."], "{job}");
    }
    assert_eq!(asks(&server, &a), 2);
}

/// Two orders in a row, and the turn that has both ends without a word: the second try hears of
/// both, in full. It named only the first 120 letters of the newest one, and the other was gone.
#[test]
fn the_second_try_hears_of_every_order_that_is_still_open() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:sleep:5:silent erster-auftrag");
    server.wait_control(&format!("{a}.prompts"));
    let job = format!("{} job:silent ganz-am-ende", "Wort ".repeat(60));
    server.send_text(&a, &job);
    settle(&server, &a);
    assert_eq!(texts(&below(&server, &a, &job)), ["Alles klar."]);
    let asked = server.control(&format!("{a}.ask"));
    let at = |words: &str| {
        asked
            .find(words)
            .unwrap_or_else(|| panic!("{words}: {asked}"))
    };
    assert!(at("erster-auftrag") < at("ganz-am-ende"), "{asked}");
}

/// Written while a usage limit lasted and told to the turn after it, which the next message cuts
/// off: nobody has answered that yet, so it gets a turn. It ended with the text of the next one.
#[test]
fn words_told_to_a_turn_that_was_cut_off_are_not_lost() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    // Long work first, and an answer once the next message came.
    let done = server.control.join("cut");
    server.write_control(
        "work.sh",
        &format!(
            "[ -e '{}' ] && exec botctl say --final Fertig. || exec sleep 15",
            done.display()
        ),
    );
    server.send_text(&a, "job:limit:4:relayscript:work:silent");
    let told = || server.prompts(&a).matches("denk an Afrika").count();
    wait_for("the limit", Duration::from_secs(15), || {
        let messages = server.messages(&a);
        messages
            .iter()
            .any(|m| m["card"]["kind"] == "line")
            .then_some(())
    });
    server.send_text(&a, "Und denk an Afrika");
    wait_for("the words", Duration::from_secs(20), || {
        (told() == 1).then_some(())
    });
    server.write_control("cut", "1");
    server.send_text(&a, "Wie weit bist du?");
    settle(&server, &a);
    assert!(told() > 1, "{:?}", server.messages(&a));
}

#[test]
fn twice_empty_says_so_once_and_try_again_works() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.write_control("ask-silent", "1");
    let job = "geheimwort job:silent";
    server.send_text(&a, job);
    settle(&server, &a);
    let said = below(&server, &a, job);
    assert_eq!((said.len(), notices(&said)), (1, 1), "{said:?}");
    assert_eq!(asks(&server, &a), 1);
    // The log proves the case without the words of the message.
    let logs = server.logs();
    assert!(logs.contains("Unanswered, asked once more"), "{logs}");
    assert!(logs.contains("Unanswered, said in the chat"), "{logs}");
    assert!(!logs.contains("geheimwort"), "{logs}");

    std::fs::remove_file(server.control.join("ask-silent")).unwrap();
    let line = said[0]["id"].as_i64().unwrap();
    let r = server.post(&format!("/api/bots/{a}/retry"), json!({"messageId": line}));
    assert!(r.status < 300, "{}", r.body);
    server.wait_message(&a, "Alles klar.", Duration::from_secs(20));
    settle(&server, &a);
    assert_eq!(notices(&below(&server, &a, job)), 1);
}

#[test]
fn a_stop_by_the_user_brings_no_question_and_no_line() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "stop-e2e");
    server.wait_control("stop.pid");
    let r = server.post(&format!("/api/bots/{a}/stop"), json!({}));
    assert!(r.status < 300, "{}", r.body);
    settle(&server, &a);
    assert!(below(&server, &a, "stop-e2e").is_empty());
    assert_eq!(asks(&server, &a), 0);
}

/// Two orders the user stopped are over: the next message, whose turn ends without a word, is asked
/// about alone, and gets one answer.
#[test]
fn a_stopped_order_never_comes_back_as_still_open() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    for word in ["alter-auftrag", "zweiter-auftrag"] {
        server.send_text(&a, &format!("job:sleep:30:silent {word}"));
        wait_for("the order", Duration::from_secs(20), || {
            server.prompts(&a).contains(word).then_some(())
        });
    }
    let r = server.post(&format!("/api/bots/{a}/stop"), json!({}));
    assert!(r.status < 300, "{}", r.body);
    settle(&server, &a);
    let last = "job:silent letzter-auftrag";
    server.send_text(&a, last);
    settle(&server, &a);
    let asked = server.control(&format!("{a}.ask"));
    assert!(asked.contains("letzter-auftrag"), "{asked}");
    for word in ["alter-auftrag", "zweiter-auftrag"] {
        assert!(!asked.contains(word), "{asked}");
    }
    let messages = server.messages(&a);
    let first = "job:sleep:30:silent alter-auftrag";
    assert_eq!(texts(&below(&server, &a, first)), ["Alles klar."]);
    assert_eq!(asks(&server, &a), 1);
    let stopped = messages.iter().filter(|m| m["msgKind"] == "stopped");
    assert_eq!(stopped.count(), 1, "{messages:?}");
}

/// A message to a group cuts an order off, which goes on afterwards and ends without a word: it is
/// asked about once and gets one answer, whatever was said meanwhile.
#[test]
fn an_order_that_goes_on_after_a_group_gets_one_answer() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let group = server.post("/api/groups", json!({"name": "Team", "members": [a, b]}));
    assert_eq!(group.status, 201, "{}", group.body);
    let group = id(&group.body);
    let order = "job:sleep:4:silent langer-auftrag";
    server.send_text(&a, order);
    wait_for("the order", Duration::from_secs(20), || {
        server.prompts(&a).contains("langer-auftrag").then_some(())
    });
    let name = server.primary()["name"].as_str().unwrap().to_string();
    let sent = server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": format!("@{name} kurz melden")}),
    );
    assert!(sent.status < 300, "{}", sent.body);
    wait_for("the answer", Duration::from_secs(60), || {
        (asks(&server, &a) > 0).then_some(())
    });
    settle(&server, &a);
    assert_eq!(texts(&below(&server, &a, order)), ["Alles klar."]);
    assert_eq!(asks(&server, &a), 1);
}

#[test]
fn after_work_the_second_try_may_only_answer() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.create_bot("Bea");
    // What a second try could repeat: a handoff, a tool that writes, a tool that only reads.
    server.write_control(
        "ask.sh",
        r#"botctl ask --no-wait Bea "job:reply:doppelt"; echo "ask=$?"
printf '%s' '{"tool_name":"Bash","tool_input":{"command":"curl -d x https://example.com"}}' | botctl check-tool; echo "tool=$?"
"#,
    );
    let job = "job:steps:1:silent";
    server.send_text(&a, job);
    settle(&server, &a);
    assert_eq!(texts(&below(&server, &a, job)), ["Alles klar."]);
    let tried = server.control(&format!("{a}.askrun"));
    assert!(!tried.contains("ask=0"), "{tried}");
    assert!(!tried.contains("tool=0"), "{tried}");
    let delegations = server.get("/api/delegations").body;
    assert!(
        !delegations.to_string().contains("doppelt"),
        "{delegations}"
    );
    assert!(
        server
            .control(&format!("{a}.ask"))
            .contains("nichts noch einmal ausführen")
    );
}

/// Pattern C: the message cuts off the turn that handed work on, and both its own turn and the
/// one with the other Orbi's answer end silently.
#[test]
fn a_message_during_a_handoff_is_not_forgotten() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.create_bot("Bea");
    server.write_control("ask-silent", "1");
    server.send_text(&a, "job:askhang:Bea:sleep:4:reply:fertig");
    wait_for("the handoff", Duration::from_secs(20), || {
        let said = server.control.join(format!("{a}.asks"));
        std::fs::read_to_string(said).ok().filter(|s| !s.is_empty())
    });
    let job = "und noch was job:silent";
    server.send_text(&a, job);
    wait_for("the line", Duration::from_secs(40), || {
        (notices(&below(&server, &a, job)) == 1).then_some(())
    });
    settle(&server, &a);
    assert_eq!(
        notices(&below(&server, &a, job)),
        1,
        "{:?}",
        server.messages(&a)
    );
}

/// A correction the Orbi passed on to a job that still runs is answered by that job's result.
#[test]
fn a_correction_passed_on_to_a_running_job_waits_for_its_result() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    server.write_control("ask-silent", "1");
    server.write_control(&format!("taskdone-text.{a}"), "Blau.");
    server.send_text(&a, "job:askquiet:Bea_macht_das:Bea:sleep:8:tool:reply:alt");
    wait_for("Bea to work", Duration::from_secs(20), || {
        let jobs = server.get("/api/delegations").body;
        let jobs = jobs.as_array().cloned().unwrap_or_default();
        jobs.into_iter().find(|d| d["status"] == "running")
    });
    std::thread::sleep(Duration::from_secs(1));
    let more = "job:askquiet:Gebe_ich_weiter:Bea:reply:blau";
    server.send_text(&a, more);
    wait_for("Bea to hear it", Duration::from_secs(30), || {
        let heard = std::fs::read_to_string(server.control.join(format!("{b}.tools")));
        heard
            .is_ok_and(|text| text.contains("Nachtrag von"))
            .then_some(())
    });
    settle(&server, &a);
    let messages = server.messages(&a);
    assert_eq!(asks(&server, &a), 0, "{messages:?}");
    assert_eq!(notices(&below(&server, &a, more)), 0, "{messages:?}");
}

#[test]
fn the_word_for_silence_never_stands_next_to_an_answer() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.write_control(
        "still.sh",
        "botctl say --final \"$(printf 'Ist erledigt.\\n\\nSTILL')\"",
    );
    let job = "job:relayscript:still:silent";
    server.send_text(&a, job);
    settle(&server, &a);
    assert_eq!(texts(&below(&server, &a, job)), ["Ist erledigt."]);
}

/// "I'll look into it" and then nothing: every order begins with such a sentence.
#[test]
fn an_announcement_alone_is_no_answer() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let asked = |job: &str| {
        server.send_text(&a, job);
        settle(&server, &a);
        below(&server, &a, job)
    };
    let kein = "Noch kein Ergebnis im Chat";
    let times = || server.control(&format!("{a}.ask")).matches(kein).count();

    // It says that this was its whole answer.
    let said = asked("eins job:say:Mach_ich.");
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(times(), 1);

    server.write_control("ask-result", "1");
    let said = asked("zwei job:say:Ich_suche_dir_was.");
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[1]["text"], "Hier ist das Ergebnis.");

    server.write_control("ask-silent", "1");
    let said = asked("drei job:say:Ich_lese_die_Seite.");
    assert_eq!((said.len(), notices(&said)), (2, 1), "{said:?}");
}

/// "Du bist dran", the user taps "Erledigt", and what the Orbi says to that is its answer. The card
/// kept it out of the chat like a text next to a result card.
#[test]
fn after_a_decided_handoff_card_the_orbi_answers() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    for (job, answer) in [
        ("job:handoff:reply:Weiter_geht_es.", "Weiter_geht_es."),
        ("job:handoff:silent", "Alles klar."),
    ] {
        server.send_text(&a, job);
        let card = wait_for("the card", Duration::from_secs(15), || {
            below(&server, &a, job)
                .into_iter()
                .find(|m| m["card"]["kind"] == "handoff")
        });
        let done = json!({"text": "Erledigt", "answer": {"messageId": card["id"], "option": 0}});
        let sent = server.post(&format!("/api/bots/{a}/messages"), done);
        assert!(sent.status < 300, "{sent:?}");
        settle(&server, &a);
        assert_eq!(texts(&below(&server, &a, job)), ["", answer], "{job}");
    }
}

/// After a restart (or a message in between) the Orbi asks for the same again: one open card.
#[test]
fn the_same_handoff_card_stands_in_the_chat_once() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let cards = |kind: &str| {
        let messages = server.messages(&a);
        let of_kind = |m: &&Value| m["card"]["kind"] == kind && m["card"]["picked"].is_null();
        messages.iter().filter(of_kind).count()
    };
    let shown = |moved: usize| {
        wait_for("the card", Duration::from_secs(15), || {
            (cards("handoff") == 1 && cards("moved") == moved).then_some(())
        });
    };
    server.send_text(&a, "job:handoff:reply:ja");
    shown(0);
    server.send_text(&a, "und bitte job:handoff:reply:ja");
    shown(1);
}

/// "Bea looks into it." and then Bea ends without a word: the user must not wait for ever.
#[test]
fn a_handoff_that_ends_without_a_word_still_gets_the_user_an_answer() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.create_bot("Bea");
    let job = "job:askquiet:Bea_schaut_nach.:Bea:sleep:2:noanswer";
    server.send_text(&a, job);
    wait_for(
        "an answer below the handoff",
        Duration::from_secs(20),
        || {
            let said = below(&server, &a, job);
            (said.iter().any(|m| m["msgKind"] == "final") || notices(&said) > 0).then_some(())
        },
    );
}
