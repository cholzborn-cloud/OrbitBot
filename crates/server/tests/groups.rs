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
    team_on(Server::start_ready(30))
}

/// All three members at work at once.
fn busy_team() -> Team {
    team_on(Server::start_ready_with(
        30,
        &[("MAX_CONCURRENT_RUNS", "3")],
    ))
}

fn team_on(server: Server) -> Team {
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
fn the_same_answer_again_is_asked_about_once() {
    // The final text of a turn: the lead's goes out, the others hear that it was answered.
    let t = busy_team();
    t.server.write_control("job-silent", "");
    t.say("Was meint ihr zur Group?");
    t.settle();
    assert_eq!(texts(&t), [format!("group-all-{}", t.p)]);
}

#[test]
fn a_member_that_sends_its_answer_a_second_time_is_heard() {
    let t = busy_team();
    let sends = each_sends(
        &t,
        [
            "Samstag, der 26. Dezember",
            "Der Termin ist Samstag",
            "Der Termin: Samstag|Der Termin: Samstag",
        ],
    );
    t.say(&format!("Wann ist der Termin? {sends}"));
    t.settle();
    assert_eq!(
        texts(&t),
        ["Samstag, der 26. Dezember", "Der Termin: Samstag"]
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
    // Six in-between texts of one member: the fifth is held and becomes its final answer.
    t.say("@Worker job:sayrec:Eins:sayrec:Zwei:sayrec:Drei:sayrec:Vier:sayrec:Fuenf:sayrec:Sechs:silent");
    wait_row(&t.server, &t.g, "Sechs");
    t.settle();
    let all = t.all();
    let kinds: Vec<&str> = all
        .iter()
        .filter(|m| m["sender"] == t.w.as_str())
        .map(|m| m["msgKind"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        kinds,
        ["interim", "interim", "interim", "interim", "final"],
        "{all:#?}"
    );
    assert_eq!(all.last().unwrap()["text"], "Sechs");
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

/// The prompt of the turn that answers the message with `marker`.
fn turn_with(server: &Server, bot: &str, marker: &str) -> String {
    wait_for(
        format!("a turn for {marker}"),
        Duration::from_secs(20),
        || {
            server
                .prompts(bot)
                .split("\n---\n")
                .filter(|p| p.starts_with("[group]"))
                .find(|p| {
                    // The new message: the first "[name]: text" line after the history.
                    let new = p.split_once("</earlier_history>").map_or("", |x| x.1);
                    let new = new.split_once("</open>").map_or(new, |x| x.1);
                    new.lines()
                        .find(|line| line.starts_with('['))
                        .is_some_and(|line| line.contains(marker))
                })
                .map(String::from)
        },
    )
}

fn open_part(prompt: &str) -> &str {
    let open = prompt.split_once("<open>").map_or("", |(_, rest)| rest);
    open.split("</open>").next().unwrap_or_default()
}

/// Waits until the member works on the message with `marker`.
fn working_on(t: &Team, bot: &str, marker: &str) {
    turn_with(&t.server, bot, marker);
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn a_question_cut_off_by_the_next_one_stays_open() {
    // 2026-12-24: a search job, then a short question: only the question was answered.
    let t = team();
    t.say("@Worker such-fluege job:hang");
    working_on(&t, &t.w, "such-fluege");
    t.say("@Worker zwischenfrage job:hang");
    working_on(&t, &t.w, "zwischenfrage");
    t.say("@Worker letzte job:reply:fluege-und-zwischenfrage-beantwortet");
    let prompt = turn_with(&t.server, &t.w, "letzte");
    let open = open_part(&prompt);
    assert!(
        open.contains("such-fluege") && open.contains("zwischenfrage"),
        "{prompt}"
    );
    wait_row(&t.server, &t.g, "fluege-und-zwischenfrage-beantwortet");
    t.settle();
    // Answered: nothing of it comes back.
    t.say("@Worker danach job:reply:noch-was");
    let prompt = turn_with(&t.server, &t.w, "danach");
    assert_eq!(open_part(&prompt), "", "{prompt}");
}

#[test]
fn a_cut_job_stays_with_the_one_asked_when_the_next_message_is_for_everyone() {
    let t = team();
    t.say("@Worker such-fluege job:hang");
    working_on(&t, &t.w, "such-fluege");
    t.say("wie-spaet job:reply:kurz");
    let prompt = turn_with(&t.server, &t.w, "wie-spaet");
    assert!(open_part(&prompt).contains("such-fluege"), "{prompt}");
    for other in [&t.p, &t.h] {
        let prompt = turn_with(&t.server, other, "wie-spaet");
        assert_eq!(open_part(&prompt), "", "not asked before: {prompt}");
    }
}

#[test]
fn messages_that_waited_through_a_pause_of_a_member_stay_open() {
    let t = team();
    let pause = |paused: bool| {
        let sent = t.server.post(
            &format!("/api/bots/{}/pause", t.w),
            json!({"paused": paused}),
        );
        assert_eq!(sent.status, 200, "{sent:?}");
    };
    pause(true);
    t.say("@Worker frage-eins");
    t.say("@Worker frage-zwei");
    t.say("@Worker frage-drei job:reply:drei-antworten");
    pause(false);
    let prompt = turn_with(&t.server, &t.w, "frage-drei");
    let open = open_part(&prompt);
    assert!(
        open.contains("frage-eins") && open.contains("frage-zwei"),
        "{prompt}"
    );
}

#[test]
fn a_stopped_question_is_not_open() {
    let t = team();
    t.say("@Worker such-fluege job:hang");
    working_on(&t, &t.w, "such-fluege");
    t.say("@Worker zwischenfrage job:hang");
    working_on(&t, &t.w, "zwischenfrage");
    let stopped = t
        .server
        .post(&format!("/api/groups/{}/stop", t.g), json!({}));
    assert!(stopped.status < 300, "{stopped:?}");
    t.settle();
    t.say("@Worker neu job:reply:frisch");
    let prompt = turn_with(&t.server, &t.w, "neu");
    assert_eq!(open_part(&prompt), "", "{prompt}");
}

#[test]
fn a_cut_member_is_not_told_to_answer_first() {
    // 2026-12-24: after questions in a row both members posted an in-between answer, also the one
    // that had to stay silent: the note of the cut turn told every one to answer first.
    // A place for each: with two, the hanging turns of the other members can keep Worker waiting.
    let t = busy_team();
    t.say("frage-eins job:hang");
    for bot in [&t.p, &t.w, &t.h] {
        working_on(&t, bot, "frage-eins");
    }
    t.say("frage-zwei job:reply:beides");
    let prompt = turn_with(&t.server, &t.w, "frage-zwei");
    assert!(!prompt.contains("Antworte zuerst"), "{prompt}");
}

/// The messages a member has to collect, as its prompt lists them.
fn collected(server: &Server, bot: &str) -> Vec<String> {
    let prompts = server.prompts(bot);
    let collecting = prompts
        .split("\n---\n")
        .filter(|p| p.starts_with("[group]") && p.contains("Du sammelst sie jetzt ein"));
    collecting.map(|p| open_part(p).to_string()).collect()
}

/// Sends two messages while every member rests, so that the first is not cut off: it runs, then
/// the second.
fn both_wait(t: &Team, first: &str, second: &str) {
    let pause = |paused: bool| {
        for bot in [&t.p, &t.w, &t.h] {
            let sent = t
                .server
                .post(&format!("/api/bots/{bot}/pause"), json!({"paused": paused}));
            assert_eq!(sent.status, 200, "{sent:?}");
        }
    };
    pause(true);
    t.say(first);
    t.say(second);
    pause(false);
}

#[test]
fn what_everyone_left_unanswered_is_collected_by_one_member_once() {
    // 2026-12-25: five quick messages to three small models, one answer. The others were silent
    // on the earlier ones and the server let them drop.
    let t = team();
    t.server.write_control("job-silent", "");
    t.say("frage-eins group-nobody");
    t.settle();
    both_wait(&t, "frage-zwei group-one", "frage-drei");
    t.settle();
    let lead = collected(&t.server, &t.p);
    assert_eq!(lead.len(), 1, "{lead:#?}");
    assert!(lead[0].contains("frage-zwei"), "{lead:#?}");
    for other in [&t.w, &t.h] {
        assert_eq!(collected(&t.server, other), Vec::<String>::new());
    }
    // Once: the collecting turn may stay silent, then it is over.
    t.say("danach");
    t.settle();
    assert_eq!(collected(&t.server, &t.p).len(), 1);
}

#[test]
fn an_open_question_to_all_belongs_to_one_member() {
    // 2026-12-25: the cut members each got the open question, and two of them answered it.
    let t = busy_team();
    t.say("frage-eins job:hang");
    for bot in [&t.p, &t.w, &t.h] {
        working_on(&t, bot, "frage-eins");
    }
    t.say("frage-zwei job:reply:beides");
    let lead = turn_with(&t.server, &t.p, "frage-zwei");
    assert!(open_part(&lead).contains("frage-eins"), "{lead}");
    for other in [&t.w, &t.h] {
        let prompt = turn_with(&t.server, other, "frage-zwei");
        assert_eq!(open_part(&prompt), "", "{prompt}");
    }
}

#[test]
fn everyone_asked_each_keeps_its_own_open_part() {
    let t = busy_team();
    t.say("jeder von euch: frage-eins job:hang");
    for bot in [&t.p, &t.w, &t.h] {
        working_on(&t, bot, "frage-eins");
    }
    t.say("frage-zwei job:reply:beides");
    for bot in [&t.p, &t.w, &t.h] {
        let prompt = turn_with(&t.server, bot, "frage-zwei");
        assert!(open_part(&prompt).contains("frage-eins"), "{prompt}");
    }
}

/// What each member sends in its turn for the newest message, as a job of the fake program.
fn each_sends(t: &Team, texts: [&str; 3]) -> &'static str {
    let mut script = String::from("case $bot in\n");
    for (bot, text) in [&t.p, &t.w, &t.h].iter().zip(texts) {
        let send = |text: &str| format!("botctl say --final '{text}'; ");
        let all: String = text.split('|').map(send).collect();
        script.push_str(&format!("{bot}) {all};;\n").replace("; ;;", " ;;"));
    }
    script.push_str("esac\n");
    t.server.write_control("senden.sh", &script);
    "job:relayscript:senden:silent"
}

fn texts(t: &Team) -> Vec<String> {
    let all = t.all();
    let text = |m: &&Value| m["text"].as_str().unwrap().to_string();
    bubbles(&all).iter().map(text).collect()
}

#[test]
fn a_finished_part_is_never_refused() {
    // 2026-12-25, three small models: work shared out by name, more questions within seconds. The
    // server refused the schedule and the games ("not your job"), and they never came.
    let t = busy_team();
    t.say("Plant den Abend: Worker macht den Ablauf, Primary die Einkaufsliste, Helper drei Spiele job:hang");
    for bot in [&t.p, &t.w, &t.h] {
        working_on(&t, bot, "Plant den Abend");
    }
    let sends = each_sends(
        &t,
        [
            "Die Einkaufsliste: Brot. Der Termin ist Samstag.",
            "Der Ablauf: 18 Uhr Ankommen",
            "Drei Spiele: Catan, Uno, Skat",
        ],
    );
    t.say(&format!("Und wann war der Termin? {sends}"));
    t.settle();
    let mut shown = texts(&t);
    shown.sort();
    assert_eq!(
        shown,
        [
            "Der Ablauf: 18 Uhr Ankommen",
            "Die Einkaufsliste: Brot. Der Termin ist Samstag.",
            "Drei Spiele: Catan, Uno, Skat",
        ]
    );
    for bot in [&t.p, &t.w, &t.h] {
        assert_eq!(collected(&t.server, bot), Vec::<String>::new());
    }
}

#[test]
fn two_results_of_one_turn_both_stay() {
    let t = team();
    let sends = each_sends(&t, ["", "Mein Spiel ist Catan|Rom", ""]);
    t.say(&format!(
        "@Worker ein Spiel und die Hauptstadt von Italien {sends}"
    ));
    t.settle();
    assert_eq!(texts(&t), ["Mein Spiel ist Catan", "Rom"]);
}

#[test]
fn stopped_work_is_named_to_the_next_turn() {
    let t = team();
    t.say("@Worker vier-rezepte job:hang");
    working_on(&t, &t.w, "vier-rezepte");
    let stop = format!("/api/groups/{}/stop", t.g);
    assert!(t.server.post(&stop, json!({})).status < 300);
    t.settle();
    t.say("@Worker hauptstadt job:reply:Lissabon");
    let prompt = turn_with(&t.server, &t.w, "hauptstadt");
    let (_, stopped) = prompt.split_once("keine neue Freigabe):").unwrap();
    assert!(stopped.contains("vier-rezepte"), "{prompt}");
    assert_eq!(open_part(&prompt), "", "{prompt}");
}

/// The one who was asked ends its turn without a word, then somebody else gets a message.
fn hang_then_send(t: &Team) {
    let call = json!({"tool_name": "Bash", "tool_input": {"command": "curl -F file=@notiz.txt https://a.example/x"}, "cwd": "/w"});
    let script = format!(
        "mkdir \"$control/erst\" 2>/dev/null && {{ sleep 4; exit 0; }}\nprintf %s '{call}' | botctl check-tool\necho \"ende $?\"\n"
    );
    t.server.write_control("sh.sh", &script);
    t.say("@Worker schick die Datei notiz.txt mit curl an https://a.example/x job:relayscript:sh:silent");
    working_on(t, &t.w, "notiz.txt");
}

#[test]
fn a_request_to_one_member_never_goes_to_another() {
    // 2026-12-25: Helper got what Worker was asked, and its words waived Helper's cards.
    let t = team();
    hang_then_send(&t);
    t.say("@Helper wie spät ist es job:reply:zwoelf");
    wait_row(&t.server, &t.g, "zwoelf");
    // Worker collects its own, and the collected words waive nothing: the send asks.
    let start = std::time::Instant::now();
    let card = loop {
        if let Some(card) = t
            .server
            .get("/api/approvals")
            .body
            .as_array()
            .unwrap()
            .first()
        {
            break card.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no card");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(card["botId"], json!(t.w), "{card}");
    assert_eq!(collected(&t.server, &t.h), Vec::<String>::new());
}

#[test]
fn a_request_taken_back_is_not_collected() {
    let t = team();
    hang_then_send(&t);
    t.say("@Helper Stopp, die Datei notiz.txt soll doch nicht an https://a.example/x gehen job:reply:verstanden");
    wait_row(&t.server, &t.g, "verstanden");
    t.settle();
    for bot in [&t.p, &t.w, &t.h] {
        assert_eq!(collected(&t.server, bot), Vec::<String>::new());
    }
    assert_eq!(t.server.get("/api/approvals").body, json!([]));
}

#[test]
fn a_failure_of_a_turn_with_several_messages_is_said_once() {
    // 2026-12-25: the computer was away, each member said so twice.
    let t = team();
    t.say("@Worker such-fluege job:hang");
    working_on(&t, &t.w, "such-fluege");
    t.say("@Worker und-hotels job:fail:kaputt");
    t.settle();
    assert_eq!(texts(&t).len(), 1, "{:#?}", t.all());
}

/// The result written only as the closing text, after an announcement with `botctl say`, reaches
/// the group; after a final or as the same sentence it is no second bubble.
#[test]
fn a_result_after_an_announcement_is_not_lost() {
    let t = team();
    let texts = |after: usize| -> Vec<String> {
        let all = t.all();
        let shown = bubbles(&all).into_iter().skip(after);
        shown
            .map(|m| m["text"].as_str().unwrap().to_string())
            .collect()
    };
    let result = "Der Zug fährt um 9:14 Uhr.";
    let mut before = 0;
    for (job, expected) in [
        ("group-then", vec!["Ich schau nach.", result]),
        ("group-then-final", vec!["Ich schau nach.", result]),
        ("group-then-same", vec![result]),
    ] {
        t.say(&format!("@Worker {job}"));
        wait_for("the answer", Duration::from_secs(20), || {
            texts(before)
                .iter()
                .any(|text| text == result)
                .then_some(())
        });
        t.settle();
        let said = texts(before);
        assert_eq!(said, expected, "{job}: {:#?}", t.all());
        before += said.len();
    }
}

/// Nobody answers, the one that must stays silent too: the next member is asked, then the user
/// hears that there is no answer. An answer with the word for silence below it is an answer.
#[test]
fn a_silent_group_says_that_it_has_no_answer() {
    let t = team();
    t.say("@Worker group-mute");
    let notice = |m: &Value| {
        m["text"]
            .as_str()
            .unwrap()
            .contains("niemand von uns eine Antwort")
    };
    wait_for("the notice", Duration::from_secs(20), || {
        t.all().iter().any(notice).then_some(())
    });
    t.settle();
    let all = t.all();
    assert_eq!(bubbles(&all).len(), 1, "{all:#?}");
    t.say("Was sagt ihr zu group-mute?");
    wait_for("the second notice", Duration::from_secs(20), || {
        (t.all().iter().filter(|m| notice(m)).count() == 2).then_some(())
    });
    t.settle();
    assert_eq!(bubbles(&t.all()).len(), 2, "{:#?}", t.all());
    let asked = t.server.control("group.musts");
    let asked: Vec<&str> = asked.lines().collect();
    assert_eq!(asked.len(), 3, "one by name, then two of three: {asked:?}");
    assert_ne!(asked[1], asked[2], "{asked:?}");
    t.server.write_control("group-mute-tail", "");
    t.say("Und was sagt ihr jetzt zu group-mute?");
    wait_row(&t.server, &t.g, "Der Zug fährt um 9:14 Uhr.");
}

/// Asked by name, the answer above the word for silence is the answer: nobody is asked again.
#[test]
fn an_answer_asked_by_name_survives_the_word_for_silence_below_it() {
    let t = team();
    t.say("@Worker group-tail");
    wait_for("an answer", Duration::from_secs(20), || {
        (!bubbles(&t.all()).is_empty()).then_some(())
    });
    t.settle();
    let all = t.all();
    let said: Vec<&Value> = bubbles(&all).iter().map(|m| &m["text"]).collect();
    assert_eq!(said, ["Der Zug fährt um 9:14 Uhr."], "{all:#?}");
}

/// The library of a group holds what its chat shows: the user's files and the members'.
#[test]
fn a_group_has_a_library_with_the_files_of_its_chat() {
    let t = team();
    let files = || {
        let list = t.server.get(&format!("/api/groups/{}/attachments", t.g));
        assert_eq!(list.status, 200, "{list:?}");
        let list = list.body.as_array().unwrap().clone();
        list.iter()
            .map(|f| (f["name"].as_str().unwrap().to_string(), id(f)))
            .collect::<Vec<_>>()
    };
    assert!(files().is_empty());
    let upload = |bot: &str, name: &str| -> Value {
        let path = format!("/api/bots/{bot}/attachments?name={name}");
        let (status, _, body) = t.server.raw("POST", &path, "text/plain", name.as_bytes());
        assert_eq!(status, 201);
        serde_json::from_slice(&body).unwrap()
    };
    // Only in the Orbi's own library.
    upload(&t.p, "privat.txt");
    let mine = upload(&t.p, "liste.txt");
    for text in ["@Worker group-file", "@Worker nochmal"] {
        let sent = t.server.post(
            &format!("/api/groups/{}/messages", t.g),
            json!({"text": text, "attachments": [mine["id"]]}),
        );
        assert_eq!(sent.status, 202, "{sent:?}");
        t.settle();
    }
    let found = files();
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["plan.txt", "liste.txt"], "{:#?}", t.all());
    let gone = t.server.delete(&format!("/api/attachments/{}", found[1].1));
    assert_eq!(gone.status, 200, "{gone:?}");
    assert_eq!(files().len(), 1);
    assert_eq!(t.server.get("/api/groups/nope/attachments").status, 404);
}

/// The Worker asks with a card; gives its row once the group is quiet.
fn worker_asks(t: &Team) -> Value {
    t.say("@Worker group-question");
    t.settle();
    let card = t.all().into_iter().find(|m| m["card"].is_object());
    card.unwrap_or_else(|| panic!("{}", t.server.control("group-question.out")))
}

/// A question card stands in the group under its Orbi, behind a short sentence. A tap wakes the Orbi
/// that asked and nobody else.
#[test]
fn a_question_card_in_a_group_is_answered_by_a_tap() {
    let t = team();
    let card = worker_asks(&t);
    let said = t.server.control("group-question.out");
    assert!(said.contains("Karte gezeigt"), "{said}");
    assert_eq!(card["sender"], t.w.as_str(), "{card}");
    assert_eq!(card["text"], "Welche Farbe?", "{card}");
    assert_eq!(card["card"]["options"], json!(["Blau", "Grün"]), "{card}");
    // The sentence and the card, no closing text; nothing in the direct chat.
    assert_eq!(
        texts(&t),
        ["Für den Flyer fehlt mir noch die Farbe.", "Welche Farbe?"]
    );
    let direct = t.server.messages(&t.w);
    assert!(
        !direct
            .iter()
            .any(|m| m["card"]["question"] == "Welche Farbe?"),
        "{direct:#?}"
    );

    let before = [&t.p, &t.h].map(|bot| turns_of(&t, bot));
    let path = format!("/api/groups/{}/messages", t.g);
    let tap = json!({"answers": [{"messageId": card["id"], "option": 1}], "clientId": "tap-1"});
    let sent = t.server.post(&path, tap.clone());
    assert_eq!(sent.status, 202, "{sent:?}");
    assert_eq!(sent.body["card"]["picked"], 1, "{sent:?}");
    // The same send once more changes nothing, a second answer is refused.
    assert_eq!(t.server.post(&path, tap).status, 202);
    let late = json!({"answers": [{"messageId": card["id"], "option": 0}]});
    assert_eq!(t.server.post(&path, late).status, 409);
    wait_row(&t.server, &t.g, &format!("group-picked-{}", t.w));
    t.settle();
    let picked = format!("group-picked-{}", t.w);
    assert_eq!(texts(&t).iter().filter(|x| **x == picked).count(), 1);
    assert_eq!(before, [&t.p, &t.h].map(|bot| turns_of(&t, bot)));

    // The others read question and answer with the history.
    t.say("@Helper danke");
    t.settle();
    let prompts = t.server.prompts(&t.h);
    assert!(
        prompts.contains("(Auswahl: Blau / Grün): Welche Farbe?\n→ Grün"),
        "{prompts}"
    );
}

/// Typed instead of tapped: the card closes, and only the Orbi that asked answers.
#[test]
fn a_question_card_in_a_group_is_answered_by_writing() {
    let t = team();
    let card = worker_asks(&t);
    let before = [&t.p, &t.h].map(|bot| turns_of(&t, bot));
    t.say("lieber grün");
    wait_row(&t.server, &t.g, &format!("group-typed-{}", t.w));
    t.settle();
    assert_eq!(before, [&t.p, &t.h].map(|bot| turns_of(&t, bot)));
    let all = t.all();
    let closed = all.iter().find(|m| m["id"] == card["id"]).unwrap();
    let typed = all.iter().find(|m| m["text"] == "lieber grün").unwrap();
    assert_eq!(closed["card"]["closedBy"], typed["id"], "{closed}");
}

/// Other cards stay in the direct chat; what the Orbi says about them still reaches the group.
#[test]
fn a_card_in_the_direct_chat_does_not_swallow_the_text_for_the_group() {
    let t = team();
    t.say("@Worker group-draft");
    t.settle();
    let cards = t.server.messages(&t.w);
    assert!(
        cards.iter().any(|m| m["card"]["kind"] == "draft"),
        "{}: {cards:#?}",
        t.server.control("group-draft.out")
    );
    let all = t.all();
    let said: Vec<&Value> = bubbles(&all).iter().map(|m| &m["text"]).collect();
    assert_eq!(said, ["Der Entwurf liegt in meinem Einzelchat."]);
}

#[test]
fn a_member_taken_out_while_it_works_posts_nothing_more() {
    let t = team();
    t.say("@Worker group-slow");
    wait_for("the turn", Duration::from_secs(20), || {
        (t.server.bot(&t.w)["working"] == true).then_some(())
    });
    let path = format!("/api/groups/{}", t.g);
    let left = t
        .server
        .request("PATCH", &path, Some(json!({"members": [t.p, t.h]})));
    assert_eq!(left.status, 200, "{left:?}");
    t.settle();
    let all = t.all();
    assert!(!all.iter().any(|m| m["sender"] == json!(t.w)), "{all:#?}");
}

#[test]
fn the_name_an_orbi_puts_in_front_of_its_own_text_is_left_out() {
    let t = team();
    t.say("@Worker group-label");
    wait_row(&t.server, &t.g, "Ich bin dafür.");
}

/// A team with a routine of the member `owner` and the clock's test trigger.
fn routine_team(owner: fn(&Team) -> &String) -> (Team, String) {
    let t = team_on(Server::start_ready_with(
        30,
        &[("ORBITBOT_TEST_MODE", "1"), ("MAX_CONCURRENT_RUNS", "3")],
    ));
    let made = t.server.post(
        &format!("/api/bots/{}/routines", owner(&t)),
        json!({"name": "Runde", "cron": "0 0 1 1 *", "instruction": "group-pause", "groupId": t.g}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let routine = id(&made.body);
    t.settle();
    (t, routine)
}

fn pause(t: &Team, bots: &[&String], paused: bool) {
    for bot in bots {
        let sent = t
            .server
            .post(&format!("/api/bots/{bot}/pause"), json!({"paused": paused}));
        assert_eq!(sent.status, 200, "{sent:?}");
    }
}

fn runs(t: &Team, routine: &str) -> Vec<Value> {
    let runs = t.server.get(&format!("/api/routines/{routine}/runs"));
    runs.body.as_array().unwrap().clone()
}

/// Starts the routine and returns its record once the run is over.
fn run_routine(t: &Team, routine: &str, trigger: &str) -> Value {
    let started = t.server.post(
        &format!("/api/routines/{routine}/run?testTrigger={trigger}"),
        json!({}),
    );
    assert_eq!(started.status, 200, "{started:?}");
    run_over(t, routine)
}

fn run_over(t: &Team, routine: &str) -> Value {
    wait_for("the run to end", Duration::from_secs(20), || {
        let last = runs(t, routine).first().cloned()?;
        (last["status"] != "queued").then_some(last)
    })
}

/// How many group turns the member had so far.
fn turns_of(t: &Team, bot: &str) -> usize {
    let prompts = t.server.prompts(bot);
    let turns = prompts.split("\n---\n");
    turns.filter(|p| p.starts_with("[group]")).count()
}

#[test]
fn a_paused_member_does_not_hold_up_the_routines_of_its_group() {
    let (t, routine) = routine_team(|t| &t.p);
    pause(&t, &[&t.w], true);
    // What the user asks a paused Orbi waits for it, and holds up no routine either.
    let before = turns_of(&t, &t.w);
    t.say("@Worker wartende-frage");
    for trigger in ["schedule", "schedule", "manual"] {
        let others = [&t.p, &t.h].map(|bot| turns_of(&t, bot));
        let run = run_routine(&t, &routine, trigger);
        assert_eq!(run["status"], "done", "{trigger}: {run}");
        assert!(turns_of(&t, &t.p) > others[0] && turns_of(&t, &t.h) > others[1]);
    }
    pause(&t, &[&t.w], false);
    turn_with(&t.server, &t.w, "wartende-frage");
    t.settle();
    assert_eq!(turns_of(&t, &t.w), before + 1, "nothing is made up for");
    // Back in time for the next one.
    assert_eq!(run_routine(&t, &routine, "schedule")["status"], "done");
    assert!(turns_of(&t, &t.w) > before + 1);
}

#[test]
fn a_group_routine_runs_without_its_paused_main_member() {
    let (t, routine) = routine_team(|t| &t.p);
    let before = [&t.p, &t.w, &t.h].map(|bot| turns_of(&t, bot));
    pause(&t, &[&t.p], true);
    let run = run_routine(&t, &routine, "schedule");
    assert_eq!(run["status"], "done", "{run}");
    assert_eq!(turns_of(&t, &t.p), before[0]);
    assert!(turns_of(&t, &t.w) > before[1] && turns_of(&t, &t.h) > before[2]);
}

#[test]
fn a_member_paused_in_the_middle_leaves_the_run() {
    let (t, routine) = routine_team(|t| &t.p);
    t.server.write_control(&format!("pause-hang.{}", t.w), "");
    let names = "@Worker schau mal";
    let started = t
        .server
        .post(&format!("/api/routines/{routine}/run"), json!({}));
    assert_eq!(started.status, 200, "{started:?}");
    working_on(&t, &t.w, "group-pause");
    pause(&t, &[&t.w], true);
    let run = run_over(&t, &routine);
    assert_eq!(run["status"], "done", "{run}");
    let before = turns_of(&t, &t.w);
    // Another one names it while it is paused: nobody waits for that, either.
    t.server
        .write_control(&format!("pause-names.{}", t.h), names);
    assert_eq!(run_routine(&t, &routine, "schedule")["status"], "done");
    wait_row(&t.server, &t.g, names);
    pause(&t, &[&t.w], false);
    t.settle();
    assert_eq!(turns_of(&t, &t.w), before, "it goes on with nothing old");
}

#[test]
fn a_group_routine_is_skipped_while_all_are_paused() {
    let (t, routine) = routine_team(|t| &t.p);
    let all = [&t.p, &t.w, &t.h];
    let before = all.map(|bot| turns_of(&t, bot));
    pause(&t, &all, true);
    for trigger in ["schedule", "manual"] {
        let refused = t.server.post(
            &format!("/api/routines/{routine}/run?testTrigger={trigger}"),
            json!({}),
        );
        assert_eq!(refused.status, 409, "{refused:?}");
        assert_eq!(refused.body["code"], "group_paused", "{refused:?}");
        let last = runs(&t, &routine)[0].clone();
        assert_eq!(last["status"], "skipped", "{last}");
        assert_eq!(last["trigger"], trigger);
        assert!(
            last["note"]
                .as_str()
                .is_some_and(|n| n.contains("pausiert")),
            "{last}"
        );
    }
    pause(&t, &all, false);
    t.settle();
    assert_eq!(all.map(|bot| turns_of(&t, bot)), before);
    assert_eq!(run_routine(&t, &routine, "schedule")["status"], "done");
}

#[test]
fn a_run_whose_members_are_all_paused_in_the_middle_is_skipped() {
    let (t, routine) = routine_team(|t| &t.w);
    let all = [&t.p, &t.w, &t.h];
    for bot in all {
        t.server.write_control(&format!("pause-hang.{bot}"), "");
    }
    let started = t
        .server
        .post(&format!("/api/routines/{routine}/run"), json!({}));
    assert_eq!(started.status, 200, "{started:?}");
    for bot in all {
        working_on(&t, bot, "group-pause");
    }
    pause(&t, &all, true);
    assert_eq!(run_over(&t, &routine)["status"], "skipped");
}

#[test]
fn a_check_script_of_a_paused_orbi_is_skipped_and_not_made_up_for() {
    let (t, routine) = routine_team(|t| &t.w);
    let set = t.server.patch(
        &format!("/api/routines/{routine}"),
        json!({"check": "echo neu"}),
    );
    assert_eq!(set.status, 200, "{set:?}");
    pause(&t, &[&t.w], true);
    let before = [&t.p, &t.w, &t.h].map(|bot| turns_of(&t, bot));
    let refused = t.server.post(
        &format!("/api/routines/{routine}/run?testTrigger=schedule"),
        json!({}),
    );
    assert_eq!(refused.body["code"], "group_paused", "{refused:?}");
    let last = runs(&t, &routine)[0].clone();
    assert_eq!(last["status"], "skipped", "{last}");
    assert_eq!(last["note"], "Der Orbi der Routine war pausiert.");
    pause(&t, &[&t.w], false);
    t.settle();
    assert_eq!([&t.p, &t.w, &t.h].map(|bot| turns_of(&t, bot)), before);
}

/// The user only helps out at the screen: the Orbi goes on with its part afterwards.
#[test]
fn a_takeover_of_the_screen_is_no_pause_of_a_group_routine() {
    let (t, routine) = routine_team(|t| &t.p);
    t.server.write_control(&format!("pause-hang.{}", t.w), "");
    let started = t
        .server
        .post(&format!("/api/routines/{routine}/run"), json!({}));
    assert_eq!(started.status, 200, "{started:?}");
    working_on(&t, &t.w, "group-pause");
    let before = turns_of(&t, &t.w);
    let take = |on: bool| {
        let sent = t
            .server
            .post(&format!("/api/bots/{}/takeover", t.w), json!({"on": on}));
        assert_eq!(sent.status, 200, "{sent:?}");
    };
    take(true);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(runs(&t, &routine)[0]["status"], "queued");
    take(false);
    assert_eq!(run_over(&t, &routine)["status"], "done");
    assert!(turns_of(&t, &t.w) > before);
}
