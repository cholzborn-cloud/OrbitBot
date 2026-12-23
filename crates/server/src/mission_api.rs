//! The Orbi routes of the mission feature (step 6 phase 2): `botctl plan`, `step` and `finish`.
//! On these routes `error` is German: it is read by the Orbi, who passes it on as it is.
//! The work is in `runner::mission_run`; this file maps bodies and errors.

use crate::db::now;
use crate::error::ApiError;
use crate::mission::ChatRef;
use crate::mission::{self, MissionError, MissionWithSteps, NewStep, ProofKind, spec, text, view};
use crate::runner::mission_run::{MissionCallError, Outcome, PlanRequest, StepAction};
use crate::{AppState, Caller, Res};
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde_json::{Value, json};

/// The routes, nested under `/api/orbi` next to `/task/note`.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mission", get(show))
        .route("/mission/plan", post(plan))
        .route("/mission/steps", post(add_step))
        .route("/mission/steps/{position}", post(move_step))
        .route("/mission/finish", post(finish))
}

/// The routes of the user's app, merged into `/api`: the mission views of the chat surface.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route("/missions", get(user_list))
        .route("/missions/{id}", get(user_show))
}

/// `bot:<id>` or `group:<id>` as a chat; `None` for anything else.
pub fn chat_of_key(key: &str) -> Option<ChatRef> {
    let (kind, id) = key.split_once(':')?;
    let kind = match kind {
        "bot" => "direct",
        "group" => "group",
        _ => return None,
    };
    ChatRef::from_parts(kind, id.to_string())
}

#[derive(serde::Deserialize)]
struct ListQuery {
    chat: Option<String>,
    limit: Option<usize>,
}

/// The newest missions of one chat, newest first (default 20, at most 200). `chat` is required.
async fn user_list(State(app): State<AppState>, Query(query): Query<ListQuery>) -> Res {
    let chat = query
        .chat
        .as_deref()
        .and_then(chat_of_key)
        .ok_or_else(|| bad("chat_invalid", "chat must be bot:<id> or group:<id>"))?;
    let views = app.missions_of_chat(&chat, query.limit.unwrap_or(20).clamp(1, 200));
    Ok(Json(json!(views)))
}

async fn user_show(State(app): State<AppState>, Path(id): Path<i64>) -> Res {
    let view = app.mission_view_of(id).ok_or_else(unknown_mission)?;
    Ok(Json(json!(view)))
}

fn unknown_mission() -> ApiError {
    ApiError::not_found("mission_not_found", "There is no such mission")
}

fn bad(code: &'static str, error: &str) -> ApiError {
    ApiError::bad(code, error)
}

fn conflict(code: &'static str, error: String) -> ApiError {
    ApiError::conflict(code, error)
}

