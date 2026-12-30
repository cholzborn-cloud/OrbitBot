//! Group requests (D15, changed by D29 to D31 on 2026-12-08). A message to a group wakes the
//! members it always did, and they read each other. Every member's text is a bubble in time order:
//! the Orbis talk to each other in the open and name the next one with @Name. The first member that
//! speaks is the voice and sums the request up at the end. Each member's in-between texts count
//! against its own budget. Old `member` rows and routing lines stay as they are. A child module of
//! `runner`.

use super::App;
use super::chat_run::{BUDGET_SPENT, Gate, MORE_CARDS, held};
use crate::chat::budget::{self, Decision};
use crate::chat::narration;
use crate::db::{Attachment, GroupMessage, Message, Report};
use serde_json::{Value, json};
use std::sync::Arc;

impl App {
    /// The group and the root message of the user's request that the running turn of `bot_id`
    /// answers. `None` for everything that is not one: a direct chat, an introduction, a routine.
    pub(super) fn group_request_of(&self, bot_id: &str) -> Option<(String, i64)> {
        let turn = self.with_run(bot_id, |r| r.turn);
        self.request_of_group_turn(&self.db.message(turn)?)
    }

    /// The direct chat's `request_lacks_result` for a group: the turn only announced something
    /// (`botctl say` without `--final`, no file) and ends with `text`, which says more than that.
    /// Not while work it handed on still runs, and not when a held-back text goes out instead.
    pub(super) fn group_lacks_result(&self, turn: &Message, text: &str) -> bool {
        let Some((group, root)) = self.request_of_group_turn(turn) else {
            return false;
        };
        let since = turn.card.as_ref().and_then(|c| c["upto"].as_i64());
        let own: Vec<GroupMessage> = self
            .db
            .group_dialogue(&group, i64::MAX, 100)
            .into_iter()
            .filter(|m| {
                m.id > since.unwrap_or(root)
                    && m.request_id == Some(root)
                    && m.sender.as_deref() == Some(turn.bot_id.as_str())
            })
            .collect();
        let announced = |m: &GroupMessage| {
            m.msg_kind.as_deref() == Some("interim") && m.attachments.is_empty() && m.card.is_none()
        };
        let said: Vec<&str> = own.iter().map(|m| m.text.as_str()).collect();
        let asked = self.db.group_message(root).map(|m| m.text);
        !own.is_empty()
            && own.iter().all(announced)
            && !self.request_goes_on(&turn.bot_id, turn.id)
            && !self
                .db
                .held_says(root)
                .iter()
                .any(|h| h.bot_id == turn.bot_id && h.reason == "budget")
            && !said.iter().any(|one| narration::same_text(one, text))
            && !crate::group::says_nothing_new(text, &said, &asked.unwrap_or_default())
    }

    /// Same for a turn message.
    pub(super) fn request_of_group_turn(&self, turn: &Message) -> Option<(String, i64)> {
        if turn.role != "group" {
            return None;
        }
        let card = turn.card.as_ref()?;
        let group = card["groupId"].as_str()?;
        let root = self.db.group_message(card["groupMessageId"].as_i64()?)?;
        let user_request = root.routine.is_none() && root.sender.is_none() && root.kind.is_none();
        user_request.then(|| (group.to_string(), root.id))
    }

    /// A group message as a client gets it: a `handoff` row carries the line of its delegation.
    pub fn group_user_message(&self, m: &GroupMessage) -> Value {
        let mut value = json!(m);
        if let Some(d) = m.delegation_id.and_then(|id| self.db.delegation(id)) {
            value["handoff"] = json!(self.handoff_view(&d));
        }
        value
    }

    pub fn push_group_message(&self, m: &GroupMessage) {
        self.send(json!({ "type": "groupMessage", "message": self.group_user_message(m) }));
    }

