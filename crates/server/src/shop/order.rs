//! Orders (ADR 29 D2, D16, D20): `botctl order create` makes an order, the server builds the money
//! approval card (kind `order:<id>`, 15 minutes, never "Immer erlauben") and the order block, and
//! returns at once. What happens after "Erlauben" is in `pay_a`.

use super::store::{NewOrder, Order};
use super::{color_of, domain_of, money, origin_of};
use crate::cards::{self, Producer};
use crate::error::ApiError;
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long an order card waits (seconds). 15 minutes; `SHOP_ORDER_EXPIRES_SECONDS` shortens it for tests.
static TTL_SECONDS: AtomicU64 = AtomicU64::new(15 * 60);

pub fn set_ttl_seconds(seconds: u64) {
    TTL_SECONDS.store(seconds.max(1), Ordering::Relaxed);
}

pub fn ttl() -> Duration {
    Duration::from_secs(TTL_SECONDS.load(Ordering::Relaxed))
}

const MAX_TOTAL_CENTS: i64 = 5_000_000;

/// The state names of an order in the words of the order block (D1, build plan 6).
pub fn status_text(status: &str) -> &'static str {
    match status {
        "awaiting_approval" | "approved" => "Wartet aufs Bezahlen",
        "paying" | "waiting_3ds" => "Bezahlen am Bildschirm",
        "paid" => "Bestellt, wird verpackt",
        "shipped" | "out_for_delivery" => "Unterwegs",
        "delivered" => "Zugestellt",
        "declined" => "Nicht bezahlt",
        "failed" | "problem" => "Problem",
        "price_changed" => "Preis geändert, neue Karte",
        "unknown" => "Unklar",
        // cancelled, expired
        _ => "Nicht bestellt",
    }
}

fn progress(status: &str) -> Option<f64> {
    match status {
        "paid" => Some(0.1),
        "shipped" | "out_for_delivery" => Some(0.65),
        "delivered" => Some(1.0),
        _ => None,
    }
}

fn items_text(items: &Value) -> String {
    let text = items
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let qty = item["qty"].as_i64().unwrap_or(1);
            let mut name = item["name"].as_str().unwrap_or("Artikel").to_string();
            // Its size or color, unless the name says it already.
            if let Some(variant) = item["variant"].as_str() {
                let said = super::cart_paid::words(&name);
                if !super::cart_paid::words(variant)
                    .iter()
                    .all(|w| said.contains(w))
                {
                    name = format!("{name} ({variant})");
                }
            }
            if qty > 1 {
                format!("{qty}× {name}")
            } else {
                name
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let text: String = text.chars().take(290).collect();
    if text.is_empty() {
        "Bestellung".into()
    } else {
        text
    }
}

/// The order block as the card spec wants it (not yet validated).
pub fn block_of(order: &Order) -> Value {
    let domain = domain_of(&order.shop_origin);
    let container_paying = order.payment_kind == "container" && order.status == "paying";
    // The user tapped "Erledigt"; the Orbi has not reported yet.
    let confirming = order.confirmed_by_user && order.status == "paying" && !container_paying;
    let mut block = json!({
        "type": "order",
        "shop": order.shop_name.chars().take(80).collect::<String>(),
        "domain": domain.chars().take(80).collect::<String>(),
        "color": color_of(&domain),
        "status": if container_paying {
            "Wird bezahlt"
        } else if confirming {
            "Wird bestätigt"
        } else {
            status_text(&order.status)
        },
        "state": if container_paying { "container_paying" } else if confirming { "confirming" } else { order.status.as_str() },
        "items": items_text(&order.items),
    });
    if let Some(no) = order.order_no.as_deref().filter(|n| !n.is_empty()) {
        block["no"] = json!(no.chars().take(60).collect::<String>());
    }
    if let Some(carrier) = order.carrier.as_deref().filter(|c| !c.is_empty()) {
        block["carrier"] = json!(carrier.chars().take(40).collect::<String>());
        block["carrierColor"] = json!(if carrier.eq_ignore_ascii_case("dhl") {
            "#ffcc00"
        } else {
            color_of(carrier)
        });
    }
    if let Some(p) = progress(&order.status) {
        block["progress"] = json!(p);
    }
    if matches!(
        order.status.as_str(),
        "problem" | "failed" | "declined" | "unknown"
    ) {
        block["problem"] = json!(true);
    }
    if order.status == "unknown" {
        // The approved amount, never another one a shop may have shown.
        block["orderId"] = json!(order.id);
        block["total"] = json!(money(order.total_cents, &order.currency));
    }
    block
}

/// At the start: orders that became unclear before there was "Ja, wurde bezahlt" get the button.
pub fn redraw_unclear(app: &App) {
    for order in app.db.orders_in(&["unknown"]) {
        let lacks = order
            .message_id
            .and_then(|id| app.db.message(id))
            .and_then(|m| m.card)
            .is_some_and(|card| card["type"] == "order" && card["orderId"].is_null());
        if lacks {
            refresh_block(app, &order);
        }
    }
}

/// Redraws the order's block in its chat (same message, higher `rev`).
pub fn refresh_block(app: &App, order: &Order) {
    let Some(message_id) = order.message_id else {
        return;
    };
    let card = match cards::validate(Producer::Server, &block_of(order)) {
        Ok(card) => card,
        Err(error) => {
            warn!("shop", "The order block was refused: {}", error.message);
            return;
        }
    };
    app.update_card(message_id, |old| {
        let rev = old["rev"].clone();
        *old = card.clone();
        old["rev"] = rev;
        true
    });
}

/// The order with the newest state (after a compare-and-set), blocks redrawn.
pub fn refreshed(app: &App, id: &str) -> Option<Order> {
    let order = app.db.order(id)?;
    refresh_block(app, &order);
    // Every way to `paid` passes here, so the open apps hear of the cart it emptied.
    if app.db.take_cart_note(id) {
        super::cart::redraw(app, &order.bot_id);
    }
    Some(order)
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::bad("order_invalid", message.into())
}

fn text_of(v: &Value, key: &str, max: usize) -> Option<String> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(max).collect())
}

