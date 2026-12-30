//! "Bei neuer Mail" (step 7, ADR 29 D5, D6, D7, D18, D23): a routine that a new mail starts.
//!
//! The server polls the connected mail account through Composio (no webhook): every 2 minutes
//! from 07:00 to 22:00 server time, every 10 minutes at night, the 10 newest mails each time.
//! A mail runs through `ingest` (dedup, own address, filters, caps) before any model turn. The
//! routine run reads the mail as untrusted data; replies are drafts (`botctl draft --reply-to`).

pub mod ingest;
mod mailbox;
pub mod reply;
pub mod source;
pub mod store;

use crate::db::{Report, Routine, now};
use crate::error::ApiError;
use crate::runner::App;
use chrono::{Local, Timelike};
use ingest::Outcome;
use serde_json::{Value, json};
use source::{ComposioPoll, Fetched, MailErr, MailSource};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use store::MailTrigger;

/// How many of the missed mails an outage leaves behind: only the newest few are read.
pub const BACKLOG_KEEP: usize = 5;
/// How often a trigger without a connected account looks for one again (ms).
const AUTH_RETRY_MS: i64 = 10 * 60_000;
const DAY_MS: i64 = 24 * 3_600_000;
/// How long the line about a used-up quota is not said again (ms): a service that rate-limits now
/// and then turns the trigger active in between.
const QUOTA_LINE_MS: i64 = 6 * 3_600_000;

/// Seconds until the next poll: 2 minutes from 07:00 to 22:00 server time (TZ, default
/// Europe/Berlin, like the cron routines), 10 minutes at night.
/// `MAIL_POLL_SECONDS` sets a fixed value (for tests).
pub fn interval_secs(at: &chrono::DateTime<Local>) -> i64 {
    if let Some(fixed) = std::env::var("MAIL_POLL_SECONDS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v >= 1)
    {
        return fixed;
    }
    if (7..22).contains(&at.hour()) {
        120
    } else {
        600
    }
}

/// The poll was due more than three intervals ago: the server itself was down.
pub fn after_outage(due_at: i64, stamp: i64, interval_secs: i64) -> bool {
    due_at > 0 && stamp - due_at > 3 * 1000 * interval_secs
}

/// The wait after a failed poll: 2 minutes, doubling up to 30.
pub fn backoff_secs(previous: i64) -> i64 {
    (previous.max(60) * 2).clamp(120, 1800)
}

/// Polls every trigger whose time has come, off the scheduler thread. One round at a time.
pub fn tick(app: &Arc<App>) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    prune_daily(app);
    let due = app.db.due_mail_triggers(now());
    if due.is_empty() || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        let _free = Free;
        for trigger in due {
            poll(&app, &trigger);
        }
    });
}

/// Mail events older than 30 days go, once a day.
fn prune_daily(app: &Arc<App>) {
    const KEY: &str = "mail_prune_day";
    let today = chrono::Utc::now().date_naive().to_string();
    if app.db.meta(KEY).as_deref() == Some(&today) {
        return;
    }
    app.db
        .prune_mail_events(now() - 30 * DAY_MS)
        .report("remove old mail events");
    app.db.set_meta(KEY, &today).report("remember the pruning");
}

/// What one poll found, for the user's "check now" and for tests.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Polled {
    /// Mails this poll read for the first time (the newest mail of the last poll comes again).
    pub seen: usize,
    pub started: usize,
    /// Why the other new mails started nothing: outcome word → count.
    pub skipped: std::collections::BTreeMap<&'static str, usize>,
    pub status: String,
}

/// One poll of a trigger through Composio.
pub fn poll(app: &Arc<App>, trigger: &MailTrigger) -> Polled {
    poll_with(app, trigger, &ComposioPoll(app))
}

