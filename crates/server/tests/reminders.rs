//! A routine that comes due while its program is signed out: a reminder arrives with its words, other work
//! is made up for once after the next sign-in.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(45);

/// Signed out until its sign-in ran (as in `first_sign_in.rs`).
const CLAUDE: &str = r#"#!/bin/sh
case "$*" in
  "setup-token") echo > "$FAKE_CLAUDE_CONTROL/in"; echo "sk-ant-oat01-TEST-ONLY-0123456789"; exit 0 ;;
  "auth login") echo > "$FAKE_CLAUDE_CONTROL/in"; echo '{}' > "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json"; exit 0 ;;
esac
if [ -e "$FAKE_CLAUDE_CONTROL/in" ]; then
  echo '{"type":"assistant","message":{"content":[{"type":"text","text":"works-again"}]}}'
  echo '{"type":"result","is_error":false,"usage":{"input_tokens":1,"output_tokens":1}}'
  exit 0
fi
echo '{"type":"result","is_error":true,"result":"Invalid API key · Please run /login"}'
exit 1
"#;

fn due(server: &Server, bot: &str, name: &str, instruction: &str) -> String {
    let made = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": name, "instruction": instruction, "cron": "0 0 1 1 *"}),
    );
    assert_eq!(made.status, 201, "{made:?}");
    let id = made.body["id"].as_str().unwrap().to_string();
    let run = server.post(
        &format!("/api/routines/{id}/run?testTrigger=schedule"),
        json!({}),
    );
    assert!(run.status < 300, "{run:?}");
    id
}

fn wait_run(server: &Server, routine: &str, status: &str) -> Value {
    wait_for(format!("the run to be {status}"), SOON, || {
        let runs = server.get(&format!("/api/routines/{routine}/runs")).body;
        (runs[0]["status"] == status).then_some(runs)
    })
}

#[test]
fn signed_out_a_reminder_arrives_and_work_is_made_up_for_after_the_sign_in() {
    let server = Server::start_with(&[("ORBITBOT_TEST_MODE", "1")]);
    let script = "#!/bin/sh\nexec sh -c \"$2\"\n";
    for (name, text) in [("claude", CLAUDE), ("script", script)] {
        use std::os::unix::fs::PermissionsExt;
        let file = server.root.join("bin").join(name);
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    server.finish_setup();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    wait_for("the greeting that failed", SOON, || {
        server
            .messages(&bot)
            .into_iter()
            .find(|m| m["role"] == "bot")
    });
    server.wait_idle(&bot);

    let reminder = due(&server, &bot, "Zahnarzt", "Erinnere Anna an den Zahnarzt");
    wait_run(&server, &reminder, "done");
    server.wait_message(&bot, "Denk an den Zahnarzt", SOON);
    let work = due(&server, &bot, "Lage", "Fass die Lage zusammen");
    wait_run(&server, &work, "error");
    server.wait_message(&bot, "„Lage“ ist ausgefallen", SOON);

    let started = server.post("/api/harnesses/claude/login", json!({}));
    assert_eq!(started.status, 200, "{}", started.body);
    let path = format!("/api/logins/{}", started.body["id"].as_str().unwrap());
    let state = wait_for("the end of the sign-in", SOON, || {
        Some(server.get(&path).body).filter(|state| state["status"] != "running")
    });
    assert_eq!(state["status"], "done", "{state}");
    let runs = wait_run(&server, &work, "done");
    assert_eq!(runs.as_array().unwrap().len(), 1, "the same run: {runs}");
    // The next look of the clock does nothing more.
    std::thread::sleep(Duration::from_secs(17));
    let heard = |text: &str| {
        let list = server.messages(&bot).into_iter();
        list.filter(|m| m["role"] == "bot" && m["text"].as_str().unwrap_or("").contains(text))
            .count()
    };
    assert_eq!(heard("Denk an den Zahnarzt"), 1);
}
