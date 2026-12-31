//! Pay path A (ADR 29 D3, D28): the user pays on the live screen. After "Erlauben" the order goes
//! `awaiting_approval → approved → paying` (one submit, ever) and the user gets the existing
//! handoff card; the Orbi is paused. An order becomes `paid` only when the user tapped "Fertig",
//! the Orbi reports it, and (with a sandbox) the browser page is on the shop's origin. A restart
//! while paying gives `unknown`, which is never retried.

use super::order::{post_cards, refreshed, ttl};
use super::store::{Move, NewOrder, Order};
use super::{domain_of, money, origin_of};
use crate::db::{Approval, Report};
use crate::error::ApiError;
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

/// Queues an [event] turn for the Orbi.
pub(crate) fn wake(app: &Arc<App>, bot_id: &str, text: &str) {
    wake_from(app, bot_id, text, None);
}

/// `wake` for the answer to the card `approval`.
pub(crate) fn wake_from(app: &Arc<App>, bot_id: &str, text: &str, approval: Option<i64>) {
    if app.db.bot(bot_id).is_none() {
        return;
    }
    let message = app
        .db
        .add_message(bot_id, "event", text, None, false, Some("queued"));
    if let Some(message) = message.report("queue an order event") {
        app.db
            .outside_of_orders(message.id, bot_id)
            .report("keep where an order came from");
        if let Some(approval) = approval {
            app.db
                .outside_of_approval(message.id, approval)
                .report("keep where an approval came from");
        }
        app.push_message(&message);
        app.enqueue(message);
    }
}

