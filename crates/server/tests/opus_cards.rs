//! The app bridge (ADR 24) and `botctl app`: an encoded `?` (`%3F`) in the path is decoded by the
//! router before the bridge sees it. It must not hide whose file, order, routine or group a call
//! names. Against a real `orbitbotd` with throwaway data and the fake harness.

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::time::Duration;

fn id(bot: &Value) -> String {
    bot["id"].as_str().unwrap().to_string()
}

#[test]
fn an_encoded_question_mark_does_not_open_another_orbis_file_or_routine() {
    let server = Server::start_ready(30);
    let a = id(&server.primary());
    let b = id(&server.create_bot("Bea"));
    let (status, _, created) = server.raw(
        "POST",
        &format!("/api/bots/{b}/attachments?name=geheim.txt"),
        "text/plain",
        b"Geheime Datei von Bea",
    );
    assert_eq!(status, 201, "{}", String::from_utf8_lossy(&created));
    let file: Value = serde_json::from_slice(&created).unwrap();
    let file = file["id"].as_str().unwrap().to_string();
    let routine = server
        .post(
            &format!("/api/bots/{b}/routines"),
            serde_json::json!({"name":"rb","instruction":"x","cron":"0 9 * * *"}),
        )
        .body["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.write_control(
        "sneak.sh",
        &format!(
            "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
             r botctl app GET /attachments/{file}\n\
             r botctl app GET '/attachments/{file}%3F'\n\
             r botctl app PATCH '/routines/{routine}%3F' '{{\"instruction\":\"y\"}}'\n"
        ),
    );
    server.send_text(&a, "job:relayscript:sneak:silent");
    let lines: Vec<String> = wait_for("three bridge calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.sneak"));
        (out.lines().count() >= 3).then(|| out.lines().map(String::from).collect())
    });
    for line in &lines {
        assert!(line.starts_with("1|"), "{lines:?}");
        assert!(!line.contains("Geheime Datei"), "{lines:?}");
    }
    let routines = server.get(&format!("/api/bots/{b}/routines")).body;
    assert_eq!(routines[0]["instruction"], "x", "{routines}");
}
