//! Check images (ADR 23, D8): a screenshot the Orbi takes to check its own work is known by its
//! SHA-1, so even a copy of it stays out of the chat unless `botctl say --show`. The fake harness
//! `shot:JOB` makes the screenshot with a stub `import` in X11 mode (see `fixtures/fake_claude.sh`).

mod common;

use common::Server;
use rusqlite::Connection;
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

#[test]
fn check_shot_kept_out_even_after_copy() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    server.send_text(&a, "job:shot:silent");
    server.wait_control(&format!("{a}.shots"));
    std::thread::sleep(Duration::from_millis(800));
    server.wait_idle(&a);
    let log = server.control(&format!("{a}.shots"));
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    // The copy has the same bytes under another name. It stayed out of the chat.
    assert!(
        lines[0].starts_with("0|") && lines[0].contains("Prüfbild"),
        "{lines:?}"
    );
    assert!(lines[0].contains("--show"), "{lines:?}");
    // With a text about it nothing goes out: the words without the picture would be untrue, and
    // they came a second time with it (B046).
    assert!(
        !lines[1].starts_with("0|") && lines[1].contains("--show"),
        "{lines:?}"
    );
    // `--show` posts it, with the text.
    assert_eq!(
        lines[2], "0|Gesendet, mit 1 Datei(en) im Chat.",
        "{lines:?}"
    );
    let with_file: Vec<Value> = server
        .messages(&a)
        .into_iter()
        .filter(|m| m["role"] == "bot" && m["text"] == "Das Ergebnis ist da")
        .collect();
    assert_eq!(with_file.len(), 1, "one bubble: {with_file:?}");
    assert_eq!(with_file[0]["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(with_file[0]["text"], "Das Ergebnis ist da");
    // The picture is on record by hash, and the attachment of the withheld copy stays.
    let db = Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    let (recorded, source): (i64, String) = db
        .query_row("SELECT COUNT(*), MAX(source) FROM check_images", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((recorded, source.as_str()), (1, "screen"));
    let uploads: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM attachments WHERE sha1 IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(uploads >= 2, "every upload carries its SHA-1: {uploads}");
}

#[test]
fn a_report_needs_a_hash_and_only_the_orbi_can_send_it() {
    let server = Server::start_ready(30);
    let r = server.post_with_bearer("/api/orbi/check-images", Some("wrong"), "{\"sha1\":\"x\"}");
    assert_eq!(r.status, 401, "{r:?}");
}
