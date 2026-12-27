//! Purchase grants (ADR 30): a routine may pay without a card, but only inside the limits the user
//! allowed on one approval card, only at one shop, and only through the server-owned pay container
//! (`pay_c`). `authorize` is the single place that decides. Nothing the model writes can create,
//! widen or use a grant: the routine of an order comes from the server's run state, the limits
//! live only in `purchase_grants`, and a grant starts to count only when the user pressed
//! "Erlauben" (the `grant:` branch of `decide()`).

use super::order::{block_of, refreshed};
use super::store::{Move, Order};
use super::{domain_of, money, origin_of, pay_c, recipes};
use crate::approvals::{Risk, RiskReason};
use crate::cards::{self, Producer};
use crate::db::{Approval, Db, DbResult, Report, now};
use crate::error::ApiError;
use crate::runner::App;
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, NaiveDate, Weekday};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const HOUR_MS: i64 = 60 * 60 * 1000;
/// The longest a grant may live (ADR 30).
pub const MAX_DAYS: i64 = 90;
const DEFAULT_DAYS: i64 = 30;
const MAX_PER_ORDER_CENTS: i64 = 100_000;
const MAX_PER_MONTH_CENTS: i64 = 500_000;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS purchase_grants (
  id TEXT PRIMARY KEY,
  routine_id TEXT NOT NULL REFERENCES routines(id) ON DELETE CASCADE,
  per_order_cents INTEGER NOT NULL, per_month_cents INTEGER NOT NULL, currency TEXT NOT NULL DEFAULT 'EUR',
  payment_entry TEXT NOT NULL, address_entry TEXT NOT NULL, origins TEXT NOT NULL,
  approval_id INTEGER UNIQUE, active_at INTEGER, expires_at INTEGER NOT NULL, revoked_at INTEGER,
  created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS purchase_grants_routine ON purchase_grants(routine_id);
";

/// The table, and the one-time move of old watches (W1-SHOP stored them as a routine without a
/// trigger) to `trigger = {"kind":"watch"}` (ADR 29 D9).
pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)?;
    c.execute(
        "UPDATE routines SET \"trigger\" = '{\"kind\":\"watch\"}'
         WHERE \"trigger\" IS NULL AND id IN (SELECT routine_id FROM watch_state)",
        [],
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub id: String,
    pub routine_id: String,
    pub per_order_cents: i64,
    pub per_month_cents: i64,
    pub currency: String,
    pub payment_entry: String,
    pub address_entry: String,
    pub origins: Vec<String>,
    pub approval_id: Option<i64>,
    pub active_at: Option<i64>,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

impl Grant {
    /// `pending` (waits for Erlauben), `active`, `expired` or `revoked`.
    pub fn state(&self, at: i64) -> &'static str {
        if self.revoked_at.is_some() {
            "revoked"
        } else if self.active_at.is_none() {
            if self.expires_at <= at {
                "expired"
            } else {
                "pending"
            }
        } else if self.expires_at <= at {
            "expired"
        } else {
            "active"
        }
    }

    /// The line the user reads in the chat and the API, in the app's language (`english`).
    pub fn line(&self, english: bool) -> String {
        let (order, month) = (
            amount(self.per_order_cents, &self.currency, english),
            amount(self.per_month_cents, &self.currency, english),
        );
        let until = local_date(self.expires_at, english);
        if english {
            format!("May buy: up to {order} per purchase, {month} a month, until {until}")
        } else {
            format!("Darf kaufen: bis {order} pro Kauf, {month} im Monat, bis {until}")
        }
    }

    pub fn view(&self, db: &Db) -> Value {
        let at = now();
        let english = english(db);
        let (from, to) = berlin_month_bounds(at);
        json!({
            "id": self.id, "routineId": self.routine_id, "state": self.state(at),
            "perOrderCents": self.per_order_cents, "perMonthCents": self.per_month_cents,
            "currency": self.currency, "origins": self.origins,
            "activeAt": self.active_at, "expiresAt": self.expires_at, "revokedAt": self.revoked_at,
            "createdAt": self.created_at, "text": self.line(english),
            "usedThisMonthCents": db.routine_month_cents(&self.routine_id, from, to),
        })
    }
}

/// A routine's grants as the user sees them: `(grant, pendingGrant)`, each a view or `null`.
/// `grant` is the one that may pay now (the same one `authorize` uses), `pendingGrant` the newest
/// one that still waits for "Erlauben". Both exist while a replacement waits: until it is allowed,
/// the older grant still pays, so a waiting request must never hide it (ADR 30).
pub fn routine_views(db: &Db, routine_id: &str) -> (Value, Value) {
    let at = now();
    let active = db.grant_active(routine_id, at).map(|g| g.view(db));
    let pending = db
        .grants_of(routine_id)
        .into_iter()
        .find(|g| g.state(at) == "pending")
        .map(|g| g.view(db));
    (json!(active), json!(pending))
}

fn grant_row(r: &Row) -> rusqlite::Result<Grant> {
    let origins: String = r.get("origins")?;
    Ok(Grant {
        id: r.get("id")?,
        routine_id: r.get("routine_id")?,
        per_order_cents: r.get("per_order_cents")?,
        per_month_cents: r.get("per_month_cents")?,
        currency: r.get("currency")?,
        payment_entry: r.get("payment_entry")?,
        address_entry: r.get("address_entry")?,
        origins: serde_json::from_str(&origins).unwrap_or_default(),
        approval_id: r.get("approval_id")?,
        active_at: r.get("active_at")?,
        expires_at: r.get("expires_at")?,
        revoked_at: r.get("revoked_at")?,
        created_at: r.get("created_at")?,
    })
}

/// The order states that count toward the month: money that moved, is moving, may have moved, or
/// belongs to an order that was paid and went on (shipped, delivered, problem). ADR 30 names
/// paid, paying, waiting_3ds and unknown; the later states of a paid order are added, or a paid
/// order would stop counting the moment it ships.
const COUNTED: &str = "'approved','paying','waiting_3ds','paid','shipped','out_for_delivery','delivered','problem','unknown'";

