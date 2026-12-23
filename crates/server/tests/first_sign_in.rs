//! The first sign-in after "Sign in later" in the setup: the Orbi's greeting waited for it and runs then.

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::time::Duration;

/// Signed out until its sign-in ran (both ways a version of the server may ask for it).
const CLAUDE: &str = r#"#!/bin/sh
case "$*" in
  "setup-token") echo > "$FAKE_CLAUDE_CONTROL/in"; echo "sk-ant-oat01-TEST-ONLY-0123456789"; exit 0 ;;
  "auth login") echo > "$FAKE_CLAUDE_CONTROL/in"; echo '{}' > "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json"; exit 0 ;;
esac
if [ -e "$FAKE_CLAUDE_CONTROL/in" ]; then
  echo '{"type":"assistant","message":{"content":[{"type":"text","text":"greeting-after-sign-in"}]}}'
  echo '{"type":"result","is_error":false,"usage":{"input_tokens":1,"output_tokens":1}}'
  exit 0
fi
echo '{"type":"result","is_error":true,"result":"Invalid API key · Please run /login"}'
exit 1
"#;

#[test]
fn the_first_sign_in_ends_and_lets_the_waiting_orbi_greet_and_answer() {
    let server = Server::start_fresh();
    // util-linux `script -qfec LINE /dev/null`; macOS has another one.
    let script = "#!/bin/sh\nexec sh -c \"$2\"\n";
    for (name, text) in [("claude", CLAUDE), ("script", script)] {
        use std::os::unix::fs::PermissionsExt;
        let file = server.root.join("bin").join(name);
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    server.finish_setup();
    let id = server.primary()["id"].as_str().unwrap().to_string();
    wait_for("the greeting that failed", Duration::from_secs(15), || {
        server
            .messages(&id)
            .into_iter()
            .find(|m| m["role"] == "bot")
    });
    server.wait_idle(&id);

    let started = server.post("/api/harnesses/claude/login", json!({}));
    assert_eq!(started.status, 200, "{}", started.body);
    let path = format!("/api/logins/{}", started.body["id"].as_str().unwrap());
    let state = wait_for("the end of the sign-in", Duration::from_secs(10), || {
        Some(server.get(&path).body).filter(|state| state["status"] != "running")
    });
    assert_eq!(state["status"], "done", "{state}");
    server.wait_message(&id, "greeting-after-sign-in", Duration::from_secs(15));
}
