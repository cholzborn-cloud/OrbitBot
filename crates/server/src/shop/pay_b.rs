//! The pay card (ADR 31): a purchase of the user shows one server-built `payCard`; submitting it
//! with card details (or a saved card) approves exactly this order and amount. The server then
//! fills the checkout itself with the same guarded two-batch run as the pay container (`pay_c`):
//! the total is read first and must match, then the one compare-and-set `approved → paying`
//! (attempt 0 → 1), then one fill and one click. Card values live in memory only: never in the
//! database, a log, a step, the chat, the Orbi's context or a process argument. When the server
//! cannot fill the shop (no recipe, no browser, the checkout does not open), the order falls back
//! to path A: the user pays on the live screen.

use super::order::refreshed;
use super::pay_c::{self, CardValues, Outcome, Submitted};
use super::recipes;
use super::store::{CHECKOUT_TAKEN, Move, NEW_ADDRESS, Order};
use super::watch::parse_price;
use super::{domain_of, money};
use crate::db::Report;
use crate::error::ApiError;
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

fn conflict(code: &'static str, text: &str) -> ApiError {
    ApiError::coded(StatusCode::CONFLICT, code, text.to_string())
}

fn invalid(text: &str) -> ApiError {
    ApiError::bad("pay_invalid", text.to_string())
}

/// The address of the pay card is not one to deliver to: said apart from the card's own mistakes.
fn bad_address(text: &str) -> ApiError {
    ApiError::bad("pay_address_invalid", text.to_string())
}

/// The Luhn check of a card number (digits only).
pub fn luhn(digits: &str) -> bool {
    if !(12..=19).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 1 {
                let d = d * 2;
                if d > 9 { d - 9 } else { d }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// `MM/JJ` (or `MM/JJJJ`) with a real month, as (year, month). `JJ` is 20JJ.
pub(super) fn expiry_of(text: &str) -> Option<(i32, u32)> {
    let (m, y) = text.trim().split_once('/')?;
    let (m, y) = (m.trim(), y.trim());
    if m.len() != 2 || !matches!(y.len(), 2 | 4) || !y.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let month = m.parse::<u32>().ok().filter(|m| (1..=12).contains(m))?;
    let year = y.parse::<i32>().ok()?;
    Some((if y.len() == 2 { 2000 + year } else { year }, month))
}

/// A well-formed expiry that has not run out: a card is valid through the end of its month.
pub(super) fn expiry_ok(text: &str, today: (i32, u32)) -> bool {
    expiry_of(text).is_some_and(|until| until >= today)
}

/// Whether a stored card has run out. A stored expiry the server cannot read is not judged here:
/// the shop decides on it, as before.
pub(super) fn run_out(expiry: &str, today: (i32, u32)) -> bool {
    expiry_of(expiry).is_some() && !expiry_ok(expiry, today)
}

/// This month in Berlin, for the expiry check: like the monthly limit (`berlin_month_bounds`),
/// so a card valid through November still pays on the evening of 30 November.
pub(super) fn this_month() -> (i32, u32) {
    super::grant::berlin_year_month(crate::db::now())
}

const EXPIRED: &str = "Die Karte ist abgelaufen. Nimm eine gültige Karte.";

fn cvc_ok(text: &str) -> bool {
    let t = text.trim();
    (3..=4).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())
}

/// What the vault keeps after a submitted pay card.
enum Keep {
    /// A new card the user did not keep.
    Nothing,
    /// The saved card the user paid with: it becomes the default. With a code typed for it, the entry
    /// keeps that one.
    Saved(String, Option<String>),
    /// The reusable fields of a new card, the security code included.
    New(Value),
}

/// The card of the request, checked. Errors never repeat a value.
fn card_of(app: &App, v: &Value) -> Result<(CardValues, Keep), ApiError> {
    let text = |key: &str| {
        v["card"][key]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let cvc = text("cvc");
    if !cvc.is_empty() && !cvc_ok(&cvc) {
        return Err(invalid("Die Prüfnummer hat 3 oder 4 Ziffern."));
    }
    if let Some(entry) = v["savedCard"].as_str() {
        let stored =
            CardValues::from_vault(app, entry).map_err(|e| ApiError::bad("pay_card_gone", e))?;
        let card = stored.with_cvc(&cvc);
        // A saved card that has run out would only be declined after the one approval.
        let (_, stored_expiry, _, _) = card.parts();
        if run_out(stored_expiry, this_month()) {
            return Err(ApiError::bad("pay_card_expired", EXPIRED));
        }
        if card.lacks_cvc() {
            return Err(invalid("Die Prüfnummer fehlt."));
        }
        let typed = (!cvc.is_empty()).then(|| cvc.clone());
        return Ok((card, Keep::Saved(entry.to_string(), typed)));
    }
    let number: String = text("number")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if !luhn(&number) {
        return Err(invalid("Die Kartennummer stimmt nicht. Prüf die Ziffern."));
    }
    let expiry = text("expiry");
    if expiry_of(&expiry).is_none() {
        return Err(invalid("Gültig bis braucht die Form MM/JJ."));
    }
    // Checked before the one approval: an expired card would spend it and only then be declined.
    if !expiry_ok(&expiry, this_month()) {
        return Err(ApiError::bad("pay_card_expired", EXPIRED));
    }
    if cvc.is_empty() {
        return Err(invalid("Die Prüfnummer fehlt."));
    }
    let holder = text("holder");
    if holder.is_empty() {
        return Err(invalid("Der Name auf der Karte fehlt."));
    }
    let keep = if v["save"].as_bool().unwrap_or(false) {
        Keep::New(json!({ "number": number, "expiry": expiry, "holder": holder, "cvc": cvc }))
    } else {
        Keep::Nothing
    };
    Ok((CardValues::new(&number, &expiry, &cvc, &holder), keep))
}

/// Refuses to pay `order` while another one of its Orbi is being paid: both would use the same
/// browser, and the second would take the shop's or the bank's page away from the first. Nothing of
/// `order` is used up. Call it with `card_ops` held. Not for a Mac: the user's own browser keeps both
/// pages, and the link on the card has opened the shop before the server is asked.
fn alone(app: &App, order: &Order) -> Result<(), ApiError> {
    // The lesson photographs this browser every few seconds: a card would be in the pictures.
    if crate::teach::recording_of(&order.bot_id).is_some() {
        return Err(conflict(
            "recording_active",
            "Du zeigst dem Orbi gerade etwas. Tipp erst auf „Erledigt“, dann bezahl.",
        ));
    }
    // An order that was stopped is over at once, but its form is still being emptied.
    if super::pay_own::filling(&order.bot_id) {
        return Err(conflict(
            "payment_busy",
            "Die Kasse einer anderen Bestellung ist noch offen. Versuch es gleich noch einmal.",
        ));
    }
    let busy = app
        .db
        .orders_open(&order.bot_id)?
        .into_iter()
        .find(|o| o.id != order.id && o.status != "awaiting_approval");
    match busy {
        None => Ok(()),
        Some(open) => Err(conflict(
            "payment_busy",
            &format!(
                "Die Bestellung bei {} wird gerade bezahlt. Schließ sie erst ab, dann bezahl diese.",
                open.shop_name
            ),
        )),
    }
}

/// Whether `order` would be paid in the Orbi's own browser (path B). The pay container opens the
/// order's own address in a browser of its own.
fn in_the_orbis_browser(app: &App, order: &Order) -> bool {
    let by_recipe = recipes::for_origin(&order.shop_origin)
        .is_some_and(|recipe| recipe.accepts(&order.checkout_url));
    !by_recipe && super::pay_own::possible(app)
}

/// Whether the Orbi still has to build the checkout of another purchase at this shop again, or is at
/// it right now. The turn that made `order` itself may still be ending: that one is no other purchase.
fn building_another(app: &App, order: &Order) -> bool {
    in_the_orbis_browser(app, order)
        && app
            .db
            .orders_rebuilding(&order.bot_id, &order.shop_origin)
            .report("look for a checkout that is built again")
            .is_none_or(|others| {
                others.iter().any(|other| {
                    !super::order::same_wish(
                        (&other.items, &other.gift),
                        (&order.items, &order.gift),
                    )
                })
            })
}

/// Whether the Orbi's browser holds the checkout of another purchase by now. There is one browser and
/// one cart per shop, so a newer order of the same shop took this one's place, however that order
/// ended, and so does an older one the Orbi is building again. Its page may show the same amount: shop
/// and total alone do not tell the two apart, and the address or the articles would be the other
/// one's. Call it with `card_ops` held.
fn checkout_moved(app: &App, order: &Order) -> bool {
    in_the_orbis_browser(app, order)
        // An error is not "no": money hangs on it.
        && app
            .db
            .order_overtaken(order)
            .report("look for a newer checkout")
            .unwrap_or(true)
}

/// The order was closed because its checkout is gone (`checkout_moved`): the user reads why, and the
/// Orbi builds the same purchase again, with a new pay card.
fn build_again(app: &Arc<App>, order: &Order) {
    close_pay_card(app, order, "replaced");
    refreshed(app, &order.id);
    pay_c::line(
        app,
        &order.bot_id,
        "alert",
        "Nicht bezahlt",
        "In der Kasse liegt inzwischen ein anderer Einkauf. Der Orbi stellt diesen neu zusammen, dann kommt eine neue Bezahlkarte.",
    );
    // In the words of `botctl order create`, so nothing of it gets lost.
    let items: Vec<Value> = order
        .items
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let mut entry = json!({ "name": item["name"], "qty": item["qty"] });
            for key in ["variant", "cartId"] {
                if !item[key].is_null() {
                    entry[key] = item[key].clone();
                }
            }
            entry
        })
        .collect();
    let mut wish = json!({ "items": items });
    if let Some(entry) = order
        .address_entry
        .as_deref()
        .and_then(|id| app.db.vault_entry(id))
    {
        wish["addressEntry"] = json!(entry.name);
    }
    if let Some(gift) = &order.gift {
        wish["gift"] = gift.clone();
    }
    super::pay_a::wake(
        app,
        &order.bot_id,
        &format!(
            "Der Nutzer wollte die Bestellung {} bei {} bezahlen, in der Kasse liegt aber inzwischen ein anderer Einkauf. Bezahlt ist nichts, die Bestellung ist geschlossen. Stell die Kasse von {} neu zusammen, genau für diesen Einkauf und ohne andere Artikel: {wish}. Prüf Artikel, Menge, Lieferadresse und Geschenk in der Kasse und bestell dann mit einem neuen idemKey; der Nutzer bekommt eine neue Bezahlkarte.",
            order.id, order.shop_name, order.shop_name
        ),
    );
}

