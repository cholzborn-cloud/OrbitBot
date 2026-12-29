//! A paid order takes what was bought out of the cart: one test per way to `paid`, and the rule of
//! which rows of the cart an order means.

use super::cart_paid::{backfill, different_shops};
use super::pay_a::tests::order_in;
use super::store::{CartItem, Move, NewOrder, Order};
use crate::runner::App;
use serde_json::{Value, json};
use std::sync::Arc;

fn row(shop: &str, url: &str, name: &str, qty: i64, cents: i64) -> CartItem {
    CartItem {
        id: 0,
        origin: super::origin_of(url).unwrap(),
        url: url.into(),
        name: name.into(),
        shop: shop.into(),
        variant: String::new(),
        qty,
        unit_cents: cents,
        currency: "EUR".into(),
        image: None,
    }
}

fn coffee(qty: i64) -> CartItem {
    row(
        "Kaffeeshop",
        "https://shop.example/p/1",
        "Kaffeebohnen 1 kg",
        qty,
        1290,
    )
}

fn socks() -> CartItem {
    row(
        "Strickladen",
        "https://stricken.example/p/2",
        "Wollsocken",
        1,
        1250,
    )
}

fn line(name: &str, qty: i64, cents: i64) -> Value {
    json!({ "name": name, "qty": qty, "priceCents": cents })
}

/// A new order of this Orbi at `https://shop.example` (shop name "Kaffeeshop") for `items`.
fn order_of(app: &App, bot: &str, items: &Value) -> Order {
    let mut new: NewOrder = super::store::tests::new_order(bot, &crate::short_id());
    new.shop_name = "Kaffeeshop".into();
    new.items = items.clone();
    app.db.order_insert(&new).unwrap().0
}

fn walk(app: &App, id: &str, states: &[&str]) {
    for to in states {
        let from = app.db.order(id).unwrap().status;
        let m = Move {
            from: &[from.as_str()],
            to,
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(id, &m).unwrap(), "{from} -> {to}");
    }
}

/// The rows were in the cart before the order.
fn earlier(app: &App) {
    app.db
        .conn()
        .execute("UPDATE cart_items SET added_at = 0", [])
        .unwrap();
}

fn bot(app: &App) -> String {
    app.db
        .create_bot("Orbi", None, "claude", None, None, true)
        .id
}

fn put(app: &App, bot: &str, items: &[CartItem]) {
    for item in items {
        app.db.cart_add(bot, item).unwrap();
    }
}

/// `name × qty` of what is left.
fn left(app: &App, bot: &str) -> Vec<String> {
    let mut rows: Vec<String> = app
        .db
        .cart_items(bot)
        .iter()
        .map(|i| format!("{} x{}", i.name, i.qty))
        .collect();
    rows.sort();
    rows
}

/// The cart after an order of `items` became paid, from a cart holding `cart`.
fn after_paid(cart: &[CartItem], items: Value) -> Vec<String> {
    let app = crate::runner::test_app();
    let bot = bot(&app);
    put(&app, &bot, cart);
    let order = order_of(&app, &bot, &items);
    walk(&app, &order.id, &["approved", "paying", "paid"]);
    left(&app, &bot)
}

#[test]
fn what_was_ordered_leaves_the_cart_and_nothing_else() {
    let ordered = json!([line("Kaffeebohnen 1 kg", 1, 1290)]);
    assert_eq!(
        after_paid(&[coffee(1), socks()], ordered.clone()),
        ["Wollsocken x1"]
    );
    // A smaller ordered quantity leaves the difference.
    assert_eq!(
        after_paid(&[coffee(3)], ordered.clone()),
        ["Kaffeebohnen 1 kg x2"]
    );
    // The Orbi writes the name a little differently.
    for name in ["Kaffeebohnen", "Kaffeebohne 1kg", "KAFFEEBOHNEN, 1 KG"] {
        assert!(
            after_paid(&[coffee(1)], json!([line(name, 1, 1290)])).is_empty(),
            "{name}"
        );
    }
    // Only a part of the shop's rows was ordered.
    let filter = row(
        "Kaffeeshop",
        "https://shop.example/p/3",
        "Filterpapier",
        1,
        350,
    );
    assert_eq!(
        after_paid(&[coffee(1), filter.clone()], ordered.clone()),
        ["Filterpapier x1"]
    );
    // Something not in the cart at all was bought: the cart stays.
    assert_eq!(
        after_paid(&[coffee(1)], json!([line("Filterpapier", 1, 350)])),
        ["Kaffeebohnen 1 kg x1"]
    );
}

