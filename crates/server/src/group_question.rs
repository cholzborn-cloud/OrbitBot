//! Question cards in a group chat (ADR 20, 2026-12-30). A card is a row of the group like any text of
//! the Orbi that asks: `text` holds the question, so the history, the previews and the search read it.
//! A tap answers inside the card and wakes only the asker, in the same discussion. The answer joins the
//! row's text: the others read it with the history. A child module of `runner`.

use super::group_run::flag;
use super::{App, BotState, lock};
use crate::chat::narration;
use crate::db::{GroupMessage, Message, Report};
use crate::error::ApiError;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

type Res<T> = Result<T, ApiError>;

/// Whether this row is a question card.
pub(super) fn is_question(m: &GroupMessage) -> bool {
    m.card.as_ref().is_some_and(|c| c["kind"] == "question")
}

/// Nobody tapped the card and no message of the user closed it.
fn waits(card: &Value) -> bool {
    !super::question_done(card) && card["closedBy"].is_null()
}

/// The question a refused Orbi hears of, with the way out for one that means something else.
fn held(why: &str) -> ApiError {
    ApiError::coded(StatusCode::CONFLICT, "job_check", why)
}

impl App {
    /// The question cards of a group that still wait for the user, oldest first. One of an Orbi that
    /// left the group waits for nobody.
    pub(super) fn open_questions(&self, group: &str) -> Vec<GroupMessage> {
        let mut rows = self.db.group_questions(group);
        rows.retain(|m| {
            m.card.as_ref().is_some_and(waits)
                && m.sender
                    .as_deref()
                    .is_some_and(|id| self.db.group_member(group, id).is_some())
        });
        rows
    }

    /// The discussion `root` waits for the user: one of its question cards is open.
    pub(super) fn waits_for_answer(&self, group: &str, root: i64) -> bool {
        let of_root = |m: &GroupMessage| m.card.as_ref().is_some_and(|c| c["root"] == root);
        self.open_questions(group).iter().any(of_root)
    }

    /// `botctl question` in a group turn. A question that already stands there is not shown twice.
    /// Whether other words mean the same no word list tells (`answered_already`), so a member hears
    /// once what another one asks or answered, and decides. Looking and posting is one step per group.
    pub(crate) async fn ask_in_group(
        self: &Arc<Self>,
        bot_id: &str,
        group: &str,
        mut cards: Vec<Value>,
    ) -> Res<Vec<i64>> {
        let turn = self.with_run(bot_id, |r| r.turn);
        let msg = self
            .db
            .message(turn)
            .ok_or_else(|| held("Nicht gezeigt: Dieser Turn ist schon zu Ende."))?;
        let goes_on = || {
            let state = self.state();
            let run = state.get(bot_id).and_then(|s| s.run.as_ref());
            run.is_some_and(|run| run.turn == turn && run.abort.borrow().is_none())
        };
        self.wait_for_the_first(&msg, goes_on).await;
        let one_at_a_time = lock(&self.group_answers)
            .entry(group.to_owned())
            .or_default()
            .clone();
        let _alone = one_at_a_time.lock_owned().await;
        if !goes_on() || self.db.group_member(group, bot_id).is_none() {
            return Err(held("Nicht gezeigt: Dieser Turn ist schon zu Ende."));
        }
        let open = self.open_questions(group);
        cards.retain(|card| {
            let question = card["question"].as_str().unwrap_or_default();
            !open.iter().any(|m| {
                let asked = m.card.as_ref().and_then(|c| c["question"].as_str());
                asked.is_some_and(|asked| narration::same_text(asked, question))
            })
        });
        if cards.is_empty() {
            return Err(held(
                "Nicht gezeigt: Genau diese Frage steht schon als Karte im Gruppenchat, eine reicht. Beende den Turn jetzt nur mit dem Wort STILL. Die Antwort steht danach im Verlauf.",
            ));
        }
        let of_others = open.iter().rfind(|m| m.sender.as_deref() != Some(bot_id));
        let check = match of_others {
            Some(m) => Some(format!(
                "Noch nicht gezeigt: {} fragt den Nutzer hier gerade schon: „{}“. Klärt das auch deine Frage, nur in anderen Worten, beende den Turn jetzt nur mit dem Wort STILL. Die Antwort steht danach im Verlauf. Geht es bei dir um eine andere Entscheidung, stell deine Frage noch einmal: Dann erscheint sie sofort.",
                self.name_of(m),
                crate::adapters::short(&m.text)
            )),
            None => self.answered_already(&msg).map(|check| {
                format!(
                    "{check} Dasselbe gilt für deine Fragekarte: Stell sie nur dann noch einmal."
                )
            }),
        };
        if let Some(check) = check
            && !self.with_run(bot_id, |r| std::mem::replace(&mut r.question_checked, true))
        {
            return Err(held(&check));
        }
        let request = self.request_of_group_turn(&msg).map(|(_, root)| root);
        let root = msg.card.as_ref().and_then(|c| c["groupMessageId"].as_i64());
        // A turn that brings a late answer back has no message of the group: the newest one is it.
        let root = root.or_else(|| {
            let said = self.db.group_dialogue(group, i64::MAX, 100);
            said.iter().rfind(|m| m.sender.is_none()).map(|m| m.id)
        });
        let mut ids = Vec::new();
        for card in cards {
            let mut card = self.vault.mask_json(&card);
            card["root"] = json!(root);
            let text = card["question"].as_str().unwrap_or_default().to_owned();
            let m = self
                .db
                .add_group_question(group, request, bot_id, &text, &card)?;
            self.push_group_message(&m);
            ids.push(m.id);
        }
        // The question closes the turn, as in the direct chat: no closing text under the card.
        self.with_run(bot_id, |r| (r.shown, r.card) = (true, true));
        self.push_group(group);
        Ok(ids)
    }