/// A date `YYYY-MM-DD`; the order of the text is the order of the days.
fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
}

/// What the Orbi may ask for in `POST /api/orbi/orders`, checked.
struct Request {
    origin: String,
    checkout_url: String,
    items: Value,
    total_cents: i64,
    currency: String,
    gift: Option<Value>,
    deliver_by: Option<String>,
    idem_key: String,
    shop_name: String,
}

/// Every key `botctl order create --json` knows. Another one (a deadline outside `gift`, a shop
/// name under another key) is refused: a check must never be skipped by a misplaced field.
const KEYS: [&str; 12] = [
    "checkoutUrl",
    "origin",
    "items",
    "totalCents",
    "currency",
    "paymentKind",
    "idemKey",
    "gift",
    "expectedDelivery",
    "shop",
    "addressEntry",
    "text",
];

fn parse(v: &Value) -> Result<Request, ApiError> {
    if let Some(unknown) = v
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .find(|k| !KEYS.contains(&k.as_str()))
    {
        return Err(invalid(format!(
            "Das Feld `{unknown}` gibt es nicht. Erlaubt: {}. Das Wunschdatum steht in gift.deliverBy.",
            KEYS.join(", ")
        )));
    }
    let checkout_url =
        text_of(v, "checkoutUrl", 500).ok_or_else(|| invalid("checkoutUrl fehlt."))?;
    let origin = origin_of(&checkout_url).ok_or_else(|| {
        ApiError::bad(
            "shop_origin_mismatch",
            "Die Kasse muss eine https-Adresse sein.",
        )
    })?;
    if let Some(said) = text_of(v, "origin", 200)
        && origin_of(&said).as_deref() != Some(origin.as_str())
    {
        return Err(ApiError::bad(
            "shop_origin_mismatch",
            "origin und checkoutUrl gehören nicht zum selben Shop.",
        ));
    }
    let items = v["items"]
        .as_array()
        .filter(|l| !l.is_empty() && l.len() <= 30)
        .ok_or_else(|| invalid("items braucht 1 bis 30 Artikel."))?;
    let mut clean = Vec::new();
    for item in items {
        let name = text_of(item, "name", 120)
            .ok_or_else(|| invalid("Jeder Artikel braucht einen name."))?;
        let qty = item["qty"].as_i64().unwrap_or(1);
        if !(1..=99).contains(&qty) {
            return Err(invalid("qty muss zwischen 1 und 99 liegen."));
        }
        let mut entry = json!({ "name": name, "qty": qty });
        if let Some(variant) = text_of(item, "variant", crate::cards::shop::MAX_CART_VARIANT) {
            entry["variant"] = json!(variant);
        }
        if let Some(cents) = item["priceCents"]
            .as_i64()
            .filter(|c| (0..=MAX_TOTAL_CENTS).contains(c))
        {
            entry["priceCents"] = json!(cents);
        }
        // The row of the cart this is, as `cart list` writes its id (cart_paid).
        let row = &item["cartId"];
        if let Some(id) = row.as_i64().or_else(|| row.as_str()?.parse().ok()) {
            entry["cartId"] = json!(id);
        }
        clean.push(entry);
    }
    let total_cents = v["totalCents"]
        .as_i64()
        .filter(|c| (1..=MAX_TOTAL_CENTS).contains(c))
        .ok_or_else(|| invalid("totalCents muss die Gesamtsumme in Cent sein (größer 0)."))?;
    let currency = text_of(v, "currency", 3)
        .unwrap_or_else(|| "EUR".into())
        .to_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(invalid("currency muss ein Währungscode wie EUR sein."));
    }
    if let Some(kind) = text_of(v, "paymentKind", 30)
        && kind != "screen"
    {
        return Err(invalid(
            "paymentKind ist heute nur `screen`: Der Nutzer bezahlt selbst auf dem Bildschirm.",
        ));
    }
    let idem_key = text_of(v, "idemKey", 80)
        .ok_or_else(|| invalid("idemKey fehlt (derselbe Wert bei jedem Wiederholen)."))?;
    // A gift: who gets it, the card text, wrapping, and the day it must be there.
    let mut gift = None;
    let mut deliver_by = None;
    if !v["gift"].is_null() {
        let recipient =
            text_of(&v["gift"], "recipient", 80).ok_or_else(|| invalid("gift.recipient fehlt."))?;
        let mut entry = json!({ "recipient": recipient });
        if let Some(message) = text_of(&v["gift"], "message", 300) {
            entry["message"] = json!(message);
        }
        if let Some(wrap) = v["gift"]["wrap"].as_bool() {
            entry["wrap"] = json!(wrap);
        }
        if let Some(by) = text_of(&v["gift"], "deliverBy", 10) {
            if !is_date(&by) {
                return Err(invalid("gift.deliverBy muss ein Datum JJJJ-MM-TT sein."));
            }
            let expected = text_of(v, "expectedDelivery", 10)
                .filter(|d| is_date(d))
                .ok_or_else(|| invalid("Mit gift.deliverBy brauche ich expectedDelivery (JJJJ-MM-TT): wann der Shop liefert."))?;
            if expected > by {
                return Err(ApiError::coded(
                    StatusCode::CONFLICT,
                    "gift_late",
                    format!(
                        "Die Lieferung käme am {expected}, das Geschenk soll aber bis {by} da sein. Bestell nicht; sag es dem Nutzer und such einen schnelleren Shop."
                    ),
                ));
            }
            entry["deliverBy"] = json!(by);
            deliver_by = Some(by);
        }
        gift = Some(entry);
    }
    let shop_name = text_of(v, "shop", 80).unwrap_or_else(|| domain_of(&origin));
    Ok(Request {
        origin,
        checkout_url,
        items: Value::Array(clean),
        total_cents,
        currency,
        gift,
        deliver_by,
        idem_key,
        shop_name,
    })
}