/// A purchase at the same shop that is not what the cart holds, however close it looks.
#[test]
fn what_only_looks_alike_stays() {
    let thing = |n: u8, name: &str, cents: i64| {
        let url = format!("https://shop.example/p/{n}");
        row("Kaffeeshop", &url, name, 1, cents)
    };
    for (cart, ordered) in [
        (
            vec![thing(1, "USB-Kabel", 1299)],
            vec![line("Handyhülle", 1, 1199)],
        ),
        (
            vec![thing(1, "USB-Kabel", 999), thing(2, "Roman", 1500)],
            vec![line("Handyhülle", 1, 999), line("Lesezeichen", 1, 1500)],
        ),
        (
            vec![thing(1, "Galaxy A55 Panzerglas", 799)],
            vec![line("Galaxy A55 Hülle", 1, 1999)],
        ),
        (
            vec![thing(1, "Galaxy A55 Panzerglas", 799)],
            vec![line("Galaxy A55", 1, 29900)],
        ),
        (
            vec![thing(1, "Nike schwarz Gr. 42", 8900)],
            vec![line("Nike weiß Gr. 38", 1, 8900)],
        ),
        (
            vec![thing(1, "USB-Kabel 1 m", 699)],
            vec![line("USB-Kabel 2 m", 1, 899)],
        ),
        (
            vec![thing(1, "USB-Kabel 1 m", 699)],
            vec![line("USB-Kabel 2 m", 1, 699)],
        ),
        // Which of the two it was, "Nike" alone does not say.
        (
            vec![thing(1, "Nike Gr. 42", 8900), thing(2, "Nike Gr. 38", 8900)],
            vec![line("Nike", 1, 8900)],
        ),
    ] {
        let before: Vec<String> = {
            let mut names: Vec<String> = cart.iter().map(|i| format!("{} x1", i.name)).collect();
            names.sort();
            names
        };
        assert_eq!(after_paid(&cart, json!(ordered)), before, "{ordered:?}");
    }
    // Of two lengths the ordered one goes.
    assert_eq!(
        after_paid(
            &[
                thing(1, "USB-Kabel 1 m", 699),
                thing(2, "USB-Kabel 2 m", 899)
            ],
            json!([line("USB Kabel 2m", 1, 899)])
        ),
        ["USB-Kabel 1 m x1"]
    );
}

/// The Orbi names the row it means: that one goes, whatever the shop's page calls the article.
#[test]
fn a_named_cart_row_is_taken() {
    let app = crate::runner::test_app();
    let bot = bot(&app);
    let blend = row(
        "Kaffeeshop",
        "https://shop.example/p/2",
        "Espresso Dunkel",
        3,
        1290,
    );
    put(&app, &bot, &[coffee(1), blend, socks()]);
    let id = |name: &str| {
        let items = app.db.cart_items(&bot);
        items.iter().find(|i| i.name.starts_with(name)).unwrap().id
    };
    let mut named = line("Hausmischung", 2, 1290);
    named["cartId"] = json!(id("Espresso"));
    // An id that is plainly the wrong row (another shop) takes nothing.
    let mut wrong = line("Filterpapier", 1, 1250);
    wrong["cartId"] = json!(id("Woll"));
    let order = order_of(&app, &bot, &json!([named, wrong]));
    walk(&app, &order.id, &["approved", "paying", "paid"]);
    assert_eq!(
        left(&app, &bot),
        [
            "Espresso Dunkel x1",
            "Kaffeebohnen 1 kg x1",
            "Wollsocken x1"
        ]
    );
}

#[test]
fn one_order_does_not_mix_the_shops_of_the_cart() {
    let app = crate::runner::test_app();
    let bot = bot(&app);
    let at = |shop: &str, url: &str, name: &str| row(shop, url, name, 1, 1000);
    put(
        &app,
        &bot,
        &[
            at("Otto", "https://www.otto.example/p/1", "Kessel"),
            at("Saturn", "https://www.saturn.example/p/2", "Mixer"),
            at("otto.example", "https://preise.example/p/3", "Tasse"),
            at("Otto Marktplatz", "https://m.otto.example/p/4", "Tee"),
        ],
    );
    let rows = app.db.cart_items(&bot);
    let shops = |names: &[&str]| {
        let items: Vec<Value> = names
            .iter()
            .map(|n| json!({"name": n, "cartId": rows.iter().find(|r| r.name == *n).unwrap().id}))
            .collect();
        different_shops(&rows, &json!(items))
    };
    assert_eq!(
        shops(&["Kessel", "Mixer"]).as_deref(),
        Some("Otto und Saturn")
    );
    assert_eq!(
        shops(&["Kessel", "Tasse", "Tee"]),
        None,
        "one shop, also through a price comparison"
    );
    assert_eq!(
        different_shops(&rows, &json!([{"name": "Kessel"}, {"name": "Mixer"}])),
        None
    );
}

