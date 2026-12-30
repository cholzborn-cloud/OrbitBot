//! What the chat plan of ADR 23 stores beyond messages: the request of a bubble, held `say`
//! texts, corrections for a working Orbi and check images.
//!
//! Everything is additive; nothing is deleted or backfilled. A method takes the connection once.
//! Held texts live in their own table so `reply_before` (ADR 16), previews, history and search
//! never see them.

use crate::db::{Attachment, Db, DbResult, Message, found, now};
use rusqlite::{Connection, OptionalExtension, params};

/// Columns added to old tables. Adding one that exists is skipped.
const COLUMNS: [(&str, &str, &str); 6] = [
    ("messages", "request_id", "INTEGER"),
    // NULL: old or server text. 'interim' | 'final' | 'notice' (a server text the cap does not count)
    // | 'here' (the asked Orbi's one `botctl say --here` sentence of a delegation, no request).
    ("messages", "msg_kind", "TEXT"),
    ("messages", "corrected_at", "INTEGER"),
    ("messages", "heard_at", "INTEGER"),
    ("messages", "wait_reason", "TEXT"),
    ("attachments", "sha1", "TEXT"),
];

/// Tables and indexes. Idempotent. Run after the columns exist.
pub const SCHEMA: &str = "
CREATE INDEX IF NOT EXISTS messages_request ON messages(request_id, msg_kind) WHERE request_id IS NOT NULL;
CREATE TABLE IF NOT EXISTS held_says (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  request_id INTEGER NOT NULL, text TEXT NOT NULL, reason TEXT NOT NULL,
  attachments TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL,
  released_message_id INTEGER);
CREATE INDEX IF NOT EXISTS held_says_request ON held_says(request_id);
CREATE TABLE IF NOT EXISTS delegation_corrections (
  id INTEGER PRIMARY KEY AUTOINCREMENT, delegation_id INTEGER NOT NULL,
  text TEXT NOT NULL, text_sha1 TEXT NOT NULL, created_at INTEGER NOT NULL,
  delivered_at INTEGER, UNIQUE(delegation_id, text_sha1));
CREATE TABLE IF NOT EXISTS check_images (
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  sha1 TEXT NOT NULL, source TEXT NOT NULL, created_at INTEGER NOT NULL,
  PRIMARY KEY (bot_id, sha1));
";

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column, kind) in COLUMNS {
        crate::db::add_column(c, table, &format!("{column} {kind}"))?;
    }
    c.execute_batch(SCHEMA)
}

/// A text the gate did not post.
#[derive(Clone)]
pub struct HeldSay {
    pub id: i64,
    pub bot_id: String,
    pub request_id: i64,
    pub text: String,
    pub reason: String,
    pub attachments: Vec<Attachment>,
    pub created_at: i64,
}

/// A correction for an Orbi that works on a delegation (ADR 14 addendum).
#[derive(Debug, Clone)]
pub struct Correction {
    pub id: i64,
    pub delegation_id: i64,
    pub text: String,
    pub created_at: i64,
    pub delivered_at: Option<i64>,
}

fn held_row(r: &rusqlite::Row) -> rusqlite::Result<HeldSay> {
    let files: String = r.get("attachments")?;
    Ok(HeldSay {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        request_id: r.get("request_id")?,
        text: r.get("text")?,
        reason: r.get("reason")?,
        attachments: serde_json::from_str(&files).unwrap_or_default(),
        created_at: r.get("created_at")?,
    })
}

fn correction_row(r: &rusqlite::Row) -> rusqlite::Result<Correction> {
    Ok(Correction {
        id: r.get("id")?,
        delegation_id: r.get("delegation_id")?,
        text: r.get("text")?,
        created_at: r.get("created_at")?,
        delivered_at: r.get("delivered_at")?,
    })
}

impl Db {
    // Bubbles of a request