    /// An Orbi text in a group: a bubble (D29). In a request of the user it is a line of that
    /// request, and the first Orbi to speak claims the voice, which sums up at the end.
    pub(super) fn post_group(
        &self,
        bot_id: &str,
        group: &str,
        text: &str,
        files: &[Attachment],
        msg_kind: Option<&str>,
        turn: Option<&Message>,
    ) -> Option<GroupMessage> {
        // Taken out of the group while it worked: what it still says no longer belongs here.
        self.db.group_member(group, bot_id)?;
        let text = &self.without_own_name(bot_id, text);
        let notice = files.is_empty() && crate::group::NOTICES.contains(&text.as_str());
        let request = turn
            .and_then(|t| self.request_of_group_turn(t))
            .or_else(|| self.group_request_of(bot_id))
            .filter(|_| !notice);
        let root = request.as_ref().map(|(_, root)| *root);
        let m = match request {
            None => self
                .db
                .add_group_message_with(group, Some(bot_id), text, None, files)
                .report("save a group message")?,
            Some((_, root)) => {
                self.db
                    .claim_group_voice(root, group, bot_id)
                    .report("claim the voice of a group request");
                self.db
                    .add_request_line(group, root, bot_id, text, files, msg_kind)
                    .report("save a group message")?
            }
        };
        if let Some(root) = root.filter(|_| msg_kind == Some("final")) {
            self.db.release_held_says_of(root, bot_id, m.id);
        }
        self.push_group_message(&m);
        self.push_group(group);
        Some(m)
    }

    /// The name stands above the bubble: a "[Romy]:" the Orbi copied from the history goes.
    fn without_own_name(&self, bot_id: &str, text: &str) -> String {
        let name = self.db.bot(bot_id).map(|b| b.name).unwrap_or_default();
        crate::group::without_own_name(text, &name).to_string()
    }

    /// Puts `botctl show` cards on the Orbi's bubble of this turn in a group; what no longer fits
    /// ([`crate::cards::MAX_CARDS`]) goes into further bubbles after it. Returns the bubbles and how
    /// many cards found no place (one could not be saved). `None`: it has posted no bubble yet.
    pub(crate) fn add_group_cards(
        &self,
        bot_id: &str,
        group: &str,
        turn: i64,
        list: Vec<Value>,
        replace: bool,
    ) -> Option<(Vec<i64>, usize)> {
        let mut m = self.db.group_bubble_since(group, bot_id, turn)?;
        let mut ids = vec![m.id];
        let mut rest = list.into_iter();
        while let Some(one) = rest.next() {
            if let Some(next) = crate::cards::add_to(m.card.as_ref(), one.clone(), replace) {
                m.card = Some(next);
                continue;
            }
            self.store_group_cards(&mut m);
            let kind = m.msg_kind.clone();
            let more = self.post_group(bot_id, group, MORE_CARDS, &[], kind.as_deref(), None);
            let Some(next) = more else {
                return Some((ids, rest.len() + 1));
            };
            m = next;
            ids.push(m.id);
            m.card = crate::cards::add_to(None, one, false);
        }
        self.store_group_cards(&mut m);
        Some((ids, 0))
    }

    fn store_group_cards(&self, m: &mut GroupMessage) {
        let Some(card) = m.card.as_ref().map(|card| self.vault.mask_json(card)) else {
            return;
        };
        self.db
            .set_group_card(m.id, &card)
            .report("store a shown card");
        m.card = Some(card);
        self.push_group_message(m);
    }

    pub(super) fn push_group(&self, group: &str) {
        if let Some(group) = self.db.group(group) {
            self.send(json!({ "type": "group", "group": self.group_view(&group) }));
        }
    }

