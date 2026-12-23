//! Group requests (D15, changed by D29 to D31 on 2026-12-08): the members read each other and
//! every member's text is a bubble in time order; nothing is folded and no routing line is written.
//! The first member that speaks is the voice and sums up. The fake harness answers group turns by
//! their prompt (see `fixtures/fake_claude.sh`).

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

fn rows(server: &Server, group: &str) -> Vec<Value> {
    server
        .get(&format!("/api/groups/{group}/messages"))
        .body
        .as_array()
        .unwrap()
        .clone()
}

fn wait_row(server: &Server, group: &str, text: &str) -> Value {
    wait_for(
        format!("group message {text}"),
        Duration::from_secs(20),
        || rows(server, group).into_iter().find(|m| m["text"] == text),
    )
}

/// The members talk one after the other: only a moment with nobody on is the end.
fn wait_quiet(server: &Server, ids: &[&String]) {
    let mut quiet = 0;
    while quiet < 4 {
        let before = server.control("group.rounds").len();
        ids.iter().for_each(|id| server.wait_idle(id));
        std::thread::sleep(Duration::from_millis(150));
        let still = ids.iter().all(|id| server.bot(id)["working"] == false);
        quiet = if still && server.control("group.rounds").len() == before {
            quiet + 1
        } else {
            0
        };
    }
}

/// Rows a user sees as bubbles of an Orbi: not a handoff line, not an old member line.
fn bubbles(all: &[Value]) -> Vec<&Value> {
    all.iter()
        .filter(|m| {
            !m["sender"].is_null() && m["kind"].is_null() && m["msgKind"] != json!("member")
        })
        .collect()
}

fn members(all: &[Value]) -> Vec<&Value> {
    all.iter().filter(|m| m["msgKind"] == "member").collect()
}

fn routes(all: &[Value]) -> Vec<&Value> {
    all.iter().filter(|m| m["kind"] == "route").collect()
}

struct Team {
    server: Server,
    g: String,
    p: String,
    w: String,
    h: String,
}

fn team() -> Team {
    let server = Server::start_ready(30);
    let p = id(&server.primary());
    let w = id(&server.create_bot("Worker"));
    let h = id(&server.create_bot("Helper"));
    let made = server.post("/api/groups", json!({"name": "Team", "members": [p, w, h]}));
    assert_eq!(made.status, 201, "{made:?}");
    let g = made.body["id"].as_str().unwrap().to_string();
    Team { server, g, p, w, h }
}

impl Team {
    fn say(&self, text: &str) {
        let sent = self.server.post(
            &format!("/api/groups/{}/messages", self.g),
            json!({"text": text}),
        );
        assert_eq!(sent.status, 202, "{sent:?}");
    }

    fn settle(&self) {
        wait_quiet(&self.server, &[&self.p, &self.w, &self.h]);
    }

    fn all(&self) -> Vec<Value> {
        rows(&self.server, &self.g)
    }

    fn voice(&self, request: i64) -> Option<String> {
        let db = rusqlite::Connection::open(self.server.root.join("data/orbitbot.sqlite")).unwrap();
        db.query_row(
            "SELECT voice FROM group_requests WHERE request_id = ?",
            [request],
            |r| r.get(0),
        )
        .ok()
        .flatten()
    }
}

#[test]
fn every_member_speaks_in_the_open() {
    let t = team();
    t.say("Was meint ihr dazu?");
    wait_row(&t.server, &t.g, &format!("group-all-{}", t.p));
    t.settle();
    let all = t.all();
    let shown = bubbles(&all);
    // Three members spoke: three bubbles, in time order, nothing folded, no routing line (D29).
    assert!(
        (3..=5).contains(&shown.len()),
        "the user sees {} bubbles: {all:#?}",
        shown.len()
    );
    assert!(members(&all).is_empty(), "{all:#?}");
    assert!(routes(&all).is_empty(), "{all:#?}");
    let ids: Vec<i64> = all.iter().map(|m| m["id"].as_i64().unwrap()).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "{ids:?}");
    let root = all.iter().find(|m| m["sender"].is_null()).unwrap();
    for bubble in &shown {
        assert_eq!(bubble["requestId"], root["id"], "{bubble:?}");
    }
    // The first to speak is the voice; the others still read each other.
    let voice = shown[0]["sender"].as_str().unwrap().to_string();
    assert_eq!(
        t.voice(root["id"].as_i64().unwrap()).as_deref(),
        Some(voice.as_str())
    );
    let prompts = t.server.prompts(&voice);
    for line in shown.iter().filter(|m| m["sender"] != voice.as_str()) {
        let text = line["text"].as_str().unwrap();
        if text.starts_with("group-all-") {
            assert!(
                prompts.contains(text),
                "the voice never read {line:?}\n{prompts}"
            );
        }
    }
    // Every member's result is new for the user.
    let listed = t.server.get("/api/groups");
    let group = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == t.g.as_str())
        .unwrap();
    assert_eq!(group["unread"], shown.len(), "{group:#?}");
}