/// One poll of a trigger through any source.
pub fn poll_with(app: &Arc<App>, trigger: &MailTrigger, source: &dyn MailSource) -> Polled {
    let Some(routine) = app.db.routine(&trigger.routine_id) else {
        return Polled::default();
    };
    let mut report = Polled {
        status: trigger.status.clone(),
        ..Default::default()
    };
    if !routine.enabled || trigger.status == "paused" {
        app.db
            .set_mail_trigger_paused(&routine.id, true)
            .report("pause a mail trigger");
        report.status = "paused".into();
        return report;
    }
    let stamp = now();
    let wait = |secs: i64| stamp + secs * 1000;
    // After an error, or after the server itself was down for a while, only the newest few
    // mails are read (ADR 29 D6): the poll was due long ago.
    let recovering = trigger.status.starts_with("error")
        || after_outage(trigger.next_poll_at, stamp, interval_secs(&Local::now()));
    let mut trigger = trigger.clone();
    if trigger.status == "error_auth" {
        // The user connected the mailbox again: it is a new account with a new id, but the same
        // address. Another mailbox is never read instead.
        match rebind_account(app, &trigger) {
            Ok(account) => {
                if account.id != trigger.account_id {
                    app.db
                        .set_mail_account(trigger.id, &account.id, &account.email)
                        .report("use the new mail account");
                    trigger.account_id = account.id;
                    trigger.account_email = account.email;
                }
            }
            Err(error) if error.code == "mail_account_missing" => {
                // The sign-in is done, but with another address. Said once: the routine waits on.
                if error.error == OTHER_ADDRESS
                    && trigger.error.as_deref() != Some(OTHER_ADDRESS)
                    && app.open_connect_card(&trigger.toolkit).is_none()
                {
                    app.add_card(
                        &routine.bot_id,
                        json!({
                            "kind": "line", "icon": "alert", "title": "Anderes Postfach",
                            "text": format!(
                                "Verbunden ist eine andere Adresse. Die Routine wartet, bis {} wieder verbunden ist.",
                                trigger.account_email
                            ),
                        }),
                    )
                    .report("say that another mailbox was connected");
                    trigger.error = Some(OTHER_ADDRESS.into());
                }
                app.db
                    .set_mail_status(
                        trigger.id,
                        "error_auth",
                        trigger.error.as_deref(),
                        stamp + AUTH_RETRY_MS,
                        0,
                    )
                    .report("plan the next mail poll");
                return report;
            }
            Err(_) => {} // Composio itself fails: the poll below says so.
        }
    }
    if trigger.account_email.is_empty()
        && let Some(email) = profile_email(app, &trigger.toolkit, &trigger.account_id)
    {
        // The address was unknown at the start: the loop guard needs it.
        app.db
            .set_mail_email(trigger.id, &email)
            .report("remember the mailbox address");
        trigger.account_email = email;
    }
    match source.fetch_since(&trigger) {
        Err(error) => {
            report.status = fail(app, &routine, &trigger, error, stamp);
        }
        Ok(Fetched { items, more }) => {
            let from = app.db.mail_from(&trigger);
            let mut fresh: Vec<_> = items
                .into_iter()
                .filter(|item| item.received_at >= from)
                .collect();
            fresh.sort_by_key(|item| item.received_at);
            // After an outage only the newest few are read; the older ones are recorded and skipped.
            // Only mails that would start a run count: newsletters must not push out the one mail
            // the routine waits for.
            let mut skip = if recovering {
                let runs = fresh.iter().filter(|item| {
                    ingest::ruled_out(&trigger, item).is_none()
                        && !app.db.mail_event_known(trigger.id, &item.key)
                });
                runs.count().saturating_sub(BACKLOG_KEEP)
            } else {
                0
            };
            let mut newest = trigger.cursor;
            let mut skipped = 0;
            for item in &fresh {
                // A mail dated in the future (a provider's or sender's clock) must not move
                // the cursor past now: every later mail would look old and never run.
                let seen = newest.max(item.received_at.min(stamp));
                let outcome = ingest::ingest(app, &routine, &trigger, item, skip > 0);
                if outcome == Outcome::Unsaved {
                    break; // it and the newer ones come with the next poll
                }
                newest = seen;
                match outcome {
                    Outcome::Duplicate => continue,
                    Outcome::Run => report.started += 1,
                    Outcome::DroppedBacklog => {
                        skip -= 1;
                        skipped += 1;
                    }
                    _ => {}
                }
                report.seen += 1;
                if outcome != Outcome::Run {
                    *report.skipped.entry(outcome.word()).or_default() += 1;
                }
            }
            if skipped > 0 {
                app.add_card(
                    &routine.bot_id,
                    json!({
                        "kind": "line", "icon": "mail", "title": "Ältere Mails übersprungen",
                        "text": format!(
                            "{}{skipped} Mails aus der Zeit ohne Verbindung.",
                            if more { "Mindestens " } else { "" }
                        ),
                    }),
                )
                .report("say that old mails were skipped");
            } else if more {
                ingest::say_once(
                    app,
                    &routine,
                    &trigger,
                    "backlog",
                    "Ältere Mails übersprungen",
                    "Es kamen sehr viele Mails. Ältere wurden vielleicht übersprungen.".into(),
                );
            }
            let next = wait(interval_secs(&Local::now()));
            app.db
                .mail_polled(trigger.id, newest, next)
                .report("remember a mail poll");
            report.status = "active".into();
        }
    }
    report
}

