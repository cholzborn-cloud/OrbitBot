//! The routes of the batch approval card (ADR 34): `botctl approve --all` and the user's click.
//! Each item is judged here, by the server, with the same checks as the route that will run it.

use crate::approval_batch::{Action, BatchError, Files, NewBatch, NewItem};
use crate::approvals::{self, Risk, RiskReason};
use crate::db::{Approval, Report};
use crate::error::ApiError;
use crate::{
    AppState, BOTCTL_WAIT, Caller, DENIED, PENDING, Res, apply_answer, classify_call, mac,
    names_real_folder, need_bot, need_mac, needs_why, outbound, overwrite_risk, question_card,
    refuse_own_app, text_field,
};
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

/// At most this many items and this many questions, as `approval_batch` allows.
const MOST: usize = crate::approval_batch::MAX_ITEMS;

/// One item as it came in, owned, so its `Action` can borrow from it.
enum Owned {
    Mac {
        command: String,
        cwd: Option<String>,
    },
    Shell {
        command: String,
        cwd: Option<String>,
        files: Option<Files>,
    },
    Push {
        path: String,
    },
    Plugin {
        tool: String,
        account: Option<String>,
        arguments: Value,
    },
    Send {
        draft: Value,
    },
    Approve {
        reason: RiskReason,
        text: String,
    },
}

impl Owned {
    fn action(&self) -> Action<'_> {
        match self {
            Owned::Mac { command, cwd } => Action::Mac {
                command,
                cwd: cwd.as_deref(),
            },
            Owned::Shell {
                command,
                cwd,
                files,
            } => Action::shell(command, cwd.as_deref(), files.as_ref()),
            Owned::Push { path } => Action::Push { path },
            Owned::Plugin {
                tool,
                account,
                arguments,
            } => Action::Plugin {
                tool,
                account: account.as_deref(),
                arguments,
            },
            Owned::Send { draft } => Action::Send { draft },
            Owned::Approve { reason, text } => Action::Approve {
                reason: *reason,
                text,
            },
        }
    }
}

struct Item {
    /// Its number in the Orbi's list: errors name it, also when others need no approval.
    n: usize,
    owned: Owned,
    risk: Risk,
    why: Option<String>,
    /// What the reviewer sees of it.
    content: String,
    /// It needs no approval: it never goes on the card.
    free: bool,
    /// The name of the connected account it will use.
    account: Option<String>,
}

impl Item {
    /// The words that name it when it is not on the card.
    fn line(&self) -> String {
        match &self.owned {
            Owned::Mac { command, .. } | Owned::Shell { command, .. } => command.clone(),
            Owned::Push { path } => path.clone(),
            Owned::Plugin { tool, .. } => tool.clone(),
            Owned::Send { draft } => format!("Senden an {}", draft["recipients"]),
            Owned::Approve { text, .. } => text.clone(),
        }
    }
}

/// `n` is the item's number in the Orbi's list; 0 when the mistake is in the list as a whole.
fn batch_error(n: usize, error: &BatchError) -> ApiError {
    let text = match n {
        0 => error.to_string(),
        n => format!("Punkt {n}: {error}"),
    };
    ApiError::bad(error.code(), text)
}

/// A plugin argument that names a file to send along.
fn carries_files(arguments: &Value) -> bool {
    arguments.as_object().is_some_and(|object| {
        object.iter().any(|(key, value)| {
            let key = key.to_lowercase();
            let empty = value.is_null()
                || value.as_str().is_some_and(str::is_empty)
                || value.as_array().is_some_and(Vec::is_empty);
            !empty && (key.contains("attachment") || key.contains("file"))
        })
    })
}

/// What the user wrote takes nothing off a card the Orbi asks for: left off, an item was refused
/// later, when the Orbi wrote the command a little differently. Only what never asks and a standing
/// rule leave one out.
const NO_QUOTE: &str = "";

