//! The routes of the learning track (step 7, ADR 29): teach a task on the live screen, 1Password
//! logins, memory import. User routes sit in `user_routes()` (every one has a class in
//! `app_bridge.rs`); the Orbi's own routes (`botctl teach`, `botctl skill draft`,
//! `botctl memory import`, `botctl onepassword connect`) sit in `orbi_routes()`.

use crate::approvals::{Risk, RiskReason};
use crate::error::ApiError;
use crate::onepassword::{OpLogin, TOKEN_SECRET};
use crate::{AppState, BOTCTL_WAIT, Caller, Res, skills, teach};
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

/// The user's routes, merged into `/api`.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route("/bots/{id}/teach", post(user_teach))
        .route(
            "/onepassword",
            get(onepassword_status)
                .put(onepassword_save)
                .delete(onepassword_remove),
        )
        .route("/memory/import/prompt", get(memory_prompt))
        .route("/memory/import/parse", post(memory_parse))
        .route("/memory/import", post(memory_import))
}

/// The Orbi's routes, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    Router::new()
        .route("/teach", post(orbi_teach))
        .route("/skills/draft", post(skill_draft))
        .route("/memory/import", post(orbi_memory_import))
        .route("/memory/import/prompt", get(memory_prompt))
        .route("/onepassword/connect", post(onepassword_connect))
}

fn text_of(v: &Value, key: &str, max: usize) -> Result<String, ApiError> {
    crate::text_field(v, key, max)
}

// ---------------------------------------------------------------- teach

/// `POST /api/bots/{id}/teach {on, task}`: the user starts or ends teaching an Orbi.
async fn user_teach(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> Res {
    crate::need_bot(&app, &id)?;
    teach_request(&app, &id, &v).await
}

/// `botctl teach "<task>"`: the Orbi asks the user to show it something.
async fn orbi_teach(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    app.mark_card(&me);
    teach_request(&app, &me, &json!({ "on": true, "task": v["task"] })).await
}

async fn teach_request(app: &AppState, id: &str, v: &Value) -> Res {
    if v["on"].as_bool() == Some(false) {
        return match teach::recording_of(id) {
            Some(recording) => {
                let (app, id) = (app.clone(), id.to_string());
                tokio::task::spawn_blocking(move || teach::finish(&app, &id, &recording, false))
                    .await
                    .map_err(crate::internal)?;
                Ok(Json(json!({ "ok": true, "on": false })))
            }
            None => Ok(Json(json!({ "ok": true, "on": false, "active": false }))),
        };
    }
    let task = v["task"]
        .as_str()
        .map(str::trim)
        .filter(|task| !task.is_empty())
        .unwrap_or("Aufgabe ohne Namen");
    teach::start(app, id, task).await.map(Json)
}

// ---------------------------------------------------------------- skills

/// `botctl skill draft --json F`: the Orbi's draft of a skill, built from what the user showed.
/// `{name, title?, description, inputs?: [name], steps: [{intent, hint?, check}], recording?}`.
async fn skill_draft(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let mut skill = skill_from_draft(&v)?;
    // What the user typed in front of the Orbi's browser must never end up in the library.
    if app.vault.mask(&skill.body) != skill.body
        || app.vault.mask(&skill.description) != skill.description
    {
        return Err(ApiError::bad(
            "skill_invalid",
            "Die Fähigkeit enthält einen geheimen Wert. Schreib ihn nie in einen Schritt; nutze `botctl browser login <eintrag>`.",
        ));
    }
    let dir = app.skills_dir();
    // The Orbi made the short name from the user's words and left the words out: take them back
    // from their message.
    if skill.title.is_none()
        && !app.in_other_chat(&me)
        && skills::load(&dir, &skill.name).is_none_or(|old| old.title.is_none())
        && let Some(message) = app.db.last_message(&me, "user")
    {
        skill.title = skills::title_in(&message.text, &skill.name);
    }
    crate::skill_gate(&app, &me, &skill).await?;
    // The same card an overwrite through `botctl app POST /skills` needs (app_bridge `for_body`).
    if skills::load(&dir, &skill.name).is_some() {
        let risk = Risk::Ask {
            reason: RiskReason::Delete,
            kind: "approve".into(),
            text: crate::app_bridge::card_sentence(
                "POST",
                "/skills",
                Some(&skill.name),
                b"",
                crate::settings::is_german(&app.settings()),
            )
            .unwrap_or_else(|| crate::app_bridge::SKILL_OVERWRITE_TEXT.into()),
            detail: Some(format!(
                "Skill „{}“. Die alte Fassung geht verloren.",
                skill.name
            )),
        };
        match app
            .approval_with(
                &me,
                &risk,
                app.cfg.approval_timeout.min(BOTCTL_WAIT),
                json!({
                    "overwrite": true,
                    (crate::approval_review::ACTION): { "skill": skill.name, "description": skill.description, "body": skill.body },
                }),
            )
            .await
        {
            Some(true) => {}
            Some(false) => {
                // The decision is made: what the user showed is not needed any more.
                if let Some(recording) = v["recording"].as_str() {
                    teach::delete_recording(&app.cfg.data_dir, &me, recording);
                }
                return Ok(Json(crate::denied_reply(
                    "Abgelehnt. Die bestehende Fähigkeit bleibt, wie sie ist.",
                )));
            }
            None => return Ok(Json(crate::pending_reply())),
        }
    }
    skills::save(&dir, &skill)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("skill: {e}")))?;
    app.changed("skills");
    if let Some(recording) = v["recording"].as_str() {
        teach::delete_recording(&app.cfg.data_dir, &me, recording);
    }
    if !app.in_other_chat(&me) {
        app.add_card(
            &me,
            json!({"kind":"line", "icon":"spark", "title":"Fähigkeit gelernt", "text": skill.title.as_deref().unwrap_or(&skill.name)}),
        )
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(Json(
        json!({ "ok": true, "name": skill.name, "saved": true }),
    ))
}