/// The German text of a store `Invalid(..)` reason. Every reason of `store.rs` has one.
pub fn invalid_de(why: &'static str) -> &'static str {
    match why {
        "The title is empty" => "Der Titel ist leer.",
        "The title is too long" => "Der Titel ist zu lang (höchstens 200 Zeichen).",
        "A reason is required" => "Dafür braucht es einen Grund.",
        "Too many steps" => "Der Plan hat zu viele Schritte (höchstens 30).",
        "The step owner is empty" => "Der Besitzer eines Schritts ist leer.",
        "A new mission starts in planning or running" => {
            "Ein neuer Auftrag beginnt mit Planung oder Arbeit."
        }
        "The owner or the chat is empty" => "Besitzer oder Chat des Auftrags fehlt.",
        "A plan needs at least one step" => "Ein Plan braucht mindestens einen Schritt.",
        "A reason is required to change the plan" => {
            "Um den Plan zu ändern, braucht es einen Grund: `--revise \"<Grund>\"`."
        }
        "This step needs the confirmation of the user" => {
            "Dieser Schritt braucht die Bestätigung des Nutzers."
        }
        "This step needs a proof" => "Dieser Schritt braucht einen Beleg.",
        "The proof is not of the kind this step needs" => {
            "Der Beleg hat nicht die Art, die dieser Schritt braucht."
        }
        "The delegation of this proof is not done" => {
            "Die Übergabe dieses Belegs ist noch nicht erledigt."
        }
        "The proof cannot be stored" => "Der Beleg lässt sich nicht speichern.",
        "The note is empty" => "Die Notiz ist leer.",
        _ => "Die Eingabe passt nicht.",
    }
}

/// Status, code and German text of a failed mission call. `step` is the position the call
/// was about, when it had one.
pub fn mission_error(error: MissionCallError, step: Option<i64>) -> ApiError {
    let step_no = step.map_or_else(|| "Der Schritt".to_string(), |n| format!("Schritt {n}"));
    match error {
        MissionCallError::NotHere => ApiError::coded(
            StatusCode::FORBIDDEN,
            "mission_not_here",
            "In einer Übergabe gibt es keinen eigenen Auftrag. Schließ deine Antwort mit Status, Ergebnis und Belegen ab.",
        ),
        MissionCallError::NoMission => no_mission(),
        MissionCallError::NoRun => conflict(
            "no_run",
            "Gerade läuft kein Zug von dir, in dem ein Plan entstehen kann.".into(),
        ),
        MissionCallError::NoPlan => conflict(
            "no_plan",
            "Dieser Auftrag hat noch keinen Plan. Leg ihn mit `botctl plan` an.".into(),
        ),
        MissionCallError::PlanExists { id, revision } => {
            let _ = revision;
            conflict(
                "plan_exists",
                format!(
                    "Es gibt schon den Plan von Auftrag #{id}. Ändern: `--revise \"<Grund>\"`, ganz neu: `--new`."
                ),
            )
        }
        MissionCallError::DoneWhenRequired => bad(
            "done_when_required",
            "Sag, woran man das Ende erkennt: `--done-when \"<Kriterium>\"`.",
        ),
        MissionCallError::Store(error) => store_error(error, step, &step_no),
    }
}

fn no_mission() -> ApiError {
    conflict(
        "no_mission",
        "In diesem Chat läuft kein Auftrag. Leg ihn mit `botctl plan` an.".into(),
    )
}

fn store_error(error: MissionError, step: Option<i64>, step_no: &str) -> ApiError {
    match error {
        MissionError::NotFound => match step {
            Some(n) => ApiError::not_found(
                "step_not_found",
                format!(
                    "Schritt {n} gibt es in diesem Auftrag nicht. Den Plan zeigt `botctl plan`."
                ),
            ),
            None => no_mission(),
        },
        MissionError::WrongState { current, .. } => match step {
            Some(_) => {
                let current = current
                    .parse::<mission::StepStatus>()
                    .map_or(current, text::step_status_de);
                conflict(
                    "step_state",
                    format!("{step_no} ist schon {current}; das geht von dort nicht."),
                )
            }
            None => {
                let current = current
                    .parse::<mission::MissionStatus>()
                    .map_or(current, |s| view::status_label(s, mission::Lang::De));
                conflict(
                    "mission_state",
                    format!("Der Auftrag ist schon {current}; das geht von dort nicht."),
                )
            }
        },
        MissionError::StaleRevision { current } => conflict(
            "stale_plan",
            format!(
                "Der Plan wurde gerade geändert (Revision {current}). Lies ihn mit `botctl plan` und versuch es nochmal."
            ),
        ),
        MissionError::Invalid(why) => bad("mission_invalid", invalid_de(why)),
        MissionError::GateOpen(missing) => {
            conflict("mission_open", crate::mission::text::gate_text(&missing))
        }
        MissionError::Db(error) => {
            warn!("mission", "Database error on a mission route: {error}");
            ApiError::coded(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Das hat gerade nicht geklappt. Versuch es gleich nochmal.",
            )
        }
    }
}

/// A step spec that spec::parse_step refused, as an error of the route.
fn spec_error(error: spec::SpecError) -> ApiError {
    match error {
        spec::SpecError::Empty => bad("step_invalid", "Ein Schritt braucht einen Titel."),
        spec::SpecError::UnknownOrbi(name) => ApiError::bad(
            "unknown_orbi",
            format!("Kein Orbi namens „{name}“. `botctl bots` zeigt sie."),
        ),
        spec::SpecError::KindNotAllowed(kind) if kind.eq_ignore_ascii_case("user_confirmed") => {
            bad(
                "proof_kind_invalid",
                "Diese Art Beleg setzt nur der Server.",
            )
        }
        spec::SpecError::KindNotAllowed(kind) => ApiError::bad(
            "proof_kind_invalid",
            format!(
                "Unbekannte Beleg-Art „{kind}“. Erlaubt: file, url, text, command, screenshot, delegation."
            ),
        ),
        spec::SpecError::Twice => bad(
            "step_invalid",
            "Pro Schritt höchstens ein @Orbi und eine #art.",
        ),
    }
}

/// A trimmed, vault-masked string field; `None` when missing or empty.
fn field(app: &crate::runner::App, v: &Value, key: &str) -> Option<String> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| app.vault.mask(t))
}

