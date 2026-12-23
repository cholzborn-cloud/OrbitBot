//! The user may already write while a new server still builds the computer of the Orbis (its Docker image).
//! The message waits for it, and a setup that gave up says so with a button that starts it again.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

/// The image is there while `docker.ready` exists. A container is a plain shell on this machine.
const DOCKER: &str = r#"#!/bin/sh
control=$FAKE_CLAUDE_CONTROL
case "$1 ${2-}" in
  "container inspect" | "inspect "*) exit 1 ;;
  "ps "* | "rm "* | "stop "*) exit 0 ;;
esac
[ -e "$control/docker.ready" ] || { echo "No such image: orbitbot-sandbox:latest" >&2; exit 125; }
case "$1 ${2-}" in
  "image inspect") echo sha256:1 ;;
  "run --detach") echo c0ffee ;;
  "run "*) for arg; do :; done; exec sh -c "$arg" ;;
  "exec "*)
    while [ "$1" != sh ]; do shift; done
    shift 4 # sh -c <line of the server> sh
    while case "$1" in *=*) ;; *) false ;; esac; do shift; done
    exec "$@"
    ;;
esac
"#;

struct New {
    server: Server,
    bot: String,
    /// A short name for the data: the path of a socket may have about a hundred characters.
    data: PathBuf,
}

impl Drop for New {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.data);
    }
}

impl New {
    /// A server whose user is through the setup ("Set up programs later") while the image is built.
    fn start(name: &str) -> Self {
        let mut server = Server::start_fresh();
        let docker = server.root.join("bin/docker");
        std::fs::write(&docker, DOCKER).unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = std::env::temp_dir().join(format!("ob-{name}-{}", std::process::id()));
        std::os::unix::fs::symlink(server.root.join("data"), &data).unwrap();
        progress(&server, "running");
        server.restart_with(&[("COMPUTER", "docker"), ("DATA_DIR", data.to_str().unwrap())]);
        server.finish_setup();
        let bot = server.primary()["id"].as_str().unwrap().to_owned();
        Self { server, bot, data }
    }

    fn ready(&self) {
        self.server.write_control("docker.ready", "");
        progress(&self.server, "ready");
    }

    /// How many messages of the Orbi contain this text.
    fn count(&self, needle: &str) -> usize {
        let all = self.server.messages(&self.bot);
        let has = |m: &&Value| m["role"] == "bot" && m["text"].as_str().unwrap().contains(needle);
        all.iter().filter(has).count()
    }

    /// The prompts of the turns with a job. The fake program names its files after the folder of the Orbi in
    /// the container.
    fn orders(&self) -> Vec<String> {
        let all = self.server.control("orbitbot.prompts");
        let jobs = all.split("\n---\n").filter(|p| p.contains("job:"));
        jobs.map(str::to_owned).collect()
    }

    /// A group with a second Orbi: the path of its messages.
    fn group(&self) -> String {
        let made = self.server.post("/api/bots", json!({"name": "Helper"}));
        let other = made.body["id"].as_str().unwrap().to_owned();
        let team = json!({"name": "Team", "members": [self.bot, other]});
        let made = self.server.post("/api/groups", team);
        format!("/api/groups/{}/messages", made.body["id"].as_str().unwrap())
    }

    fn waits(&self) {
        wait_for("the Orbi waits", Duration::from_secs(10), || {
            let bot = self.server.bot(&self.bot);
            (bot["working"] == true && bot["status"] == WAITS).then_some(())
        });
    }
}

const WAITS: &str = "Wartet, bis der Computer eingerichtet ist";
const TOLD: &str = "wird noch eingerichtet";
const FAILED: &str = "konnte nicht eingerichtet werden";
const UNREACHABLE: &str = "gerade nicht erreichbar";
const LONG: Duration = Duration::from_secs(30);

/// What the installer writes.
fn progress(server: &Server, state: &str) {
    let text =
        json!({"state": state, "step": 3, "total": 4, "text": "", "share": 0.4, "error": ""});
    std::fs::write(server.root.join("data/setup.json"), text.to_string()).unwrap();
}

