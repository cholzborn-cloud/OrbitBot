//! What a mail trigger stores (step 7, ADR 29 D6): the trigger of a routine, the mails it saw and
//! what became of each. Additive; nothing is deleted except mail events after 30 days.

use crate::db::{Db, DbResult, now};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

/// Columns added to old tables. Adding one that exists is skipped.
const COLUMNS: [(&str, &str, &str); 4] = [
    ("routines", "\"trigger\"", "TEXT"),
    ("mail_events", "reply_to", "TEXT"),
    ("mail_triggers", "floor", "INTEGER"),
    ("mail_triggers", "down_s", "INTEGER NOT NULL DEFAULT 0"),
];

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS mail_triggers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  routine_id TEXT NOT NULL UNIQUE REFERENCES routines(id) ON DELETE CASCADE,
  toolkit TEXT NOT NULL, account_id TEXT NOT NULL, account_email TEXT NOT NULL DEFAULT '',
  filters TEXT NOT NULL DEFAULT '{}', only_if TEXT, cursor INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'active', error TEXT,
  next_poll_at INTEGER NOT NULL DEFAULT 0, backoff_s INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  floor INTEGER, down_s INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS mail_triggers_due ON mail_triggers(status, next_poll_at);
CREATE TABLE IF NOT EXISTS mail_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  trigger_id INTEGER NOT NULL REFERENCES mail_triggers(id) ON DELETE CASCADE,
  message_key TEXT NOT NULL, thread_id TEXT, header_message_id TEXT,
  from_addr TEXT NOT NULL DEFAULT '', subject TEXT NOT NULL DEFAULT '',
  received_at INTEGER NOT NULL DEFAULT 0, quote TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'new',
  message_id INTEGER, created_at INTEGER NOT NULL, reply_to TEXT,
  UNIQUE(trigger_id, message_key));
CREATE INDEX IF NOT EXISTS mail_events_age ON mail_events(trigger_id, created_at);
";

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column, kind) in COLUMNS {
        crate::db::add_column(c, table, &format!("{column} {kind}"))?;
    }
    c.execute_batch(SCHEMA)
}

#[derive(Clone, Debug)]
pub struct MailTrigger {
    pub id: i64,
    pub routine_id: String,
    pub toolkit: String,
    pub account_id: String,
    pub account_email: String,
    /// From-globs; empty = every sender.
    pub from: Vec<String>,
    /// The subject must contain this (any case); empty = any subject.
    pub subject: String,
    pub only_if: Option<String>,
    /// The newest received time (ms) that was seen; older mail is never processed.
    pub cursor: i64,
    /// active, paused, error_auth, error_quota or error_upstream
    pub status: String,
    pub error: Option<String>,
    pub backoff_s: i64,
    /// When the poll was due (ms); 0 for a trigger that was never polled.
    pub next_poll_at: i64,
}

impl MailTrigger {
    /// The `trigger` of a routine as the user's routes show it.
    pub fn view(&self) -> Value {
        json!({
            "kind": "mail", "toolkit": self.toolkit, "accountId": self.account_id,
            "accountEmail": self.account_email, "from": self.from, "subject": self.subject,
            "onlyIf": self.only_if, "status": self.status,
            // Without the address the own-mail guard is off: the user is told.
            "error": self.error.clone().or_else(|| {
                self.account_email.is_empty().then(|| "Postfach-Adresse unbekannt".to_string())
            }),
        })
    }
}

#[derive(Clone, Debug)]
pub struct MailEvent {
    pub id: i64,
    pub trigger_id: i64,
    pub message_key: String,
    pub thread_id: Option<String>,
    pub from_addr: String,
    pub subject: String,
    pub received_at: i64,
    /// The start of the mail text (one line, at most 500 characters), for the reply card.
    pub quote: String,
    pub outcome: String,
    pub message_id: Option<i64>,
    pub created_at: i64,
    /// The one address the sender wants answers at, when it is another one than `from_addr`.
    pub reply_to: Option<String>,
}