/// The one address entry to deliver to: named by `addressEntry` (name or id), or the only one there is.
fn resolve_address(app: &App, wanted: Option<&str>) -> Result<Option<String>, ApiError> {
    let entries: Vec<_> = app
        .db
        .vault_entries()
        .into_iter()
        .filter(|e| e.kind == "address")
        .collect();
    if let Some(wanted) = wanted {
        return Ok(entries
            .iter()
            .find(|e| e.id == wanted || e.name.eq_ignore_ascii_case(wanted))
            .map(|e| e.id.clone()));
    }
    // The default address (saved from a purchase form) is taken without asking (ADR 31 D4).
    let default = app.db.meta(crate::vault::DEFAULT_ADDRESS);
    if let Some(entry) = entries.iter().find(|e| Some(&e.id) == default.as_ref()) {
        return Ok(Some(entry.id.clone()));
    }
    match entries.as_slice() {
        [] => Ok(None),
        [one] if default.as_deref() == Some(crate::vault::NO_DEFAULT_ADDRESS) => {
            Err(invalid(format!(
                "Die einzige gespeicherte Adresse „{}“ war für ein Geschenk. Nenne addressEntry: diesen Namen, wenn wieder dorthin geliefert wird, sonst einen neuen wie „Zuhause“; dann bekommt der Nutzer ein Adressformular.",
                one.name
            )))
        }
        [one] => Ok(Some(one.id.clone())),
        _ => Err(invalid(
            "Es gibt mehrere Adressen. Nenne addressEntry (der Name aus `botctl secret list`).",
        )),
    }
}

/// The same purchase asked again ("mach zwei draus"): the same row of the cart, or the same shop
/// with an article of the same name for the same person. Another address is a change of that
/// purchase: the older pay card shows where it no longer goes. Presents for two people stay two.
fn same_purchase(old: &Order, new: &NewOrder) -> bool {
    old.bot_id == new.bot_id
        && old.shop_origin == new.shop_origin
        && same_wish((&old.items, &old.gift), (&new.items, &new.gift))
}