/// Judges one item with the checks of the route that will run it.
async fn prepare(app: &AppState, me: &str, n: usize, v: &Value) -> Res<Item> {
    let bad = |what: &str| ApiError::bad("batch_item", format!("Punkt {n}: {what}"));
    let text_of =
        |key: &str| text_field(v, key, 20_000).map_err(|_| bad(&format!("{key} ist erforderlich")));
    let cwd = match &v["cwd"] {
        Value::Null => None,
        // A hard space stays, so that the check sees it.
        Value::String(cwd) if !cwd.trim().is_empty() => {
            Some(cwd.trim_matches([' ', '\t', '\n']).to_owned())
        }
        _ => return Err(bad("cwd must be a folder path")),
    };
    let mut why = v["why"]
        .as_str()
        .map(str::trim)
        .filter(|why| !why.is_empty())
        .map(str::to_owned);
    let mut content = String::new();
    let mut account_name = None;
    let free;
    let (owned, risk) = if v.get("mac").is_some() {
        let command = text_of("mac")?;
        need_mac(app, me).await?;
        // OrbitBot itself is refused before any card, as on the route that would run it (ADR 35).
        let ports = mac::own_ports(&app.cfg.mac_socket_dir, app.cfg.port).await;
        let folder = cwd.as_deref().unwrap_or_default();
        refuse_own_app(approvals::reaches_orbitbot(
            &format!("{folder}/\n{command}"),
            &ports,
        ))?;
        // The row names the real folder and counts for that one, like the call itself.
        let judged = crate::mac_scripts::judge(app, &command, cwd.as_deref()).await?;
        let (risk, cwd) = (judged.risk.clone(), judged.folder.clone());
        let sent = app.sent_files(me, &risk, &command, None).await;
        let risk = sent.judged(risk, &command);
        let apps = crate::app_rules::apps_in(&command);
        let risk = app.named_app_risk(me, &apps, risk, &command, false);
        let risk = app.after_private(me, &command, risk);
        // A card for many could not bind what a script holds that nobody read: it asks alone.
        if judged.unread_on(risk.clone()) != risk {
            return Err(batch_error(n, &BatchError::Alone));
        }
        // The command as it will run, so that a script changed after the yes is another action.
        let command = judged.command;
        free = app.allowed_without_card(me, &risk, NO_QUOTE).is_some();
        if !free && !sent.is_empty() && !approvals::sends_logins(&risk) {
            return Err(batch_error(n, &BatchError::Alone));
        }
        (Owned::Mac { command, cwd }, risk)
    } else if v.get("shell").is_some() {
        let command = text_of("shell")?;
        // Its item could never be found again, so it would only ask twice.
        let harness = app.db.bot(me).map(|bot| bot.harness).unwrap_or_default();
        if !names_real_folder(&harness) {
            return Err(batch_error(n, &BatchError::Alone));
        }
        // Like the hook that later takes the item: without the announcement for the live line.
        let input =
            approvals::without_announcement(&json!({ "command": command }), &app.pc.botctl());
        let command = input["command"].as_str().unwrap_or(&command).to_string();
        if app.pc.guards_own_app() {
            let ports = mac::own_ports(&app.cfg.mac_socket_dir, app.cfg.port).await;
            let folders = app.mac_folders(me, cwd.as_deref());
            refuse_own_app(approvals::tool_reaches_orbitbot(
                "Bash",
                &input,
                &ports,
                folders.as_ref(),
                &app.pc.botctl(),
            ))?;
        }
        let (risk, folders, _) = classify_call(app, me, "Bash", &input, cwd.as_deref()).await;
        let folder = app.pc.run_workspace(me);
        let folder = cwd.as_deref().unwrap_or(&folder);
        let sent = app.sent_files(me, &risk, &command, Some(folder)).await;
        let risk = sent.judged(risk, &command);
        let apps = crate::app_rules::apps_in(&command);
        let risk = app.named_app_risk(me, &apps, risk, &command, false);
        let risk = app.after_private(me, &command, risk);
        content = format!("{input}{}", sent.for_review());
        why = why.or_else(|| approvals::shell_why(&input));
        let own = match &folders {
            Some(folders) => app.remotes_stay_inside(me, folders).await,
            None => false,
        };
        free = own || app.allowed_without_card(me, &risk, NO_QUOTE).is_some();
        // The row names the files and shows what stands in them. Login details ask on their own.
        let files = sent.on_batch();
        if !free && (approvals::sends_logins(&risk) || files.is_none() && !sent.is_empty()) {
            return Err(batch_error(n, &BatchError::Alone));
        }
        (
            Owned::Shell {
                command,
                cwd,
                files,
            },
            risk,
        )
    } else if v.get("push").is_some() {
        let path = text_of("push")?;
        refuse_own_app(approvals::reaches_orbitbot(&path, &[]))?;
        need_mac(app, me).await?;
        let check = match approvals::mac_path_exists_script(&path) {
            Some(script) => approvals::MacOverwrite::Check(script),
            None => approvals::MacOverwrite::Unknown,
        };
        let risk = Box::pin(overwrite_risk(app, check, None, &path)).await;
        let risk = app.escape_risk(risk, approvals::mac_escape_path(&path), &path);
        free = app.allowed_without_card(me, &risk, NO_QUOTE).is_some();
        (Owned::Push { path }, risk)
    } else if v.get("plugin").is_some() {
        let tool = text_of("plugin")?;
        let arguments = match &v["arguments"] {
            Value::Null => json!({}),
            arguments if arguments.is_object() => arguments.clone(),
            _ => return Err(bad("arguments must be an object")),
        };
        let mut account = v["account"].as_str().map(str::to_owned);
        let risk = app.plugin_risk(me, &tool, &arguments);
        // A mail is answered only by the user's own "Senden" (ADR 29 D6).
        if matches!(
            &risk,
            Risk::Ask {
                reason: RiskReason::Message,
                ..
            }
        ) && outbound::is_mail_reply(&tool, &arguments)
        {
            return Err(batch_error(n, &BatchError::Alone));
        }
        // Files are not part of what the card shows.
        if matches!(
            &risk,
            Risk::Ask {
                reason: RiskReason::Message | RiskReason::Publish,
                ..
            }
        ) && carries_files(&arguments)
        {
            return Err(batch_error(n, &BatchError::Alone));
        }
        content = arguments.to_string();
        free = app.allowed_without_card(me, &risk, NO_QUOTE).is_some();
        if !free {
            let (server, tool, named) = (app.clone(), tool.clone(), account.clone());
            // When nothing can say where it would go, it is asked on its own.
            let pinned =
                tokio::task::spawn_blocking(move || server.pin_account(&tool, named.as_deref()))
                    .await
                    .map_err(|_| batch_error(n, &BatchError::Alone))?
                    .map_err(|_| batch_error(n, &BatchError::Alone))?;
            // An account the Orbi chose but the card cannot name stays no secret.
            if pinned.is_none() && account.is_some() {
                return Err(batch_error(n, &BatchError::Alone));
            }
            if let Some((id, name)) = pinned {
                account = Some(id);
                account_name = Some(name);
            }
        }
        (
            Owned::Plugin {
                tool,
                account,
                arguments,
            },
            risk,
        )
    } else if v.get("send").is_some() {
        let draft = app.draft_from_request(me, &v["send"])?;
        let send = app.batch_send(me, &draft);
        if send.reply {
            return Err(batch_error(n, &BatchError::Alone));
        }
        content = send.content;
        free = send.covered;
        let draft = if free {
            draft
        } else {
            // The send tool and the account are part of what is allowed.
            let server = app.clone();
            let (pinned, name) = tokio::task::spawn_blocking(move || server.pin_send(&draft))
                .await
                .map_err(|_| batch_error(n, &BatchError::Alone))?
                .map_err(|_| batch_error(n, &BatchError::Alone))?;
            account_name = name;
            pinned
        };
        let draft = serde_json::to_value(&draft).map_err(|_| bad("unreadable draft"))?;
        (Owned::Send { draft }, send.risk)
    } else if v.get("approve").is_some() {
        let approve = &v["approve"];
        let reason = RiskReason::parse(approve["reason"].as_str().unwrap_or(""))
            .ok_or_else(|| bad("approve.reason is unknown"))?;
        if reason == RiskReason::Money {
            return Err(batch_error(n, &BatchError::Money));
        }
        crate::refuse_in_place_of_a_command(app, me, reason)?;
        let text = text_field(approve, "text", 500).map_err(|_| bad("approve.text fehlt"))?;
        let risk = Risk::Ask {
            reason,
            kind: "approve".into(),
            text: text.clone(),
            detail: None,
        };
        free = app.allowed_without_card(me, &risk, "").is_some();
        (Owned::Approve { reason, text }, risk)
    } else {
        return Err(bad("needs mac, shell, push, plugin, send or approve"));
    };
    Ok(Item {
        n,
        owned,
        risk,
        why,
        content,
        free,
        account: account_name,
    })
}

