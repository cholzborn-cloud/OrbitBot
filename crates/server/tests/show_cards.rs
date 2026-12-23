//! `botctl show` in one request (ADR 29): every further card joins the same message, in order
//! (maintainer 2026-12-10: "unendlich karten pro nachricht"); `--replace` fixes the last card of
//! the same type. Live test 2026-12-10 before that: a flight card was replaced by the hotel card
//! of the same request, the Orbi still said both were "oben".

mod common;

use common::{Server, wait_for};
use serde_json::Value;
use std::time::Duration;

const MAP: &str = r#"{"type":"map","title":"Alfama","items":[{"name":"Antú Alfama","lat":38.7118,"lon":-9.1303},{"name":"Museu do Fado","lat":38.7109,"lon":-9.1289}]}"#;
const WEATHER: &str = r#"{"type":"weather","city":"Lissabon","icon":"sun","temp":18,"cond":"Sonnig","hi":20,"lo":12,"hours":[["Jetzt","sun",18]],"days":[{"day":"Heute","icon":"sun","pct":0,"lo":12,"hi":20}]}"#;
const WEATHER_2: &str = r#"{"type":"weather","city":"Lissabon","icon":"cloud","temp":16,"cond":"Bewölkt","hi":19,"lo":12,"hours":[["Jetzt","cloud",16]],"days":[{"day":"Heute","icon":"cloud","pct":10,"lo":12,"hi":19}]}"#;

/// Runs `botctl show` once per (card, text) in one request of the primary Orbi; returns its id and
/// one "exit|output" line per call.
fn show_all(server: &Server, shows: &[(&str, &str)]) -> (String, Vec<String>) {
    let with: Vec<(&str, &str, &str)> = shows.iter().map(|(c, t)| (*c, *t, "")).collect();
    show_with(server, &with)
}

/// Like [`show_all`], with extra arguments per call (`--replace`).
fn show_with(server: &Server, shows: &[(&str, &str, &str)]) -> (String, Vec<String>) {
    let a = server.primary()["id"].as_str().unwrap().to_string();
    let mut script = String::from(
        "r() { out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }\n\
         d=$(mktemp -d)\n",
    );
    for (i, (card, text, extra)) in shows.iter().enumerate() {
        script.push_str(&format!(
            "cat > \"$d/c{i}.json\" <<'EOF'\n{card}\nEOF\nr botctl show \"$d/c{i}.json\" --text '{text}' {extra}\n"
        ));
    }
    server.write_control("cards.sh", &script);
    server.send_text(&a, "job:relayscript:cards:silent");
    let lines: Vec<String> = wait_for("all show calls", Duration::from_secs(40), || {
        let out = server.control(&format!("{a}.cards"));
        (out.lines().count() >= shows.len()).then(|| out.lines().map(String::from).collect())
    });
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(&a);
    (a, lines)
}

/// The messages with block cards, oldest first: (types of its cards, text of the bubble).
fn blocks(server: &Server, bot: &str) -> Vec<(Vec<String>, String)> {
    server
        .messages(bot)
        .into_iter()
        .filter_map(|m: Value| {
            let card = &m["card"];
            let list: Vec<Value> = match card["kind"].as_str() {
                Some("block") => vec![card.clone()],
                Some("stack") => card["cards"].as_array()?.clone(),
                _ => return None,
            };
            let types = list
                .iter()
                .map(|c| c["type"].as_str().unwrap_or_default().to_string())
                .collect();
            Some((types, m["text"].as_str().unwrap_or_default().to_string()))
        })
        .collect()
}

fn types(list: &[&str]) -> Vec<String> {
    list.iter().map(|t| t.to_string()).collect()
}

fn products(n: usize) -> String {
    let items: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"name":"Schuh {i}","shop":"Otto","price":"{i},95 €"}}"#))
        .collect();
    format!(r#"{{"type":"products","items":[{}]}}"#, items.join(","))
}

#[test]
fn every_card_of_a_request_joins_one_message_in_order() {
    let server = Server::start_ready(30);
    let (a, lines) = show_all(
        &server,
        &[
            (MAP, "Zwei Orte in der Alfama."),
            (WEATHER, "Am Samstag wird es sonnig."),
            (WEATHER_2, "Am Sonntag wird es bewölkt."),
        ],
    );
    assert!(lines.iter().all(|l| l.starts_with("0|")), "{lines:?}");
    let shown = blocks(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, types(&["map", "weather", "weather"]));
    assert_eq!(
        shown[0].1,
        "Zwei Orte in der Alfama.\n\nAm Samstag wird es sonnig.\n\nAm Sonntag wird es bewölkt."
    );
}