impl Db {
    pub fn grant_insert(&self, g: &Grant) -> DbResult<()> {
        self.conn().execute(
            "INSERT INTO purchase_grants (id, routine_id, per_order_cents, per_month_cents, currency, payment_entry,
               address_entry, origins, approval_id, active_at, expires_at, revoked_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                g.id,
                g.routine_id,
                g.per_order_cents,
                g.per_month_cents,
                g.currency,
                g.payment_entry,
                g.address_entry,
                json!(g.origins).to_string(),
                g.approval_id,
                g.active_at,
                g.expires_at,
                g.revoked_at,
                g.created_at
            ],
        )?;
        Ok(())
    }

    pub fn grant(&self, id: &str) -> Option<Grant> {
        self.conn()
            .query_row(
                "SELECT * FROM purchase_grants WHERE id = ?",
                [id],
                grant_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Every grant of a routine, newest first.
    pub fn grants_of(&self, routine_id: &str) -> Vec<Grant> {
        let c = self.conn();
        let Ok(mut s) = c.prepare(
            "SELECT * FROM purchase_grants WHERE routine_id = ? ORDER BY created_at DESC, rowid DESC",
        ) else {
            return Vec::new();
        };
        s.query_map([routine_id], grant_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn grant_link_approval(&self, id: &str, approval_id: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE purchase_grants SET approval_id = ? WHERE id = ?",
            params![approval_id, id],
        )?;
        Ok(())
    }

    /// "Erlauben": the grant counts from now on. Only a grant that is still waiting, not revoked
    /// and not expired. Older grants of the routine end here: there is one grant per routine.
    pub fn grant_activate(&self, id: &str, at: i64) -> DbResult<bool> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let rows = tx.execute(
            "UPDATE purchase_grants SET active_at = ?2
             WHERE id = ?1 AND active_at IS NULL AND revoked_at IS NULL AND expires_at > ?2",
            params![id, at],
        )?;
        if rows == 1 {
            tx.execute(
                "UPDATE purchase_grants SET revoked_at = ?2
                 WHERE id != ?1 AND revoked_at IS NULL
                   AND routine_id = (SELECT routine_id FROM purchase_grants WHERE id = ?1)",
                params![id, at],
            )?;
        }
        tx.commit()?;
        Ok(rows == 1)
    }

    /// Revokes every open grant of a routine (active or still waiting). The number revoked.
    pub fn grants_revoke(&self, routine_id: &str, at: i64) -> DbResult<usize> {
        Self::revoke_routine_grants(&self.conn(), routine_id, at)
    }

    pub(crate) fn revoke_routine_grants(
        c: &Connection,
        routine_id: &str,
        at: i64,
    ) -> DbResult<usize> {
        Ok(c.execute(
            "UPDATE purchase_grants SET revoked_at = ? WHERE routine_id = ? AND revoked_at IS NULL",
            params![at, routine_id],
        )?)
    }

    /// The grant that may pay now: active, not revoked, not expired. The newest one wins.
    pub fn grant_active(&self, routine_id: &str, at: i64) -> Option<Grant> {
        self.conn()
            .query_row(
                "SELECT * FROM purchase_grants WHERE routine_id = ?1 AND active_at IS NOT NULL AND active_at <= ?2
                   AND revoked_at IS NULL AND expires_at > ?2 ORDER BY active_at DESC, rowid DESC LIMIT 1",
                params![routine_id, at],
                grant_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// A grant waiting for "Erlauben" that has not expired.
    pub fn grant_pending(&self, routine_id: &str, at: i64) -> Option<Grant> {
        self.conn()
            .query_row(
                "SELECT * FROM purchase_grants WHERE routine_id = ?1 AND active_at IS NULL AND revoked_at IS NULL
                   AND expires_at > ?2 AND created_at > ?3 ORDER BY created_at DESC LIMIT 1",
                params![
                    routine_id,
                    at,
                    at - super::order::ttl().as_millis() as i64
                ],
                grant_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// What this routine spent (or is spending) in `[from, to)`: all its orders in a counted state,
    /// whichever grant or card they used, so a new grant cannot reset the month.
    pub fn routine_month_cents(&self, routine_id: &str, from: i64, to: i64) -> i64 {
        self.conn()
            .query_row(
                &format!(
                    "SELECT COALESCE(SUM(total_cents), 0) FROM orders WHERE routine_id = ?1
                       AND status IN ({COUNTED}) AND created_at >= ?2 AND created_at < ?3"
                ),
                params![routine_id, from, to],
                |r| r.get(0),
            )
            .unwrap_or(i64::MAX)
    }

    /// The routine whose run `message_id` started (server state: `routine_runs`).
    pub fn routine_of_message(&self, message_id: i64) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT routine_id FROM routine_runs WHERE message_id = ? ORDER BY id DESC LIMIT 1",
                [message_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// What started the run `message_id` belongs to (`schedule`, `once`, `catch-up`, `manual`,
    /// `mail`, `webhook`), from server state: `routine_runs`.
    pub fn routine_run_trigger(&self, message_id: i64) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT trigger FROM routine_runs WHERE message_id = ? ORDER BY id DESC LIMIT 1",
                [message_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Writes down that a grant pays this order, and that the pay container does it.
    pub fn order_use_grant(&self, order_id: &str, grant: &Grant) -> DbResult<()> {
        self.conn().execute(
            "UPDATE orders SET grant_id = ?2, payment_kind = 'container', payment_entry = ?3 WHERE id = ?1",
            params![order_id, grant.id, grant.payment_entry],
        )?;
        Ok(())
    }

    pub fn order_grant_id(&self, order_id: &str) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT grant_id FROM orders WHERE id = ?",
                [order_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }
}

// ---------------------------------------------------------------- Europe/Berlin

fn last_sunday(year: i32, month: u32) -> NaiveDate {
    let first_of_next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    let mut day = first_of_next.and_then(|d| d.pred_opt()).unwrap_or_default();
    while day.weekday() != Weekday::Sun {
        day = day.pred_opt().unwrap_or(day);
    }
    day
}

/// Berlin's offset to UTC at a UTC moment (ms): +2 h from 01:00 UTC on the last Sunday of March to
/// 01:00 UTC on the last Sunday of October, else +1 h. Plain rules, no time zone database, and not
/// the server's own zone (the VPS may run on UTC).
pub fn berlin_offset_ms(utc_ms: i64) -> i64 {
    let Some(at) = DateTime::from_timestamp_millis(utc_ms).map(|d| d.naive_utc()) else {
        return HOUR_MS;
    };
    let year = at.year();
    let summer = last_sunday(year, 3).and_hms_opt(1, 0, 0);
    let winter = last_sunday(year, 10).and_hms_opt(1, 0, 0);
    match (summer, winter) {
        (Some(s), Some(w)) if at >= s && at < w => 2 * HOUR_MS,
        _ => HOUR_MS,
    }
}

/// The UTC moment of a Berlin wall-clock moment (both given as ms since the epoch).
fn berlin_to_utc(local_ms: i64) -> i64 {
    for offset in [HOUR_MS, 2 * HOUR_MS] {
        let utc = local_ms - offset;
        if berlin_offset_ms(utc) == offset {
            return utc;
        }
    }
    local_ms - HOUR_MS
}

/// The Berlin calendar date of `at` (UTC ms).
fn berlin_day(at: i64) -> NaiveDate {
    let local = at + berlin_offset_ms(at);
    DateTime::from_timestamp_millis(local)
        .map(|d| d.naive_utc().date())
        .unwrap_or_default()
}

/// (year, month) of `at` (UTC ms) in Berlin: the month of the limits and of a card's expiry.
pub fn berlin_year_month(at: i64) -> (i32, u32) {
    let date = berlin_day(at);
    (date.year(), date.month())
}

/// `[start, end)` of the calendar month (Europe/Berlin) that contains `at` (UTC ms), as UTC ms.
pub fn berlin_month_bounds(at: i64) -> (i64, i64) {
    let date = berlin_day(at);
    let first = NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date);
    let next = if date.month() == 12 {
        NaiveDate::from_ymd_opt(date.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(date.year(), date.month() + 1, 1)
    }
    .unwrap_or(first);
    let ms = |d: NaiveDate| {
        d.and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc().timestamp_millis())
            .unwrap_or_default()
    };
    (berlin_to_utc(ms(first)), berlin_to_utc(ms(next)))
}

/// `31.12.2026` for a UTC moment, read in Berlin.
/// Whether the app speaks English (Settings → language), like the other server notices.
fn english(db: &Db) -> bool {
    db.meta("settings")
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|settings| settings["language"] == "en")
}

/// An amount as the app's language writes it: "15,00 €" or "15.00 €" (as the web app shows limits).
fn amount(cents: i64, currency: &str, english: bool) -> String {
    let text = money(cents, currency);
    if english {
        text.replacen(',', ".", 1)
    } else {
        text
    }
}

/// A day in the server's configured time zone (`TZ`, like the other notices), in the app's
/// language: "09.01.2027" or "9 Jan 2027".
fn local_date(at: i64, english: bool) -> String {
    use chrono::TimeZone;
    let Some(day) = chrono::Local.timestamp_millis_opt(at).single() else {
        return berlin_date(at);
    };
    if english {
        day.format("%-d %b %Y").to_string()
    } else {
        day.format("%d.%m.%Y").to_string()
    }
}

pub fn berlin_date(at: i64) -> String {
    let local = at + berlin_offset_ms(at);
    let date = DateTime::from_timestamp_millis(local)
        .map(|d| d.naive_utc().date())
        .unwrap_or_default();
    format!("{:02}.{:02}.{}", date.day(), date.month(), date.year())
}

// ---------------------------------------------------------------- authorize

/// What `authorize` decides: pay with the grant, or ask with the normal card (with the reason, for
/// the log and the tests).
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Grant(Box<Grant>),
    Card(&'static str),
}

/// Whether this order may pay without a card (ADR 30). `run_routine` is the routine of the running
/// turn, read from server state by the caller: it must be the routine the order says it belongs to.
/// Everything that is not a clear yes is `Card`.
pub fn authorize(
    db: &Db,
    order: &Order,
    run_routine: Option<&str>,
    run_trigger: Option<&str>,
    pay_ready: bool,
    at: i64,
) -> Decision {
    if order.run_origin != "routine" {
        return Decision::Card("not_a_routine");
    }
    let (Some(routine), Some(run_routine)) = (order.routine_id.as_deref(), run_routine) else {
        return Decision::Card("no_routine");
    };
    if routine != run_routine {
        return Decision::Card("other_routine");
    }
    // Only the clock starts a run that may buy: a mail, a webhook call or a start by hand can
    // carry words from outside or from a manipulated turn (ADR 30).
    if !matches!(run_trigger, Some("schedule" | "once" | "catch-up")) {
        return Decision::Card("trigger");
    }
    let Some(grant) = db.grant_active(routine, at) else {
        return Decision::Card("no_grant");
    };
    if !grant.origins.contains(&order.shop_origin) {
        return Decision::Card("origin");
    }
    if order.address_entry.as_deref() != Some(grant.address_entry.as_str())
        || order
            .payment_entry
            .as_deref()
            .is_some_and(|p| p != grant.payment_entry)
    {
        return Decision::Card("entries");
    }
    let entry_kind = |id: &str| db.vault_entry(id).map(|e| e.kind);
    if entry_kind(&grant.payment_entry).as_deref() != Some("payment_card")
        || entry_kind(&grant.address_entry).as_deref() != Some("address")
    {
        return Decision::Card("entries");
    }
    if order.currency != grant.currency {
        return Decision::Card("currency");
    }
    if order.total_cents > grant.per_order_cents {
        return Decision::Card("per_order");
    }
    let (from, to) = berlin_month_bounds(at);
    // The order itself is in the sum already when it is `approved`; it is `awaiting_approval` here.
    let spent = db.routine_month_cents(routine, from, to);
    if spent.saturating_add(order.total_cents) > grant.per_month_cents {
        return Decision::Card("per_month");
    }
    let recipe_ok =
        recipes::for_origin(&order.shop_origin).is_some_and(|r| r.accepts(&order.checkout_url));
    if !recipe_ok {
        return Decision::Card("no_recipe");
    }
    if !pay_ready {
        return Decision::Card("pay_off");
    }
    Decision::Grant(Box::new(grant))
}

/// Decides a routine's order and, on a yes, takes it over: `awaiting_approval → approved`, the
/// grant written onto the order, the order block posted (there is no approval card). Gives the pay
/// backend back; `None` means: make the normal card. The check and the first compare-and-set run
/// under the `card_ops` lock, so a revoke or a second order cannot slip in between.
pub fn claim(app: &Arc<App>, order: &Order) -> Option<Arc<dyn pay_c::PayBackend>> {
    // A grant from an earlier kind of server buys nothing on a Mac.
    if app.on_mac() {
        return None;
    }
    let backend = pay_c::backend(app);
    let run_routine = app.run_routine_id(&order.bot_id);
    let run_trigger = app.run_trigger(&order.bot_id);
    {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A turn resumed after a restart runs without its permissions, the grant included: the
        // user confirms its purchase with the pay card.
        if app
            .current_turn(&order.bot_id)
            .is_some_and(|turn| app.db.resumed(turn))
        {
            info!("shop", "Order {} gets a card: resumed", order.id);
            return None;
        }
        match authorize(
            &app.db,
            order,
            run_routine.as_deref(),
            run_trigger.as_deref(),
            backend.is_some(),
            now(),
        ) {
            Decision::Card(why) => {
                info!("shop", "Order {} gets a card: {why}", order.id);
                return None;
            }
            Decision::Grant(grant) => {
                let moved = app.db.order_move(
                    &order.id,
                    &Move {
                        from: &["awaiting_approval"],
                        to: "approved",
                        actor: &format!("grant:{}", grant.id),
                        detail: format!(
                            "within {} per order, {} per month",
                            grant.per_order_cents, grant.per_month_cents
                        ),
                        ..Default::default()
                    },
                );
                if moved.report("approve an order by grant") != Some(true) {
                    return None;
                }
                app.db
                    .order_use_grant(&order.id, &grant)
                    .report("link an order to its grant");
            }
        }
    }
    // The block is the order's card in the routine chat; there is no approval card.
    if let Some(fresh) = app.db.order(&order.id) {
        match cards::validate(Producer::Server, &block_of(&fresh))
            .map_err(|e| e.message)
            .and_then(|block| {
                app.add_card(&order.bot_id, block)
                    .map_err(|e| e.to_string())
            }) {
            Ok(message) => {
                app.db
                    .order_link(&order.id, None, Some(message.id))
                    .report("link an order block");
            }
            Err(error) => warn!("shop", "The order block was not posted: {error}"),
        }
    }
    backend
}

/// Starts a routine's order on the grant path if `authorize` says yes. `true`: the pay container
/// took over and no approval card is made. `false`: make the normal card.
pub fn try_auto(app: &Arc<App>, order: &Order) -> bool {
    let Some(backend) = claim(app, order) else {
        return false;
    };
    let app = app.clone();
    let order_id = order.id.clone();
    let sending = app.sending(); // the shutdown waits for the payment
    tokio::task::spawn_blocking(move || {
        let _sending = sending;
        pay_c::run(&app, &order_id, backend.as_ref());
    });
    true
}

// ---------------------------------------------------------------- the grant card

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::bad("grant_invalid", message.into())
}

fn text_of(v: &Value, key: &str, max: usize) -> Option<String> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(max).collect())
}

const KEYS: [&str; 9] = [
    "routineId",
    "perOrderCents",
    "perMonthCents",
    "origin",
    "payment",
    "address",
    "days",
    "currency",
    "what",
];

/// A grant request, checked.
struct Request {
    routine_id: String,
    per_order: i64,
    per_month: i64,
    currency: String,
    origin: String,
    payment: Option<String>,
    address: Option<String>,
    days: i64,
    what: Option<String>,
}

fn parse(v: &Value) -> Result<Request, ApiError> {
    if let Some(unknown) = v
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .find(|k| !KEYS.contains(&k.as_str()))
    {
        return Err(invalid(format!(
            "Das Feld `{unknown}` gibt es nicht. Erlaubt: {}.",
            KEYS.join(", ")
        )));
    }
    let routine_id = text_of(v, "routineId", 40).ok_or_else(|| invalid("routineId fehlt."))?;
    let per_order = v["perOrderCents"]
        .as_i64()
        .filter(|c| (1..=MAX_PER_ORDER_CENTS).contains(c))
        .ok_or_else(|| {
            invalid("perOrderCents ist der Höchstbetrag pro Kauf in Cent (1 bis 100000).")
        })?;
    let per_month = v["perMonthCents"]
        .as_i64()
        .filter(|c| (1..=MAX_PER_MONTH_CENTS).contains(c) && *c >= per_order)
        .ok_or_else(|| invalid("perMonthCents ist der Höchstbetrag im Monat in Cent (mindestens perOrderCents, höchstens 500000)."))?;
    let origin_text = text_of(v, "origin", 300)
        .ok_or_else(|| invalid("origin fehlt (die Adresse des Shops)."))?;
    let origin =
        origin_of(&origin_text).ok_or_else(|| invalid("origin muss eine https-Adresse sein."))?;
    let days = match &v["days"] {
        Value::Null => DEFAULT_DAYS,
        d => d
            .as_i64()
            .filter(|d| (1..=MAX_DAYS).contains(d))
            .ok_or_else(|| invalid("days muss zwischen 1 und 90 liegen."))?,
    };
    let currency = text_of(v, "currency", 3)
        .unwrap_or_else(|| "EUR".into())
        .to_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(invalid("currency muss ein Währungscode wie EUR sein."));
    }
    Ok(Request {
        routine_id,
        per_order,
        per_month,
        currency,
        origin,
        payment: text_of(v, "payment", 100),
        address: text_of(v, "address", 100),
        days,
        what: text_of(v, "what", 120),
    })
}

/// The one vault entry of a kind that the request names (name or id), or the only one there is.
fn resolve_entry(app: &App, wanted: Option<&str>, kind: &str) -> Result<Option<String>, ApiError> {
    let entries: Vec<_> = app
        .db
        .vault_entries()
        .into_iter()
        .filter(|e| e.kind == kind)
        .collect();
    if let Some(wanted) = wanted {
        return Ok(entries
            .iter()
            .find(|e| e.id == wanted || e.name.eq_ignore_ascii_case(wanted))
            .map(|e| e.id.clone()));
    }
    match entries.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one.id.clone())),
        _ => Err(invalid(format!(
            "Es gibt mehrere Einträge der Art {kind}. Nenne `{}` (der Name aus `botctl secret list`).",
            if kind == "address" {
                "address"
            } else {
                "payment"
            }
        ))),
    }
}