    /// `botctl say` of a member in a request of the user: every member's text counts against its
    /// own budget in this request (a final is never held; D29). `None`: not
    /// a request, the old path posts.
    pub(super) fn gate_group_say(
        self: &Arc<Self>,
        bot_id: &str,
        text: &str,
        files: &[Attachment],
        is_final: bool,
    ) -> Option<Gate> {
        let (group, root) = self.group_request_of(bot_id)?;
        self.db.group_member(&group, bot_id)?;
        let text = self.without_own_name(bot_id, &self.vault.mask(text.trim()));
        let prior_final = self.db.group_final_of(root, bot_id);
        let user_after = prior_final.is_some_and(|id| self.db.group_user_wrote_after(&group, id));
        // What it collects, or says after the user answered its card, comes on top of its earlier
        // answer and never replaces it.
        let collecting = self
            .db
            .message(self.with_run(bot_id, |r| r.turn))
            .is_some_and(|t| {
                t.card
                    .is_some_and(|c| c["why"] == "collect" || c["why"] == "answer")
            });
        let earlier_turn = prior_final.is_some_and(|id| {
            if collecting {
                return true;
            }
            let old = self.db.group_message(id).map(|m| m.text);
            let old = old.as_deref();
            // Two results of one turn, one after the other: neither goes.
            is_final && old.is_some_and(|old| !crate::group::restates(&text, old))
                || self.keeps_earlier_final(bot_id, id, old, &text)
                || is_final
                    && !old.is_some_and(|old| old == text || narration::is_early_final(old, &text))
                    && self.cut_request_open(bot_id, root)
        });
        let decision = budget::decide(
            self.db.group_interim_count(root, bot_id),
            is_final,
            !files.is_empty(),
            prior_final,
            user_after,
            earlier_turn,
        );
        Some(match decision {
            Decision::Hold(_) => {
                self.db
                    .hold_say(bot_id, root, &text, "budget", files)
                    .report("hold a say");
                held("budget", BUDGET_SPENT)
            }
            Decision::Replace(id) if files.is_empty() => {
                self.mark_shown(bot_id);
                self.note_final(bot_id, id);
                let old = self.db.group_message(id).map(|m| m.text);
                let restated =
                    old.is_some_and(|old| old == text || narration::is_early_final(&old, &text));
                let replaced = self
                    .db
                    .replace_group_final(id, &text)
                    .report("replace a final answer");
                if replaced.is_some() {
                    self.db.release_held_says_of(root, bot_id, id);
                }
                match self.show_group_final(id, replaced) {
                    Gate::Replaced(id) if restated => Gate::Restated(id),
                    gate => gate,
                }
            }
            // The same words, now with a file: it joins the bubble (`files_to_same_words`).
            Decision::Replace(id)
                if self.db.last_group_message(&group) == Some(id)
                    && self
                        .db
                        .group_message(id)
                        .is_some_and(|old| !text.is_empty() && old.text == text) =>
            {
                let mut all = self
                    .db
                    .group_message(id)
                    .map(|m| m.attachments)
                    .unwrap_or_default();
                all.extend(self.not_yet_in(&all, files));
                self.db
                    .set_group_message_files(id, &all)
                    .report("add files to a group bubble");
                self.mark_shown(bot_id);
                self.note_final(bot_id, id);
                if let Some(m) = self.db.group_message(id) {
                    self.push_group_message(&m);
                }
                Gate::Restated(None)
            }
            Decision::Post | Decision::PostNew | Decision::Replace(_) => {
                let kind = if is_final { "final" } else { "interim" };
                self.post_group(bot_id, &group, &text, files, Some(kind), None);
                self.mark_shown(bot_id);
                if is_final && let Some(id) = self.db.group_final_of(root, bot_id) {
                    self.note_final(bot_id, id);
                }
                Gate::Posted(None)
            }
        })
    }

    /// The direct chat's `answered_several` for a group: a message of the user cut this member's
    /// turn for an earlier request off, and that request got no final answer from it. Then the
    /// first final of `request` may answer the earlier one and the next final the new one.
    fn cut_request_open(&self, bot_id: &str, request: i64) -> bool {
        let mut next = self.db.message(self.with_run(bot_id, |r| r.turn));
        // As far back as `cut_orders` goes.
        for _ in 0..20 {
            let Some(turn) = next else {
                break;
            };
            next = turn
                .request_id
                .and_then(|id| self.db.message(id))
                .filter(|cut| cut.bot_id == bot_id && cut.id < turn.id);
            let open = next
                .as_ref()
                .and_then(|cut| self.request_of_group_turn(cut))
                .is_some_and(|(_, cut)| {
                    cut != request && self.db.group_final_of(cut, bot_id).is_none()
                });
            if open {
                return true;
            }
        }
        false
    }

