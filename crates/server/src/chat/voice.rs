//! The voice of a group request (D15, changed by D29 and D31): what the database keeps of it.
//!
//! A user message to a group is a request (its id is the `request_id`). Every member's text is a
//! visible bubble (`msg_kind` `interim` or `final`, each member under its own budget) and stays in
//! the discussion (`kind` stays NULL), so the Orbis read each other. The first member that speaks
//! claims the voice with one `UPDATE ... WHERE voice IS NULL`, so two members that start at the
//! same time never both get it; the voice only decides who sums the request up. Rows with
//! `msg_kind = 'member'` are from before D29 and do not count as unread.
//!
//! Everything is additive: old rows read as NULL and old groups have no request row.

use crate::db::{Attachment, Db, DbResult, GroupMessage, Message, found, now};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS group_requests (
  request_id INTEGER PRIMARY KEY,
  group_id TEXT NOT NULL,
  lead TEXT,
  voice TEXT,
  route_message_id INTEGER,
  created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS group_messages_request ON group_messages(request_id) WHERE request_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS group_messages_delegation ON group_messages(delegation_id) WHERE delegation_id IS NOT NULL;
";

const COLUMNS: [(&str, &str, &str); 3] = [
    ("group_messages", "delegation_id", "INTEGER"),
    ("group_messages", "msg_kind", "TEXT"),
    ("group_messages", "request_id", "INTEGER"),
];

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column, kind) in COLUMNS {
        crate::db::add_column(c, table, &format!("{column} {kind}"))?;
    }
    c.execute_batch(SCHEMA)
}

impl Db {
    /// Opens the request row of a user message, in the caller's write. `voice` is preset when
    /// exactly one member was named. A second call changes nothing.
    pub(crate) fn open_group_request(
        c: &Connection,
        request: i64,
        group: &str,
        lead: Option<&str>,
        voice: Option<&str>,
    ) -> DbResult<()> {
        c.execute(
            "INSERT OR IGNORE INTO group_requests (request_id, group_id, lead, voice, created_at) VALUES (?, ?, ?, ?, ?)",
            params![request, group, lead, voice, now()],
        )?;
        Ok(())
    }