/// The trigger's status after a failed poll, and what the user is told once.
fn fail(
    app: &Arc<App>,
    routine: &Routine,
    trigger: &MailTrigger,
    error: MailErr,
    stamp: i64,
) -> String {
    let ms = |secs: i64| stamp + secs * 1000;
    match error {
        MailErr::Auth(text) => {
            let first = app
                .db
                .enter_mail_status(
                    trigger.id,
                    "error_auth",
                    Some(&app.vault.mask(&text)),
                    stamp + AUTH_RETRY_MS,
                    0,
                )
                .unwrap_or(false);
            if first {
                ask_to_connect(app, routine, trigger);
            } else {
                // Still lost (the account is listed, its token is not): wait again, or the
                // trigger is due on every scheduler tick.
                app.db
                    .set_mail_status(
                        trigger.id,
                        "error_auth",
                        Some(&app.vault.mask(&text)),
                        stamp + AUTH_RETRY_MS,
                        0,
                    )
                    .report("plan the next mail poll");
            }
            "error_auth".into()
        }
        MailErr::Quota(text) => {
            let secs = backoff_secs(trigger.backoff_s);
            let first = app
                .db
                .enter_mail_status(
                    trigger.id,
                    "error_quota",
                    Some(&app.vault.mask(&text)),
                    ms(secs),
                    secs,
                )
                .unwrap_or(false);
            if first {
                say_quota_line(app, routine, trigger, stamp);
            } else {
                app.db
                    .set_mail_status(
                        trigger.id,
                        "error_quota",
                        Some(&app.vault.mask(&text)),
                        ms(secs),
                        secs,
                    )
                    .report("plan the next mail poll");
            }
            "error_quota".into()
        }
        MailErr::Upstream(text) => {
            let secs = backoff_secs(trigger.backoff_s);
            app.db
                .set_mail_status(
                    trigger.id,
                    "error_upstream",
                    Some(&app.vault.mask(&text)),
                    ms(secs),
                    secs,
                )
                .report("plan the next mail poll");
            if app
                .db
                .mail_is_down(trigger, trigger.backoff_s)
                .report("count how long a mailbox is out of reach")
                == Some(true)
            {
                let name = ingest::clean(&routine.name, 60);
                let line = app.tr(
                    "Seit Stunden erreiche ich dein Postfach nicht, neue Mails bleiben liegen. Ich versuche es weiter.",
                    "I have not reached your mailbox for hours, new mails are waiting. I keep trying.",
                );
                app.say(&routine.bot_id, &format!("{name}: {line}"), false);
            }
            "error_upstream".into()
        }
    }
}

/// The line about the used-up quota, at most once in `QUOTA_LINE_MS` per trigger. A mark in the
/// future (the clock was set back) does not count.
fn say_quota_line(app: &Arc<App>, routine: &Routine, trigger: &MailTrigger, stamp: i64) {
    let key = format!("mail_quota_line_{}", trigger.id);
    let said = app.db.meta(&key).and_then(|at| at.parse::<i64>().ok());
    if said.is_some_and(|at| (0..QUOTA_LINE_MS).contains(&(stamp - at))) {
        return;
    }
    app.db
        .set_meta(&key, &stamp.to_string())
        .report("remember the line about the mail quota");
    app.add_card(
        &routine.bot_id,
        json!({
            "kind": "line", "icon": "alert", "title": "Postfach pausiert",
            "text": "Das Mail-Limit ist voll. Ich versuche es später wieder.",
        }),
    )
    .report("say that the mail quota is used up");
}

