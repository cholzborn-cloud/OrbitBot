//! What the routines of ADR 39 store. Only new columns; routines and runs from before stay as they are.

use crate::db::{Db, DbError, DbResult};
use rusqlite::{Connection, params};

/// Adding a column that exists fails harmlessly.
const COLUMNS: [(&str, &str); 5] = [
    // "always", "news", "open" or NULL: a routine from before, which runs as in 0.5.11 (`report::reports`).
    ("routines", "report TEXT"),
    // One line for the history: why a run went the way it did.
    ("routine_runs", "note TEXT"),
    // What became of a run whose program could not work (`reminder.rs`).
    ("routine_runs", "held TEXT"),
    // The routine a turn started with; also after its run moved on or left the history.
    ("messages", "routine_id TEXT"),
    // The start of a routine that found nothing: no chat lists it.
    ("group_messages", "hidden INTEGER NOT NULL DEFAULT 0"),
];

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column) in COLUMNS {
        let _ = c.execute(&format!("ALTER TABLE {table} ADD COLUMN {column}"), []);
    }
    super::model::migrate(c);
    super::check::migrate(c);
    super::chain::migrate(c);
    Ok(())
}

/// The look of a check script that came before a run: its turn ends and its run goes on with the
/// new one. `state` is what `script` remembered.
pub struct After<'a> {
    pub look: i64,
    pub state: Option<&'a [u8]>,
    pub script: &'a str,
}

/// What a script remembered counts only for the same script: a new one starts from nothing.
pub const STATE_OF: &str =
    "CASE WHEN (SELECT check_script FROM routines WHERE id = routine_id) = ?4 THEN ?3 END";

/// Hands the open run of a look on to the turn `to`.
pub fn hand_on(c: &Connection, after: &After, to: i64) -> DbResult<()> {
    c.execute(
        "UPDATE messages SET status = 'done' WHERE id = ?",
        [after.look],
    )?;
    let moved = c.execute(
        &format!("UPDATE routine_runs SET message_id = ?2, check_state = {STATE_OF} WHERE message_id = ?1 AND status = 'queued'"),
        params![after.look, to, after.state, after.script],
    )?;
    if moved == 0 {
        return Err(DbError("The run of this look is over".into()));
    }
    Ok(())
}

/// A run that failed because its program was signed out.
pub struct MissedRun {
    pub id: i64,
    pub routine_id: String,
    pub message_id: i64,
    pub trigger: String,
    pub at: i64,
}

impl Db {
    /// Whether the run that hangs on this turn is still open.
    pub fn run_is_open(&self, message_id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM routine_runs WHERE message_id = ? AND status = 'queued')",
                [message_id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// A one-time routine whose group was busy when its script had looked: the clock starts it again.
    pub fn due_again(&self, id: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routines SET last_run_at = NULL, enabled = 1 WHERE id = ? AND once_at IS NOT NULL",
            [id],
        )?;
        Ok(())
    }