#[test]
fn a_single_addressed_member_is_the_voice_without_route_line() {
    let t = team();
    t.say("@Worker bitte antworte kurz");
    wait_row(&t.server, &t.g, &format!("group-answer-{}", t.w));
    t.settle();
    let all = t.all();
    assert!(routes(&all).is_empty(), "{all:#?}");
    assert!(members(&all).is_empty(), "{all:#?}");
    assert_eq!(bubbles(&all).len(), 1);
    let root = all.iter().find(|m| m["sender"].is_null()).unwrap();
    assert_eq!(t.voice(root["id"].as_i64().unwrap()), Some(t.w.clone()));
}

#[test]
fn members_called_by_name_answer_without_the_job_question() {
    // 2026-12-23: "Orbi: nenn drei …. Milo: sag danach …" went to everyone, the server asked
    // Orbi whether another job fits better, and Orbi's finished answer never came.
    let t = team();
    t.server.write_control("job-silent", "");
    t.server.write_control(&format!("group-wait.{}", t.h), "");
    t.say("Worker: nenn drei Orte. Helper: sag danach, welcher der beste ist.");
    wait_row(&t.server, &t.g, &format!("group-due-{}", t.h));
    t.settle();
    let all = t.all();
    let texts: Vec<&str> = bubbles(&all)
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    // The one that waited comes after the result it needs.
    assert_eq!(
        texts[..2],
        [format!("group-part-{}", t.w), format!("group-due-{}", t.h)],
        "{all:#?}"
    );
    for bot in [&t.p, &t.w, &t.h] {
        assert!(!t.server.prompts(bot).contains("Noch nicht gesendet"));
    }
    assert!(!t.server.prompts(&t.p).contains("[group]"));
}

#[test]
fn an_answer_the_job_question_held_back_still_reaches_the_group() {
    // Everyone writes an answer and then leaves it to the others: the lead gets the one turn that
    // must answer, knows that its text was never sent, and when it stays silent again the server
    // posts that text.
    let t = team();
    t.server.write_control("job-silent", "");
    t.server.write_control("group-must-silent", "");
    t.say("Was meint ihr dazu?");
    t.settle();
    let all = t.all();
    let shown = bubbles(&all);
    assert_eq!(shown.len(), 1, "{all:#?}");
    let who = shown[0]["sender"].as_str().unwrap();
    assert_eq!(shown[0]["text"], format!("group-all-{who}"));
    assert!(
        t.server
            .prompts(who)
            .contains("wurde nicht gesendet, niemand hat ihn gesehen")
    );
}

#[test]
fn a_lead_alone_adds_no_route_line() {
    let t = team();
    // Only Helper is in charge; Worker and Primary stay silent.
    t.server.write_control(&format!("group-one.{}", t.h), "");
    t.say("group-one");
    wait_row(&t.server, &t.g, "group-one-answer");
    t.settle();
    let all = t.all();
    assert!(routes(&all).is_empty(), "{all:#?}");
    assert!(members(&all).is_empty(), "{all:#?}");
    let root = all.iter().find(|m| m["sender"].is_null()).unwrap();
    assert_eq!(t.voice(root["id"].as_i64().unwrap()), Some(t.h.clone()));
}

#[test]
fn the_voice_sums_up() {
    let t = team();
    // Worker is addressed alone (so it is the voice) and hands a part to Helper with @.
    t.say("@Worker group-ask");
    wait_row(&t.server, &t.g, &format!("group-closed-{}", t.w));
    t.settle();
    let all = t.all();
    let closed = format!("group-closed-{}", t.w);
    assert_eq!(
        all.iter().filter(|m| m["text"] == closed.as_str()).count(),
        1
    );
    // Helper's part is its own bubble before the voice's summary; nothing is folded (D29, D31).
    let shown = bubbles(&all);
    let helper = shown.iter().position(|m| m["sender"] == t.h.as_str());
    let summary = shown.iter().position(|m| m["text"] == closed.as_str());
    assert!(helper.is_some() && helper < summary, "{all:#?}");
    assert!(
        members(&all).is_empty() && routes(&all).is_empty(),
        "{all:#?}"
    );
}