    /// Shows what `replace_group_final` gave back for the final bubble `id`. The user wrote after
    /// the final (also between the gate's check and the UPDATE): the text came back as a new
    /// bubble, which is posted (and counts as unread), not replaced.
    fn show_group_final(&self, id: i64, replaced: Option<GroupMessage>) -> Gate {
        match replaced {
            Some(m) if m.id != id => {
                self.push_group_message(&m);
                self.push_group(&m.group_id);
                Gate::Posted(None)
            }
            Some(m) => {
                self.push_group_message(&m);
                Gate::Replaced(None)
            }
            None => Gate::Open,
        }
    }

    /// The turn of a group request ended: if this Orbi held texts back and posted no final answer,
    /// its last held text is its final answer (like the direct chat's `release_held`).
    pub(super) fn release_group_held(
        self: &Arc<Self>,
        bot_id: &str,
        turn: &Message,
        well: bool,
        before: i64,
    ) {
        let Some((group, root)) = self.request_of_group_turn(turn) else {
            return;
        };
        let held: Vec<_> = self
            .db
            .held_says(root)
            .into_iter()
            .filter(|h| h.bot_id == bot_id)
            .collect();
        if held.is_empty() {
            return;
        }
        // A stopped or failed turn closes its held texts without a bubble. Left open, the next
        // start would take the group request for a direct one and post them in the direct chat.
        if !well {
            self.db.release_held_says_of(root, bot_id, 0);
            return;
        }
        let old = self.db.group_final_of(root, bot_id);
        if let Some(done) = old.filter(|id| *id > before) {
            self.db.release_held_says_of(root, bot_id, done);
            return;
        }
        let earlier = old.and_then(|id| self.db.group_message(id));
        let new = |text: &str| {
            earlier.as_ref().is_none_or(|m| {
                !(narration::same_text(&m.text, text) || narration::is_early_final(text, &m.text))
            })
        };
        let Some(last) = held
            .iter()
            .rfind(|h| h.reason == "budget")
            .filter(|h| new(&h.text))
        else {
            self.db.release_held_says_of(root, bot_id, 0);
            return;
        };
        if let Some(m) = self.post_group(bot_id, &group, &last.text, &[], Some("final"), Some(turn))
        {
            self.db.release_held_says_of(root, bot_id, m.id);
        }
    }