/// `same_purchase` for the articles and the gift of two orders at one shop.
pub(super) fn same_wish(old: (&Value, &Option<Value>), new: (&Value, &Option<Value>)) -> bool {
    let row = |i: &Value| i["cartId"].as_i64();
    let name = |i: &Value| i["name"].as_str().unwrap_or_default().trim().to_lowercase();
    let recipient = |gift: &Option<Value>| gift.as_ref().map(|g| g["recipient"].clone());
    let same_person = recipient(old.1) == recipient(new.1);
    let (Some(before), Some(now)) = (old.0.as_array(), new.0.as_array()) else {
        return false;
    };
    before.iter().any(|a| {
        now.iter().any(|b| match (row(a), row(b)) {
            (Some(a), Some(b)) => a == b,
            _ => same_person && name(a) == name(b),
        })
    })
}

/// Saves a new order. Older pay cards for the same purchase close with it, so only one can be paid;
/// while the same purchase is being paid there is no second order. An idemKey that is known already
/// only gives its order back. (The order, whether it is new, the replaced ones.)
fn insert_alone(app: &App, new: &NewOrder) -> Result<(Order, bool, Vec<Order>), ApiError> {
    // The lock of the pay card's approval: a "bezahlen" on the older card comes before or after this.
    let _ops = app
        .card_ops
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(order) = app.db.order_by_key(&new.idem_key)? {
        return Ok((order, false, Vec::new()));
    }
    let mut same = app.db.orders_open(&new.bot_id)?;
    same.retain(|o| same_purchase(o, new));
    if same.iter().any(|o| o.status != "awaiting_approval") {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Genau dieser Einkauf wird gerade bezahlt. Bestell nichts Neues, sonst bezahlt der Nutzer doppelt. Beende deinen Turn; das Ergebnis kommt als [event].",
        ));
    }
    let (order, created) = app.db.order_insert(new)?;
    let mut replaced = Vec::new();
    // One with an approval card from before ADR 31 ends with that card.
    for old in same.into_iter().filter(|o| o.approval_id.is_none()) {
        let closed = app.db.order_move(
            &old.id,
            &super::store::Move {
                from: &["awaiting_approval"],
                to: "cancelled",
                actor: "server",
                detail: format!("replaced by {}", order.id),
                finished: true,
                ..Default::default()
            },
        )?;
        if closed {
            replaced.push(old);
        }
    }
    Ok((order, created, replaced))
}

/// An idemKey that is known already, now with another address, recipient or day (`address`: `None`
/// for one nobody saved yet). The open pay card shows the old delivery: it closes, and only a new
/// order with a new card and a new yes can be paid. While the order is being paid nothing changes.
fn same_delivery(
    app: &std::sync::Arc<App>,
    order: &Order,
    address: Option<&str>,
    req: &Request,
) -> Result<(), ApiError> {
    if order.address_entry.as_deref() == address
        && order.gift == req.gift
        && order.deliver_by == req.deliver_by
    {
        return Ok(());
    }
    let refused = |why: &str| Err(ApiError::coded(StatusCode::CONFLICT, "order_state", why));
    let closed = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        order.approval_id.is_none()
            && app.db.order_move(
                &order.id,
                &super::store::Move {
                    from: &["awaiting_approval"],
                    to: "cancelled",
                    actor: "server",
                    detail: super::store::NEW_DELIVERY.into(),
                    finished: true,
                    ..Default::default()
                },
            )?
    };
    if closed {
        super::pay_b::close_pay_card(app, order, "replaced");
        refreshed(app, &order.id);
        return refused(
            "Die Lieferung ist jetzt eine andere (Adresse oder Geschenk). Die alte Bezahlkarte ist geschlossen, bezahlt ist nichts. Trag die Lieferung in der Kasse ein und bestell mit einem neuen idemKey; der Nutzer bekommt eine neue Bezahlkarte.",
        );
    }
    match app.db.order(&order.id).map(|o| o.status).as_deref() {
        Some("awaiting_approval" | "approved" | "paying" | "waiting_3ds") => refused(
            "Diese Bestellung wird gerade bezahlt, mit der bisherigen Lieferung. Bestell nichts Neues, sonst bezahlt der Nutzer doppelt. Sag ihm, dass sich Adresse und Geschenk jetzt nicht mehr ändern lassen, und beende deinen Turn.",
        ),
        _ => Ok(()),
    }
}