/// The connect card of the lost mailbox, once, in the Orbi's chat. One sign-in brings every routine
/// of that mailbox back, so a second card would only connect it twice.
fn ask_to_connect(app: &Arc<App>, routine: &Routine, trigger: &MailTrigger) {
    if app.db.mailbox_missed_elsewhere(trigger)
        && let Some(card) = app.open_connect_card(&trigger.toolkit)
    {
        if card.bot_id != routine.bot_id {
            let name = app.db.bot(&card.bot_id).map(|bot| bot.name);
            app.add_card(
                &routine.bot_id,
                json!({
                    "kind": "line", "icon": "alert", "title": "Postfach getrennt",
                    "text": format!(
                        "Im Chat von {} liegt eine Karte zum Verbinden. Danach geht die Routine von selbst weiter.",
                        name.unwrap_or_else(|| "einem anderen Orbi".into())
                    ),
                }),
            )
            .report("point to the connect card");
        }
        return;
    }
    if let Err(error) = app.connect_plugin(Some(&routine.bot_id), &trigger.toolkit, true) {
        warn!(
            "mail",
            "Could not offer to connect the mailbox: {}", error.error
        );
        app.add_card(
            &routine.bot_id,
            json!({
                "kind": "line", "icon": "alert", "title": "Postfach getrennt",
                "text": "Verbinde dein Postfach in den Einstellungen neu, dann geht die Routine weiter.",
            }),
        )
        .report("say that the mailbox is lost");
    }
}

/// A connected mail account as the trigger needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub toolkit: String,
    pub email: String,
}

/// Why a routine still waits though a mailbox of its service is connected.
const OTHER_ADDRESS: &str = "Das verbundene Postfach hat eine andere Adresse als die Routine.";

fn missing(text: &str) -> ApiError {
    ApiError::bad("mail_account_missing", text)
}

/// The ACTIVE accounts of the toolkit as Composio lists them (all of them, or only the given id).
fn active_accounts(
    app: &App,
    toolkit: &str,
    account_id: Option<&str>,
) -> Result<Vec<Value>, ApiError> {
    let accounts = app.connected_accounts().map_err(|error| {
        if matches!(error.code, "composio_key_missing" | "composio_key_rejected") {
            missing("Verbinde zuerst dein Postfach: Es gibt noch keinen Zugang.")
        } else {
            error
        }
    })?;
    let field = |a: &Value, keys: &[&str]| {
        keys.iter()
            .find_map(|k| a[*k].as_str())
            .map(str::to_lowercase)
    };
    let found: Vec<Value> = accounts
        .into_iter()
        .filter(|a| {
            let slug = field(&a["toolkit"], &["slug"])
                .or_else(|| field(a, &["toolkit_slug", "toolkitSlug"]));
            slug.as_deref() == Some(toolkit)
                && a["status"].as_str().is_none_or(|s| s == "ACTIVE")
                && account_id.is_none_or(|id| a["id"].as_str() == Some(id))
        })
        .collect();
    if found.is_empty() {
        return Err(missing(&format!(
            "Das Postfach ist nicht verbunden. Verbinde {} zuerst.",
            if toolkit == "outlook" {
                "Outlook"
            } else {
                "Gmail"
            }
        )));
    }
    Ok(found)
}

/// The account as the trigger needs it, with its address (the alias, else the provider's profile).
fn account_of(app: &App, toolkit: &str, account: &Value) -> Account {
    let id = account["id"].as_str().unwrap_or_default().to_string();
    let alias = account["alias"].as_str().unwrap_or_default().trim();
    let email = if alias.contains('@') {
        alias.to_lowercase()
    } else {
        profile_email(app, toolkit, &id).unwrap_or_default()
    };
    if email.is_empty() {
        warn!(
            "mail",
            "The address of the {toolkit} account {id} is unknown: the own-address guard is off"
        );
    }
    Account {
        id,
        toolkit: toolkit.into(),
        email,
    }
}

