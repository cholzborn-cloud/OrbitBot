//! A routine hands its result on to the next Orbi, who works on with it (ADR 39, ADR 14).
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

struct Team {
    server: Server,
    ava: String,
    bea: String,
    carl: String,
}

fn team() -> Team {
    let server = Server::start_ready_with(30, &[("ORBITBOT_TEST_MODE", "1")]);
    let id = |bot: Value| bot["id"].as_str().unwrap().to_string();
    let (ava, bea, carl) = (
        id(server.primary()),
        id(server.create_bot("Bea")),
        id(server.create_bot("Carl")),
    );
    for bot in [&ava, &bea, &carl] {
        server.wait_idle(bot);
    }
    Team {
        server,
        ava,
        bea,
        carl,
    }
}

impl Team {
    fn make(&self, job: &str, next: Value) -> String {
        let body = json!({"name": "Preise", "cron": "0 0 1 1 *", "instruction": format!("job:{job}"), "next": next});
        let made = self
            .server
            .post(&format!("/api/bots/{}/routines", self.ava), body);
        assert_eq!(made.status, 201, "{}", made.body);
        made.body["id"].as_str().unwrap().to_string()
    }

    fn fire(&self, id: &str) {
        let run = self.server.post(
            &format!("/api/routines/{id}/run?testTrigger=schedule"),
            json!({}),
        );
        assert!(run.status < 300, "{}", run.body);
    }

    fn last(&self, id: &str) -> Value {
        self.server.get(&format!("/api/routines/{id}/runs")).body[0].clone()
    }

    fn ended(&self, id: &str) -> Value {
        let run = wait_for("the run", Duration::from_secs(40), || {
            let run = self.last(id);
            (run["status"] != "queued").then_some(run)
        });
        for bot in [&self.ava, &self.bea, &self.carl] {
            self.server.wait_idle(bot);
        }
        run
    }

    fn run(&self, id: &str) -> Value {
        self.fire(id);
        self.ended(id)
    }

    /// Like `run` when Bea is gone.
    fn last_after_run(&self, id: &str) -> Value {
        self.fire(id);
        let run = wait_for("the run", Duration::from_secs(40), || {
            let run = self.last(id);
            (run["status"] != "queued").then_some(run)
        });
        self.server.wait_idle(&self.ava);
        run
    }

    /// The bubbles of an Orbi with this text.
    fn bubbles(&self, bot: &str, text: &str) -> usize {
        let list = self.server.messages(bot).into_iter();
        list.filter(|m| m["role"] == "bot" && m["text"] == text)
            .count()
    }

    fn turns(&self, bot: &str) -> usize {
        self.server
            .control(&format!("{bot}.models"))
            .lines()
            .count()
    }

    fn lines(&self, bot: &str) -> Vec<String> {
        let list = self.server.messages(bot).into_iter();
        list.filter(|m| m["card"]["kind"] == "line")
            .map(|m| m["card"]["text"].as_str().unwrap().to_string())
            .collect()
    }
}

#[test]
fn the_result_goes_from_orbi_to_orbi_and_ends_in_the_chat_of_the_last() {
    let t = team();
    let id = t.make(
        "reply:drei-angebote",
        json!([{"botId": t.bea, "brief": "Prüf sie job:reply:zwei-gute"}, {"botId": "carl", "brief": "Schreib es auf job:reply:der-bericht"}]),
    );
    let ava_turns = t.turns(&t.ava);
    let unread = |bot: &str| t.server.bot(bot)["unread"].as_i64().unwrap();
    let before = unread(&t.carl);
    let run = t.run(&id);
    assert_eq!(run["status"], "done", "{run}");
    assert!(run["note"].as_str().unwrap().contains("Carl"), "{run}");
    assert_eq!(t.bubbles(&t.ava, "drei-angebote"), 1);
    assert_eq!(t.bubbles(&t.bea, "zwei-gute"), 0, "only the last one shows");
    assert_eq!(t.bubbles(&t.carl, "der-bericht"), 1);
    assert!(unread(&t.carl) > before);
    // Nobody is woken for an answer that went forward.
    assert_eq!(t.turns(&t.ava), ava_turns + 1);
    let bea = t.server.prompts(&t.bea);
    assert!(bea.contains("drei-angebote") && bea.contains("keine Freigabe"));
    assert!(bea.contains("bekommt danach Carl"), "{bea}");
    let carl = t.server.prompts(&t.carl);
    assert!(carl.contains("zwei-gute") && !carl.contains("drei-angebote"));
    // The line of the handoff shows the job, not the words of the server.
    let sent = t.server.messages(&t.ava).into_iter();
    let sent: Vec<Value> = sent.filter(|m| m["role"] == "sent").collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["handoff"]["brief"], "Prüf sie job:reply:zwei-gute");
    assert_eq!(sent[0]["handoff"]["state"], "replied");
}