/// Why there is no second order while `open` is being paid, and what ends that.
fn in_payment(open: &Order) -> String {
    let shop = &open.shop_name;
    if open.confirmed_by_user {
        return format!(
            "Der Nutzer hat die Bestellung bei {shop} bezahlt (Erledigt), du hast es nur noch nicht gemeldet. Melde es zuerst: `botctl order status {} paid --total {}`. Dann bestell dies noch einmal.",
            open.id, open.total_cents
        );
    }
    format!(
        "Der Nutzer bezahlt gerade eine Bestellung bei {shop}. Bestell so lange nichts Neues, sonst bezahlt er doppelt. Beende deinen Turn; sein Tipp auf Erledigt oder Gerade nicht kommt als [event]."
    )
}

/// `POST /api/orbi/orders`: makes the order and its two cards and returns without waiting.
pub async fn create(app: &std::sync::Arc<App>, me: &str, v: &Value) -> Result<Value, ApiError> {
    if app.in_other_chat(me) {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "shop_not_here",
            "Bestellt wird nur im Einzelchat des Nutzers, nicht in einer Gruppe und nicht für einen anderen Orbi.",
        ));
    }
    let req = parse(v)?;
    let key = format!("{me}:{}", req.idem_key);
    // Straight on a Mac the user pays in their own browser, where no server sees a second purchase.
    if app.on_mac()
        && let Some(open) = app.db.order_in_payment(me, &key)?
    {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            in_payment(&open),
        ));
    }
    if app.on_mac() && app.db.order_by_key(&key)?.is_none() {
        let names: Vec<&str> = req
            .items
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i["name"].as_str())
            .collect();
        if let Some(open) = app.db.order_unclear(me, &req.origin, &names)? {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "order_state",
                format!(
                    "Ob diese Artikel bei {} schon gekauft sind, ist nicht bestätigt (Bestellung {}). Bestell sie nicht nochmal. Sag dem Nutzer, er soll im Shop nachsehen; erst wenn er danach schreibt, dass er sie noch will, bestellst du neu.",
                    open.shop_name, open.id
                ),
            ));
        }
    }
    let rows = app.db.cart_items(me);
    // The amount of the pay card would say € for another currency.
    if text_of(v, "currency", 3).is_none()
        && let Some(currency) = super::cart_paid::other_currency(&rows, &req.items)
    {
        return Err(invalid(format!(
            "currency fehlt: Im Warenkorb liegen diese Artikel in {currency}. Nenne die Währung, die die Kasse zeigt."
        )));
    }
    if let Some(shops) = super::cart_paid::different_shops(&rows, &req.items) {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "order_invalid",
            format!(
                "Diese Artikel liegen im Warenkorb in verschiedenen Shops ({shops}). Eine Bestellung gilt für einen Shop: Bestell je Shop einmal. Willst du alles in einem Shop kaufen, tausch den Artikel vorher im Warenkorb gegen den aus diesem Shop."
            ),
        ));
    }
    // The address is the user's own entry: a missing one becomes a secure form, not a guess.
    let wanted = text_of(v, "addressEntry", 100);
    let known = app.db.order_by_key(&key)?;
    let address = match (&known, &wanted) {
        // The same request once more, without a word about the address: it stays the order's own.
        (Some(order), None) => order.address_entry.clone(),
        _ => resolve_address(app, wanted.as_deref())?,
    };
    if let Some(order) = &known {
        same_delivery(app, order, address.as_deref(), &req)?;
    }
    let Some(address) = address else {
        let name = wanted.unwrap_or_else(|| "Lieferadresse".into());
        // After saving, the server wakes the Orbi with the idemKey (ADR 31 D5).
        let form = app
            .secret_form_with(
                me,
                &name,
                "address",
                json!({
                    "shop": req.shop_name,
                    "wake": { "idemKey": req.idem_key, "gift": req.gift.is_some() },
                    // The app fills the form from an address the user already has (form-values).
                    "prefillId": app.db.vault_entries().into_iter().find(|e| e.kind == "address").map(|e| e.id),
                }),
            )
            .map_err(|e| ApiError::bad("order_invalid", e))?;
        return Ok(json!({
            "status": "address_missing",
            "messageId": form["messageId"],
            "message": "Die Lieferadresse fehlt. Der Nutzer hat ein Adressformular bekommen, dein Satz zur Bezahlkarte steht nicht im Chat. Sag jetzt mit `botctl say` in einem Satz, was du schon erledigt hast und dass nur noch die Adresse fehlt; dein Schlusstext ist nach der Karte unsichtbar. Beende dann deinen Turn; der Server weckt dich nach dem Speichern, dann bestellst du noch einmal mit demselben idemKey."
        }));
    };
    let origin = app.run_origin(me).unwrap_or_else(|| "user".into());
    let items_hash = crate::attachments::sha1_hex(
        json!([req.origin, req.items, req.total_cents, req.currency])
            .to_string()
            .as_bytes(),
    );
    let new = NewOrder {
        id: crate::short_id(),
        bot_id: me.to_string(),
        run_origin: origin,
        // The routine comes from the server's own run state, never from the request (ADR 30).
        routine_id: app.run_routine_id(me),
        idem_key: key,
        replaces: None,
        shop_origin: req.origin.clone(),
        shop_name: req.shop_name.clone(),
        checkout_url: req.checkout_url.clone(),
        // With the pictures of the cart rows, so that the order still shows them later (`botctl find`), and their sizes.
        items: super::cart_paid::with_variants(
            &rows,
            &app.with_cart_pictures(me, &req.items),
            req.total_cents,
        ),
        items_hash,
        total_cents: req.total_cents,
        currency: req.currency.clone(),
        address_entry: Some(address),
        payment_kind: "screen".into(),
        payment_entry: None,
        gift: req.gift.clone(),
        deliver_by: req.deliver_by.clone(),
        expires_at: crate::db::now() + ttl().as_millis() as i64,
    };
    let (order, created, replaced) = insert_alone(app, &new)?;
    for old in &replaced {
        super::pay_b::close_pay_card(app, old, "replaced");
        refreshed(app, &old.id);
    }
    if !created {
        same_delivery(app, &order, new.address_entry.as_deref(), &req)?;
        if order.items_hash != new.items_hash {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "order_state",
                "Der idemKey gehört zu einer anderen Bestellung (andere Artikel oder Summe). Nimm einen neuen idemKey.",
            ));
        }
        let open = matches!(
            order.status.as_str(),
            "awaiting_approval" | "approved" | "paying" | "waiting_3ds"
        );
        return Ok(json!({
            "status": order.status, "orderId": order.id, "existing": true,
            "message": if open {
                "Diese Bestellung gibt es schon (derselbe idemKey). Beende deinen Turn; der Stand kommt als [event].".to_string()
            } else {
                format!("Diese Bestellung gibt es schon und ist „{}“. Bestell sie nicht noch einmal, außer der Nutzer will es; dann nimm einen neuen idemKey.", status_text(&order.status))
            }
        }));
    }
    // A routine with a purchase grant (ADR 30): inside its limits the pay container pays, no card.
    if order.run_origin == "routine" && super::grant::try_auto(app, &order) {
        return Ok(json!({
            "status": "paying", "orderId": order.id,
            "message": "Die Bestellung liegt innerhalb der Erlaubnis. Der Server bezahlt selbst; du tust nichts mehr. Das Ergebnis steht im Chat. Beende deinen Turn."
        }));
    }
    let text = text_of(v, "text", 600).unwrap_or_default();
    post_cards_with(app, &order, &text).await?;
    // The cards are the answer: no closing text goes under them, and words the user wrote while the
    // Orbi worked are answered with them.
    app.mark_card(me);
    app.answered_words(me);
    if app.on_mac() {
        return Ok(json!({
            "status": "pending", "orderId": order.id,
            "message": "Die Bezahlkarte ist im Chat. Du bestellst und bezahlst nichts selbst: Beende deinen Turn. Der Nutzer bezahlt in seinem Browser und tippt dann auf Erledigt oder Gerade nicht; das kommt als [event] für dich."
        }));
    }
    Ok(json!({
        "status": "pending", "orderId": order.id,
        "message": "Die Bezahlkarte ist im Chat. Du bestellst und bezahlst nichts selbst: Beende deinen Turn. Bezahlt der Nutzer in der Karte, trägt der Server die Karte ein; das Ergebnis kommt als [event] für dich."
    }))
}