    /// Remembers the time zone `to` under the meta key `key`. The schedules without a zone keep `from`.
    /// Returns how many of them are switched on.
    pub fn change_zone(&self, key: &str, from: Option<&str>, to: &str) -> DbResult<usize> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut kept = 0;
        if let Some(from) = from {
            const BARE: &str = "\"trigger\" IS NULL AND cron != '' AND cron NOT LIKE 'CRON_TZ=%'";
            kept = tx.query_row(
                &format!("SELECT COUNT(*) FROM routines WHERE enabled = 1 AND {BARE}"),
                [],
                |r| r.get::<_, i64>(0),
            )? as usize;
            tx.execute(
                &format!("UPDATE routines SET cron = 'CRON_TZ=' || ?1 || ' ' || cron WHERE {BARE}"),
                [from],
            )?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, to],
        )?;
        tx.commit()?;
        Ok(kept)
    }

    /// What started the newest run of this turn, and its `held`.
    pub fn run_held(&self, message_id: i64) -> Option<(String, Option<String>)> {
        self.conn()
            .query_row(
                "SELECT trigger, held FROM routine_runs WHERE message_id = ? ORDER BY id DESC LIMIT 1",
                [message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
    }

    pub fn hold_run(&self, message_id: i64, held: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET held = ?2 WHERE id = (SELECT MAX(id) FROM routine_runs WHERE message_id = ?1)",
            params![message_id, held],
        )?;
        Ok(())
    }

    /// The runs that failed because their program was signed out, newest first.
    pub fn runs_without_login(&self) -> Vec<MissedRun> {
        let c = self.conn();
        let Ok(mut rows) = c.prepare(
            "SELECT id, routine_id, message_id, trigger, at FROM routine_runs
             WHERE held = 'login' AND status = 'error' AND message_id IS NOT NULL ORDER BY id DESC",
        ) else {
            return Vec::new();
        };
        rows.query_map([], |r| {
            Ok(MissedRun {
                id: r.get(0)?,
                routine_id: r.get(1)?,
                message_id: r.get(2)?,
                trigger: r.get(3)?,
                at: r.get(4)?,
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    /// Whether the routine worked, or waits to, since its run `run`.
    pub fn ran_since(&self, routine_id: &str, run: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM routine_runs WHERE routine_id = ?1 AND id > ?2 AND status IN ('queued', 'done', 'quiet'))",
                params![routine_id, run],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// The error line of a turn that failed.
    pub fn error_line_of(&self, turn: &crate::db::Message) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM messages WHERE bot_id = ?1 AND id > ?2 AND role = 'bot' AND error = 1 AND json_extract(card, '$.turn') = ?2 ORDER BY id DESC LIMIT 1",
                params![turn.bot_id, turn.id],
                |r| r.get(0),
            )
            .ok()
    }

    /// Whether the Orbi wrote something for the request `root`.
    pub fn said_in_request(&self, bot_id: &str, root: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ?1 AND request_id = ?2 AND role = 'bot' AND error = 0 AND text != '')",
                params![bot_id, root],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// The routine that queued this message, `None` for any other message.
    pub fn routine_of_start(&self, message_id: i64) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT COALESCE(routine_id, (SELECT routine_id FROM routine_runs WHERE message_id = messages.id ORDER BY id DESC LIMIT 1)) FROM messages WHERE id = ?",
                [message_id],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    /// Whether the user saw something of a routine turn: a bubble, a card, a handoff line or a
    /// question for approval since it began, or a bubble of its request before. A status line of the
    /// server is no answer of the routine, and a card from before (`msg_kind` None: a question, an
    /// approval) is none of this turn.
    pub fn shown_after(&self, bot_id: &str, after: i64, request: i64, since: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ?1 AND role IN ('bot', 'sent') AND json_extract(card, '$.kind') IS NOT 'line' AND (id > ?2 OR (request_id = ?3 AND msg_kind IS NOT NULL)))
                 OR EXISTS (SELECT 1 FROM approvals WHERE bot_id = ?1 AND created_at >= ?4)",
                params![bot_id, after, request, since],
                |r| r.get(0),
            )
            .unwrap_or(true)
    }

    /// What the Orbi put into its own chat for the request `root`, oldest first, over all turns of
    /// it. What is no bubble of the say gate (a card, an older `botctl`) counts from message `after` on.
    pub fn written_in_run(&self, bot_id: &str, root: i64, after: i64) -> Vec<crate::db::Message> {
        let c = self.conn();
        let Ok(mut rows) = c.prepare(
            "SELECT * FROM messages WHERE bot_id = ?1 AND role = 'bot' AND error = 0 AND id > ?2
               AND ((request_id = ?2 AND msg_kind IS NOT NULL) OR (msg_kind IS NULL AND delegation_id IS NULL AND id > ?3))
             ORDER BY id",
        ) else {
            return Vec::new();
        };
        rows.query_map(params![bot_id, root, after], crate::db::message_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Whether an Orbi wrote into the group after `root`.
    pub fn group_wrote_after(&self, group_id: &str, root: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM group_messages WHERE group_id = ?1 AND id > ?2 AND sender IS NOT NULL AND (kind IS NULL OR kind = 'handoff'))",
                params![group_id, root],
                |r| r.get(0),
            )
            .unwrap_or(true)
    }

    pub fn hide_group_message(&self, id: i64) -> DbResult<()> {
        self.conn()
            .execute("UPDATE group_messages SET hidden = 1 WHERE id = ?", [id])?;
        Ok(())
    }

    /// Ends the open run of turn `from` as failed; it hangs on turn `to` again. A run that already
    /// ended there (it only waited for the answer of another Orbi) failed, too.
    pub fn fail_run(&self, from: i64, to: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET status = 'error', message_id = ?2 WHERE (message_id = ?1 AND status = 'queued') OR (message_id = ?2 AND status = 'done')",
            params![from, to],
        )?;
        Ok(())
    }

    /// A line for the history of the run that hangs on `message_id`.
    pub fn note_run(&self, message_id: i64, note: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET note = ?2 WHERE id = (SELECT MAX(id) FROM routine_runs WHERE message_id = ?1)",
            params![message_id, note],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database of 0.5.11 has none of these columns.
    const ADDED: &[(&str, &[&str])] = &[
        (
            "routines",
            &[
                "report",
                "harness",
                "model",
                "effort",
                "session_id",
                "check_script",
                "check_state",
                "check_last",
                "check_fails",
                "check_ai_at",
                "check_ai_runs",
                "check_told",
                "check_told_at",
                "next",
            ],
        ),
        (
            "routine_runs",
            &["note", "held", "check_state", "chain", "chain_root"],
        ),
        ("messages", &["routine_id"]),
        ("group_messages", &["hidden"]),
    ];

    fn columns(db: &Db, table: &str) -> Vec<String> {
        let c = db.conn();
        let mut s = c.prepare("SELECT name FROM pragma_table_info(?)").unwrap();
        s.query_map([table], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn routines_and_runs_of_the_version_before_go_on() {
        let dir = std::env::temp_dir().join(format!("orbitbot-adr39-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let db = Db::open(&path).unwrap();
        let bot = db.create_bot("Ava", None, "claude", None, None, true);
        // Nor had it the triggers of `outside.rs`, which read some of these columns.
        for trigger in ["messages_outside", "runs_outside", "runs_moved_outside"] {
            db.conn()
                .execute(&format!("DROP TRIGGER {trigger}"), [])
                .unwrap();
        }
        for (table, names) in ADDED {
            for name in *names {
                db.conn()
                    .execute(&format!("ALTER TABLE {table} DROP COLUMN {name}"), [])
                    .unwrap();
            }
        }
        // One run that ended, one that still waits and one a crash cut off.
        db.conn()
            .execute_batch(&format!(
                "INSERT INTO routines (id, bot_id, name, cron, instruction, enabled, created_at)
                   VALUES ('old', '{0}', 'Briefing', '0 8 * * *', 'Sag mir das Wetter', 1, 1);
                 INSERT INTO messages (id, bot_id, role, text, status, created_at) VALUES
                   (101, '{0}', 'routine', 'Briefing: a', 'done', 1),
                   (102, '{0}', 'routine', 'Briefing: b', 'queued', 2),
                   (103, '{0}', 'routine', 'Briefing: c', 'done', 3);
                 INSERT INTO routine_runs (routine_id, message_id, trigger, status, at) VALUES
                   ('old', 101, 'schedule', 'done', 1),
                   ('old', 102, 'schedule', 'queued', 2),
                   ('old', 103, 'schedule', 'queued', 3);",
                bot.id
            ))
            .unwrap();
        drop(db);

        // Twice: opening again must change nothing.
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            for (table, names) in ADDED {
                let has = columns(&db, table);
                for name in *names {
                    assert!(has.iter().any(|c| c == name), "{table}.{name}");
                }
            }
            let old = db.routine("old").unwrap();
            assert_eq!(old.cron, "0 8 * * *");
            assert!(old.enabled && old.check.is_none() && old.own_model.is_none());
            assert!(old.next.is_empty());
            let runs = db.routine_runs("old");
            let status: Vec<&str> = runs.iter().map(|r| r.status.as_str()).collect();
            assert_eq!(status, ["error", "queued", "done"]);
            assert!(runs.iter().all(|r| r.note.is_none()));
            assert_eq!(db.message(102).unwrap().status.as_deref(), Some("queued"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