#[test]
fn another_shops_rows_stay() {
    let ordered = json!([line("Kaffeebohnen 1 kg", 1, 1290)]);
    let elsewhere = row(
        "Röstwerk",
        "https://roestwerk.example/p/1",
        "Kaffeebohnen 1 kg",
        1,
        1290,
    );
    // The same product page, the offer of another shop: only the shop's name tells them apart.
    let other_offer = row(
        "Otto",
        "https://shop.example/p/9",
        "Kaffeebohnen 1 kg",
        1,
        1290,
    );
    assert_eq!(
        after_paid(&[elsewhere, other_offer], ordered.clone()),
        ["Kaffeebohnen 1 kg x1", "Kaffeebohnen 1 kg x1"]
    );
    // A price comparison is the page, the shop's name says where it is bought.
    let compared = row(
        "Kaffeeshop",
        "https://vergleich.example/p/1",
        "Kaffeebohnen 1 kg",
        1,
        1290,
    );
    assert!(after_paid(&[compared], ordered.clone()).is_empty());
    // A longer name than the site's, on the shop's own site.
    let app = crate::runner::test_app();
    let bot = bot(&app);
    let url = "https://www.roesterei-mueller.example/p/1";
    put(
        &app,
        &bot,
        &[row("Müller Kaffeerösterei", url, "Bohnen 1 kg", 1, 1290)],
    );
    let mut new = super::store::tests::new_order(&bot, "own-site");
    new.shop_origin = "https://roesterei-mueller.example".into();
    new.shop_name = "roesterei-mueller.example".into();
    new.items = json!([line("Bohnen 1 kg", 1, 1290)]);
    let order = app.db.order_insert(&new).unwrap().0;
    walk(&app, &order.id, &["approved", "paying", "paid"]);
    assert!(left(&app, &bot).is_empty());
}

#[test]
fn what_came_into_the_cart_after_the_order_stays() {
    let app = crate::runner::test_app();
    let bot = bot(&app);
    put(&app, &bot, &[coffee(1)]);
    let order = order_of(&app, &bot, &json!([line("Kaffeebohnen 1 kg", 1, 1290)]));
    app.db
        .conn()
        .execute(
            "UPDATE cart_items SET added_at = added_at - 60000 WHERE bot_id = ?",
            [&bot],
        )
        .unwrap();
    put(
        &app,
        &bot,
        &[row(
            "Kaffeeshop",
            "https://shop.example/p/4",
            "Kaffeebohnen 1 kg Espresso",
            1,
            1590,
        )],
    );
    app.db
        .conn()
        .execute(
            "UPDATE cart_items SET added_at = added_at + 60000 WHERE bot_id = ? AND url LIKE '%/4'",
            [&bot],
        )
        .unwrap();
    walk(&app, &order.id, &["approved", "paying", "paid"]);
    assert_eq!(left(&app, &bot), ["Kaffeebohnen 1 kg Espresso x1"]);
}

#[test]
fn an_order_that_is_not_paid_leaves_the_cart_and_a_paid_one_counts_once() {
    let ordered = json!([line("Kaffeebohnen 1 kg", 1, 1290)]);
    for end in ["cancelled", "declined", "expired", "failed", "unknown"] {
        let app = crate::runner::test_app();
        let bot = bot(&app);
        put(&app, &bot, &[coffee(2)]);
        let order = order_of(&app, &bot, &ordered);
        walk(&app, &order.id, &[end]);
        assert_eq!(left(&app, &bot), ["Kaffeebohnen 1 kg x2"], "{end}");
    }
    // Every message after `paid` takes nothing more, and one that skips `paid` takes it.
    for way in [
        &["paid", "shipped", "problem", "shipped", "delivered"][..],
        &["shipped", "out_for_delivery", "delivered"],
        &["delivered"],
    ] {
        let app = crate::runner::test_app();
        let bot = bot(&app);
        put(&app, &bot, &[coffee(3)]);
        let order = order_of(&app, &bot, &ordered);
        walk(&app, &order.id, &["paying"]);
        walk(&app, &order.id, way);
        assert_eq!(left(&app, &bot), ["Kaffeebohnen 1 kg x2"], "{way:?}");
    }
}