impl MailEvent {
    pub fn view(&self) -> Value {
        json!({
            "id": self.id, "from": self.from_addr, "subject": self.subject,
            "receivedAt": self.received_at,
            // `silent_said` is a `still` that waits for the end of its turn.
            "outcome": if self.outcome == "silent_said" { "run" } else { self.outcome.as_str() },
            "messageId": self.message_id, "at": self.created_at,
        })
    }
}

fn trigger_row(r: &Row) -> rusqlite::Result<MailTrigger> {
    let filters: Value =
        serde_json::from_str(&r.get::<_, String>("filters")?).unwrap_or(Value::Null);
    Ok(MailTrigger {
        id: r.get("id")?,
        routine_id: r.get("routine_id")?,
        toolkit: r.get("toolkit")?,
        account_id: r.get("account_id")?,
        account_email: r.get("account_email")?,
        from: filters["from"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        subject: filters["subject"].as_str().unwrap_or("").to_string(),
        only_if: r.get("only_if")?,
        cursor: r.get("cursor")?,
        status: r.get("status")?,
        error: r.get("error")?,
        backoff_s: r.get("backoff_s")?,
        next_poll_at: r.get("next_poll_at")?,
    })
}

fn event_row(r: &Row) -> rusqlite::Result<MailEvent> {
    Ok(MailEvent {
        id: r.get("id")?,
        trigger_id: r.get("trigger_id")?,
        message_key: r.get("message_key")?,
        thread_id: r.get("thread_id")?,
        from_addr: r.get("from_addr")?,
        subject: r.get("subject")?,
        received_at: r.get("received_at")?,
        quote: r.get("quote")?,
        outcome: r.get("outcome")?,
        message_id: r.get("message_id")?,
        created_at: r.get("created_at")?,
        reply_to: r.get("reply_to")?,
    })
}

/// What a new mail brings to the store.
pub struct NewEvent<'a> {
    pub key: &'a str,
    pub thread_id: Option<&'a str>,
    pub header_message_id: Option<&'a str>,
    pub from: &'a str,
    pub subject: &'a str,
    pub received_at: i64,
    pub quote: &'a str,
    pub reply_to: Option<&'a str>,
}

/// So much older than the newest mail a mail may be that a mailbox lists late.
pub const LATE_MS: i64 = 3_600_000;
/// After this long without the mailbox the chat says so.
const DOWN_S: i64 = 6 * 3600;

