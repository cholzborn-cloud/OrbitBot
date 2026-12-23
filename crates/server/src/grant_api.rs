//! The routes of purchase grants (ADR 30). The Orbi asks with `POST /api/orbi/grants` (an approval
//! card, nothing more). The user reads a routine's grant, makes one directly, or revokes it with
//! `/api/routines/{id}/grant`; POST and DELETE are `Never` for `botctl app`, so an Orbi cannot
//! call them through the bridge.

use crate::error::ApiError;
use crate::shop::grant;
use crate::{AppState, Caller, Res};
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde_json::{Value, json};

/// The Orbi route, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    Router::new().route("/grants", post(orbi_grant_request))
}

/// The user routes, merged into `/api`.
pub fn user_routes() -> Router<AppState> {
    Router::new().route(
        "/routines/{id}/grant",
        get(grant_get).post(grant_create).delete(grant_revoke),
    )
}

async fn orbi_grant_request(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    grant::request(&app, &me, &v).await.map(Json)
}

fn routine_exists(app: &AppState, id: &str) -> Result<(), ApiError> {
    app.db
        .routine(id)
        .map(|_| ())
        .ok_or_else(|| ApiError::not_found("routine_not_found", "Routine not found"))
}

/// `{grant, pendingGrant}`: the grant that may pay now and the one that waits for "Erlauben",
/// each a view or `null`. Both at once while a replacement waits (see `grant::routine_views`).
async fn grant_get(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    routine_exists(&app, &id)?;
    let (grant, pending) = grant::routine_views(&app.db, &id);
    Ok(Json(json!({ "grant": grant, "pendingGrant": pending })))
}

async fn grant_create(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    routine_exists(&app, &id)?;
    let app2 = app.clone();
    tokio::task::spawn_blocking(move || grant::create_for_user(&app2, &id, &v))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map(Json)
}

async fn grant_revoke(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    routine_exists(&app, &id)?;
    let app2 = app.clone();
    tokio::task::spawn_blocking(move || grant::revoke(&app2, &id))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map(Json)
}