/// The server's own booking: the pay card with a recipe, and a routine's purchase by grant.
#[tokio::test]
async fn the_servers_own_payment_empties_the_cart_and_updates_the_card() {
    let app = crate::runner::test_app();
    let order = order_in(&app, true);
    let bot = order.bot_id.clone();
    put(
        &app,
        &bot,
        &[row(
            "shop.example",
            "https://shop.example/p/1",
            "Kaffee",
            1,
            1290,
        )],
    );
    earlier(&app);
    super::cart::sync(&app, &bot);
    let messages = app.db.messages_page(&bot, None, 50, None).len();
    let mut events = app.subscribe_events(None).0;
    super::pay_c::settle(&app, &order, "paid", "pay container", None);
    assert!(left(&app, &bot).is_empty());
    let after = app.db.messages_page(&bot, None, 50, None);
    assert_eq!(after.len(), messages, "no line of its own");
    assert!(
        after.iter().any(|m| m
            .card
            .as_ref()
            .is_some_and(|c| c["text"] == "Der Warenkorb ist leer.")),
        "the cart card follows"
    );
    let mut told = false;
    while let Ok((_, event)) = events.try_recv() {
        told |= serde_json::from_str::<Value>(&event).unwrap()["type"] == "cart";
    }
    assert!(told, "every open app hears of the new cart");
}

async fn claimed_paid(app: &Arc<App>, order: &Order) {
    assert!(app.db.order_confirm(&order.id).unwrap());
    let body = json!({"status": "paid", "totalCents": order.total_cents});
    super::pay_a::claim(app, &order.bot_id, &order.id, &body)
        .await
        .unwrap();
}

/// The Orbi's report after "Fertig": own browser, live screen and the user's browser on the Mac.
#[tokio::test]
async fn the_reported_payment_empties_the_cart_after_a_new_price_too() {
    let app = crate::runner::test_app();
    let order = order_in(&app, true);
    let bot = order.bot_id.clone();
    put(
        &app,
        &bot,
        &[row(
            "shop.example",
            "https://shop.example/p/1",
            "Kaffee",
            1,
            1290,
        )],
    );
    earlier(&app);
    claimed_paid(&app, &order).await;
    assert!(left(&app, &bot).is_empty());

    // The shop asks another price: the successor order means what was in the cart for the first one.
    let app = crate::runner::test_app();
    let first = order_in(&app, false);
    let bot = first.bot_id.clone();
    put(
        &app,
        &bot,
        &[row(
            "shop.example",
            "https://shop.example/p/1",
            "Kaffee",
            1,
            1290,
        )],
    );
    earlier(&app);
    app.db
        .conn()
        .execute("UPDATE orders SET created_at = 1 WHERE id = ?", [&first.id])
        .unwrap();
    walk(&app, &first.id, &["approved", "price_changed"]);
    // It makes its card on a blocking thread, as in the server.
    let (on, old) = (app.clone(), first.clone());
    tokio::task::spawn_blocking(move || super::pay_c::successor_card(&on, &old, Some(1390)))
        .await
        .unwrap();
    let next = app.db.orders_of(&bot, 1).remove(0);
    assert_eq!(next.replaces.as_deref(), Some(first.id.as_str()));
    walk(&app, &next.id, &["approved", "paying"]);
    claimed_paid(&app, &app.db.order(&next.id).unwrap()).await;
    assert!(left(&app, &bot).is_empty());
}

#[test]
fn old_paid_orders_are_cleared_once_at_the_first_start() {
    let app = crate::runner::test_app();
    let bot = bot(&app);
    put(&app, &bot, &[coffee(1), socks()]);
    let order = order_of(&app, &bot, &json!([line("Kaffeebohnen 1 kg", 1, 1290)]));
    let other = order_of(&app, &bot, &json!([line("Wollsocken", 1, 1250)]));
    // As an older version left it: paid and delivered, the cart untouched.
    app.db
        .conn()
        .execute(
            "UPDATE orders SET status = 'delivered' WHERE id = ?",
            [&order.id],
        )
        .unwrap();
    // Alike is not enough for orders of the past: another price, a shorter name.
    let url = "https://shop.example/p/7";
    put(
        &app,
        &bot,
        &[row("Kaffeeshop", url, "Mahlwerk Keramik", 1, 4900)],
    );
    earlier(&app);
    for alike in [line("Mahlwerk Keramik", 1, 4500), line("Mahlwerk", 1, 4900)] {
        let old = order_of(&app, &bot, &json!([alike]));
        app.db
            .conn()
            .execute("UPDATE orders SET status = 'paid' WHERE id = ?", [&old.id])
            .unwrap();
    }
    backfill(&app);
    assert_eq!(left(&app, &bot), ["Mahlwerk Keramik x1", "Wollsocken x1"]);
    assert_eq!(app.db.order(&other.id).unwrap().status, "awaiting_approval");
    // Never again: the user puts the same thing in once more.
    put(&app, &bot, &[coffee(1)]);
    earlier(&app);
    backfill(&app);
    assert_eq!(left(&app, &bot).len(), 3);
}