/// The order block and the approval card of a new order. Whatever fails, the order does not stay
/// `awaiting_approval` without a card (its idemKey would be dead): it becomes `failed`.
pub async fn post_cards(app: &std::sync::Arc<App>, order: &Order) -> Result<(), ApiError> {
    post_cards_with(app, order, "").await
}

/// `post_cards` with the Orbi's sentence above the cards.
async fn post_cards_with(
    app: &std::sync::Arc<App>,
    order: &Order,
    text: &str,
) -> Result<(), ApiError> {
    let result = post_cards_inner(app, order, text).await;
    if result.is_err() {
        let _ = app.db.order_move(
            &order.id,
            &super::store::Move {
                from: &["awaiting_approval"],
                to: "failed",
                actor: "server",
                detail: "no approval card".into(),
                error: Some("Die Freigabekarte konnte nicht gespeichert werden.".into()),
                finished: true,
                ..Default::default()
            },
        );
        refreshed(app, &order.id);
    }
    result
}

async fn post_cards_inner(
    app: &std::sync::Arc<App>,
    order: &Order,
    text: &str,
) -> Result<(), ApiError> {
    let block =
        cards::validate(Producer::Server, &block_of(order)).map_err(|e| invalid(e.message))?;
    let message = app
        .add_card_with(&order.bot_id, text, block)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    app.db.order_link(&order.id, None, Some(message.id))?;
    // The pay card is the one money approval of a purchase (ADR 31 D1): no `order:` card.
    app.add_card(&order.bot_id, pay_card(app, order))
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(())
}