#[test]
fn welcome_and_routine_rounds_keep_their_bubbles() {
    let server = Server::start_ready(30);
    let p = id(&server.primary());
    let h = id(&server.create_bot("Helper"));
    let made = server.post(
        "/api/groups",
        json!({"name": "Neu", "members": [p, h], "welcome": true}),
    );
    let g = made.body["id"].as_str().unwrap().to_string();
    wait_row(&server, &g, &format!("group-hello-lead-{p}"));
    wait_row(&server, &g, &format!("group-hello-{h} @Helper"));
    wait_quiet(&server, &[&p, &h]);
    let all = rows(&server, &g);
    assert_eq!(bubbles(&all).len(), 2, "{all:#?}");
    assert!(
        members(&all).is_empty() && routes(&all).is_empty(),
        "{all:#?}"
    );
}

#[test]
fn a_handoff_from_a_group_shows_in_the_group_not_the_direct_chat() {
    let t = team();
    t.say("@Primary job:ask:Helper:reply:erledigt");
    let line = wait_for("the group's handoff line", Duration::from_secs(30), || {
        rows(&t.server, &t.g)
            .into_iter()
            .find(|m| m["kind"] == "handoff" && m["handoff"]["state"] == "replied")
    });
    assert_eq!(line["sender"], t.p.as_str());
    assert!(line["delegationId"].is_i64(), "{line:?}");
    assert_eq!(line["handoff"]["toBot"], t.h.as_str());
    assert_eq!(line["handoff"]["reply"], "erledigt");
    t.settle();
    // Not in the asker's direct chat; the asked Orbi's own chat keeps its `peer` turn.
    let direct = t.server.messages(&t.p);
    assert!(
        direct.iter().all(|m| m["role"] != "sent"),
        "the direct chat got a note: {direct:#?}"
    );
    let theirs = t.server.messages(&t.h);
    assert!(theirs.iter().any(|m| m["role"] == "peer"));
    // The line is no discussion and no unread message.
    let all = t.all();
    assert_eq!(
        all.iter().filter(|m| m["kind"] == "handoff").count(),
        1,
        "{all:#?}"
    );
    let listed = t.server.get("/api/groups");
    let group = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == t.g.as_str())
        .unwrap();
    let expected = bubbles(&all).len();
    assert_eq!(group["unread"], expected, "{group:#?}");
}

#[test]
fn each_member_has_its_own_budget_in_a_group_request() {
    let t = team();
    // Four in-between texts of one member: the third is held and becomes its final answer.
    t.say("@Worker job:sayrec:Eins:sayrec:Zwei:sayrec:Drei:sayrec:Vier:silent");
    wait_row(&t.server, &t.g, "Vier");
    t.settle();
    let all = t.all();
    let kinds: Vec<&str> = all
        .iter()
        .filter(|m| m["sender"] == t.w.as_str())
        .map(|m| m["msgKind"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(kinds, ["interim", "interim", "final"], "{all:#?}");
    assert_eq!(all.last().unwrap()["text"], "Vier");
}

/// Cards in a group (live test round 2: hotels came as a list there): the card goes on the Orbi's
/// bubble in the group, a second show of the turn joins it.
#[test]
fn a_card_shown_in_a_group_turn_lands_on_the_group_bubble() {
    let t = team();
    t.server.write_control(
        "cards.sh",
        "d=$(mktemp -d)\n\
         cat > \"$d/h.json\" <<'EOF'\n{\"type\":\"map\",\"title\":\"Wien\",\"items\":[{\"name\":\"Hotel Beispiel\",\"lat\":48.2,\"lon\":16.37}]}\nEOF\n\
         cat > \"$d/t.json\" <<'EOF'\n{\"type\":\"calendar\",\"items\":[{\"date\":\"2027-05-21\",\"title\":\"Anreise\"}]}\nEOF\n\
         botctl show \"$d/h.json\" --text 'Drei Hotels.'\n\
         botctl show \"$d/t.json\"\n",
    );
    t.say("@Worker job:relayscript:cards:silent");
    let row = wait_for("the card in the group", Duration::from_secs(40), || {
        rows(&t.server, &t.g)
            .into_iter()
            .find(|m| m["card"]["kind"] == "stack")
    });
    assert_eq!(row["sender"], t.w.as_str(), "{row}");
    assert_eq!(row["text"], "Drei Hotels.", "{row}");
    assert_eq!(row["card"]["cards"][0]["type"], "map", "{row}");
    assert_eq!(row["card"]["cards"][1]["type"], "calendar", "{row}");
}