fn bots_of(app: &crate::runner::App) -> Vec<(String, String)> {
    app.db.bots().into_iter().map(|b| (b.id, b.name)).collect()
}

fn parse_spec(app: &crate::runner::App, raw: &str) -> Result<NewStep, ApiError> {
    let raw = app.vault.mask(raw.trim());
    if raw.is_empty() {
        return Err(spec_error(spec::SpecError::Empty));
    }
    spec::parse_step(&raw, &bots_of(app)).map_err(spec_error)
}

fn parse_position(position: i64) -> Result<i64, ApiError> {
    if position >= 1 {
        Ok(position)
    } else {
        Err(bad("step_invalid", "Schritte zählen ab 1."))
    }
}

/// The body of `POST /mission/plan` as a request.
fn parse_plan(app: &crate::runner::App, v: &Value) -> Result<PlanRequest, ApiError> {
    let raw_steps = v["steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut steps = Vec::new();
    for raw in raw_steps {
        steps.push(parse_spec(app, raw.as_str().unwrap_or(""))?);
    }
    if steps.is_empty() {
        return Err(bad(
            "steps_required",
            "Ein Plan braucht mindestens einen Schritt.",
        ));
    }
    let revise = match v["revise"].as_str() {
        None => None,
        Some(_) => Some(
            field(app, v, "revise")
                .ok_or_else(|| bad("reason_required", "Nenn den Grund: `--revise \"<Grund>\"`."))?,
        ),
    };
    let new = v["new"].as_bool().unwrap_or(false);
    if new && revise.is_some() {
        return Err(bad(
            "mission_invalid",
            "`--revise` und `--new` gehen nicht zusammen.",
        ));
    }
    Ok(PlanRequest {
        title: field(app, v, "title"),
        goal: field(app, v, "goal").unwrap_or_default(),
        done_when: field(app, v, "doneWhen").unwrap_or_default(),
        steps,
        revise,
        new,
    })
}

/// The body of `POST /mission/steps/{position}` as an action.
fn parse_action(app: &crate::runner::App, v: &Value, at: i64) -> Result<StepAction, ApiError> {
    let action = v["action"].as_str().unwrap_or("");
    let reason = || {
        field(app, v, "reason").ok_or_else(|| {
            bad(
                "reason_required",
                "Nenn den Grund, zum Beispiel `botctl step fail 2 \"<Grund>\"`.",
            )
        })
    };
    let has_proof = !v["proof"].is_null();
    if has_proof && action != "done" {
        return Err(bad("action_invalid", "Einen Beleg gibt es nur bei `done`."));
    }
    match action {
        "start" => Ok(StepAction::Start),
        "done" if !has_proof => Ok(StepAction::Done(None)),
        "done" => {
            let kind = v["proof"]["kind"]
                .as_str()
                .and_then(|k| k.parse::<ProofKind>().ok())
                .ok_or_else(|| bad("proof_kind_invalid", "Diese Art Beleg gibt es nicht."))?;
            let value = field(app, &v["proof"], "value")
                .ok_or_else(|| bad("step_invalid", "Der Beleg braucht einen Wert."))?;
            let proof = spec::proof_from_flag(kind, &value, at)
                .map_err(|why| bad("proof_kind_invalid", why))?;
            Ok(StepAction::Done(Some(proof)))
        }
        "fail" => Ok(StepAction::Fail(reason()?)),
        "skip" => Ok(StepAction::Skip(reason()?)),
        _ => Err(bad(
            "action_invalid",
            "Erlaubt sind start, done, fail und skip.",
        )),
    }
}

/// The body of `POST /mission/finish` as an outcome.
fn parse_outcome(app: &crate::runner::App, v: &Value) -> Result<Outcome, ApiError> {
    let reason = || {
        field(app, v, "reason").ok_or_else(|| {
            bad(
                "reason_required",
                "Nenn den Grund: `botctl finish --failed \"<Grund>\"`.",
            )
        })
    };
    match v["outcome"].as_str().unwrap_or("done") {
        "done" => Ok(Outcome::Done),
        "failed" => Ok(Outcome::Failed(reason()?)),
        "cancelled" => Ok(Outcome::Cancelled(reason()?)),
        _ => Err(bad(
            "action_invalid",
            "Erlaubt sind done, failed und cancelled.",
        )),
    }
}

fn plan_text_of(app: &crate::runner::App, m: &MissionWithSteps) -> String {
    text::plan_text(m, &app.bot_names(), now())
}

async fn show(State(app): State<AppState>, Extension(Caller(me)): Extension<Caller>) -> Res {
    let mission = app.turn_mission(&me).map_err(|e| mission_error(e, None))?;
    let text = match &mission {
        Some(m) => plan_text_of(&app, m),
        None => "In diesem Chat läuft kein Auftrag. Leg ihn mit `botctl plan` an.".to_string(),
    };
    Ok(Json(json!({"mission": mission, "text": text})))
}

async fn plan(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let request = parse_plan(&app, &v)?;
    let m = app
        .plan_mission(&me, request)
        .map_err(|e| mission_error(e, None))?;
    Ok(Json(json!({"mission": m, "text": plan_text_of(&app, &m)})))
}

async fn add_step(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let step = parse_spec(&app, v["step"].as_str().unwrap_or(""))?;
    let (m, step) = app
        .add_mission_step(&me, step)
        .map_err(|e| mission_error(e, None))?;
    Ok(Json(
        json!({"mission": m, "step": step, "text": plan_text_of(&app, &m)}),
    ))
}

async fn move_step(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Path(position): Path<i64>,
    Json(v): Json<Value>,
) -> Res {
    let position = parse_position(position)?;
    let action = parse_action(&app, &v, now())?;
    let (m, step) = app
        .move_mission_step(&me, position, action)
        .map_err(|e| mission_error(e, Some(position)))?;
    Ok(Json(
        json!({"mission": m, "step": step, "text": plan_text_of(&app, &m)}),
    ))
}

async fn finish(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let outcome = parse_outcome(&app, &v)?;
    let m = app
        .end_mission(&me, outcome)
        .map_err(|e| mission_error(e, None))?;
    Ok(Json(json!({"mission": m, "text": plan_text_of(&app, &m)})))
}

/// The step number of an `ask` body: absent or null is `None`; below 1 or no number is refused.
pub fn ask_step(v: &Value) -> Result<Option<i64>, ApiError> {
    match &v["step"] {
        Value::Null => Ok(None),
        n => match n.as_i64() {
            Some(n) if n >= 1 => Ok(Some(n)),
            _ => Err(bad("step_invalid", "Schritte zählen ab 1.")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::Missing;
    use crate::runner::test_app;

    fn status(e: &ApiError) -> (u16, &'static str) {
        (e.status.as_u16(), e.code)
    }

    #[test]
    fn every_store_reason_has_a_german_text() {
        let source = include_str!("mission/store.rs");
        let source = &source[..source.rfind("#[cfg(test)]").unwrap_or(source.len())];
        let mut reasons: Vec<String> = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find("Invalid(") {
            rest = &rest[at + "Invalid(".len()..];
            let body = rest.trim_start();
            if body.starts_with('"') {
                reasons.push(first_literal(body).unwrap().to_string());
            } else if body.starts_with("match") {
                let end = body.find("}))").expect("the match ends with `}))`");
                let mut arms = &body[..end];
                while let Some(lit) = first_literal(arms) {
                    reasons.push(lit.to_string());
                    let skip = arms.find('"').unwrap() + lit.len() + 2;
                    arms = &arms[skip..];
                }
            }
        }
        assert!(reasons.len() >= 15, "found only {reasons:?}");
        let fallback = invalid_de("no such reason");
        for reason in &reasons {
            // Same as the literal in source, so the lookup key is the compiled string.
            let leaked: &'static str = Box::leak(reason.clone().into_boxed_str());
            assert_ne!(
                invalid_de(leaked),
                fallback,
                "no German text for {reason:?}"
            );
        }
    }

    /// The contents of the first string literal of `text` (no escapes in these reasons).
    fn first_literal(text: &str) -> Option<&str> {
        let start = text.find('"')? + 1;
        let len = text[start..].find('"')?;
        Some(&text[start..start + len])
    }

    #[test]
    fn error_table_status_and_code() {
        let step = Some(2);
        let cases: Vec<(MissionCallError, Option<i64>, (u16, &str))> = vec![
            (MissionCallError::NotHere, None, (403, "mission_not_here")),
            (MissionCallError::NoMission, None, (409, "no_mission")),
            (MissionCallError::NoPlan, None, (409, "no_plan")),
            (
                MissionCallError::PlanExists { id: 4, revision: 1 },
                None,
                (409, "plan_exists"),
            ),
            (
                MissionCallError::DoneWhenRequired,
                None,
                (400, "done_when_required"),
            ),
            (MissionError::NotFound.into(), step, (404, "step_not_found")),
            (MissionError::NotFound.into(), None, (409, "no_mission")),
            (
                MissionError::WrongState {
                    current: "done",
                    wanted: "running",
                }
                .into(),
                step,
                (409, "step_state"),
            ),
            (
                MissionError::WrongState {
                    current: "done",
                    wanted: "running",
                }
                .into(),
                None,
                (409, "mission_state"),
            ),
            (
                MissionError::StaleRevision { current: 3 }.into(),
                None,
                (409, "stale_plan"),
            ),
            (
                MissionError::Invalid("The note is empty").into(),
                None,
                (400, "mission_invalid"),
            ),
            (
                MissionError::GateOpen(vec![Missing::NoSteps]).into(),
                None,
                (409, "mission_open"),
            ),
        ];
        for (error, step, expected) in cases {
            let label = format!("{error:?}");
            assert_eq!(status(&mission_error(error, step)), expected, "{label}");
        }
    }

    #[test]
    fn error_texts_are_german_and_name_the_details() {
        let e = mission_error(
            MissionError::WrongState {
                current: "done",
                wanted: "running",
            }
            .into(),
            Some(2),
        );
        assert_eq!(
            e.error,
            "Schritt 2 ist schon erledigt; das geht von dort nicht."
        );
        let e = mission_error(MissionError::StaleRevision { current: 3 }.into(), None);
        assert!(e.error.contains("Revision 3"), "{}", e.error);
        let e = mission_error(MissionCallError::PlanExists { id: 7, revision: 2 }, None);
        assert!(e.error.contains("Auftrag #7") && e.error.contains("--new"));
        let e = mission_error(
            MissionError::GateOpen(vec![
                Missing::NoSteps,
                Missing::StepOpen {
                    position: 2,
                    title: "Zweiter".into(),
                },
            ])
            .into(),
            None,
        );
        assert!(e.error.starts_with("Noch nicht fertig: "), "{}", e.error);
        assert!(
            e.error.contains("; ") && e.error.contains("Schritt 2"),
            "{}",
            e.error
        );
        let e = mission_error(MissionError::NotFound.into(), Some(9));
        assert!(e.error.starts_with("Schritt 9 gibt es"), "{}", e.error);
    }

    #[test]
    fn action_body_is_checked() {
        let app = test_app();
        let at = 5;
        let parse = |v: Value| parse_action(&app, &v, at);
        assert_eq!(
            parse(json!({"action": "start"})).unwrap(),
            StepAction::Start
        );
        assert_eq!(
            parse(json!({"action": "done"})).unwrap(),
            StepAction::Done(None)
        );
        assert_eq!(
            parse(json!({"action": "fail", "reason": " kaputt "})).unwrap(),
            StepAction::Fail("kaputt".into())
        );
        let unknown = parse(json!({"action": "explode"})).unwrap_err();
        assert_eq!(status(&unknown), (400, "action_invalid"));
        assert_eq!(
            status(&parse(json!({})).unwrap_err()),
            (400, "action_invalid")
        );
        let no_reason = parse(json!({"action": "skip"})).unwrap_err();
        assert_eq!(status(&no_reason), (400, "reason_required"));
        let conflict =
            parse(json!({"action": "start", "proof": {"kind": "text", "value": "x"}})).unwrap_err();
        assert_eq!(status(&conflict), (400, "action_invalid"));
        let kind =
            parse(json!({"action": "done", "proof": {"kind": "nope", "value": "x"}})).unwrap_err();
        assert_eq!(status(&kind), (400, "proof_kind_invalid"));
        let empty =
            parse(json!({"action": "done", "proof": {"kind": "text", "value": " "}})).unwrap_err();
        assert_eq!(status(&empty), (400, "step_invalid"));
    }

    #[test]
    fn plan_body_is_checked() {
        let app = test_app();
        let none = parse_plan(&app, &json!({"goal": "g", "steps": []})).unwrap_err();
        assert_eq!(status(&none), (400, "steps_required"));
        let blank = parse_plan(&app, &json!({"steps": ["  "]})).unwrap_err();
        assert_eq!(status(&blank), (400, "step_invalid"));
        let both = parse_plan(
            &app,
            &json!({"steps": ["a"], "revise": "weil", "new": true}),
        )
        .unwrap_err();
        assert_eq!(status(&both), (400, "mission_invalid"));
        let no_reason = parse_plan(&app, &json!({"steps": ["a"], "revise": " "})).unwrap_err();
        assert_eq!(status(&no_reason), (400, "reason_required"));
        let ok = parse_plan(
            &app,
            &json!({"goal": " Ziel ", "doneWhen": "fertig", "steps": ["a"], "title": "T"}),
        )
        .unwrap();
        assert_eq!(ok.goal, "Ziel");
        assert_eq!(ok.done_when, "fertig");
        assert_eq!(ok.title.as_deref(), Some("T"));
        assert_eq!(ok.steps.len(), 1);
        assert!(!ok.new && ok.revise.is_none());
    }

    #[test]
    fn spec_errors_map_to_codes() {
        use spec::SpecError;
        assert_eq!(status(&spec_error(SpecError::Empty)), (400, "step_invalid"));
        assert_eq!(status(&spec_error(SpecError::Twice)), (400, "step_invalid"));
        assert_eq!(
            status(&spec_error(SpecError::UnknownOrbi("x".into()))),
            (400, "unknown_orbi")
        );
        assert_eq!(
            status(&spec_error(SpecError::KindNotAllowed("delegation".into()))),
            (400, "proof_kind_invalid")
        );
        let message = |kind: &str| spec_error(SpecError::KindNotAllowed(kind.into())).error;
        assert_eq!(
            message("x"),
            "Unbekannte Beleg-Art „x“. Erlaubt: file, url, text, command, screenshot, delegation."
        );
        assert_eq!(
            message("user_confirmed"),
            "Diese Art Beleg setzt nur der Server."
        );
    }

    #[test]
    fn ask_step_accepts_only_positive_numbers() {
        assert_eq!(ask_step(&json!({})).unwrap(), None);
        assert_eq!(ask_step(&json!({"step": null})).unwrap(), None);
        assert_eq!(ask_step(&json!({"step": 2})).unwrap(), Some(2));
        for bad in [
            json!({"step": 0}),
            json!({"step": "2"}),
            json!({"step": -1}),
        ] {
            assert_eq!(status(&ask_step(&bad).unwrap_err()), (400, "step_invalid"));
        }
    }

    #[test]
    fn outcome_body_is_checked() {
        let app = test_app();
        assert_eq!(parse_outcome(&app, &json!({})).unwrap(), Outcome::Done);
        assert_eq!(
            parse_outcome(&app, &json!({"outcome": "failed", "reason": "x"})).unwrap(),
            Outcome::Failed("x".into())
        );
        let e = parse_outcome(&app, &json!({"outcome": "cancelled"})).unwrap_err();
        assert_eq!(status(&e), (400, "reason_required"));
        let e = parse_outcome(&app, &json!({"outcome": "x"})).unwrap_err();
        assert_eq!(status(&e), (400, "action_invalid"));
    }
}