/// The user's card decision for an `order:` approval. Runs on the server, so it does not depend on
/// a waiter that a restart would lose.
pub fn decided(app: &Arc<App>, a: &Approval, status: &str) {
    let Some(id) = a.kind.strip_prefix("order:") else {
        return;
    };
    let Some(order) = app.db.order(id) else {
        return;
    };
    if status == "allowed" {
        if order.expires_at.is_some_and(|at| at <= crate::db::now()) {
            let moved = app.db.order_move(
                id,
                &Move {
                    from: &["awaiting_approval"],
                    to: "expired",
                    actor: "server",
                    detail: "allowed too late".into(),
                    finished: true,
                    ..Default::default()
                },
            );
            if moved.report("expire an order") == Some(true) {
                refreshed(app, id);
                wake(
                    app,
                    &order.bot_id,
                    &format!(
                        "Freigabe {} ({}) war schon abgelaufen. Bestell nichts; frag den Nutzer neu.",
                        a.id, a.text
                    ),
                );
            }
            return;
        }
        start_paying(app, &order, &a.text);
        return;
    }
    let (to, word) = match status {
        "expired" => ("expired", "ist abgelaufen und damit abgelehnt"),
        "denied" => ("cancelled", "wurde abgelehnt"),
        _ => ("cancelled", "wurde geschlossen"),
    };
    let moved = app.db.order_move(
        id,
        &Move {
            from: &["awaiting_approval", "approved"],
            to,
            actor: "user",
            detail: status.into(),
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("close an order") == Some(true) {
        refreshed(app, id);
        if status != "closed" {
            wake(
                app,
                &order.bot_id,
                &format!(
                    "Freigabe {} ({}) {word}. Bestell nichts und versuch es nicht auf einem anderen Weg.",
                    a.id, a.text
                ),
            );
        }
    }
}

/// allowed → approved → paying (attempt 0 → 1), then the handoff card and a paused Orbi.
fn start_paying(app: &Arc<App>, order: &Order, text: &str) {
    let approved = app.db.order_move(
        &order.id,
        &Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "user",
            detail: "Erlauben".into(),
            ..Default::default()
        },
    );
    if approved.report("approve an order") != Some(true) {
        return;
    }
    let _ = text;
    hand_off(app, order);
}

/// approved → paying (attempt 0 → 1), then the live-screen handoff card and a paused Orbi (path A).
pub(crate) fn hand_off(app: &Arc<App>, order: &Order) {
    if start_on_screen(app, order) {
        show_handoff(app, order, true);
    }
}

/// approved → paying (attempt 0 → 1) for a payment by the user themselves. `false`: the order was
/// closed meanwhile. Also the fallback of the pay card when the server cannot fill the checkout
/// itself (ADR 31 D3).
pub(super) fn start_on_screen(app: &Arc<App>, order: &Order) -> bool {
    let paying = app.db.order_move(
        &order.id,
        &Move {
            from: &["approved"],
            to: "paying",
            actor: "server",
            detail: "pay path A".into(),
            attempt_up: true,
            ..Default::default()
        },
    );
    paying.report("start paying an order") == Some(true)
}

/// The live-screen handoff card of a paying order and a paused Orbi. `open_checkout`: show the
/// checkout on the screen first; false when the browser already shows the page the user needs
/// (3-D Secure after the server's click, path B), which a new `open` would leave.
pub(crate) fn show_handoff(app: &Arc<App>, order: &Order, open_checkout: bool) {
    let domain = domain_of(&order.shop_origin);
    let screen = app.pc.has_live_screen();
    let place = if screen {
        "auf dem Live-Bildschirm"
    } else {
        &format!("bei {domain} im Browser")
    };
    let total = money(order.total_cents, &order.currency);
    let question = if open_checkout {
        format!("Bezahl {place}. Prüf: Gesamt {total} bei {domain}. Tipp danach auf Erledigt.")
    } else {
        // "Bezahl" here could end in a second payment.
        format!(
            "Deine Bank wartet noch auf dich: Bestätige die Zahlung {place} oder in deiner Banking-App. Gesamt {total} bei {domain}. Tipp danach auf Erledigt."
        )
    };
    let card = json!({
        "kind": "handoff", "question": question, "options": ["Erledigt", "Gerade nicht"],
        "screen": screen, "orderId": order.id,
    });
    if app
        .add_card(&order.bot_id, card)
        .report("post the pay handoff card")
        .is_none()
    {
        return;
    }
    refreshed(app, &order.id);
    // On a Mac the user pays in their own browser: there is no page to stay out of, and the Orbi can
    // go on talking to them (a changed price, a question).
    if app.on_mac() {
        return;
    }
    // The Orbi stays out of the page while the user pays. Pausing may talk to the sandbox, so not on this thread.
    // Its [event] after "Fertig" is the continuation, so the takeover queues no turn of its own.
    let (app, order) = (app.clone(), order.clone());
    tokio::task::spawn_blocking(move || {
        if !app.pause_for_takeover(&order.bot_id, true) {
            return;
        }
        app.start_takeover(&order.bot_id);
        // After a stop its computer stands still, and with it the browser.
        app.wake_after_stop(&order.bot_id);
        // The user pays on the live screen: the checkout must be open there (live test
        // 2026-12-10: the Orbi had closed its browser, the screen showed an empty desktop).
        // A browser that stands on the shop already keeps its page: opening it again would throw
        // away the address and the choices the Orbi made there.
        let there = || {
            let browser = crate::browser_form::OrbiBrowser::new(&app, &order.bot_id);
            crate::browser_form::current_origin(&browser).as_deref() == Some(&*order.shop_origin)
        };
        if open_checkout && screen && app.browser() && !there() {
            let args = checkout_args(app.browser_base(&order.bot_id), &order);
            if let Err(why) = app.browser_run(Some(&order.bot_id), &args) {
                warn!("shop", "Could not open the checkout of {}: {why}", order.id);
            }
        }
    });
}

/// The `agent-browser` call that shows the order's checkout in the Orbi's browser, headed on the
/// live screen. The profile keeps the shop's cart and login, so the checkout is the Orbi's.
pub(super) fn checkout_args(mut base: Vec<String>, order: &Order) -> Vec<String> {
    base.extend(["--headed".into(), "open".into(), order.checkout_url.clone()]);
    base
}

/// Lets the Orbi run again, unless the user paused it. Resuming starts the drain with
/// `tokio::spawn`, so this must run inside the runtime (never on a plain thread, which would panic
/// and leave the Orbi stuck "draining"). It does not touch the sandbox, so it is cheap enough to
/// run inline.
fn unpause(app: &Arc<App>, bot_id: &str) {
    app.end_payment_pause(bot_id);
}

/// The user answered the pay handoff card. `done`: "Fertig". Otherwise "Gerade nicht": nothing is
/// bought, unless the server had pressed the pay button before. Then nobody knows (`unknown`).
pub fn handoff_answered(app: &Arc<App>, bot_id: &str, order_id: &str, done: bool) {
    let Some(order) = app.db.order(order_id).filter(|o| o.bot_id == bot_id) else {
        return;
    };
    cleaned_then(app, order, move |app, order| go_on(app, order, done));
}

/// Lets `next` run the Orbi again once the checkout holds no card any more. A card the user typed on
/// the live screen may still stand in the form, whoever ended the payment: a tap, the clock or a
/// restart. Until then the Orbi stays paused.
///
/// Once the payment is confirmed the form was emptied or is gone, and the Orbi works again, maybe on
/// something else: that turn is not cut.
fn cleaned_then(
    app: &Arc<App>,
    order: Order,
    next: impl FnOnce(&Arc<App>, &Order) + Send + 'static,
) {
    if !super::pay_own::possible(app) {
        return next(app, &order);
    }
    cleaned_with(app, order, super::pay_own::clean_after_handoff, next);
}

fn cleaned_with(
    app: &Arc<App>,
    order: Order,
    clean: impl FnOnce(&Arc<App>, &Order) + Send + 'static,
    next: impl FnOnce(&Arc<App>, &Order) + Send + 'static,
) {
    if order.confirmed_by_user {
        return next(app, &order);
    }
    // An order that is over no longer keeps the next payment out of this browser, the cleaning does.
    let over = app
        .db
        .order(&order.id)
        .is_none_or(|o| !matches!(o.status.as_str(), "paying" | "waiting_3ds"));
    let taken = over.then(|| super::pay_own::Filling::start(&order.bot_id));
    let app = app.clone();
    tokio::spawn(async move {
        let _taken = taken;
        let (app2, order2) = (app.clone(), order.clone());
        let cleaned = tokio::task::spawn_blocking(move || {
            // After a restart nobody paused the Orbi yet.
            app2.pause(&order2.bot_id, true);
            clean(&app2, &order2);
        });
        if cleaned.await.is_err() {
            warn!("shop", "Could not clean the checkout of {}", order.id);
        }
        next(&app, &order);
    });
}

/// Whether the user gives the screen back in the middle of a payment ("Zurückgeben" instead of
/// "Erledigt"): then a typed card may stand in the form, and the Orbi may not go on yet.
pub(crate) fn card_may_stand(app: &App, bot_id: &str) -> Option<Order> {
    app.db
        .orders_in(&["paying", "waiting_3ds"])
        .into_iter()
        .find(|o| o.bot_id == bot_id && o.payment_kind == "screen" && !o.confirmed_by_user)
        .filter(|_| super::pay_own::possible(app))
}

/// Whether a payment needs the Orbi to stay out of its browser: the server fills the checkout, or the
/// user pays there. "Stopp" ends the Orbi's work, never this pause.
pub(crate) fn holds_the_screen(app: &App, bot_id: &str) -> bool {
    super::pay_own::filling(bot_id) || card_may_stand(app, bot_id).is_some()
}

/// "Stopp" before the server clicked: the payment ends, nothing was bought. The compare-and-set
/// `approved → paying` before the click decides which of the two came first.
pub(crate) fn stop_unsent(app: &App, bot_id: &str) {
    for order in app.db.orders_in(&["approved"]) {
        if order.bot_id != bot_id {
            continue;
        }
        let moved = app.db.order_move(
            &order.id,
            &Move {
                from: &["approved"],
                to: "cancelled",
                actor: "user",
                detail: "Stopp".into(),
                finished: true,
                ..Default::default()
            },
        );
        if moved.report("stop a payment before the click") == Some(true) {
            super::pay_b::close_pay_card(app, &order, "failed");
            refreshed(app, &order.id);
            super::pay_c::line(
                app,
                bot_id,
                "alert",
                "Nicht bezahlt",
                "Du hast vor dem Bezahlen gestoppt. Es ist nichts bestellt und nichts bezahlt.",
            );
        }
    }
}

/// After a stop in the middle of a payment: the user hears that this did not end, and what ends it.
pub(crate) fn say_still_open(app: &App, bot_id: &str) {
    let paying = |o: &Order| o.bot_id == bot_id;
    let (title, text) = if !super::pay_own::filling(bot_id) {
        (
            "Die Kasse ist noch offen",
            "Stopp beendet nur die Arbeit, nicht das Bezahlen. Tippe auf der Karte im Chat auf Erledigt oder Gerade nicht, dann kann der Orbi weitermachen.",
        )
    } else if app
        .db
        .orders_in(&["paying", "waiting_3ds"])
        .iter()
        .any(paying)
    {
        (
            "Das Bezahlen läuft noch",
            "Der Server hat schon auf Bezahlen geklickt, das lässt sich nicht mehr stoppen. Das Ergebnis steht gleich hier.",
        )
    } else {
        return; // `stop_unsent` ended it and said so
    };
    super::pay_c::line(app, bot_id, "alert", title, text);
}

/// Empties the card fields of a payment that still runs, then gives the Orbi its screen back. When a
/// value stays the Orbi stays paused: the pay card's buttons or the clock end it.
pub(crate) fn give_back(
    app: &Arc<App>,
    order: Order,
    next: impl FnOnce(&Arc<App>) + Send + 'static,
) {
    let app = app.clone();
    tokio::spawn(async move {
        let (app2, order2) = (app.clone(), order.clone());
        let empty = tokio::task::spawn_blocking(move || {
            let mut browser = super::pay_own::AgentBrowser::new(&app2, &order2);
            super::pay_own::clear_for_the_orbi(&mut browser)
        });
        if empty.await.unwrap_or(false) {
            return next(&app);
        }
        warn!("shop", "The checkout of {} still holds a card", order.id);
        super::pay_c::line(
            &app,
            &order.bot_id,
            "alert",
            "Der Orbi wartet noch",
            "In der Kasse steht vielleicht noch deine Karte. Tippe auf der Karte im Chat auf Erledigt oder Gerade nicht, dann macht er weiter.",
        );
    });
}

fn go_on(app: &Arc<App>, order: &Order, done: bool) {
    let (bot_id, order_id) = (order.bot_id.as_str(), order.id.as_str());
    // The order moves first: the end of the takeover then finds no open payment. The Orbi runs before
    // any [event] is queued: the queued event then finds one that can run.
    if done {
        let confirmed = app.db.order_confirm(order_id).report("confirm an order");
        unpause(app, bot_id);
        if confirmed == Some(true) {
            if app.on_mac() {
                // Until the Orbi reports: the card no longer says that the user is paying.
                super::pay_b::set_pay_card(app, order, "confirming", None);
                refreshed(app, order_id);
                wake(
                    app,
                    bot_id,
                    &format!(
                        "Der Nutzer hat bei der Bestellung {order_id} auf Erledigt getippt: Er hat in seinem Browser bezahlt. Melde es: `botctl order status {order_id} paid --total {}`. Du siehst keine Bestätigungsseite; sag nur, was der Nutzer dir gesagt hat. Beende danach deinen Turn.",
                        order.total_cents
                    ),
                );
                return;
            }
            wake(
                app,
                bot_id,
                &format!(
                    "Der Nutzer hat bei der Bestellung {order_id} auf Erledigt getippt. Lies die Bestätigungsseite im Browser und melde das Ergebnis: `botctl order status {order_id} paid --number <Bestellnummer> --total <Cent, wie die Seite sie zeigt>` (oder declined / failed). Wartet die Seite noch auf die Bank, melde `waiting_3ds` und bitte um die Bestätigung. Beende danach deinen Turn."
                ),
            );
        }
        return;
    }
    // The shop may have the money already, or gets it once the bank says yes: "nicht bestellt" would
    // be a guess, and the next order of the same thing a second payment.
    if clicked_by_the_server(app, order_id) {
        let unclear = settle_unknown(app, order, "Gerade nicht after the click");
        unpause(app, bot_id);
        if unclear {
            wake(
                app,
                bot_id,
                &format!(
                    "Der Nutzer hat bei der Bestellung {order_id} auf Gerade nicht getippt, der Server hatte aber schon auf Bezahlen geklickt. Unklar, ob bezahlt. Bestell nichts nochmal. Sag dem Nutzer, er soll Bank oder Bestellmail prüfen; war es bezahlt, tippt er auf der Karte auf „Ja, wurde bezahlt“."
                ),
            );
        }
        return;
    }
    let moved = app.db.order_move(
        order_id,
        &Move {
            from: &["paying", "waiting_3ds"],
            to: "cancelled",
            actor: "user",
            detail: "Gerade nicht".into(),
            finished: true,
            ..Default::default()
        },
    );
    unpause(app, bot_id);
    if moved.report("cancel an order") == Some(true) {
        super::pay_b::close_pay_card(app, order, "cancelled");
        refreshed(app, order_id);
        wake(
            app,
            &order.bot_id,
            &format!(
                "Der Nutzer bezahlt die Bestellung {order_id} gerade nicht. Bestell nichts weiter."
            ),
        );
    }
}

/// Whether the server itself pressed the pay button of this order in the Orbi's browser (path B).
fn clicked_by_the_server(app: &App, order_id: &str) -> bool {
    app.db
        .order_events(order_id)
        .iter()
        .any(|e| e["to"] == "paying" && e["detail"] == super::pay_own::CLICKS)
}

/// A turn of this Orbi that began at `started_at` is over. Straight on a Mac only the Orbi's report ends
/// an order after "Erledigt": without one it is asked once, then the order is `unknown`. The tap
/// alone never books a purchase. `stopped`: the user stopped the turn, so the Orbi is not set to
/// work again.
pub fn after_turn(app: &Arc<App>, bot_id: &str, started_at: i64, stopped: bool) {
    if !app.on_mac() {
        return;
    }
    for order in app.db.orders_unreported(bot_id, started_at) {
        if !stopped
            && app
                .db
                .order_ask_report(&order.id)
                .report("ask for an order's result")
                == Some(true)
        {
            wake(
                app,
                bot_id,
                &format!(
                    "Du hast die Bestellung {0} noch nicht gemeldet. Der Nutzer hat dort auf Erledigt getippt. Melde sie jetzt: `botctl order status {0} paid --total {1}` (oder declined / failed, wenn er dir das gesagt hat). Bestell nichts nochmal. Ohne Meldung gilt sie als nicht bestätigt.",
                    order.id, order.total_cents
                ),
            );
            continue;
        }
        if settle_unknown(app, &order, "never reported") && !stopped {
            wake(app, bot_id, &unconfirmed(&order.id));
        }
    }
}

fn unconfirmed(order_id: &str) -> String {
    format!(
        "Die Bestellung {order_id} ist nicht bestätigt. Sag nicht, dass sie bestellt oder bezahlt ist, und bestell dasselbe nicht nochmal. Sag dem Nutzer, er soll im Shop nachsehen; war sie dort bezahlt, tippt er auf der Karte auf „Ja, wurde bezahlt“. Anderes darfst du wieder bestellen."
    )
}

/// `picked` of a handoff card the server closed (nobody tapped an option).
pub const CLOSED_BY_SERVER: i64 = -1;

/// Marks an open pay handoff card of this order as answered, so it stops asking.
fn close_handoff(app: &App, order: &Order, option: i64) {
    for mut message in app.db.order_cards(order, "handoff") {
        let Some(card) = message.card.as_mut() else {
            continue;
        };
        if card["picked"].is_null() {
            card["picked"] = json!(option);
            app.db
                .set_card(message.id, card)
                .report("close a handoff card");
            app.push_message(&message);
        }
    }
}

/// `POST /api/orbi/orders/{id}/status`: what the Orbi saw. A claim never pays by itself.
pub async fn claim(app: &Arc<App>, me: &str, id: &str, v: &Value) -> Result<Value, ApiError> {
    let order =
        app.db.order(id).filter(|o| o.bot_id == me).ok_or_else(|| {
            ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht.")
        })?;
    let status = v["status"].as_str().unwrap_or_default();
    let number = v["number"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(60).collect::<String>());
    let tracking = v["tracking"]
        .as_str()
        .and_then(super::parcel::parse_tracking);
    let note = v["note"]
        .as_str()
        .map(|n| n.chars().take(200).collect::<String>());
    let stale = |what: &str| {
        ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            format!(
                "Die Bestellung ist jetzt „{}“, das passt nicht zu {what}.",
                super::order::status_text(&order.status)
            ),
        )
    };
    // The pay container pays this order by itself (grant, ADR 30): nothing the Orbi writes may
    // change it before the container has settled it. Only after `paid` does the Orbi report on
    // delivery.
    if order.payment_kind == "container"
        && matches!(order.status.as_str(), "approved" | "paying" | "waiting_3ds")
    {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Der Server bezahlt diese Bestellung selbst. Du meldest dazu nichts; warte auf das Ergebnis.",
        ));
    }
    match status {
        "paid" => {
            if !matches!(order.status.as_str(), "paying" | "waiting_3ds") {
                return Err(stale("paid"));
            }
            app.db.order_note_claim(id, "paid")?;
            // The user's Fertig comes first: without it nothing the Orbi reports can change the order.
            if !order.confirmed_by_user {
                return Err(not_yet_fertig());
            }
            let total = v["totalCents"].as_i64().ok_or_else(|| {
                ApiError::bad(
                    "order_invalid",
                    "paid braucht --total mit dem Betrag in Cent, den die Bestätigungsseite zeigt.",
                )
            })?;
            if total != order.total_cents {
                // The money may have moved: never `failed`, never retried.
                let moved = app.db.order_move(
                    id,
                    &Move {
                        from: &["paying", "waiting_3ds"],
                        to: "unknown",
                        actor: "orbi",
                        detail: format!("total {total} instead of {}", order.total_cents),
                        error: Some("Der bezahlte Betrag weicht von der Freigabe ab. Prüf Bank oder Bestellmail.".into()),
                        finished: true,
                        ..Default::default()
                    },
                );
                if moved.report("settle another total as unknown") == Some(true) {
                    super::pay_b::close_pay_card(app, &order, "unknown");
                }
                refreshed(app, id);
                close_handoff(app, &order, CLOSED_BY_SERVER);
                unpause(app, me);
                return Err(ApiError::coded(
                    StatusCode::CONFLICT,
                    "price_mismatch",
                    "Der Betrag weicht von der Freigabe ab. Ich habe die Bestellung nicht als bezahlt gebucht; sag dem Nutzer, er soll Bank und Bestellmail prüfen.",
                ));
            }
            origin_check(&probe_page(app, me).await, &order.shop_origin)?;
            let (carrier, no) = tracking.clone().unzip();
            let moved = app.db.order_move(
                id,
                &Move {
                    from: &["paying", "waiting_3ds"],
                    to: "paid",
                    actor: "orbi",
                    detail: "claim, user Fertig".into(),
                    order_no: number,
                    carrier,
                    tracking: no,
                    claim: Some("paid".into()),
                    ..Default::default()
                },
            )?;
            if !moved {
                return Err(stale("paid"));
            }
            if let Some((carrier, no)) = tracking {
                super::parcel::register(app, me, Some(id), &carrier, &no).await;
            }
            refreshed(app, id);
            super::pay_b::close_pay_card(app, &order, "paid");
            Ok(
                json!({ "status": "paid", "message": "Gebucht als bestellt. Sag dem Nutzer kurz, was bestellt ist und wann es ankommt." }),
            )
        }
        "declined" | "failed" => {
            if matches!(order.status.as_str(), "paying" | "waiting_3ds") && !order.confirmed_by_user
            {
                return Err(not_yet_fertig());
            }
            let to = status;
            let moved = app.db.order_move(
                id,
                &Move {
                    from: &["approved", "paying", "waiting_3ds"],
                    to,
                    actor: "orbi",
                    detail: note.clone().unwrap_or_default(),
                    error: note,
                    claim: Some(status.into()),
                    finished: true,
                    ..Default::default()
                },
            )?;
            if !moved {
                return Err(stale(status));
            }
            refreshed(app, id);
            close_handoff(app, &order, CLOSED_BY_SERVER);
            super::pay_b::close_pay_card(app, &order, status);
            Ok(
                json!({ "status": status, "message": "Eingetragen: nicht bezahlt. Sag dem Nutzer, was schiefging, und frag, ob er es noch einmal versuchen will." }),
            )
        }
        "waiting_3ds" => {
            // A second round at the bank comes after another "Erledigt".
            let from: &[&str] = if order.confirmed_by_user {
                &["paying", "waiting_3ds"]
            } else {
                &["paying"]
            };
            let moved = app.db.order_move(
                id,
                &Move {
                    from,
                    to: "waiting_3ds",
                    actor: "orbi",
                    detail: "3-D Secure".into(),
                    ..Default::default()
                },
            )?;
            if !moved {
                return Err(stale("waiting_3ds"));
            }
            refreshed(app, id);
            // The first card is answered (or there was none, `After::Left`): the user needs the two
            // buttons again. The bank's page stays as it is.
            if app.db.order_unconfirm(id)? {
                show_handoff(app, &order, false);
            }
            Ok(
                json!({ "status": "waiting_3ds", "message": "Eingetragen. Der Nutzer bestätigt in seiner Banking-App und tippt dann auf Erledigt." }),
            )
        }
        "price_changed" => successor(app, me, &order, v).await,
        "shipped" | "out_for_delivery" | "delivered" | "problem" => {
            // A shop may send several parcels: the order is there when all of them are.
            let parcels = super::parcel::of_order(app, &order);
            let waiting: Vec<String> = parcels
                .iter()
                .filter(|p| p.status != "delivered")
                .map(|p| format!("{}:{}", p.carrier, p.number))
                .collect();
            if status == "delivered" && tracking.is_none() && waiting.len() > 1 {
                return Err(ApiError::bad(
                    "order_invalid",
                    format!(
                        "Diese Bestellung kommt in mehreren Paketen. Nenne mit --tracking das zugestellte: {}.",
                        waiting.join(", ")
                    ),
                ));
            }
            let report = Some((status, tracking.as_ref()));
            let (to, shown) = super::parcel::after_report(&parcels, report)
                .map_or_else(|| (status.to_string(), None), |(to, p)| (to, Some(p)));
            // The number of a second parcel may come after the first one arrived.
            let known = |p: &super::store::Parcel| {
                tracking
                    .as_ref()
                    .is_some_and(|(carrier, no)| p.carrier == *carrier && p.number == *no)
            };
            // A shipping mail read late or twice: a parcel that is there does not leave again.
            if matches!(status, "shipped" | "out_for_delivery")
                && parcels.iter().any(|p| known(p) && p.status == "delivered")
            {
                return Err(stale(status));
            }
            let from = if !parcels.is_empty() && tracking.is_some() && to != "delivered" {
                super::parcel::ON_ITS_WAY_AGAIN
            } else {
                &["paid", "shipped", "out_for_delivery", "problem"]
            };
            let (carrier, no) = shown.unzip();
            let moved = app.db.order_move(
                id,
                &Move {
                    from,
                    to: &to,
                    actor: "orbi",
                    detail: note.clone().unwrap_or_default(),
                    carrier,
                    tracking: no,
                    error: if status == "problem" {
                        note.clone()
                    } else {
                        None
                    },
                    finished: to == "delivered",
                    ..Default::default()
                },
            )?;
            if !moved {
                return Err(stale(status));
            }
            if let Some((carrier, no)) = &tracking {
                super::parcel::register(app, me, Some(id), carrier, no).await;
            }
            super::parcel::note_status(app, &order, status, tracking.as_ref(), note.as_deref());
            refreshed(app, id);
            let message = if to == status {
                "Eingetragen. Die Karte im Chat zeigt den neuen Stand.".to_string()
            } else {
                format!(
                    "Eingetragen für dieses Paket. Zu der Bestellung gehört noch ein anderes, darum steht sie auf „{}“. Sag dem Nutzer, welches Paket noch fehlt.",
                    super::order::status_text(&to)
                )
            };
            Ok(json!({ "status": to, "message": message }))
        }
        _ => Err(ApiError::bad(
            "order_invalid",
            "status muss paid, declined, failed, waiting_3ds, price_changed, shipped, out_for_delivery, delivered oder problem sein.",
        )),
    }
}