#[test]
fn messages_wait_for_the_computer_through_a_restart_and_are_answered_once() {
    let mut new = New::start("wait");
    new.server.send_text(&new.bot, "job:reply:eins");
    new.waits();
    new.server.wait_message(&new.bot, TOLD, LONG);
    new.server.send_text(&new.bot, "job:reply:zwei");
    new.server.restart();
    new.waits();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(new.count(TOLD), 1, "said once");
    assert_eq!(new.server.messages(&new.bot).len(), 3);

    new.ready();
    // Several messages of a user are one turn: the newest one, which quotes the others.
    new.server.wait_message(&new.bot, "eins", LONG);
    new.server.wait_idle(&new.bot);
    let prompts = new.orders();
    assert_eq!(prompts.len(), 1, "{prompts:#?}");
    assert!(prompts[0].contains("reply:eins") && prompts[0].contains("reply:zwei"));
    let state = new.server.get("/api/state").body;
    assert_eq!(
        state["harnesses"],
        json!(["claude"]),
        "found without asking"
    );
    assert_eq!(new.count("eins"), 1, "answered once");
    assert_eq!(new.count(UNREACHABLE) + new.count(FAILED), 0);
}

#[test]
fn a_stop_ends_the_wait() {
    let new = New::start("stop");
    new.server.send_text(&new.bot, "job:reply:eins");
    new.waits();
    let stopped = new
        .server
        .post(&format!("/api/bots/{}/stop", new.bot), json!({}));
    assert_eq!(stopped.status, 200, "{stopped:?}");
    assert_eq!(new.server.bot(&new.bot)["working"], false);
    new.server.wait_idle(&new.bot);
    // Written, it is the same.
    new.server.send_text(&new.bot, "job:reply:zwei");
    new.waits();
    new.server.send_text(&new.bot, "Stopp");
    new.server.wait_idle(&new.bot);

    new.ready();
    new.server.send_text(&new.bot, "job:reply:drei");
    new.server.wait_message(&new.bot, "drei", LONG);
    new.server.wait_idle(&new.bot);
    assert_eq!((new.count("eins"), new.count("zwei")), (0, 0));
}

#[test]
fn a_setup_that_gave_up_says_so_and_try_again_starts_it() {
    let new = New::start("fail");
    new.server.send_text(&new.bot, "job:reply:eins");
    new.waits();
    progress(&new.server, "failed");
    let line = new.server.wait_message(&new.bot, FAILED, LONG);
    assert_eq!(line["card"]["fix"], "retry");
    new.server.wait_idle(&new.bot);
    let retry = || {
        let path = format!("/api/bots/{}/retry", new.bot);
        new.server.post(&path, json!({"messageId": line["id"]}))
    };
    // An older installation cannot start it: the button stays.
    let refused = retry();
    assert_eq!(refused.status, 409);
    assert_eq!(
        refused.body["code"], "setup_retry_unavailable",
        "{refused:?}"
    );

    std::fs::write(new.server.root.join("data/setup-retry"), "").unwrap();
    assert_eq!(retry().status, 200);
    let asked = std::fs::read_to_string(new.server.root.join("data/setup-retry")).unwrap();
    assert_ne!(asked, "", "the installer is asked");
    new.waits();
    new.ready();
    new.server.wait_message(&new.bot, "eins", LONG);
    new.server.wait_idle(&new.bot);
    assert_eq!((new.count("eins"), new.count(FAILED)), (1, 1));
    assert_eq!(new.count(UNREACHABLE), 0);
}

#[test]
fn try_again_covers_everything_that_waited() {
    let new = New::start("both");
    new.server.send_text(&new.bot, "job:reply:eins");
    new.waits();
    new.server.send_text(&new.bot, "job:reply:zwei");
    new.server.send_text(&new.bot, "job:reply:drei");
    progress(&new.server, "failed");
    let line = new.server.wait_message(&new.bot, FAILED, LONG);
    new.server.wait_idle(&new.bot);
    assert_eq!(new.count(FAILED), 1);

    std::fs::write(new.server.root.join("data/setup-retry"), "").unwrap();
    let path = format!("/api/bots/{}/retry", new.bot);
    let again = new.server.post(&path, json!({"messageId": line["id"]}));
    assert_eq!(again.status, 200, "{again:?}");
    new.ready();
    // The fake program does the last job of its prompt: the orders are quoted there, the oldest first.
    new.server.wait_message(&new.bot, "zwei", LONG);
    new.server.wait_idle(&new.bot);
    let prompts = new.orders();
    assert_eq!(prompts.len(), 1, "{prompts:#?}");
    for order in ["eins", "zwei", "drei"] {
        assert!(prompts[0].contains(&format!("job:reply:{order}")));
    }
    // The note may come again after the button, depending on how fast the setup is.
    let all = new.server.messages(&new.bot);
    let bubbles = all.iter().filter(|m| m["role"] == "bot").count();
    assert_eq!(bubbles - new.count(TOLD), 2, "{all:#?}"); // the error and one answer
}