/// `POST /api/orders/{id}/pay`: the user submitted the pay card. Only the app calls it (`app_bridge`: never).
/// Straight on a Mac the user pays in their own browser: `{totalCents, self: true}`, never a card.
pub async fn pay(app: &Arc<App>, id: &str, v: &Value) -> Result<Value, ApiError> {
    if app.on_mac() && (v["self"] != true || !v["card"].is_null() || !v["savedCard"].is_null()) {
        return Err(app.missing(crate::on_mac::Missing::CardData));
    }
    let order = app
        .db
        .order(id)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht."))?;
    if order.approval_id.is_some() {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wird über ihre Freigabekarte bezahlt.",
        ));
    }
    if order.status != "awaiting_approval" {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wurde schon bezahlt oder geschlossen.",
        ));
    }
    if order.expires_at.is_some_and(|at| at <= crate::db::now()) {
        expire(app, &order);
        return Err(conflict(
            "order_expired",
            "Die Bezahlkarte ist abgelaufen. Frag den Orbi neu.",
        ));
    }
    if v["totalCents"].as_i64() != Some(order.total_cents) {
        return Err(conflict(
            "price_mismatch",
            "Der Betrag passt nicht zur Bestellung.",
        ));
    }
    if app.on_mac() {
        return pay_self(app, &order);
    }
    let (card, keep) = card_of(app, v)?;
    let last4 = card.last4();
    // The one approval: awaiting_approval → approved, once. A second submit finds `approved`.
    let (moved, gone) = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        alone(app, &order)?;
        if building_another(app, &order) {
            return Err(conflict(
                "payment_busy",
                "Der Orbi stellt gerade die Kasse für einen anderen Einkauf in diesem Shop zusammen. Versuch es gleich noch einmal.",
            ));
        }
        let gone = checkout_moved(app, &order);
        let step = if gone {
            Move {
                from: &["awaiting_approval"],
                to: "cancelled",
                actor: "server",
                detail: CHECKOUT_TAKEN.into(),
                finished: true,
                ..Default::default()
            }
        } else {
            Move {
                from: &["awaiting_approval"],
                to: "approved",
                actor: "user",
                detail: "pay card".into(),
                ..Default::default()
            }
        };
        (app.db.order_move(id, &step)?, gone)
    };
    if !moved {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wird schon bezahlt.",
        ));
    }
    if gone {
        build_again(app, &order);
        return Err(conflict(
            "order_state",
            "In der Kasse liegt inzwischen ein anderer Einkauf. Bezahlt ist nichts; der Orbi stellt diesen neu zusammen, dann kommt eine neue Bezahlkarte.",
        ));
    }
    // Kept only once the payment did not fail: a declined card (or a mistyped CVC) is never saved.
    pending_keep().insert(id.to_string(), (keep, last4.clone()));
    set_pay_card(app, &order, "paying", Some(&last4));
    refreshed(app, id);
    let (app2, id2) = (app.clone(), id.to_string());
    let sending = app.sending(); // the shutdown waits for the payment
    tokio::task::spawn_blocking(move || {
        let _sending = sending;
        let _ended = Ended(&app2, &id2);
        run(&app2, &id2, card);
    });
    Ok(json!({ "status": "paying", "last4": last4 }))
}

/// The end of a server payment, also of one that broke off: an order still `approved` was never sent.
struct Ended<'a>(&'a Arc<App>, &'a str);

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        if let Some(order) = self.0.db.order(self.1) {
            super::pay_a::never_sent(self.0, &order, "the payment broke off before the click");
        }
    }
}

/// The user opened the shop to pay there. From now on only their "Erledigt" or "Gerade nicht" says
/// what happened: the server sees neither the shop nor the bank.
fn pay_self(app: &Arc<App>, order: &Order) -> Result<Value, ApiError> {
    let approved = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        app.db.order_move(
            &order.id,
            &Move {
                from: &["awaiting_approval"],
                to: "approved",
                actor: "user",
                detail: "pays in their own browser".into(),
                ..Default::default()
            },
        )?
    };
    if !approved {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wird schon bezahlt.",
        ));
    }
    set_pay_card(app, order, "paying", None);
    super::pay_a::hand_off(app, order);
    Ok(json!({ "status": "paying" }))
}

/// What a submitted pay card will keep, by order id, until the payment ends. Memory only, like the card itself.
fn pending_keep()
-> std::sync::MutexGuard<'static, std::collections::HashMap<String, (Keep, String)>> {
    static PENDING: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (Keep, String)>>,
    > = std::sync::OnceLock::new();
    PENDING
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The payment of `order_id` ended as `to`: keeps the card unless the shop declined it or nothing
/// was bought. Only the first end counts, a second call finds nothing.
pub(super) fn finish_keep(app: &App, order_id: &str, to: &str) {
    let Some((keep, last4)) = pending_keep().remove(order_id) else {
        return;
    };
    if !matches!(
        to,
        "declined"
            | "failed"
            | "price_changed"
            | "cancelled"
            | "expired"
            | "readdress"
            | "replaced"
    ) {
        keep_card(app, keep, &last4);
    }
}