/// The shop shows another total than the card pinned: a new order with a new card; the old one never pays.
async fn successor(app: &Arc<App>, me: &str, old: &Order, v: &Value) -> Result<Value, ApiError> {
    if old.confirmed_by_user {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Der Nutzer hat schon auf Erledigt getippt, also bezahlt. Melde paid, declined oder failed, nicht price_changed.",
        ));
    }
    // The bank may still say yes to the first amount: a new card would ask for the money twice.
    if clicked_by_the_server(app, &old.id) {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Der Server hat bei dieser Bestellung schon auf Bezahlen geklickt, ihr Preis ändert sich nicht mehr. Leg keine neue Bestellung an. Der Nutzer tippt auf der Karte auf Erledigt oder Gerade nicht; das kommt als [event].",
        ));
    }
    let total = v["totalCents"]
        .as_i64()
        .filter(|t| *t > 0 && *t != old.total_cents)
        .ok_or_else(|| {
            ApiError::bad(
                "order_invalid",
                "price_changed braucht --total mit dem neuen Betrag in Cent (anders als vorher).",
            )
        })?;
    // `paying` only for a screen order: a container order in `paying` is paying right now.
    // Straight on a Mac `paying` means the user is paying in the browser right now: the new card would
    // ask for the money a second time. "Gerade nicht" ends this order first.
    let from: &[&str] = if old.payment_kind == "screen" && !app.on_mac() {
        &["awaiting_approval", "approved", "paying", "waiting_3ds"]
    } else {
        &["awaiting_approval", "approved"]
    };
    let moved = app.db.order_move(
        &old.id,
        &Move {
            from,
            to: "price_changed",
            actor: "orbi",
            detail: format!("{} -> {total}", old.total_cents),
            claim: Some("price_changed".into()),
            finished: true,
            ..Default::default()
        },
    )?;
    if !moved {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            if app.on_mac() && matches!(old.status.as_str(), "paying" | "waiting_3ds") {
                "Der Nutzer bezahlt gerade selbst und sieht den Preis im Shop. Leg keine neue Bestellung an. Will er den neuen Preis nicht, tippt er auf Gerade nicht; das kommt als [event]."
            } else {
                "Diese Bestellung kann ihren Preis nicht mehr ändern."
            },
        ));
    }
    if let Some(approval) = old.approval_id {
        // Only a card nobody answered; the order has moved on, so this decides nothing more.
        app.decide(approval, "denied").report("close an order card");
    }
    close_handoff(app, old, CLOSED_BY_SERVER);
    super::pay_b::close_pay_card(app, old, "price_changed");
    refreshed(app, &old.id);
    unpause(app, me);
    let new = NewOrder {
        id: crate::short_id(),
        bot_id: old.bot_id.clone(),
        run_origin: old.run_origin.clone(),
        routine_id: old.routine_id.clone(),
        idem_key: format!("{}:r", old.id),
        replaces: Some(old.id.clone()),
        shop_origin: old.shop_origin.clone(),
        shop_name: old.shop_name.clone(),
        checkout_url: old.checkout_url.clone(),
        items: old.items.clone(),
        items_hash: crate::attachments::sha1_hex(
            json!([old.shop_origin, old.items, total, old.currency])
                .to_string()
                .as_bytes(),
        ),
        total_cents: total,
        currency: old.currency.clone(),
        address_entry: old.address_entry.clone(),
        payment_kind: old.payment_kind.clone(),
        payment_entry: old.payment_entry.clone(),
        gift: old.gift.clone(),
        deliver_by: old.deliver_by.clone(),
        expires_at: crate::db::now() + ttl().as_millis() as i64,
    };
    let (order, created) = app.db.order_insert(&new)?;
    if created {
        post_cards(app, &order).await?;
    }
    Ok(json!({
        "status": "pending", "orderId": order.id, "replaces": old.id,
        "message": format!("Der Preis hat sich geändert ({} statt {}). Der Nutzer bekommt eine neue Bezahlkarte. Beende deinen Turn.", money(total, &old.currency), money(old.total_cents, &old.currency))
    }))
}

