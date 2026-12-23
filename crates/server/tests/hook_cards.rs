//! What the pre-tool hook (`botctl check-tool`) shows for an outward shell call. The fake harness
//! runs the `job:` written in the message (see `run_job` in `fixtures/fake_claude.sh`).

mod common;

use common::{Server, wait_for};
use serde_json::json;
use std::time::Duration;

/// Live test 2026-12-10: `curl --data-binary … https://paste.rs/` became a mail draft (channel
/// "plugin", "Empfänger siehe Nachricht", the raw `command` and `description` fields). A shell
/// upload has nothing a draft could send with: it gets the approval card, and a refusal names the
/// user who refused it.
#[test]
fn a_shell_upload_gets_an_approval_card_not_a_mail_draft() {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&a, "job:upload:reply:fertig");
    let approval = wait_for("the upload card", Duration::from_secs(10), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["botId"] == a.as_str() && x["status"] == "pending")
            .cloned()
    });
    assert_eq!(approval["reason"], "nachricht", "{approval}");
    assert!(
        approval["text"].as_str().unwrap().contains("paste.rs"),
        "{approval}"
    );
    assert!(
        server
            .messages(&a)
            .iter()
            .all(|m| m["card"]["kind"] != "draft"),
        "no draft card"
    );
    let id = approval["id"].as_i64().unwrap();
    let denied = server.post(&format!("/api/approvals/{id}"), json!({"decision": "deny"}));
    assert_eq!(denied.status, 200);
    let tools = server.wait_control(&format!("{a}.tools"));
    assert!(
        tools.starts_with("2|") && tools.contains("hat die Freigabe abgelehnt"),
        "{tools}"
    );
    server.wait_idle(&a);
    assert!(
        server
            .messages(&a)
            .iter()
            .all(|m| m["card"]["kind"] != "draft"),
        "no draft card after the refusal"
    );
}