/// Saves the reusable fields and makes the selected card the default.
fn keep_card(app: &App, keep: Keep, last4: &str) {
    let saved = match keep {
        Keep::Nothing => None,
        Keep::Saved(entry, typed) => {
            if let (Some(cvc), Some(card)) = (typed, app.db.vault_entry(&entry)) {
                app.vault
                    .save(
                        &app.db,
                        Some(&entry),
                        &card.name,
                        "payment_card",
                        &json!({ "cvc": cvc }),
                    )
                    .map_err(|_| warn!("shop", "The security code could not be saved"))
                    .ok();
            }
            Some(entry)
        }
        Keep::New(values) => {
            // The same card number typed again updates its entry (a new expiry or holder); another card
            // with the same last four digits gets its own entry.
            let digits = |v: &Value| -> String {
                v["number"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect()
            };
            let wanted = digits(&values);
            let existing = app
                .db
                .vault_entries()
                .into_iter()
                .filter(|e| e.kind == "payment_card")
                .find(|e| app.vault.values(e).is_ok_and(|v| digits(&v) == wanted));
            let name = match &existing {
                Some(e) => e.name.clone(),
                None => (1..100)
                    .map(|n| {
                        if n == 1 {
                            format!("Karte •••• {last4}")
                        } else {
                            format!("Karte •••• {last4} ({n})")
                        }
                    })
                    .find(|name| app.db.vault_entry_by_name(name).is_none())
                    .unwrap_or_else(|| format!("Karte •••• {last4} {}", crate::short_id())),
            };
            let existing = existing.map(|e| e.id);
            app.vault
                .save(&app.db, existing.as_deref(), &name, "payment_card", &values)
                .map_err(|_| warn!("shop", "The pay card could not be saved"))
                .ok()
                .map(|e| e.id)
        }
    };
    if let Some(id) = saved {
        let _ = app.db.set_meta(crate::vault::DEFAULT_CARD, &id);
    }
}

/// `POST /api/orders/{id}/address`: the user picked another saved address (`addressEntry`) or typed
/// a new one (`address: {name, street, zip, city, country?}`) in the pay card. The Orbi already typed
/// the old address into the shop, so this order cannot just switch: it is cancelled, the address is
/// saved, and the Orbi checks out again with it. It is for this purchase alone; only `makeDefault:
/// true` (the user's own switch) makes it the default address.
pub fn change_address(app: &Arc<App>, id: &str, v: &Value) -> Result<Value, ApiError> {
    let order = app
        .db
        .order(id)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht."))?;
    if order.status != "awaiting_approval" {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wurde schon bezahlt oder geschlossen.",
        ));
    }
    let typed = |key: &str| {
        v["address"][key]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(200)
            .collect::<String>()
    };
    let wanted = match v["addressEntry"].as_str() {
        Some(entry) => Some(
            app.db
                .vault_entry(entry)
                .filter(|e| e.kind == "address")
                .ok_or_else(|| {
                    ApiError::bad("pay_address_gone", "Diese Adresse gibt es nicht mehr.")
                })?,
        ),
        None if v["address"].is_object() => {
            if ["name", "street", "zip", "city"]
                .iter()
                .any(|k| typed(k).is_empty())
            {
                return Err(bad_address(
                    "Name, Straße, Postleitzahl und Ort fehlen noch.",
                ));
            }
            None
        }
        None => return Err(bad_address("Wähl eine Adresse oder gib eine neue ein.")),
    };
    if wanted.as_ref().map(|e| e.id.as_str()) == order.address_entry.as_deref() {
        return Ok(json!({ "status": order.status, "unchanged": true }));
    }
    if !close_for_address(app, &order)? {
        return Err(conflict(
            "order_state",
            "Diese Bestellung wird schon bezahlt.",
        ));
    }
    let shop = &order.shop_name;
    let entry = match wanted {
        Some(entry) => entry,
        None => {
            // A free name for the new entry: "Lieferadresse", then "Lieferadresse 2" …
            let name = (1..100)
                .map(|n| {
                    if n == 1 {
                        "Lieferadresse".to_string()
                    } else {
                        format!("Lieferadresse {n}")
                    }
                })
                .find(|name| app.db.vault_entry_by_name(name).is_none())
                .unwrap_or_else(|| format!("Lieferadresse {}", crate::short_id()));
            let country = Some(typed("country"))
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "DE".into());
            let values = json!({
                "name": typed("name"), "street": typed("street"), "zip": typed("zip"),
                "city": typed("city"), "country": country,
            });
            match app.vault.save(&app.db, None, &name, "address", &values) {
                Ok(entry) => {
                    app.address_from_purchase(&entry.id, order.gift.is_some());
                    entry
                }
                Err(e) => {
                    // The order is closed already: the Orbi tells the user instead of leaving them waiting.
                    super::pay_a::wake(
                        app,
                        &order.bot_id,
                        &format!(
                            "Die Bestellung bei {shop} ist abgebrochen, die neue Adresse ließ sich aber nicht speichern. Frag den Nutzer, wohin geliefert werden soll."
                        ),
                    );
                    return Err(ApiError::bad("order_invalid", e));
                }
            }
        }
    };
    if v["makeDefault"] == true {
        app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &entry.id)?;
    }
    order_again(app, &order, &entry);
    Ok(json!({ "status": "cancelled" }))
}

/// The address `entry` was changed in the vault: an open pay card still shows the old one, and the
/// Orbi typed the old one into the shop. The card closes and the Orbi checks out again.
pub fn address_edited(app: &Arc<App>, entry: &crate::db::VaultEntry) {
    for order in app.db.orders_in(&["awaiting_approval"]) {
        if order.address_entry.as_deref() == Some(entry.id.as_str())
            && order.approval_id.is_none()
            && close_for_address(app, &order).report("close a pay card") == Some(true)
        {
            order_again(app, &order, entry);
        }
    }
}

/// Cancels an open order because its address changed. Only from `awaiting_approval`, under the same
/// lock as the pay card's approval: a "bezahlen" that got there first wins, and this is `false`.
fn close_for_address(app: &App, order: &Order) -> crate::db::DbResult<bool> {
    let cancelled = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        app.db.order_move(
            &order.id,
            &Move {
                from: &["awaiting_approval"],
                to: "cancelled",
                actor: "user",
                detail: NEW_ADDRESS.into(),
                finished: true,
                ..Default::default()
            },
        )?
    };
    if cancelled {
        // The card says what happens next instead of a bare "Abgebrochen".
        close_pay_card(app, order, "readdress");
        refreshed(app, &order.id);
    }
    Ok(cancelled)
}

/// The closed card names the address the purchase goes to now, and the Orbi checks out with it.
fn order_again(app: &Arc<App>, order: &Order, entry: &crate::db::VaultEntry) {
    let shop = &order.shop_name;
    let text = super::order::address_text(app, &entry.id);
    for mut message in app.db.order_cards(order, "payCard") {
        let Some(card) = message.card.as_mut() else {
            continue;
        };
        card["address"] = json!(text);
        card["addressEntry"] = json!(entry.id);
        app.db
            .set_card(message.id, card)
            .report("update a pay card");
        app.push_message(&message);
    }
    super::pay_a::wake(
        app,
        &order.bot_id,
        &format!(
            "Der Nutzer will an die Adresse „{}“ liefern lassen; die Bestellung {} bei {shop} mit der alten Adresse ist abgebrochen. Trag diese Adresse in der Kasse von {shop} ein und bestell noch einmal mit einem neuen idemKey und addressEntry „{}“.",
            entry.name, order.id, entry.name
        ),
    );
}

/// The pay card of an order gets a new state (no card value, at most the last four digits).
pub fn set_pay_card(app: &App, order: &Order, status: &str, last4: Option<&str>) {
    for mut message in app.db.order_cards(order, "payCard") {
        let Some(card) = message.card.as_mut() else {
            continue;
        };
        card["status"] = json!(status);
        if let Some(last4) = last4 {
            card["last4"] = json!(last4);
        }
        app.db
            .set_card(message.id, card)
            .report("update a pay card");
        app.push_message(&message);
    }
}

/// A pay card that is still open stops asking (`cancelled`, `expired`, …). Every end of a payment
/// comes through here, also one that the Orbi reports or the clock decides, so the typed card is
/// kept or forgotten here.
pub fn close_pay_card(app: &App, order: &Order, status: &str) {
    finish_keep(app, &order.id, status);
    set_pay_card(app, order, status, None);
}