/// The user cancels an order that is not paid yet. Lowers risk, so the app and the Orbi may.
pub fn cancel(app: &Arc<App>, order_id: &str) -> Result<Order, ApiError> {
    let order = app
        .db
        .order(order_id)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht."))?;
    let moved = app.db.order_move(
        order_id,
        &Move {
            // Not from `paying`: the user may already have paid on the screen. Then only "Gerade nicht"
            // on the handoff card, or the Orbi's report, settles it.
            from: &["awaiting_approval", "approved"],
            to: "cancelled",
            actor: "user",
            detail: "cancel".into(),
            finished: true,
            ..Default::default()
        },
    )?;
    if !moved {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Diese Bestellung lässt sich nicht mehr abbrechen.",
        ));
    }
    if let Some(approval) = order.approval_id {
        // Closes the card for good; `decide()` finds the order already cancelled and does nothing more.
        app.decide(approval, "denied").report("close an order card");
    }
    close_handoff(app, &order, 1);
    super::pay_b::close_pay_card(app, &order, "cancelled");
    refreshed(app, order_id)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht."))
}

/// "Ja, wurde bezahlt" (the user alone): an unclear order is booked as paid. It pays and orders
/// nothing; the cart follows like after any payment.
pub fn confirm_paid(app: &Arc<App>, order_id: &str) -> Result<Order, ApiError> {
    let gone = || ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht.");
    let order = app.db.order(order_id).ok_or_else(gone)?;
    let moved = app.db.order_move(
        order_id,
        &Move {
            from: &["unknown"],
            to: "paid",
            actor: "user",
            detail: "Ja, wurde bezahlt".into(),
            confirmed: true,
            // "Unklar, ob bezahlt" is answered.
            error: Some(String::new()),
            ..Default::default()
        },
    )?;
    if !moved {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "order_state",
            "Diese Bestellung ist nicht mehr unklar.",
        ));
    }
    super::pay_b::set_pay_card(app, &order, "paid", None);
    let fresh = refreshed(app, order_id).ok_or_else(gone)?;
    wake(
        app,
        &order.bot_id,
        &format!(
            "Der Nutzer sagt, die unklare Bestellung {order_id} wurde bezahlt. Sie ist jetzt als bestellt gebucht. Bestell und bezahl nichts noch einmal."
        ),
    );
    Ok(fresh)
}