/// An ACTIVE mail account of the toolkit (the given one, or the first). The error code
/// `mail_account_missing` means: nothing connected, the user must do that first.
pub fn active_account(
    app: &App,
    toolkit: &str,
    account_id: Option<&str>,
) -> Result<Account, ApiError> {
    let found = active_accounts(app, toolkit, account_id)?;
    Ok(account_of(app, toolkit, &found[0]))
}

/// The account a trigger with a lost mailbox moves to: the active one with the same address. When
/// the trigger never knew its address: the only active account of the toolkit. Else missing.
fn rebind_account(app: &App, trigger: &MailTrigger) -> Result<Account, ApiError> {
    let found = active_accounts(app, &trigger.toolkit, None)?;
    let wanted = trigger.account_email.to_lowercase();
    if !wanted.is_empty() {
        // The alias is free; the provider's profile is asked only for accounts without one.
        let mut unknown = false;
        for account in &found {
            let account = account_of(app, &trigger.toolkit, account);
            if account.email == wanted {
                return Ok(account);
            }
            unknown |= account.email.is_empty();
        }
        // An address nobody could tell just now is no other address: the next poll asks again.
        return Err(if unknown {
            ApiError::upstream("composio_unreachable", "The mailbox address is unknown now")
        } else {
            missing(OTHER_ADDRESS)
        });
    }
    match found.as_slice() {
        [only] => Ok(account_of(app, &trigger.toolkit, only)),
        _ => Err(missing(
            "Mehrere Postfächer sind verbunden, keins hat die Adresse der Routine.",
        )),
    }
}

/// The address of the mailbox, asked of the provider's profile tool. Best effort.
fn profile_email(app: &App, toolkit: &str, account_id: &str) -> Option<String> {
    let slug = match toolkit {
        "gmail" => "GMAIL_GET_PROFILE",
        _ => "OUTLOOK_GET_PROFILE",
    };
    let result = app
        .execute_plugin(slug, &json!({}), Some(account_id))
        .ok()?;
    fn find(value: &Value, depth: u32) -> Option<String> {
        let object = value.as_object()?;
        for key in ["emailAddress", "email", "mail", "userPrincipalName"] {
            if let Some(text) = object.get(key).and_then(Value::as_str)
                && text.contains('@')
            {
                return Some(text.to_lowercase());
            }
        }
        if depth == 0 {
            return None;
        }
        object.values().find_map(|v| find(v, depth - 1))
    }
    find(&result["data"], 3)
}

fn invalid(text: &str) -> ApiError {
    ApiError::bad("mail_trigger_invalid", text)
}

/// The `trigger` of a routine request, checked: a known mail toolkit, an ACTIVE account, short
/// filters. The routine's group must be none (D23). Asks Composio, so call it off the async threads.
pub fn trigger_from_request(app: &App, v: &Value) -> Result<MailTrigger, ApiError> {
    if v["kind"] != "mail" {
        return Err(invalid("trigger.kind must be \"mail\""));
    }
    let text = |key: &str, max: usize| {
        v[key]
            .as_str()
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control())
                    .take(max)
                    .collect::<String>()
            })
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let from: Vec<String> = match &v["from"] {
        Value::Null => Vec::new(),
        Value::Array(list) if list.len() <= 20 => list
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().chars().take(200).collect::<String>())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => return Err(invalid("trigger.from must be a list of at most 20 senders")),
    };
    if !v["subject"].is_null() && !v["subject"].is_string() {
        return Err(invalid("trigger.subject must be a text"));
    }
    let toolkit = text("toolkit", 20).to_lowercase();
    if !matches!(toolkit.as_str(), "gmail" | "outlook") {
        return Err(invalid("trigger.toolkit must be gmail or outlook"));
    }
    let account_id = text("accountId", 200);
    let account = active_account(
        app,
        &toolkit,
        Some(account_id.as_str()).filter(|id| !id.is_empty()),
    )?;
    let only_if = Some(text("onlyIf", 500)).filter(|s| !s.is_empty());
    Ok(MailTrigger {
        id: 0,
        routine_id: String::new(),
        toolkit,
        account_id: account.id,
        account_email: account.email,
        from,
        subject: text("subject", 200),
        only_if,
        cursor: 0,
        status: "active".into(),
        error: None,
        backoff_s: 0,
        next_poll_at: 0,
    })
}