/// The questions as normal question cards, when no batch card is made.
async fn ask_questions(app: &AppState, me: &str, cards: Vec<Value>) -> Res<Option<String>> {
    if cards.is_empty() {
        return Ok(None);
    }
    let n = crate::show_questions(app, me, cards).await?.len();
    Ok(Some(format!(
        "{n} Fragekarte(n) gezeigt. Beende deinen Turn; jede Antwort kommt als eigene Nachricht."
    )))
}

fn reply(status: &str, lines: Vec<String>) -> Json<Value> {
    Json(json!({ "status": status, "message": lines.join("\n") }))
}

/// A change in the app (`botctl app`): its own route decides about the card, not the hook, so
/// "needs no approval" would be wrong for it.
fn app_change(command: &str) -> bool {
    command.contains("botctl app ")
        && ["POST", "PUT", "PATCH", "DELETE"]
            .iter()
            .any(|method| command.contains(method))
}

/// `botctl approve --all`.
pub(crate) async fn create(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Res {
    let started = std::time::Instant::now();
    need_bot(&app, &me)?;
    if app.current_turn(&me).is_none() {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "no_running_turn",
            "Nicht ausgeführt: Gerade läuft kein Auftrag für dich.",
        ));
    }
    if app.relayed_turn(&me).is_some() {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "batch_relayed",
            "Für die Bitte eines anderen Orbis gibt es keine Sammelkarte. Frag jede Handlung einzeln an.",
        ));
    }
    let count = |list: &Vec<Value>| (1..=MOST).contains(&list.len());
    let raw = v["items"]
        .as_array()
        .filter(|list| count(list))
        .ok_or_else(|| batch_error(0, &BatchError::Count))?;
    let questions = match &v["questions"] {
        Value::Null => Vec::new(),
        Value::Array(list) if list.len() <= MOST => list
            .iter()
            .map(question_card)
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(batch_error(0, &BatchError::Count)),
    };
    let since = app.batch_since(&me);
    let mut items = Vec::new();
    for (n, item) in raw.iter().enumerate() {
        items.push(prepare(&app, &me, n + 1, item).await?);
    }
    let skipped: Vec<String> = items
        .iter()
        .filter(|item| item.free)
        .map(|item| {
            let line = item.line();
            let what = if app_change(&line) {
                "Nicht auf der Sammelkarte (führ es einzeln aus; braucht es ein Okay, kommt dafür eine eigene Karte)"
            } else {
                "Braucht keine Freigabe"
            };
            format!("{what}: {}", app.vault.mask(&line))
        })
        .collect();
    items.retain(|item| !item.free);
    // Everything is checked before a reviewer is asked or a row is written.
    for item in &items {
        item.owned
            .action()
            .check(&item.risk)
            .map_err(|error| batch_error(item.n, &error))?;
    }
    let shown: Vec<(Risk, String)> = items
        .iter()
        .map(|item| (item.risk.clone(), item.content.clone()))
        .collect();
    let waived = app.batch_waivers(&me, &shown).await;
    for (item, waived) in items.iter().zip(&waived) {
        let said = item.why.as_deref().map_or(0, |why| why.chars().count());
        if waived.is_none() && needs_why(&item.risk) && said < 10 {
            return Err(ApiError::bad(
                "batch_why",
                format!(
                    "Punkt {} löscht etwas: gib \"why\" mit, ein einfacher Satz, was gelöscht wird und warum.",
                    item.n
                ),
            ));
        }
    }
    // A stop or a new message while the checks ran: nothing is asked any more.
    let Some(turn) = app.batch_turn(&me, since) else {
        return Ok(reply("denied", vec![DENIED.into()]));
    };
    let order_id = app.run_facts(&me).and_then(|facts| app.order_of(&facts));
    let origin = if matches!(
        app.run_origin(&me).as_deref(),
        Some("user" | "group" | "wake")
    ) {
        "user"
    } else {
        "background"
    };
    let mut approval = None;
    if !items.is_empty() {
        let new = NewBatch {
            bot_id: &me,
            origin,
            turn,
            order_id,
            request_since: since,
            items: items
                .iter()
                .zip(&waived)
                .map(|(item, waived)| NewItem {
                    action: item.owned.action(),
                    risk: item.risk.clone(),
                    why: item.why.as_deref(),
                    rule: app.ask_rule_at(&me, &item.risk).is_some(),
                    waived_by: *waived,
                    account: item.account.as_deref(),
                })
                .collect(),
            questions: &questions,
        };
        let vault = app.clone();
        let created = app
            .db
            .create_batch(&new, &move |text| vault.on_card(text))
            .map_err(|error| batch_error(0, &error))?;
        app.db
            .set_approval_chat(created.approval_id, app.chat_of_run(&me).as_deref())
            .report("save the chat of an approval");
        for old in &created.superseded {
            app.close_batch(*old);
        }
        approval = Some(created);
    }
    if let Some(created) = approval.as_ref().filter(|c| c.decided) {
        // Its answers came with the decision: the questions are not asked again.
        return decided_reply(&app, created.approval_id, skipped);
    }
    let Some(created) = approval.as_ref().filter(|c| c.pending) else {
        let mut lines = match &approval {
            Some(created) => vec![app.batch_report(created.approval_id, &[])],
            None => vec!["Nichts nötig: Arbeite einfach weiter.".to_owned()],
        };
        lines.extend(skipped);
        lines.extend(ask_questions(&app, &me, questions).await?);
        return Ok(reply("none", lines));
    };
    let id = created.approval_id;
    let before = app.mark_card(&me);
    let wait = app
        .cfg
        .approval_timeout
        .min(BOTCTL_WAIT)
        .saturating_sub(started.elapsed());
    let asked = (!created.reused).then_some(questions.as_slice());
    if Arc::clone(&app)
        .wait_batch(&me, id, asked, wait)
        .await
        .is_none()
    {
        return Ok(reply("pending", vec![PENDING.into()]));
    }
    app.card_decided(&me, before);
    let closed = app
        .db
        .approval(id)
        .is_none_or(|a| !matches!(a.status.as_str(), "allowed" | "denied"));
    if closed {
        return Ok(reply(
            "denied",
            vec![match app.card_closed_by_message(&me) {
                true => crate::CLOSED_BY_MESSAGE.into(),
                false => "Die Karte ist geschlossen: Nichts davon ist erlaubt.".into(),
            }],
        ));
    }
    decided_reply(&app, id, skipped)
}