/// Checks a draft and writes the skill text: numbered steps, each with its intent, a hint and a
/// "Prüf:" line, `{{platzhalter}}` for the inputs.
pub fn skill_from_draft(v: &Value) -> Result<skills::Skill, ApiError> {
    let invalid = |message: String| ApiError::bad("skill_invalid", message);
    let name = text_of(v, "name", 40)?;
    let title = text_of(v, "title", 60).ok();
    if !skills::valid_name(&name) {
        return Err(invalid(
            "Der Name hat 1 bis 40 Kleinbuchstaben, Ziffern oder Bindestriche.".into(),
        ));
    }
    let description = text_of(v, "description", 300)
        .map_err(|_| invalid("description fehlt: ein Satz, wann der Skill passt.".into()))?;
    let steps = v["steps"]
        .as_array()
        .filter(|steps| (1..=30).contains(&steps.len()))
        .ok_or_else(|| invalid("steps braucht 1 bis 30 Schritte.".into()))?;
    let mut body = String::new();
    let mut inputs = Vec::new();
    for item in v["inputs"].as_array().into_iter().flatten() {
        let input = item.as_str().unwrap_or_default();
        if input.is_empty()
            || input.len() > 40
            || !input
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(invalid(format!(
                "Die Eingabe „{input}“ ist kein Platzhalter-Name (Kleinbuchstaben, Ziffern, - und _)."
            )));
        }
        inputs.push(format!("{{{{{input}}}}}"));
    }
    body.push_str(&format!("Aufgabe: {description}\n"));
    if !inputs.is_empty() {
        body.push_str(&format!("Eingaben: {}\n", inputs.join(", ")));
    }
    body.push('\n');
    for (number, step) in steps.iter().enumerate() {
        let field = |key: &str, max: usize| -> Option<String> {
            step[key]
                .as_str()
                .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|text| !text.is_empty())
                .map(|text| text.chars().take(max).collect())
        };
        let n = number + 1;
        let intent = field("intent", 200)
            .ok_or_else(|| invalid(format!("Schritt {n}: intent fehlt (was passiert hier).")))?;
        let check = field("check", 200).ok_or_else(|| {
            invalid(format!(
                "Schritt {n}: check fehlt (woran du erkennst, dass es geklappt hat)."
            ))
        })?;
        body.push_str(&format!("{n}. {intent}\n"));
        if let Some(hint) = field("hint", 300) {
            body.push_str(&format!("   Hinweis: {hint}\n"));
        }
        body.push_str(&format!("   Prüf: {check}\n"));
    }
    Ok(skills::Skill {
        name,
        title,
        description,
        body: body.trim_end().to_string(),
    })
}