/// The status line of a mail run: who wrote about what. Both are the sender's words, so they are
/// cut, cleaned and masked.
pub fn line_card(app: &App, data: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(data).ok()?;
    if v["source"] != "mail" {
        return None;
    }
    let clean = |key: &str, max: usize| {
        v[key]
            .as_str()
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(max)
            .collect::<String>()
    };
    let text = format!("{} · {}", clean("from", 80), clean("subject", 120));
    Some(json!({
        "kind": "line", "icon": "mail", "title": "Neue Mail",
        "text": app.vault.mask(text.trim()),
    }))
}

/// What the routine's "only if" adds to the instruction: the user's words, before the mail.
pub fn only_if_line(app: &App, routine: &Routine) -> Option<String> {
    let only_if = app.db.mail_trigger(&routine.id)?.only_if?;
    Some(format!(
        "\n\nPrüfe zuerst: {only_if}. Trifft es nicht zu, ist deine ganze Antwort STILL."
    ))
}

/// `botctl say` in a mail run with a text that only says STILL: nothing goes into the chat.
/// The event remembers it, so the end of the turn counts the run as skipped.
pub fn swallow_silence(app: &App, turn: &crate::db::Message, text: &str) -> bool {
    if !crate::group::silent(text) {
        return false;
    }
    let Some(event) = app.db.mail_event_of_message(turn.id) else {
        return false;
    };
    app.db
        .set_mail_outcome(event.id, "silent_said", None)
        .report("remember a silent mail answer");
    true
}