/// Nobody knows whether the money moved: `unknown`, never retried. `true` when this call moved it.
fn settle_unknown(app: &Arc<App>, order: &Order, detail: &str) -> bool {
    let moved = app.db.order_move(
        &order.id,
        &Move {
            from: &["paying", "waiting_3ds"],
            to: "unknown",
            actor: "server",
            detail: detail.into(),
            error: Some(
                if app.on_mac() {
                    "Bestellung nicht bestätigt, bitte im Shop nachsehen."
                } else {
                    "Unklar, ob bezahlt. Prüf Bank oder Bestellmail."
                }
                .into(),
            ),
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("settle an order as unknown") != Some(true) {
        return false;
    }
    close_handoff(app, order, CLOSED_BY_SERVER);
    super::pay_b::close_pay_card(app, order, "unknown");
    refreshed(app, &order.id);
    true
}

/// An order that stays `approved` although nobody pays it any more would keep every other payment of
/// its Orbi waiting. The click only comes after `approved → paying`, so nothing was bought, and a
/// payment that is only slow finds the order closed and does not click.
pub(super) fn never_sent(app: &Arc<App>, order: &Order, detail: &str) {
    let moved = app.db.order_move(
        &order.id,
        &Move {
            from: &["approved"],
            to: "cancelled",
            actor: "server",
            detail: detail.into(),
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("close an order that was never sent") != Some(true) {
        return;
    }
    super::pay_b::close_pay_card(app, order, "failed");
    refreshed(app, &order.id);
    cleaned_then(app, order.clone(), |app, order| {
        // Only a payment in the Orbi's own browser had paused it.
        if super::pay_own::possible(app) {
            unpause(app, &order.bot_id);
        }
        wake(
            app,
            &order.bot_id,
            &format!(
                "Die Bestellung {} wurde nicht abgeschickt. Sag dem Nutzer, dass nichts bestellt und nichts bezahlt wurde.",
                order.id
            ),
        );
    });
}

/// Startup: a restart while paying leaves nobody who knows whether the money moved. One still
/// `approved` was never sent to the shop (those of a grant: `grant::sweep`).
pub fn sweep(app: &Arc<App>) {
    // On a Mac the user pays in their own browser, which a restart of OrbitBot does not touch: the
    // card with "Erledigt" stays open, and `timeout_tick` ends an order nobody answers.
    let cut_off = if app.on_mac() {
        Vec::new()
    } else {
        app.db.orders_in(&["paying", "waiting_3ds"])
    };
    for order in cut_off {
        if settle_unknown(app, &order, "restart while paying") {
            cleaned_then(app, order, |app, order| {
                unpause(app, &order.bot_id);
                wake(
                    app,
                    &order.bot_id,
                    &format!(
                        "Ein Neustart hat die Bestellung {} beim Bezahlen unterbrochen. Sie steht auf unklar. Bestell nichts nochmal; sag dem Nutzer, er soll Bank oder Bestellmail prüfen.",
                        order.id
                    ),
                );
            });
        }
    }
    for order in app.db.orders_in(&["approved"]) {
        if app.db.order_grant_id(&order.id).is_some() {
            continue;
        }
        never_sent(app, &order, "restart before paying");
    }
}

/// How long the user may take to pay (seconds). Without a tap on Erledigt or "Gerade nicht" the order
/// ends as `unknown`, the Orbi runs again. `SHOP_PAY_TIMEOUT_SECONDS` shortens it for tests.
static PAY_TIMEOUT_SECONDS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(30 * 60);

pub fn set_pay_timeout_seconds(seconds: u64) {
    PAY_TIMEOUT_SECONDS.store(seconds.max(1), std::sync::atomic::Ordering::Relaxed);
}

/// The shop tick: an order that has been paying for too long gets out of `paying`.
pub fn timeout_tick(app: &Arc<App>) {
    super::pay_b::expire_cards(app);
    let secs = PAY_TIMEOUT_SECONDS.load(std::sync::atomic::Ordering::Relaxed) as i64;
    expire_paying(app, crate::db::now() - secs * 1000);
    expire_approved(app, crate::db::now() - APPROVED_MS);
}

/// The server fills a checkout in a few minutes. After this time nobody works on an `approved` order.
const APPROVED_MS: i64 = 10 * 60 * 1000;

fn expire_approved(app: &Arc<App>, before: i64) {
    for order in app.db.orders_idle(&["approved"], before) {
        // Still at work in a slow shop: closing it here would let the Orbi in beside the card. The
        // payment ends its order itself.
        if super::pay_own::filling(&order.bot_id) {
            continue;
        }
        never_sent(app, &order, "stayed approved for too long");
    }
}

/// Orders whose last event is before `before` (ms): `unknown`, the Orbi is told and runs again.
pub fn expire_paying(app: &Arc<App>, before: i64) {
    for order in app.db.orders_idle(&["paying", "waiting_3ds"], before) {
        if settle_unknown(app, &order, "pay timeout") {
            cleaned_then(app, order, |app, order| {
                unpause(app, &order.bot_id);
                wake(
                    app,
                    &order.bot_id,
                    &if app.on_mac() {
                        unconfirmed(&order.id)
                    } else {
                        format!(
                            "Die Bestellung {} blieb zu lange beim Bezahlen. Sie steht auf unklar. Bestell nichts nochmal; sag dem Nutzer, er soll Bank oder Bestellmail prüfen.",
                            order.id
                        )
                    },
                );
            });
        }
    }
}

fn not_yet_fertig() -> ApiError {
    ApiError::coded(
        StatusCode::CONFLICT,
        "order_state",
        "Der Nutzer hat noch nicht auf Erledigt getippt. Warte; es kommt ein [event].",
    )
}

/// What the page check (D28) found.
#[derive(Debug, PartialEq)]
pub enum Probe {
    /// No sandbox with a browser: nothing to look at.
    NotApplicable,
    Url(String),
    /// There is a sandbox, but the browser did not say where it is. Never counts as a match.
    Failed,
}

/// The origin decision: with a sandbox the browser must stand on the shop's origin, and a probe
/// that did not work is a refusal, not a pass.
pub fn origin_check(probe: &Probe, shop_origin: &str) -> Result<(), ApiError> {
    let ok = match probe {
        Probe::NotApplicable => true,
        Probe::Url(page) => origin_of(page).as_deref() == Some(shop_origin),
        Probe::Failed => false,
    };
    if ok {
        return Ok(());
    }
    Err(ApiError::coded(
        StatusCode::CONFLICT,
        "shop_origin_mismatch",
        if *probe == Probe::Failed {
            "Ich konnte nicht prüfen, auf welcher Seite der Browser steht. Öffne die Bestätigungsseite und melde noch einmal."
        } else {
            "Der Browser steht nicht auf der Seite des Shops. Öffne die Bestätigungsseite und melde noch einmal."
        },
    ))
}

/// The address the Orbi's browser is on, when the Orbi has a sandbox to ask (D28).
async fn probe_page(app: &Arc<App>, bot_id: &str) -> Probe {
    if !app.pc.is_isolated() || !app.browser() {
        return Probe::NotApplicable;
    }
    let (app, bot) = (app.clone(), bot_id.to_string());
    tokio::task::spawn_blocking(move || {
        let profile = format!("{}/browser", app.pc.bot_dir(&app.bot_dir(&bot), &bot));
        let args: Vec<String> = [
            "--profile",
            &profile,
            "--session",
            &format!("orbitbot-{bot}"),
            "get",
            "url",
        ]
        .map(String::from)
        .into();
        // With a time limit: a browser that hangs must not hold the claim (and the Orbi) forever.
        probe_result(crate::computer::limited_output(app.pc.command(
            "agent-browser",
            &args,
            &[],
            Some(&bot),
        )))
    })
    .await
    .unwrap_or(Probe::Failed)
}

/// What `agent-browser get url` answered: an error, a timeout, a failed run or no URL is `Failed`.
fn probe_result(output: Result<std::process::Output, String>) -> Probe {
    let Ok(output) = output else {
        return Probe::Failed;
    };
    if !output.status.success() {
        return Probe::Failed;
    }
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .find(|w| w.starts_with("http://") || w.starts_with("https://"))
        .map_or(Probe::Failed, |url| Probe::Url(url.to_string()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::shop::store::tests::new_order;

    pub(crate) fn order_in(app: &Arc<App>, paying: bool) -> Order {
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let (order, _) = app
            .db
            .order_insert(&new_order(&bot.id, &crate::short_id()))
            .unwrap();
        if paying {
            let mut from = "awaiting_approval";
            for to in ["approved", "paying"] {
                let m = Move {
                    from: &[from],
                    to,
                    actor: "test",
                    attempt_up: to == "paying",
                    ..Default::default()
                };
                assert!(app.db.order_move(&order.id, &m).unwrap());
                from = to;
            }
        }
        app.db.order(&order.id).unwrap()
    }

    /// The clock or a restart ends a payment: the form is emptied while the Orbi is paused, and only
    /// then does it run and read the page.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_payment_that_ends_by_itself_empties_the_form_before_the_orbi_runs() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        assert!(!app.is_paused(&order.bot_id), "as after a restart");
        let (tell, told) = std::sync::mpsc::channel();
        let tell2 = tell.clone();
        cleaned_with(
            &app,
            order,
            move |app, order| tell.send(("clean", app.is_paused(&order.bot_id))).unwrap(),
            move |app, order| tell2.send(("next", app.is_paused(&order.bot_id))).unwrap(),
        );
        let seen =
            tokio::task::spawn_blocking(move || [told.recv().unwrap(), told.recv().unwrap()]);
        assert_eq!(seen.await.unwrap(), [("clean", true), ("next", true)]);
    }

    /// An app whose Orbis have a computer and a browser of their own, as on a server.
    fn app_with_browser() -> Arc<App> {
        let (app, ..) = crate::computer_rest::tests::app();
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        app
    }

    /// The user pays on the live screen, writes something and presses "Stopp": the waiting work is
    /// gone, but the Orbi does not get the page with the card.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_does_not_give_the_orbi_an_open_checkout() {
        let app = app_with_browser();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        app.pause_for_takeover(&bot, true);
        let waiting = app
            .db
            .add_message(&bot, "user", "Und Milch", None, false, Some("queued"))
            .unwrap();
        app.enqueue(waiting);
        assert_eq!(app.stop(&bot).1, 1);
        assert!(app.queued_ids(&bot).is_empty());
        assert!(app.is_paused(&bot), "the card may stand in the form");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        assert_eq!(cards(&app, &bot, "Die Kasse ist noch offen"), 1);
        // Paid or not: once the order is through, a stop frees the Orbi like before.
        let m = Move {
            from: &["paying"],
            to: "cancelled",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &m).unwrap());
        app.stop(&bot);
        assert!(!app.is_paused(&bot));
        assert_eq!(cards(&app, &bot, "Die Kasse ist noch offen"), 1);
    }

    /// An Orbi in the middle of a payment can be deleted; nothing of it stays behind.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_orbi_that_waits_for_a_payment_can_be_deleted() {
        let app = app_with_browser();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        app.pause_for_takeover(&bot, true);
        let app2 = app.clone();
        let gone = tokio::task::spawn_blocking(move || app2.delete_bot(&bot)).await;
        assert_eq!(gone.unwrap(), Ok(true));
        assert!(app.db.bot(&order.bot_id).is_none() && !app.is_paused(&order.bot_id));
        assert!(app.db.order(&order.id).is_none());
    }

    fn cards(app: &App, bot: &str, words: &str) -> usize {
        let all = app.db.messages_page(bot, None, 80, None);
        all.iter()
            .filter_map(|m| m.card.as_ref())
            .filter(|c| c.to_string().contains(words))
            .count()
    }

    /// "Erledigt", but the bank still waits: the user gets the two buttons again, else nobody could
    /// end the payment before the clock.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_bank_that_still_waits_after_erledigt_asks_the_user_again() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        show_handoff(&app, &order, false);
        let open = || {
            let all = app.db.messages_page(&bot, None, 80, None);
            all.into_iter()
                .filter_map(|m| m.card)
                .filter(|c| c["kind"] == "handoff" && c["orderId"] == order.id)
                .filter(|c| c["picked"].is_null())
                .count()
        };
        let report = async |v: Value| claim(&app, &bot, &order.id, &v).await;
        for round in 0..2 {
            // The user's tap answers the card and confirms the order.
            close_handoff(&app, &order, 0);
            assert!(app.db.order_confirm(&order.id).unwrap());
            report(json!({"status": "waiting_3ds"})).await.unwrap();
            let now = app.db.order(&order.id).unwrap();
            assert_eq!(now.status, "waiting_3ds");
            assert!(!now.confirmed_by_user, "round {round}");
            assert_eq!(open(), 1, "round {round}");
            assert_eq!(cards(&app, &bot, "Bestätige die Zahlung"), round + 2);
        }
        // The old tap no longer counts for "paid", and repeating the report brings no second card.
        let paid = json!({"status": "paid", "totalCents": order.total_cents});
        assert_eq!(report(paid).await.unwrap_err().code, "order_state");
        let again = report(json!({"status": "waiting_3ds"})).await;
        assert_eq!(again.unwrap_err().code, "order_state");
        assert_eq!(open(), 1);
    }

    /// The user looks into their bank days later: the cards of the order change, however far up
    /// they stand.
    #[tokio::test]
    async fn the_cards_of_an_order_change_also_far_up_in_the_chat() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        crate::shop::order::post_cards(&app, &order).await.unwrap();
        let card = json!({"kind": "handoff", "question": "Bezahl", "orderId": order.id});
        app.add_card(&bot, card).unwrap();
        for n in 0..90 {
            app.db
                .add_message(&bot, "bot", &format!("Satz {n}"), None, false, None)
                .unwrap();
        }
        assert!(settle_unknown(&app, &order, "test"));
        confirm_paid(&app, &order.id).unwrap();
        let all = app.db.messages_page(&bot, None, 200, None);
        let of = |kind: &str| {
            all.iter()
                .filter_map(|m| m.card.clone())
                .find(|c| c["kind"] == kind)
                .unwrap()
        };
        assert_eq!(of("payCard")["status"], "paid");
        assert_eq!(of("handoff")["picked"], CLOSED_BY_SERVER);
    }

    /// A payment that broke off before the click would keep every other payment waiting.
    #[tokio::test]
    async fn an_order_left_approved_is_closed_as_not_sent() {
        let app = crate::runner::test_app();
        let order = order_in(&app, false);
        let m = Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &m).unwrap());
        timeout_tick(&app);
        assert_eq!(app.db.order(&order.id).unwrap().status, "approved", "fresh");
        expire_approved(&app, crate::db::now() + 1);
        assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
        assert_eq!(told(&app, &order.bot_id, "nichts bezahlt"), 1);
        // One that is paying is never closed this way: the money may have moved.
        let order = order_in(&app, true);
        expire_approved(&app, crate::db::now() + 1);
        never_sent(&app, &order, "test");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
    }

    /// A slow shop: while the server still works in the checkout, the clock does not let the Orbi in.
    /// The payment itself ends its order.
    #[tokio::test]
    async fn a_payment_the_server_still_fills_is_not_closed_by_the_clock() {
        let app = crate::runner::test_app();
        let order = order_in(&app, false);
        let m = Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &m).unwrap());
        let filling = crate::shop::pay_own::Filling::start(&order.bot_id);
        expire_approved(&app, crate::db::now() + 1);
        assert_eq!(app.db.order(&order.id).unwrap().status, "approved");
        drop(filling);
        expire_approved(&app, crate::db::now() + 1);
        assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
    }

    /// The order is over, but its form is still being emptied: nobody else may use that browser yet.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_browser_is_taken_until_the_form_is_empty() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        assert!(settle_unknown(&app, &order, "test"));
        let (tx, seen) = tokio::sync::oneshot::channel();
        let during = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let during2 = during.clone();
        cleaned_with(
            &app,
            order,
            move |_, order| {
                let taken = crate::shop::pay_own::filling(&order.bot_id);
                during2.store(taken, std::sync::atomic::Ordering::Relaxed);
            },
            move |_, _| tx.send(()).unwrap(),
        );
        seen.await.unwrap();
        assert!(during.load(std::sync::atomic::Ordering::Relaxed));
        while crate::shop::pay_own::filling(&bot) {
            tokio::task::yield_now().await;
        }
    }

    fn told(app: &App, bot: &str, words: &str) -> usize {
        let all = app.db.messages_page(bot, None, 80, None);
        all.iter().filter(|m| m.text.contains(words)).count()
    }

    /// After "Erledigt" the Orbi works again: the end of the wait does not cut that turn.
    #[tokio::test]
    async fn a_confirmed_payment_that_runs_out_does_not_stop_the_orbi() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        assert!(app.db.order_confirm(&order.id).unwrap());
        let order = app.db.order(&order.id).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        cleaned_with(
            &app,
            order,
            |_, _| panic!("the form was emptied before"),
            move |app, order| tell.send(app.is_paused(&order.bot_id)).unwrap(),
        );
        assert_eq!(told.try_recv(), Ok(false));
    }

    /// "Chat leeren" before the user paid: the pay card stays, else the order waits with nothing
    /// to pay or to decline it with.
    #[tokio::test]
    async fn a_cleared_chat_keeps_the_pay_card_of_a_waiting_order() {
        let app = crate::runner::test_app();
        let order = order_in(&app, false);
        let bot = order.bot_id.clone();
        crate::shop::order::post_cards(&app, &order).await.unwrap();
        let cards: Vec<_> = app.db.messages_page(&bot, None, 80, None);
        let cards: Vec<i64> = cards.iter().map(|m| m.id).collect();
        assert_eq!(cards.len(), 2);
        app.db
            .add_message(&bot, "bot", "Hallo", None, false, None)
            .unwrap();
        assert!(app.clear_chat(&bot).unwrap());
        let left = app.db.messages_page(&bot, None, 80, None);
        assert_eq!(left.iter().map(|m| m.id).collect::<Vec<_>>(), cards);
        // Declined: the next clear takes both.
        let declined = Move {
            from: &["awaiting_approval"],
            to: "cancelled",
            actor: "test",
            finished: true,
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &declined).unwrap());
        assert!(app.db.clear_messages(&bot).unwrap());
        assert!(app.db.messages_page(&bot, None, 80, None).is_empty());
    }

    /// "Chat leeren" keeps the order card whose money may still move: only there is
    /// "Ja, wurde bezahlt".
    #[tokio::test]
    async fn a_cleared_chat_keeps_the_card_of_an_open_order() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let bot = order.bot_id.clone();
        use crate::cards::{self, Producer};
        let block = crate::shop::order::block_of(&order);
        let block = cards::validate(Producer::Server, &block).unwrap();
        let card = app.add_card(&bot, block).unwrap();
        app.db.order_link(&order.id, None, Some(card.id)).unwrap();
        app.db
            .add_message(&bot, "bot", "Hallo", None, false, None)
            .unwrap();
        assert!(settle_unknown(&app, &order, "test")); // unclear now
        assert!(app.clear_chat(&bot).unwrap());
        let left = app.db.messages_page(&bot, None, 80, None);
        assert_eq!(left.iter().map(|m| m.id).collect::<Vec<_>>(), [card.id]);
        assert_eq!(left[0].card.as_ref().unwrap()["orderId"], order.id.as_str());
        confirm_paid(&app, &order.id).unwrap();
        let shown = app.db.message(card.id).unwrap().card.unwrap();
        assert_eq!(shown["state"], "paid", "{shown}");
        // Settled: the next clear takes the card too. (The answer woke the Orbi: end its turn.)
        for message in app.db.messages_page(&bot, None, 80, None) {
            app.db.set_status(message.id, "done").unwrap();
        }
        assert!(app.db.clear_messages(&bot).unwrap());
        assert!(app.db.message(card.id).is_none());
    }

    #[tokio::test]
    async fn restart_while_paying_gives_unknown() {
        let app = crate::runner::test_app();
        let paying = order_in(&app, true);
        let waiting = order_in(&app, false);
        sweep(&app);
        assert_eq!(app.db.order(&paying.id).unwrap().status, "unknown");
        // An order that was never paid for stays as it is, and `unknown` is not moved again.
        assert_eq!(
            app.db.order(&waiting.id).unwrap().status,
            "awaiting_approval"
        );
        sweep(&app);
        assert_eq!(app.db.order(&paying.id).unwrap().status, "unknown");
    }

    #[tokio::test]
    async fn paid_needs_the_users_fertig_and_the_same_total() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let early = claim(&app, &order.bot_id, &order.id, &json!({"status": "paid"}))
            .await
            .unwrap_err();
        assert_eq!(early.code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        assert!(app.db.order_confirm(&order.id).unwrap());
        let body = json!({"status": "paid", "totalCents": 99});
        let wrong = claim(&app, &order.bot_id, &order.id, &body)
            .await
            .unwrap_err();
        assert_eq!(wrong.code, "price_mismatch");
        // The money may have moved: unknown, never failed.
        assert_eq!(app.db.order(&order.id).unwrap().status, "unknown");
    }

    #[tokio::test]
    async fn cancelled_orders_never_pay() {
        let app = crate::runner::test_app();
        let order = order_in(&app, false);
        assert_eq!(cancel(&app, &order.id).unwrap().status, "cancelled");
        let moved = app.db.order_move(
            &order.id,
            &Move {
                from: &["awaiting_approval"],
                to: "approved",
                actor: "test",
                ..Default::default()
            },
        );
        assert!(!moved.unwrap());
        assert_eq!(app.db.order(&order.id).unwrap().attempt, 0);
        assert!(cancel(&app, &order.id).is_err());
    }

    // ---- money-state semantics

    #[tokio::test]
    async fn fertig_comes_before_any_price_check_and_a_total_is_required() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        // Before Fertig even a wrong total changes nothing.
        let wrong = json!({"status": "paid", "totalCents": 99});
        let early = claim(&app, &order.bot_id, &order.id, &wrong)
            .await
            .unwrap_err();
        assert_eq!(early.code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        assert!(app.db.order_confirm(&order.id).unwrap());
        let none = claim(&app, &order.bot_id, &order.id, &json!({"status": "paid"}))
            .await
            .unwrap_err();
        assert_eq!(none.code, "order_invalid");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        let right = json!({"status": "paid", "totalCents": order.total_cents});
        claim(&app, &order.bot_id, &order.id, &right).await.unwrap();
        assert_eq!(app.db.order(&order.id).unwrap().status, "paid");
    }

    #[tokio::test]
    async fn the_orbi_cannot_rebook_an_order_the_pay_container_is_paying() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        app.db
            .conn()
            .execute(
                "UPDATE orders SET payment_kind = 'container' WHERE id = ?1",
                [&order.id],
            )
            .unwrap();
        for body in [
            json!({"status": "price_changed", "totalCents": order.total_cents + 300}),
            json!({"status": "waiting_3ds"}),
            json!({"status": "declined"}),
            json!({"status": "paid", "totalCents": order.total_cents}),
        ] {
            let err = claim(&app, &order.bot_id, &order.id, &body)
                .await
                .unwrap_err();
            assert_eq!(err.code, "order_state", "{body}");
            assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        }
        // No successor was made, and the container's own result still lands.
        assert!(
            app.db
                .orders_of(&order.bot_id, 50)
                .iter()
                .all(|o| o.replaces.is_none())
        );
        super::super::pay_c::settle(&app, &order, "paid", "test", None);
        assert_eq!(app.db.order(&order.id).unwrap().status, "paid");
    }

    #[tokio::test]
    async fn declined_and_failed_from_paying_need_the_users_fertig() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        for status in ["declined", "failed"] {
            let early = claim(&app, &order.bot_id, &order.id, &json!({"status": status}))
                .await
                .unwrap_err();
            assert_eq!(early.code, "order_state", "{status}");
        }
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        assert!(app.db.order_confirm(&order.id).unwrap());
        claim(
            &app,
            &order.bot_id,
            &order.id,
            &json!({"status": "declined"}),
        )
        .await
        .unwrap();
        assert_eq!(app.db.order(&order.id).unwrap().status, "declined");
    }

    #[tokio::test]
    async fn price_changed_is_refused_once_the_user_tapped_fertig() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        assert!(app.db.order_confirm(&order.id).unwrap());
        let body = json!({"status": "price_changed", "totalCents": order.total_cents + 500});
        let late = claim(&app, &order.bot_id, &order.id, &body)
            .await
            .unwrap_err();
        assert_eq!(late.code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
    }

    #[tokio::test]
    async fn cancel_is_refused_while_paying_and_the_order_stays() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let refused = cancel(&app, &order.id).unwrap_err();
        assert_eq!(refused.code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
    }

    /// Live test 2026-12-10: after "Erlauben" the live screen showed an empty desktop, because
    /// nobody opened the checkout there. The call opens it headed, in the Orbi's own profile.
    #[tokio::test]
    async fn paying_opens_the_checkout_headed_in_the_orbis_browser() {
        let app = crate::runner::test_app();
        let order = order_in(&app, true);
        let base = app.browser_base(&order.bot_id);
        let args = checkout_args(base.clone(), &order);
        assert_eq!(args[..base.len()], base[..]);
        assert_eq!(
            args[base.len()..],
            ["--headed", "open", order.checkout_url.as_str()]
        );
    }

    #[test]
    fn the_origin_check_never_passes_a_probe_that_failed() {
        let shop = "https://shop.example";
        assert!(origin_check(&Probe::NotApplicable, shop).is_ok());
        assert!(origin_check(&Probe::Url("https://shop.example/danke".into()), shop).is_ok());
        let other = origin_check(&Probe::Url("https://evil.example/".into()), shop).unwrap_err();
        assert_eq!(other.code, "shop_origin_mismatch");
        let failed = origin_check(&Probe::Failed, shop).unwrap_err();
        assert_eq!(failed.code, "shop_origin_mismatch");
    }

    #[test]
    fn a_probe_that_hangs_fails_or_prints_no_url_is_failed() {
        use std::os::unix::process::ExitStatusExt;
        let out = |code: i32, stdout: &str| {
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(code << 8),
                stdout: stdout.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        };
        assert_eq!(
            probe_result(out(0, "✔ https://shop.example/danke\n")),
            Probe::Url("https://shop.example/danke".into())
        );
        assert_eq!(probe_result(out(0, "about:blank\n")), Probe::Failed);
        assert_eq!(
            probe_result(out(1, "https://shop.example/\n")),
            Probe::Failed
        );
        // `limited_output` gives an error when the browser does not answer in time.
        assert_eq!(
            probe_result(Err("no answer within 30 s".into())),
            Probe::Failed
        );
    }

    // ---- the real path through the approval card

    fn address(app: &Arc<App>) {
        if !app.db.vault_entries().is_empty() {
            return;
        }
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Anna Muster", "street": "Weg 1", "zip": "80331", "city": "München", "country": "DE"}),
            )
            .unwrap();
    }

    fn request(key: &str, total: i64) -> Value {
        json!({
            "checkoutUrl": "https://shop.example/checkout",
            "items": [{"name": "Kaffeebohnen", "qty": 1}],
            "totalCents": total, "idemKey": key
        })
    }

    /// An Orbi whose turns end at once (an unknown harness), so an [event] never starts a real program.
    fn quiet_bot(app: &Arc<App>) -> String {
        app.db.create_bot("Orbi", None, "none", None, None, true).id
    }

    async fn created(app: &Arc<App>, bot: &str, key: &str) -> (Order, Approval) {
        address(app);
        let reply = super::super::order::create(app, bot, &request(key, 1290))
            .await
            .unwrap();
        let order = app.db.order(reply["orderId"].as_str().unwrap()).unwrap();
        let approval = super::super::order::legacy_approval(app, &order).await;
        let order = app.db.order(&order.id).unwrap();
        (order, approval)
    }

    async fn paying_via_card(app: &Arc<App>, bot: &str, key: &str) -> Order {
        let (order, approval) = created(app, bot, key).await;
        app.decide(approval.id, "allowed").unwrap();
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        for _ in 0..200 {
            if app.queue_state(bot).0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(
            app.queue_state(bot).0,
            "the Orbi is paused while the user pays"
        );
        order
    }

    #[tokio::test]
    async fn quote_never_waives_order() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        // The user wrote "kauf das" in this very request: the card still waits for Erlauben.
        app.db
            .add_message(
                &bot,
                "user",
                "Ja, kauf die Kaffeebohnen",
                None,
                false,
                Some("done"),
            )
            .unwrap();
        let (order, approval) = created(&app, &bot, "quote").await;
        assert_eq!(approval.status, "pending");
        assert_eq!(order.status, "awaiting_approval");
    }

    #[tokio::test]
    async fn user_message_does_not_close_order_card() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let (order, approval) = created(&app, &bot, "close").await;
        app.close_open_cards(&bot);
        assert_eq!(app.db.approval(approval.id).unwrap().status, "pending");
        assert_eq!(app.db.order(&order.id).unwrap().status, "awaiting_approval");
    }

    #[tokio::test]
    async fn order_expires_15min() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        // The card expires: the order is `expired` and never pays.
        let (order, approval) = created(&app, &bot, "expire").await;
        assert!(order.expires_at.unwrap() > crate::db::now() + 800_000);
        app.decide(approval.id, "expired").unwrap();
        assert_eq!(app.db.order(&order.id).unwrap().status, "expired");
        // "Erlauben" after the time ran out gives `expired`, not `paying`.
        let (late, approval) = created(&app, &bot, "late").await;
        app.db
            .conn()
            .execute(
                "UPDATE orders SET expires_at = ? WHERE id = ?",
                rusqlite::params![crate::db::now() - 1, late.id],
            )
            .unwrap();
        app.decide(approval.id, "allowed").unwrap();
        let late = app.db.order(&late.id).unwrap();
        assert_eq!(late.status, "expired");
        assert_eq!(late.attempt, 0);
    }

    #[tokio::test]
    async fn the_cards_decision_maps_to_the_orders_state() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        for (decision, state) in [("denied", "cancelled"), ("closed", "cancelled")] {
            let (order, approval) = created(&app, &bot, decision).await;
            app.decide(approval.id, decision).unwrap();
            assert_eq!(app.db.order(&order.id).unwrap().status, state, "{decision}");
        }
    }

    #[tokio::test]
    async fn price_change_makes_successor() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let old = paying_via_card(&app, &bot, "price").await;
        let body = json!({"status": "price_changed", "totalCents": old.total_cents + 300});
        let reply = claim(&app, &bot, &old.id, &body).await.unwrap();
        assert_eq!(app.db.order(&old.id).unwrap().status, "price_changed");
        let new = app.db.order(reply["orderId"].as_str().unwrap()).unwrap();
        assert_eq!(new.replaces.as_deref(), Some(old.id.as_str()));
        assert_eq!(new.status, "awaiting_approval");
        assert_eq!(new.total_cents, old.total_cents + 300);
        assert!(
            app.db
                .approval_by_kind(&format!("order:{}", new.id))
                .is_none()
        );
        assert!(app.db.messages_page(&bot, None, 40, None).iter().any(|m| {
            m.card.as_ref().is_some_and(|c| {
                c["kind"] == "payCard" && c["orderId"] == new.id && c["status"] == "pending"
            })
        }));
        // The old order never pays, and its price cannot change twice.
        let again = claim(&app, &bot, &old.id, &body).await.unwrap_err();
        assert_eq!(again.code, "order_state");
    }

    #[tokio::test]
    async fn fertig_confirms_once_and_queues_one_event() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let order = paying_via_card(&app, &bot, "fertig").await;
        handoff_answered(&app, &bot, &order.id, true);
        assert!(app.db.order(&order.id).unwrap().confirmed_by_user);
        let events = app
            .db
            .messages_page(&bot, None, 50, None)
            .into_iter()
            .filter(|m| m.role == "event" && m.text.contains("auf Erledigt getippt"))
            .count();
        assert_eq!(events, 1);
        assert!(!app.queue_state(&bot).0, "the Orbi runs again");
    }

    #[tokio::test]
    async fn the_pay_screen_card_names_the_button_it_has() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        paying_via_card(&app, &bot, "button").await;
        let question = app
            .db
            .messages_page(&bot, None, 50, None)
            .into_iter()
            .find_map(|m| m.card.filter(|c| c["kind"] == "handoff"))
            .unwrap()["question"]
            .to_string();
        // The handoff card's button is "Erledigt"; there is none called "Fertig".
        assert!(question.contains("Erledigt"), "{question}");
        assert!(!question.contains("Fertig"), "{question}");
    }

    #[tokio::test]
    async fn on_a_mac_the_refusal_says_what_ends_a_payment() {
        let (app, _, _) = crate::on_mac::test_jail::mac_app();
        let (done, open) = (order_in(&app, true), order_in(&app, true));
        assert!(app.db.order_confirm(&done.id).unwrap());
        // The next order says what is missing instead of "is paying right now".
        let next = json!({"checkoutUrl": "https://laden.example/kasse", "shop": "Laden", "items": [{"name": "Tee", "qty": 1, "priceCents": 300}],
            "totalCents": 300, "currency": "EUR", "idemKey": "tee"});
        let said = |bot: String| {
            let (app, next) = (app.clone(), next.clone());
            async move {
                crate::shop::order::create(&app, &bot, &next)
                    .await
                    .unwrap_err()
                    .error
            }
        };
        let (after, during) = (
            said(done.bot_id.clone()).await,
            said(open.bot_id.clone()).await,
        );
        assert!(
            after.contains(&format!("order status {} paid --total", done.id)),
            "{after}"
        );
        assert!(during.contains("bezahlt gerade"), "{during}");
        // Nobody reports it: after half an hour both are unclear, never booked.
        expire_paying(&app, crate::db::now() + 1000);
        let status = |id: &str| app.db.order(id).unwrap().status;
        assert_eq!(
            (status(&done.id), status(&open.id)),
            ("unknown".into(), "unknown".into())
        );
    }

    #[tokio::test]
    async fn gerade_nicht_cancels_and_tells_the_orbi() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let order = paying_via_card(&app, &bot, "nicht").await;
        handoff_answered(&app, &bot, &order.id, false);
        assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
        assert!(!app.queue_state(&bot).0);
    }

    #[tokio::test]
    async fn fertig_with_a_message_queued_while_paused_drains_without_a_panic() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let order = paying_via_card(&app, &bot, "drain").await;
        // The user writes while paying: the paused Orbi queues it.
        let ask = app.db.add_status_ask(&bot, "Stand?").unwrap();
        app.enqueue(ask.clone());
        assert_eq!(app.queue_state(&bot), (true, false, 1));
        handoff_answered(&app, &bot, &order.id, true);
        // Resuming starts the drain (this needs the runtime: it used to run on a plain thread and panic).
        for _ in 0..300 {
            if app.queue_state(&bot) == (false, false, 0) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            app.queue_state(&bot),
            (false, false, 0),
            "the queue drained"
        );
        assert_eq!(
            app.db.message(ask.id).unwrap().status.as_deref(),
            Some("done")
        );
    }

    #[tokio::test]
    async fn an_order_that_pays_too_long_becomes_unknown_and_the_orbi_runs_again() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let order = paying_via_card(&app, &bot, "slow").await;
        expire_paying(&app, 0);
        assert_eq!(
            app.db.order(&order.id).unwrap().status,
            "paying",
            "not yet idle"
        );
        expire_paying(&app, crate::db::now() + 1000);
        assert_eq!(app.db.order(&order.id).unwrap().status, "unknown");
        assert!(!app.queue_state(&bot).0);
        let card = app
            .db
            .messages_page(&bot, None, 60, None)
            .into_iter()
            .find_map(|m| m.card.filter(|c| c["kind"] == "handoff"))
            .unwrap();
        assert_eq!(card["picked"], CLOSED_BY_SERVER);
    }

    #[tokio::test]
    async fn the_same_idem_key_with_other_items_is_refused() {
        let app = crate::runner::test_app();
        let bot = quiet_bot(&app);
        let (order, _) = created(&app, &bot, "same").await;
        let again = super::super::order::create(&app, &bot, &request("same", 1290))
            .await
            .unwrap();
        assert_eq!(again["orderId"], order.id.as_str());
        let other = super::super::order::create(&app, &bot, &request("same", 9999))
            .await
            .unwrap_err();
        assert_eq!(other.code, "order_state");
    }

    // ---- the pay card ends with its order

    fn pay_card(app: &App, order: &Order) -> i64 {
        app.hold_drain(&order.bot_id);
        let card = json!({"kind": "payCard", "orderId": order.id, "status": "paying"});
        app.add_card(&order.bot_id, card).unwrap().id
    }

    fn shows(app: &App, message: i64) -> String {
        let card = app.db.message(message).unwrap().card.unwrap();
        card["status"].as_str().unwrap().to_string()
    }

    fn events(app: &App, bot_id: &str) -> usize {
        let page = app.db.messages_page(bot_id, None, 50, None);
        page.iter().filter(|m| m.role == "event").count()
    }

    #[tokio::test]
    async fn a_restart_closes_the_pay_card_and_wakes_the_orbi_once() {
        let app = crate::runner::test_app();
        let paying = order_in(&app, true);
        let approved = order_in(&app, false);
        let waiting = order_in(&app, false);
        let m = Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&approved.id, &m).unwrap());
        let cards = [&paying, &approved, &waiting].map(|o| pay_card(&app, o));
        sweep(&app);
        sweep(&app);
        assert_eq!(app.db.order(&paying.id).unwrap().status, "unknown");
        assert_eq!(app.db.order(&approved.id).unwrap().status, "cancelled");
        assert_eq!(
            app.db.order(&waiting.id).unwrap().status,
            "awaiting_approval"
        );
        assert_eq!(
            cards.map(|c| shows(&app, c)),
            ["unknown", "failed", "paying"]
        );
        for (order, told) in [(&paying, 1), (&approved, 1), (&waiting, 0)] {
            assert_eq!(events(&app, &order.bot_id), told);
        }
    }

    /// The server fills the form before the order starts to pay: after a restart in between the card
    /// may stand there although nothing was sent.
    #[tokio::test]
    async fn a_restart_empties_the_form_of_a_payment_that_was_not_sent() {
        let app = app_with_browser();
        let order = order_in(&app, false);
        let m = Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &m).unwrap());
        sweep(&app);
        assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
        let bot = order.bot_id.as_str();
        assert!(crate::shop::pay_own::filling(bot), "the form comes first");
        assert_eq!(told(&app, bot, "nicht abgeschickt"), 0);
        for _ in 0..1200 {
            if told(&app, bot, "nicht abgeschickt") == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(told(&app, bot, "nicht abgeschickt"), 1);
        assert!(!app.is_paused(bot));
    }

    #[tokio::test]
    async fn every_end_of_an_order_closes_its_pay_card() {
        let app = crate::runner::test_app();
        let timed_out = order_in(&app, true);
        let card = pay_card(&app, &timed_out);
        expire_paying(&app, crate::db::now() + 1000);
        assert_eq!(shows(&app, card), "unknown");

        let not_now = order_in(&app, true);
        let card = pay_card(&app, &not_now);
        handoff_answered(&app, &not_now.bot_id, &not_now.id, false);
        assert_eq!(shows(&app, card), "cancelled");

        let other_total = order_in(&app, true);
        let card = pay_card(&app, &other_total);
        assert!(app.db.order_confirm(&other_total.id).unwrap());
        let body = json!({"status": "paid", "totalCents": 99});
        let wrong = claim(&app, &other_total.bot_id, &other_total.id, &body).await;
        assert_eq!(wrong.unwrap_err().code, "price_mismatch");
        assert_eq!(shows(&app, card), "unknown");

        let dearer = order_in(&app, true);
        let card = pay_card(&app, &dearer);
        let body = json!({"status": "price_changed", "totalCents": dearer.total_cents + 1});
        let _ = claim(&app, &dearer.bot_id, &dearer.id, &body).await;
        assert_eq!(app.db.order(&dearer.id).unwrap().status, "price_changed");
        assert_eq!(shows(&app, card), "price_changed");
    }
}
