//! The routes of the shopping track (ADR 29): the cart, orders, parcels and watches. Orbi routes
//! (`/api/orbi/…`) are for `botctl cart|order|parcel|watch`; the user routes are for the app and
//! `botctl app`. Errors on the Orbi routes are German sentences the Orbi reads and passes on.

use crate::error::ApiError;
use crate::shop::{cart, order, parcel, pay_a, pay_b, watch};
use crate::{AppState, Caller, Res};
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::patch, routing::post};
use serde_json::{Value, json};

/// The Orbi routes, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    Router::new()
        .route("/cart", get(orbi_cart).post(orbi_cart_add))
        .route("/cart/show", post(orbi_cart_show))
        // Up to 8 pages come in one call, and shops write shipping and returns into every offer.
        .route(
            "/products",
            post(orbi_products).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/orders", get(orbi_orders).post(orbi_order_create))
        .route("/orders/{id}", get(orbi_order))
        .route("/orders/{id}/status", post(orbi_order_status))
        .route("/parcels", post(orbi_parcel_add))
        .route("/watches", get(orbi_watches).post(orbi_watch_create))
}

/// The user routes, merged into `/api`.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/bots/{id}/cart",
            get(cart_get).post(cart_add).delete(cart_clear),
        )
        .route("/bots/{id}/cart/checkout", post(cart_checkout))
        .route(
            "/bots/{id}/cart/{item}",
            patch(cart_patch).delete(cart_delete),
        )
        .route("/bots/{id}/orders", get(orders_of))
        .route("/orders/{id}", get(order_get))
        .route("/orders/{id}/cancel", post(order_cancel))
        .route("/orders/{id}/confirm-paid", post(order_confirm_paid))
        .route("/orders/{id}/pay", post(order_pay))
        .route("/orders/{id}/address", post(order_address))
        .route("/bots/{id}/parcels", get(parcels_of))
        .route("/parcels/{id}", axum::routing::delete(parcel_delete))
        .route("/bots/{id}/watches", get(watches_of))
        .route("/watches/{id}", axum::routing::delete(watch_delete))
}

fn bot_exists(app: &AppState, id: &str) -> Result<(), ApiError> {
    app.db
        .bot(id)
        .map(|_| ())
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "Orbi not found"))
}

fn item_id(text: &str) -> Result<i64, ApiError> {
    text.parse()
        .map_err(|_| ApiError::bad("cart_invalid", "Die Artikelnummer ist keine Zahl."))
}

// ---------------------------------------------------------------- Orbi routes

async fn orbi_cart(State(app): State<AppState>, Extension(Caller(me)): Extension<Caller>) -> Res {
    let mut view = cart::view(&app, &me);
    // `botctl cart remove|qty` call the user routes of this chat's cart.
    view["botId"] = json!(me);
    Ok(Json(view))
}

async fn orbi_cart_add(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(mut v): Json<Value>,
) -> Res {
    crate::card_images::resolve_entry(&app, &me, &mut v).await;
    let reply = cart::add(&app, &me, &v)?;
    // The cart card it draws is a card: no "you showed no card" turn after it.
    app.mark_act(&me, "show");
    Ok(Json(reply))
}

async fn orbi_cart_show(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
) -> Res {
    let reply = cart::show(&app, &me)?;
    app.mark_act(&me, "show");
    Ok(Json(reply))
}

/// What `botctl product` read on the pages of shops; the answer is the text it prints.
async fn orbi_products(Json(v): Json<Value>) -> Res {
    Ok(Json(json!({ "message": crate::product_page::read(&v) })))
}

async fn orbi_orders(State(app): State<AppState>, Extension(Caller(me)): Extension<Caller>) -> Res {
    Ok(Json(json!(
        app.db
            .orders_of(&me, 20)
            .iter()
            .map(|o| o.view())
            .collect::<Vec<_>>()
    )))
}

async fn orbi_order_create(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let reply = order::create(&app, &me, &v).await?;
    // The order and pay cards are the card the user asked for: no "you showed no card" turn.
    app.mark_act(&me, "show");
    Ok(Json(reply))
}

async fn orbi_order(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Path(id): Path<String>,
) -> Res {
    let order = app
        .db
        .order(&id)
        .filter(|o| o.bot_id == me)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Diese Bestellung gibt es nicht."))?;
    Ok(Json(order.view()))
}

async fn orbi_order_status(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    pay_a::claim(&app, &me, &id, &v).await.map(Json)
}