/// A routine turn of a mail ended. When its whole answer was STILL, the run counts as skipped,
/// the event says `still` and the mail line goes from the chat. True then.
/// `turn_start` is the newest message id when this turn began: only posts of this turn count
/// (several mails queue their routine messages before the first one runs).
pub fn ended(app: &App, message_id: i64, turn_start: i64, answer: Option<&str>) -> bool {
    let Some(event) = app.db.mail_event_of_message(message_id) else {
        return false;
    };
    // The Orbi answers through `botctl say`, not only through its closing text: a swallowed
    // STILL counts as well. Either way only when nothing else went into the chat after the mail:
    // a run that showed the user something (a text, a draft) is not hidden. Tool progress is
    // kept in turn steps, not in the chat, so it never counts here.
    let quiet = app.db.message(message_id).is_some_and(|m| {
        app.db
            .bot_posts_after(&m.bot_id, message_id.max(turn_start))
            == 0
    });
    let said_still = event.outcome == "silent_said";
    if !quiet || !(said_still || answer.is_some_and(crate::group::silent)) {
        return false;
    }
    app.db
        .set_mail_outcome(event.id, "still", None)
        .report("record a silent mail");
    if let Ok(hidden) = app.db.mark_card_answer(message_id) {
        // `push_message` skips hidden rows, but an open chat has the line and must drop it.
        let bot = app.db.bot(&hidden.bot_id).map(|b| app.bot_view(&b));
        app.send(json!({ "type": "message", "message": app.user_message(&hidden), "bot": bot }));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn the_poll_runs_every_two_minutes_by_day_and_every_ten_at_night() {
        let at = |h| Local.with_ymd_and_hms(2026, 12, 9, h, 0, 0).unwrap();
        for hour in [7, 12, 21] {
            assert_eq!(interval_secs(&at(hour)), 120, "{hour}:00");
        }
        for hour in [0, 6, 22, 23] {
            assert_eq!(interval_secs(&at(hour)), 600, "{hour}:00");
        }
    }

    #[test]
    fn a_server_that_was_down_for_a_while_reads_only_the_newest_mails() {
        let minute = 60_000;
        assert!(
            !after_outage(0, 10_000 * minute, 120),
            "never polled: no outage"
        );
        assert!(
            !after_outage(100 * minute, 101 * minute, 120),
            "a normal tick"
        );
        assert!(
            !after_outage(100 * minute, 105 * minute, 120),
            "a manual poll"
        );
        assert!(
            after_outage(100 * minute, 107 * minute, 120),
            "over three intervals late"
        );
    }

    #[test]
    fn the_wait_after_errors_doubles_from_two_to_thirty_minutes() {
        let mut secs = 0;
        let mut seen = Vec::new();
        for _ in 0..7 {
            secs = backoff_secs(secs);
            seen.push(secs);
        }
        assert_eq!(seen, [120, 240, 480, 960, 1800, 1800, 1800]);
    }

    /// A routine with the saved test trigger (gmail, *@example.com, "Rechnung").
    fn setup() -> (Arc<App>, Routine, MailTrigger) {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let routine = app
            .db
            .add_routine(&bot.id, "Post", "Lies die Mail", Default::default())
            .unwrap();
        app.db
            .save_mail_trigger(&routine.id, &store::tests::trigger())
            .unwrap();
        let trigger = app.db.mail_trigger(&routine.id).unwrap();
        (app, routine, trigger)
    }

    #[tokio::test]
    async fn a_lost_mailbox_that_stays_lost_waits_ten_minutes_each_time() {
        let (app, routine, trigger) = setup();
        let first = now();
        fail(
            &app,
            &routine,
            &trigger,
            MailErr::Auth("expired".into()),
            first,
        );
        let lost = app.db.mail_trigger(&routine.id).unwrap();
        assert_eq!(lost.status, "error_auth");
        assert_eq!(lost.next_poll_at, first + AUTH_RETRY_MS);
        // Ten minutes later the account is still listed, but the token is still expired.
        let later = first + AUTH_RETRY_MS + 1000;
        fail(
            &app,
            &routine,
            &lost,
            MailErr::Auth("expired".into()),
            later,
        );
        let again = app.db.mail_trigger(&routine.id).unwrap();
        assert_eq!(
            again.next_poll_at,
            later + AUTH_RETRY_MS,
            "not due again on every 15-second tick"
        );
        assert!(app.db.due_mail_triggers(later + 60_000).is_empty());
    }

    struct Inbox(std::sync::Mutex<Vec<source::MailItem>>);

    impl MailSource for Inbox {
        fn fetch_since(&self, _: &MailTrigger) -> Result<source::Fetched, MailErr> {
            Ok(source::Fetched {
                items: self.0.lock().unwrap().clone(),
                more: false,
            })
        }
    }

    fn mail(key: &str, received_at: i64) -> source::MailItem {
        source::MailItem {
            key: key.into(),
            thread_id: Some("t".into()),
            header_id: None,
            from: "anna@example.com".into(),
            subject: "Rechnung".into(),
            body: "Bitte zahlen".into(),
            received_at,
            auto_submitted: false,
            reply_to: None,
        }
    }

    #[tokio::test]
    async fn a_mail_dated_in_the_future_does_not_freeze_the_trigger() {
        let (app, routine, trigger) = setup();
        let inbox = Inbox(std::sync::Mutex::new(vec![mail(
            "future",
            now() + 100 * 365 * DAY_MS,
        )]));
        assert_eq!(poll_with(&app, &trigger, &inbox).started, 1);
        let after = app.db.mail_trigger(&routine.id).unwrap();
        assert!(
            after.cursor <= now(),
            "the cursor never runs ahead of the clock"
        );
        inbox.0.lock().unwrap().push(mail("today", now()));
        let polled = poll_with(&app, &after, &inbox);
        assert_eq!(polled.started, 1, "the next real mail still starts a run");
    }

    #[tokio::test]
    async fn check_now_counts_only_new_mails_and_says_why_they_did_not_run() {
        let (app, routine, trigger) = setup();
        let at = now();
        let own = source::MailItem {
            from: "me@example.org".into(),
            ..mail("own", at)
        };
        let other = source::MailItem {
            subject: "Hallo".into(),
            ..mail("other", at)
        };
        let inbox = Inbox(std::sync::Mutex::new(vec![own, other]));
        let first = poll_with(&app, &trigger, &inbox);
        assert_eq!((first.seen, first.started), (2, 0));
        assert_eq!(
            first.skipped,
            [("filtered", 1), ("loop", 1)].into_iter().collect()
        );
        // The next poll reads the newest mails again: they are not new.
        let after = app.db.mail_trigger(&routine.id).unwrap();
        let again = poll_with(&app, &after, &inbox);
        assert_eq!((again.seen, again.started), (0, 0));
        assert!(again.skipped.is_empty(), "{:?}", again.skipped);
    }

    #[tokio::test]
    async fn a_mail_that_could_not_be_saved_comes_with_the_next_poll() {
        for table in ["mail_events", "routine_runs"] {
            let (app, routine, trigger) = setup();
            app.hold_drain(&routine.bot_id);
            let at = now();
            let inbox = Inbox(std::sync::Mutex::new(vec![
                mail("a", at),
                mail("b", at + 5),
            ]));
            app.db.break_inserts(table);
            assert_eq!(poll_with(&app, &trigger, &inbox).started, 0, "{table}");
            app.db
                .conn()
                .execute_batch(&format!("DROP TRIGGER broken_{table};"))
                .unwrap();
            let after = app.db.mail_trigger(&routine.id).unwrap();
            assert_eq!(after.cursor, trigger.cursor, "{table}");
            assert_eq!(poll_with(&app, &after, &inbox).started, 2, "{table}");
            let again = app.db.mail_trigger(&routine.id).unwrap();
            assert_eq!(poll_with(&app, &again, &inbox).started, 0, "{table}: once");
        }
    }

    #[tokio::test]
    async fn a_mail_the_mailbox_lists_late_still_runs_once() {
        let minute = 60_000;
        for (toolkit, late) in [("gmail", 1), ("outlook", 0)] {
            let (app, routine, _) = setup();
            app.hold_drain(&routine.bot_id);
            // The routine began to watch half an hour ago.
            app.db
                .conn()
                .execute(
                    "UPDATE mail_triggers SET toolkit = ?1, cursor = ?2, floor = ?2",
                    rusqlite::params![toolkit, now() - 30 * minute],
                )
                .unwrap();
            let poll = |inbox: &Inbox| {
                let trigger = app.db.mail_trigger(&routine.id).unwrap();
                poll_with(&app, &trigger, inbox).started
            };
            let inbox = Inbox(std::sync::Mutex::new(vec![mail("a", now())]));
            assert_eq!(poll(&inbox), 1);
            // Received before "a" and listed after it; the other one is from before the routine.
            let mut list = inbox.0.lock().unwrap();
            list.push(mail("late", now() - 10 * minute));
            list.push(mail("before", now() - 40 * minute));
            drop(list);
            assert_eq!(poll(&inbox), late, "{toolkit}");
            assert_eq!(poll(&inbox), 0, "{toolkit}: once");
        }
    }

    #[tokio::test]
    async fn a_mailbox_that_stays_out_of_reach_is_told_once() {
        struct Down;
        impl MailSource for Down {
            fn fetch_since(&self, _: &MailTrigger) -> Result<source::Fetched, MailErr> {
                Err(MailErr::Upstream("down".into()))
            }
        }
        let (app, routine, _) = setup();
        app.hold_drain(&routine.bot_id);
        let polls = |count: usize, source: &dyn MailSource| {
            for _ in 0..count {
                let trigger = app.db.mail_trigger(&routine.id).unwrap();
                poll_with(&app, &trigger, source);
            }
        };
        let told = || {
            let list = app.db.messages_page(&routine.bot_id, None, 80, None);
            let of = |m: &&crate::db::Message| m.role == "bot" && m.text.contains("Postfach");
            list.iter().filter(of).count()
        };
        polls(10, &Down);
        assert_eq!(told(), 0, "a few hours are no reason yet");
        polls(20, &Down);
        assert_eq!(told(), 1);
        // It worked in between: the next long time counts again.
        polls(1, &Inbox(std::sync::Mutex::default()));
        polls(5, &Down);
        assert_eq!(told(), 1);
        polls(20, &Down);
        assert_eq!(told(), 2);
    }
}
