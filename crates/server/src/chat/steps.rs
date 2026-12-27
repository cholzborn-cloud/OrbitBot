//! The steps line (D5, F10): what an Orbi did during one turn, kept for the line "14 Schritte ·
//! 3 min" under its last message. A step is the plain sentence of the live line ("Liest eine
//! Datei"), already masked by `status::phrase`, never a raw tool call. Check images (pictures the
//! Orbi took to look at its own work) are steps of kind `image`, so the chat can show them as
//! thumbnails inside the opened line instead of as messages.
//!
//! Everything is additive: a turn without steps simply has no line.

use crate::db::{Db, DbResult, now};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

/// At most this many steps are kept per turn; later ones are dropped, the line says so by its count.
pub const MAX_STEPS: i64 = 500;

/// Columns added to old tables: the summary the last visible message of a finished turn carries.
const COLUMNS: [(&str, &str, &str); 2] = [
    ("messages", "steps", "TEXT"),
    ("group_messages", "steps", "TEXT"),
];

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS turn_steps (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  turn_id INTEGER NOT NULL,
  group_id TEXT,
  position INTEGER NOT NULL,
  label TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'tool',
  attachment_id TEXT,
  sha1 TEXT,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  failed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS turn_steps_turn ON turn_steps(turn_id, position);
";

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column, kind) in COLUMNS {
        // Adding an existing column fails harmlessly.
        let _ = c.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"),
            [],
        );
    }
    c.execute_batch(SCHEMA)
}

/// One step as the opened line lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub position: i64,
    pub label: String,
    /// `tool`, `image` or `topic` (what the Orbi said it is doing).
    pub kind: String,
    /// A check image whose file is in the chat's attachments: shown as a thumbnail.
    pub attachment_id: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub failed: bool,
}

/// What the line under the last message says: how many steps and how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub turn: i64,
    pub count: i64,
    pub ms: i64,
}

impl Summary {
    pub fn json(self) -> Value {
        json!({ "turn": self.turn, "count": self.count, "ms": self.ms })
    }
}