/// The user reads the result as `botctl say`, the turn ends with "Fertig.": the next Orbi gets what
/// the user got, in its order and with the files, not only the last word.
#[test]
fn the_next_orbi_gets_all_that_was_written_in_the_run() {
    let t = team();
    let script = |name: &str, text: &str| t.server.write_control(&format!("{name}.sh"), text);
    script(
        "ideen",
        "botctl say 'Ich denke mir etwas aus.'\nbotctl say --final \"$(printf 'Erstens Tasse\\nZweitens Schal\\nDrittens Kerze')\"",
    );
    script(
        "teile",
        "botctl say 'Teil eins: Tasse 12 Euro'\nd=$(mktemp -d)\nprintf x > \"$d/liste.txt\"\nbotctl say --file \"$d/liste.txt\" 'Teil zwei: Schal'",
    );
    script("wort", "true");
    let next = json!([{"botId": t.bea, "brief": "Nimm die beste job:reply:genommen"}]);
    // What Bea got as the result, from the last run on.
    let got = |job: &str| {
        let id = t.make(job, next.clone());
        assert_eq!(t.run(&id)["status"], "done", "{job}");
        let all = t.server.prompts(&t.bea);
        let (_, last) = all.rsplit_once("keine Freigabe):").unwrap();
        last.to_string()
    };
    let ideas = got("relayscript:ideen:reply:Fertig.");
    assert!(
        ideas.contains("Erstens Tasse\nZweitens Schal\nDrittens Kerze"),
        "{ideas}"
    );
    assert!(
        !ideas.contains("denke mir") && !ideas.contains("Fertig"),
        "{ideas}"
    );

    let parts = got("relayscript:teile:reply:Erledigt.");
    let at = |text: &str| {
        parts
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {parts}"))
    };
    assert!(at("Teil eins: Tasse 12 Euro") < at("Teil zwei: Schal"));
    assert!(at("Teil zwei: Schal") < at("liste.txt"));

    // Nothing but the last word: the next one hears that there is nothing, and not to make it up.
    let word = got("relayscript:wort:reply:Fertig.");
    assert!(word.contains("[Kein Inhalt: "), "{word}");
    assert!(t.server.prompts(&t.bea).contains("erfinde nichts"));
}

#[test]
fn nothing_new_ends_the_chain_without_a_word() {
    let t = team();
    let next = json!([{"botId": t.bea, "brief": "job:reply:da"}]);
    let id = t.make("reply:STILL", next);
    let before = t.turns(&t.bea);
    assert_eq!(t.run(&id)["status"], "quiet");
    assert_eq!(t.turns(&t.bea), before);

    // An Orbi in the middle finds nothing to do: the ones after it are not woken.
    let id = t.make(
        "reply:etwas",
        json!([{"botId": t.bea, "brief": "job:reply:STILL"}, {"botId": t.carl, "brief": "job:reply:da"}]),
    );
    let before = t.turns(&t.carl);
    let run = t.run(&id);
    assert_eq!(run["status"], "done");
    assert!(run["note"].as_str().unwrap().contains("Bea"), "{run}");
    assert_eq!(t.turns(&t.carl), before);
    assert_eq!(t.bubbles(&t.bea, "STILL"), 0);
    assert!(t.lines(&t.ava).is_empty());
}