// ---------------------------------------------------------------- 1Password

/// `GET /api/onepassword`: is 1Password connected (no titles, no values).
async fn onepassword_status(State(app): State<AppState>) -> Res {
    let state = tokio::task::spawn_blocking(move || app.onepassword_state())
        .await
        .map_err(crate::internal)?;
    Ok(Json(state.to_json()))
}

/// `PUT /api/onepassword {token}`: saves the service account token under the reserved name.
async fn onepassword_save(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let token = text_of(&v, "token", 2_000)?;
    tokio::task::spawn_blocking(move || {
        let id = app
            .db
            .vault_entry_by_name(TOKEN_SECRET)
            .map(|entry| entry.id);
        app.vault
            .save(
                &app.db,
                id.as_deref(),
                TOKEN_SECRET,
                "api_key",
                &json!({ "value": token }),
            )
            .map_err(|e| ApiError::bad("onepassword_invalid", e))?;
        app.changed("vault");
        Ok::<_, ApiError>(Json(app.onepassword_state().to_json()))
    })
    .await
    .map_err(crate::internal)?
}

/// `DELETE /api/onepassword`: forgets the token.
async fn onepassword_remove(State(app): State<AppState>) -> Res {
    if let Some(entry) = app.db.vault_entry_by_name(TOKEN_SECRET) {
        app.vault.delete(&app.db, &entry.id).map_err(crate::bad)?;
        app.changed("vault");
    }
    Ok(Json(json!({ "ok": true })))
}

/// `botctl onepassword connect`: the existing connect card for `1password` (it opens the page
/// that explains service accounts) and the secure form for the token.
async fn onepassword_connect(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
) -> Res {
    if app.in_other_chat(&me) {
        return Ok(Json(json!({
            "ok": true,
            "shown": false,
            "message": "Die Karten gibt es nur im Einzelchat. Bitte darum dort."
        })));
    }
    let state = {
        let app = app.clone();
        tokio::task::spawn_blocking(move || app.onepassword_state())
            .await
            .map_err(crate::internal)?
    };
    if state.connected() {
        return Ok(Json(json!({
            "ok": true,
            "shown": false,
            "message": "1Password ist schon verbunden. Nutze `botctl browser login <titel> --url <seite>`."
        })));
    }
    // A token is saved, the program is not there: a new token would not help.
    if state == crate::onepassword::OpState::NoProgram {
        if let Err(error) = app.add_card(
            &me,
            json!({"kind":"line", "icon":"alert", "title":"1Password", "text":"Programm 1Password fehlt auf dem Server"}),
        ) {
            return Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            ));
        }
        return Ok(Json(json!({
            "ok": true,
            "shown": false,
            "message": "Das Programm 1Password (op) fehlt auf dem Server. Das kann nur der Maintainer ändern; ein neuer Schlüssel hilft nicht."
        })));
    }
    app.mark_card(&me);
    let form = app
        .onepassword_connect_cards(&me)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({
        "ok": true,
        "shown": true,
        "messageId": form,
        "message": "Karten gezeigt: 1Password verbinden und der Eintrag für das Service-Konto. Beende deinen Turn und warte."
    })))
}