#[test]
fn replace_fixes_the_last_card_of_the_same_type() {
    let server = Server::start_ready(30);
    let (a, lines) = show_with(
        &server,
        &[
            (MAP, "Zwei Orte in der Alfama.", ""),
            (WEATHER, "Am Samstag wird es sonnig.", ""),
            (
                WEATHER_2,
                "Korrigiert: Am Samstag wird es bewölkt.",
                "--replace",
            ),
        ],
    );
    assert!(lines.iter().all(|l| l.starts_with("0|")), "{lines:?}");
    let shown = blocks(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, types(&["map", "weather"]));
    assert_eq!(shown[0].1, "Korrigiert: Am Samstag wird es bewölkt.");
    let card = &server
        .messages(&a)
        .into_iter()
        .rev()
        .find(|m| m["card"]["kind"] == "stack")
        .unwrap()["card"];
    assert_eq!(card["cards"][1]["cond"], "Bewölkt");
    assert_eq!(card["cards"][1]["rev"], 2);
}

#[test]
fn one_show_takes_a_list_of_cards_and_long_result_lists() {
    let server = Server::start_ready(30);
    let list = format!("[{MAP},{WEATHER},{}]", products(60));
    let (a, lines) = show_all(
        &server,
        &[(&list, "Alles für Lissabon."), (&products(201), "Zu viel.")],
    );
    assert!(lines[0].starts_with("0|"), "{lines:?}");
    // The abuse cap names the limit; nothing of that call is shown.
    assert!(
        lines[1].starts_with("1|") && lines[1].contains("mehr als 200"),
        "{lines:?}"
    );
    let shown = blocks(&server, &a);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].0, types(&["map", "weather", "products"]));
    let card = &server
        .messages(&a)
        .into_iter()
        .rev()
        .find(|m| m["card"]["kind"] == "stack")
        .unwrap()["card"];
    assert_eq!(card["cards"][2]["items"].as_array().unwrap().len(), 60);
}

/// The cart card belongs to the server: results shown after `botctl cart add` get their own
/// message, so emptying or re-showing the cart never touches them.
#[test]
fn a_show_after_cart_add_gets_its_own_message() {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    let list = products(2);
    server.write_control(
        "cards.sh",
        &format!(
            "d=$(mktemp -d)\ncat > \"$d/p.json\" <<'EOF'\n{list}\nEOF\n\
             botctl cart add --url https://shop.example/p/1 --name Kaffee --price 1290\n\
             botctl show \"$d/p.json\" --text 'Zwei Alternativen.'\n\
             botctl cart show\n\
             echo done\n"
        ),
    );
    server.send_text(&a, "job:relayscript:cards:silent");
    wait_for("the script", Duration::from_secs(40), || {
        server
            .control(&format!("{a}.cards"))
            .contains("done")
            .then_some(())
    });
    std::thread::sleep(Duration::from_millis(600));
    server.wait_idle(&a);
    let cart = server.get(&format!("/api/bots/{a}/cart")).body;
    let item = cart["items"][0]["id"].as_str().unwrap().to_string();
    let response = server.delete(&format!("/api/bots/{a}/cart/{item}"));
    assert_eq!(response.status, 200);
    let shown = blocks(&server, &a);
    assert_eq!(
        shown,
        vec![(types(&["products"]), "Zwei Alternativen.".to_string())]
    );
}

/// A message that is full (20 cards) goes on in a second one. That one is this turn's own too:
/// a correction takes the card's place there instead of adding a third message.
#[test]
fn replace_also_fixes_a_card_in_the_second_message_of_a_full_one() {
    let server = Server::start_ready(30);
    let full = format!("[{}]", vec![MAP; 20].join(","));
    let (a, lines) = show_with(
        &server,
        &[
            (&full, "Zwanzig Karten.", ""),
            (WEATHER, "Und das Wetter.", ""),
            (WEATHER_2, "Das Wetter, korrigiert.", "--replace"),
        ],
    );
    assert!(lines.iter().all(|l| l.starts_with("0|")), "{lines:?}");
    let shown = blocks(&server, &a);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(
        shown[1],
        (types(&["weather"]), "Das Wetter, korrigiert.".into())
    );
}