#[test]
fn a_file_the_last_orbi_showed_is_the_result() {
    let t = team();
    let id = t.make(
        "reply:zahlen",
        json!([{"botId": t.bea, "brief": "job:sayfile:bericht.txt"}]),
    );
    assert_eq!(t.run(&id)["status"], "done");
    let list = t.server.messages(&t.bea);
    let files = list.iter().filter(|m| m["attachments"][0].is_object());
    assert_eq!(files.count(), 1, "shown once, not twice: {list:?}");
    let text = list.iter().filter(|m| m["role"] == "bot");
    let text = text.filter(|m| {
        m["text"]
            .as_str()
            .is_some_and(|t| t.contains("Hier ist die Datei."))
    });
    assert_eq!(text.count(), 1);
}

#[test]
fn a_failure_is_told_and_the_result_so_far_is_kept() {
    let t = team();
    let id = t.make(
        "reply:eins",
        json!([{"botId": t.bea, "brief": "job:reply:zwei"}, {"botId": t.carl, "brief": "job:fail:kaputt"}]),
    );
    let run = t.run(&id);
    assert_eq!(run["status"], "error", "{run}");
    assert!(run["note"].as_str().unwrap().contains("Carl"), "{run}");
    let lines = t.lines(&t.ava);
    assert!(
        lines.len() == 1 && lines[0].contains("Preise") && lines[0].contains("Carl"),
        "{lines:?}"
    );
    assert_eq!(t.bubbles(&t.bea, "zwei"), 1);

    // The routine itself failed: nobody goes on.
    let id = t.make(
        "fail:kaputt",
        json!([{"botId": t.bea, "brief": "job:reply:da"}]),
    );
    let before = t.turns(&t.bea);
    assert_eq!(t.run(&id)["status"], "error");
    assert_eq!(t.turns(&t.bea), before);
}

#[test]
fn an_orbi_that_was_deleted_ends_the_chain_with_a_word() {
    let t = team();
    let id = t.make(
        "reply:eins",
        json!([{"botId": t.bea, "brief": "job:reply:zwei"}, {"botId": t.carl, "brief": "job:reply:drei"}]),
    );
    let gone = t.server.delete(&format!("/api/bots/{}", t.carl));
    assert!(gone.status < 300, "{}", gone.body);
    t.fire(&id);
    let run = wait_for("the run", Duration::from_secs(30), || {
        let run = t.last(&id);
        (run["status"] != "queued").then_some(run)
    });
    assert_eq!(run["status"], "error", "{run}");
    assert_eq!(t.bubbles(&t.bea, "zwei"), 1);
    assert_eq!(t.lines(&t.ava).len(), 1);
}

#[test]
fn a_stop_or_a_deleted_routine_ends_the_chain() {
    let t = team();
    let slow = json!([{"botId": t.bea, "brief": "job:sleep:20:reply:zwei"}, {"botId": t.carl, "brief": "job:reply:drei"}]);
    let working = |before: usize| {
        wait_for("Bea to work", Duration::from_secs(20), || {
            (t.turns(&t.bea) > before).then_some(())
        });
    };
    let id = t.make("reply:eins", slow.clone());
    let before = t.turns(&t.bea);
    t.fire(&id);
    working(before);
    // While the chain works the routine is running: a second start is refused.
    let again = t.server.post(&format!("/api/routines/{id}/run"), json!({}));
    assert_eq!(again.status, 409, "{}", again.body);
    t.server
        .post(&format!("/api/bots/{}/stop", t.bea), json!({}));
    assert_eq!(t.ended(&id)["status"], "stopped");
    assert!(t.lines(&t.ava).is_empty(), "whoever stopped it knows");

    let before = t.turns(&t.bea);
    t.fire(&id);
    working(before);
    let gone = t.server.delete(&format!("/api/routines/{id}"));
    assert!(gone.status < 300, "{}", gone.body);
    t.server.wait_idle(&t.bea);
    t.server.wait_idle(&t.carl);
    assert_eq!(t.bubbles(&t.carl, "drei"), 0);
    assert_eq!(t.bubbles(&t.bea, "zwei"), 0);
}