/// What a decided card says to the Orbi.
fn decided_reply(app: &AppState, id: i64, skipped: Vec<String>) -> Res {
    let states = app.db.batch_items(id)?;
    let denied = states.iter().filter(|(_, s, _)| s == "denied").count();
    let allowed = states
        .iter()
        .filter(|(_, s, _)| matches!(s.as_str(), "allowed" | "used"))
        .count();
    // A list the mode waived as a whole has nothing the user ticked, and is allowed.
    let waived = states.iter().any(|(_, s, _)| s == "waived");
    let status = match (allowed, denied) {
        (0, 0) if waived => "allowed",
        (0, _) => "denied",
        (_, 0) => "allowed",
        _ => "partly",
    };
    let mut lines = vec![app.batch_report(id, &app.batch_answers(id))];
    lines.extend(skipped);
    Ok(reply(status, lines))
}

/// `POST /api/approvals/{id}` for a batch card: the ticked items and the answers.
pub(crate) fn decide(app: &AppState, a: &Approval, v: &Value) -> Res {
    let allow = match v["decision"].as_str() {
        Some("deny") => None,
        Some("allow") => {
            let items = v["items"]
                .as_array()
                .and_then(|items| items.iter().map(Value::as_i64).collect::<Option<Vec<_>>>())
                .ok_or_else(|| {
                    ApiError::bad(
                        "batch_items_required",
                        "A batch card is allowed item by item: send items with the ticked numbers",
                    )
                })?;
            Some(items)
        }
        _ => return Err(crate::bad("decision must be \"allow\" or \"deny\"")),
    };
    let sent: &[Value] = match &v["answers"] {
        Value::Null => &[],
        Value::Array(list) if list.len() <= MOST => list,
        _ => return Err(crate::bad("answers must be a list")),
    };
    let denied = allow.is_none();
    let now = app.decide_batch_card(a, allow.as_deref(), |questions| {
        let mut lines = Vec::new();
        let index = |answer: &Value| {
            answer["question"]
                .as_u64()
                .map(|i| i as usize)
                .filter(|i| *i < questions.len())
        };
        let given: Vec<Option<usize>> = sent.iter().map(index).collect();
        let mut seen = Vec::new();
        for i in &given {
            match i {
                Some(i) if !seen.contains(i) => seen.push(*i),
                _ => return Err(crate::bad("Each question is answered once")),
            }
        }
        for (i, card) in questions.iter_mut().enumerate() {
            let answer = sent
                .iter()
                .zip(&given)
                .find(|(_, at)| **at == Some(i))
                .map(|(answer, _)| answer)
                .filter(|_| !denied);
            let skip = answer.is_none_or(|answer| answer["skip"] == true);
            let word = if skip && denied {
                card["skipped"] = json!(true);
                "Übersprungen".to_owned()
            } else {
                let fallback = json!({ "skip": true });
                apply_answer(card, answer.unwrap_or(&fallback))?
            };
            card["sent"] = json!(word);
            lines.push(format!(
                "{}\n→ {}",
                card["question"].as_str().unwrap_or_default(),
                app.vault.mask(&word)
            ));
            card["sent"] = json!(app.vault.mask(&word));
            if let Some(typed) = card["answer"].as_str() {
                card["answer"] = json!(app.vault.mask(typed));
            }
        }
        Ok(lines)
    })?;
    Ok(Json(json!(now)))
}
