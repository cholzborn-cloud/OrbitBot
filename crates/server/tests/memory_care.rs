//! The memory upkeep end to end (ADR 41): the background run tidies an Orbi's `MEMORY.md` with the
//! answer of the fake model, `GET /api/memory/trash` lists what went, `restore` brings it back, and
//! with "Proaktiv" off no model runs.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

const FILE: &str = "# Gedächtnis\n\n## Arbeitslog\n\n- Drucker heißt Brother\n- Drucker heißt Brother\n- 2026-01-01: Flug nach Rom gesucht\n- 2026-01-02: Flug nach Rom gebucht\n- Paket verschickt\n- Paket angekommen\n- Belege sortiert\n- Ordner angelegt\n";

fn entries(server: &Server) -> Vec<Value> {
    let r = server.get("/api/memory/trash");
    assert_eq!(r.status, 200, "{r:?}");
    r.body["entries"].as_array().unwrap().clone()
}

fn prepare(server: &mut Server, enabled: bool) -> String {
    server.write_control("claude.signedin", "");
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.wait_idle(&id);
    let set = server.request("PUT", "/api/checkin", Some(json!({"enabled": enabled})));
    assert_eq!(set.status, 200, "{set:?}");
    std::fs::write(server.root.join(format!("data/bots/{id}/MEMORY.md")), FILE).unwrap();
    let answer = json!({"drop": [1, 2, 3, 4, 5, 6, 7, 8]});
    let line = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": answer.to_string()}]}});
    server.write_control("care.reply", &format!("{line}\n"));
    server.restart_with(&[("ORBITBOT_MEMORY_CARE_TICK_MS", "200")]);
    id
}

#[test]
fn the_background_run_tidies_and_an_entry_comes_back() {
    let mut server = Server::start_ready(30);
    let id = prepare(&mut server, true);
    let listed = wait_for("the upkeep", Duration::from_secs(30), || {
        let listed = entries(&server);
        (!listed.is_empty()).then_some(listed)
    });
    // The model names everything; only the double and the offered step go.
    assert_eq!(listed.len(), 2, "{listed:?}");
    let find = |reason: &str| {
        listed
            .iter()
            .find(|e| e["reason"] == reason)
            .unwrap()
            .clone()
    };
    assert_eq!(find("duplicate")["text"], "- Drucker heißt Brother");
    assert_eq!(
        find("outdated")["text"],
        "- 2026-01-01: Flug nach Rom gesucht"
    );
    assert_eq!(listed[0]["bot"], id.as_str());
    let file = server.root.join(format!("data/bots/{id}/MEMORY.md"));
    let tidied = std::fs::read_to_string(&file).unwrap();
    assert_eq!(tidied.matches("Brother").count(), 1);

    let other = format!("/api/memory/trash/{}", find("outdated")["id"]);
    let r = server.request("DELETE", &other, None);
    assert_eq!(r.status, 200, "{r:?}");
    assert_eq!(r.body["entries"].as_array().unwrap().len(), 1, "{r:?}");
    let restore = format!("/api/memory/trash/{}/restore", find("duplicate")["id"]);
    let r = server.post(&restore, json!({}));
    assert_eq!(r.status, 200, "{r:?}");
    assert_eq!(r.body["entries"], json!([]));
    let r = server.post(&restore, json!({}));
    assert_eq!(r.status, 404, "{r:?}");
    assert_eq!(r.body["code"], "memory_entry_gone", "{r:?}");
}

#[test]
fn switched_off_no_model_runs() {
    let mut server = Server::start_ready(30);
    let id = prepare(&mut server, false);
    std::thread::sleep(Duration::from_secs(3));
    assert!(entries(&server).is_empty());
    assert_eq!(server.control("summary.prompt"), "");
    let file = server.root.join(format!("data/bots/{id}/MEMORY.md"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), FILE);
}

/// A full disk: without the kept time every look would ask the model again.
#[test]
fn without_the_kept_time_no_model_runs() {
    let mut server = Server::start_ready(30);
    let db = rusqlite::Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_run BEFORE INSERT ON meta WHEN NEW.key LIKE 'memory_care_run:%'
         BEGIN SELECT RAISE(FAIL, 'full'); END",
    )
    .unwrap();
    drop(db);
    let id = prepare(&mut server, true);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(server.control("summary.prompt"), "");
    assert!(entries(&server).is_empty());
    let file = server.root.join(format!("data/bots/{id}/MEMORY.md"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), FILE);
}