impl Db {
    /// From which time on a mail counts as new. A mailbox may list a mail late, so a poll looks back a
    /// little: what it saw before is recorded. Never before the routine began to watch, and not for
    /// Outlook, where a mail that is moved gets a new id and would look new.
    pub fn mail_from(&self, trigger: &MailTrigger) -> i64 {
        if trigger.toolkit != "gmail" {
            return trigger.cursor;
        }
        let floor: Option<i64> = self
            .conn()
            .query_row(
                "SELECT floor FROM mail_triggers WHERE id = ?",
                [trigger.id],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        floor.map_or(trigger.cursor, |floor| {
            floor.max(trigger.cursor - LATE_MS).min(trigger.cursor)
        })
    }

    /// The mailbox did not answer again after a wait of `waited_s`. The waits count, not the clock: a
    /// computer that slept did not try. True once, when it is time to tell the user, and for one routine
    /// of a mailbox only.
    pub fn mail_is_down(&self, trigger: &MailTrigger, waited_s: i64) -> DbResult<bool> {
        let c = self.conn();
        c.execute(
            "UPDATE mail_triggers SET down_s = down_s + ?2 WHERE id = ?1 AND down_s >= 0",
            params![trigger.id, waited_s],
        )?;
        let due = c.execute(
            "UPDATE mail_triggers SET down_s = -1 WHERE id = ?1 AND down_s >= ?2",
            params![trigger.id, DOWN_S],
        )?;
        let others: i64 = c.query_row(
            "SELECT COUNT(*) FROM mail_triggers WHERE account_id = ?1 AND id != ?2 AND down_s = -1 AND status != 'paused'",
            params![trigger.account_id, trigger.id],
            |r| r.get(0),
        )?;
        Ok(due > 0 && others == 0)
    }

    /// The run of a recorded mail could not start: the mail is new again. False when the run is there.
    pub fn forget_unstarted_mail(&self, event_id: i64) -> DbResult<bool> {
        Ok(self.conn().execute(
            "DELETE FROM mail_events WHERE id = ?1 AND NOT EXISTS
               (SELECT 1 FROM mail_triggers t
                JOIN routine_runs r ON r.routine_id = t.routine_id AND r.trigger = 'mail'
                JOIN messages m ON m.id = r.message_id
                WHERE t.id = mail_events.trigger_id
                  AND instr(m.text, char(10) || '  \"eventId\": ' || ?1 || ',') > 0)",
            [event_id],
        )? > 0)
    }

    /// Makes (or replaces) the trigger of a routine and writes it into `routines.trigger`. The
    /// cursor starts at now: old mail is not processed. The same account keeps its cursor.
    #[cfg(test)]
    pub fn save_mail_trigger(&self, routine_id: &str, spec: &MailTrigger) -> DbResult<()> {
        Self::write_mail_trigger(&self.conn(), routine_id, spec)
    }

    pub(crate) fn write_mail_trigger(
        c: &Connection,
        routine_id: &str,
        spec: &MailTrigger,
    ) -> DbResult<()> {
        let filters = json!({"from": spec.from, "subject": spec.subject}).to_string();
        let at = now();
        c.execute(
            "INSERT INTO mail_triggers (routine_id, toolkit, account_id, account_email, filters, only_if, cursor, status, created_at, updated_at, floor)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', ?7, ?7, ?7)
             ON CONFLICT(routine_id) DO UPDATE SET filters = ?5, only_if = ?6, updated_at = ?7,
               cursor = CASE WHEN mail_triggers.account_id = ?3 AND mail_triggers.toolkit = ?2 THEN mail_triggers.cursor ELSE ?7 END,
               floor = CASE WHEN mail_triggers.account_id = ?3 AND mail_triggers.toolkit = ?2 THEN mail_triggers.floor ELSE ?7 END,
               toolkit = ?2, account_id = ?3, account_email = ?4",
            params![
                routine_id,
                spec.toolkit,
                spec.account_id,
                spec.account_email,
                filters,
                spec.only_if,
                at
            ],
        )?;
        let stored = json!({
            "kind": "mail", "toolkit": spec.toolkit, "accountId": spec.account_id,
            "from": spec.from, "subject": spec.subject, "onlyIf": spec.only_if,
        });
        c.execute(
            "UPDATE routines SET \"trigger\" = ?, cron = '', once_at = NULL WHERE id = ?",
            params![stored.to_string(), routine_id],
        )?;
        Ok(())
    }

    /// A routine goes back to its schedule: the trigger and its events go.
    pub(crate) fn clear_mail_trigger(c: &Connection, routine_id: &str) -> DbResult<()> {
        c.execute(
            "DELETE FROM mail_triggers WHERE routine_id = ?",
            [routine_id],
        )?;
        c.execute(
            "UPDATE routines SET \"trigger\" = NULL WHERE id = ?",
            [routine_id],
        )?;
        Ok(())
    }

    pub fn mail_trigger(&self, routine_id: &str) -> Option<MailTrigger> {
        self.conn()
            .query_row(
                "SELECT * FROM mail_triggers WHERE routine_id = ?",
                [routine_id],
                trigger_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Triggers to poll now: not paused, and their time has come.
    pub fn due_mail_triggers(&self, at: i64) -> Vec<MailTrigger> {
        let c = self.conn();
        let mut s = c
            .prepare(
                "SELECT * FROM mail_triggers WHERE status != 'paused' AND next_poll_at <= ? ORDER BY next_poll_at",
            )
            .unwrap();
        s.query_map([at], trigger_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Pause or resume. Resuming sets the cursor to now (nothing from the pause is processed).
    pub fn set_mail_trigger_paused(&self, routine_id: &str, paused: bool) -> DbResult<()> {
        Self::write_mail_pause(&self.conn(), routine_id, paused)
    }

    pub(crate) fn write_mail_pause(c: &Connection, routine_id: &str, paused: bool) -> DbResult<()> {
        let at = now();
        if paused {
            c.execute(
                "UPDATE mail_triggers SET status = 'paused', updated_at = ?2 WHERE routine_id = ?1",
                params![routine_id, at],
            )?;
        } else {
            c.execute(
                "UPDATE mail_triggers SET status = 'active', error = NULL, backoff_s = 0, next_poll_at = 0, down_s = 0, cursor = ?2, floor = ?2, updated_at = ?2 WHERE routine_id = ?1 AND status = 'paused'",
                params![routine_id, at],
            )?;
        }
        Ok(())
    }

    /// Moves a trigger to a new status and plans the next poll. A paused trigger stays paused.
    pub fn set_mail_status(
        &self,
        id: i64,
        status: &str,
        error: Option<&str>,
        next_poll_at: i64,
        backoff_s: i64,
    ) -> DbResult<bool> {
        let changed = self.conn().execute(
            "UPDATE mail_triggers SET status = ?2, error = ?3, next_poll_at = ?4, backoff_s = ?5, updated_at = ?6
             WHERE id = ?1 AND status != 'paused'",
            params![id, status, error, next_poll_at, backoff_s, now()],
        )?;
        Ok(changed > 0)
    }

    /// The same, but true only for the one call that moved the trigger into `status`.
    pub fn enter_mail_status(
        &self,
        id: i64,
        status: &str,
        error: Option<&str>,
        next_poll_at: i64,
        backoff_s: i64,
    ) -> DbResult<bool> {
        let changed = self.conn().execute(
            "UPDATE mail_triggers SET status = ?2, error = ?3, next_poll_at = ?4, backoff_s = ?5, updated_at = ?6
             WHERE id = ?1 AND status NOT IN (?2, 'paused')",
            params![id, status, error, next_poll_at, backoff_s, now()],
        )?;
        Ok(changed > 0)
    }

    /// After a good poll: active, the cursor moved on, the next poll planned.
    pub fn mail_polled(&self, id: i64, cursor: i64, next_poll_at: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE mail_triggers SET status = 'active', error = NULL, backoff_s = 0, down_s = 0, floor = COALESCE(floor, cursor), cursor = MAX(cursor, ?2), next_poll_at = ?3, updated_at = ?4
             WHERE id = ?1 AND status != 'paused'",
            params![id, cursor, next_poll_at, now()],
        )?;
        Ok(())
    }

    /// Whether another routine already waits for the same lost mailbox.
    pub fn mailbox_missed_elsewhere(&self, trigger: &MailTrigger) -> bool {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM mail_triggers WHERE account_id = ?1 AND id != ?2 AND status = 'error_auth'",
                params![trigger.account_id, trigger.id],
                |r| r.get::<_, i64>(0),
            )
            .is_ok_and(|others| others > 0)
    }

    /// An account the user connected again replaces the lost one.
    /// The mailbox address goes with it: the loop guard and the routine label read it.
    pub fn set_mail_account(&self, id: i64, account_id: &str, email: &str) -> DbResult<()> {
        let c = self.conn();
        c.execute(
            "UPDATE mail_triggers SET account_id = ?2, account_email = ?4, floor = cursor, updated_at = ?3 WHERE id = ?1",
            params![id, account_id, now(), email],
        )?;
        c.execute(
            "UPDATE routines SET \"trigger\" = json_set(\"trigger\", '$.accountId', ?2, '$.accountEmail', ?3)
             WHERE \"trigger\" IS NOT NULL AND id = (SELECT routine_id FROM mail_triggers WHERE id = ?1)",
            params![id, account_id, email],
        )?;
        Ok(())
    }

    /// Fills in the address of a mailbox that was unknown when the trigger was saved.
    pub fn set_mail_email(&self, id: i64, email: &str) -> DbResult<()> {
        let c = self.conn();
        c.execute(
            "UPDATE mail_triggers SET account_email = ?2 WHERE id = ?1",
            params![id, email],
        )?;
        c.execute(
            "UPDATE routines SET \"trigger\" = json_set(\"trigger\", '$.accountEmail', ?2)
             WHERE \"trigger\" IS NOT NULL AND id = (SELECT routine_id FROM mail_triggers WHERE id = ?1)",
            params![id, email],
        )?;
        Ok(())
    }

    /// Records a mail. None: this trigger saw that mail before (so nothing may run for it again).
    pub fn insert_mail_event(&self, trigger_id: i64, e: &NewEvent) -> DbResult<Option<i64>> {
        let c = self.conn();
        let rows = c.execute(
            "INSERT INTO mail_events (trigger_id, message_key, thread_id, header_message_id, from_addr, subject, received_at, quote, created_at, reply_to)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(trigger_id, message_key) DO NOTHING",
            params![
                trigger_id,
                e.key,
                e.thread_id,
                e.header_message_id,
                e.from,
                e.subject,
                e.received_at,
                e.quote,
                now(),
                e.reply_to
            ],
        )?;
        Ok((rows == 1).then(|| c.last_insert_rowid()))
    }

    pub fn set_mail_outcome(
        &self,
        event_id: i64,
        outcome: &str,
        message_id: Option<i64>,
    ) -> DbResult<()> {
        self.conn().execute(
            "UPDATE mail_events SET outcome = ?2, message_id = COALESCE(?3, message_id) WHERE id = ?1",
            params![event_id, outcome, message_id],
        )?;
        Ok(())
    }

    /// How many messages the Orbi posted into its chat after a message (cards included).
    pub fn bot_posts_after(&self, bot_id: &str, after: i64) -> i64 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE bot_id = ?1 AND id > ?2 AND role = 'bot'",
                params![bot_id, after],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// The event of the routine message that ran for it.
    pub fn mail_event_of_message(&self, message_id: i64) -> Option<MailEvent> {
        self.conn()
            .query_row(
                "SELECT * FROM mail_events WHERE message_id = ? ORDER BY id DESC LIMIT 1",
                [message_id],
                event_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// An event with the trigger it belongs to and the Orbi whose routine that is.
    pub fn mail_event_with_owner(&self, id: i64) -> Option<(MailEvent, MailTrigger, String)> {
        let event = self
            .conn()
            .query_row("SELECT * FROM mail_events WHERE id = ?", [id], event_row)
            .optional()
            .ok()
            .flatten()?;
        let trigger = self
            .conn()
            .query_row(
                "SELECT * FROM mail_triggers WHERE id = ?",
                [event.trigger_id],
                trigger_row,
            )
            .optional()
            .ok()
            .flatten()?;
        let bot = self.routine(&trigger.routine_id)?.bot_id;
        Some((event, trigger, bot))
    }

    /// The newest events of a routine's trigger, newest first.
    pub fn mail_events(&self, routine_id: &str, limit: i64) -> Vec<MailEvent> {
        let c = self.conn();
        let mut s = c
            .prepare(
                "SELECT e.* FROM mail_events e JOIN mail_triggers t ON t.id = e.trigger_id
                 WHERE t.routine_id = ? ORDER BY e.id DESC LIMIT ?",
            )
            .unwrap();
        s.query_map(params![routine_id, limit], event_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Mails of this trigger that started a run since `since` (ms).
    pub fn mail_runs_since(&self, trigger_id: i64, since: i64) -> i64 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM mail_events WHERE trigger_id = ? AND outcome IN ('run', 'still', 'silent_said') AND created_at > ?",
                params![trigger_id, since],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Whether this mail was recorded before.
    pub fn mail_event_known(&self, trigger_id: i64, key: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM mail_events WHERE trigger_id = ? AND message_key = ?)",
                params![trigger_id, key],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// After a start: a mail that was recorded when the server ended, but whose run was not, is
    /// forgotten, so the next poll reads it again.
    pub fn forget_cut_mails(&self) -> DbResult<usize> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        // The run was saved and only its note is missing: the data of the run names the event.
        tx.execute(
            "UPDATE mail_events SET outcome = 'run', message_id = started.message
             FROM (SELECT e.id AS event, m.id AS message FROM mail_events e
                   JOIN mail_triggers t ON t.id = e.trigger_id
                   JOIN routine_runs r ON r.routine_id = t.routine_id AND r.trigger = 'mail'
                   JOIN messages m ON m.id = r.message_id
                   WHERE e.outcome = 'new'
                     AND instr(m.text, char(10) || '  \"eventId\": ' || e.id || ',') > 0) AS started
             WHERE mail_events.id = started.event",
            [],
        )?;
        let cut = tx.execute("DELETE FROM mail_events WHERE outcome = 'new'", [])?;
        tx.commit()?;
        Ok(cut)
    }

    /// Mail events older than `before` (ms) go. Not those a poll reads again (from the cursor on):
    /// in a quiet mailbox the newest mail would look new after 30 days and run once more.
    pub fn prune_mail_events(&self, before: i64) -> DbResult<usize> {
        Ok(self.conn().execute(
            "DELETE FROM mail_events WHERE created_at < ?1 AND NOT EXISTS
               (SELECT 1 FROM mail_triggers t WHERE t.id = trigger_id AND mail_events.received_at >= t.cursor - ?2)",
            [before, LATE_MS],
        )?)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn trigger() -> MailTrigger {
        MailTrigger {
            id: 0,
            routine_id: String::new(),
            toolkit: "gmail".into(),
            account_id: "ca_1".into(),
            account_email: "me@example.org".into(),
            from: vec!["*@example.com".into()],
            subject: "Rechnung".into(),
            only_if: Some("es geht um Geld".into()),
            cursor: 0,
            status: "active".into(),
            error: None,
            backoff_s: 0,
            next_poll_at: 0,
        }
    }

    fn event(key: &str) -> NewEvent<'_> {
        NewEvent {
            key,
            thread_id: Some("t1"),
            header_message_id: None,
            from: "a@example.com",
            subject: "Hallo",
            received_at: 5,
            quote: "Hallo Welt",
            reply_to: None,
        }
    }

    fn routine(app: &crate::runner::App) -> crate::db::Routine {
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        app.db
            .add_routine(&bot.id, "Post", "Lies die Mail", Default::default())
            .unwrap()
    }

    #[test]
    fn migrating_twice_keeps_the_data() {
        let app = crate::runner::test_app();
        let r = routine(&app);
        app.db.save_mail_trigger(&r.id, &trigger()).unwrap();
        {
            let c = app.db.conn();
            migrate(&c).unwrap();
            migrate(&c).unwrap();
        }
        assert!(app.db.mail_trigger(&r.id).is_some());
        let r = app.db.routine(&r.id).unwrap();
        assert_eq!(r.trigger.unwrap()["kind"], "mail");
        assert!(r.cron.is_empty() && r.once_at.is_none());
    }

    #[test]
    fn the_same_mail_is_recorded_once() {
        let app = crate::runner::test_app();
        let r = routine(&app);
        app.db.save_mail_trigger(&r.id, &trigger()).unwrap();
        let t = app.db.mail_trigger(&r.id).unwrap();
        assert!(
            app.db
                .insert_mail_event(t.id, &event("m1"))
                .unwrap()
                .is_some()
        );
        assert!(
            app.db
                .insert_mail_event(t.id, &event("m1"))
                .unwrap()
                .is_none()
        );
        assert!(
            app.db
                .insert_mail_event(t.id, &event("m2"))
                .unwrap()
                .is_some()
        );
        assert_eq!(app.db.mail_events(&r.id, 10).len(), 2);
    }

    /// The server ended between "mail recorded" and "run started": the mail was never handled.
    #[test]
    fn a_mail_without_its_run_is_read_again_after_a_start() {
        let app = crate::runner::test_app();
        let r = routine(&app);
        app.hold_drain(&r.bot_id);
        app.db.save_mail_trigger(&r.id, &trigger()).unwrap();
        let t = app.db.mail_trigger(&r.id).unwrap();
        let add = |key: &str| {
            app.db
                .insert_mail_event(t.id, &event(key))
                .unwrap()
                .unwrap()
        };
        add("cut");
        // Here the run was started and only its note is missing: it must not run twice.
        let started = add("started");
        let data =
            serde_json::to_string_pretty(&json!({"body": "x", "eventId": started, "from": "a"}));
        let run = crate::cron::fire(&app, &r, "mail", Some(&data.unwrap())).unwrap();
        let skipped = add("skipped");
        app.db.set_mail_outcome(skipped, "filtered", None).unwrap();
        assert_eq!(app.db.forget_cut_mails().unwrap(), 1);
        assert!(!app.db.mail_event_known(t.id, "cut"));
        assert!(
            app.db.mail_event_known(t.id, "started") && app.db.mail_event_known(t.id, "skipped")
        );
        assert_eq!(
            app.db.mail_event_of_message(run.unwrap()).unwrap().outcome,
            "run"
        );
        assert_eq!(app.db.forget_cut_mails().unwrap(), 0);
    }

    #[test]
    fn deleting_the_routine_deletes_the_trigger_and_old_events_are_pruned() {
        let app = crate::runner::test_app();
        let r = routine(&app);
        app.db.save_mail_trigger(&r.id, &trigger()).unwrap();
        let t = app.db.mail_trigger(&r.id).unwrap();
        app.db.insert_mail_event(t.id, &event("m1")).unwrap();
        let newest = NewEvent {
            received_at: t.cursor,
            ..event("m2")
        };
        app.db.insert_mail_event(t.id, &newest).unwrap();
        assert_eq!(app.db.prune_mail_events(now() - 1000).unwrap(), 0);
        // The poll reads the newest mail again: forgotten, it would run a second time.
        assert_eq!(app.db.prune_mail_events(now() + 1000).unwrap(), 1);
        assert_eq!(app.db.mail_events(&r.id, 10).len(), 1);
        assert!(app.db.mail_event_known(t.id, "m2"));
        // A poll still looks back that far, for a mail listed late.
        app.db.mail_polled(t.id, t.cursor + LATE_MS, 0).unwrap();
        assert_eq!(app.db.prune_mail_events(now() + 1000).unwrap(), 0);
        // A newer mail later it is an old one like any other.
        app.db.mail_polled(t.id, t.cursor + LATE_MS + 1, 0).unwrap();
        assert_eq!(app.db.prune_mail_events(now() + 1000).unwrap(), 1);
        app.db.delete_routine(&r.id).unwrap();
        assert!(app.db.mail_trigger(&r.id).is_none());
    }

    #[test]
    fn resuming_starts_at_now_and_an_error_state_is_entered_once() {
        let app = crate::runner::test_app();
        let r = routine(&app);
        app.db.save_mail_trigger(&r.id, &trigger()).unwrap();
        let t = app.db.mail_trigger(&r.id).unwrap();
        assert!(
            app.db
                .enter_mail_status(t.id, "error_auth", Some("x"), 0, 0)
                .unwrap()
        );
        assert!(
            !app.db
                .enter_mail_status(t.id, "error_auth", Some("x"), 0, 0)
                .unwrap()
        );
        app.db.set_mail_trigger_paused(&r.id, true).unwrap();
        assert_eq!(app.db.mail_trigger(&r.id).unwrap().status, "paused");
        assert!(app.db.due_mail_triggers(i64::MAX).is_empty());
        app.db.set_mail_trigger_paused(&r.id, false).unwrap();
        let t = app.db.mail_trigger(&r.id).unwrap();
        assert_eq!(t.status, "active");
        assert!(t.cursor > 0);
    }
}
