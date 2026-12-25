//! The turn contract (U4): what the user's message expects (a card, the Mac) against what the
//! Orbi did in the turn. A broken promise gets one quiet reminder; a plain message none.

mod common;

use common::{Server, wait_for};
use std::time::Duration;

fn reminders(server: &Server, bot: &str) -> String {
    server.control(&format!("{bot}.contract"))
}

fn ask(text: &str) -> (Server, String) {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&a, text);
    (server, a)
}

fn one_reminder(text: &str, needle: &str) {
    let (server, a) = ask(text);
    let got = wait_for("the reminder", Duration::from_secs(20), || {
        let r = reminders(&server, &a);
        (!r.is_empty()).then_some(r)
    });
    assert!(got.contains(needle), "{got}");
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(
        reminders(&server, &a).matches("\n---").count(),
        1,
        "only once"
    );
}

#[test]
fn a_card_wish_without_a_card_gets_one_reminder() {
    one_reminder("Wie wird das Wetter morgen in Berlin?", "botctl show");
}

#[test]
fn work_on_a_software_package_gets_no_reminder() {
    // 2026-12-23: "Paket" counted as a parcel.
    let (server, a) = ask("Installier mit apt das Paket cowsay");
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(reminders(&server, &a), "");
}

#[test]
fn a_mac_wish_without_a_try_on_the_mac_gets_one_reminder() {
    one_reminder("Räum meine Downloads auf dem Mac auf", "botctl mac");
}

#[test]
fn a_plain_message_gets_no_reminder() {
    let (server, a) = ask("Erzähl mir einen Witz");
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(reminders(&server, &a), "");
}

/// `botctl cart add` draws the cart card itself: no reminder to show one.
#[test]
fn an_item_put_in_the_cart_counts_as_the_card() {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    server.write_control(
        "cart.sh",
        "botctl cart add --url https://shop.example/p/1 --name Kaffee --price 1290\n",
    );
    server.send_text(
        &a,
        "Bestell mir Kaffeebohnen job:relayscript:cart:reply:Liegt_im_Warenkorb",
    );
    wait_for("the cart", Duration::from_secs(40), || {
        let cart = server.get(&format!("/api/bots/{a}/cart")).body;
        (cart["totalCents"] == 1290).then_some(())
    });
    server.wait_idle(&a);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(reminders(&server, &a), "");
}