    /// An Orbi's bubble of a request, marked `interim` or `final`.
    pub fn add_request_message(
        &self,
        bot_id: &str,
        text: &str,
        attachments: &[Attachment],
        request_id: i64,
        msg_kind: &str,
    ) -> DbResult<Message> {
        let id = {
            let c = self.conn();
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO messages (id, bot_id, role, text, attachments, request_id, msg_kind, created_at) VALUES (?, ?, 'bot', ?, ?, ?, ?, ?)",
                params![id, bot_id, text, serde_json::to_string(attachments)?, request_id, msg_kind, now()],
            )?;
            id
        };
        found(self.message(id))
    }

    /// An Orbi's row with files outside the say gate. `delegation_id`: the handoff it was made for,
    /// `request_id`: the request; so files never pass to somebody else with another job
    /// (`Db::delegation_files`).
    pub fn add_files_message(
        &self,
        bot_id: &str,
        text: &str,
        attachments: &[Attachment],
        delegation_id: Option<i64>,
        request_id: Option<i64>,
    ) -> DbResult<Message> {
        let id = {
            let c = self.conn();
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO messages (id, bot_id, role, text, attachments, delegation_id, request_id, created_at) VALUES (?, ?, 'bot', ?, ?, ?, ?, ?)",
                params![id, bot_id, text, serde_json::to_string(attachments)?, delegation_id, request_id, now()],
            )?;
            id
        };
        found(self.message(id))
    }

    /// The turn `id` carries out something for delegation `delegation_id` in the Orbi's own chat (a
    /// late answer to its card): what it shows belongs to that job.
    pub fn link_to_delegation(&self, id: i64, delegation_id: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET delegation_id = ? WHERE id = ?",
            params![delegation_id, id],
        )?;
        Ok(())
    }

    /// The asked Orbi's `botctl say --here` sentence of delegation `delegation_id`, as a bubble in
    /// its own chat (ADR 23): marked `here` and linked to the delegation, part of no request.
    /// Once per delegation, not per turn: `None` when the delegation has its sentence already (a
    /// second call, the follow-up turn of a correction, a turn resumed after a restart). The check
    /// and the insert hold the one connection, so two calls at the same time post one bubble.
    pub fn add_here_message(
        &self,
        bot_id: &str,
        text: &str,
        delegation_id: i64,
    ) -> DbResult<Option<Message>> {
        let id = {
            let c = self.conn();
            let said: bool = c.query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE delegation_id = ? AND msg_kind = 'here')",
                [delegation_id],
                |r| r.get(0),
            )?;
            if said {
                return Ok(None);
            }
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO messages (id, bot_id, role, text, delegation_id, msg_kind, created_at) VALUES (?, ?, 'bot', ?, ?, 'here', ?)",
                params![id, bot_id, text, delegation_id, now()],
            )?;
            id
        };
        found(self.message(id)).map(Some)
    }

    /// Texts of the request's bubbles with `msg_kind` set, oldest first.
    pub fn request_texts(&self, request_id: i64) -> Vec<String> {
        let c = self.conn();
        let mut statement = c
            .prepare(
                "SELECT text FROM messages WHERE request_id = ? AND msg_kind IS NOT NULL ORDER BY id",
            )
            .unwrap();
        statement
            .query_map([request_id], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Interim bubbles the request posted (files included). Bubbles with `msg_kind` NULL (handoff
    /// lines, server texts) never count.
    pub fn interim_count(&self, request_id: i64) -> u32 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE request_id = ? AND msg_kind = 'interim'",
                [request_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Interim bubbles and server notices the request posted: what the user heard of it so far.
    pub fn interim_or_notice_count(&self, request_id: i64) -> u32 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE request_id = ? AND msg_kind IN ('interim', 'notice')",
                [request_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Whether the request already sent a file in a bubble: the delivered file is its result.
    pub fn request_sent_file(&self, request_id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE request_id = ? AND role = 'bot' AND attachments NOT IN ('', '[]')",
                [request_id],
                |r| r.get::<_, u32>(0),
            )
            .is_ok_and(|n| n > 0)
    }

    /// The request's latest final bubble.
    pub fn final_of_request(&self, request_id: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM messages WHERE request_id = ? AND msg_kind = 'final' ORDER BY id DESC LIMIT 1",
                [request_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The request's first final bubble.
    pub fn first_final_of_request(&self, request_id: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM messages WHERE request_id = ? AND msg_kind = 'final' ORDER BY id LIMIT 1",
                [request_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The request's newest bubble with `msg_kind` set that is newer than message `after`.
    pub fn last_request_bubble(&self, request_id: i64, after: i64) -> Option<Message> {
        self.conn()
            .query_row(
                "SELECT * FROM messages WHERE request_id = ? AND msg_kind IS NOT NULL AND id > ? ORDER BY id DESC LIMIT 1",
                params![request_id, after],
                crate::db::message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether the request has a bubble with `msg_kind` set newer than message `id`.
    pub fn request_bubble_after(&self, request_id: i64, id: i64) -> bool {
        self.last_request_bubble(request_id, id).is_some()
    }

    /// Quiet text checks (events with `textCheck`) this Orbi got for the request.
    pub fn text_check_count(&self, bot_id: &str, request_id: i64) -> i64 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE bot_id = ? AND role = 'event' AND json_extract(card, '$.textCheck') = 1 AND json_extract(card, '$.continues') = ?",
                params![bot_id, request_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Whether the user wrote in this chat after message `id`. An answer to a card counts: the
    /// user reacted to what stands above it (ADR 16), so an earlier bubble must not be rewritten.
    pub fn user_wrote_after(&self, bot_id: &str, id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM messages WHERE bot_id = ? AND role = 'user' AND status_ask = 0 AND id > ? LIMIT 1",
                params![bot_id, id],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// Whether a handoff line stands under message `id`.
    pub fn handoff_below(&self, bot_id: &str, id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ? AND id > ? AND role IN ('sent', 'reply'))",
                params![bot_id, id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Whether the chat shows something under message `id`: the user's words, a card, a quiet line,
    /// a handoff. Then nothing may be added to `id` any more, or what stands below would jump.
    /// The roles left out are the ones the app never draws (`HIDDEN` in chat.js), and so is a
    /// "how do we go on" card that was passed over.
    pub fn stands_below(&self, bot_id: &str, id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ? AND id > ? AND card_answer = 0
                   AND role NOT IN ('wake', 'event', 'group', 'checkin') AND json_extract(card, '$.kind') IS NOT 'moved'
                   AND NOT (json_extract(card, '$.next') IS 1 AND json_extract(card, '$.skipped') IS 1))",
                params![bot_id, id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// The newest pay card of this chat after message `after` that still waits for the user.
    pub fn open_pay_card_after(&self, bot_id: &str, after: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM messages WHERE bot_id = ? AND id > ? AND json_extract(card, '$.kind') = 'payCard'
                   AND json_extract(card, '$.status') = 'pending' ORDER BY id DESC LIMIT 1",
                params![bot_id, after],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// An Orbi's card of `request_id` with the text above it. `msg_kind` stays None for a card the
    /// server puts into the chat (a question, an approval, an order): only a result counts as a
    /// bubble of the say gate.
    pub fn add_card_message(
        &self,
        bot_id: &str,
        text: &str,
        card: &serde_json::Value,
        request_id: Option<i64>,
        msg_kind: Option<&str>,
    ) -> DbResult<Message> {
        let id = {
            let c = self.conn();
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO messages (id, bot_id, role, text, card, request_id, msg_kind, created_at) VALUES (?, ?, 'bot', ?, ?, ?, ?, ?)",
                params![id, bot_id, text, card.to_string(), request_id, msg_kind, now()],
            )?;
            id
        };
        found(self.message(id))
    }

    /// How many messages of the user the running request heard while it worked.
    pub fn heard_words(&self, request_id: i64) -> u32 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE request_id = ? AND role = 'user' AND heard_at IS NOT NULL AND status_ask = 0",
                [request_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// The Orbi's bubbles in this chat after message `after`, the oldest first: what the user got.
    pub fn bubbles_after(&self, bot_id: &str, after: i64) -> Vec<Message> {
        let c = self.conn();
        let mut statement = c
            .prepare(
                "SELECT * FROM messages WHERE bot_id = ? AND role = 'bot' AND id > ? ORDER BY id",
            )
            .unwrap();
        statement
            .query_map(params![bot_id, after], crate::db::message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// The text of a message, changed in place without marking it corrected: a further result
    /// card of the request adds its sentence to the bubble (`botctl show`).
    pub fn set_text(&self, id: i64, text: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET text = ? WHERE id = ?",
            params![text, id],
        )?;
        Ok(())
    }

    /// New text for a final bubble: same id, quietly (`corrected_at` stays unset, no mark in the chat). The guard sits in the UPDATE
    /// itself: if the user wrote after the bubble (also between the caller's check and now), no
    /// row changes and the result is `None`, so the caller posts a new bubble instead.
    pub fn replace_final(&self, id: i64, text: &str) -> DbResult<Option<Message>> {
        let changed = self.conn().execute(
            "UPDATE messages SET text = ? WHERE id = ? AND msg_kind = 'final' \
             AND NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = messages.bot_id AND u.role = 'user' AND u.status_ask = 0 AND u.id > messages.id)",
            params![text, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        found(self.message(id)).map(Some)
    }

    /// `files` join the bubble `id`, which becomes the final answer with `is_final`. `None` if the
    /// user wrote after it.
    pub fn add_files_to_bubble(
        &self,
        id: i64,
        files: &[Attachment],
        is_final: bool,
    ) -> DbResult<Option<Message>> {
        let Some(mut all) = self.message(id).map(|m| m.attachments) else {
            return Ok(None);
        };
        all.extend(files.iter().cloned());
        let changed = self.conn().execute(
            "UPDATE messages SET attachments = ?, msg_kind = CASE WHEN ? THEN 'final' ELSE msg_kind END WHERE id = ? \
             AND NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = messages.bot_id AND u.role = 'user' AND u.status_ask = 0 AND u.id > messages.id)",
            params![serde_json::to_string(&all)?, is_final, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        found(self.message(id)).map(Some)
    }

    /// Interim bubbles of the request without files that the user has not answered, newest first.
    pub fn open_interims(&self, request_id: i64) -> Vec<Message> {
        let c = self.conn();
        let mut statement = c
            .prepare(
                "SELECT * FROM messages WHERE request_id = ? AND msg_kind = 'interim' AND attachments IN ('', '[]') \
                 AND NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = messages.bot_id AND u.id > messages.id \
                     AND (u.role = 'user' AND u.status_ask = 0 OR json_extract(u.card, '$.kind') IN ('approval', 'batch', 'question', 'handoff'))) \
                 ORDER BY id DESC",
            )
            .unwrap();
        statement
            .query_map([request_id], crate::db::message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// An interim bubble becomes the request's final answer with its text: same id, quietly.
    /// `None` if it is no interim any more or the user wrote after it.
    pub fn promote_interim(&self, id: i64, text: &str) -> DbResult<Option<Message>> {
        let changed = self.conn().execute(
            "UPDATE messages SET text = ?, msg_kind = 'final' WHERE id = ? AND msg_kind = 'interim' \
             AND NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = messages.bot_id AND u.role = 'user' AND u.status_ask = 0 AND u.id > messages.id)",
            params![text, id],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        found(self.message(id)).map(Some)
    }

    // Marks on the user's own messages

    /// The user's messages were heard by the working Orbi (steering words). Returns the ids that
    /// changed.
    pub fn mark_heard(&self, ids: &[i64], request_id: Option<i64>) -> Vec<i64> {
        let c = self.conn();
        let mut changed = Vec::new();
        for id in ids {
            let done = c
                .execute(
                    "UPDATE messages SET heard_at = ?, request_id = COALESCE(?, request_id), wait_reason = NULL WHERE id = ? AND role = 'user' AND heard_at IS NULL",
                    params![now(), request_id, id],
                )
                .unwrap_or(0);
            if done > 0 {
                changed.push(*id);
            }
        }
        changed
    }

    /// The turn that heard these waiting messages was cut off: they are as new as before
    /// (`mark_heard`). Returns the ids that changed.
    pub fn forget_heard(&self, ids: &[i64]) -> Vec<i64> {
        let c = self.conn();
        let forget = |id: &i64| {
            c.execute(
                "UPDATE messages SET request_id = NULL, heard_at = NULL WHERE id = ? AND heard_at IS NOT NULL",
                params![id],
            )
            .is_ok_and(|n| n > 0)
        };
        ids.iter().copied().filter(forget).collect()
    }

    /// The turn `order` was cut off by the user's message `id`, which goes on with it. A turn that
    /// heard the message before did not answer it: `cut_orders` reads the link only without the mark.
    pub fn link_cut_order(&self, id: i64, order: i64) {
        let _ = self.conn().execute(
            "UPDATE messages SET request_id = ?, heard_at = NULL WHERE id = ?",
            params![order, id],
        );
    }

    // Held texts

    pub fn hold_say(
        &self,
        bot_id: &str,
        request_id: i64,
        text: &str,
        reason: &str,
        attachments: &[Attachment],
    ) -> DbResult<i64> {
        let c = self.conn();
        c.execute(
            "INSERT INTO held_says (bot_id, request_id, text, reason, attachments, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            params![bot_id, request_id, text, reason, serde_json::to_string(attachments)?, now()],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Parks check images that stayed out of the chat (reason `check_image`). Released from the
    /// start (message 0): nothing is ever posted from them; the attachment rows stay.
    pub fn keep_check_images(
        &self,
        bot_id: &str,
        request_id: i64,
        files: &[Attachment],
    ) -> DbResult<()> {
        self.conn().execute(
            "INSERT INTO held_says (bot_id, request_id, text, reason, attachments, created_at, released_message_id) VALUES (?, ?, '', 'check_image', ?, ?, 0)",
            params![bot_id, request_id, serde_json::to_string(files)?, now()],
        )?;
        Ok(())
    }

    /// Texts held for the request, released or not (test helper).
    #[cfg(test)]
    pub fn held_texts_for_test(&self, request_id: i64) -> Vec<String> {
        let c = self.conn();
        let mut statement = c
            .prepare("SELECT text FROM held_says WHERE request_id = ? ORDER BY id")
            .unwrap();
        statement
            .query_map([request_id], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// The request's held texts that are not released yet, oldest first.
    pub fn held_says(&self, request_id: i64) -> Vec<HeldSay> {
        let c = self.conn();
        let mut statement = c
            .prepare(
                "SELECT * FROM held_says WHERE request_id = ? AND released_message_id IS NULL ORDER BY id",
            )
            .unwrap();
        statement
            .query_map([request_id], held_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Requests with held texts nobody released, for a restart: `(bot, request)`.
    pub fn requests_with_held_says(&self) -> Vec<(String, i64)> {
        let c = self.conn();
        let mut statement = c
            .prepare(
                "SELECT DISTINCT bot_id, request_id FROM held_says WHERE released_message_id IS NULL",
            )
            .unwrap();
        statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Marks the request's held texts as released by message `message_id`.
    /// Same, only the texts of one Orbi: in a group several members hold texts of one request (D29).
    pub fn release_held_says_of(&self, request_id: i64, bot_id: &str, message_id: i64) {
        let _ = self.conn().execute(
            "UPDATE held_says SET released_message_id = ? WHERE request_id = ? AND bot_id = ? AND released_message_id IS NULL",
            params![message_id, request_id, bot_id],
        );
    }

    pub fn release_held_says(&self, request_id: i64, message_id: i64) {
        let _ = self.conn().execute(
            "UPDATE held_says SET released_message_id = ? WHERE request_id = ? AND released_message_id IS NULL",
            params![message_id, request_id],
        );
    }

    // Corrections for a working Orbi

    /// Stores a correction once per text (same SHA-1 on the same delegation is one row). True if new.
    pub fn add_correction(&self, delegation_id: i64, text: &str, text_sha1: &str) -> bool {
        self.conn()
            .execute(
                "INSERT OR IGNORE INTO delegation_corrections (delegation_id, text, text_sha1, created_at) VALUES (?, ?, ?, ?)",
                params![delegation_id, text, text_sha1, now()],
            )
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    pub fn has_correction(&self, delegation_id: i64, text_sha1: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM delegation_corrections WHERE delegation_id = ? AND text_sha1 = ?)",
                params![delegation_id, text_sha1],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    pub fn corrections(&self, delegation_id: i64) -> Vec<Correction> {
        let c = self.conn();
        let mut statement = c
            .prepare("SELECT * FROM delegation_corrections WHERE delegation_id = ? ORDER BY id")
            .unwrap();
        statement
            .query_map([delegation_id], correction_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// How many corrections of the delegation the working Orbi has not heard yet.
    pub fn undelivered_corrections(&self, delegation_id: i64) -> usize {
        self.corrections(delegation_id)
            .iter()
            .filter(|c| c.delivered_at.is_none())
            .count()
    }

    /// Takes the corrections nobody has delivered yet and marks them delivered in one
    /// transaction: each is returned exactly once.
    pub fn take_corrections(&self, delegation_id: i64) -> Vec<Correction> {
        let c = self.conn();
        let Ok(tx) = c.unchecked_transaction() else {
            return Vec::new();
        };
        let taken: Vec<Correction> = {
            let Ok(mut statement) = tx.prepare(
                "SELECT * FROM delegation_corrections WHERE delegation_id = ? AND delivered_at IS NULL ORDER BY id",
            ) else {
                return Vec::new();
            };
            statement
                .query_map([delegation_id], correction_row)
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default()
        };
        let at = now();
        for correction in &taken {
            let _ = tx.execute(
                "UPDATE delegation_corrections SET delivered_at = ? WHERE id = ? AND delivered_at IS NULL",
                params![at, correction.id],
            );
        }
        if tx.commit().is_err() {
            return Vec::new();
        }
        taken
    }

    // Check images

    pub fn set_attachment_sha1(&self, id: &str, sha1: &str) {
        let _ = self.conn().execute(
            "UPDATE attachments SET sha1 = ? WHERE id = ?",
            params![sha1, id],
        );
    }

    pub fn attachment_sha1(&self, id: &str) -> Option<String> {
        self.conn()
            .query_row("SELECT sha1 FROM attachments WHERE id = ?", [id], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// The newest picture of a card (`karte-…`) of this Orbi with these bytes.
    pub fn card_image_with(&self, bot_id: &str, sha1: &str) -> Option<Attachment> {
        let id: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM attachments WHERE bot_id = ? AND sha1 = ? AND name LIKE 'karte-%' \
                 ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![bot_id, sha1],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        self.attachment(&id?)
    }

    /// Records a picture the Orbi took to check its own work. The same picture twice is one row.
    pub fn add_check_image(&self, bot_id: &str, sha1: &str, source: &str) -> DbResult<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO check_images (bot_id, sha1, source, created_at) VALUES (?, ?, ?, ?)",
            params![bot_id, sha1, source, now()],
        )?;
        Ok(())
    }

    pub fn is_check_image(&self, bot_id: &str, sha1: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM check_images WHERE bot_id = ? AND sha1 = ?",
                params![bot_id, sha1],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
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
    fn migrate_twice_is_harmless_and_old_rows_have_no_kind() {
        let (db, bot) = db_with_bot();
        {
            let c = db.conn();
            migrate(&c).unwrap();
            migrate(&c).unwrap();
        }
        let old = db.add_bot_message_with(&bot, "alt", &[]).unwrap();
        assert_eq!(old.msg_kind, None);
        assert_eq!(old.request_id, None);
        assert_eq!(old.heard_at, None);
        assert_eq!(old.wait_reason, None);
        assert_eq!(old.corrected_at, None);
        assert_eq!(db.interim_count(1), 0);
    }

    /// A "how do we go on" card stands below a result while it is open; passed over, the app does not
    /// draw it, so the next result card may still join the bubble above.
    #[test]
    fn a_next_card_that_was_passed_over_does_not_stand_below() {
        let (db, bot) = db_with_bot();
        let result = db
            .add_request_message(&bot, "Drei Zelte", &[], 7, "final")
            .unwrap();
        assert!(!db.stands_below(&bot, result.id));
        let mut card = serde_json::json!({"kind": "question", "question": "Wie weiter?", "options": ["A", "B"], "next": true});
        let next = db.add_card_message(&bot, "", &card, Some(7), None).unwrap();
        assert!(db.stands_below(&bot, result.id));
        card["skipped"] = serde_json::json!(true);
        db.set_card(next.id, &card).unwrap();
        assert!(!db.stands_below(&bot, result.id));
        // A real question that was skipped still shows its row.
        let question =
            serde_json::json!({"kind": "question", "question": "Farbe?", "skipped": true});
        db.add_card_message(&bot, "", &question, Some(7), None)
            .unwrap();
        assert!(db.stands_below(&bot, result.id));
    }

    #[test]
    fn a_final_takes_the_place_of_its_interim() {
        let (db, bot) = db_with_bot();
        let interim = db
            .add_request_message(&bot, "alles", &[], 7, "interim")
            .unwrap();
        assert_eq!(db.open_interims(7).len(), 1);
        let m = db
            .promote_interim(interim.id, "alles neu")
            .unwrap()
            .unwrap();
        assert_eq!(m.id, interim.id);
        assert_eq!(m.text, "alles neu");
        assert_eq!(m.msg_kind.as_deref(), Some("final"));
        assert_eq!(db.final_of_request(7), Some(interim.id));
        assert_eq!(db.interim_count(7), 0);
        // No interim any more: nothing to take.
        assert!(db.promote_interim(interim.id, "x").unwrap().is_none());
        // The user answered the interim: it stays.
        let other = db
            .add_request_message(&bot, "zwischen", &[], 8, "interim")
            .unwrap();
        db.add_message_with(&bot, "danke", Some("queued"), None, &[])
            .unwrap();
        assert!(db.open_interims(8).is_empty());
        assert!(db.promote_interim(other.id, "x").unwrap().is_none());
    }

    /// "I create and delete two files" → approval card → "Done": the result goes below the card, not
    /// into the text above it (user test, 2026-12-22).
    #[test]
    fn an_interim_above_a_card_the_user_decided_stays_what_it_is() {
        let (db, bot) = db_with_bot();
        db.add_request_message(&bot, "Ich lösche die Dateien.", &[], 7, "interim")
            .unwrap();
        let line = db
            .add_message(&bot, "bot", "", None, false, None)
            .unwrap()
            .id;
        db.set_card(line, &serde_json::json!({ "kind": "line" }))
            .unwrap();
        assert_eq!(
            db.open_interims(7).len(),
            1,
            "a status line changes nothing"
        );
        db.set_card(line, &serde_json::json!({ "kind": "approval" }))
            .unwrap();
        assert!(db.open_interims(7).is_empty());
    }

    #[test]
    fn only_interims_of_the_request_count() {
        let (db, bot) = db_with_bot();
        db.add_request_message(&bot, "eins", &[], 7, "interim")
            .unwrap();
        db.add_request_message(&bot, "zwei", &[], 7, "interim")
            .unwrap();
        db.add_request_message(&bot, "ende", &[], 7, "final")
            .unwrap();
        db.add_request_message(&bot, "andere", &[], 8, "interim")
            .unwrap();
        db.add_message(&bot, "sent", "Okay, ich hab gestoppt.", None, false, None)
            .unwrap();
        assert_eq!(db.interim_count(7), 2);
        assert_eq!(db.request_texts(7), ["eins", "zwei", "ende"]);
        let last = db.final_of_request(7).unwrap();
        assert!(!db.user_wrote_after(&bot, last));
        db.add_message_with(&bot, "danke", Some("queued"), None, &[])
            .unwrap();
        assert!(db.user_wrote_after(&bot, last));
    }

    #[test]
    fn replace_keeps_the_id_and_marks_it() {
        let (db, bot) = db_with_bot();
        let first = db
            .add_request_message(&bot, "alt", &[], 3, "final")
            .unwrap();
        let second = db.replace_final(first.id, "neu").unwrap().unwrap();
        assert_eq!(second.id, first.id);
        assert_eq!(second.text, "neu");
        assert!(second.corrected_at.is_none());
        // An interim is never replaced.
        let interim = db
            .add_request_message(&bot, "zwischen", &[], 3, "interim")
            .unwrap();
        assert!(db.replace_final(interim.id, "x").unwrap().is_none());
        assert_eq!(db.message(interim.id).unwrap().text, "zwischen");
    }

    #[test]
    fn replace_is_refused_by_the_update_itself_once_the_user_wrote() {
        let (db, bot) = db_with_bot();
        let first = db
            .add_request_message(&bot, "alt", &[], 3, "final")
            .unwrap();
        // The caller's earlier check saw nothing; the user writes before the UPDATE runs.
        db.add_message_with(&bot, "danke", Some("queued"), None, &[])
            .unwrap();
        assert!(db.replace_final(first.id, "neu").unwrap().is_none());
        assert_eq!(db.message(first.id).unwrap().text, "alt");
        assert!(db.message(first.id).unwrap().corrected_at.is_none());
    }

    #[test]
    fn the_answer_to_a_card_counts_as_the_user_writing() {
        let (db, bot) = db_with_bot();
        let first = db
            .add_request_message(&bot, "alt", &[], 3, "final")
            .unwrap();
        assert!(!db.user_wrote_after(&bot, first.id));
        db.add_message_with(&bot, "Ja", Some("queued"), None, &[])
            .unwrap();
        // The row is a card answer, not a typed message.
        db.conn()
            .execute(
                "UPDATE messages SET card_answer = 1 WHERE bot_id = ? AND role = 'user'",
                [&bot],
            )
            .unwrap();
        assert!(db.user_wrote_after(&bot, first.id));
        assert!(db.replace_final(first.id, "neu").unwrap().is_none());
    }

    #[test]
    fn held_texts_stay_out_of_messages_and_reply_before() {
        let (db, bot) = db_with_bot();
        let id = db.hold_say(&bot, 5, "gehalten", "budget", &[]).unwrap();
        let user = db
            .add_message_with(&bot, "ok", Some("queued"), None, &[])
            .unwrap();
        assert_eq!(db.reply_before(&bot, user.id + 1), None);
        assert_eq!(db.held_says(5).len(), 1);
        assert_eq!(db.held_says(5)[0].id, id);
        assert_eq!(db.requests_with_held_says(), [(bot.clone(), 5)]);
        db.release_held_says(5, 99);
        assert!(db.held_says(5).is_empty());
        assert!(db.requests_with_held_says().is_empty());
    }

    #[test]
    fn a_here_sentence_is_stored_once_per_delegation_and_is_no_reply() {
        let (db, bot) = db_with_bot();
        db.add_bot_message_with(&bot, "Meine Liste", &[]).unwrap();
        let here = db
            .add_here_message(&bot, "@Toni bittet mich um etwas.", 7)
            .unwrap()
            .expect("the first sentence of delegation 7");
        assert_eq!(here.role, "bot");
        assert_eq!(here.msg_kind.as_deref(), Some("here"));
        assert_eq!(here.delegation_id, Some(7));
        assert_eq!(here.request_id, None);
        // Once per delegation; another delegation has its own.
        assert!(db.add_here_message(&bot, "Nochmal.", 7).unwrap().is_none());
        assert!(db.add_here_message(&bot, "Anderes.", 8).unwrap().is_some());
        assert_eq!(db.messages_of_delegation(7).len(), 1);
        // What the user answers is the Orbi's own bubble before the sentences (NULL kinds count).
        let user = db
            .add_message_with(&bot, "ja", Some("queued"), None, &[])
            .unwrap();
        assert_eq!(
            db.reply_before(&bot, user.id).as_deref(),
            Some("Meine Liste")
        );
    }

    #[test]
    fn the_heard_mark_changes_once() {
        let (db, bot) = db_with_bot();
        let m = db
            .add_message_with(&bot, "stopp", Some("queued"), None, &[])
            .unwrap();
        assert_eq!(db.mark_heard(&[m.id], Some(4)), [m.id]);
        assert!(db.mark_heard(&[m.id], Some(4)).is_empty());
        let heard = db.message(m.id).unwrap();
        assert!(heard.heard_at.is_some());
        assert_eq!(heard.request_id, Some(4));
    }

    #[test]
    fn a_correction_is_stored_once_and_delivered_once() {
        let (db, _) = db_with_bot();
        assert!(db.add_correction(1, "nimm Blau", "aa"));
        assert!(!db.add_correction(1, "nimm Blau", "aa"));
        assert!(db.add_correction(1, "nimm Rot", "bb"));
        assert!(db.add_correction(2, "nimm Blau", "aa"));
        assert_eq!(db.take_corrections(1).len(), 2);
        assert!(db.take_corrections(1).is_empty());
        assert_eq!(db.corrections(1).len(), 2);
        assert!(db.corrections(1).iter().all(|c| c.delivered_at.is_some()));
        assert_eq!(db.take_corrections(2).len(), 1);
    }

    #[test]
    fn check_images_are_per_bot_and_by_hash() {
        let (db, bot) = db_with_bot();
        let other = db.create_bot("B", None, "claude", None, None, false).id;
        db.add_check_image(&bot, "abc", "screen").unwrap();
        db.add_check_image(&bot, "abc", "screen").unwrap();
        assert!(db.is_check_image(&bot, "abc"));
        assert!(!db.is_check_image(&other, "abc"));
        let file = db
            .add_attachment("f1", &bot, "a.png", "image/png", 3)
            .unwrap();
        assert_eq!(db.attachment_sha1(&file.id), None);
        db.set_attachment_sha1("f1", "abc");
        assert_eq!(db.attachment_sha1("f1").as_deref(), Some("abc"));
    }
}
