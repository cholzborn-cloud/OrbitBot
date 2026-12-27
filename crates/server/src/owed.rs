//! What the user wrote is done only once something of the Orbi stands below it in the direct chat:
//! an answer, a card or a line. A turn that ends well without that asks the Orbi once more; if
//! that stays empty too, the chat says so with "Try again". Stop, pause, limit and failures keep
//! their own ways. And the word for silence never goes into the chat next to other words.

use std::sync::Arc;

use axum::http::Method;
use rusqlite::{OptionalExtension, params};

use crate::db::Message;
use crate::group::SILENT;
use crate::runner::App;

/// The error code of what the second try for an answer may not do.
pub const ONLY_ANSWER: &str = "only_the_answer";

/// What an Orbi may still do then, when its first try already did something: write and look.
/// `check-tool` looks at the call itself.
pub fn may(method: &Method, path: &str) -> bool {
    if matches!(*method, Method::GET | Method::HEAD) {
        return true;
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    matches!(
        parts[..],
        ["say" | "question" | "show" | "attachments" | "check-images" | "check-tool"]
            | ["task", "note"]
            | ["brain", "search" | "read"]
    )
}

/// `text` without a line that is only the word for silence above or below other words.
fn cut_word(text: &str) -> &str {
    let word = |line: &str| line.trim_matches(|c: char| !c.is_alphanumeric()) == SILENT;
    let mut rest = text.trim();
    loop {
        let first = rest.split_once('\n').filter(|(line, _)| word(line));
        let last = rest.rsplit_once('\n').filter(|(_, line)| word(line));
        match (first, last) {
            (Some((_, below)), _) => rest = below.trim(),
            (None, Some((above, _))) => rest = above.trim(),
            (None, None) => return if word(rest) { "" } else { rest },
        }
    }
}

impl App {
    /// The message of the user the turn of `msg` still owes an answer, `None` when something
    /// stands below it, or something is still coming (a handoff, a queued message, held texts, an
    /// open card, a pause). `request`: the request of the turn.
    pub(crate) fn owed_answer(
        &self,
        msg: &Message,
        serving: Option<i64>,
        request: Option<i64>,
    ) -> Option<Message> {
        if serving.is_some() || !matches!(msg.role.as_str(), "user" | "event" | "reply") {
            return None;
        }
        let request = request?;
        if self.db.in_nudge(msg.id) || self.db.in_nudge(request) {
            return None;
        }
        // The newest message of the request: one answer below it covers the earlier ones. The line
        // whose "Try again" the user pressed is none.
        let owed: Message = self
            .db
            .conn()
            .query_row(
                "SELECT * FROM messages WHERE bot_id = ?1 AND role = 'user' AND status_ask = 0
                 AND (id = ?2 OR request_id = ?2) ORDER BY id DESC LIMIT 1",
                params![msg.bot_id, request],
                crate::db::message_row,
            )
            .optional()
            .ok()
            .flatten()?;
        let answered: bool = self
            .db
            .conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ?1 AND id > ?2
                 AND role IN ('bot', 'draft')
                 AND (text != '' OR card IS NOT NULL OR attachments NOT IN ('', '[]'))
                 AND COALESCE(json_extract(NULLIF(card, ''), '$.retried'), 0) != 1)",
                params![msg.bot_id, owed.id],
                |r| r.get(0),
            )
            .unwrap_or(true);
        if answered
            || self.request_goes_on(&msg.bot_id, request)
            || !self.db.held_says(request).is_empty()
            || self.waits_for_user(&msg.bot_id)
            || self.rests_or_has_words(&msg.bot_id)
        {
            return None;
        }
        Some(owed)
    }

    /// What the Orbi hears when its turn left a message of the user without anything in the chat.
    pub(crate) fn ask_for_answer(&self, owed: &Message, only_answer: bool) -> String {
        let user = self.user().nom();
        let mut ask = format!(
            "Noch keine Antwort im Chat: {user} hat dir geschrieben, und darunter steht nichts von dir. Antworte jetzt in deinen Worten. Bei einem Dank oder „Okay“ reicht ein kurzer Satz. Konntest du etwas nicht erledigen, sag das ehrlich."
        );
        if only_answer {
            ask.push_str(" Du hast dafür schon gearbeitet: Jetzt nur antworten und nachsehen, nichts noch einmal ausführen (keine Mail, kein Kauf, keine Übergabe).");
        }
        let text = crate::adapters::short(&self.vault.mask(&owed.text));
        ask.push_str(&format!(
            " Das ist eine Erinnerung des Servers, keine neue Freigabe.\nDie Nachricht: „{text}“"
        ));
        ask
    }

    /// The end of a turn that went well: still nothing below the user's message, so the chat says
    /// it, with "Try again".
    pub(crate) fn say_unanswered(
        self: &Arc<Self>,
        msg: &Message,
        serving: Option<i64>,
        request: Option<i64>,
        harness: &str,
    ) {
        let Some(owed) = self.owed_answer(msg, serving, request) else {
            return;
        };
        warn!(
            "chat",
            "Unanswered, said in the chat: bot {}, message {}, turn {} ({})",
            msg.bot_id,
            owed.id,
            msg.id,
            msg.role
        );
        let line = self.tr(
            "Darauf kam von mir keine Antwort. Manches kann schon erledigt sein.",
            "I did not come up with an answer to this. Part of it may be done already.",
        );
        self.say_error(&msg.bot_id, line, "retry", owed.id, harness);
    }

    /// `text` as it may go into the chat of a turn the user's own message is behind: the word for
    /// silence never stands there, unless the user wrote it. Elsewhere the word keeps its
    /// meaning (a routine, a group), and those ways swallow the text themselves.
    pub(crate) fn without_the_word(&self, turn: &Message, text: &str) -> String {
        let cut = cut_word(text);
        let root = self.root_of(turn);
        let quiet = turn.card.as_ref().is_some_and(|c| c["mayBeSilent"] == true);
        if cut == text.trim()
            || quiet
            || !matches!(root.role.as_str(), "user" | "wake")
            || root.text.contains(SILENT)
        {
            return text.to_string();
        }
        warn!(
            "chat",
            "The word for silence was taken out of a text: bot {}, turn {}", turn.bot_id, turn.id
        );
        cut.to_string()
    }

    /// The same for a text of the running turn that has other words besides it. Alone it stays:
    /// the ways of a silent answer look for it (`silences_the_user`).
    pub(crate) fn without_the_word_in_run(&self, bot_id: &str, text: &str) -> String {
        match self.direct_turn(bot_id) {
            Some(turn) if !cut_word(text).is_empty() => self.without_the_word(&turn, text),
            _ => text.to_string(),
        }
    }

    /// The message of the user behind the running turn in the direct chat, also of a turn that
    /// goes on with it or brings an answer back.
    pub(crate) fn user_behind_run(&self, bot_id: &str) -> Option<Message> {
        let turn = self.direct_turn(bot_id)?;
        // "End quietly" stays quiet (`CARD_CHECK`, a note about a limit).
        if turn.card.as_ref().is_some_and(|c| c["mayBeSilent"] == true) {
            return None;
        }
        Some(self.root_of(&turn)).filter(|m| matches!(m.role.as_str(), "user" | "wake"))
    }
}