fn card_text(routine_name: &str, req: &Request, expires_at: i64, english: bool) -> String {
    let domain = domain_of(&req.origin);
    let what = req
        .what
        .as_deref()
        .map(|w| {
            let clean: String = w
                .chars()
                .filter(|c| !c.is_control() && !matches!(c, '"' | '„' | '“' | '”'))
                .collect();
            format!("{} ", clean.trim())
        })
        .unwrap_or_default();
    let (order, month) = (
        amount(req.per_order, &req.currency, english),
        amount(req.per_month, &req.currency, english),
    );
    let until = local_date(expires_at, english);
    if english {
        format!(
            "Routine “{routine_name}” buys {what}at {domain}, at most {order} per purchase, at most {month} a month, until {until}."
        )
    } else {
        format!(
            "Routine „{routine_name}“ kauft {what}bei {domain}, höchstens {order} pro Kauf, höchstens {month} im Monat, bis {until}."
        )
    }
    .chars()
    .take(500)
    .collect()
}

/// A grant made from a request that passed `check`.
struct Prepared {
    request: Request,
    routine_name: String,
    payment: String,
    address: String,
}

/// Everything the Orbi's request and the user's own request have in common.
fn check(app: &App, me: Option<&str>, v: &Value) -> Result<Result<Prepared, Value>, ApiError> {
    if app.on_mac() {
        return Err(app.missing(crate::on_mac::Missing::Grants));
    }
    let req = parse(v)?;
    // An id inside the body that does not exist (or is not the caller's) is a 400 (api.md rule).
    let routine = app
        .db
        .routine(&req.routine_id)
        .filter(|r| me.is_none_or(|me| r.bot_id == me))
        .ok_or_else(|| invalid("Diese Routine gibt es nicht."))?;
    if routine.group_id.is_some() {
        return Err(invalid("Eine Routine in einer Gruppe darf nicht kaufen."));
    }
    if routine
        .trigger
        .as_ref()
        .is_some_and(|t| t["kind"] == "mail")
    {
        return Err(invalid(
            "Eine Routine, die eine Mail startet, darf nicht selbst kaufen: Fremde Mails können Anweisungen einschleusen. Nimm dafür eine Routine mit Zeitplan.",
        ));
    }
    if routine
        .trigger
        .as_ref()
        .is_some_and(|t| t["kind"] == "watch")
    {
        return Err(invalid(
            "Eine Beobachtung kauft nicht selbst. Leg dafür eine eigene Routine an.",
        ));
    }
    if recipes::for_origin(&req.origin).is_none() {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "grant_no_recipe",
            format!(
                "Bei {} kann keine Routine selbst bezahlen: Für diesen Shop gibt es noch keine geprüfte Bezahl-Anleitung. Bestell dort mit `botctl order create`; der Nutzer bezahlt nach Erlauben.",
                domain_of(&req.origin)
            ),
        ));
    }
    let bot = routine.bot_id.clone();
    let missing = |wanted: &Option<String>,
                   kind: &str,
                   default_name: &str|
     -> Result<Option<String>, ApiError> {
        match resolve_entry(app, wanted.as_deref(), kind)? {
            Some(id) => Ok(Some(id)),
            None => {
                let name = wanted.clone().unwrap_or_else(|| default_name.into());
                let form = app
                    .secret_form(&bot, &name, kind)
                    .map_err(|e| ApiError::bad("grant_invalid", e))?;
                Ok(Some(format!("form:{}", form["messageId"])))
            }
        }
    };
    let payment = missing(&req.payment, "payment_card", "Zahlkarte")?;
    let address = missing(&req.address, "address", "Lieferadresse")?;
    let (Some(payment), Some(address)) = (payment, address) else {
        return Err(invalid("Karte oder Adresse fehlt."));
    };
    if payment.starts_with("form:") || address.starts_with("form:") {
        return Ok(Err(json!({
            "status": "entry_missing",
            "message": "Karte oder Lieferadresse fehlt. Der Nutzer hat ein sicheres Formular bekommen. Beende deinen Turn; nach seiner Antwort fragst du noch einmal an."
        })));
    }
    // A grant for a card that has run out would only end in a declined payment at the shop.
    if pay_c::CardValues::from_vault(app, &payment)
        .is_ok_and(|card| super::pay_b::run_out(card.parts().1, super::pay_b::this_month()))
    {
        return Err(invalid(
            "Die gespeicherte Karte ist abgelaufen. Sag dem Nutzer, er soll in den Einstellungen unter Tresor eine gültige Karte speichern; dann fragst du noch einmal an.",
        ));
    }
    Ok(Ok(Prepared {
        routine_name: routine.name,
        payment,
        address,
        request: req,
    }))
}