/// The login in 1Password: the card first (reason `geheimnis`, no "Immer erlauben", D14), then
/// the values go into the Orbi's browser. Called by `orbi_browser_login` in `main.rs`.
pub async fn onepassword_login(
    app: &AppState,
    me: &str,
    found: OpLogin,
    url: Option<String>,
) -> Res {
    let risk = Risk::Ask {
        reason: RiskReason::Credentials,
        // A website the entry does not name: a card in every mode, like a foreign vault login.
        kind: match crate::onepassword::site_matches(&found.site, &found.hosts) {
            true => format!("1password:{}", found.title),
            false => format!(
                "{}1password:{}",
                crate::approvals::FOREIGN_LOGIN_KIND,
                found.title
            ),
        },
        text: found.card_text(),
        detail: Some(format!("Eintrag „{}“ in 1Password", found.title)),
    };
    // The user allowed this very card after the Orbi had stopped waiting: that "Erlauben" is
    // good for exactly one fill, so they are not asked twice.
    // Two entries may carry one title: the item itself is what the card asks about.
    let whole = json!({ "1password": found.item_id, "vault": found.vault_id, "site": found.site, "url": url });
    let decision = if let Some(id) = late_allowance(app, me, &risk, &whole) {
        used_allowances().insert(id);
        Some(true)
    } else {
        app.approval_with(
            me,
            &risk,
            app.cfg.approval_timeout.min(BOTCTL_WAIT),
            json!({ "source": "1password", (crate::approval_review::ACTION): whole }),
        )
        .await
    };
    match decision {
        Some(true) => {
            let (app, me) = (app.clone(), me.to_string());
            let url = url.unwrap_or_else(|| found.site.clone());
            tokio::task::spawn_blocking(move || app.onepassword_login(&me, &found, &url))
                .await
                .map_err(crate::internal)?
                .map(Json)
                .map_err(crate::bad)
        }
        Some(false) => Ok(Json(crate::denied_reply(
            "Abgelehnt. Trag diesen Login nicht ein und nutze ihn nicht auf anderem Weg.",
        ))),
        None => Ok(Json(crate::pending_reply())),
    }
}

/// Approvals whose "Erlauben" already paid for one fill.
fn used_allowances() -> std::sync::MutexGuard<'static, std::collections::HashSet<i64>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<i64>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// The id of an allowed 1Password card for exactly this login that the Orbi was woken with
/// ("Freigabe N (…) wurde erlaubt") and that has not paid for a fill yet.
fn late_allowance(app: &AppState, me: &str, risk: &Risk, whole: &Value) -> Option<i64> {
    let Risk::Ask { kind, .. } = risk else {
        return None;
    };
    if app.run_origin(me).as_deref() != Some("event") {
        return None;
    }
    let request = app.current_request(me)?;
    let (id, _) = request.strip_prefix("Freigabe ")?.split_once(" (")?;
    let id: i64 = id.parse().ok()?;
    let approval = app.db.approval(id)?;
    let fresh = approval
        .decided_at
        .is_some_and(|at| crate::db::now() - at < 15 * 60 * 1000);
    (approval.bot_id == me
        && approval.status == "allowed"
        && approval.kind == *kind
        && app.db.approval_fingerprint(id) == app.card_fingerprint(me, risk, whole).ok()
        && fresh
        && !used_allowances().contains(&id))
    .then_some(id)
}

// ---------------------------------------------------------------- memory import

fn pasted(v: &Value) -> Res<String> {
    text_of(v, "text", 100_000)
}

/// `GET /api/memory/import/prompt`: the sentence the user sends to the other assistant.
async fn memory_prompt() -> Json<Value> {
    Json(json!({ "prompt": crate::memory_import::IMPORT_PROMPT.trim() }))
}

/// `POST /api/memory/import/parse {text}`: what an import would do, nothing is written.
async fn memory_parse(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let text = pasted(&v)?;
    let done = app.memory_preview(&text)?;
    let lines: Vec<Value> = done
        .added
        .iter()
        .map(|line| json!({ "text": line, "known": false }))
        .chain(
            done.known
                .iter()
                .map(|line| json!({ "text": line, "known": true })),
        )
        .collect();
    Ok(Json(json!({
        "lines": lines,
        "new": done.added.len(),
        "known": done.known.len(),
    })))
}

/// `POST /api/memory/import {text}`: appends the new lines to the shared `USER.md`.
async fn memory_import(State(app): State<AppState>, Json(v): Json<Value>) -> Res {
    let text = pasted(&v)?;
    let done = app.memory_import(&text)?;
    Ok(Json(
        json!({ "added": done.added.len(), "known": done.known.len() }),
    ))
}