    /// Who sums a request up: its voice, else the lead of the round.
    pub(super) fn voice_of(&self, root: i64) -> Option<String> {
        self.db.group_voice(root)
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat_run::Gate;
    use super::super::test_app;
    use super::super::tests::idle_run;
    use super::App;
    use std::sync::Arc;

    /// A group with two Orbis whose turns do not start, the user's request, and the first Orbi's
    /// run on its turn of that request. Gives the app, the group, the first Orbi and the request.
    fn request_scene() -> (Arc<App>, String, String, i64) {
        let app = test_app();
        let one = app.db.create_bot("Eins", None, "claude", None, None, true);
        let two = app.db.create_bot("Zwei", None, "claude", None, None, false);
        for bot in [&one, &two] {
            app.state().entry(bot.id.clone()).or_default().draining = true;
        }
        let members = [one.id.clone(), two.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let root = app.post_to_group(&group, None, "Los", None, &[]).unwrap();
        let turn = app
            .db
            .group_turns(root.id)
            .into_iter()
            .find(|t| t.bot_id == one.id)
            .unwrap();
        let mut run = idle_run();
        run.turn = turn.id;
        app.state().entry(one.id.clone()).or_default().run = Some(run);
        (app, group, one.id, root.id)
    }

    /// The ids of the `groupMessage` events sent since `rx` was made, and whether the group itself
    /// was sent again (its unread count).
    fn sent(rx: &mut tokio::sync::broadcast::Receiver<(u64, String)>) -> (Vec<i64>, bool) {
        let (mut ids, mut group) = (Vec::new(), false);
        while let Ok((_, text)) = rx.try_recv() {
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            match v["type"].as_str() {
                Some("groupMessage") => ids.push(v["message"]["id"].as_i64().unwrap()),
                Some("group") => group = true,
                _ => {}
            }
        }
        (ids, group)
    }

    /// The user's second message cuts the member's turn for the first one off, and the next turn
    /// answers both with a final each: the second must not take the first one's place.
    #[tokio::test]
    async fn a_second_final_keeps_the_first_when_a_cut_request_was_still_open() {
        for answered_before_the_cut in [false, true] {
            let (app, group, one, first) = request_scene();
            let cut = app.db.group_turns(first);
            let cut = cut.into_iter().find(|t| t.bot_id == one).unwrap();
            if answered_before_the_cut {
                app.gate_group_say(&one, "391.", &[], true);
            }
            let g = app.db.group(&group).unwrap();
            let second = app
                .post_to_group(&g.id, None, "Und ein Quiz", None, &[])
                .unwrap()
                .id;
            assert!(!app.after_cut(&one, &cut, false));
            let turn = app.db.group_turns(second);
            let turn = turn.into_iter().find(|t| t.bot_id == one).unwrap();
            app.state()
                .get_mut(&one)
                .unwrap()
                .run
                .as_mut()
                .unwrap()
                .turn = turn.id;
            let texts = || {
                let shown = app.db.group_dialogue(&group, i64::MAX, 30).into_iter();
                let mine = shown.filter(|m| m.sender.as_deref() == Some(one.as_str()));
                mine.map(|m| m.text).collect::<Vec<_>>()
            };
            app.gate_group_say(&one, "Merksatz.", &[], true);
            let gate = app.gate_group_say(&one, "Das Quiz.", &[], true);
            if answered_before_the_cut {
                assert!(matches!(gate, Some(Gate::Posted(_))));
                assert_eq!(texts(), ["391.", "Merksatz.", "Das Quiz."]);
                // The same once more with a change is a correction.
                assert!(matches!(
                    app.gate_group_say(&one, "Das Quiz, verbessert.", &[], true),
                    Some(Gate::Replaced(_))
                ));
                assert_eq!(texts(), ["391.", "Merksatz.", "Das Quiz, verbessert."]);
            } else {
                assert!(matches!(gate, Some(Gate::Posted(_))));
                assert_eq!(texts(), ["Merksatz.", "Das Quiz."]);
                // Said again in other words of the same text: nothing the user read is gone.
                assert!(matches!(
                    app.gate_group_say(&one, "Das Quiz.", &[], true),
                    Some(Gate::Restated(_))
                ));
            }
        }
    }

    /// The same for three and four messages, each cutting the turn before it off.
    #[tokio::test]
    async fn every_final_of_a_group_member_stays_for_three_and_four_messages() {
        for n in [3, 4] {
            let (app, group, one, first) = request_scene();
            let mut root = first;
            for text in &["Peru?", "Ein Quiz?", "Wetter?"][..n - 1] {
                let cut = app.db.group_turns(root);
                let cut = cut.into_iter().find(|t| t.bot_id == one).unwrap();
                root = app.post_to_group(&group, None, text, None, &[]).unwrap().id;
                assert!(!app.after_cut(&one, &cut, false));
                let turn = app.db.group_turns(root);
                let turn = turn.into_iter().find(|t| t.bot_id == one).unwrap();
                app.state()
                    .get_mut(&one)
                    .unwrap()
                    .run
                    .as_mut()
                    .unwrap()
                    .turn = turn.id;
            }
            let says = &["391.", "Lima.", "Das Quiz.", "Sonne."][..n];
            for text in says {
                app.gate_group_say(&one, text, &[], true);
            }
            let shown = app.db.group_dialogue(&group, i64::MAX, 30).into_iter();
            let mine = shown.filter(|m| m.sender.as_deref() == Some(one.as_str()));
            assert_eq!(mine.map(|m| m.text).collect::<Vec<_>>(), says);
        }
    }

    /// A second final after the user answered the first is a new bubble: `gate_group_say` says
    /// `Posted` and sends it, the answered final keeps its text.
    #[tokio::test]
    async fn the_same_words_with_another_file_are_one_bubble_in_a_group() {
        let (app, group, one, root) = request_scene();
        let file = |name: &str| -> crate::db::Attachment {
            serde_json::from_value(serde_json::json!({"id": name, "botId": one, "name": name, "mediaType": "image/png", "size": 1, "createdAt": 0})).unwrap()
        };
        app.gate_group_say(&one, "So sieht das aus.", &[file("seite.html")], true);
        let first = app.db.group_final_of(root, &one).unwrap();
        assert!(matches!(
            app.gate_group_say(&one, "So sieht das aus.", &[file("bild.png")], true),
            Some(Gate::Restated(_))
        ));
        assert_eq!(app.db.last_group_message(&group), Some(first));
        assert_eq!(app.db.group_message(first).unwrap().attachments.len(), 2);
    }

    #[tokio::test]
    async fn a_final_after_the_users_answer_is_posted_as_a_new_bubble() {
        let (app, group, one, root) = request_scene();
        assert!(matches!(
            app.gate_group_say(&one, "Erste Antwort", &[], true),
            Some(Gate::Posted(_))
        ));
        let first = app.db.group_final_of(root, &one).unwrap();
        // Nobody answered: the next final replaces the bubble in place.
        assert!(matches!(
            app.gate_group_say(&one, "Bessere Antwort", &[], true),
            Some(Gate::Replaced(_))
        ));
        assert_eq!(app.db.group_final_of(root, &one), Some(first));
        app.db
            .add_group_message(&group, None, "Danke, und noch was", None)
            .unwrap();
        let (mut rx, _, _) = app.subscribe_events(None);
        assert!(matches!(
            app.gate_group_say(&one, "Neue Antwort", &[], true),
            Some(Gate::Posted(_))
        ));
        let new = app.db.group_final_of(root, &one).unwrap();
        assert_ne!(new, first);
        assert_eq!(app.db.group_message(first).unwrap().text, "Bessere Antwort");
        assert_eq!(app.db.group_message(new).unwrap().text, "Neue Antwort");
        let (ids, group_sent) = sent(&mut rx);
        assert_eq!(ids, vec![new], "the new bubble is sent once");
        assert!(group_sent, "the group (its unread count) is sent too");
    }

    /// The race inside the gate: its check saw no answer of the user, then the user wrote, so
    /// `replace_group_final` gave back a new bubble. That bubble is `Posted` and sent, not taken for
    /// the replaced old one.
    #[tokio::test]
    async fn a_final_that_comes_back_as_a_new_bubble_is_posted_and_sent() {
        let (app, group, one, root) = request_scene();
        let answer = app
            .db
            .add_request_line(&group, root, &one, "Erste Antwort", &[], Some("final"))
            .unwrap();
        app.db
            .add_group_message(&group, None, "Danke", None)
            .unwrap();
        let replaced = app.db.replace_group_final(answer.id, "Neue Antwort").ok();
        let new = replaced.as_ref().map(|m| m.id).unwrap();
        assert_ne!(new, answer.id);
        let (mut rx, _, _) = app.subscribe_events(None);
        assert!(matches!(
            app.show_group_final(answer.id, replaced),
            Gate::Posted(None)
        ));
        let (ids, group_sent) = sent(&mut rx);
        assert_eq!(ids, vec![new]);
        assert!(group_sent);
        // Replaced in place: the same bubble is sent again, the group is not.
        let other = app
            .db
            .add_request_line(&group, root, &one, "Noch eine", &[], Some("final"))
            .unwrap();
        let same = app.db.replace_group_final(other.id, "Anders").ok();
        assert!(matches!(
            app.show_group_final(other.id, same),
            Gate::Replaced(None)
        ));
        assert_eq!(sent(&mut rx), (vec![other.id], false));
        // Nothing came back: the caller posts as before.
        assert!(matches!(app.show_group_final(other.id, None), Gate::Open));
    }

    /// A group turn that was stopped or failed keeps no held text: a restart would otherwise post
    /// it as a final answer of a "request" into the Orbi's direct chat.
    #[tokio::test]
    async fn a_stopped_group_turn_leaves_no_held_text_for_the_direct_chat() {
        let app = test_app();
        let one = app.db.create_bot("Eins", None, "claude", None, None, true);
        let two = app.db.create_bot("Zwei", None, "claude", None, None, false);
        for bot in [&one, &two] {
            app.state().entry(bot.id.clone()).or_default().draining = true;
        }
        let members = [one.id.clone(), two.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let root = app.post_to_group(&group, None, "Los", None, &[]).unwrap();
        let turn = app
            .db
            .group_turns(root.id)
            .into_iter()
            .find(|t| t.bot_id == one.id)
            .unwrap();
        app.db
            .hold_say(&one.id, root.id, "Noch ein Zwischenstand", "budget", &[])
            .unwrap();
        app.release_group_held(&one.id, &turn, false, 0);
        assert!(
            app.db.held_says(root.id).is_empty(),
            "closed without a bubble"
        );
        // The next start posts what nothing continues: here nothing is left.
        app.release_all_held();
        assert!(app.db.last_message(&one.id, "bot").is_none());
        assert_eq!(app.db.group_messages(&group, i64::MAX, 10).len(), 1);
    }

    /// A later round's result that was held still reaches the group, a second copy does not.
    #[test]
    fn a_held_result_after_an_earlier_one_reaches_the_group() {
        let (app, group, one, root) = request_scene();
        let turn = app
            .db
            .group_turns(root)
            .into_iter()
            .find(|t| t.bot_id == one)
            .unwrap();
        let said = |app: &App| {
            app.db
                .group_dialogue(&group, i64::MAX, 30)
                .into_iter()
                .filter(|m| m.sender.as_deref() == Some(one.as_str()))
                .count()
        };
        app.post_group(
            &one,
            &group,
            "Die Hotels sind da.",
            &[],
            Some("final"),
            Some(&turn),
        );
        for (text, count) in [("Die Hotels sind da.", 1), ("Der Flug kostet 300 Euro.", 2)] {
            let before = app.db.last_id();
            app.db.hold_say(&one, root, text, "budget", &[]).unwrap();
            app.release_group_held(&one, &turn, true, before);
            assert_eq!(said(&app), count, "{text}");
            assert!(app.db.held_says(root).is_empty());
        }
    }

    fn grids(n: usize) -> Vec<serde_json::Value> {
        (0..n)
            .map(|i| {
                serde_json::json!({ "kind": "block", "v": 1, "type": "grid", "columns": ["a"], "rows": [[i.to_string()]] })
            })
            .collect()
    }

    /// The first cell of every card in the group, message by message.
    fn cells(app: &App, group: &str) -> Vec<Vec<String>> {
        app.db
            .group_messages(group, i64::MAX, 50)
            .iter()
            .map(|m| crate::cards::blocks_of(m.card.as_ref()))
            .filter(|cards| !cards.is_empty())
            .map(|cards| {
                cards
                    .iter()
                    .map(|c| c["rows"][0][0].as_str().unwrap().to_string())
                    .collect()
            })
            .collect()
    }

    /// More cards than one message carries go on in further messages, in order, none is dropped.
    #[tokio::test]
    async fn cards_past_the_limit_of_a_group_message_go_into_further_ones() {
        let (app, group, one, _) = request_scene();
        app.gate_group_say(&one, "Hier sind sie.", &[], true);
        let turn = app.with_run(&one, |r| r.turn);
        let _ = app.add_group_cards(&one, &group, turn, grids(15), false);
        let _ = app.add_group_cards(&one, &group, turn, grids(30), false);
        let shown = cells(&app, &group);
        let sizes: Vec<usize> = shown.iter().map(Vec::len).collect();
        assert_eq!(sizes, [20, 20, 5]);
        let expected: Vec<String> = (0..15).chain(0..30).map(|i| i.to_string()).collect();
        assert_eq!(shown.concat(), expected);
    }
}