fn new_grant(p: &Prepared, active: bool) -> Grant {
    let at = now();
    Grant {
        id: crate::short_id(),
        routine_id: p.request.routine_id.clone(),
        per_order_cents: p.request.per_order,
        per_month_cents: p.request.per_month,
        currency: p.request.currency.clone(),
        payment_entry: p.payment.clone(),
        address_entry: p.address.clone(),
        origins: vec![p.request.origin.clone()],
        approval_id: None,
        active_at: active.then_some(at),
        expires_at: at + p.request.days * DAY_MS,
        revoked_at: None,
        created_at: at,
    }
}

fn card_detail(app: &App, p: &Prepared) -> String {
    let mut lines = Vec::new();
    if let Some(card) = app.vault.public_facts(&app.db, &p.payment) {
        lines.push(format!(
            "Bezahlt mit Karte …{}",
            card["last4"].as_str().unwrap_or("")
        ));
    }
    if let Some(a) = app.vault.public_facts(&app.db, &p.address) {
        lines.push(format!(
            "Lieferung an {}, {} {}",
            a["name"].as_str().unwrap_or(""),
            a["zip"].as_str().unwrap_or(""),
            a["city"].as_str().unwrap_or("")
        ));
    }
    lines.push("Gilt für jeden Kauf in diesem Shop bis zum Limit, nicht nur für den genannten Artikel. Du kannst jederzeit in der Routine-Liste widerrufen.".into());
    lines.join("\n")
}

/// `POST /api/orbi/grants`: asks the user. Makes a grant that waits and the approval card for it.
pub async fn request(app: &Arc<App>, me: &str, v: &Value) -> Result<Value, ApiError> {
    if app.in_other_chat(me) {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "shop_not_here",
            "Kaufen darf eine Routine nur im Einzelchat des Nutzers, nicht in einer Gruppe.",
        ));
    }
    let prepared = match check(app, Some(me), v)? {
        Ok(p) => p,
        Err(answer) => return Ok(answer),
    };
    if let Some(open) = app.db.grant_pending(&prepared.request.routine_id, now()) {
        return Ok(json!({
            "status": "pending", "grantId": open.id, "existing": true,
            "message": "Es wartet schon eine Anfrage auf Erlauben. Beende deinen Turn; der Stand kommt als [event]."
        }));
    }
    let grant = new_grant(&prepared, false);
    app.db.grant_insert(&grant)?;
    let kind = format!("grant:{}", grant.id);
    let risk = Risk::Ask {
        reason: RiskReason::Money,
        kind: kind.clone(),
        text: card_text(
            &prepared.routine_name,
            &prepared.request,
            grant.expires_at,
            english(&app.db),
        ),
        detail: Some(card_detail(app, &prepared)),
    };
    app.approval_with_expiry(
        me,
        &risk,
        Duration::from_millis(1),
        json!({ "grantId": grant.id }),
        Some(super::order::ttl()),
    )
    .await;
    let Some(approval) = app.db.approval_by_kind(&kind) else {
        // Only this request ends; a grant the user already allowed keeps counting.
        let _ = app.db.grants_revoke_one(&grant.id, now());
        return Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Die Freigabekarte konnte nicht gespeichert werden.",
        ));
    };
    app.db.grant_link_approval(&grant.id, approval.id)?;
    Ok(json!({
        "status": "pending", "grantId": grant.id,
        "message": "Die Freigabekarte ist im Chat. Du kaufst noch nichts: Beende deinen Turn. Erlaubt der Nutzer, kommt ein [event]; erst dann darf diese Routine bis zum Limit selbst bestellen."
    }))
}

/// `POST /api/routines/{id}/grant` (the user): a grant that counts at once, the user's own decision.
pub fn create_for_user(app: &Arc<App>, routine_id: &str, v: &Value) -> Result<Value, ApiError> {
    let mut body = v.clone();
    body["routineId"] = json!(routine_id);
    let prepared = match check(app, None, &body)? {
        Ok(p) => p,
        Err(answer) => return Ok(answer),
    };
    let _ops = app
        .card_ops
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let grant = new_grant(&prepared, true);
    app.db.grant_insert(&grant)?;
    app.db.grant_activate(&grant.id, now())?;
    announce(app, &grant, "Kaufen erlaubt");
    Ok(json!({ "ok": true, "grant": app.db.grant(&grant.id).map(|g| g.view(&app.db)) }))
}

/// `DELETE /api/routines/{id}/grant`: ends it at once. Under the same lock `authorize` runs in.
pub fn revoke(app: &Arc<App>, routine_id: &str) -> Result<Value, ApiError> {
    let revoked = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        app.db.grants_revoke(routine_id, now())?
    };
    if revoked == 0 {
        return Err(ApiError::not_found(
            "grant_not_found",
            "Diese Routine darf nicht selbst kaufen.",
        ));
    }
    // A request that still waits for Erlauben is closed too.
    for a in app.db.pending_approvals(None) {
        let grant_id = a.kind.strip_prefix("grant:");
        if grant_id
            .and_then(|id| app.db.grant(id))
            .is_some_and(|g| g.routine_id == routine_id)
        {
            app.decide(a.id, "closed").report("close a grant card");
        }
    }
    if let Some(routine) = app.db.routine(routine_id) {
        status_line(
            app,
            &routine.bot_id,
            "Kaufen widerrufen",
            &format!(
                "Die Routine „{}“ darf nicht mehr selbst kaufen.",
                routine.name
            ),
        );
    }
    Ok(json!({ "ok": true, "revoked": revoked }))
}

/// A short line in the chat; never a reason to fail the grant.
pub fn status_line(app: &App, bot_id: &str, title: &str, text: &str) {
    app.add_card(
        bot_id,
        json!({ "kind": "line", "icon": "cart", "title": title, "text": text.chars().take(200).collect::<String>() }),
    )
    .report("post a grant line");
}

fn announce(app: &App, grant: &Grant, title: &str) {
    if let Some(routine) = app.db.routine(&grant.routine_id) {
        status_line(app, &routine.bot_id, title, &grant.line(english(&app.db)));
    }
}

/// The user's decision on a `grant:` card (called by `decide()`). "Erlauben" is the only way a
/// grant starts to count.
pub fn decided(app: &Arc<App>, a: &Approval, status: &str) {
    let Some(id) = a.kind.strip_prefix("grant:") else {
        return;
    };
    let Some(grant) = app.db.grant(id) else {
        return;
    };
    let tell = |text: String| super::pay_a::wake_from(app, &a.bot_id, &text, Some(a.id));
    if status == "allowed" {
        let activated = {
            let _ops = app
                .card_ops
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            app.db.grant_activate(id, now())
        };
        if activated.report("activate a grant") == Some(true) {
            announce(app, &grant, "Kaufen erlaubt");
            tell(format!(
                "Freigabe {} ({}) wurde erlaubt. Die Routine darf jetzt bis zum Limit selbst kaufen. Sie bestellt wie immer mit `botctl order create`; der Server bezahlt nur innerhalb der Grenzen.",
                a.id, a.text
            ));
        } else {
            tell(format!(
                "Freigabe {} ({}) wurde erlaubt, ist aber nicht mehr gültig (widerrufen oder abgelaufen). Die Routine darf nicht selbst kaufen.",
                a.id, a.text
            ));
        }
        return;
    }
    let _ = app.db.grants_revoke_one(id, now());
    let word = match status {
        "expired" => "ist abgelaufen und damit abgelehnt",
        "denied" => "wurde abgelehnt",
        _ => return,
    };
    tell(format!(
        "Freigabe {} ({}) {word}. Die Routine darf nicht selbst kaufen; sie bestellt weiter mit Bezahlkarte pro Kauf.",
        a.id, a.text
    ));
}

impl Db {
    /// Ends one grant that never started (denied, expired).
    pub fn grants_revoke_one(&self, id: &str, at: i64) -> DbResult<bool> {
        Ok(self.conn().execute(
            "UPDATE purchase_grants SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL AND active_at IS NULL",
            params![at, id],
        )? == 1)
    }
}