/// "Ja, wurde bezahlt": the user alone settles an unclear order, once, and nothing is bought again.
#[tokio::test]
async fn an_unclear_order_is_settled_by_the_user_and_nothing_else_is() {
    let app = crate::runner::test_app();
    let order = order_in(&app, true);
    let bot = order.bot_id.clone();
    app.hold_drain(&bot);
    let coffee = row(
        "shop.example",
        "https://shop.example/p/1",
        "Kaffee",
        1,
        1290,
    );
    put(&app, &bot, &[coffee]);
    earlier(&app);
    super::pay_c::settle(&app, &order, "unknown", "page not recognised", None);
    assert_eq!(left(&app, &bot).len(), 1);
    let block = super::order::block_of(&app.db.order(&order.id).unwrap());
    assert_eq!(
        (&block["orderId"], &block["total"]),
        (&json!(order.id), &json!("12,90 €"))
    );
    let paid = super::pay_a::confirm_paid(&app, &order.id).unwrap();
    assert_eq!(paid.status, "paid");
    assert!(left(&app, &bot).is_empty());
    assert_eq!(
        app.db.orders_of(&bot, 10).len(),
        1,
        "nothing is ordered again"
    );
    let events = app.db.order_events(&order.id);
    let last = events.last().unwrap();
    assert_eq!(
        (&last["actor"], &last["to"]),
        (&json!("user"), &json!("paid"))
    );
    let told = |app: &App| {
        app.db
            .messages_page(&bot, None, 50, None)
            .iter()
            .filter(|m| m.role == "event" && m.text.contains("wurde bezahlt"))
            .count()
    };
    assert_eq!(told(&app), 1);
    assert!(super::order::block_of(&paid).get("orderId").is_none());
    // The second tap, another window, an old page.
    let again = super::pay_a::confirm_paid(&app, &order.id).unwrap_err();
    assert_eq!(again.code, "order_state");
    assert_eq!(
        (told(&app), app.db.order_events(&order.id).len()),
        (1, events.len())
    );
    assert_eq!(
        super::pay_a::confirm_paid(&app, "none").unwrap_err().code,
        "order_not_found"
    );
}

#[test]
fn only_an_unclear_order_can_be_called_paid() {
    for state in [
        "awaiting_approval",
        "approved",
        "paying",
        "waiting_3ds",
        "paid",
        "shipped",
        "delivered",
        "problem",
        "declined",
        "failed",
        "cancelled",
        "expired",
        "price_changed",
    ] {
        let app = crate::runner::test_app();
        let bot = bot(&app);
        let order = order_of(&app, &bot, &json!([line("Kaffee", 1, 1290)]));
        if state != "awaiting_approval" {
            walk(&app, &order.id, &[state]);
        }
        let error = super::pay_a::confirm_paid(&app, &order.id).unwrap_err();
        assert_eq!(error.code, "order_state", "{state}");
        assert_eq!(app.db.order(&order.id).unwrap().status, state);
    }
}

/// A size or an amount is told by its number: one that only starts like another is another article.
#[test]
fn another_number_is_another_article() {
    for (there, bought) in [
        ("Powerbank 1000 mAh", "Powerbank 10000 mAh"),
        ("Puzzle Alpen 1000 Teile", "Puzzle Alpen 10000 Teile"),
        ("USB-Stick 128 GB", "USB-Stick 256 GB"),
        ("Kabel 1 m", "Kabel 10 m"),
        ("Saft 1,5 l", "Saft 15 l"),
        ("Saft 15 l", "Saft 1.5 l"),
    ] {
        for (there, bought) in [(there, bought), (bought, there)] {
            let cart = row("Kaffeeshop", "https://shop.example/p/1", there, 1, 999);
            let left = after_paid(&[cart], json!([line(bought, 1, 999)]));
            assert_eq!(left.len(), 1, "{there} / {bought}: {left:?}");
        }
    }
    // The same number, however it is written.
    for (there, bought) in [
        ("Powerbank 10.000 mAh", "Powerbank 10000 mAh"),
        ("Saft 1,5 l", "Saft 1.5l"),
    ] {
        let cart = row("Kaffeeshop", "https://shop.example/p/1", there, 1, 999);
        let left = after_paid(&[cart], json!([line(bought, 1, 999)]));
        assert!(left.is_empty(), "{there} / {bought}: {left:?}");
    }
}
