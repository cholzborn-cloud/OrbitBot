//! `botctl step done --file` checks the proof file before the API call: a missing file leaves the
//! step open, an existing one closes it (fake harness job `stepfile:N:PATH:JOB`).

mod common;

use common::{Server, wait_for};
use rusqlite::Connection;
use std::time::Duration;

fn step_status(server: &Server) -> String {
    let db = Connection::open(server.root.join("data/orbitbot.sqlite")).unwrap();
    db.query_row(
        "SELECT status FROM mission_steps WHERE position = 1 AND revised_out IS NULL",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn run_job(server: &Server, bot: &str, text: &str) -> String {
    server.send_text(bot, text);
    server.wait_idle(bot);
    wait_for("steps line", Duration::from_secs(20), || {
        let text = server.control(&format!("{bot}.steps"));
        (!text.is_empty()).then_some(text)
    })
}

#[test]
fn an_existing_proof_file_closes_the_step() {
    let server = Server::start_ready_with(30, &[]);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let proof = server.root.join("beleg.txt");
    std::fs::write(&proof, "ok").unwrap();
    let line = run_job(
        &server,
        &bot,
        &format!("job:plan:1:stepfile:1:{}:reply:fertig", proof.display()),
    );
    assert!(line.starts_with("0|"), "{line}");
    assert_eq!(step_status(&server), "done");
}

#[test]
fn a_missing_proof_file_is_refused_and_the_step_stays_open() {
    let server = Server::start_ready_with(30, &[]);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let missing = server.root.join("fehlt.png");
    let line = run_job(
        &server,
        &bot,
        &format!("job:plan:1:stepfile:1:{}:reply:versucht", missing.display()),
    );
    assert!(
        !line.starts_with("0|") && line.contains("gibt es hier nicht"),
        "{line}"
    );
    assert_eq!(step_status(&server), "todo");
}