    /// The voice of the request, if one spoke yet.
    pub fn group_voice(&self, request: i64) -> Option<String> {
        self.conn()
            .query_row(
                "SELECT voice FROM group_requests WHERE request_id = ?",
                [request],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// Claims the voice of the request for `bot`. The first caller wins, atomically; the answer
    /// is who has the voice now (the caller, or the member that was first). A request without a
    /// row gets one, so a request that started before this version also has one voice.
    pub fn claim_group_voice(&self, request: i64, group: &str, bot: &str) -> DbResult<String> {
        let c = self.conn();
        c.execute(
            "INSERT OR IGNORE INTO group_requests (request_id, group_id, created_at) VALUES (?, ?, ?)",
            params![request, group, now()],
        )?;
        c.execute(
            "UPDATE group_requests SET voice = ?1 WHERE request_id = ?2 AND voice IS NULL",
            params![bot, request],
        )?;
        let voice = c.query_row(
            "SELECT voice FROM group_requests WHERE request_id = ?",
            [request],
            |r| r.get::<_, Option<String>>(0),
        )?;
        Ok(voice.unwrap_or_else(|| bot.to_string()))
    }

    /// An Orbi's text of a request with a `msg_kind` (`member`, `interim`, `final`) or none. A
    /// member line is part of the discussion: `kind` stays NULL.
    pub fn add_request_line(
        &self,
        group: &str,
        request: i64,
        sender: &str,
        text: &str,
        files: &[Attachment],
        msg_kind: Option<&str>,
    ) -> DbResult<GroupMessage> {
        let id = {
            let c = self.conn();
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO group_messages (id, group_id, sender, text, attachments, request_id, msg_kind, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![id, group, sender, text, serde_json::to_string(files)?, request, msg_kind, now()],
            )?;
            id
        };
        found(self.group_message(id))
    }

    /// A question card of an Orbi: a row of the group whose text is the question (`group_question.rs`).
    /// In a request of the user the first member to speak claims the voice, with a card too.
    pub fn add_group_question(
        &self,
        group: &str,
        request: Option<i64>,
        sender: &str,
        text: &str,
        card: &Value,
    ) -> DbResult<GroupMessage> {
        if let Some(request) = request {
            self.claim_group_voice(request, group, sender)?;
        }
        let id = {
            let c = self.conn();
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO group_messages (id, group_id, sender, text, card, request_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![id, group, sender, text, card.to_string(), request, now()],
            )?;
            id
        };
        found(self.group_message(id))
    }

    /// Every question card of a group, oldest first.
    pub fn group_questions(&self, group: &str) -> Vec<GroupMessage> {
        let ids: Vec<i64> = {
            let c = self.conn();
            let read = || -> rusqlite::Result<Vec<i64>> {
                c.prepare("SELECT id FROM group_messages WHERE group_id = ? AND card IS NOT NULL AND json_extract(card, '$.kind') = 'question' ORDER BY id")?
                    .query_map([group], |r| r.get(0))?
                    .collect()
            };
            read().unwrap_or_default()
        };
        ids.into_iter()
            .filter_map(|id| self.group_message(id))
            .collect()
    }

    /// Answered question cards (`id`, new text, card) and the turn that brings the answer to the
    /// asker, in one write: no card is answered without a turn that knows it.
    pub fn answer_group_questions(
        &self,
        cards: &[(i64, String, Value)],
        asker: &str,
        words: &str,
        turn: &Value,
    ) -> DbResult<Message> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        tx.execute(
            "INSERT INTO messages (id, bot_id, role, text, card, status, created_at) VALUES (?, ?, 'group', ?, ?, 'queued', ?)",
            params![id, asker, words, turn.to_string(), now()],
        )?;
        for (card_id, text, card) in cards {
            let mut card = card.clone();
            card["answeredBy"] = json!(id);
            tx.execute(
                "UPDATE group_messages SET text = ?, card = ? WHERE id = ?",
                params![text, card.to_string(), card_id],
            )?;
        }
        tx.commit()?;
        drop(c);
        found(self.message(id))
    }

    /// The Orbis other than `bot_id` that posted a text in this request, oldest first, each once
    /// (D29: every member's text is a bubble, so the voice sums up when others spoke).
    pub fn other_senders(&self, request: i64, bot_id: &str) -> Vec<String> {
        let c = self.conn();
        let mut s = c
            .prepare(
                "SELECT sender FROM group_messages WHERE request_id = ? AND sender IS NOT NULL AND sender != ? AND kind IS NULL GROUP BY sender ORDER BY MIN(id)",
            )
            .unwrap();
        s.query_map(rusqlite::params![request, bot_id], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Interim bubbles this Orbi posted in this request (files included).
    pub fn group_interim_count(&self, request: i64, voice: &str) -> u32 {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM group_messages WHERE request_id = ? AND sender = ? AND msg_kind = 'interim'",
                params![request, voice],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// The request's latest final bubble of the voice.
    pub fn group_final_of(&self, request: i64, voice: &str) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM group_messages WHERE request_id = ? AND sender = ? AND msg_kind = 'final' ORDER BY id DESC LIMIT 1",
                params![request, voice],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether the user wrote in the group after message `id` (a reaction to a final answer).
    pub fn group_user_wrote_after(&self, group: &str, id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM group_messages WHERE group_id = ? AND sender IS NULL AND kind IS NULL AND routine IS NULL AND id > ? LIMIT 1",
                params![group, id],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// New text for a final bubble of a group request: same id. The guard of
    /// `group_user_wrote_after` sits in the UPDATE itself, like the direct chat's `replace_final`:
    /// if the user wrote in the group after the bubble (also between the caller's check and now),
    /// the bubble keeps its text and the new text becomes a new final bubble of the same request
    /// and sender, in the same lock. A row that is no final changes nothing.
    pub fn replace_group_final(&self, id: i64, text: &str) -> DbResult<GroupMessage> {
        let id = {
            let c = self.conn();
            let changed = c.execute(
                "UPDATE group_messages SET text = ? WHERE id = ? AND msg_kind = 'final' \
                 AND NOT EXISTS (SELECT 1 FROM group_messages u WHERE u.group_id = group_messages.group_id \
                 AND u.sender IS NULL AND u.kind IS NULL AND u.routine IS NULL AND u.id > group_messages.id)",
                params![text, id],
            )?;
            let answered = if changed == 0 {
                c.query_row(
                    "SELECT group_id, sender, request_id FROM group_messages WHERE id = ? AND msg_kind = 'final'",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                        ))
                    },
                )
                .optional()?
            } else {
                None
            };
            match answered {
                Some((group, sender, request)) => {
                    let new = Self::next_message_id(&c)?;
                    c.execute(
                        "INSERT INTO group_messages (id, group_id, sender, text, attachments, request_id, msg_kind, created_at) VALUES (?, ?, ?, ?, '[]', ?, 'final', ?)",
                        params![new, group, sender, text, request, now()],
                    )?;
                    new
                }
                None => id,
            }
        };
        found(self.group_message(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_claim_wins_and_the_second_reads_it() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        assert_eq!(db.claim_group_voice(10, "g", "a").unwrap(), "a");
        assert_eq!(db.claim_group_voice(10, "g", "b").unwrap(), "a");
        assert_eq!(db.claim_group_voice(10, "g", "a").unwrap(), "a");
        assert_eq!(db.group_voice(10).as_deref(), Some("a"));
        assert_eq!(db.group_voice(11), None);
    }

    #[test]
    fn a_preset_voice_is_never_taken() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        Db::open_group_request(&db.conn(), 5, "g", None, Some("a")).unwrap();
        assert_eq!(db.claim_group_voice(5, "g", "b").unwrap(), "a");
    }

    /// A group, two Orbis, the user's root message and the turn of the asker, as a delegation
    /// from a group turn needs them.
    fn scene(db: &Db) -> (crate::db::Bot, crate::db::Bot, i64) {
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        db.conn()
            .execute(
                "INSERT INTO groups (id, name, created_at) VALUES ('g', 'G', 0)",
                [],
            )
            .unwrap();
        let root = db.add_group_message("g", None, "Macht das", None).unwrap();
        let card = serde_json::json!({"groupId": "g", "groupMessageId": root.id, "round": 1});
        let turn = db
            .add_message(&ava.id, "group", "", Some(&card), false, Some("running"))
            .unwrap();
        (ava, bea, turn.id)
    }

    fn ask<'a>(
        from: &'a str,
        to: &'a str,
        key: &'a str,
        turn: i64,
        root: Option<i64>,
        join: bool,
    ) -> crate::db::NewDelegation<'a> {
        crate::db::NewDelegation {
            from_bot: from,
            to_bot: to,
            origin: Some("g"),
            parent_id: None,
            root_id: root,
            depth: 1,
            brief: "Prüf das",
            idempotency_key: key,
            turn_id: turn,
            deadline: None,
            say: Some("Ich frage Bea."),
            join,
        }
    }

    #[test]
    fn a_group_handoff_line_once_on_retry_and_join() {
        use crate::db::SentRow;
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let (ava, bea, turn) = scene(&db);
        let (d, created, joined) = db
            .create_delegation(&ask(&ava.id, &bea.id, "k1", turn, None, false))
            .unwrap();
        assert!(!joined);
        let (peer, SentRow::Group(row)) = created.unwrap() else {
            panic!("a group ask writes a group row");
        };
        // No `sent` note in the asker's direct chat, a `peer` turn for the asked Orbi.
        assert_eq!(db.message(peer).unwrap().role, "peer");
        assert!(
            db.messages_of_delegation(d.id)
                .iter()
                .all(|m| m.role != "sent")
        );
        let line = db.group_message(row).unwrap();
        assert_eq!(line.kind.as_deref(), Some("handoff"));
        assert_eq!(line.delegation_id, Some(d.id));
        assert_eq!(line.sender.as_deref(), Some(ava.id.as_str()));
        assert!(line.request_id.is_some());
        // The same ask again (a retry) writes nothing; a reworded one joins the open job.
        let (same, none, _) = db
            .create_delegation(&ask(&ava.id, &bea.id, "k1", turn, None, false))
            .unwrap();
        assert!((same.id, none.is_none()) == (d.id, true));
        let (open, none, joined) = db
            .create_delegation(&ask(&ava.id, &bea.id, "k2", turn, Some(d.root_id), true))
            .unwrap();
        assert!((open.id, none.is_none(), joined) == (d.id, true, true));
        assert_eq!(db.group_rows_of_delegation(d.id).len(), 1);
    }

    #[test]
    fn handoff_rows_do_not_count_as_unread() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let (ava, bea, turn) = scene(&db);
        db.mark_group_read("g").unwrap();
        db.create_delegation(&ask(&ava.id, &bea.id, "k1", turn, None, false))
            .unwrap();
        assert_eq!(db.group("g").unwrap().unread, 0);
        db.add_group_message("g", Some(&bea.id), "Fertig", None)
            .unwrap();
        assert_eq!(db.group("g").unwrap().unread, 1);
        // An old member line is no new bubble; a member's result in a request is (D29).
        Db::open_group_request(&db.conn(), 1, "g", None, None).unwrap();
        db.add_request_line("g", 1, &bea.id, "Auch", &[], Some("member"))
            .unwrap();
        assert_eq!(db.group("g").unwrap().unread, 1);
        db.add_request_line("g", 1, &bea.id, "Ergebnis", &[], Some("final"))
            .unwrap();
        assert_eq!(db.group("g").unwrap().unread, 2);
    }