/// An `order:` money approval as orders had them before ADR 31. Only tests make new ones: cards
/// still pending from before the update are decided by `pay_a::decided` the same way.
#[cfg(test)]
pub async fn legacy_approval(app: &std::sync::Arc<App>, order: &Order) -> crate::db::Approval {
    use crate::approvals::{Risk, RiskReason};
    let kind = format!("order:{}", order.id);
    let risk = Risk::Ask {
        reason: RiskReason::Money,
        kind: kind.clone(),
        text: format!(
            "Bestellen bei {}: {} für {}",
            domain_of(&order.shop_origin),
            items_text(&order.items),
            money(order.total_cents, &order.currency)
        ),
        detail: None,
    };
    app.approval_with_expiry(
        &order.bot_id,
        &risk,
        Duration::from_millis(1),
        json!({ "orderId": order.id }),
        Some(ttl()),
    )
    .await;
    let approval = app.db.approval_by_kind(&kind).expect("approval saved");
    app.db
        .order_link(&order.id, Some(approval.id), None)
        .unwrap();
    approval
}

/// An address entry as one line for the pay card: "Name, Street, Zip City" ('' when it is gone).
pub fn address_text(app: &App, id: &str) -> String {
    app.db
        .vault_entry(id)
        .and_then(|entry| app.vault.values(&entry).ok())
        .map(|v| {
            let t = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
            [
                t("name"),
                t("street"),
                format!("{} {}", t("zip"), t("city")).trim().to_string(),
            ]
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
        })
        .unwrap_or_default()
}