    fn name_of(&self, m: &GroupMessage) -> String {
        let bot = m.sender.as_deref().and_then(|id| self.db.bot(id));
        bot.map_or_else(|| "Ein anderer Orbi".into(), |b| b.name)
    }

    /// The user answered question cards of one Orbi by tapping: the cards keep the answer, and the
    /// asker goes on in the discussion it asked in. The answer is no part of the turn's own words, so it
    /// never waives an approval (ADR 18). `key`: a retry of the same send finds its turn.
    pub(crate) fn answer_in_group(
        self: &Arc<Self>,
        group: &str,
        list: &[Value],
        key: Option<&str>,
    ) -> Res<GroupMessage> {
        let _answering = lock(&self.card_ops);
        // A stop of the group and the next round come before or after the answer, never between.
        let _round = self.lock_group_rounds();
        let find = |id: i64| {
            let m = self.db.group_message(id);
            m.filter(|m| m.group_id == group && is_question(m))
        };
        let first = list
            .first()
            .and_then(|a| a["messageId"].as_i64())
            .and_then(find)
            .ok_or_else(|| crate::bad("Question card not found"))?;
        let turn = first.card.as_ref().and_then(|c| c["answeredBy"].as_i64());
        if let Some(turn) = turn.and_then(|id| self.db.message(id))
            && key.is_some()
            && turn.card.as_ref().and_then(|c| c["key"].as_str()) == key
        {
            self.queue_if_lost(&turn);
            return Ok(first);
        }
        let asker = first.sender.clone().unwrap_or_default();
        if self.db.group_member(group, &asker).is_none() {
            return Err(ApiError::conflict(
                "asker_left",
                "The Orbi that asked is no longer in this group",
            ));
        }
        let answers = crate::answer_cards(list, |id| {
            find(id)
                .filter(|m| m.sender.as_deref() == Some(asker.as_str()))
                .and_then(|m| m.card)
        })?;
        let told: Vec<String> = answers.iter().map(crate::AnsweredCard::line).collect();
        let told = self.vault.mask(&told.join("\n"));
        let root = first.card.as_ref().and_then(|c| c["root"].as_i64());
        let root = root.unwrap_or(first.id);
        let turns = self.db.group_turns(root);
        let number = |t: &Message, key: &str| t.card.as_ref().and_then(|c| c[key].as_i64());
        let own = turns.iter().filter(|t| t.bot_id == asker);
        let has = |key: &str| {
            let mut cards = turns.iter().filter_map(|t| t.card.as_ref());
            cards.any(|c| c[key] == true)
        };
        let newest = self.db.last_group_message(group).unwrap_or(first.id);
        let card = json!({
            "groupId": group, "groupMessageId": root, "why": "answer",
            "all": has("all"), "together": has("together"),
            "round": turns.iter().filter_map(|t| number(t, "round")).max().unwrap_or(1) + 1,
            "after": own.filter_map(|t| number(t, "upto")).max().unwrap_or(root),
            "upto": newest, "answers": told, "key": key,
        });
        let rows: Vec<(i64, String, Value)> = answers
            .into_iter()
            .map(|a| {
                (
                    a.id,
                    self.vault.mask(&a.line()),
                    self.vault.mask_json(&a.card),
                )
            })
            .collect();
        let words = self.db.group_message(root);
        let words = words.map_or_else(String::new, |m| {
            super::group_run::words_for(&m, &turns, &asker)
        });
        let turn = self
            .db
            .answer_group_questions(&rows, &asker, &words, &card)?;
        for (id, ..) in &rows {
            if let Some(m) = self.db.group_message(*id) {
                self.push_group_message(&m);
            }
        }
        self.end_stale_batches(&asker);
        self.enqueue(turn.clone());
        self.push_group_of(&turn);
        Ok(crate::db::found(self.db.group_message(first.id))?)
    }

