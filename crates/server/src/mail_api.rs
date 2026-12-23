//! The user's routes of the mail trigger (step 7): what a trigger saw, and "check now".
//! Creating, pausing and deleting a mail routine are the ordinary routine routes with `trigger`.

use crate::error::ApiError;
use crate::{AppState, Res};
use axum::extract::{Path, State};
use axum::{Json, Router, routing::get, routing::post};
use serde_json::json;

/// Merged into `/api` next to the routine routes.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route("/routines/{id}/mail-events", get(events))
        .route("/routines/{id}/mail-poll", post(poll_now))
}

fn no_trigger() -> ApiError {
    ApiError::not_found(
        "mail_trigger_unknown",
        "Diese Routine hat keinen Mail-Auslöser",
    )
}

/// `GET /api/routines/:id/mail-events`: the trigger and the 50 newest mails it saw.
async fn events(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    app.db
        .routine(&id)
        .ok_or_else(|| ApiError::not_found("not_found", "Routine not found"))?;
    let trigger = app.db.mail_trigger(&id).ok_or_else(no_trigger)?;
    let events: Vec<_> = app
        .db
        .mail_events(&id, 50)
        .iter()
        .map(crate::mail::store::MailEvent::view)
        .collect();
    Ok(Json(json!({ "trigger": trigger.view(), "events": events })))
}

/// `POST /api/routines/:id/mail-poll`: looks at the mailbox now instead of at the next poll.
async fn poll_now(State(app): State<AppState>, Path(id): Path<String>) -> Res {
    let trigger = app.db.mail_trigger(&id).ok_or_else(no_trigger)?;
    let polled = tokio::task::spawn_blocking(move || crate::mail::poll(&app, &trigger))
        .await
        .map_err(|e| ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "ok": true, "seen": polled.seen, "started": polled.started, "skipped": polled.skipped,
        "status": polled.status,
    })))
}