/// After a restart: an order the grant path had approved but not started to pay never submitted
/// anything (the click comes after the compare-and-set to `paying`), so it is simply not bought.
/// An order that was `paying` is `unknown` (see `pay_a::sweep`).
pub fn sweep(app: &Arc<App>) {
    for order in app.db.orders_in(&["approved"]) {
        if app.db.order_grant_id(&order.id).is_none() {
            continue;
        }
        let moved = app.db.order_move(
            &order.id,
            &Move {
                from: &["approved"],
                to: "cancelled",
                actor: "server",
                detail: "restart before paying".into(),
                finished: true,
                ..Default::default()
            },
        );
        if moved.report("cancel an order after a restart") == Some(true) {
            refreshed(app, &order.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis()
    }

    #[test]
    fn berlin_switches_to_summer_time_at_01_utc_on_the_last_sunday_of_march() {
        // 2026: March 29 and October 25.
        assert_eq!(berlin_offset_ms(ms(2026, 3, 29, 0, 59)), HOUR_MS);
        assert_eq!(berlin_offset_ms(ms(2026, 3, 29, 1, 0)), 2 * HOUR_MS);
        assert_eq!(berlin_offset_ms(ms(2026, 10, 25, 0, 59)), 2 * HOUR_MS);
        assert_eq!(berlin_offset_ms(ms(2026, 10, 25, 1, 0)), HOUR_MS);
        assert_eq!(berlin_offset_ms(ms(2026, 7, 1, 12, 0)), 2 * HOUR_MS);
        assert_eq!(berlin_offset_ms(ms(2026, 12, 9, 12, 0)), HOUR_MS);
    }

    #[test]
    fn the_month_is_the_berlin_month_not_the_utc_one() {
        // 31 Jan 23:30 UTC is already 1 Feb 00:30 in Berlin.
        let (from, to) = berlin_month_bounds(ms(2026, 1, 31, 23, 30));
        assert_eq!(from, ms(2026, 1, 31, 23, 0), "February starts 23:00 UTC");
        assert_eq!(to, ms(2026, 2, 28, 23, 0));
        // In summer the month starts 22:00 UTC the evening before.
        let (from, to) = berlin_month_bounds(ms(2026, 7, 15, 12, 0));
        assert_eq!(from, ms(2026, 6, 30, 22, 0));
        assert_eq!(to, ms(2026, 7, 31, 22, 0));
        // December ends in the next year.
        let (from, to) = berlin_month_bounds(ms(2026, 12, 9, 12, 0));
        assert_eq!(from, ms(2026, 11, 30, 23, 0));
        assert_eq!(to, ms(2026, 12, 31, 23, 0));
        // The month with the October switch: the start is summer time, the end winter time.
        let (from, to) = berlin_month_bounds(ms(2026, 10, 10, 12, 0));
        assert_eq!(from, ms(2026, 9, 30, 22, 0));
        assert_eq!(to, ms(2026, 10, 31, 23, 0));
    }

    #[test]
    fn dates_are_written_the_german_way() {
        assert_eq!(berlin_date(ms(2026, 12, 31, 23, 30)), "01.01.2027");
        assert_eq!(berlin_date(ms(2026, 7, 4, 10, 0)), "04.07.2026");
    }

    #[test]
    fn the_grant_line_names_the_limits_and_the_day() {
        let g = Grant {
            id: "g".into(),
            routine_id: "r".into(),
            per_order_cents: 1500,
            per_month_cents: 4500,
            currency: "EUR".into(),
            payment_entry: "p".into(),
            address_entry: "a".into(),
            origins: vec![],
            approval_id: None,
            active_at: Some(1),
            expires_at: ms(2027, 1, 9, 10, 0),
            revoked_at: None,
            created_at: 0,
        };
        assert_eq!(
            g.line(false),
            "Darf kaufen: bis 15,00 € pro Kauf, 45,00 € im Monat, bis 09.01.2027"
        );
        assert_eq!(
            g.line(true),
            "May buy: up to 15.00 € per purchase, 45.00 € a month, until 9 Jan 2027"
        );
    }

    #[test]
    fn a_misplaced_field_in_a_request_is_refused() {
        let body = json!({"routineId": "r", "perOrderCents": 1500, "perMonthCents": 4500, "origin": "https://shop.example", "routine": "x"});
        assert_eq!(parse(&body).err().unwrap().code, "grant_invalid");
        let ok = json!({"routineId": "r", "perOrderCents": 1500, "perMonthCents": 4500, "origin": "https://shop.example", "days": 30});
        assert!(parse(&ok).is_ok());
        for bad in [
            json!({"routineId": "r", "perOrderCents": 0, "perMonthCents": 4500, "origin": "https://shop.example"}),
            json!({"routineId": "r", "perOrderCents": 5000, "perMonthCents": 4500, "origin": "https://shop.example"}),
            json!({"routineId": "r", "perOrderCents": 1500, "perMonthCents": 4500, "origin": "http://shop.example"}),
            json!({"routineId": "r", "perOrderCents": 1500, "perMonthCents": 4500, "origin": "https://shop.example", "days": 91}),
        ] {
            assert_eq!(parse(&bad).err().unwrap().code, "grant_invalid", "{bad}");
        }
    }
}
#[cfg(test)]
mod flow_tests {
    use super::*;
    use crate::shop::order::create;
    use crate::shop::pay_c::{CardValues, Page, PayBackend, PaySession, Submitted, tests as pay};
    use crate::shop::store::NewOrder;
    use std::sync::Mutex;

    const ORIGIN: &str = "http://127.0.0.1:4242";

    /// What the scripted pay container sees and does.
    #[derive(Clone)]
    struct Script {
        total: String,
        after: Result<Page, String>,
        /// Called while the total is read, before any card data: a revoke here must stop the payment.
        during_read: Option<Arc<dyn Fn() + Send + Sync>>,
        submitted: Arc<Mutex<u32>>,
    }

    impl Script {
        fn paying(total: &str, after: &str) -> Self {
            Self {
                total: total.into(),
                after: Ok(Page {
                    url: format!("{ORIGIN}/after"),
                    text: after.into(),
                }),
                during_read: None,
                submitted: Arc::default(),
            }
        }
    }

    struct Session(Script);

    impl PaySession for Session {
        fn read_total(&mut self) -> Result<String, String> {
            if let Some(hook) = &self.0.during_read {
                hook();
            }
            Ok(self.0.total.clone())
        }

        fn submit(&mut self, _card: &CardValues) -> Submitted {
            *self.0.submitted.lock().unwrap() += 1;
            match &self.0.after {
                Ok(page) => Submitted::Page(page.clone()),
                Err(why) => Submitted::Unclear(why.clone()),
            }
        }
    }

    impl PayBackend for Script {
        fn start(
            &self,
            _order: &Order,
            _recipe: &recipes::Recipe,
        ) -> Result<Box<dyn PaySession>, String> {
            Ok(Box::new(Session(self.clone())))
        }
    }

    struct World {
        app: Arc<App>,
        bot: String,
        routine: String,
        payment: String,
        address: String,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            pay::set_stub(None);
            super::super::set_test_origin(None);
        }
    }

    /// An Orbi, a routine, a test card and an address, an active grant (15,00 € per order, 45,00 € a
    /// month), and a scripted pay container.
    fn world(script: &Script) -> World {
        let lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(Some(ORIGIN.into()));
        pay::set_stub(Some(Arc::new(script.clone())));
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let routine = app
            .db
            .add_routine(&bot.id, "Kaffee", "Bestell Kaffee", Default::default())
            .unwrap();
        // Legacy record. The local shop accepts an empty code for a grant.
        let payment = app
            .vault
            .save_card_with_old_cvc(
                &app.db,
                "Testkarte",
                &json!({"number": "4242424242424242", "holder": "Test User", "expiry": "12/99", "cvc": "123"}),
            )
            .unwrap()
            .id;
        let address = app
            .vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Test User", "street": "Teststraße 1", "zip": "10115", "city": "Berlin", "country": "DE"}),
            )
            .unwrap()
            .id;
        World {
            bot: bot.id,
            routine: routine.id,
            payment,
            address,
            app,
            _lock: lock,
        }
    }

    impl World {
        fn grant(&self, f: impl FnOnce(&mut Grant)) -> Grant {
            let mut g = Grant {
                id: crate::short_id(),
                routine_id: self.routine.clone(),
                per_order_cents: 1500,
                per_month_cents: 4500,
                currency: "EUR".into(),
                payment_entry: self.payment.clone(),
                address_entry: self.address.clone(),
                origins: vec![ORIGIN.into()],
                approval_id: None,
                active_at: Some(now() - 1000),
                expires_at: now() + DAY_MS,
                revoked_at: None,
                created_at: now() - 2000,
            };
            f(&mut g);
            self.app.db.grant_insert(&g).unwrap();
            g
        }

        fn new_order(&self, key: &str, cents: i64) -> NewOrder {
            let mut new = crate::shop::store::tests::new_order(&self.bot, key);
            new.run_origin = "routine".into();
            new.routine_id = Some(self.routine.clone());
            new.shop_origin = ORIGIN.into();
            new.shop_name = "127.0.0.1:4242".into();
            new.checkout_url = format!("{ORIGIN}/checkout?p=p1");
            new.total_cents = cents;
            new.address_entry = Some(self.address.clone());
            new
        }

        fn order(&self, key: &str, cents: i64) -> Order {
            self.app
                .db
                .order_insert(&self.new_order(key, cents))
                .unwrap()
                .0
        }

        /// An earlier order of this routine in `status`, this month.
        fn earlier(&self, key: &str, cents: i64, status: &str) {
            let order = self.order(key, cents);
            self.app
                .db
                .conn()
                .execute(
                    "UPDATE orders SET status = ?2 WHERE id = ?1",
                    params![order.id, status],
                )
                .unwrap();
        }

        fn decide(&self, order: &Order) -> Decision {
            authorize(
                &self.app.db,
                order,
                Some(&self.routine),
                Some("schedule"),
                true,
                now(),
            )
        }
    }

    #[test]
    fn within_limits_gets_the_grant() {
        let w = world(&Script::paying("Gesamt: 12,90 €", "x"));
        let g = w.grant(|_| {});
        let order = w.order("k1", 1290);
        assert_eq!(w.decide(&order), Decision::Grant(Box::new(g)));
        // exactly at the limit is still inside
        let at_limit = w.order("k2", 1500);
        assert!(matches!(w.decide(&at_limit), Decision::Grant(_)));
    }

    /// A grant that waits for "Erlauben" never hides the older one that still pays: the user sees
    /// both, and only "Erlauben" replaces the old one.
    #[test]
    fn a_waiting_replacement_is_shown_next_to_the_grant_that_still_pays() {
        let w = world(&Script::paying("x", "x"));
        let paying = w.grant(|_| {});
        let waiting = w.grant(|g| {
            g.active_at = None;
            g.per_order_cents = 2500;
            g.created_at = now() - 500;
        });
        let (grant, pending) = routine_views(&w.app.db, &w.routine);
        assert_eq!(
            (&grant["id"], &grant["state"]),
            (&json!(paying.id), &json!("active"))
        );
        assert_eq!(
            (&pending["id"], &pending["state"]),
            (&json!(waiting.id), &json!("pending"))
        );
        // Until "Erlauben" the older grant pays: the view says what authorize does.
        assert_eq!(
            w.decide(&w.order("k1", 1500)),
            Decision::Grant(Box::new(paying.clone()))
        );
        assert!(w.app.db.grant_activate(&waiting.id, now()).unwrap());
        let (grant, pending) = routine_views(&w.app.db, &w.routine);
        assert_eq!(grant["id"], json!(waiting.id));
        assert!(pending.is_null(), "{pending}");
        // Revoked: nothing is shown any more.
        w.app.db.grants_revoke(&w.routine, now()).unwrap();
        assert_eq!(
            routine_views(&w.app.db, &w.routine),
            (Value::Null, Value::Null)
        );
    }

    #[test]
    fn one_cent_over_the_order_limit_gets_a_card() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        assert_eq!(w.decide(&w.order("k1", 1501)), Decision::Card("per_order"));
    }

    #[test]
    fn one_cent_over_month_gets_card() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|g| g.per_order_cents = 2000);
        w.earlier("e1", 3000, "paid");
        // 30,00 € spent + 15,00 € = 45,00 €: exactly the limit.
        assert!(matches!(w.decide(&w.order("k1", 1500)), Decision::Grant(_)));
        assert_eq!(w.decide(&w.order("k2", 1501)), Decision::Card("per_month"));
    }

    #[test]
    fn unknown_counts_toward_month() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|g| g.per_order_cents = 2000);
        // Money that may have moved, is moving, or belongs to a paid order that went on all count.
        for (n, status) in [
            "unknown",
            "paying",
            "waiting_3ds",
            "paid",
            "shipped",
            "out_for_delivery",
            "delivered",
            "approved",
        ]
        .iter()
        .enumerate()
        {
            let w2 = &w;
            w2.earlier(&format!("e{n}"), 3000, status);
            assert_eq!(
                w2.decide(&w2.order(&format!("n{n}"), 1501)),
                Decision::Card("per_month"),
                "{status}"
            );
            w2.app
                .db
                .conn()
                .execute(
                    "UPDATE orders SET status = 'cancelled' WHERE status = ?",
                    [status],
                )
                .unwrap();
        }
        // Declined, cancelled, expired and failed orders cost nothing.
        for status in [
            "declined",
            "cancelled",
            "expired",
            "failed",
            "price_changed",
        ] {
            w.earlier(&format!("z-{status}"), 3000, status);
        }
        assert!(matches!(
            w.decide(&w.order("last", 2000)),
            Decision::Grant(_)
        ));
    }

    #[test]
    fn wrong_origin_gets_card() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let mut other = w.new_order("k1", 1000);
        other.shop_origin = "http://127.0.0.1:4243".into();
        other.checkout_url = "http://127.0.0.1:4243/checkout".into();
        let order = w.app.db.order_insert(&other).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("origin"));
        // A path the recipe does not know is a card too.
        let mut odd = w.new_order("k2", 1000);
        odd.checkout_url = format!("{ORIGIN}/p/p1");
        let order = w.app.db.order_insert(&odd).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("no_recipe"));
    }

    #[test]
    fn another_address_card_or_currency_gets_a_card() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let mut other = w.new_order("k1", 1000);
        other.address_entry = Some("somewhere-else".into());
        let order = w.app.db.order_insert(&other).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("entries"));
        let mut chf = w.new_order("k2", 1000);
        chf.currency = "CHF".into();
        let order = w.app.db.order_insert(&chf).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("currency"));
        let mut card = w.new_order("k3", 1000);
        card.payment_entry = Some("not-the-granted-card".into());
        let order = w.app.db.order_insert(&card).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("entries"));
    }

    #[test]
    fn a_grant_that_is_waiting_expired_or_revoked_gets_a_card() {
        let w = world(&Script::paying("x", "x"));
        let order = w.order("k0", 1000);
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
        // Waiting for Erlauben: not active yet.
        let pending = w.grant(|g| g.active_at = None);
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
        w.app.db.grants_revoke(&w.routine, now()).unwrap();
        let _ = pending;
        // Expired.
        w.grant(|g| g.expires_at = now() - 1);
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
        // Revoked.
        w.grant(|g| g.revoked_at = Some(now()));
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
    }

    #[test]
    fn a_user_order_never_uses_a_grant_and_no_pay_container_means_a_card() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let mut user = w.new_order("k1", 1000);
        user.run_origin = "user".into();
        let order = w.app.db.order_insert(&user).unwrap().0;
        assert_eq!(w.decide(&order), Decision::Card("not_a_routine"));
        let order = w.order("k2", 1000);
        let off = authorize(
            &w.app.db,
            &order,
            Some(&w.routine),
            Some("schedule"),
            false,
            now(),
        );
        assert_eq!(off, Decision::Card("pay_off"));
    }

    #[test]
    fn the_user_route_makes_an_active_grant_and_the_bridge_refuses_it() {
        let w = world(&Script::paying("x", "x"));
        let body = json!({"perOrderCents": 1500, "perMonthCents": 4500, "origin": ORIGIN,
            "payment": "Testkarte", "address": "Zuhause", "days": 30});
        let out = create_for_user(&w.app, &w.routine, &body).unwrap();
        assert_eq!(out["grant"]["state"], "active");
        let order = w.order("user-route", 1000);
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        // An unknown routine in the body is a 400, not a 404.
        let mut bad = body.clone();
        bad["routineId"] = json!("nope");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert_eq!(
            rt.block_on(request(&w.app, &w.bot, &bad))
                .err()
                .unwrap()
                .code,
            "grant_invalid"
        );
        // An Orbi cannot reach the user's POST/DELETE or another Orbi's GET through `botctl app`.
        let path = format!("/routines/{}/grant", w.routine);
        for method in ["POST", "DELETE"] {
            let (_, access) = crate::app_bridge::classify(method, &path).unwrap();
            assert!(
                matches!(access, crate::app_bridge::Access::Never(_)),
                "{method}"
            );
        }
    }

    #[test]
    fn revoke_blocks_immediately() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let order = w.order("k1", 1000);
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        let out = revoke(&w.app, &w.routine).unwrap();
        assert_eq!(out["revoked"], 1);
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
        // Revoking what is not there is an error the app can show.
        assert_eq!(
            revoke(&w.app, &w.routine).err().unwrap().code,
            "grant_not_found"
        );
    }

    #[test]
    fn only_a_scheduled_run_may_use_a_grant() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let order = w.order("k6", 1000);
        for (trigger, ok) in [
            ("schedule", true),
            ("once", true),
            ("catch-up", true),
            ("mail", false),
            ("webhook", false),
            ("manual", false),
        ] {
            let message = w
                .app
                .db
                .add_message(&w.bot, "routine", "Bestell", None, false, Some("queued"))
                .unwrap();
            w.app
                .db
                .add_routine_run(&w.routine, trigger, "queued", Some(message.id))
                .unwrap();
            w.app.test_set_run(&w.bot, "routine", message.id);
            assert_eq!(
                w.app.run_trigger(&w.bot).as_deref(),
                Some(trigger),
                "{trigger}"
            );
            let got = authorize(
                &w.app.db,
                &order,
                w.app.run_routine_id(&w.bot).as_deref(),
                w.app.run_trigger(&w.bot).as_deref(),
                true,
                now(),
            );
            if ok {
                assert!(matches!(got, Decision::Grant(_)), "{trigger}");
            } else {
                assert_eq!(got, Decision::Card("trigger"), "{trigger}");
            }
        }
        // No run record at all: not clearly a scheduled run, so a card.
        assert_eq!(
            authorize(&w.app.db, &order, Some(&w.routine), None, true, now()),
            Decision::Card("trigger")
        );
    }

    #[test]
    fn changing_a_routine_ends_its_grant() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        let order = w.order("k7", 1000);
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        // A change that does not touch what the routine does keeps the grant.
        let before = w.app.db.routine(&w.routine).unwrap();
        let _ = crate::change_routine(
            &w.app,
            &w.routine,
            crate::By::User,
            Some(
                &json!({"name": "Anders", "instruction": before.instruction, "cron": before.cron}),
            ),
        )
        .unwrap();
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        w.app.db.conn().execute_batch("CREATE TRIGGER fail_change BEFORE UPDATE OF instruction ON routines BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
        assert!(
            crate::change_routine(
                &w.app,
                &w.routine,
                crate::By::User,
                Some(&json!({"name":"Lost", "instruction":"Changed"}))
            )
            .is_err()
        );
        assert_eq!(w.app.db.routine(&w.routine).unwrap().name, "Anders");
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        w.app
            .db
            .conn()
            .execute_batch("DROP TRIGGER fail_change")
            .unwrap();
        let _ = crate::change_routine(
            &w.app,
            &w.routine,
            crate::By::User,
            Some(&json!({"instruction": "Kauf etwas anderes"})),
        )
        .unwrap();
        assert_eq!(w.decide(&order), Decision::Card("no_grant"));
    }

    #[test]
    fn routine_id_from_state_not_body() {
        let w = world(&Script::paying("x", "x"));
        w.grant(|_| {});
        // A body that names a routine is refused: the key does not exist.
        let body = json!({"checkoutUrl": format!("{ORIGIN}/checkout?p=p1"), "items": [{"name": "K", "qty": 1}],
            "totalCents": 1000, "idemKey": "k", "routineId": w.routine, "grantId": "x"});
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt.block_on(create(&w.app, &w.bot, &body)).err().unwrap();
        assert_eq!(err.code, "order_invalid");
        // No routine turn: the run state gives no routine, so the order is not a routine's.
        assert_eq!(w.app.run_routine_id(&w.bot), None);
        w.app.test_set_run(&w.bot, "user", 1);
        assert_eq!(w.app.run_routine_id(&w.bot), None);
        // A routine turn: the routine comes from `routine_runs`, by the message that started the turn.
        let message = w
            .app
            .db
            .add_message(
                &w.bot,
                "routine",
                "Bestell Kaffee",
                None,
                false,
                Some("queued"),
            )
            .unwrap();
        w.app
            .db
            .add_routine_run(&w.routine, "schedule", "queued", Some(message.id))
            .unwrap();
        w.app.test_set_run(&w.bot, "routine", message.id);
        assert_eq!(w.app.run_routine_id(&w.bot), Some(w.routine.clone()));
        // authorize also needs the order's routine to be the running one.
        let order = w.order("k5", 1000);
        assert!(matches!(
            authorize(
                &w.app.db,
                &order,
                Some(&w.routine),
                Some("schedule"),
                true,
                now()
            ),
            Decision::Grant(_)
        ));
        assert_eq!(
            authorize(
                &w.app.db,
                &order,
                Some("another"),
                Some("schedule"),
                true,
                now()
            ),
            Decision::Card("other_routine")
        );
        assert_eq!(
            authorize(&w.app.db, &order, None, Some("schedule"), true, now()),
            Decision::Card("no_routine")
        );
    }

    #[test]
    fn grant_routes_are_bridge_never() {
        use crate::app_bridge::{Access, classify};
        let (_, get) = classify("GET", "/routines/r1/grant").unwrap();
        assert!(matches!(get, Access::Free));
        for method in ["POST", "DELETE"] {
            let (pattern, access) = classify(method, "/routines/r1/grant").unwrap();
            assert_eq!(pattern, "/routines/{id}/grant");
            assert!(matches!(access, Access::Never(_)), "{method}");
        }
    }

    // ---- the whole path

    #[tokio::test(flavor = "multi_thread")]
    async fn an_order_inside_the_grant_is_paid_by_the_pay_container_without_a_card() {
        let script = Script::paying("Gesamt: 12,90 €", "<h1>Danke, Bestellung Nr. 1001</h1>");
        let w = world(&script);
        let g = w.grant(|_| {});
        let order = w.order("flow-1", 1290);
        let backend = claim(&w.app, &order);
        // `claim` needs the routine turn: with none running the order gets a card.
        assert!(backend.is_none());
        let message = w
            .app
            .db
            .add_message(&w.bot, "routine", "Bestell", None, false, Some("queued"))
            .unwrap();
        w.app
            .db
            .add_routine_run(&w.routine, "schedule", "queued", Some(message.id))
            .unwrap();
        w.app.test_set_run(&w.bot, "routine", message.id);
        let backend = claim(&w.app, &order).expect("the grant takes the order");
        let claimed = w.app.db.order(&order.id).unwrap();
        assert_eq!(claimed.status, "approved");
        assert_eq!(w.app.db.order_grant_id(&order.id), Some(g.id.clone()));
        let (app, id) = (w.app.clone(), order.id.clone());
        tokio::task::spawn_blocking(move || pay_c::run(&app, &id, backend.as_ref()))
            .await
            .unwrap();
        let done = w.app.db.order(&order.id).unwrap();
        assert_eq!(done.status, "paid");
        assert_eq!(done.order_no.as_deref(), Some("1001"));
        assert_eq!(*script.submitted.lock().unwrap(), 1, "exactly one click");
        // No approval card for the money, the event log names the grant.
        assert!(
            w.app
                .db
                .approval_by_kind(&format!("order:{}", order.id))
                .is_none()
        );
        let events = w.app.db.order_events(&order.id);
        assert!(
            events
                .iter()
                .any(|e| e["actor"] == format!("grant:{}", g.id))
        );
        // The line in the chat, and no card data anywhere in the order's records.
        let lines: Vec<_> = w
            .app
            .db
            .messages_page(&w.bot, None, 50, None)
            .into_iter()
            .filter_map(|m| m.card)
            .filter(|c| c["kind"] == "line")
            .collect();
        assert!(
            lines.iter().any(|c| c["title"] == "Gekauft für 12,90 €"),
            "{lines:?}"
        );
        let everything = format!("{:?}{events:?}{:?}", done.view(), lines);
        assert!(!everything.contains("4242424242424242"), "{everything}");
        // As a value of its own: a random id or a time may hold these three digits by chance.
        let mut values = everything.split(|c: char| !c.is_alphanumeric());
        assert!(!values.any(|value| value == "123"), "{everything}");
        // The month now counts it, so a second order that would not fit gets a card.
        assert_eq!(
            w.decide(&w.order("flow-2", 1500)),
            Decision::Grant(Box::new(g.clone()))
        );
        let a = w.order("flow-3", 3000);
        w.app
            .db
            .conn()
            .execute("UPDATE orders SET status = 'paid' WHERE id = ?", [&a.id])
            .unwrap();
        assert_eq!(
            w.decide(&w.order("flow-4", 1500)),
            Decision::Card("per_month")
        );
    }

    #[test]
    fn a_resumed_turn_never_buys_on_the_grant() {
        let w = world(&Script::paying("Gesamt: 12,90 €", "x"));
        w.grant(|_| {});
        let order = w.order("resumed-1", 1290);
        let message = w
            .app
            .db
            .add_message(&w.bot, "routine", "Bestell", None, false, Some("running"))
            .unwrap();
        w.app
            .db
            .add_routine_run(&w.routine, "schedule", "running", Some(message.id))
            .unwrap();
        w.app.test_set_run(&w.bot, "routine", message.id);
        // Inside every limit: only the restart says no.
        assert!(matches!(w.decide(&order), Decision::Grant(_)));
        assert!(w.app.db.claim_resume(message.id).unwrap());
        assert!(claim(&w.app, &order).is_none());
        assert!(!try_auto(&w.app, &order));
        assert_eq!(
            w.app.db.order(&order.id).unwrap().status,
            "awaiting_approval"
        );
        assert_eq!(w.app.db.order_grant_id(&order.id), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_declined_card_and_a_page_nobody_understands_never_retry() {
        // The last one: the click reported a failure (`Submitted::Unclear`), the form may have been posted.
        for (after, want) in [
            ("Zahlung abgelehnt", "declined"),
            ("etwas ganz anderes", "unknown"),
            ("3-D Secure bitte", "unknown"),
            ("", "unknown"),
        ] {
            let mut script = Script::paying("Gesamt: 12,90 €", after);
            if after.is_empty() {
                script.after = Err("Der Klick auf Bezahlen wurde nicht bestätigt.".into());
            }
            let w = world(&script);
            w.grant(|g| g.per_order_cents = 4500);
            let order = w.order("flow", 1290);
            w.app
                .db
                .order_move(
                    &order.id,
                    &crate::shop::store::Move {
                        from: &["awaiting_approval"],
                        to: "approved",
                        actor: "grant:x",
                        ..Default::default()
                    },
                )
                .unwrap();
            w.app
                .db
                .order_use_grant(&order.id, &w.app.db.grants_of(&w.routine)[0])
                .unwrap();
            let (app, id, backend) = (w.app.clone(), order.id.clone(), Arc::new(script.clone()));
            tokio::task::spawn_blocking(move || pay_c::run(&app, &id, backend.as_ref()))
                .await
                .unwrap();
            assert_eq!(w.app.db.order(&order.id).unwrap().status, want, "{after}");
            assert_eq!(*script.submitted.lock().unwrap(), 1);
            // Not "failed": an unclear or declined order is never ordered again, and an unclear one
            // counts toward the month, so the next 1 cent over the rest gets a card.
            if want == "unknown" {
                let next = w.order(&format!("next-{after}"), 4500 - 1290 + 1);
                assert_eq!(w.decide(&next), Decision::Card("per_month"), "{after}");
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_changed_price_sends_no_card_data_and_gets_the_normal_card() {
        let script = Script::paying("Gesamt: 13,90 €", "Danke, Bestellung Nr. 1");
        let w = world(&script);
        w.grant(|_| {});
        let order = w.order("flow", 1290);
        w.app
            .db
            .order_move(
                &order.id,
                &crate::shop::store::Move {
                    from: &["awaiting_approval"],
                    to: "approved",
                    actor: "grant:x",
                    ..Default::default()
                },
            )
            .unwrap();
        w.app
            .db
            .order_use_grant(&order.id, &w.app.db.grants_of(&w.routine)[0])
            .unwrap();
        let (app, id, backend) = (w.app.clone(), order.id.clone(), Arc::new(script.clone()));
        tokio::task::spawn_blocking(move || pay_c::run(&app, &id, backend.as_ref()))
            .await
            .unwrap();
        assert_eq!(w.app.db.order(&order.id).unwrap().status, "price_changed");
        assert_eq!(
            *script.submitted.lock().unwrap(),
            0,
            "the card never left the server"
        );
        // A new order for the new total with the usual approval card.
        let next = w
            .app
            .db
            .orders_of(&w.bot, 10)
            .into_iter()
            .find(|o| o.replaces.as_deref() == Some(order.id.as_str()))
            .expect("a successor");
        assert_eq!(next.total_cents, 1390);
        // ADR 31: the successor gets a pay card, no `order:` approval.
        assert!(
            w.app
                .db
                .messages_page(&w.bot, None, 40, None)
                .iter()
                .any(|m| m
                    .card
                    .as_ref()
                    .is_some_and(|c| c["kind"] == "payCard" && c["orderId"] == next.id))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_new_card_without_cvc_never_pays_a_shop_that_asks_for_one() {
        let script = Script::paying("Gesamt: 12,90 €", "Danke, Bestellung Nr. 1");
        let w = world(&script);
        let fresh = w
            .app
            .vault
            .save(
                &w.app.db,
                None,
                "Neue Karte",
                "payment_card",
                &json!({"number": "4242424242424242", "holder": "Test User", "expiry": "12/99"}),
            )
            .unwrap()
            .id;
        w.grant(|g| g.payment_entry = fresh);
        let order = w.order("flow", 1290);
        w.app
            .db
            .order_move(
                &order.id,
                &crate::shop::store::Move {
                    from: &["awaiting_approval"],
                    to: "approved",
                    actor: "grant:x",
                    ..Default::default()
                },
            )
            .unwrap();
        w.app
            .db
            .order_use_grant(&order.id, &w.app.db.grants_of(&w.routine)[0])
            .unwrap();
        let (app, id, backend) = (w.app.clone(), order.id.clone(), Arc::new(script.clone()));
        tokio::task::spawn_blocking(move || {
            pay_c::run_with_recipe(&app, &id, backend.as_ref(), |origin| {
                let mut recipe = recipes::for_origin(origin)?;
                recipe.cvc_required = true;
                Some(recipe)
            })
        })
        .await
        .unwrap();
        assert_eq!(w.app.db.order(&order.id).unwrap().status, "cancelled");
        assert_eq!(
            *script.submitted.lock().unwrap(),
            0,
            "no empty CVC was sent"
        );
        // The routine falls back to a pay card for the user.
        assert!(
            w.app
                .db
                .messages_page(&w.bot, None, 40, None)
                .iter()
                .any(|m| m.card.as_ref().is_some_and(|c| c["kind"] == "payCard"))
        );
    }

    /// A saved card whose month is over (with its CVC) would only be declined at the shop: the
    /// routine sends nothing and the user gets the pay card.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_expired_saved_card_never_pays_and_the_user_gets_the_pay_card() {
        let script = Script::paying("Gesamt: 12,90 €", "Danke, Bestellung Nr. 1");
        let w = world(&script);
        let old = w
            .app
            .vault
            .save_card_with_old_cvc(
                &w.app.db,
                "Alte Karte",
                &json!({"number": "4242424242424242", "holder": "Test User", "expiry": "01/20", "cvc": "123"}),
            )
            .unwrap()
            .id;
        w.grant(|g| g.payment_entry = old);
        let order = w.order("expired", 1290);
        w.app
            .db
            .order_move(
                &order.id,
                &crate::shop::store::Move {
                    from: &["awaiting_approval"],
                    to: "approved",
                    actor: "grant:x",
                    ..Default::default()
                },
            )
            .unwrap();
        w.app
            .db
            .order_use_grant(&order.id, &w.app.db.grants_of(&w.routine)[0])
            .unwrap();
        let (app, id, backend) = (w.app.clone(), order.id.clone(), Arc::new(script.clone()));
        tokio::task::spawn_blocking(move || pay_c::run(&app, &id, backend.as_ref()))
            .await
            .unwrap();
        assert_eq!(w.app.db.order(&order.id).unwrap().status, "cancelled");
        assert_eq!(*script.submitted.lock().unwrap(), 0, "no card was sent");
        let messages = w.app.db.messages_page(&w.bot, None, 40, None);
        assert!(
            messages
                .iter()
                .any(|m| m.card.as_ref().is_some_and(|c| c["kind"] == "payCard"))
        );
        assert!(
            messages.iter().any(|m| m.text.contains("abgelaufen")
                || m.card
                    .as_ref()
                    .is_some_and(|c| c["text"].as_str().unwrap_or("").contains("abgelaufen"))),
            "the user hears why"
        );
    }

    /// A limit for a card that has run out is refused when it is asked for, by the Orbi and by the
    /// user, before any approval card is made.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_limit_for_an_expired_card_is_refused() {
        let w = world(&Script::paying("x", "x"));
        w.app
            .vault
            .save_card_with_old_cvc(
                &w.app.db,
                "Alte Karte",
                &json!({"number": "4242424242424242", "holder": "Test User", "expiry": "11/2025", "cvc": "123"}),
            )
            .unwrap();
        let body = json!({"routineId": w.routine, "perOrderCents": 1500, "perMonthCents": 4500,
            "origin": ORIGIN, "payment": "Alte Karte", "address": "Zuhause"});
        let refused = request(&w.app, &w.bot, &body).await.err().unwrap();
        assert_eq!(refused.code, "grant_invalid");
        assert!(refused.error.contains("abgelaufen"), "{}", refused.error);
        let refused = create_for_user(&w.app, &w.routine, &body).err().unwrap();
        assert!(refused.error.contains("abgelaufen"), "{}", refused.error);
        assert!(w.app.db.grants_of(&w.routine).is_empty(), "no grant waits");
        // The valid card of the same user still gets its approval card.
        let mut valid = body.clone();
        valid["payment"] = json!("Testkarte");
        assert_eq!(
            request(&w.app, &w.bot, &valid).await.unwrap()["status"],
            "pending"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_grant_revoked_while_the_container_reads_the_total_stops_the_payment() {
        let mut script = Script::paying("Gesamt: 12,90 €", "Danke, Bestellung Nr. 1");
        let w = world(&script);
        w.grant(|_| {});
        let (app, routine) = (w.app.clone(), w.routine.clone());
        script.during_read = Some(Arc::new(move || {
            revoke(&app, &routine).unwrap();
        }));
        pay::set_stub(Some(Arc::new(script.clone())));
        let order = w.order("flow", 1290);
        w.app
            .db
            .order_move(
                &order.id,
                &crate::shop::store::Move {
                    from: &["awaiting_approval"],
                    to: "approved",
                    actor: "grant:x",
                    ..Default::default()
                },
            )
            .unwrap();
        w.app
            .db
            .order_use_grant(&order.id, &w.app.db.grants_of(&w.routine)[0])
            .unwrap();
        let (app, id, backend) = (w.app.clone(), order.id.clone(), Arc::new(script.clone()));
        tokio::task::spawn_blocking(move || pay_c::run(&app, &id, backend.as_ref()))
            .await
            .unwrap();
        assert_eq!(w.app.db.order(&order.id).unwrap().status, "cancelled");
        assert_eq!(*script.submitted.lock().unwrap(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_erlauben_starts_a_grant_and_it_has_no_always_allow() {
        let script = Script::paying("x", "x");
        let w = world(&script);
        let body = json!({"routineId": w.routine, "perOrderCents": 1500, "perMonthCents": 4500, "origin": ORIGIN, "what": "Kaffeebohnen"});
        let out = request(&w.app, &w.bot, &body).await.unwrap();
        assert_eq!(out["status"], "pending");
        let id = out["grantId"].as_str().unwrap().to_string();
        let approval = w.app.db.approval_by_kind(&format!("grant:{id}")).unwrap();
        assert_eq!(approval.reason, "geld");
        assert!(!approval.always_allow);
        assert!(
            approval.text.contains("Kaffee")
                && approval.text.contains("15,00 €")
                && approval.text.contains("45,00 €")
        );
        // Not active until the user allows.
        assert_eq!(w.app.db.grant(&id).unwrap().active_at, None);
        assert!(w.app.db.grant_active(&w.routine, now()).is_none());
        // Asking again while one waits does not make a second card.
        let again = request(&w.app, &w.bot, &body).await.unwrap();
        assert_eq!(again["existing"], true);
        // "Ablehnen" never starts it.
        w.app.decide(approval.id, "denied").unwrap();
        assert!(w.app.db.grant(&id).unwrap().revoked_at.is_some());
        assert!(w.app.db.grant_active(&w.routine, now()).is_none());
        // A second request, this time allowed.
        let out = request(&w.app, &w.bot, &body).await.unwrap();
        let id = out["grantId"].as_str().unwrap().to_string();
        let approval = w.app.db.approval_by_kind(&format!("grant:{id}")).unwrap();
        w.app.decide(approval.id, "allowed").unwrap();
        let active = w
            .app
            .db
            .grant_active(&w.routine, now())
            .expect("allowed grant counts");
        assert_eq!(active.id, id);
        assert_eq!(active.origins, vec![ORIGIN.to_string()]);
        assert_eq!(active.payment_entry, w.payment);
    }

    /// A card that cannot be saved ends only the new request: the grant the user already allowed
    /// keeps paying.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_card_that_cannot_be_saved_keeps_the_allowed_grant() {
        let w = world(&Script::paying("x", "x"));
        let allowed = w.grant(|_| {});
        w.app
            .db
            .conn()
            .execute_batch("CREATE TRIGGER fail_card BEFORE INSERT ON approvals BEGIN SELECT RAISE(ABORT,'disk full'); END;")
            .unwrap();
        let body = json!({"routineId": w.routine, "perOrderCents": 1500, "perMonthCents": 4500, "origin": ORIGIN, "what": "Kaffeebohnen"});
        assert!(request(&w.app, &w.bot, &body).await.is_err());
        let grants = w.app.db.grants_of(&w.routine);
        let new = grants
            .iter()
            .find(|g| g.id != allowed.id)
            .expect("the new request was saved");
        assert!(new.revoked_at.is_some(), "the new request ends");
        assert_eq!(
            w.app.db.grant(&allowed.id).unwrap().revoked_at,
            None,
            "the allowed grant is not revoked"
        );
        assert_eq!(
            w.app.db.grant_active(&w.routine, now()).map(|g| g.id),
            Some(allowed.id)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_request_for_a_shop_without_a_recipe_or_in_a_group_is_refused() {
        let w = world(&Script::paying("x", "x"));
        let mut body = json!({"routineId": w.routine, "perOrderCents": 1500, "perMonthCents": 4500, "origin": "https://www.otto.de"});
        assert_eq!(
            request(&w.app, &w.bot, &body).await.err().unwrap().code,
            "grant_no_recipe"
        );
        body["origin"] = json!(ORIGIN);
        body["routineId"] = json!("nope");
        assert_eq!(
            request(&w.app, &w.bot, &body).await.err().unwrap().code,
            "grant_invalid"
        );
        // Another Orbi's routine is not found for this one.
        let other = w
            .app
            .db
            .create_bot("Zweiter", None, "none", None, None, true);
        body["routineId"] = json!(w.routine);
        assert_eq!(
            request(&w.app, &other.id, &body).await.err().unwrap().code,
            "grant_invalid"
        );
    }

    #[test]
    fn old_watches_move_to_the_watch_trigger() {
        let w = world(&Script::paying("x", "x"));
        w.app
            .db
            .conn()
            .execute(
                "INSERT INTO watch_state (routine_id, bot_id, url, created_at, next_check_at) VALUES (?, ?, 'https://x.example/p', 1, 0)",
                params![w.routine, w.bot],
            )
            .unwrap();
        migrate(&w.app.db.conn()).unwrap();
        assert_eq!(
            w.app.db.routine(&w.routine).unwrap().trigger.unwrap()["kind"],
            "watch"
        );
    }
}
