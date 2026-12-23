//! One card per draft: a new version of an unsent draft replaces the older card (status
//! `replaced`), unless the recipients differ or the user already edited the older one.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn cards(server: &Server, id: &str) -> Vec<Value> {
    server
        .messages(id)
        .into_iter()
        .filter(|m| m["card"]["kind"] == "draft")
        .collect()
}

fn status(card: &Value) -> &str {
    card["card"]["status"].as_str().unwrap()
}

/// The Orbi writes the given `botctl draft` lines in one run; waits for `count` draft cards.
fn run(server: &Server, id: &str, lines: &str, count: usize) -> Vec<Value> {
    std::fs::write(server.control.join("mac-draft.sh"), lines).unwrap();
    server.send_text(id, "mac-e2e-draft");
    wait_for("draft cards", Duration::from_secs(20), || {
        let list = cards(server, id);
        (list.len() >= count).then_some(list)
    });
    server.wait_idle(id);
    cards(server, id)
}

const ANNA: &str = "botctl draft --channel email --to anna@example.org --subject Hallo";

#[test]
fn a_new_version_replaces_the_unsent_older_card() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let list = run(
        &server,
        &id,
        &format!("{ANNA} 'Fassung eins'\n{ANNA} 'Fassung zwei'\n"),
        2,
    );
    assert_eq!(list.len(), 2);
    assert_eq!(status(&list[0]), "replaced");
    assert_eq!(status(&list[1]), "draft");
    let old = list[0]["id"].as_i64().unwrap();
    let new = list[1]["id"].as_i64().unwrap();
    assert_eq!(
        server
            .post(&format!("/api/drafts/{old}/send"), json!({}))
            .status,
        409
    );
    // The new card is sendable: no plugin sends it here, so 502 and never 409.
    assert_eq!(
        server
            .post(&format!("/api/drafts/{new}/send"), json!({}))
            .status,
        502
    );
}

#[test]
fn other_recipients_or_another_subject_keep_both_cards() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let bob = "botctl draft --channel email --to bob@example.org --subject Hallo";
    let other = "botctl draft --channel email --to anna@example.org --subject Rechnung";
    let list = run(
        &server,
        &id,
        &format!("{ANNA} 'Eins'\n{bob} 'Zwei'\n{other} 'Drei'\n"),
        3,
    );
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|card| status(card) == "draft"));
}

#[test]
fn a_draft_the_user_edited_stays() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let first = run(&server, &id, &format!("{ANNA} 'Eins'\n"), 1);
    let old = first[0]["id"].as_i64().unwrap();
    assert_eq!(
        server
            .patch(&format!("/api/drafts/{old}"), json!({"body": "Von mir"}))
            .status,
        200
    );
    let list = run(&server, &id, &format!("{ANNA} 'Zwei'\n"), 2);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|card| status(card) == "draft"));
}

#[test]
fn without_a_subject_only_a_draft_of_the_same_turn_is_replaced() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let bare = "botctl draft --channel email --to anna@example.org";
    let list = run(&server, &id, &format!("{bare} 'Eins'\n{bare} 'Zwei'\n"), 2);
    assert_eq!(status(&list[0]), "replaced");
    assert_eq!(status(&list[1]), "draft");
    // Another turn: the new card does not take the older one away.
    let list = run(&server, &id, &format!("{bare} 'Drei'\n"), 3);
    assert_eq!(list.len(), 3);
    assert_eq!(status(&list[1]), "draft");
    assert_eq!(status(&list[2]), "draft");
}
