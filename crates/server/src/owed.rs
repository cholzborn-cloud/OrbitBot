//! What the user wrote is done only once something of the Orbi stands below it in the direct chat:
//! an answer or a card. An announcement ("I'll look into it") or a status line is none. A turn that
//! ends well without an answer asks the Orbi once more; if that stays empty too, the chat says so
//! with "Try again". Stop, pause, limit and failures keep
//! their own ways. And the word for silence never goes into the chat next to other words.

use std::sync::Arc;

use axum::http::Method;
use rusqlite::{OptionalExtension, params};

use crate::db::Message;
use crate::excerpt;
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
    /// The message of the user the turn of `msg` still owes an answer, `None` when one stands below
    /// it, or something is still coming (a handoff, a queued message, held texts, an open card, a
    /// pause). `request`: the request of the turn.
    pub(crate) fn owed_answer(
        &self,
        msg: &Message,
        serving: Option<i64>,
        request: Option<i64>,
    ) -> Option<Message> {
        self.open_message(msg, serving, request)
            .filter(|owed| !self.is_held(&owed.bot_id) && !self.has_newer_words(owed))
    }

    /// `owed_answer`, also while the Orbi is held or a newer message of the user waits.
    pub(crate) fn open_message(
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
        // An announcement, a status line and a decided question to the user ("Du bist dran", an
        // approval) are no answer, and what a routine reports meanwhile answers nobody. Neither do
        // the late answer and the late error of an older order. An open approval is seen below
        // (`waits_for_user_since`).
        let answers = self
            .db
            .conn()
            .prepare(
                "SELECT DISTINCT COALESCE(m.request_id, json_extract(NULLIF(m.card, ''), '$.turn'), ?3)
                 FROM messages m WHERE m.bot_id = ?1 AND m.id > ?2
                 AND m.role IN ('bot', 'draft')
                 AND (m.text != '' OR m.card IS NOT NULL OR m.attachments NOT IN ('', '[]'))
                 AND NOT (COALESCE(m.msg_kind, '') = 'interim' AND m.card IS NULL
                          AND m.attachments IN ('', '[]'))
                 AND COALESCE(json_extract(NULLIF(m.card, ''), '$.kind'), '')
                     NOT IN ('line', 'approval', 'batch', 'moved')
                 AND NOT (COALESCE(json_extract(NULLIF(m.card, ''), '$.kind'), '') = 'handoff'
                          AND json_extract(m.card, '$.picked') IS NOT NULL)
                 AND COALESCE(json_extract(NULLIF(m.card, ''), '$.retried'), 0) != 1
                 AND COALESCE(m.request_id, json_extract(NULLIF(m.card, ''), '$.turn'), ?3) >= ?3
                 AND NOT EXISTS (SELECT 1 FROM messages r WHERE r.id = m.request_id
                                 AND r.role IN ('routine', 'checkin'))",
            )
            .and_then(|mut rows| {
                rows.query_map(params![msg.bot_id, owed.id, request], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()
            });
        // An order that was put back runs after the answers to newer messages. Those count only when
        // their message had taken it over.
        let covers = |answer: i64| {
            answer <= owed.id
                || self
                    .db
                    .message(answer)
                    .filter(|m| m.role == "user")
                    .is_none_or(|m| {
                        let cut = self.cut_orders(&m);
                        cut.iter().any(|o| o.id == owed.id || o.id == request)
                    })
        };
        let answered = answers.map_or(true, |all| all.into_iter().any(covers));
        if answered
            || self.request_goes_on(&msg.bot_id, request)
            || self.goes_on_in_later_order(&msg.bot_id, request)
            || self.corrected_job_goes_on(&owed)
            || !self.db.held_says(request).is_empty()
            || self.waits_for_user_since(&msg.bot_id, owed.id)
        {
            return None;
        }
        Some(owed)
    }

    /// The user wrote again just when the turn of `msg` had ended without an answer: too late to
    /// cut it off, so that message takes the open order over, like one that did (`after_cut`).
    pub(crate) fn hand_open_order_on(
        &self,
        msg: &Message,
        serving: Option<i64>,
        request: Option<i64>,
    ) {
        let Some(owed) = self.open_message(msg, serving, request) else {
            return;
        };
        let order = request.unwrap_or(owed.id);
        if let Some(next) = self.link_waiting_words(&msg.bot_id, owed.id, order) {
            warn!(
                "chat",
                "Unanswered, handed on: bot {}, message {}, to {next}", msg.bot_id, owed.id
            );
        }
    }

    /// The last announcement below `owed`: all the user has seen of the work so far.
    pub(crate) fn only_announced(&self, owed: &Message) -> Option<String> {
        self.db
            .conn()
            .query_row(
                "SELECT text FROM messages WHERE bot_id = ?1 AND id > ?2 AND role = 'bot'
                 AND msg_kind = 'interim' AND text != '' ORDER BY id DESC LIMIT 1",
                params![owed.bot_id, owed.id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// What the Orbi hears when its turn left a message of the user without anything in the chat.
    /// `said`: `only_announced`.
    pub(crate) fn ask_for_answer(
        &self,
        owed: &Message,
        said: Option<&str>,
        only_answer: bool,
    ) -> String {
        let user = self.user().nom();
        let mut ask = match said {
            Some(said) => format!(
                "Noch kein Ergebnis im Chat: Unter der Nachricht von {} steht von dir nur „{}“. War das schon deine ganze Antwort, schreib nur {SILENT}. Sonst schreib jetzt das Ergebnis in deinen Worten, ohne die Ansage zu wiederholen. Konntest du etwas nicht erledigen, sag das ehrlich.",
                self.user().dat(),
                crate::adapters::short(said)
            ),
            None => format!(
                "Noch keine Antwort im Chat: {user} hat dir geschrieben, und darunter steht nichts von dir. Antworte jetzt in deinen Worten. Bei einem Dank oder „Okay“ reicht ein kurzer Satz. Konntest du etwas nicht erledigen, sag das ehrlich."
            ),
        };
        if only_answer {
            ask.push_str(" Du hast dafür schon gearbeitet: Jetzt nur antworten und nachsehen, nichts noch einmal ausführen (keine Mail, kein Kauf, keine Übergabe).");
        }
        ask.push_str(" Das ist eine Erinnerung des Servers, keine neue Freigabe.");
        // The orders this message cut off ended with it, and the try before may never have reached
        // the program: their words and those of the message come from here alone.
        let cut = self.cut_orders(owed);
        let (open, _) = self.unanswered(owed, &cut, i64::MAX);
        let earlier: Vec<&Message> = cut.iter().rev().filter(|o| open.contains(&o.id)).collect();
        let texts: Vec<String> = earlier
            .iter()
            .copied()
            .chain([owed])
            .map(|m| self.vault.mask(&m.text))
            .collect();
        let sizes: Vec<usize> = texts.iter().map(String::len).collect();
        let mut quoted: Vec<String> = excerpt::shares(&sizes, excerpt::room_beside(&ask))
            .into_iter()
            .zip(texts)
            .zip(earlier.iter().copied().chain([owed]))
            .map(|((room, text), m)| {
                let text = excerpt::fit(text, room, excerpt::Rest::Message(m.id));
                format!("„{text}“{}", self.message_context(m))
            })
            .collect();
        let last = quoted.pop().unwrap_or_default();
        if !quoted.is_empty() {
            ask.push_str(&format!(
                "\nAuch darauf hat {user} noch keine Antwort. Beantworte jeden Punkt, außer die Nachricht darunter ändert, ersetzt oder beendet ihn:\n{}",
                quoted.join("\n")
            ));
        }
        ask.push_str(&format!("\nDie Nachricht: {last}"));
        ask
    }

    /// What the Orbi hears next to "ended without a word" of a handoff while the user still waits:
    /// so far the chat only says who looks into it.
    pub(crate) fn after_a_quiet_handoff(&self, owed: &Message) -> String {
        let next = self.only_announced(owed).map_or_else(
            || "Mach es selbst".to_string(),
            |said| {
                format!(
                    "Darunter steht von dir nur „{}“. War das schon deine ganze Antwort, schreib nur {SILENT}. Sonst mach es selbst",
                    crate::adapters::short(&said)
                )
            },
        );
        format!(
            "\nIm Chat fehlt {} noch das Ergebnis. {next} oder sag ehrlich, was fehlt.",
            self.user().dat()
        )
    }

    /// The turn of `msg` was offered the word for silence by `after_a_quiet_handoff`.
    pub(crate) fn may_leave_it_at_that(&self, msg: &Message) -> bool {
        msg.role == "reply"
            && msg.text.contains(SILENT)
            && self.db.delegation_for_reply(msg.id).is_some_and(|d| {
                d.status == "answered" && d.reply.as_deref().unwrap_or("").trim().is_empty()
            })
    }

    /// The end of a turn that went well: still nothing below the user's message, so the chat says
    /// it, with "Try again". Also when a pause met the Orbi just then: nothing else would come.
    pub(crate) fn say_unanswered(
        self: &Arc<Self>,
        msg: &Message,
        serving: Option<i64>,
        request: Option<i64>,
        harness: &str,
    ) {
        let Some(owed) = self
            .open_message(msg, serving, request)
            .filter(|owed| !self.has_newer_words(owed))
        else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::test_app;
    use serde_json::json;

    fn asked() -> (Arc<App>, String, Message) {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let order = app
            .db
            .add_message(&bot.id, "user", "Such mir das", None, false, Some("done"))
            .unwrap();
        (app, bot.id, order)
    }

    #[tokio::test]
    async fn only_an_answer_of_the_request_counts_as_one() {
        let (app, bot, order) = asked();
        let owed = || app.owed_answer(&order, None, Some(order.id)).is_some();
        assert!(owed());
        app.db
            .add_request_message(&bot, "Ich schau nach.", &[], order.id, "interim")
            .unwrap();
        assert!(owed(), "an announcement");
        assert_eq!(
            app.only_announced(&order).as_deref(),
            Some("Ich schau nach.")
        );
        app.add_card(
            &bot,
            json!({"kind": "line", "title": "Notiert", "text": "x"}),
        )
        .unwrap();
        assert!(owed(), "a status line");
        let routine = app
            .db
            .add_message(&bot, "routine", "Wetter", None, false, Some("done"))
            .unwrap();
        app.db
            .add_request_message(&bot, "Es regnet.", &[], routine.id, "final")
            .unwrap();
        assert!(owed(), "the report of a routine");
        app.db
            .add_request_message(&bot, "Hier ist es.", &[], order.id, "final")
            .unwrap();
        assert!(!owed());
    }

    /// The answer to the message before came just after the user had written again.
    #[tokio::test]
    async fn the_late_answer_to_an_earlier_message_is_none_to_the_next() {
        let (app, bot, before) = asked();
        let next = app
            .db
            .add_message(&bot, "user", "Und morgen?", None, false, Some("done"))
            .unwrap();
        let owed = || app.owed_answer(&next, None, Some(next.id)).is_some();
        app.db
            .add_request_message(&bot, "Hier ist es.", &[], before.id, "final")
            .unwrap();
        assert!(owed(), "its answer");
        app.add_card(
            &bot,
            json!({"kind": "error", "fix": "retry", "turn": before.id}),
        )
        .unwrap();
        assert!(owed(), "its error");
        app.db
            .add_request_message(&bot, "Morgen auch.", &[], next.id, "final")
            .unwrap();
        assert!(!owed());
    }

    /// Put back behind newer messages, an order runs after their answers. Those say nothing about it,
    /// unless the message they belong to had taken it over.
    #[tokio::test]
    async fn the_answer_to_a_newer_message_is_none_to_an_order_that_ran_later() {
        let (app, bot, order) = asked();
        let newer = app
            .db
            .add_message(&bot, "user", "Und das Wetter?", None, false, Some("done"))
            .unwrap();
        app.db
            .add_request_message(&bot, "Sonnig.", &[], newer.id, "final")
            .unwrap();
        let owed = || app.owed_answer(&order, None, Some(order.id)).is_some();
        assert!(owed());
        app.db.link_cut_order(newer.id, order.id);
        assert!(!owed(), "told of both");
    }

    /// An older order waits behind the message, put back for a group: that one still gets asked.
    #[tokio::test]
    async fn an_older_order_that_waits_does_not_hide_an_unanswered_message() {
        let (app, bot, older) = asked();
        app.hold_drain(&bot);
        let next = app
            .db
            .add_message(&bot, "user", "Und?", None, false, Some("done"))
            .unwrap();
        app.enqueue(older);
        assert!(app.owed_answer(&next, None, Some(next.id)).is_some());
    }

    /// Paused just when the turn ended without a word: nobody can be asked, so the chat says it.
    #[tokio::test]
    async fn a_pause_does_not_hide_an_unanswered_message() {
        let (app, bot, order) = asked();
        app.pause(&bot, true);
        assert!(app.owed_answer(&order, None, Some(order.id)).is_none());
        app.say_unanswered(&order, None, Some(order.id), "claude");
        let last = app.db.bot_messages_after(&bot, order.id).pop().unwrap();
        assert_eq!(last.card.unwrap()["fix"], "retry");
    }

    #[tokio::test]
    async fn a_message_that_came_too_late_to_cut_takes_the_open_order_over() {
        let (app, bot, order) = asked();
        app.hold_drain(&bot);
        let next = app
            .db
            .add_message(&bot, "user", "Und?", None, false, Some("queued"))
            .unwrap();
        app.enqueue(next.clone());
        assert!(app.owed_answer(&order, None, Some(order.id)).is_none());
        app.hand_open_order_on(&order, None, Some(order.id));
        assert_eq!(app.db.message(next.id).unwrap().request_id, Some(order.id));
    }
}