    #[test]
    fn two_members_claiming_at_once_get_one_voice() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let winners: Vec<String> = std::thread::scope(|s| {
            let claims: Vec<_> = (0..8)
                .map(|n| {
                    let db = &db;
                    s.spawn(move || db.claim_group_voice(3, "g", &format!("bot{n}")).unwrap())
                })
                .collect();
            claims.into_iter().map(|c| c.join().unwrap()).collect()
        });
        assert!(winners.iter().all(|w| *w == winners[0]), "{winners:?}");
    }

    /// The race of `gate_group_say`: its `group_user_wrote_after` check saw nothing, then the user
    /// writes, then the UPDATE runs. The answered final keeps its text; the new text is a new
    /// final bubble of the same request, as in the direct chat (`replace_final`).
    #[test]
    fn a_final_the_user_answered_stays_and_the_new_text_is_a_new_bubble() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let (ava, _, _) = scene(&db);
        let root = db.group_messages("g", i64::MAX, 10)[0].id;
        let answer = db
            .add_request_line("g", root, &ava.id, "Erste Antwort", &[], Some("final"))
            .unwrap();
        assert!(!db.group_user_wrote_after("g", answer.id));
        db.add_group_message("g", None, "Danke, und noch was", None)
            .unwrap();
        let now = db.replace_group_final(answer.id, "Neue Antwort").unwrap();
        assert_eq!(db.group_message(answer.id).unwrap().text, "Erste Antwort");
        assert_ne!(now.id, answer.id);
        assert_eq!(now.text, "Neue Antwort");
        assert_eq!(now.msg_kind.as_deref(), Some("final"));
        assert_eq!(now.request_id, Some(root));
        assert_eq!(now.sender.as_deref(), Some(ava.id.as_str()));
        assert_eq!(db.group_final_of(root, &ava.id), Some(now.id));
    }

    #[test]
    fn a_final_nobody_answered_is_replaced_in_place() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let (ava, bea, _) = scene(&db);
        let root = db.group_messages("g", i64::MAX, 10)[0].id;
        let answer = db
            .add_request_line("g", root, &ava.id, "Erste Antwort", &[], Some("final"))
            .unwrap();
        // Another Orbi's text and a status question are no answer of the user.
        db.add_request_line("g", root, &bea.id, "Auch", &[], Some("interim"))
            .unwrap();
        db.add_group_status("g", "status_ask", "Wie weit?", None, None)
            .unwrap();
        let now = db.replace_group_final(answer.id, "Neue Antwort").unwrap();
        assert_eq!(now.id, answer.id);
        assert_eq!(db.group_message(answer.id).unwrap().text, "Neue Antwort");
    }

    #[test]
    fn an_interim_is_never_replaced_as_a_final() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let (ava, _, _) = scene(&db);
        let root = db.group_messages("g", i64::MAX, 10)[0].id;
        let interim = db
            .add_request_line("g", root, &ava.id, "Zwischen", &[], Some("interim"))
            .unwrap();
        let count = db.group_messages("g", i64::MAX, 50).len();
        let now = db.replace_group_final(interim.id, "x").unwrap();
        assert_eq!((now.id, now.text.as_str()), (interim.id, "Zwischen"));
        assert_eq!(db.group_messages("g", i64::MAX, 50).len(), count);
    }
}