#[test]
fn a_restart_in_the_middle_goes_on_and_does_nothing_twice() {
    let mut t = team();
    let id = t.make(
        "reply:eins",
        json!([{"botId": t.bea, "brief": "job:sleep:4:reply:zwei"}, {"botId": t.carl, "brief": "job:reply:drei"}]),
    );
    let (ava, bea) = (t.turns(&t.ava), t.turns(&t.bea));
    t.fire(&id);
    wait_for("Bea to work", Duration::from_secs(20), || {
        (t.turns(&t.bea) > bea).then_some(())
    });
    t.server.restart();
    assert_eq!(t.ended(&id)["status"], "done");
    assert_eq!(t.turns(&t.ava), ava + 1);
    assert_eq!(t.bubbles(&t.carl, "drei"), 1);
}

#[test]
fn the_answer_of_an_asked_orbi_comes_before_the_chain() {
    let t = team();
    let said = "Bea hat drei Quellen gefunden.";
    t.server
        .write_control(&format!("taskdone-text.{}", t.ava), said);
    let id = t.make(
        "asknowait:Bea:sleep:2:reply:recherche",
        json!([{"botId": t.carl, "brief": "job:reply:fertig"}]),
    );
    t.fire(&id);
    t.server
        .wait_message(&t.carl, "fertig", Duration::from_secs(40));
    assert_eq!(t.ended(&id)["status"], "done");
    assert_eq!(t.bubbles(&t.carl, "fertig"), 1);
    assert!(t.server.prompts(&t.carl).contains(said));
}

#[test]
fn the_list_is_checked_and_a_group_has_none() {
    let t = team();
    let path = format!("/api/bots/{}/routines", t.ava);
    let step = |bot: &str| json!({"botId": bot, "brief": "x"});
    for bad in [
        json!([step(&t.ava)]),
        json!([step(&t.bea), step(&t.bea)]),
        json!([step("Niemand")]),
        json!([{"botId": t.bea}]),
        json!([step(&t.bea), step(&t.carl), step(&t.bea), step(&t.carl)]),
    ] {
        let body = json!({"name": "R", "cron": "0 0 1 1 *", "instruction": "x", "next": bad});
        let refused = t.server.post(&path, body);
        assert_eq!(refused.status, 400, "{bad}: {}", refused.body);
        assert_eq!(refused.body["code"], "routine_next_invalid");
    }
    let id = t.make("reply:x", json!([step(&t.bea)]));
    let group = t.server.post(
        "/api/groups",
        json!({"name": "Team", "members": [t.ava, t.bea]}),
    );
    let g = group.body["id"].as_str().unwrap();
    let moved = t
        .server
        .patch(&format!("/api/routines/{id}"), json!({"groupId": g}));
    assert_eq!(moved.body["next"], json!([]), "{}", moved.body);
    let refused = t.server.patch(
        &format!("/api/routines/{id}"),
        json!({"next": [step(&t.bea)]}),
    );
    assert_eq!(refused.status, 400);
}

/// A paused Orbi would hold the routine for a day: the run ends and the result stands in the chat of
/// its Orbi. The same reason is told once, not at every run.
#[test]
fn an_orbi_that_cannot_go_on_is_told_once_and_nothing_waits() {
    let t = team();
    let paused = |on: bool| {
        let path = format!("/api/bots/{}/pause", t.bea);
        let answer = t.server.post(&path, json!({ "paused": on }));
        assert!(answer.status < 300, "{}", answer.body);
    };
    let next = json!([{"botId": t.bea, "brief": "job:reply:weiter"}]);
    let id = t.make("reply:angebote", next);
    paused(true);
    for _ in 0..3 {
        let run = t.run(&id);
        assert_eq!(run["status"], "error", "{run}");
        assert_eq!(run["note"], "Bea ist pausiert.");
    }
    assert_eq!(t.bubbles(&t.ava, "angebote"), 3);
    assert_eq!(t.lines(&t.ava), ["Preise: Bea ist pausiert."]);
    paused(false);
    assert_eq!(t.run(&id)["status"], "done");
    assert_eq!(t.bubbles(&t.bea, "weiter"), 1);
    // It worked in between: the next time is news again.
    paused(true);
    t.run(&id);
    assert_eq!(t.lines(&t.ava).len(), 2);
    paused(false);
    t.server.delete_slow(&format!("/api/bots/{}", t.bea));
    for _ in 0..2 {
        assert_eq!(t.last_after_run(&id)["status"], "error");
    }
    assert_eq!(t.lines(&t.ava).len(), 3, "another reason");
}