    /// Who a message to nobody in particular goes to while question cards wait: the Orbis whose cards
    /// came after the user last wrote. Typing is an answer like a tap, so it wakes the askers only.
    /// With it: whether they all ask about one job (`one_job`).
    pub(super) fn typed_answer_goes_to(&self, group: &str, text: &str) -> (Vec<String>, bool) {
        if crate::group::asks_everyone(text) || crate::group::wants_views(text) {
            return (Vec::new(), false);
        }
        let said = self.db.group_dialogue(group, i64::MAX, 100);
        let last = said.iter().rfind(|m| super::group_run::is_users(m));
        let last = last.map_or(0, |m| m.id);
        let mut cards = self.open_questions(group);
        cards.retain(|m| {
            let held = |id: &String| self.state().get(id).is_some_and(BotState::held);
            m.id > last && !m.sender.as_ref().is_some_and(held) && !self.of_stopped_work(m)
        });
        let mut askers: Vec<String> = Vec::new();
        for id in cards.iter().filter_map(|m| m.sender.as_ref()) {
            if !askers.contains(id) {
                askers.push(id.clone());
            }
        }
        (askers, self.one_job(&cards))
    }

    /// These cards all ask about the same message to all, which one member may answer for the others.
    fn one_job(&self, cards: &[GroupMessage]) -> bool {
        let root = |m: &GroupMessage| m.card.as_ref()?["root"].as_i64();
        let Some(job) = cards.first().and_then(root) else {
            return false;
        };
        let text = self.db.group_message(job).map(|m| m.text);
        cards.iter().all(|m| root(m) == Some(job))
            && self.db.group_turns(job).iter().any(|t| flag(t, "all"))
            && text.is_some_and(|text| {
                !crate::group::asks_everyone(&text) && !crate::group::wants_views(&text)
            })
    }

    /// The user stopped the work this card asks about: what they write next is no answer to it. An
    /// answer tapped after the stop took the work up again, so a card of that turn counts.
    fn of_stopped_work(&self, m: &GroupMessage) -> bool {
        let root = m.card.as_ref().and_then(|c| c["root"].as_i64());
        let turns = root.map(|root| self.db.group_turns(root));
        let turns = turns.unwrap_or_default();
        let asked_in = turns
            .iter()
            .rfind(|t| Some(t.bot_id.as_str()) == m.sender.as_deref() && t.id < m.id);
        let taken_up =
            asked_in.is_some_and(|t| crate::group::brings_answer(t) && !flag(t, "stopped"));
        !taken_up && turns.iter().any(|t| flag(t, "stopped"))
    }

    /// The user's message `by` woke `team`: the open cards of these Orbis close, as in the direct chat.
    /// A card of an Orbi the message is not for stays.
    pub(super) fn close_questions(&self, group: &str, team: &[String], by: i64) {
        for mut m in self.open_questions(group) {
            if !m.sender.as_ref().is_some_and(|id| team.contains(id)) {
                continue;
            }
            let Some(card) = m.card.as_mut() else {
                continue;
            };
            card["closedBy"] = json!(by);
            self.db
                .set_group_card(m.id, card)
                .report("close a question card of a group");
            self.push_group_message(&m);
        }
    }

    /// The end of a turn prompt: what the user tapped, or that the new message closed the member's card.
    pub(super) fn answer_line(&self, turn: &Message, group: &str, root: i64) -> Option<String> {
        let card = turn.card.as_ref()?;
        if let Some(told) = card["answers"].as_str() {
            return Some(format!("\n\nAntwort auf deine Fragekarte:\n{told}"));
        }
        if card["round"] != 1 {
            return None;
        }
        let closed: Vec<String> = self
            .db
            .group_questions(group)
            .iter()
            .filter(|m| m.sender.as_deref() == Some(turn.bot_id.as_str()))
            .filter(|m| m.card.as_ref().is_some_and(|c| c["closedBy"] == root))
            .filter(|m| !self.of_stopped_work(m))
            .map(|m| format!("„{}“{}", m.text, crate::group::choices(m)))
            .collect();
        (!closed.is_empty()).then(|| {
            format!(
                "\n\nDeine Fragekarte {} ging mit der neuesten Nachricht zu: Lies sie als Antwort darauf und mach damit deinen Auftrag fertig. Nur wenn sie erkennbar von etwas anderem handelt, geh auf das ein; gehört es klar zum Job eines anderen, gib es mit @Name weiter. Stell dieselbe Frage nicht noch einmal.",
                closed.join(", ")
            )
        })
    }
}

#[cfg(test)]
#[path = "group_question_tests.rs"]
mod tests;