fn expire(app: &Arc<App>, order: &Order) {
    let moved = app.db.order_move(
        &order.id,
        &Move {
            from: &["awaiting_approval"],
            to: "expired",
            actor: "server",
            detail: "pay card expired".into(),
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("expire a pay card") == Some(true) {
        close_pay_card(app, order, "expired");
        refreshed(app, &order.id);
        pay_c::tell(
            app,
            &order.bot_id,
            &format!(
                "Die Bezahlkarte der Bestellung {} ist abgelaufen. Bestell nichts; frag den Nutzer neu.",
                order.id
            ),
        );
    }
}

/// The shop tick: open pay cards past their time expire.
pub fn expire_cards(app: &Arc<App>) {
    let now = crate::db::now();
    for order in app.db.orders_in(&["awaiting_approval"]) {
        if order.approval_id.is_none() && order.expires_at.is_some_and(|at| at <= now) {
            expire(app, &order);
        }
    }
}

/// Path A: the server cannot fill this checkout, so the user pays on the live screen.
pub(super) fn on_screen(app: &Arc<App>, order: &Order, why: &str) {
    // Stopped or cancelled meanwhile: there is nothing left to pay.
    if !super::pay_a::start_on_screen(app, order) {
        return;
    }
    // The user pays on the screen with the card they typed: it is kept (a decline there is theirs to see).
    close_pay_card(app, order, "screen");
    pay_c::line(
        app,
        &order.bot_id,
        "alert",
        "Bitte selbst bezahlen",
        &format!("{why} Bezahl bitte selbst auf dem Bildschirm."),
    );
    super::pay_a::show_handoff(app, order, true);
}

/// One payment from the pay card. Runs on a blocking thread; `card` is dropped at the end.
pub fn run(app: &Arc<App>, order_id: &str, card: CardValues) {
    let Some(order) = app.db.order(order_id) else {
        return;
    };
    // Path B: no pay recipe for this shop, but the Orbi's own browser holds its cart and login.
    // The same for a checkout page the recipe does not know.
    let recipe = recipes::for_origin(&order.shop_origin);
    if !recipe
        .as_ref()
        .is_some_and(|r| r.accepts(&order.checkout_url))
        && super::pay_own::possible(app)
    {
        let mut browser = super::pay_own::AgentBrowser::new(app, &order);
        return super::pay_own::run(app, &order, card, &mut browser);
    }
    let (Some(recipe), Some(backend)) = (recipe, pay_c::backend(app)) else {
        return on_screen(
            app,
            &order,
            "Für diesen Shop kann der Server die Karte nicht eintragen.",
        );
    };
    if !recipe.accepts(&order.checkout_url) {
        return on_screen(app, &order, "Die Kasse ist keine bekannte Bezahlseite.");
    }
    let mut session = match backend.start(&order, &recipe) {
        Ok(session) => session,
        Err(why) => {
            warn!("shop", "Pay card {order_id}: {}", app.vault.mask(&why));
            return on_screen(app, &order, "Die Kasse ließ sich nicht öffnen.");
        }
    };
    // 1. The total, before any card data leaves the server.
    match session.read_total().map(|t| parse_price(&t)) {
        Ok(Some(cents)) if cents == order.total_cents => {}
        Ok(Some(cents)) => {
            return pay_c::fall_back(
                app,
                &order,
                Some(cents),
                &format!(
                    "Die Kasse verlangt {} statt {}.",
                    money(cents, &order.currency),
                    money(order.total_cents, &order.currency)
                ),
            );
        }
        _ => return on_screen(app, &order, "Den Betrag der Kasse konnte ich nicht lesen."),
    }
    // 2. The one compare-and-set before the click.
    let go = app
        .db
        .order_move(
            order_id,
            &Move {
                from: &["approved"],
                to: "paying",
                actor: "user",
                detail: "pay card".into(),
                attempt_up: true,
                ..Default::default()
            },
        )
        .report("start a pay card payment")
        == Some(true);
    if !go {
        finish_keep(app, order_id, "failed");
        return;
    }
    refreshed(app, order_id);
    // 3. Fill, click once, read the page. Never repeated.
    let outcome = match session.submit(&card) {
        Submitted::Not(why) => {
            pay_c::settle(app, &order, "failed", &why, None);
            close_pay_card(app, &order, "failed");
            pay_c::tell(
                app,
                &order.bot_id,
                &format!(
                    "Die Bestellung {order_id} wurde nicht abgeschickt ({why}). Sag dem Nutzer, dass nichts bestellt wurde."
                ),
            );
            return;
        }
        Submitted::Unclear(_) => Outcome::Unknown,
        Submitted::Page(page) => pay_c::classify(&recipe, &page),
    };
    drop(card);
    let domain = domain_of(&order.shop_origin);
    match outcome {
        Outcome::Paid(no) => {
            pay_c::settle(app, &order, "paid", "pay card", no.clone());
            close_pay_card(app, &order, "paid");
            let number = no.as_deref().unwrap_or("ohne Nummer");
            pay_c::tell(
                app,
                &order.bot_id,
                &format!(
                    "Die Bestellung {order_id} bei {domain} ist bezahlt, Bestellnummer {number}. Sag es dem Nutzer in einem Satz. Bestell nichts weiter."
                ),
            );
        }
        Outcome::Declined => {
            pay_c::settle(app, &order, "declined", "declined by the shop", None);
            close_pay_card(app, &order, "declined");
            pay_c::line(
                app,
                &order.bot_id,
                "alert",
                "Nicht bezahlt",
                &format!(
                    "{domain} hat die Karte abgelehnt. Nimm eine andere Karte in der neuen Bezahlkarte."
                ),
            );
            // Never retried by itself: a new pay card, the user decides.
            pay_c::successor_card(app, &order, None);
        }
        Outcome::NeedsPerson | Outcome::Unknown => {
            pay_c::settle(app, &order, "unknown", "page not recognised", None);
            close_pay_card(app, &order, "unknown");
            pay_c::line(
                app,
                &order.bot_id,
                "alert",
                "Unklar, ob bezahlt",
                "Die Bank oder der Shop will eine Bestätigung, oder die Seite war unklar. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.",
            );
            pay_c::tell(
                app,
                &order.bot_id,
                &format!(
                    "Bei der Bestellung {order_id} war unklar, ob bezahlt wurde. Sie wird nicht wiederholt. Sag dem Nutzer, er soll Bank oder Bestellmail prüfen."
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_checks_never_need_a_network() {
        assert!(luhn("4242424242424242"));
        assert!(luhn("4000000000000002"));
        assert!(!luhn("4242424242424241"));
        assert!(!luhn("42"));
        let today = (2026, 12);
        assert!(expiry_ok("12/99", today) && expiry_ok("01/2031", today));
        assert!(!expiry_ok("13/99", today) && !expiry_ok("1230", today));
        assert!(cvc_ok("123") && !cvc_ok("12a"));
    }

    #[test]
    fn an_expired_card_is_refused_before_the_one_shot_approval() {
        // Today is December 2026: a card valid through 12/26 still pays, 11/26 and 01/20 do not.
        let today = (2026, 12);
        assert!(expiry_ok("12/26", today) && expiry_ok("12/2026", today));
        assert!(expiry_ok("01/27", today));
        assert!(!expiry_ok("11/26", today) && !expiry_ok("01/20", today));
        assert!(!expiry_ok("11/2026", today) && !expiry_ok("12/2025", today));
    }

    /// The month of the expiry check is the Berlin month, like the monthly limit: shortly after
    /// midnight in Berlin it is already the next month, while UTC is still in the old one.
    #[test]
    fn the_expiry_month_is_the_berlin_month_not_the_utc_one() {
        use super::super::grant::berlin_year_month;
        let at = |y: i32, m: u32, d: u32, h: u32, min: u32| {
            chrono::NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|d| d.and_hms_opt(h, min, 0))
                .unwrap()
                .and_utc()
                .timestamp_millis()
        };
        // 30 Nov 23:30 UTC is 1 Dec 00:30 in Berlin: a card valid through 11/26 has run out.
        let december = berlin_year_month(at(2026, 11, 30, 23, 30));
        assert_eq!(december, (2026, 12));
        assert!(run_out("11/26", december) && !run_out("12/26", december));
        // 22:59 UTC is 23:59 in Berlin: still November, the card still pays.
        let november = berlin_year_month(at(2026, 11, 30, 22, 59));
        assert_eq!(november, (2026, 11));
        assert!(!run_out("11/26", november));
        // Summer time: 31 Jul 22:30 UTC is 1 Aug; New Year's Eve 23:30 UTC is next January.
        assert_eq!(berlin_year_month(at(2026, 7, 31, 22, 30)), (2026, 8));
        assert_eq!(berlin_year_month(at(2026, 12, 31, 23, 30)), (2027, 1));
        // A stored expiry the server cannot read is left to the shop, as before.
        assert!(!run_out("", december) && !run_out("1126", december));
    }

    fn body(key: &str) -> Value {
        json!({
            "checkoutUrl": "https://shop.example/checkout",
            "items": [{"name": "Kaffeebohnen", "qty": 1}],
            "totalCents": 1290, "idemKey": key
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_pay_card_names_the_size_of_the_cart_row() {
        let app = crate::runner::test_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Erika", "street": "Weg 1", "zip": "12345", "city": "Berlin"}),
            )
            .unwrap();
        for (variant, page) in [("Blau, 42", 1), ("Rot, 43", 2)] {
            let v = json!({"url": format!("https://shop.example/p/{page}"), "name": "Laufschuh", "unitCents": 8900, "currency": "USD", "variant": variant});
            super::super::cart::add(&app, &bot, &v).unwrap();
        }
        let row = app.db.cart_items(&bot)[0].id;
        let mut order = body("v1");
        order["items"] = json!([{"name": "Laufschuh", "qty": 1, "cartId": row}]);
        order["totalCents"] = json!(8900);
        order["currency"] = json!("USD");
        super::super::order::create(&app, &bot, &order)
            .await
            .unwrap();
        // The same request once more is the same order.
        let again = super::super::order::create(&app, &bot, &order)
            .await
            .unwrap();
        assert_eq!(again["existing"], true);
        let cards: Vec<Value> = app
            .db
            .messages_page(&bot, None, 80, None)
            .into_iter()
            .filter_map(|m| m.card)
            .collect();
        for key in ["payCard", "block"] {
            let card = cards
                .iter()
                .find(|c| c["kind"] == key && c["type"] != "cart")
                .unwrap();
            assert_eq!(card["items"], "Laufschuh (Blau, 42)", "{key}");
        }
        // The size the Orbi wrote into the name or beside it is said once.
        let open = app.db.orders_in(&["awaiting_approval"]);
        let named = |item: Value| {
            let mut order = open[0].clone();
            order.items = json!([item]);
            super::super::order::block_of(&order)["items"].clone()
        };
        assert_eq!(
            named(json!({"name": "Laufschuh Blau 42", "variant": "Blau, 42"})),
            "Laufschuh Blau 42"
        );
        assert_eq!(
            named(json!({"name": "Laufschuh", "qty": 2, "variant": "42"})),
            "2× Laufschuh (42)"
        );
        // What the shop offers no choice for stays a wish, and is said once as well.
        assert_eq!(
            named(json!({"name": "Laufschuh", "variant": "Blau · Wunsch: 42"})),
            "Laufschuh (Blau · Wunsch: 42)"
        );
        assert_eq!(
            named(json!({"name": "Laufschuh Blau 42", "variant": "Blau · Wunsch: 42"})),
            "Laufschuh Blau 42"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_cart_in_dollars_makes_no_pay_card_in_euros() {
        let app = crate::runner::test_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let v = json!({"url": "https://shop.example/p/1", "name": "Laufschuh", "unitCents": 8900, "currency": "USD"});
        super::super::cart::add(&app, &bot, &v).unwrap();
        let mut order = body("v2");
        order["items"] =
            json!([{"name": "Laufschuh", "qty": 1, "cartId": app.db.cart_items(&bot)[0].id}]);
        // 89 $ are not 89 €.
        let error = super::super::order::create(&app, &bot, &order)
            .await
            .unwrap_err();
        assert_eq!(error.code, "order_invalid");
        assert!(error.error.contains("USD"), "{}", error.error);
    }

    fn events(app: &App, bot: &str) -> usize {
        app.db
            .messages_page(bot, None, 80, None)
            .iter()
            .filter(|m| m.role == "event")
            .count()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn asking_again_for_one_purchase_leaves_one_open_address_form() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let mut forms = Vec::new();
        for key in ["k1", "k2", "k1"] {
            let reply = super::super::order::create(&app, &bot, &body(key))
                .await
                .unwrap();
            assert_eq!(reply["status"], "address_missing");
            forms.push(reply["messageId"].as_i64().unwrap());
        }
        let status = |id: i64| app.db.message(id).unwrap().card.unwrap()["status"].clone();
        // The other purchase keeps its own form: only that one wakes the Orbi for it.
        assert_eq!(
            [status(forms[0]), status(forms[1]), status(forms[2])],
            ["replaced", "pending", "pending"]
        );
        // The first one was open in a dialog: what the user typed counts all the same, once.
        let address = json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"});
        app.fill_secure_form(forms[0], &address).unwrap();
        assert_eq!(status(forms[2]), "saved");
        assert_eq!(events(&app, &bot), 1);
        assert_eq!(
            app.fill_secure_form(forms[0], &address).unwrap_err().code,
            "form_already_filled"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_purchase_form_wakes_the_orbi_once_and_becomes_the_default_address() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let reply = super::super::order::create(&app, &bot, &body("k1"))
            .await
            .unwrap();
        assert_eq!(reply["status"], "address_missing");
        // The sentence for the pay card is not shown with the form, and a closing text after a card
        // is not either: without this the user gets a form and not a word.
        assert!(reply["message"].as_str().unwrap().contains("`botctl say`"));
        let form = reply["messageId"].as_i64().unwrap();
        let address = json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"});
        app.fill_secure_form(form, &address).unwrap();
        assert_eq!(events(&app, &bot), 1, "one wake-up after saving");
        assert_eq!(
            app.fill_secure_form(form, &address).unwrap_err().code,
            "form_already_filled"
        );
        assert_eq!(events(&app, &bot), 1);
        // A form that is not from a purchase (settings, a login) wakes nobody.
        let other = app.secret_form(&bot, "Büro", "address").unwrap();
        app.fill_secure_form(other["messageId"].as_i64().unwrap(), &address)
            .unwrap();
        assert_eq!(events(&app, &bot), 1);
        // Two addresses, and still no question: the default from the purchase is taken.
        let again = super::super::order::create(&app, &bot, &body("k1"))
            .await
            .unwrap();
        assert_eq!(again["status"], "pending", "{again}");
        let order = app.db.order(again["orderId"].as_str().unwrap()).unwrap();
        let default = app.db.meta(crate::vault::DEFAULT_ADDRESS);
        assert_eq!(order.address_entry, default);
        assert!(
            app.db
                .approval_by_kind(&format!("order:{}", order.id))
                .is_none()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_sentence_stands_above_the_cards_and_the_turn_counts_as_answered() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let turn = app
            .db
            .add_message(&bot, "user", "Kauf Kaffee", None, false, None)
            .unwrap()
            .id;
        app.test_set_run(&bot, "user", turn);
        let mut wish = body("t1");
        wish["text"] = json!("  Der Kaffee kostet 12,90 €.  ");
        ordered(&app, &bot, &wish).await;
        let sent = app.db.bubbles_after(&bot, turn);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].text, "Der Kaffee kostet 12,90 €.");
        assert_eq!(sent[0].card.as_ref().unwrap()["type"], "order");
        assert_eq!(sent[1].text, "");
        assert_eq!(sent[1].card.as_ref().unwrap()["kind"], "payCard");
        assert_eq!(app.test_run_card(&bot), (true, true));
        // The same purchase again, with another sentence: no second pair of cards.
        wish["text"] = json!("Nochmal.");
        ordered(&app, &bot, &wish).await;
        assert_eq!(app.db.bubbles_after(&bot, turn).len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_pay_card_approves_once_and_keeps_no_card_value() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"}),
            )
            .unwrap();
        let reply = super::super::order::create(&app, &bot, &body("p1"))
            .await
            .unwrap();
        let id = reply["orderId"].as_str().unwrap().to_string();
        let card = |number: &str| json!({"totalCents": 1290, "card": {"number": number, "expiry": "12/99", "cvc": "123", "holder": "Anna"}});
        let bad = pay(&app, &id, &card("4242424242424241")).await.unwrap_err();
        assert_eq!(bad.code, "pay_invalid");
        assert!(!bad.error.contains("4242"), "{}", bad.error);
        let mut other = card("4242424242424242");
        other["totalCents"] = json!(1);
        assert_eq!(
            pay(&app, &id, &other).await.unwrap_err().code,
            "price_mismatch"
        );
        assert_eq!(app.db.order(&id).unwrap().status, "awaiting_approval");
        let ok = pay(&app, &id, &card("4242424242424242")).await.unwrap();
        assert_eq!(ok, json!({"status": "paying", "last4": "4242"}));
        let twice = pay(&app, &id, &card("4242424242424242")).await.unwrap_err();
        assert_eq!(twice.code, "order_state");
        // No recipe for this shop: it falls back to the live screen (path A), paying once.
        // The order says "paying" a moment before the card for the live screen is in the chat: wait for the card.
        let messages =
            || serde_json::to_string(&app.db.messages_page(&bot, None, 80, None)).unwrap();
        for _ in 0..600 {
            if messages().contains("handoff") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(app.db.order(&id).unwrap().status, "paying");
        let all = messages();
        assert!(
            !all.contains("4242424242424242") && !all.contains("\"123\""),
            "{all}"
        );
        assert!(all.contains("payCard") && all.contains("handoff"));
    }

    // An expired card is refused before the one approval is spent: the order stays open.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_expired_card_never_spends_the_approval() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let reply = super::super::order::create(&app, &bot, &body("x1"))
            .await
            .unwrap();
        let id = reply["orderId"].as_str().unwrap().to_string();
        let typed = json!({"totalCents": 1290, "card": {"number": "4242424242424242", "expiry": "01/20", "cvc": "123", "holder": "Anna"}});
        let err = pay(&app, &id, &typed).await.unwrap_err();
        assert_eq!(err.code, "pay_card_expired");
        assert!(err.error.contains("abgelaufen"), "{}", err.error);
        assert!(!err.error.contains("01/20"), "{}", err.error);
        assert_eq!(app.db.order(&id).unwrap().status, "awaiting_approval");
        // A saved card that has run out is refused the same way.
        let old = app
            .vault
            .save(
                &app.db,
                None,
                "Alte Karte",
                "payment_card",
                &json!({"number": "4242424242424242", "holder": "Anna", "expiry": "11/2019", "cvc": "123"}),
            )
            .unwrap();
        let saved = json!({"totalCents": 1290, "savedCard": old.id, "card": {"cvc": ""}});
        let err = pay(&app, &id, &saved).await.unwrap_err();
        assert_eq!(err.code, "pay_card_expired");
        assert!(err.error.contains("abgelaufen"), "{}", err.error);
        assert_eq!(app.db.order(&id).unwrap().status, "awaiting_approval");
        // One that was deleted in another window says so, instead of blaming the typed code.
        let gone = json!({"totalCents": 1290, "savedCard": "nope", "card": {"cvc": "123"}});
        let err = pay(&app, &id, &gone).await.unwrap_err();
        assert_eq!(err.code, "pay_card_gone");
        assert_eq!(app.db.order(&id).unwrap().status, "awaiting_approval");
        // The same order still pays with a valid card.
        let good = json!({"totalCents": 1290, "card": {"number": "4242424242424242", "expiry": "12/99", "cvc": "123", "holder": "Anna"}});
        assert_eq!(pay(&app, &id, &good).await.unwrap()["status"], "paying");
    }

    fn with_address(app: &App) -> String {
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"}),
            )
            .unwrap()
            .id
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_kept_card_keeps_its_code_and_pays_with_nothing_typed() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let first = super::super::order::create(&app, &bot, &body("c1"))
            .await
            .unwrap();
        let id = first["orderId"].as_str().unwrap();
        let new = json!({"totalCents": 1290, "save": true, "card": {"number": "5555555555554444", "expiry": "12/99", "cvc": "321", "holder": "Anna"}});
        pay(&app, id, &new).await.unwrap();
        // Kept once the payment ended without a decline (here: the live screen, no recipe).
        let entry = kept(&app, "Karte •••• 4444").await;
        assert_eq!(app.vault.values(&entry).unwrap()["cvc"], "321");
        assert_eq!(
            app.db.meta(crate::vault::DEFAULT_CARD).as_deref(),
            Some(entry.id.as_str())
        );
        super::super::pay_a::handoff_answered(&app, &bot, id, false);
        // An older card without a CVC is listed too, but the default stays first.
        app.vault
            .save(
                &app.db,
                None,
                "Alte Karte",
                "payment_card",
                &json!({"number": "4242424242424242", "holder": "Anna", "expiry": "12/99"}),
            )
            .unwrap();
        let second = super::super::order::create(&app, &bot, &body("c2"))
            .await
            .unwrap();
        let order = app.db.order(second["orderId"].as_str().unwrap()).unwrap();
        let card = super::super::order::pay_card(&app, &order);
        assert_eq!(card["savedCard"]["entryId"], json!(entry.id));
        assert_eq!(card["savedCard"]["hasCvc"], true);
        assert_eq!(card["savedCards"].as_array().unwrap().len(), 2);
        assert_eq!(card["savedCards"][1]["hasCvc"], false);
        // The CVC never appears as a value (a random entry id may contain the digits).
        assert!(!card.to_string().contains("\"321\""), "{card}");
        // The old card without a typed CVC never reaches the shop with an empty one.
        let old = card["savedCards"][1]["entryId"].as_str().unwrap();
        let empty = json!({"totalCents": 1290, "savedCard": old, "card": {"cvc": ""}});
        assert_eq!(
            pay(&app, &order.id, &empty).await.unwrap_err().code,
            "pay_invalid"
        );
        let saved = json!({"totalCents": 1290, "savedCard": entry.id, "card": {"cvc": ""}});
        assert_eq!(pay(&app, &order.id, &saved).await.unwrap()["last4"], "4444");
    }

    fn step(app: &App, id: &str, from: &str, to: &str) {
        let m = Move {
            from: &[from],
            to,
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(id, &m).unwrap(), "{from} -> {to}");
    }

    async fn ordered(app: &Arc<App>, bot: &str, v: &Value) -> String {
        let reply = super::super::order::create(app, bot, v).await.unwrap();
        reply["orderId"].as_str().unwrap().to_string()
    }

    fn typed(total: i64) -> Value {
        json!({"totalCents": total, "card": {"number": "4242424242424242", "expiry": "12/99", "cvc": "123", "holder": "Anna"}})
    }

    /// Two shops, two pay cards, one browser: the second card waits for the first payment.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_pay_card_waits_for_the_first_payment() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let a = ordered(&app, &bot, &body("a1")).await;
        let mut other = body("b1");
        other["items"] = json!([{"name": "Tee", "qty": 1}]);
        let b = ordered(&app, &bot, &other).await;
        let mut from = "awaiting_approval";
        for to in ["approved", "paying", "waiting_3ds"] {
            step(&app, &a, from, to);
            from = to;
            let err = pay(&app, &b, &typed(1290)).await.unwrap_err();
            assert_eq!(err.code, "payment_busy", "{to}");
            assert_eq!(app.db.order(&b).unwrap().status, "awaiting_approval");
        }
        // The payment of another Orbi uses another browser.
        let bot2 = app.db.create_bot("Zwei", None, "none", None, None, true).id;
        let c = ordered(&app, &bot2, &body("c1")).await;
        assert_eq!(
            pay(&app, &c, &typed(1290)).await.unwrap()["status"],
            "paying"
        );
        step(&app, &a, "waiting_3ds", "failed");
        assert_eq!(
            pay(&app, &b, &typed(1290)).await.unwrap()["status"],
            "paying"
        );
    }

    /// A stopped payment still empties the form in the Orbi's browser: the next card waits for that,
    /// although no order is being paid any more. And while the user shows the Orbi something, that
    /// browser is photographed every few seconds.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_card_goes_into_a_browser_that_is_still_in_use() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let order = ordered(&app, &bot, &body("a1")).await;
        let filling = super::super::pay_own::Filling::start(&bot);
        let err = pay(&app, &order, &typed(1290)).await.unwrap_err();
        assert_eq!(err.code, "payment_busy");
        drop(filling);
        let lesson = crate::teach::tests::begin(&app, &bot);
        let err = pay(&app, &order, &typed(1290)).await.unwrap_err();
        assert_eq!(err.code, "recording_active");
        assert_eq!(app.db.order(&order).unwrap().status, "awaiting_approval");
        crate::teach::stopped(&app, &bot);
        assert!(!lesson.exists());
        assert!(pay(&app, &order, &typed(1290)).await.is_ok());
    }

    /// "Mach zwei draus": the Orbi orders again with a new key. Only the new card can be paid.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_changed_order_closes_the_older_pay_card() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let old = ordered(&app, &bot, &body("k1")).await;
        let mut two = body("k2");
        two["items"][0]["qty"] = json!(2);
        two["totalCents"] = json!(2580);
        let new = ordered(&app, &bot, &two).await;
        assert_eq!(app.db.order(&old).unwrap().status, "cancelled");
        assert_eq!(
            pay(&app, &old, &typed(1290)).await.unwrap_err().code,
            "order_state"
        );
        assert_eq!(app.db.order(&new).unwrap().status, "awaiting_approval");
        let card = |id: &str| {
            app.db
                .messages_page(&bot, None, 80, None)
                .into_iter()
                .filter_map(|m| m.card)
                .find(|c| c["kind"] == "payCard" && c["orderId"] == id)
                .unwrap()["status"]
                .clone()
        };
        assert_eq!(
            (card(&old), card(&new)),
            (json!("replaced"), json!("pending"))
        );
        // The first request repeated (a lost answer) closes nothing.
        let again = super::super::order::create(&app, &bot, &body("k1"))
            .await
            .unwrap();
        assert_eq!(again["existing"], true);
        assert_eq!(app.db.order(&new).unwrap().status, "awaiting_approval");
        // While it is being paid, the same purchase gets no second card.
        step(&app, &new, "awaiting_approval", "approved");
        step(&app, &new, "approved", "paying");
        let err = super::super::order::create(&app, &bot, &body("k3"))
            .await
            .unwrap_err();
        assert_eq!(err.code, "order_state");
        assert_eq!(app.db.orders_of(&bot, 9).len(), 2, "nothing is left behind");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn another_purchase_leaves_the_open_pay_card_alone() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let values =
            json!({"name": "Anna", "street": "Platz 2", "zip": "80331", "city": "München"});
        app.vault
            .save(&app.db, None, "Büro", "address", &values)
            .unwrap();
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        let mut first = body("k1");
        first["items"][0]["cartId"] = json!(7);
        let first = ordered(&app, &bot, &first).await;
        let mut item = body("k2");
        item["items"] = json!([{"name": "Tee", "qty": 1}]);
        let mut shop = body("k3");
        shop["checkoutUrl"] = json!("https://other.example/checkout");
        let mut gift = body("k4");
        gift["gift"] = json!({"recipient": "Oma"});
        for v in [item, shop, gift] {
            ordered(&app, &bot, &v).await;
            assert_eq!(
                app.db.order(&first).unwrap().status,
                "awaiting_approval",
                "{v}"
            );
        }
        // The same row of the cart is the same purchase, also under another name and address.
        let mut row = body("k5");
        row["items"] = json!([{"name": "Bohnen", "qty": 2, "cartId": 7}]);
        row["addressEntry"] = json!("Büro");
        ordered(&app, &bot, &row).await;
        assert_eq!(app.db.order(&first).unwrap().status, "cancelled");
    }

    #[test]
    fn a_stored_code_pays_and_a_typed_one_wins() {
        let app = crate::runner::test_app();
        let old = app
            .vault
            .save_card_with_old_cvc(
                &app.db,
                "Old",
                &json!({"number":"4242424242424242","expiry":"12/99","holder":"Demo","cvc":"111"}),
            )
            .unwrap();
        let (card, _) = card_of(&app, &json!({"savedCard":old.id})).unwrap();
        assert_eq!(card.parts().2, "111");
        let (card, keep) =
            card_of(&app, &json!({"savedCard":old.id,"card":{"cvc":"987"}})).unwrap();
        assert_eq!(card.parts().2, "987");
        assert!(!format!("{card:?}").contains("987"));
        keep_card(&app, keep, "4242");
        let entry = app.db.vault_entry(&old.id).unwrap();
        assert_eq!(app.vault.values(&entry).unwrap()["cvc"], "987");
        // A bad code is refused without being repeated.
        let error = app
            .vault
            .save(
                &app.db,
                Some(&old.id),
                "Old",
                "payment_card",
                &json!({"cvc":"12a"}),
            )
            .err()
            .unwrap();
        assert!(!error.contains("12a"), "{error}");
        // It can be taken away again.
        app.vault
            .save(
                &app.db,
                Some(&old.id),
                "Old",
                "payment_card",
                &json!({"cvc":null}),
            )
            .unwrap();
        assert!(card_of(&app, &json!({"savedCard":old.id})).is_err());
    }

    async fn kept(app: &App, name: &str) -> crate::db::VaultEntry {
        for _ in 0..100 {
            if let Some(entry) = app.db.vault_entry_by_name(name) {
                return entry;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("{name} was not kept");
    }

    #[test]
    fn the_end_of_an_order_decides_about_the_typed_card() {
        let app = crate::runner::test_app();
        for (n, (status, keeps)) in [
            ("paid", true),
            ("unknown", true),
            ("declined", false),
            ("cancelled", false),
            ("expired", false),
        ]
        .into_iter()
        .enumerate()
        {
            let order = super::super::pay_a::tests::order_in(&app, true);
            let last4 = format!("{n:04}");
            let card = json!({"number": format!("400000000000{last4}"), "expiry": "12/99", "holder": "Anna"});
            pending_keep().insert(order.id.clone(), (Keep::New(card), last4.clone()));
            close_pay_card(&app, &order, status);
            assert!(!pending_keep().contains_key(&order.id), "{status}");
            let entry = app.db.vault_entry_by_name(&format!("Karte •••• {last4}"));
            assert_eq!(entry.is_some(), keeps, "{status}");
            if let Some(entry) = entry {
                let default = app.db.meta(crate::vault::DEFAULT_CARD);
                assert_eq!(default.as_deref(), Some(entry.id.as_str()), "{status}");
            }
        }
    }

    #[test]
    fn a_declined_card_is_never_kept_and_the_same_last_four_stay_two_cards() {
        let app = crate::runner::test_app();
        let card = |number: &str, holder: &str| {
            Keep::New(json!({"number": number, "expiry": "12/99", "holder": holder}))
        };
        pending_keep().insert(
            "d1".into(),
            (card("4000000000000002", "First"), "0002".into()),
        );
        finish_keep(&app, "d1", "declined");
        assert!(app.db.vault_entry_by_name("Karte •••• 0002").is_none());
        assert!(app.db.meta(crate::vault::DEFAULT_CARD).is_none());
        // Two numbers that end alike: two entries; the same number again updates its own.
        keep_card(&app, card("4242424242424242", "First"), "4242");
        keep_card(&app, card("4000056655664242", "Second"), "4242");
        keep_card(&app, card("4242424242424242", "Updated"), "4242");
        let first = app.db.vault_entry_by_name("Karte •••• 4242").unwrap();
        let second = app.db.vault_entry_by_name("Karte •••• 4242 (2)").unwrap();
        assert_eq!(app.vault.values(&first).unwrap()["holder"], "Updated");
        assert_eq!(app.vault.values(&second).unwrap()["holder"], "Second");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn another_address_cancels_the_order_and_wakes_the_orbi() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let office = app
            .vault
            .save(
                &app.db,
                None,
                "Büro",
                "address",
                &json!({"name": "Anna", "street": "Platz 2", "zip": "80331", "city": "München"}),
            )
            .unwrap()
            .id;
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        let reply = super::super::order::create(&app, &bot, &body("a1"))
            .await
            .unwrap();
        let id = reply["orderId"].as_str().unwrap();
        let card = super::super::order::pay_card(&app, &app.db.order(id).unwrap());
        assert_eq!(card["addresses"][0]["entryId"], json!(home));
        assert_eq!(card["addresses"].as_array().unwrap().len(), 2);
        let same = change_address(&app, id, &json!({"addressEntry": home})).unwrap();
        assert_eq!(same["unchanged"], true);
        assert_eq!(
            change_address(&app, id, &json!({"addressEntry": "nope"}))
                .unwrap_err()
                .code,
            "pay_address_gone"
        );
        let before = events(&app, &bot);
        change_address(&app, id, &json!({"addressEntry": office})).unwrap();
        assert_eq!(app.db.order(id).unwrap().status, "cancelled");
        assert_eq!(
            app.db.meta(crate::vault::DEFAULT_ADDRESS),
            Some(home.clone())
        );
        assert_eq!(events(&app, &bot), before + 1, "the Orbi checks out again");
        assert_eq!(
            change_address(&app, id, &json!({})).unwrap_err().code,
            "order_state"
        );
        // "Neue Adresse": typed in the pay card, saved for this order, and the Orbi checks out again.
        let next = super::super::order::create(&app, &bot, &body("a2"))
            .await
            .unwrap();
        let next = next["orderId"].as_str().unwrap();
        assert_eq!(
            change_address(&app, next, &json!({})).unwrap_err().code,
            "pay_address_invalid"
        );
        let half = json!({"address": {"name": "Anna", "street": "Neuweg 3"}});
        assert_eq!(
            change_address(&app, next, &half).unwrap_err().code,
            "pay_address_invalid"
        );
        assert_eq!(app.db.order(next).unwrap().status, "awaiting_approval");
        let new = json!({"address": {"name": "Anna", "street": "Neuweg 3", "zip": "10115", "city": "Berlin"}});
        let before = events(&app, &bot);
        change_address(&app, next, &new).unwrap();
        assert_eq!(app.db.order(next).unwrap().status, "cancelled");
        let saved = app.db.vault_entry_by_name("Lieferadresse").unwrap();
        assert_eq!(app.vault.values(&saved).unwrap()["city"], "Berlin");
        assert_eq!(app.db.meta(crate::vault::DEFAULT_ADDRESS), Some(home));
        assert_eq!(events(&app, &bot), before + 1);
        let all = serde_json::to_string(&app.db.messages_page(&bot, None, 80, None)).unwrap();
        assert!(all.contains("Neuweg 3, 10115 Berlin"), "{all}");
    }

    fn address(street: &str) -> Value {
        json!({"name": "Anna", "street": street, "zip": "80331", "city": "München", "country": "DE"})
    }

    /// The state the pay card of an order shows, and the address on it.
    fn shown(app: &App, bot: &str, order: &str) -> (String, String) {
        let card = app
            .db
            .messages_page(bot, None, 80, None)
            .into_iter()
            .filter_map(|m| m.card)
            .find(|c| c["kind"] == "payCard" && c["orderId"] == order)
            .unwrap();
        let text = |key: &str| card[key].as_str().unwrap_or_default().to_string();
        (text("status"), text("address"))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_one_time_address_never_becomes_the_default() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        let default = || app.db.meta(crate::vault::DEFAULT_ADDRESS);
        // A present to somewhere else: its address comes from a form.
        let mut gift = body("g1");
        gift["gift"] = json!({"recipient": "Oma"});
        gift["addressEntry"] = json!("Oma");
        let form = super::super::order::create(&app, &bot, &gift)
            .await
            .unwrap();
        assert_eq!(form["status"], "address_missing");
        app.fill_secure_form(form["messageId"].as_i64().unwrap(), &address("Omaweg 5"))
            .unwrap();
        assert_eq!(default().as_deref(), Some(home.as_str()), "form");
        let gift = ordered(&app, &bot, &gift).await;
        assert!(shown(&app, &bot, &gift).1.contains("Omaweg 5"));
        // Another saved address, then a typed one in the pay card.
        let oma = app.db.vault_entry_by_name("Oma").unwrap().id;
        let picked = ordered(&app, &bot, &body("k1")).await;
        change_address(&app, &picked, &json!({"addressEntry": oma})).unwrap();
        assert_eq!(default().as_deref(), Some(home.as_str()), "picked");
        let new = ordered(&app, &bot, &body("k2")).await;
        change_address(&app, &new, &json!({"address": address("Neuweg 3")})).unwrap();
        assert_eq!(default().as_deref(), Some(home.as_str()), "typed");
        // The next purchase goes home again.
        let next = ordered(&app, &bot, &body("k3")).await;
        assert!(shown(&app, &bot, &next).1.contains("Weg 1, 80331"));
        // Only the user's own word makes it the default.
        let wish = json!({"address": address("Umzugsweg 9"), "makeDefault": true});
        change_address(&app, &next, &wish).unwrap();
        let entry = app.db.vault_entry(&default().unwrap()).unwrap();
        assert_eq!(app.vault.values(&entry).unwrap()["street"], "Umzugsweg 9");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_address_of_a_first_present_is_not_taken_for_the_next_purchase() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let mut gift = body("g1");
        gift["gift"] = json!({"recipient": "Oma"});
        gift["addressEntry"] = json!("Oma");
        let form = super::super::order::create(&app, &bot, &gift)
            .await
            .unwrap();
        app.fill_secure_form(form["messageId"].as_i64().unwrap(), &address("Omaweg 5"))
            .unwrap();
        ordered(&app, &bot, &gift).await;
        let own = super::super::order::create(&app, &bot, &body("k1")).await;
        assert_eq!(own.unwrap_err().code, "order_invalid");
        // The user's own first address is the default from then on.
        let mut own = body("k1");
        own["addressEntry"] = json!("Zuhause");
        let form = super::super::order::create(&app, &bot, &own).await.unwrap();
        assert_eq!(form["status"], "address_missing");
        app.fill_secure_form(form["messageId"].as_i64().unwrap(), &address("Weg 1"))
            .unwrap();
        let next = ordered(&app, &bot, &body("k1")).await;
        assert!(shown(&app, &bot, &next).1.contains("Weg 1"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_same_key_with_another_address_closes_the_old_pay_card() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        app.vault
            .save(&app.db, None, "Büro", "address", &address("Platz 2"))
            .unwrap();
        // A saved address, and one that nobody saved yet.
        for (key, name) in [("k1", "Büro"), ("k2", "Garten")] {
            let old = ordered(&app, &bot, &body(key)).await;
            // The same request once more changes nothing, also when it names the same address.
            let mut again = body(key);
            again["addressEntry"] = json!("Zuhause");
            assert_eq!(ordered(&app, &bot, &again).await, old);
            again["addressEntry"] = json!(name);
            let err = super::super::order::create(&app, &bot, &again)
                .await
                .unwrap_err();
            assert_eq!(err.code, "order_state");
            assert!(err.error.contains("neuen idemKey"), "{}", err.error);
            assert_eq!(app.db.order(&old).unwrap().status, "cancelled");
            assert_eq!(shown(&app, &bot, &old).0, "replaced");
            assert_eq!(
                pay(&app, &old, &typed(1290)).await.unwrap_err().code,
                "order_state"
            );
        }
        // Once it is being paid nothing is closed, and nothing new is asked for.
        let paying = ordered(&app, &bot, &body("k3")).await;
        step(&app, &paying, "awaiting_approval", "approved");
        let mut late = body("k3");
        late["addressEntry"] = json!("Büro");
        let err = super::super::order::create(&app, &bot, &late)
            .await
            .unwrap_err();
        assert!(!err.error.contains("neuen idemKey"), "{}", err.error);
        assert_eq!(app.db.order(&paying).unwrap().status, "approved");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_key_with_another_address_leaves_one_card_to_pay() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        app.vault
            .save(&app.db, None, "Büro", "address", &address("Platz 2"))
            .unwrap();
        let old = ordered(&app, &bot, &body("k1")).await;
        let mut office = body("k2");
        office["addressEntry"] = json!("Büro");
        let new = ordered(&app, &bot, &office).await;
        assert_eq!(app.db.order(&old).unwrap().status, "cancelled");
        assert_eq!(shown(&app, &bot, &old).0, "replaced");
        assert!(shown(&app, &bot, &new).1.contains("Platz 2"));
        // Two presents of the same article to two people stay two.
        for (key, who) in [("g1", "Oma"), ("g2", "Opa")] {
            let mut gift = body(key);
            gift["gift"] = json!({"recipient": who});
            ordered(&app, &bot, &gift).await;
        }
        assert_eq!(app.db.orders_open(&bot).unwrap().len(), 3);
    }

    /// Two presents at one shop, two pay cards, one browser: it stands on the checkout of the newer
    /// one. The older card pays nothing there, whatever the amount says; the Orbi builds it again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pay_card_whose_checkout_was_replaced_pays_nothing() {
        for opa_total in [1290, 1590] {
            let (app, ..) = crate::computer_rest::tests::app();
            app.browser
                .store(true, std::sync::atomic::Ordering::Relaxed);
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
            app.hold_drain(&bot);
            with_address(&app);
            let mut oma = body("g1");
            oma["items"][0]["qty"] = json!(2);
            oma["gift"] = json!({"recipient": "Oma", "message": "Alles Gute"});
            let mut opa = body("g2");
            opa["gift"] = json!({"recipient": "Opa"});
            opa["totalCents"] = json!(opa_total);
            let oma_id = ordered(&app, &bot, &oma).await;
            let order = |id: &str| app.db.order(id).unwrap();
            assert!(!checkout_moved(&app, &order(&oma_id)), "nothing came later");
            // The checkout of another shop does not touch this one.
            let mut other = body("o1");
            other["checkoutUrl"] = json!("https://other.example/checkout");
            ordered(&app, &bot, &other).await;
            assert!(!checkout_moved(&app, &order(&oma_id)), "another shop");
            let opa_id = ordered(&app, &bot, &opa).await;
            assert!(!checkout_moved(&app, &order(&opa_id)), "the newest pays");

            let before = events(&app, &bot);
            let err = pay(&app, &oma_id, &typed(1290)).await.unwrap_err();
            assert_eq!(err.code, "order_state");
            assert_eq!(order(&oma_id).status, "cancelled");
            assert_eq!(shown(&app, &bot, &oma_id).0, "replaced");
            assert!(!super::super::pay_own::filling(&bot), "nothing is filled");
            assert_eq!(order(&opa_id).status, "awaiting_approval");
            assert_eq!(app.db.orders_of(&bot, 9).len(), 3, "no card with his price");
            assert_eq!(events(&app, &bot), before + 1, "the Orbi builds it again");
            let told = app
                .db
                .messages_page(&bot, None, 80, None)
                .into_iter()
                .rfind(|m| m.role == "event")
                .unwrap()
                .text;
            for part in ["Kaffeebohnen", "\"qty\":2", "Zuhause", "Oma", "Alles Gute"] {
                assert!(told.contains(part), "{part}: {told}");
            }
            assert!(!told.contains("4242424242424242"), "{told}");

            // The Orbi puts the older one together right now: the newer card would pay for that. It
            // stays open and asks for no second rebuild.
            let busy = pay(&app, &opa_id, &typed(opa_total)).await.unwrap_err();
            assert_eq!(busy.code, "payment_busy");
            assert_eq!(order(&opa_id).status, "awaiting_approval");
            assert_eq!(events(&app, &bot), before + 1);
            assert!(checkout_moved(&app, &order(&opa_id)), "being built again");
            // Built again it is the newest, and the other one's checkout is gone.
            oma["idemKey"] = json!("g3");
            let again = ordered(&app, &bot, &oma).await;
            assert!(!checkout_moved(&app, &order(&again)));
            assert!(
                !building_another(&app, &order(&again)),
                "the turn that made it"
            );
            assert!(checkout_moved(&app, &order(&opa_id)));
        }
        // Without a browser of its own the Orbi's checkout is not what gets paid.
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        with_address(&app);
        let old = ordered(&app, &bot, &body("k1")).await;
        let mut tea = body("k2");
        tea["items"] = json!([{"name": "Tee", "qty": 1}]);
        ordered(&app, &bot, &tea).await;
        assert!(!checkout_moved(&app, &app.db.order(&old).unwrap()));
    }

    /// Another address on the older card: the Orbi types it into the one checkout of that shop.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_address_on_the_older_card_takes_the_checkout_from_the_newer_one() {
        let (app, ..) = crate::computer_rest::tests::app();
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        app.hold_drain(&bot);
        let home = with_address(&app);
        let _ = app.db.set_meta(crate::vault::DEFAULT_ADDRESS, &home);
        let old = ordered(&app, &bot, &body("k1")).await;
        let mut tea = body("k2");
        tea["items"] = json!([{"name": "Tee", "qty": 1}]);
        let new = ordered(&app, &bot, &tea).await;
        let moved = |id: &str| checkout_moved(&app, &app.db.order(id).unwrap());
        assert!(!moved(&new));
        change_address(&app, &old, &json!({"address": address("Neuweg 3")})).unwrap();
        assert!(moved(&new));
        let busy = pay(&app, &new, &typed(1290)).await.unwrap_err();
        assert_eq!(busy.code, "payment_busy");
        assert_eq!(app.db.order(&new).unwrap().status, "awaiting_approval");
        // Closed for its own new address, the next order of the same purchase is not held up by it.
        let mut again = body("k3");
        again["addressEntry"] = json!("Lieferadresse");
        let again = ordered(&app, &bot, &again).await;
        assert!(!moved(&again));
        // An order the user only cancelled is not built again.
        super::super::pay_a::cancel(&app, &new).unwrap();
        assert!(!moved(&again));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_address_edited_in_the_vault_closes_the_card_that_shows_the_old_one() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let home = with_address(&app);
        let edit = |values: Value| {
            crate::edit_secret(
                axum::extract::State(app.clone()),
                axum::extract::Path(home.clone()),
                axum::Json(json!({"name": "Zuhause", "kind": "address", "values": values})),
            )
        };
        let old = ordered(&app, &bot, &body("k1")).await;
        let before = events(&app, &bot);
        // A phone number is not on the card.
        assert!(edit(json!({"phone": "030 1"})).await.is_ok());
        assert_eq!(app.db.order(&old).unwrap().status, "awaiting_approval");
        assert!(edit(address("Neuweg 3")).await.is_ok());
        assert_eq!(app.db.order(&old).unwrap().status, "cancelled");
        let (state, text) = shown(&app, &bot, &old);
        assert_eq!(state, "readdress");
        assert!(text.contains("Neuweg 3"), "{text}");
        assert_eq!(events(&app, &bot), before + 1, "the Orbi checks out again");
        let new = ordered(&app, &bot, &body("k2")).await;
        assert!(shown(&app, &bot, &new).1.contains("Neuweg 3"));
    }
}