async fn orbi_parcel_add(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let tracking = format!(
        "{}:{}",
        v["carrier"].as_str().unwrap_or_default(),
        v["number"].as_str().unwrap_or_default()
    );
    let (carrier, number) = parcel::parse_tracking(&tracking).ok_or_else(|| {
        ApiError::bad(
            "parcel_invalid",
            "carrier und number müssen kurze Wörter ohne Leerzeichen sein, zum Beispiel DHL und 0034043416.",
        )
    })?;
    let order_id = v["orderId"]
        .as_str()
        .filter(|id| app.db.order(id).is_some_and(|order| order.bot_id == me));
    let parcel = parcel::register(&app, &me, order_id, &carrier, &number)
        .await
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Das Paket konnte nicht gespeichert werden.",
            )
        })?;
    if let Some(order) = parcel.order_id.as_deref() {
        parcel::name_on_order(&app, order);
    }
    let mut reply = json!({ "ok": true, "parcel": parcel.view() });
    // "registered" is our own start value, not an answer of the carrier: say that nobody looked.
    if parcel.status == "registered" && parcel.last_event.is_none() {
        reply["message"] = json!(parcel::not_looked_up(&app, &parcel));
    }
    Ok(Json(reply))
}

async fn orbi_watches(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
) -> Res {
    Ok(Json(json!(
        app.db
            .watches_of(&me)
            .iter()
            .map(|w| w.view())
            .collect::<Vec<_>>()
    )))
}

async fn orbi_watch_create(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    watch::add(&app, &me, &v).await.map(Json)
}

// ---------------------------------------------------------------- user routes

async fn cart_get(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    Ok(Json(cart::view(&app, &id)))
}

/// "In den Warenkorb" on a product card: in one tap, without a message.
async fn cart_add(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    bot_exists(&app, &id)?;
    cart::add_shown(&app, &id, &v).map(Json)
}

async fn cart_patch(
    State(app): State<AppState>,
    Path((id, item)): Path<(String, String)>,
    Json(v): Json<Value>,
) -> Res {
    bot_exists(&app, &id)?;
    let qty = v["qty"]
        .as_i64()
        .ok_or_else(|| ApiError::bad("cart_invalid", "qty fehlt."))?;
    cart::set_qty(&app, &id, item_id(&item)?, qty).map(Json)
}

async fn cart_delete(State(app): State<AppState>, Path((id, item)): Path<(String, String)>) -> Res {
    bot_exists(&app, &id)?;
    cart::set_qty(&app, &id, item_id(&item)?, 0).map(Json)
}

async fn cart_clear(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    cart::clear(&app, &id).map(Json)
}

/// "Zur Kasse" sends nothing: it hands the app the sentence to put into the message box (D27).
async fn cart_checkout(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    Ok(Json(
        json!({ "ok": true, "prefill": "Bestell den Warenkorb", "sent": false }),
    ))
}

async fn orders_of(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    Ok(Json(json!(
        app.db
            .orders_of(&id, 50)
            .iter()
            .map(|o| o.view())
            .collect::<Vec<_>>()
    )))
}

async fn order_get(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    let order = app
        .db
        .order(&id)
        .ok_or_else(|| ApiError::not_found("order_not_found", "Order not found"))?;
    let mut view = order.view();
    view["events"] = json!(app.db.order_events(&id));
    Ok(Json(view))
}

async fn order_cancel(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    let app2 = app.clone();
    let order = tokio::task::spawn_blocking(move || pay_a::cancel(&app2, &id))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(order.view()))
}

/// The user says an unclear order was paid. For an Orbi the bridge class is `Never`.
async fn order_confirm_paid(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    Ok(Json(pay_a::confirm_paid(&app, &id)?.view()))
}

/// The user picked another delivery address in the pay card: the order is cancelled and checked out again.
async fn order_address(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    let app2 = app.clone();
    tokio::task::spawn_blocking(move || pay_b::change_address(&app2, &id, &v))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map(Json)
}

/// The pay card was submitted (ADR 31). The card values stay in memory; the answer is `{status, last4}`.
async fn order_pay(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    pay_b::pay(&app, &id, &v).await.map(Json)
}

async fn parcels_of(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    Ok(Json(json!(
        app.db
            .parcels_of(&id)
            .iter()
            .map(|p| p.view())
            .collect::<Vec<_>>()
    )))
}

async fn parcel_delete(State(app): State<AppState>, Path(id): Path<i64>) -> Res {
    let parcel = app
        .db
        .parcel(id)
        .ok_or_else(|| ApiError::not_found("parcel_not_found", "Parcel not found"))?;
    app.db.parcel_delete(&parcel.bot_id, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn watches_of(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    bot_exists(&app, &id)?;
    Ok(Json(json!(
        app.db
            .watches_of(&id)
            .iter()
            .map(|w| w.view())
            .collect::<Vec<_>>()
    )))
}

/// Stops watching: the routine is paused and the watch removed; the routine stays in the list.
async fn watch_delete(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    if !app.db.watch_delete(&id)? {
        return Err(ApiError::not_found("watch_not_found", "Watch not found"));
    }
    app.db.update_routine(
        &id,
        crate::db::RoutinePatch {
            enabled: Some(false),
            ..Default::default()
        },
    )?;
    Ok(Json(json!({ "ok": true })))
}