/// The server-built pay card (ADR 31): every fact from the order record, no card value.
pub fn pay_card(app: &App, order: &Order) -> Value {
    let domain = domain_of(&order.shop_origin);
    let address = order
        .address_entry
        .as_deref()
        .map(|id| address_text(app, id))
        .unwrap_or_default();
    // Every saved card, the default (last used) first; the pay card offers the first and lists the rest.
    let default_card = app.db.meta(crate::vault::DEFAULT_CARD);
    let mut cards: Vec<Value> = app
        .db
        .vault_entries()
        .into_iter()
        .filter(|e| e.kind == "payment_card")
        .filter_map(|e| {
            let facts = app.vault.public_facts(&app.db, &e.id)?;
            Some(json!({ "entryId": e.id, "label": e.name, "last4": facts["last4"], "holder": facts["holder"], "brand": facts["brand"], "hasCvc": facts["hasCvc"] }))
        })
        .collect();
    if let Some(at) = cards
        .iter()
        .position(|c| c["entryId"].as_str() == default_card.as_deref())
    {
        let first = cards.remove(at);
        cards.insert(0, first);
    }
    let saved = cards.first().cloned();
    // Every saved address, the order's own first: picking another one asks the Orbi to check out again.
    let mut addresses: Vec<Value> = app
        .db
        .vault_entries()
        .into_iter()
        .filter(|e| e.kind == "address")
        .map(|e| json!({ "entryId": e.id, "label": e.name, "text": address_text(app, &e.id) }))
        .collect();
    if let Some(at) = addresses
        .iter()
        .position(|a| a["entryId"].as_str() == order.address_entry.as_deref())
    {
        let first = addresses.remove(at);
        addresses.insert(0, first);
    }
    let mut card = json!({
        "kind": "payCard",
        "orderId": order.id,
        "shop": order.shop_name.chars().take(80).collect::<String>(),
        "domain": domain,
        "items": items_text(&order.items),
        "totalCents": order.total_cents,
        "currency": order.currency,
        "total": money(order.total_cents, &order.currency),
        "address": address,
        "expiresAt": order.expires_at,
        "status": "pending",
        "newShop": !app.db.has_order_at(&order.bot_id, &order.shop_origin, &order.id),
    });
    if app.on_mac() {
        // The user pays there: the way to the shop, and nothing about a card.
        // Without it the app opens the shop's start page.
        if order.checkout_url.starts_with("https://") {
            card["url"] = json!(order.checkout_url);
        }
    } else if let Some(saved) = saved {
        card["savedCard"] = saved;
        card["savedCards"] = json!(cards);
    }
    if order.address_entry.is_some() {
        card["addressEntry"] = json!(order.address_entry);
        card["addresses"] = json!(addresses);
    }
    if let Some(gift) = &order.gift {
        card["gift"] = gift.clone();
    }
    if let Some(by) = &order.deliver_by {
        card["deliverBy"] = json!(by);
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Value {
        json!({
            "checkoutUrl": "https://shop.example/checkout",
            "items": [{"name": "Kaffeebohnen 1 kg", "qty": 2}],
            "totalCents": 2580, "idemKey": "k1"
        })
    }

    #[test]
    fn a_request_is_checked_and_cleaned() {
        let req = parse(&body()).unwrap();
        assert_eq!(req.origin, "https://shop.example");
        assert_eq!(req.currency, "EUR");
        assert_eq!(req.total_cents, 2580);
        let mut bad = body();
        bad["checkoutUrl"] = json!("http://shop.example/checkout");
        assert_eq!(parse(&bad).err().unwrap().code, "shop_origin_mismatch");
        let mut bad = body();
        bad["origin"] = json!("https://other.example");
        assert_eq!(parse(&bad).err().unwrap().code, "shop_origin_mismatch");
        let mut bad = body();
        bad["totalCents"] = json!(0);
        assert_eq!(parse(&bad).err().unwrap().code, "order_invalid");
        let mut bad = body();
        bad["paymentKind"] = json!("card");
        assert_eq!(parse(&bad).err().unwrap().code, "order_invalid");
    }

    #[test]
    fn a_misplaced_field_is_refused_so_no_check_is_skipped() {
        for key in ["deliverBy", "address", "shopName", "expectedDeliveryy"] {
            let mut bad = body();
            bad[key] = json!("2026-12-20");
            let error = parse(&bad).err().unwrap();
            assert_eq!(error.code, "order_invalid", "{key}");
            assert!(error.error.contains(key), "{}", error.error);
        }
        let mut good = body();
        good["shop"] = json!("Kaffee");
        good["addressEntry"] = json!("Zuhause");
        assert!(parse(&good).is_ok());
        // The row of the cart an article comes from, as `cart list` writes it.
        good["items"][0]["cartId"] = json!("7");
        assert_eq!(parse(&good).unwrap().items[0]["cartId"], 7);
    }

    #[test]
    fn gift_late_is_refused_and_a_gift_in_time_is_taken() {
        let mut late = body();
        late["gift"] =
            json!({"recipient": "Oma", "message": "Alles Gute", "deliverBy": "2026-12-20"});
        late["expectedDelivery"] = json!("2026-12-27");
        let error = parse(&late).err().unwrap();
        assert_eq!(
            (error.code, error.status),
            ("gift_late", StatusCode::CONFLICT)
        );
        let mut in_time = late.clone();
        in_time["expectedDelivery"] = json!("2026-12-19");
        let req = parse(&in_time).unwrap();
        assert_eq!(req.gift.unwrap()["recipient"], "Oma");
        assert_eq!(req.deliver_by.as_deref(), Some("2026-12-20"));
        let mut unknown = late.clone();
        unknown.as_object_mut().unwrap().remove("expectedDelivery");
        assert_eq!(parse(&unknown).err().unwrap().code, "order_invalid");
    }

    #[test]
    fn the_block_says_what_the_user_needs_in_each_state() {
        let new = super::super::store::tests::new_order("b", "k");
        let db = crate::db::Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let mut new = new;
        new.bot_id = bot.id.clone();
        let (mut order, _) = db.order_insert(&new).unwrap();
        for (status, text) in [
            ("awaiting_approval", "Wartet aufs Bezahlen"),
            ("paying", "Bezahlen am Bildschirm"),
            ("paid", "Bestellt, wird verpackt"),
            ("out_for_delivery", "Unterwegs"),
            ("delivered", "Zugestellt"),
            ("failed", "Problem"),
            ("cancelled", "Nicht bestellt"),
            ("expired", "Nicht bestellt"),
            ("unknown", "Unklar"),
            ("declined", "Nicht bezahlt"),
        ] {
            order.status = status.into();
            let block = block_of(&order);
            assert_eq!(block["status"], text, "{status}");
            // The app translates by this name (core/blocks-shop.js ORDER_STATE).
            assert_eq!(block["state"], status, "{status}");
            assert!(
                cards::validate(Producer::Server, &block).is_ok(),
                "{status}: {block}"
            );
        }
        order.status = "delivered".into();
        assert_eq!(block_of(&order)["progress"], 1.0);
    }
}