/// `botctl memory import`: the same for an Orbi; the chat gets one status line.
async fn orbi_memory_import(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let text = pasted(&v)?;
    let done = app.memory_import(&text)?;
    let added = done.added.len();
    if added > 0 && !app.in_other_chat(&me) {
        let words = if added == 1 {
            "1 neuer Eintrag".to_string()
        } else {
            format!("{added} neue Einträge")
        };
        let _ = app.add_card(
            &me,
            json!({"kind":"line", "icon":"bookmark", "title":"Gedächtnis", "text": words}),
        );
    }
    Ok(Json(json!({
        "ok": true,
        "added": added,
        "known": done.known.len(),
        "knownLines": done.known,
        "message": format!("Gemerkt: {added} neue Dinge, {} kanntest du schon.", done.known.len()),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teach_route_is_bridge_never() {
        use crate::app_bridge::{Access, classify};
        let (pattern, access) = classify("POST", "/bots/abc/teach").expect("a class");
        assert_eq!(pattern, "/bots/{id}/teach");
        assert!(matches!(access, Access::Never(_)), "{access:?}");
        // The secrets class for the token, free status, a card for the shared memory.
        assert!(matches!(
            classify("PUT", "/onepassword").unwrap().1,
            Access::Never(_)
        ));
        assert!(matches!(
            classify("DELETE", "/onepassword").unwrap().1,
            Access::Never(_)
        ));
        assert_eq!(classify("GET", "/onepassword").unwrap().1, Access::Free);
        assert_eq!(
            classify("POST", "/memory/import/parse").unwrap().1,
            Access::Free
        );
        assert!(matches!(
            classify("POST", "/memory/import").unwrap().1,
            Access::Card(RiskReason::Permanent, "Gemeinsames Gedächtnis ändern")
        ));
    }

    #[tokio::test]
    async fn a_skill_saved_from_the_chat_keeps_the_name_the_user_typed() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.run_for_test(&bot.id);
        let draft = async |asked: &str, v: Value| {
            app.db
                .add_message(&bot.id, "user", asked, None, false, None)
                .unwrap();
            let name = skill_draft(
                State(app.clone()),
                Extension(Caller(bot.id.clone())),
                Json(v),
            )
            .await
            .map_err(|e| e.error)
            .unwrap()
            .0["name"]
                .as_str()
                .unwrap()
                .to_string();
            let stored = skills::load(&app.skills_dir(), &name).unwrap();
            (name, stored.title)
        };
        let of = |name: &str| json!({"name": name, "description": "d", "steps": [{"intent":"a","check":"b"}]});
        // The Orbi made the short name itself: the words stand in the user's message.
        assert_eq!(
            draft(
                "Speicher das als Skill „Packliste schreiben“.",
                of("packliste-schreiben")
            )
            .await,
            (
                "packliste-schreiben".into(),
                Some("Packliste schreiben".into())
            )
        );
        // Umlauts spell the same short name.
        assert_eq!(
            draft(
                "Merk dir die Prüfung für Ärzte!",
                of("pruefung-fuer-aerzte")
            )
            .await
            .1
            .as_deref(),
            Some("Prüfung für Ärzte")
        );
        let mut titled = of("wochenplan");
        titled["title"] = json!("Mein Wochenplan!");
        assert_eq!(
            draft("ok", titled).await.1.as_deref(),
            Some("Mein Wochenplan!")
        );
        // Words nobody typed give no title.
        assert_eq!(draft("Lern das", of("morgen-routine")).await.1, None);
    }

    #[test]
    fn a_skill_draft_becomes_numbered_steps_with_a_check_line() {
        let skill = skill_from_draft(&json!({
            "name": "stadtwerke-rechnung",
            "description": "Holt die aktuelle Rechnung bei den Stadtwerken.",
            "inputs": ["monat"],
            "steps": [
                {"intent": "Anmelden", "hint": "botctl browser login stadtwerke --url https://stadtwerke.example", "check": "URL enthält /konto"},
                {"intent": "Rechnung {{monat}} öffnen", "check": "Text „Rechnung“ sichtbar"}
            ]
        }))
        .unwrap();
        assert_eq!(skill.name, "stadtwerke-rechnung");
        assert!(skill.body.contains("Eingaben: {{monat}}"));
        assert!(
            skill
                .body
                .contains("1. Anmelden\n   Hinweis: botctl browser login stadtwerke")
        );
        assert!(skill.body.contains("   Prüf: URL enthält /konto"));
        assert!(
            skill
                .body
                .contains("2. Rechnung {{monat}} öffnen\n   Prüf: Text „Rechnung“ sichtbar")
        );
        for bad in [
            json!({"name": "Falsch Name", "description": "d", "steps": [{"intent":"a","check":"b"}]}),
            json!({"name": "ok", "description": "d", "steps": []}),
            json!({"name": "ok", "description": "d", "steps": [{"intent":"a"}]}),
            json!({"name": "ok", "description": "d", "steps": [{"check":"b"}]}),
            json!({"name": "ok", "steps": [{"intent":"a","check":"b"}]}),
            json!({"name": "ok", "description": "d", "inputs": ["Gross"], "steps": [{"intent":"a","check":"b"}]}),
        ] {
            let error = skill_from_draft(&bad).err().expect("refused");
            assert!(
                ["skill_invalid", "bad_request"].contains(&error.code),
                "{error:?}"
            );
        }
    }

    #[test]
    fn the_1password_card_never_offers_always_allow_and_no_rule_waives_it() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        // An "always allow" rule for logins and the user's own words in the request.
        app.db
            .add_approval_rule("geheimnis", "allow", None, None)
            .unwrap();
        let login = OpLogin {
            title: "otto.de".into(),
            vault: "OrbitBot".into(),
            item_id: "otto.de".into(),
            vault_id: "OrbitBot".into(),
            site: "https://www.otto.de".into(),
            hosts: vec!["www.otto.de".into()],
        };
        let risk = Risk::Ask {
            reason: RiskReason::Credentials,
            kind: format!("1password:{}", login.title),
            text: login.card_text(),
            detail: None,
        };
        assert!(
            app.allowed_without_card(&bot.id, &risk, "Melde dich bei otto.de an")
                .is_none()
        );
        // The same rule does waive an ordinary login card.
        let ordinary = Risk::Ask {
            reason: RiskReason::Credentials,
            kind: "login".into(),
            text: "Login auf otto.de".into(),
            detail: None,
        };
        assert!(app.allowed_without_card(&bot.id, &ordinary, "").is_some());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_login_card_has_always_allow_off_and_expires_with_no_rule() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        // In "Auto" a login on its own website goes through.
        let ask = crate::db::BotPatch {
            approval_mode: Some(crate::approval_review::ApprovalMode::Ask),
            ..Default::default()
        };
        app.db.update_bot(&bot.id, ask).unwrap();
        let login = OpLogin {
            title: "otto.de".into(),
            vault: "OrbitBot".into(),
            item_id: "otto.de".into(),
            vault_id: "OrbitBot".into(),
            site: "https://www.otto.de".into(),
            hosts: vec!["www.otto.de".into()],
        };
        let asking = {
            let (app, id, login) = (app.clone(), bot.id.clone(), login.clone());
            tokio::spawn(async move {
                onepassword_login(&app, &id, login, Some("https://www.otto.de/login".into())).await
            })
        };
        let mut card = None;
        for _ in 0..200 {
            card = app
                .db
                .messages_page(&bot.id, None, 20, None)
                .into_iter()
                .filter_map(|m| m.card)
                .find(|c| c["kind"] == "approval");
            if card.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let card = card.expect("an approval card");
        assert_eq!(card["reason"], "geheimnis");
        assert_eq!(card["alwaysAllow"], false);
        assert_eq!(
            card["text"],
            "Meldet sich bei www.otto.de mit deinem Login aus 1Password an."
        );
        let pending = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(pending.len(), 1);
        assert!(!pending[0].always_allow);
        // Deny: the Orbi hears no, nothing is read.
        app.decide(pending[0].id, "denied").unwrap();
        let answer = asking.await.unwrap().ok().unwrap();
        assert_eq!(answer.0["status"], "denied");
    }
}