/// Every member leaves it to the others. The note is no answer, so one of them has to give it.
#[test]
fn the_note_in_a_group_does_not_count_as_the_answer() {
    let new = New::start("must");
    let path = new.group();
    let sent = new.server.post(&path, json!({"text": "group-one"}));
    assert_eq!(sent.status, 202, "{sent:?}");
    new.waits();
    new.ready();
    wait_for("the answer somebody must give", LONG, || {
        let rows = new.server.get(&path).body;
        let mut rows = rows.as_array().unwrap().iter();
        rows.any(|m| m["text"].as_str().unwrap().starts_with("group-must-"))
            .then_some(())
    });
}

#[test]
fn a_group_hears_it_once_and_its_members_answer_afterwards() {
    let new = New::start("group");
    let path = new.group();
    let sent = new.server.post(&path, json!({"text": "Hallo @alle"}));
    assert_eq!(sent.status, 202, "{sent:?}");
    new.waits();
    std::thread::sleep(Duration::from_millis(1500));
    let texts = || -> Vec<String> {
        let rows = new.server.get(&path).body;
        let text = |m: &Value| m["text"].as_str().unwrap().to_owned();
        rows.as_array().unwrap().iter().map(text).collect()
    };
    let told = |all: &[String]| all.iter().filter(|text| text.contains(TOLD)).count();
    assert_eq!((texts().len(), told(&texts())), (2, 1), "{:?}", texts());
    new.ready();
    wait_for("both answers", LONG, || (texts().len() >= 4).then_some(()));
    assert_eq!(told(&texts()), 1, "{:?}", texts());
}

/// An update builds the image again next to the old one. Whatever Docker says meanwhile, such a server does
/// not wait for the build: it answers, or says at once that its computer cannot be reached.
#[test]
fn a_server_that_was_set_up_does_not_wait_for_an_update() {
    let mut new = New::start("update");
    new.ready();
    new.server.send_text(&new.bot, "job:reply:eins");
    new.server.wait_message(&new.bot, "eins", LONG);
    new.server.wait_idle(&new.bot);
    for state in ["running", "failed"] {
        progress(&new.server, state);
        new.server.restart();
        new.server
            .send_text(&new.bot, &format!("job:reply:im-{state}"));
        new.server
            .wait_message(&new.bot, &format!("im-{state}"), LONG);
        new.server.wait_idle(&new.bot);
    }
    std::fs::remove_file(new.server.root.join("control/docker.ready")).unwrap();
    progress(&new.server, "running");
    new.server.restart();
    new.server.send_text(&new.bot, "job:reply:zwei");
    new.server.wait_message(&new.bot, UNREACHABLE, LONG);
    assert_eq!(new.count(TOLD) + new.count(FAILED), 0);
}

/// Messages and what starts by itself go by the same mark: the computer was there once, even if no Orbi ran.
#[test]
fn a_computer_that_was_seen_once_is_never_waited_for() {
    let mut new = New::start("seen");
    new.server.restart_after(|data| {
        let db = rusqlite::Connection::open(data.join("orbitbot.sqlite")).unwrap();
        db.execute(
            "INSERT INTO meta (key, value) VALUES ('computerSeen', '1')",
            [],
        )
        .unwrap();
    });
    new.server.send_text(&new.bot, "job:reply:eins");
    new.server.wait_message(&new.bot, UNREACHABLE, LONG);
    assert_eq!(new.count(TOLD), 0);
}

/// Another kind of computer has nothing to do with the image, whatever an old `setup.json` says.
#[test]
fn another_computer_never_waits_for_the_image() {
    let mut new = New::start("local");
    new.server.restart_with(&[("COMPUTER", "local")]);
    new.server.send_text(&new.bot, "job:reply:eins");
    new.server.wait_message(&new.bot, "eins", LONG);
    assert_eq!(new.count(TOLD), 0);
}