impl Db {
    /// The Orbi starts a step. The step before it ends now. The same sentence twice in a row is
    /// one step (like the live line, which only changes when its text does). Returns whether a
    /// row was written; nothing is written past `MAX_STEPS`.
    pub fn record_step(&self, bot_id: &str, turn: i64, group: Option<&str>, label: &str) -> bool {
        let label = label.trim();
        if label.is_empty() {
            return false;
        }
        let c = self.conn();
        // One transaction: a step ends the one before it, and the two must not part.
        let Ok(tx) = c.unchecked_transaction() else {
            return false;
        };
        let last: Option<(i64, String, String, Option<i64>)> = tx
            .query_row(
                "SELECT position, label, kind, ended_at FROM turn_steps WHERE bot_id = ? AND turn_id = ? ORDER BY position DESC LIMIT 1",
                params![bot_id, turn],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .ok()
            .flatten();
        // The same sentence as the last work step is one step, also when a picture came between
        // (a screenshot step must not split a run of "Arbeitet an deiner Anfrage" into many).
        let last_tool: Option<String> = tx
            .query_row(
                "SELECT label FROM turn_steps WHERE bot_id = ? AND turn_id = ? AND kind = 'tool' ORDER BY position DESC LIMIT 1",
                params![bot_id, turn],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if last_tool.as_deref() == Some(label) {
            return false;
        }
        let position = last.as_ref().map_or(1, |(position, ..)| position + 1);
        if position > MAX_STEPS {
            return false;
        }
        let at = now();
        let written = tx
            .execute(
                "UPDATE turn_steps SET ended_at = ? WHERE bot_id = ? AND turn_id = ? AND kind = 'tool' AND ended_at IS NULL",
                params![at, bot_id, turn],
            )
            .and_then(|_| {
                tx.execute(
                    "INSERT INTO turn_steps (bot_id, turn_id, group_id, position, label, kind, started_at) VALUES (?, ?, ?, ?, ?, 'tool', ?)",
                    params![bot_id, turn, group, position, label, at],
                )
            });
        written.is_ok() && tx.commit().is_ok()
    }

    /// A sentence the Orbi said about what it is doing: the steps after it belong under it
    /// (`kind` "topic"; not counted as work). The same topic twice in a row is one.
    pub fn record_topic_step(&self, bot_id: &str, turn: i64, group: Option<&str>, label: &str) {
        let at = now();
        let _ = self.conn().execute(
            "INSERT INTO turn_steps (bot_id, turn_id, group_id, position, label, kind, started_at, ended_at)
             SELECT ?1, ?2, ?3, COALESCE(MAX(position), 0) + 1, ?4, 'topic', ?5, ?5 FROM turn_steps WHERE turn_id = ?2
             HAVING COALESCE(MAX(position), 0) < ?6
                AND ?4 IS NOT (SELECT label FROM turn_steps WHERE turn_id = ?2 AND kind = 'topic' ORDER BY position DESC LIMIT 1)",
            params![bot_id, turn, group, label, at, MAX_STEPS],
        );
    }

    /// Steps of turns older than `days` days go: the line only matters for recent chat.
    pub fn prune_steps(&self, days: i64) -> usize {
        let before = now() - days * 24 * 60 * 60 * 1000;
        self.conn()
            .execute("DELETE FROM turn_steps WHERE started_at < ?", [before])
            .unwrap_or(0)
    }

    /// The turn is over: the open step ends.
    pub fn close_steps(&self, bot_id: &str, turn: i64) {
        let _ = self.conn().execute(
            "UPDATE turn_steps SET ended_at = ? WHERE bot_id = ? AND turn_id = ? AND ended_at IS NULL",
            params![now(), bot_id, turn],
        );
    }

    /// A picture the Orbi took to check its work: a step of its own, found again by its hash when
    /// the file reaches the chat's attachments.
    pub fn add_image_step(
        &self,
        bot_id: &str,
        turn: i64,
        group: Option<&str>,
        sha1: &str,
        label: &str,
    ) {
        let c = self.conn();
        let known: bool = c
            .query_row(
                "SELECT 1 FROM turn_steps WHERE bot_id = ? AND turn_id = ? AND kind = 'image' AND sha1 = ?",
                params![bot_id, turn, sha1],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some();
        let position: i64 = c
            .query_row(
                "SELECT COALESCE(MAX(position), 0) + 1 FROM turn_steps WHERE bot_id = ? AND turn_id = ?",
                params![bot_id, turn],
                |r| r.get(0),
            )
            .unwrap_or(1);
        if known || position > MAX_STEPS {
            return;
        }
        let at = now();
        let _ = c.execute(
            "INSERT INTO turn_steps (bot_id, turn_id, group_id, position, label, kind, sha1, started_at, ended_at) VALUES (?, ?, ?, ?, ?, 'image', ?, ?, ?)",
            params![bot_id, turn, group, position, label, sha1, at, at],
        );
    }

    /// The check image `sha1` of this turn now has a file in the chat's attachments. A picture
    /// from an earlier turn becomes a step of this one.
    pub fn link_image_step(
        &self,
        bot_id: &str,
        turn: i64,
        group: Option<&str>,
        sha1: &str,
        attachment_id: &str,
        label: &str,
    ) {
        self.add_image_step(bot_id, turn, group, sha1, label);
        let _ = self.conn().execute(
            "UPDATE turn_steps SET attachment_id = ? WHERE bot_id = ? AND turn_id = ? AND kind = 'image' AND sha1 = ? AND attachment_id IS NULL",
            params![attachment_id, bot_id, turn, sha1],
        );
    }

    /// The steps of a turn, in order.
    pub fn steps_of(&self, turn: i64) -> Vec<Step> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(
            "SELECT position, label, kind, attachment_id, started_at, ended_at, failed FROM turn_steps WHERE turn_id = ? ORDER BY position",
        ) else {
            return Vec::new();
        };
        statement
            .query_map([turn], |r| {
                Ok(Step {
                    position: r.get(0)?,
                    label: r.get(1)?,
                    kind: r.get(2)?,
                    attachment_id: r.get(3)?,
                    started_at: r.get(4)?,
                    ended_at: r.get(5)?,
                    failed: r.get(6)?,
                })
            })
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// How many steps (pictures are not counted) and how long. None when the turn did nothing.
    pub fn steps_summary(&self, turn: i64) -> Option<Summary> {
        let (count, first, last): (i64, Option<i64>, Option<i64>) = self
            .conn()
            .query_row(
                "SELECT COUNT(CASE WHEN kind = 'tool' THEN 1 END), MIN(started_at), MAX(COALESCE(ended_at, started_at)) FROM turn_steps WHERE turn_id = ?",
                [turn],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()?;
        (count > 0).then(|| Summary {
            turn,
            count,
            ms: last.unwrap_or(0) - first.unwrap_or(0),
        })
    }

    /// The group a turn worked in, from its first step.
    pub fn steps_group(&self, bot_id: &str, turn: i64) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT group_id FROM turn_steps WHERE bot_id = ? AND turn_id = ? ORDER BY position LIMIT 1",
                params![bot_id, turn],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// The last visible text bubble of the Orbi since `since` in its direct chat.
    pub fn last_bubble_since(&self, bot_id: &str, since: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT MAX(id) FROM messages WHERE bot_id = ? AND role = 'bot' AND error = 0 AND card IS NULL AND created_at >= ?",
                params![bot_id, since],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// The last visible bubble of the Orbi since `since` in a group.
    pub fn last_group_bubble_since(&self, group: &str, bot_id: &str, since: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT MAX(id) FROM group_messages WHERE group_id = ? AND sender = ? AND kind IS NULL AND created_at >= ?",
                params![group, bot_id, since],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// Puts the summary on a bubble. A bubble carries at most one (the last turn that ended on
    /// it); earlier bubbles of the same turn are cleared so the line shows once per turn.
    pub fn set_steps(
        &self,
        group: bool,
        bot_id: &str,
        id: i64,
        turn: i64,
        summary: Summary,
    ) -> DbResult<()> {
        // A direct bubble of a turn is never older than the turn's own message, so the scan
        // starts there. A group's messages have ids of their own: only the sender bounds them.
        let (table, owner, floor) = if group {
            ("group_messages", "sender", 0)
        } else {
            ("messages", "bot_id", turn)
        };
        let c = self.conn();
        // The same turn on an earlier bubble (a replaced final, a continuation): one line only.
        c.execute(
            &format!(
                "UPDATE {table} SET steps = NULL WHERE {owner} = ? AND id >= ? AND id != ? AND steps IS NOT NULL AND json_extract(steps, '$.turn') = ?"
            ),
            params![bot_id, floor, id, turn],
        )?;
        c.execute(
            &format!("UPDATE {table} SET steps = ? WHERE id = ?"),
            params![summary.json().to_string(), id],
        )?;
        Ok(())
    }

    /// Whether the Orbi has a step for the check image `sha1` (any turn).
    #[cfg(test)]
    pub fn has_check_image_step(&self, bot_id: &str, sha1: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM turn_steps WHERE bot_id = ? AND kind = 'image' AND sha1 = ?",
                params![bot_id, sha1],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// The steps summary of a bubble, as stored.
    #[cfg(test)]
    pub fn steps_on(&self, group: bool, id: i64) -> Option<Value> {
        let table = if group { "group_messages" } else { "messages" };
        let text: Option<String> = self
            .conn()
            .query_row(
                &format!("SELECT steps FROM {table} WHERE id = ?"),
                [id],
                |r| r.get(0),
            )
            .ok()?;
        text.and_then(|t| serde_json::from_str(&t).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with_bot() -> (Db, String) {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        (db, bot.id)
    }

    #[test]
    fn migrate_twice_is_harmless() {
        let (db, _) = db_with_bot();
        let c = db.conn();
        migrate(&c).unwrap();
        migrate(&c).unwrap();
    }

    #[test]
    fn the_same_sentence_twice_in_a_row_is_one_step() {
        let (db, bot) = db_with_bot();
        assert!(db.record_step(&bot, 5, None, "Liest eine Datei"));
        assert!(!db.record_step(&bot, 5, None, "Liest eine Datei"));
        assert!(db.record_step(&bot, 5, None, "Schreibt eine Datei"));
        assert!(db.record_step(&bot, 5, None, "Liest eine Datei"));
        let steps = db.steps_of(5);
        assert_eq!(steps.len(), 3);
        // Each step ended when the next began; the last one is open until the turn ends.
        assert!(steps[0].ended_at.is_some() && steps[1].ended_at.is_some());
        assert!(steps[2].ended_at.is_none());
        db.close_steps(&bot, 5);
        assert!(db.steps_of(5)[2].ended_at.is_some());
        assert_eq!(db.steps_summary(5).unwrap().count, 3);
    }

    #[test]
    fn a_picture_between_two_equal_sentences_does_not_split_them() {
        let (db, bot) = db_with_bot();
        assert!(db.record_step(&bot, 6, None, "Arbeitet an deiner Anfrage"));
        db.add_image_step(&bot, 6, None, "a", "Schaut sich ein Bildschirmfoto an");
        assert!(!db.record_step(&bot, 6, None, "Arbeitet an deiner Anfrage"));
        db.add_image_step(&bot, 6, None, "b", "Schaut sich ein Bildschirmfoto an");
        assert!(!db.record_step(&bot, 6, None, "Arbeitet an deiner Anfrage"));
        assert!(db.record_step(&bot, 6, None, "Liest eine Datei"));
        let work: Vec<_> = db
            .steps_of(6)
            .into_iter()
            .filter(|s| s.kind == "tool")
            .collect();
        assert_eq!(work.len(), 2);
        assert_eq!(db.steps_summary(6).unwrap().count, 2);
    }

    #[test]
    fn turn_steps_cap_at_500() {
        let (db, bot) = db_with_bot();
        for n in 0..520 {
            db.record_step(&bot, 1, None, &format!("Schritt {n}"));
        }
        assert_eq!(db.steps_of(1).len(), 500);
        assert_eq!(db.steps_summary(1).unwrap().count, 500);
        // Another turn is not affected.
        assert!(db.record_step(&bot, 2, None, "Schritt"));
    }

    #[test]
    fn a_check_image_is_a_step_that_gets_its_file_once() {
        let (db, bot) = db_with_bot();
        db.record_step(&bot, 3, None, "Macht ein Bild");
        db.add_image_step(&bot, 3, None, "abc", "Prüfbild");
        db.add_image_step(&bot, 3, None, "abc", "Prüfbild");
        db.link_image_step(&bot, 3, None, "abc", "file1", "Prüfbild");
        db.link_image_step(&bot, 3, None, "abc", "file2", "Prüfbild");
        let images: Vec<_> = db
            .steps_of(3)
            .into_iter()
            .filter(|s| s.kind == "image")
            .collect();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].attachment_id.as_deref(), Some("file1"));
        // A picture is no step of work: it does not count.
        assert_eq!(db.steps_summary(3).unwrap().count, 1);
    }

    #[test]
    fn the_summary_of_one_turn_never_touches_another_orbis_bubble() {
        let (db, bot) = db_with_bot();
        let other = db.create_bot("B", None, "claude", None, None, true).id;
        let mine = db.add_bot_message_with(&bot, "eins", &[]).unwrap();
        let theirs = db.add_bot_message_with(&other, "zwei", &[]).unwrap();
        let summary = Summary {
            turn: 1,
            count: 4,
            ms: 1200,
        };
        db.set_steps(false, &other, theirs.id, 1, summary).unwrap();
        // Same turn number, another chat: its bubble keeps the line.
        let later = db.add_bot_message_with(&bot, "drei", &[]).unwrap();
        db.set_steps(false, &bot, later.id, 1, summary).unwrap();
        assert!(db.steps_on(false, theirs.id).is_some());
        assert_eq!(db.steps_on(false, mine.id), None);
        assert!(db.steps_on(false, later.id).is_some());
    }

    #[test]
    fn old_steps_are_pruned_and_new_ones_stay() {
        let (db, bot) = db_with_bot();
        db.record_step(&bot, 1, None, "Alt");
        db.record_step(&bot, 2, None, "Neu");
        let old = now() - 31 * 24 * 60 * 60 * 1000;
        db.conn()
            .execute(
                "UPDATE turn_steps SET started_at = ? WHERE turn_id = 1",
                [old],
            )
            .unwrap();
        assert_eq!(db.prune_steps(30), 1);
        assert!(db.steps_of(1).is_empty());
        assert_eq!(db.steps_of(2).len(), 1);
    }

    #[test]
    fn a_turn_without_work_has_no_summary() {
        let (db, _) = db_with_bot();
        assert_eq!(db.steps_summary(99), None);
    }

    #[test]
    fn the_summary_sits_on_one_bubble_per_turn() {
        let (db, bot) = db_with_bot();
        let first = db.add_bot_message_with(&bot, "eins", &[]).unwrap();
        let second = db.add_bot_message_with(&bot, "zwei", &[]).unwrap();
        let summary = Summary {
            turn: 1,
            count: 4,
            ms: 1200,
        };
        db.set_steps(false, &bot, first.id, 1, summary).unwrap();
        db.set_steps(false, &bot, second.id, 1, summary).unwrap();
        assert_eq!(db.steps_on(false, first.id), None);
        assert_eq!(
            db.steps_on(false, second.id),
            Some(json!({ "turn": 1, "count": 4, "ms": 1200 }))
        );
    }
}
