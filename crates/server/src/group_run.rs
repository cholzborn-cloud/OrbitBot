//! Group conversations as they run: who gets a turn, the rounds, the turn prompt and the stop
//! (the rules are in `group.rs`). A child module of `runner`, so it shares its private state.

use super::group_question::is_question;
use super::{App, BotState, RunEnd, lock};
use crate::db::{Bot, GroupMessage, Message, Report};
use crate::mission::{MissionStatus, gate, text};
use crate::prompt;
use crate::routine::report;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// More open messages than this are not repeated.
const MAX_OPEN: usize = 20;

/// A discussion ends for good with a stop and at its limits.
fn is_over(turns: &[Message]) -> bool {
    let card = |t: &Message, key: &str| t.card.as_ref().map(|c| c[key].clone());
    let round = turns.iter().filter_map(|t| card(t, "round")?.as_i64());
    round.max().unwrap_or(1) >= crate::group::MAX_CHAIN
        || turns.len() >= crate::group::MAX_TURNS
        || turns
            .iter()
            .any(|t| card(t, "stopped") == Some(json!(true)))
}

/// A message the user wrote into a group.
pub(super) fn is_users(m: &GroupMessage) -> bool {
    m.sender.is_none() && m.routine.is_none() && m.kind.is_none()
}

pub(super) fn flag(t: &Message, key: &str) -> bool {
    t.card.as_ref().is_some_and(|c| c[key] == true)
}

/// The list of message ids `key` of a turn names `id`.
fn lists(t: &Message, key: &str, id: i64) -> bool {
    let list = t.card.as_ref().and_then(|c| c[key].as_array());
    list.is_some_and(|a| a.contains(&json!(id)))
}

fn first_round(t: &Message) -> bool {
    t.card.as_ref().is_some_and(|c| c["round"] == 1)
}

/// Every member asked has to answer: the user asked several by name, or everyone ("jeder").
fn each_answers(turns: &[Message], m: &GroupMessage) -> bool {
    let several = turns.iter().filter(|t| first_round(t)).count() > 1;
    several && (!turns.iter().any(|t| flag(t, "all")) || crate::group::asks_everyone(&m.text))
}

/// The text of a later turn of `bot`: what the user asked this Orbi. One that only another Orbi
/// named has no request of the user, so no words of theirs can waive its cards.
pub(super) fn words_for(asked: &GroupMessage, turns: &[Message], bot: &str) -> String {
    let was_asked =
        asked.routine.is_none() && turns.iter().any(|t| t.bot_id == bot && first_round(t));
    if was_asked {
        asked.text.clone()
    } else {
        String::new()
    }
}

impl App {
    // Group chats

    pub fn lock_group_rounds(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.group_rounds)
    }

    /// What started a turn. A group turn counts as the user's only if the message its discussion
    /// answers is theirs; otherwise it is background work like any routine turn (ADR 21).
    pub(super) fn turn_origin(&self, msg: &Message) -> String {
        let root = msg
            .card
            .as_ref()
            .and_then(|c| c["groupMessageId"].as_i64())
            .and_then(|id| self.db.group_message(id));
        if msg.role == "group" && root.is_none_or(|m| m.routine.is_some()) {
            return "routine".into();
        }
        msg.role.clone()
    }

    /// A message of the user to a group. It is saved with its request and its first round in one
    /// write, then the turns are queued: a restart in between finds them in the pending queue,
    /// and a retry with the same `clientId` finds the message. Mentions and a reply decide who
    /// answers (`group::route`). The caller holds `lock_group_rounds`, so a stop of the group
    /// never meets half the turns.
    pub fn post_to_group(
        self: &Arc<Self>,
        group: &str,
        key: Option<&str>,
        text: &str,
        reply_to: Option<i64>,
        files: &[crate::db::Attachment],
    ) -> crate::db::DbResult<crate::db::GroupMessage> {
        let g = crate::db::found(self.db.group(group))?;
        let members: Vec<Bot> = g.members.iter().filter_map(|id| self.db.bot(id)).collect();
        let replied = reply_to
            .and_then(|id| self.db.group_message(id))
            .and_then(|r| r.sender);
        let named = crate::group::route(text, &members, replied.as_deref());
        // While a question card waits, a message to nobody in particular is its answer.
        let (askers, one_job) = match &named {
            None => self.typed_answer_goes_to(group, text),
            Some(_) => (Vec::new(), false),
        };
        // Askers with a part each go on with their own: there one answer is not enough for all.
        let all = named.is_none() && (askers.is_empty() || askers.len() > 1 && one_job);
        let mut team = named.unwrap_or(if askers.is_empty() { g.members } else { askers });
        let names: Vec<&str> = members.iter().map(|b| b.name.as_str()).collect();
        let by_name = !crate::group::called(text, &names).is_empty();
        if by_name {
            // Who stands first in the message starts and leads.
            let lower = text.to_lowercase();
            team.sort_by_key(|id| {
                let bot = members.iter().find(|b| b.id == *id);
                bot.and_then(|b| lower.find(&b.name.to_lowercase()))
            });
        }
        let round = crate::db::FirstRound {
            team: &team,
            all,
            together: team.len() > 1 && by_name,
            why: None,
        };
        let id = self
            .db
            .submit_group_message(group, key, text, reply_to, files, &round)?;
        let m = crate::db::found(self.db.group_message(id))?;
        self.send(json!({ "type": "groupMessage", "message": m }));
        self.close_questions(group, &team, id);
        self.start_first_round(id);
        Ok(m)
    }

    /// A new group: every member introduces itself, the lead asks the first questions. Like a
    /// routine's discussion it is background work and no request of the user.
    pub fn welcome_group(self: &Arc<Self>, group: &str) {
        // Like a message of the user: a stop of the group comes before or after all turns.
        let _no_stop_now = self.lock_group_rounds();
        let Some(g) = self.db.group(group) else {
            return;
        };
        let round = crate::db::FirstRound {
            team: &g.members,
            all: false,
            together: false,
            why: Some("welcome"),
        };
        let start =
            self.db
                .add_routine_round(group, crate::group::WELCOME, "Die Gruppe ist neu.", &round);
        if let Some(root) = start.report("start the introductions of a group") {
            self.start_first_round(root);
        }
    }

    /// Queues the first round of a discussion, saved together with its first message.
    pub(crate) fn start_first_round(self: &Arc<Self>, root: i64) {
        for turn in self.db.group_turns(root) {
            self.enqueue(turn.clone());
            self.push_group_of(&turn);
        }
    }

    pub(super) fn group_turn(self: &Arc<Self>, bot_id: &str, text: &str, card: &Value) {
        let t = self
            .db
            .add_message(bot_id, "group", text, Some(card), false, Some("queued"));
        if let Some(t) = t.report("queue a group turn") {
            // A card asked before this turn's request counts for nothing any more (ADR 34).
            self.end_stale_batches(bot_id);
            self.enqueue(t.clone());
            self.push_group_of(&t);
        }
    }

    /// A pause cut this group turn off: it runs again as a new turn that goes on (`cut_turn`). First
    /// like any paused turn (`requeue`): behind the older work it had cut off, that one would give
    /// way to it as to a new message, again and again.
    pub(super) fn group_turn_again(self: &Arc<Self>, bot_id: &str, text: &str, card: &Value) {
        let mut card = card.clone();
        if let Some(card) = card.as_object_mut() {
            card.remove("cut");
            card.remove("open");
        }
        let t = self
            .db
            .add_message(bot_id, "group", text, Some(&card), false, Some("queued"));
        if let Some(t) = t.report("queue a cut group turn again") {
            let again = super::cut_turn(&self.db, &t);
            self.enqueue_at(again, true);
            self.push_group_of(&t);
        }
    }

    /// A group turn was queued or ended: who leads and who waits may have changed.
    pub(crate) fn push_group_of(&self, turn: &Message) {
        let id = turn.card.as_ref().filter(|_| turn.role == "group");
        let id = id.and_then(|card| card["groupId"].as_str());
        if let Some(group) = id.and_then(|id| self.db.group(id)) {
            self.send(json!({ "type": "group", "group": self.group_view(&group) }));
        }
    }

    /// A stop ends the whole discussion, so no later round wakes the stopped Orbi again.
    pub(super) fn stop_discussion(&self, turn: &Message) {
        let Some(mut card) = turn.card.clone().filter(|_| turn.role == "group") else {
            return;
        };
        card["stopped"] = json!(true);
        self.db
            .set_card(turn.id, &card)
            .report("stop a group discussion");
        if let Some(root) = card["groupMessageId"].as_i64() {
            self.db
                .finish_routine_run(root, "stopped")
                .report("finish a routine run");
        }
    }

    /// A stop met the discussion `root` of this turn, so it does not run again after a pause. An
    /// answer the user tapped after the stop goes on: only a stop that came later ends it.
    pub(super) fn stop_met(&self, turn: &Message, root: i64) -> bool {
        let tapped = crate::group::brings_answer(turn);
        let turns = self.db.group_turns(root);
        turns
            .iter()
            .any(|t| flag(t, "stopped") && (!tapped || t.id >= turn.id))
    }

    /// The running turns are done: who comes next? Orbis another one named with @ answer, at once
    /// if there are several; else one member at a time may react to what it has not read yet.
    /// Ends when all are silent, at `MAX_CHAIN`, with a stop, or when the user writes again.
    /// The caller holds `lock_group_rounds`.
    pub(super) fn next_group_round(self: &Arc<Self>, turn: &Message, end: &RunEnd) {
        self.next_round(turn, end, true);
    }

    /// `ended`: a turn really ended now. Only then the owner of an open plan is reminded, not when
    /// a pause, a takeover or the server start only looks at the round again.
    fn next_round(self: &Arc<Self>, turn: &Message, end: &RunEnd, ended: bool) {
        self.schedule_followups(turn, end, ended);
        if let Some(root) = turn
            .card
            .as_ref()
            .and_then(|c| c["groupMessageId"].as_i64())
        {
            self.finish_group_run(root);
        }
    }

    /// A routine's discussion is over once none of its turns is open: its run ends. Also called
    /// on start for every run still queued, since the last turn and the run are two writes and
    /// a newer message of the user hides an older discussion from `check_group_round`.
    pub(super) fn finish_group_run(self: &Arc<Self>, root: i64) {
        if self
            .db
            .group_message(root)
            .is_none_or(|m| m.routine.is_none())
        {
            return;
        }
        let turns = self.db.group_turns(root);
        if turns.iter().any(|t| t.status.as_deref() != Some("done")) {
            return;
        }
        let stopped = turns
            .iter()
            .any(|t| t.card.as_ref().is_some_and(|c| c["stopped"] == true));
        // Only the discussion's own turns count: an error in a member's direct chat or in a
        // later discussion says nothing about this run, however late it is looked at.
        let failed = turns
            .iter()
            .any(|t| t.card.as_ref().is_some_and(|c| c["failed"] == true));
        // Everyone was paused before anything came out (a cut turn waits again as a new one).
        let left = !turns.is_empty()
            && turns.iter().all(|t| flag(t, "left") || flag(t, "cut"))
            && self
                .db
                .group_message(root)
                .is_some_and(|line| !self.db.group_wrote_after(&line.group_id, root));
        if left && !stopped {
            self.db
                .note_run(root, self.all_paused())
                .report("note why a run was skipped");
        }
        // No turn at all: an older version lost the first round before it ever ran.
        let status = if stopped {
            "stopped"
        } else if failed || turns.is_empty() {
            "error"
        } else if left {
            "skipped"
        } else {
            self.group_ending(root)
        };
        self.db
            .finish_routine_run(root, status)
            .report("finish a routine run");
    }

    pub(crate) fn owner_paused(&self) -> &'static str {
        self.tr(
            "Der Orbi der Routine war pausiert.",
            "The Orbi of the routine was paused.",
        )
    }

    pub(crate) fn all_paused(&self) -> &'static str {
        self.tr(
            "Alle Orbis der Gruppe waren pausiert.",
            "All Orbis of the group were paused.",
        )
    }

    /// The discussion of a routine ended well. When nobody wrote, there was nothing new: its line
    /// goes from the group and only the history knows of it (ADR 39). A routine that has to report
    /// says that no result came out.
    fn group_ending(self: &Arc<Self>, root: i64) -> &'static str {
        let Some(line) = self.db.group_message(root) else {
            return "done";
        };
        if self.db.group_wrote_after(&line.group_id, root) {
            return "done";
        }
        let run = self.db.routine_of_message(root);
        let routine = run.and_then(|id| self.db.routine(&id));
        let Some((r, how)) = routine.and_then(|r| report::reports(&r).map(|how| (r, how))) else {
            return "done"; // nobody chose how it reports: as before
        };
        if how == report::Reports::Always {
            let text = self.no_result(&r.name);
            self.post(&r.bot_id, Some(&line.group_id), &text);
            self.db
                .note_run(root, &text)
                .report("note why a routine run failed");
            return "error";
        }
        if self.db.routine_run_trigger(root).as_deref() == Some("manual") {
            return "quiet"; // whoever started it by hand sees that it ran
        }
        if self
            .db
            .hide_group_message(root)
            .report("hide a silent routine")
            .is_some()
        {
            let mut hidden = json!(line);
            hidden["cardAnswer"] = json!(true);
            self.send(json!({ "type": "groupMessage", "message": hidden }));
        }
        "quiet"
    }

    /// The user paused it ("Pausieren"). Not a takeover, a payment or a usage limit: there the
    /// Orbi goes on by itself with what it had begun.
    pub(crate) fn sits_out(&self, bot_id: &str) -> bool {
        let state = self.state();
        state.get(bot_id).is_some_and(|s| s.paused && s.user_paused)
    }

    /// A member still has a turn of this group to finish and is not paused by the user: a routine
    /// of the group has to wait.
    pub(crate) fn group_works(&self, group: &str) -> bool {
        let open = self.db.open_group_turns(group);
        open.iter().any(|bot| !self.sits_out(bot))
    }

    /// The routine runs in a group and the user paused every member.
    pub(crate) fn group_sits_out(&self, r: &crate::db::Routine) -> bool {
        let group = r.group_id.as_deref().and_then(|g| self.db.group(g));
        group.is_some_and(|g| {
            g.members.contains(&r.bot_id) && g.members.iter().all(|id| self.sits_out(id))
        })
    }

    /// A run of this routine is left out now: everyone in its group is paused, or the Orbi on whose
    /// computer its check script looks first. Not when a webhook starts it: it brings the news along.
    pub(crate) fn routine_sits_out(&self, r: &crate::db::Routine) -> bool {
        self.group_sits_out(r)
            || r.check.is_some()
                && r.trigger.is_none()
                && r.group_id.is_some()
                && self.sits_out(&r.bot_id)
    }

    /// Whether this message started a routine's discussion: a paused member takes no part in it.
    fn is_routines(&self, root: i64) -> bool {
        self.db.group_message(root).is_some_and(|m| {
            m.routine
                .is_some_and(|name| name.as_str() != crate::group::WELCOME)
        })
    }

    /// The user paused this Orbi: what waits in its queue for the routines of its groups ends, and
    /// their runs go on without it (ADR 21). It makes up for nothing when it goes on.
    pub fn leave_group_routines(self: &Arc<Self>, bot_id: &str) {
        let _one_at_a_time = self.lock_group_rounds();
        if !self.sits_out(bot_id) {
            return;
        }
        let waiting: Vec<Message> = {
            let state = self.state();
            let queue = state.get(bot_id).map(|s| s.queue.iter().cloned().collect());
            queue.unwrap_or_default()
        };
        for turn in waiting {
            // The user answered its question card: that waits for it like a message of theirs.
            if crate::group::brings_answer(&turn) {
                continue;
            }
            let root = turn.card.as_ref().filter(|_| turn.role == "group");
            let root = root.and_then(|card| card["groupMessageId"].as_i64());
            let discussion = root.is_some_and(|root| self.is_routines(root));
            let look = || {
                let routine = self.db.routine_of_message(turn.id);
                let routine = routine.and_then(|id| self.db.routine(&id));
                crate::routine::check::is_look(&turn)
                    && routine.is_some_and(|r| r.group_id.is_some())
            };
            if !discussion && !look() {
                continue;
            }
            let waited = self.state().get_mut(bot_id).is_some_and(|state| {
                let before = state.queue.len();
                state.queue.retain(|m| m.id != turn.id);
                state.queue.len() < before
            });
            if !waited {
                continue; // resumed or stopped in this moment
            }
            if !discussion {
                self.db
                    .note_run(turn.id, self.owner_paused())
                    .report("note why a run was skipped");
                self.db
                    .finish_routine_turn(turn.id, "skipped")
                    .report("end the look of a paused Orbi");
                self.send(json!({ "type": "routinesChanged", "botId": bot_id }));
                continue;
            }
            // A run that was cut and waits again has more on its card than the queue knows.
            let saved = self.db.message(turn.id).and_then(|m| m.card);
            let mut card = saved.or(turn.card.clone()).unwrap_or_default();
            card["left"] = json!(true);
            self.db
                .set_card(turn.id, &card)
                .report("note that a paused member left a routine");
            self.db
                .set_status(turn.id, "done")
                .report("mark a message done");
            self.next_round(&turn, &RunEnd::default(), false);
            self.push_group_of(&turn);
        }
    }

    fn schedule_followups(self: &Arc<Self>, turn: &Message, end: &RunEnd, ended: bool) {
        if end.abort == Some("stopped") {
            return self.stop_discussion(turn);
        }
        let Some(card) = &turn.card else { return };
        let (Some(group), Some(root), Some(_)) = (
            card["groupId"].as_str(),
            card["groupMessageId"].as_i64(),
            card["round"].as_i64(),
        ) else {
            return;
        };
        let turns = self.db.group_turns(root);
        // Not this turn's own: a member that was paused may answer after later ones.
        let number = |t: &Message| t.card.as_ref().and_then(|c| c["round"].as_i64());
        let round = turns.iter().filter_map(number).max().unwrap_or(1);
        let is =
            |t: &Message, key: &str, value: Value| t.card.as_ref().is_some_and(|c| c[key] == value);
        let over = is_over(&turns);
        // A paused Orbi does not keep the others waiting.
        let open = turns.iter().any(|t| {
            t.status.as_deref() != Some("done")
                && !self.state().get(&t.bot_id).is_some_and(BotState::held)
        });
        let mut messages = self.db.group_dialogue(group, i64::MAX, 100);
        // Whoever only said that its computer is still being set up has not spoken.
        messages.retain(|m| m.sender.is_none() || !crate::group::is_setup_note(&m.text));
        let (Some(g), Some(asked)) = (self.db.group(group), self.db.group_message(root)) else {
            return;
        };
        let newer = messages
            .iter()
            .any(|m| m.sender.is_none() && m.routine.is_none() && m.kind.is_none() && m.id > root);
        // Introductions are no discussion: the user answers next.
        let welcome = asked.routine.as_deref() == Some(crate::group::WELCOME);
        if welcome {
            return;
        }
        // An older discussion may be the last one to end.
        if newer {
            self.collect_open(group);
            return;
        }
        if over || open {
            return;
        }
        let newest = messages.last().map_or(root, |m| m.id);
        // It was at rest when a member was deleted, and nobody wrote since (`settle_groups_of`).
        let at_rest = |t: &Message| t.card.as_ref().and_then(|c| c["settled"].as_i64());
        if turns.iter().filter_map(at_rest).any(|id| id >= newest) {
            return;
        }
        // How far an Orbi has read: up to its last turn.
        let seen = |bot: &str| {
            let upto = |t: &Message| t.card.as_ref().and_then(|c| c["upto"].as_i64());
            let own = turns.iter().filter(|t| t.bot_id == bot);
            own.filter_map(upto).max().unwrap_or(root)
        };
        // A paused member is asked by the user only, never by a routine's discussion.
        let takes_part = |bot: &str| asked.routine.is_none() || !self.sits_out(bot);
        let follow = |bot: &str, why: &str, back: bool| {
            let text = words_for(&asked, &turns, bot);
            let mut next = json!({
                "groupId": group, "groupMessageId": root, "all": card["all"], "why": why,
                "round": round + 1, "after": seen(bot), "upto": newest,
            });
            if card["together"] == true {
                next["together"] = json!(true);
            }
            // The answer to its own question comes back: what it writes now is its final.
            if back {
                next["back"] = json!(true);
            }
            self.group_turn(bot, &text, &next);
        };
        // Members may stay silent (maintainer, 2026-12-03), but the user always gets an answer: if
        // nobody wrote anything, the lead has to, once. A member whose finished text the job
        // question held back goes before the lead, also when the others could only fail.
        let holder = turns
            .iter()
            .find(|t| self.withheld(&t.bot_id, root).is_some());
        // The turns of a deleted Orbi are gone; what it answered still counts.
        let wrote = |m: &crate::db::GroupMessage| match &m.sender {
            Some(id) if turns.iter().any(|t| t.bot_id == *id) => true,
            Some(id) => m.msg_kind.as_deref() != Some("interim") && self.db.bot(id).is_none(),
            None => false,
        };
        let answered = messages.iter().any(|m| {
            m.id > root
                && wrote(m)
                && (holder.is_none() || !crate::group::NOTICES.contains(&m.text.as_str()))
        });
        let must = asked.routine.is_none()
            || self
                .db
                .routine_of_message(root)
                .and_then(|id| self.db.routine(&id))
                .is_some_and(|r| report::reports(&r) == Some(report::Reports::Always));
        if !answered && must {
            if asked.routine.is_none() && self.collect_open(group) {
                return;
            }
            let lead = holder
                .or_else(|| turns.iter().find(|t| is(t, "lead", json!(true))))
                .filter(|t| takes_part(&t.bot_id))
                .or_else(|| turns.iter().find(|t| takes_part(&t.bot_id)));
            let had_its_turn = |t: &Message| {
                (is(t, "why", json!("must")) || lists(t, "collect", root)) && !flag(t, "left")
            };
            let Some(lead) = lead else {
                return;
            };
            if !turns.iter().any(had_its_turn) {
                follow(&lead.bot_id, "must", false);
                return;
            }
            // It stayed silent although it had to answer: one more member is asked, then the user
            // hears that there is no answer. A turn that was cut off or failed is no silence.
            let musts: Vec<&Message> = turns.iter().filter(|t| had_its_turn(t)).collect();
            // Nor is one that rests since long before a start or a pause that looks at every group.
            let rests = !ended && crate::db::now() - asked.created_at > 60 * 60_000;
            if asked.routine.is_some()
                || rests
                || musts.iter().any(|t| flag(t, "cut") || flag(t, "failed"))
            {
                return;
            }
            let next = g.members.iter().find(|id| {
                musts.len() < 2
                    && !musts.iter().any(|t| t.bot_id == **id)
                    && !self.state().get(*id).is_some_and(BotState::held)
            });
            match next {
                Some(id) => follow(id, "must", false),
                None => self.post(
                    &lead.bot_id,
                    Some(group),
                    self.tr(crate::group::NOBODY, crate::group::NOBODY_EN),
                ),
            }
            return;
        }
        let mut named = Vec::new();
        let mut due: Option<String> = None;
        let mut react: Option<(usize, String)> = None;
        let names: Vec<String> = g
            .members
            .iter()
            .filter_map(|id| self.db.bot(id))
            .map(|b| b.name)
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let names_in = |m: &crate::db::GroupMessage, bot: &Bot| {
            crate::group::mentioned_among(&m.text, &bot.name, &names)
        };
        // The turn of `bot` that wrote `x`: its newest turn of this request before `x`. Turns
        // and messages share one id sequence, and a member gets its next turn only once every
        // turn of the round is done, so no later turn of it runs while an older one writes.
        let writer = |bot: &Bot, x: &crate::db::GroupMessage| {
            turns
                .iter()
                .filter(|t| t.bot_id == bot.id && t.id < x.id)
                .max_by_key(|t| t.id)
        };
        // `bot` answered `q`: a later text of it that came from a turn which had read `q`, or
        // that names the asker with @ (it answered the same question already in the user's words,
        // the asker only passed it on).
        let replied = |bot: &Bot, q: &crate::db::GroupMessage| {
            let asker = q.sender.as_deref().and_then(|id| self.db.bot(id));
            messages.iter().any(|x| {
                x.id > q.id
                    && x.sender.as_deref() == Some(&bot.id)
                    && x.msg_kind.as_deref() != Some("interim")
                    && (writer(bot, x)
                        .and_then(|t| t.card.as_ref()?["upto"].as_i64())
                        .is_some_and(|upto| upto >= q.id)
                        || asker.as_ref().is_some_and(|a| names_in(x, a)))
            })
        };
        // One wake per mention: a member that already answered an @ of this sender in this
        // request is not woken again by it, nor by a later one of the same sender that only
        // refers to the answer ("laut @D …"). A new question to it ("@D und morgen?") wakes it.
        let answered = |m: &crate::db::GroupMessage, bot: &Bot| {
            messages.iter().any(|earlier| {
                earlier.id > root
                    && earlier.id <= m.id
                    && earlier.sender == m.sender
                    && names_in(earlier, bot)
                    && replied(bot, earlier)
                    && (earlier.id == m.id || !crate::group::addressed(&m.text, &bot.name, &names))
            })
        };
        // `bot` named `by` with @ in this request before `m`: `m` answers its question.
        let asked_before = |by: &str, bot: &Bot, m: &crate::db::GroupMessage| {
            let other = self.db.bot(by);
            messages.iter().any(|q| {
                q.id > root
                    && q.id < m.id
                    && q.sender.as_deref() == Some(&bot.id)
                    && other.as_ref().is_some_and(|o| names_in(q, o))
            })
        };
        for bot in g.members.iter().filter_map(|id| self.db.bot(id)) {
            if !takes_part(&bot.id) {
                continue;
            }
            let after = seen(&bot.id);
            let spoke =
                |m: &&crate::db::GroupMessage| m.id > root && m.sender.as_deref() == Some(&bot.id);
            // The user called it together with others and it waited for them: now its part comes,
            // once, also when the others could only fail.
            if due.is_none()
                && card["together"] == true
                && turns
                    .iter()
                    .any(|t| t.bot_id == bot.id && is(t, "round", json!(1)))
                && !turns
                    .iter()
                    .any(|t| t.bot_id == bot.id && is(t, "why", json!("due")))
                && !messages.iter().any(|m| spoke(&m))
                && !self.state().get(&bot.id).is_some_and(BotState::held)
            {
                due = Some(bot.id);
                continue;
            }
            let unread: Vec<_> = messages
                .iter()
                .filter(|m| m.id > after && m.sender.as_deref() != Some(&bot.id))
                // A late answer to an older message of the user does not belong here.
                .filter(|m| turns.iter().any(|t| m.sender.as_ref() == Some(&t.bot_id)))
                .filter(|m| !crate::group::NOTICES.contains(&m.text.as_str()))
                // A question card is for the user.
                .filter(|m| !is_question(m))
                .collect();
            if unread.is_empty() {
                continue;
            }
            // Somebody speaks of a member whose text nobody saw ("Sobald Orbi die Liste hat …"):
            // that wakes it, too. Not the answer its text was held back for: the member read that one.
            let kept = self.withheld(&bot.id, root).map(|_| {
                let own = turns.iter().filter(|t| t.bot_id == bot.id);
                own.filter_map(|t| t.card.as_ref()?["withheldAt"].as_i64())
                    .max()
                    .unwrap_or(root)
            });
            let calls: Vec<_> = unread
                .iter()
                .filter(|m| {
                    names_in(m, &bot) && !answered(m, &bot)
                        || kept.is_some_and(|at| m.id > at)
                            && crate::group::says_name(&m.text, &bot.name)
                })
                .collect();
            if !calls.is_empty() {
                let back = calls.iter().all(|m| {
                    m.sender
                        .as_deref()
                        .is_some_and(|by| asked_before(by, &bot, m))
                });
                named.push((bot.id, back)); // also while it is paused: it answers when it goes on
                continue;
            }
            if self.state().get(&bot.id).is_some_and(BotState::held) {
                continue;
            }
            let reactions = turns
                .iter()
                .filter(|t| t.bot_id == bot.id && is(t, "why", json!("others")))
                .count();
            // Who reacted least comes first, then the order of the team.
            // It named one of them with @ before: the answer comes back to it.
            let asked_them = unread.iter().any(|answer| {
                let name = answer.sender.as_ref().and_then(|id| self.db.bot(id));
                // Its @ was itself the answer to a question of the other: nothing comes back.
                name.is_some_and(|other| {
                    messages.iter().any(|m| {
                        m.id > root
                            && m.id < answer.id
                            && m.sender.as_ref() == Some(&bot.id)
                            && names_in(m, &other)
                            && !asked_before(&bot.id, &other, m)
                    })
                })
            });
            // Who stayed silent at first is not in charge: only an `@` brings it in.
            let talks = card["all"] == true || card["together"] == true;
            if (talks && messages.iter().any(|m| spoke(&m)) || asked_them)
                && reactions < crate::group::MAX_REACTIONS
                && react.as_ref().is_none_or(|(least, _)| reactions < *least)
            {
                react = Some((reactions, bot.id));
            }
        }
        if !named.is_empty() {
            named
                .iter()
                .take(crate::group::MAX_TURNS.saturating_sub(turns.len()))
                .for_each(|(bot, back)| follow(bot, "asked", *back));
        } else if self.waits_for_answer(group, root) {
            // The user decides first: then the asker goes on, and everything else comes after it.
        } else if let Some(bot) = due {
            follow(&bot, "due", false);
        } else if asked.routine.is_none() && self.collect_open(group) {
        } else if let Some((_, bot)) = react {
            follow(&bot, "others", false);
        } else if let Some(closer) = self
            .closer(root, &turns)
            .filter(|closer| takes_part(closer))
            .filter(|_| turns.iter().any(|t| is(t, "why", json!("asked"))))
            .filter(|_| !turns.iter().any(|t| is(t, "why", json!("close"))))
            .filter(|closer| !self.summed_up(&g.id, &asked, &messages, &turns, closer))
        {
            // Work went from Orbi to Orbi and nobody has anything left: the voice of the request
            // sums it up, once (D15). Without a voice, the lead does.
            follow(&closer, "close", false);
        } else if ended && let Some(owner) = self.finish_owner(group) {
            // The planned work is not done and nobody is on it: the owner is reminded.
            follow(&owner, "finish", false);
        }
    }

    /// Who sums a request up when work went from Orbi to Orbi: its voice (the first member that
    /// spoke), else the lead of the first round. A voice sums up when there was a lead, or when
    /// other members posted in the request (D29, D31: the members talk in the open, one sums up).
    fn closer(&self, root: i64, turns: &[Message]) -> Option<String> {
        let lead = turns
            .iter()
            .find(|t| t.card.as_ref().is_some_and(|c| c["lead"] == json!(true)))
            .map(|t| t.bot_id.clone());
        match self.voice_of(root) {
            Some(voice) => {
                (lead.is_some() || !self.db.other_senders(root, &voice).is_empty()).then_some(voice)
            }
            None => lead,
        }
    }

    /// The lead already summed this round up: it wrote after the last message of every other
    /// member, or the mission of this discussion ended meanwhile.
    fn summed_up(
        &self,
        group: &str,
        asked: &crate::db::GroupMessage,
        messages: &[crate::db::GroupMessage],
        turns: &[Message],
        lead: &str,
    ) -> bool {
        let last = |bot: &str| {
            messages
                .iter()
                .filter(|m| m.id > asked.id && m.sender.as_deref() == Some(bot))
                .map(|m| m.id)
                .max()
        };
        // Only a closing text sums up: an interim bubble of the lead ("ich schaue noch …") is not
        // the end of the round, however late it came.
        let lead_last = messages
            .iter()
            .filter(|m| m.id > asked.id && m.sender.as_deref() == Some(lead))
            .filter(|m| m.msg_kind.as_deref() != Some("interim"))
            .map(|m| m.id)
            .max();
        // The turn that wrote a text: the newest own turn that was queued before it.
        let upto = |t: &Message| {
            let card = t.card.as_ref();
            card.and_then(|c| c["upto"].as_i64()).unwrap_or(asked.id)
        };
        let answered_only = |mine: i64| {
            let own = turns.iter().filter(|t| t.bot_id == lead && upto(t) < mine);
            own.max_by_key(|t| (upto(t), t.id)).is_some_and(|t| {
                t.card
                    .as_ref()
                    .is_some_and(|c| c["why"] == "asked" && c["back"] != true)
            })
        };
        // An answer to an @ of another member is work, no summary: the voice may be the one that
        // was named, and then its answer is the newest text without summing anything up. Not when
        // the @ brought back the answer to its own question (`back`): that text is its final.
        let after_others = lead_last.is_some_and(|mine| {
            !answered_only(mine)
                && turns
                    .iter()
                    .filter(|t| t.bot_id != lead)
                    .all(|t| last(&t.bot_id).is_none_or(|theirs| theirs < mine))
        });
        let ended = self
            .db
            .latest_mission(&crate::mission::ChatRef::Group(group.to_string()))
            .is_some_and(|m| {
                m.mission.status.is_terminal()
                    && m.mission
                        .finished_at
                        .is_some_and(|at| at >= asked.created_at)
            });
        after_others || ended
    }

    /// The owner of the open plan of this group, if its gate still misses something, nobody is
    /// held up and the reminder is due. Counts the reminder.
    fn finish_owner(&self, group: &str) -> Option<String> {
        let m = self
            .current_mission(&crate::mission::ChatRef::Group(group.to_string()))
            .filter(|m| m.mission.revision >= 1 && m.mission.status == MissionStatus::Running)?;
        let owner = m.mission.owner.clone();
        let held = self.state().get(&owner).is_some_and(BotState::held);
        // A handed-over step the owner waits for, or one of the user, is no reason to remind it.
        let waiting = m.next_is_users() || self.open_linked(m.mission.id, None, 0) > 0;
        (!held && !waiting && self.finish_nudge_due(&m)).then(|| {
            self.note_finish_nudge(m.mission.id);
            owner
        })
    }

    /// An Orbi was paused or held: its groups do not wait for it.
    pub fn check_groups_of(self: &Arc<Self>, bot_id: &str) {
        for group in self.db.groups() {
            if group.members.iter().any(|id| id == bot_id) {
                self.check_group_round(&group.id);
            }
        }
    }

    /// Goes on with a group's newest discussion if nothing holds it up any more: after a restart
    /// between two rounds, or when the member the others waited for was paused.
    pub fn check_group_round(self: &Arc<Self>, group: &str) {
        let _one_at_a_time = self.lock_group_rounds();
        if let Some(last) = self.newest_discussion(group).1.last() {
            self.next_round(last, &RunEnd::default(), false);
        }
    }

    /// The id of the group's newest message and the turns of its newest discussion.
    fn newest_discussion(&self, group: &str) -> (i64, Vec<Message>) {
        let messages = self.db.group_dialogue(group, i64::MAX, 100);
        let turns = messages
            .iter()
            .rev()
            .find(|m| m.sender.is_none() && m.kind.is_none())
            .map(|root| self.db.group_turns(root.id))
            .unwrap_or_default();
        (messages.last().map_or(0, |m| m.id), turns)
    }

    /// This Orbi is about to be deleted, and its turns with it: its group turns say who was asked,
    /// who answered and that a discussion was stopped. Without them a finished discussion would
    /// look open again and wake the others for an old question. So a turn that stays notes up to
    /// which message all is settled; for good when the discussion is over. Returns its groups.
    pub(super) fn settle_groups_of(&self, bot_id: &str) -> Vec<String> {
        let _one_at_a_time = self.lock_group_rounds();
        let groups = self.db.groups().into_iter();
        let groups: Vec<String> = groups
            .filter(|group| group.members.iter().any(|id| id == bot_id))
            .map(|group| group.id)
            .collect();
        for group in &groups {
            let (newest, turns) = self.newest_discussion(group);
            let settled = if is_over(&turns) {
                i64::MAX
            } else if turns.iter().all(|t| t.status.as_deref() == Some("done")) {
                newest
            } else {
                continue; // somebody still works: the discussion goes on
            };
            let stays = turns.iter().rfind(|t| t.bot_id != bot_id);
            if let Some((turn, mut card)) = stays.and_then(|t| Some((t, t.card.clone()?))) {
                card["settled"] = json!(settled);
                self.db
                    .set_card(turn.id, &card)
                    .report("settle a group discussion");
            }
        }
        groups
    }

    /// The user's messages this turn still owes an answer (tester, 2026-12-24): a newer message or
    /// a pause cut the work on it off and nobody answered. Each belongs to the members it was
    /// addressed to; one to all belongs to exactly one of them (`owner_of`), so that it is neither
    /// dropped nor answered twice. A turn that collects (`collect_open`) gets just those. A stop
    /// ends everything before it. Each comes with a word on whose it is.
    pub(super) fn open_in_group(&self, turn: &Message) -> Vec<(GroupMessage, String)> {
        let empty = Value::Null;
        let card = turn.card.as_ref().unwrap_or(&empty);
        // Turns of a later round only react to the others.
        let asks = card["round"].as_i64().unwrap_or(1) == 1
            || matches!(card["why"].as_str(), Some("must" | "due" | "collect"));
        let (Some(group), Some(root), true) = (
            card["groupId"].as_str(),
            card["groupMessageId"].as_i64(),
            asks,
        ) else {
            return Vec::new();
        };
        if !self.db.group_message(root).is_some_and(|m| is_users(&m)) {
            return Vec::new();
        }
        let said = self.db.group_dialogue(group, i64::MAX, 100);
        if card["why"] == "collect" {
            let ids = card["collect"].as_array().cloned().unwrap_or_default();
            return ids
                .iter()
                .filter_map(|id| self.db.group_message(id.as_i64()?))
                .filter(|m| {
                    let turns = self.db.group_turns(m.id);
                    let own = each_answers(&turns, m).then_some(turn.bot_id.as_str());
                    !self.answered_in_group(&said, m, own)
                })
                .map(|m| {
                    let turns = self.db.group_turns(m.id);
                    let own = each_answers(&turns, &m).then_some(turn.bot_id.as_str());
                    let heard = !self.replies_in_group(&said, m.id, own).is_empty();
                    let what = if own.is_some() {
                        crate::group::OWN_PART
                    } else if heard {
                        "vielleicht schon beantwortet, sieh im Verlauf nach"
                    } else {
                        "noch ohne Antwort"
                    };
                    (m, what.to_string())
                })
                .collect();
        }
        let delegated = self.db.open_delegations();
        let mut open = Vec::new();
        let mut ended = false;
        for m in self
            .db
            .group_dialogue(group, root - 1, 100)
            .into_iter()
            .rev()
        {
            if !is_users(&m) {
                continue;
            }
            let turns = self.db.group_turns(m.id);
            if turns.iter().any(|t| flag(t, "stopped")) || open.len() >= MAX_OPEN {
                break;
            }
            // What the user takes back ends all before it.
            if ended {
                break;
            }
            ended = crate::mission::text::takes_back(&m.text);
            let mine: Vec<_> = turns.iter().filter(|t| t.bot_id == turn.bot_id).collect();
            let unfinished = |t: &&Message| t.status.as_deref() != Some("done");
            // What it took over to collect and could not finish stays with it.
            let carried = self.carries(turn, m.id);
            let each = each_answers(&turns, &m);
            let own = each.then_some(turn.bot_id.as_str());
            if !(carried || mine.iter().any(|t| flag(t, "cut")))
                // It runs again by itself.
                || mine.iter().any(unfinished)
                // Another Orbi works on it: its answer comes by itself.
                || delegated
                    .iter()
                    .any(|d| d.from_bot == turn.bot_id && mine.iter().any(|t| t.id == d.turn_id))
                || !each && !carried && self.owner_of(&turns) != Some(turn.bot_id.as_str())
                || self.answered_in_group(&said, &m, own)
                || self.was_collected(group, m.id, own)
            {
                continue;
            }
            let whose = self.whose(&turns, &m, turn);
            open.push((m, whose));
        }
        open.reverse();
        open
    }

    /// Whether a collecting turn of this member, cut off, had taken over the message `id`.
    fn carries(&self, turn: &Message, id: i64) -> bool {
        let Some(root) = turn
            .card
            .as_ref()
            .and_then(|c| c["groupMessageId"].as_i64())
        else {
            return false;
        };
        let Some(group) = self.db.group_message(root).map(|m| m.group_id) else {
            return false;
        };
        let roots = self.db.group_dialogue(&group, root, 100);
        roots.iter().filter(|m| is_users(m) && m.id >= id).any(|m| {
            self.db
                .group_turns(m.id)
                .iter()
                .any(|t| t.bot_id == turn.bot_id && flag(t, "cut") && lists(t, "collect", id))
        })
    }

    /// Whose a message to all is while nobody has answered it: the first member of its first
    /// round (the lead first) that has not finished its part.
    fn owner_of<'a>(&self, turns: &'a [Message]) -> Option<&'a str> {
        turns
            .iter()
            .filter(|t| first_round(t))
            .map(|t| t.bot_id.as_str())
            .find(|id| {
                turns.iter().any(|t| {
                    t.bot_id == *id && (flag(t, "cut") || t.status.as_deref() != Some("done"))
                }) && !self.state().get(*id).is_some_and(BotState::held)
            })
    }

    /// A collecting turn (`only`: of this member) looked after the message `id` already: what it
    /// left out, it found answered.
    fn was_collected(&self, group: &str, id: i64, only: Option<&str>) -> bool {
        let said = self.db.group_dialogue(group, i64::MAX, 100);
        said.iter().filter(|m| is_users(m) && m.id >= id).any(|m| {
            self.db.group_turns(m.id).iter().any(|t| {
                lists(t, "collect", id)
                    && !flag(t, "cut")
                    && t.status.as_deref() == Some("done")
                    && only.is_none_or(|only| only == t.bot_id)
            })
        })
    }

    /// Somebody (`only`: this member) gave a finished answer to the user's message `m`. A turn that
    /// had several messages to answer may have left one out (2026-12-25: the game was there, the
    /// capital asked for right after it never came): there the text has to take `m` up. When it
    /// cannot be told, `m` is not answered, and one member looks once (`collect_open`).
    fn answered_in_group(
        &self,
        said: &[GroupMessage],
        m: &GroupMessage,
        only: Option<&str>,
    ) -> bool {
        let names = self.group_names(&m.group_id);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.replies_in_group(said, m.id, only)
            .iter()
            .filter(|(x, _)| !self.before_a_cut_answer(x))
            .any(|(x, alone)| {
                let own = x.sender.as_deref().and_then(|id| self.db.bot(id));
                *alone
                    || !x.attachments.is_empty()
                    // It asks back: the user is next.
                    || is_question(x)
                    || crate::group::takes_up(
                        &x.text,
                        &crate::group::part_of(
                            &m.text,
                            &own.map_or(String::new(), |b| b.name),
                            &names,
                        ),
                    )
            })
    }

    /// The user tapped an answer after the line `x`, and the turn that got it was cut off: neither
    /// the card nor what its Orbi wrote before it finishes the job. A pause queues that turn again
    /// as a newer one, which is not cut.
    fn before_a_cut_answer(&self, x: &GroupMessage) -> bool {
        let turns = x.request_id.map(|id| self.db.group_turns(id));
        let turns = turns.unwrap_or_default();
        let answer = turns.iter().rfind(|t| {
            Some(t.bot_id.as_str()) == x.sender.as_deref() && crate::group::brings_answer(t)
        });
        answer.is_some_and(|t| flag(t, "cut") && x.id < t.id)
    }

    /// The names of the members of a group.
    fn group_names(&self, group: &str) -> Vec<String> {
        let members = self.db.group(group).map(|g| g.members).unwrap_or_default();
        let bots = members.iter().filter_map(|id| self.db.bot(id));
        bots.map(|b| b.name).collect()
    }

    /// The finished lines (`only`: of this member) of turns that heard the user's message `id`, each
    /// with whether that turn had nothing else to answer. An in-between text of a turn that was cut
    /// off is not finished.
    fn replies_in_group<'a>(
        &self,
        said: &'a [GroupMessage],
        id: i64,
        only: Option<&str>,
    ) -> Vec<(&'a GroupMessage, bool)> {
        let reply = |x: &'a GroupMessage| {
            let (sender, request) = (x.sender.as_deref()?, x.request_id?);
            if only.is_some_and(|only| only != sender)
                || request < id
                || crate::group::NOTICES.contains(&x.text.as_str())
            {
                return None;
            }
            let turns = self.db.group_turns(request);
            let own: Vec<_> = turns.iter().filter(|t| t.bot_id == sender).collect();
            let collects = |t: &&Message| t.card.as_ref().is_some_and(|c| c["why"] == "collect");
            // How many messages a turn had to answer: what it heard of, and the new one.
            let subjects = |t: &&Message| {
                let open = t.card.as_ref().and_then(|c| c["open"].as_array());
                open.map_or(0, Vec::len) + usize::from(!collects(t))
            };
            let heard = own.iter().any(|t| lists(t, "open", id))
                || request == id && (own.is_empty() || !own.iter().all(collects));
            let whole = x.msg_kind.as_deref() != Some("interim")
                || !x.attachments.is_empty()
                || !own.iter().any(|t| flag(t, "cut"));
            (heard && whole).then(|| (x, own.iter().all(|t| subjects(t) < 2)))
        };
        said.iter().filter_map(reply).collect()
    }

    /// Whose an open message is. `turns`: those of that message; `turn`: the one that hears of it.
    fn whose(&self, turns: &[Message], m: &GroupMessage, turn: &Message) -> String {
        let names: Vec<String> = turns
            .iter()
            .filter(|t| first_round(t) && t.bot_id != turn.bot_id)
            .filter_map(|t| self.db.bot(&t.bot_id).map(|b| b.name))
            .collect();
        let all = turns.iter().any(|t| flag(t, "all"));
        if names.is_empty() {
            "an dich".to_string()
        } else if all && crate::group::asks_everyone(&m.text) {
            "an alle: jeder antwortet, auch du".to_string()
        } else if all {
            "an alle: deins, gehört es nach dem Job klar einem anderen, gib es mit @Name weiter"
                .to_string()
        } else {
            format!("an dich und {}: mach deinen Teil", names.join(", "))
        }
    }

    /// A round is over and messages of the user are still without an answer: whoever they belong
    /// to gets them collected, once. A turn that was cut off does not count, so it cannot loop.
    fn collect_open(self: &Arc<Self>, group: &str) -> bool {
        let said = self.db.group_dialogue(group, i64::MAX, 100);
        let mut roots = Vec::new();
        for m in said.iter().rev().filter(|m| is_users(m)) {
            let turns = self.db.group_turns(m.id);
            // Older versions did not note what may be collected; a stop ends all before it.
            if !turns.iter().any(|t| flag(t, "track"))
                || turns.iter().any(|t| flag(t, "stopped"))
                || roots.len() >= MAX_OPEN
            {
                break;
            }
            let ends = crate::mission::text::takes_back(&m.text);
            roots.push((m, turns));
            // What came before it is off the table.
            if ends {
                break;
            }
        }
        let Some((newest, latest)) = roots.first().map(|(m, t)| (m.id, t.clone())) else {
            return false;
        };
        let held = |bot: &str| self.state().get(bot).is_some_and(BotState::held);
        let working = |t: &Message| t.status.as_deref() != Some("done") && !held(&t.bot_id);
        if is_over(&latest) || roots.iter().any(|(_, turns)| turns.iter().any(&working)) {
            return false;
        }
        let team = |turns: &[Message]| -> Vec<String> {
            let first = turns.iter().filter(|t| first_round(t));
            first.map(|t| t.bot_id.clone()).collect()
        };
        let collector = team(&latest).into_iter().find(|id| !held(id));
        let collected = |id: i64| {
            roots.iter().any(|(_, turns)| {
                turns
                    .iter()
                    .any(|t| lists(t, "collect", id) && !flag(t, "cut"))
            })
        };
        // A line outside a request (a late answer of another Orbi) answers what came before it.
        let written = |x: &&GroupMessage| {
            x.sender.is_some() && !crate::group::NOTICES.contains(&x.text.as_str())
        };
        let answered = |m: &GroupMessage| {
            let mut lines = said.iter().filter(written);
            lines.any(|x| x.id > m.id && x.request_id.is_none())
                || self.answered_in_group(&said, m, None)
        };
        // The turn that took it over failed and said so in the chat: asked again it only said the
        // same once more.
        let failed = |id: i64, bot: Option<&str>| {
            let mut turns = roots.iter().flat_map(|(_, turns)| turns);
            turns.any(|t| {
                flag(t, "failed") && lists(t, "open", id) && bot.is_none_or(|bot| bot == t.bot_id)
            })
        };
        // While a card waits the user decides first: the other parts come after the answer.
        let asks = self.open_questions(group);
        let waits = |id: i64| {
            let mut cards = asks.iter().filter_map(|m| m.card.as_ref());
            cards.any(|c| c["root"] == id)
        };
        let mut lists_of: Vec<(String, Vec<i64>)> = Vec::new();
        for (m, turns) in roots.iter().rev() {
            // A failure was said in the chat already; handed on work answers by itself.
            if collected(m.id)
                || waits(m.id)
                || turns.iter().any(|t| flag(t, "failed"))
                || turns
                    .iter()
                    .any(|t| self.db.turn_root(&t.bot_id, t.id).is_some())
            {
                continue;
            }
            // What was addressed by @ never goes to another member.
            let addressed = !turns.iter().any(|t| flag(t, "all"));
            let owners: Vec<String> = if each_answers(turns, m) || addressed {
                team(turns)
                    .into_iter()
                    .filter(|id| !held(id) && !failed(m.id, Some(id)))
                    .filter(|id| !self.answered_in_group(&said, m, Some(id.as_str())))
                    .collect()
            } else if answered(m) || failed(m.id, None) {
                Vec::new()
            } else {
                collector.iter().cloned().collect()
            };
            for owner in owners {
                match lists_of.iter_mut().find(|(id, _)| *id == owner) {
                    Some((_, ids)) => ids.push(m.id),
                    None => lists_of.push((owner, vec![m.id])),
                }
            }
        }
        let only_newest = lists_of.iter().all(|(_, ids)| *ids == [newest]);
        // Nobody wrote anything since the newest message: its `must` turn does that.
        let silent = !said.iter().filter(written).any(|m| m.id > newest);
        if lists_of.is_empty() || only_newest && silent {
            return false;
        }
        let number = |t: &Message| t.card.as_ref().and_then(|c| c["round"].as_i64());
        let round = latest.iter().filter_map(number).max().unwrap_or(1);
        let all = latest.iter().any(|t| flag(t, "all"));
        let upto = said.last().map_or(newest, |m| m.id);
        for (bot, ids) in lists_of {
            let card = json!({
                "groupId": group, "groupMessageId": newest, "all": all, "why": "collect",
                "round": round + 1, "after": upto, "upto": upto, "collect": ids,
            });
            // No text: the messages stand in its open block, and no words of the user waive a
            // card of a turn that hears of them only now.
            self.group_turn(&bot, "", &card);
        }
        true
    }

    /// Notes on a turn which open messages it heard of: what it writes answers them too.
    fn note_open(&self, turn: &Message, open: &[(GroupMessage, String)]) {
        if open.is_empty() {
            return;
        }
        let card = self.db.message(turn.id).and_then(|m| m.card);
        if let Some(mut card) = card {
            card["open"] = open.iter().map(|(m, _)| m.id).collect();
            self.db
                .set_card(turn.id, &card)
                .report("note the open messages of a group turn");
        }
    }

    /// A later turn of a discussion may start minutes after it was queued: it reads what the others
    /// wrote meanwhile, else it says the same once more (2026-12-29: two summaries, four minutes
    /// apart). Up to the next message of the user, which has turns of its own.
    pub(super) fn catch_up(&self, turn: &Message) -> Option<Message> {
        let mut card = self.db.message(turn.id)?.card?;
        if !["asked", "others", "close"].contains(&card["why"].as_str()?) {
            return None;
        }
        let (group, upto) = (card["groupId"].as_str()?, card["upto"].as_i64()?);
        let said = self.db.group_dialogue(group, i64::MAX, 100);
        let newest = said
            .iter()
            .filter(|m| m.id > upto)
            .take_while(|m| m.sender.is_some())
            .last()?;
        card["upto"] = json!(newest.id);
        self.db
            .set_card(turn.id, &card)
            .report("note what a group turn has read");
        Some(Message {
            card: Some(card),
            ..turn.clone()
        })
    }

    /// A newer message or a pause cut this group turn off: what it was asked may still be open.
    pub(super) fn note_cut_group_turn(&self, turn: i64) {
        if let Some(mut card) = self.db.message(turn).and_then(|m| m.card) {
            card["cut"] = json!(true);
            self.db
                .set_card(turn, &card)
                .report("note a cut group turn");
        }
    }

    /// What this group turn asks this Orbi: the user's words plus what the others wrote to it with
    /// @Name since its last turn. The module and card of a wish come from both: in a shared job the
    /// part ("@Mia such Hotels") is another Orbi's sentence, and without it hotels came as lists.
    pub(super) fn asked_in_group(&self, turn: &Message) -> String {
        let number = |key: &str| turn.card.as_ref().and_then(|c| c[key].as_i64());
        let group = turn.card.as_ref().and_then(|c| c["groupId"].as_str());
        let (Some(group), Some(upto), Some(after)) = (group, number("upto"), number("after"))
        else {
            return turn.text.clone();
        };
        let Some(g) = self.db.group(group) else {
            return turn.text.clone();
        };
        let members: Vec<Bot> = g.members.iter().filter_map(|id| self.db.bot(id)).collect();
        let mut asked = turn.text.clone();
        if let Some(told) = turn.card.as_ref().and_then(|c| c["answers"].as_str()) {
            asked.push('\n');
            asked.push_str(told);
        }
        for (m, _) in self.open_in_group(turn) {
            asked.push('\n');
            asked.push_str(&m.text);
        }
        for m in self.db.group_dialogue(group, upto, 30) {
            // Among Orbis only the `@` hands a part on.
            let names_me = || {
                let names: Vec<&str> = members.iter().map(|b| b.name.as_str()).collect();
                members.iter().any(|b| {
                    b.id == turn.bot_id && crate::group::mentioned_among(&m.text, &b.name, &names)
                })
            };
            if m.id > after && m.sender.as_ref().is_some_and(|s| *s != turn.bot_id) && names_me() {
                asked.push('\n');
                asked.push_str(&m.text);
            }
        }
        asked
    }

    pub(super) fn group_prompt(&self, trigger: &Message) -> Option<String> {
        use crate::group::Why;
        let card = trigger.card.as_ref()?;
        let mut g = self.db.group(card["groupId"].as_str()?)?;
        // A value may have entered the vault after the instruction was written.
        g.instruction = g.instruction.map(|text| self.vault.mask(&text));
        let root = card["groupMessageId"].as_i64()?;
        // Turns queued before ADR 20 have no round: they answer the user's message.
        let after = card["after"].as_i64().unwrap_or(root);
        let upto = card["upto"].as_i64().unwrap_or(root);
        let open = self.open_in_group(trigger);
        self.note_open(trigger, &open);
        let mut history = self.db.group_dialogue(&g.id, upto, 30);
        history.retain(|m| !open.iter().any(|(o, _)| o.id == m.id));
        let first = card["round"].as_i64().unwrap_or(1) == 1;
        let (new, mut earlier): (Vec<_>, Vec<_>) = history.iter().partition(|m| {
            if card["why"] == "collect" {
                false
            } else if first || card["why"] == "must" {
                m.id == root
            } else {
                m.id > after && m.sender.as_deref() != Some(&trigger.bot_id)
            }
        });
        // "Vergiss das" (`botctl history forget`). What this turn is to answer stays.
        let gone = self.db.forgotten_in(&g.id).unwrap_or_default();
        earlier.retain(|m| m.id == root || !gone.contains(&m.id));
        let why = match card["why"].as_str() {
            Some("asked") => Why::Asked,
            Some("close") => Why::Close,
            Some("finish") => Why::Finish,
            Some("must") => Why::Must,
            Some("due") => Why::Due,
            Some("answer") => Why::Answer,
            Some("collect") => Why::Collect,
            Some("welcome") if card["lead"] == true => Why::WelcomeLead,
            Some("welcome") => Why::Welcome,
            Some(_) => Why::Others,
            None if card["all"] == true && card["lead"] == true => Why::Lead,
            None if card["all"] == true => {
                let turns = self.db.group_turns(root);
                let lead = turns.iter().find(|t| flag(t, "lead"));
                let lead = lead.and_then(|t| self.db.bot(&t.bot_id)).map(|b| b.name);
                // A question to each member is every member's.
                let each = self
                    .db
                    .group_message(root)
                    .is_some_and(|m| crate::group::asks_everyone(&m.text));
                Why::Everyone {
                    lead: lead.filter(|_| !each),
                }
            }
            None if card["together"] == true => {
                let turns = self.db.group_turns(root);
                let others = turns.iter().filter(|t| t.bot_id != trigger.bot_id);
                let others = others.filter(|t| t.card.as_ref().is_some_and(|c| c["round"] == 1));
                let others = others
                    .filter_map(|t| self.db.bot(&t.bot_id))
                    .map(|b| b.name);
                Why::Together {
                    others: others.collect::<Vec<_>>().join(", "),
                    first: card["lead"] == true,
                }
            }
            None => Why::Named,
        };
        let user = self.user().label();
        let names = |id: Option<&str>| match id {
            None => user.clone(),
            Some(id) => self
                .db
                .bot(id)
                .map(|b| b.name)
                .unwrap_or_else(|| "ein früherer Orbi".into()),
        };
        let jobs: Vec<String> = g
            .members
            .iter()
            .filter_map(|id| self.db.bot(id))
            .map(|b| {
                let you = if b.id == trigger.bot_id { " (du)" } else { "" };
                let job = b.job.as_deref().unwrap_or("kein fester Job");
                format!("- {}{you}: {}", b.name, crate::adapters::short(job))
            })
            .collect();
        let mut prompt = crate::group::prompt(
            &g,
            &names,
            &jobs.join("\n"),
            &earlier,
            &new,
            &open,
            &why,
            self.db
                .group_message(root)?
                .routine
                .as_deref()
                .filter(|name| *name != crate::group::WELCOME),
            &prompt::now_de(),
        );
        if let Some(routine) = self
            .db
            .routine_of_message(root)
            .and_then(|id| self.db.routine(&id))
        {
            let start = self
                .db
                .group_message(root)
                .map(|m| m.text)
                .unwrap_or_default();
            let by_hand = self.asked_by_hand(&[root]);
            if crate::routine::check::tells_broken(&start) && !by_hand {
                prompt.push_str(crate::routine::broken::GROUP_LINE);
            } else if let Some(how) = report::reports(&routine) {
                prompt.push_str(report::group_line(how));
            }
            if let Some(line) = crate::routine::check::line(&start, by_hand) {
                prompt.push_str(&format!("\n\n{line}"));
            }
        }
        if card["why"] == "finish"
            && let Some(m) = self.current_mission(&crate::mission::ChatRef::Group(g.id.clone()))
        {
            let missing = gate::check(&m);
            prompt.push_str("\n\n");
            prompt.push_str(&text::finish_nudge(&m, &missing, &self.bot_names()));
        }
        let stopped = self.stopped_in_group(&g.id, root);
        if !stopped.is_empty() {
            prompt.push_str(&format!(
                "\n\nDas hat {user} gestoppt. Mach nichts davon weiter oder fertig, auch nicht nebenbei, erwähne es nicht und biete es nicht an, außer die neue Nachricht bittet ausdrücklich darum (gestoppt, keine neue Freigabe):\n{}\n",
                stopped.join("\n")
            ));
        }
        if let Some(line) = self.answer_line(trigger, &g.id, root) {
            prompt.push_str(&self.vault.mask(&line));
        }
        // It remembers writing its answer and takes it for sent.
        let roots = std::iter::once(root).chain(open.iter().map(|(m, _)| m.id));
        let mut held: Vec<String> = roots
            .filter_map(|id| self.withheld(&trigger.bot_id, id))
            .collect();
        held.dedup();
        if !card["why"].is_null() && !held.is_empty() {
            let text = held.join("\n");
            // Nobody asked for it in a reaction: one answer is there already.
            let now = if matches!(why, Why::Others) {
                "Schick ihn nur, wenn die Antwort der anderen sachlich falsch ist oder die Frage nicht beantwortet."
            } else {
                "Passt er noch, schick ihn jetzt."
            };
            prompt.push_str(&format!(
                "\n\nDein Text aus deiner letzten Runde wurde nicht gesendet, niemand hat ihn gesehen:\n<not_sent>\n{text}\n</not_sent>\n{now}"
            ));
        }
        Some(prompt)
    }

    /// What the user stopped in this group shortly before the message `root`: the message whose
    /// turns the stop met and those it cut off before. The Orbis remember the work and went on with
    /// it next to the new question (2026-12-25).
    fn stopped_in_group(&self, group: &str, root: i64) -> Vec<String> {
        let said = self.db.group_dialogue(group, root - 1, 30);
        let gone = self.db.forgotten_in(group).unwrap_or_default();
        let mut stopped = Vec::new();
        let mut before = false;
        for m in said.iter().rev().filter(|m| is_users(m)).take(6) {
            let turns = self.db.group_turns(m.id);
            let met = turns.iter().any(|t| flag(t, "stopped"));
            before = met || before && turns.iter().any(|t| flag(t, "cut"));
            if before && !gone.contains(&m.id) {
                stopped.push(format!("„{}“", crate::adapters::short(&m.text)));
            }
        }
        stopped.reverse();
        stopped
    }

    /// How long a member's answer to a message to all waits for the members before it, so that the
    /// same small question is not answered twice at the same moment.
    const FIRST_WORD: std::time::Duration = std::time::Duration::from_secs(20);

    /// The turn `msg` answers a message to all that is nobody's in particular, and nothing else:
    /// then the first answer is enough.
    pub(super) fn one_answer_does(&self, msg: &Message) -> Option<GroupMessage> {
        let card = msg.card.as_ref().filter(|c| c["why"].is_null())?;
        let root = self.db.group_message(card["groupMessageId"].as_i64()?)?;
        let more = card["open"].as_array().is_some_and(|open| !open.is_empty());
        (super::may_be_silent(msg)
            && !more
            && is_users(&root)
            && !crate::group::asks_everyone(&root.text)
            && !crate::group::wants_views(&root.text))
        .then_some(root)
    }

    /// What the others answered to `root` by now.
    fn answers_of_others(&self, bot_id: &str, root: &GroupMessage) -> Vec<(String, String)> {
        let said = self.db.group_dialogue(&root.group_id, i64::MAX, 30);
        let turns = self.db.group_turns(root.id);
        // "Ich schaue nach …" of a member that still works is no answer yet.
        let announced = |x: &GroupMessage| {
            x.msg_kind.as_deref() == Some("interim")
                && x.attachments.is_empty()
                && turns.iter().any(|t| {
                    Some(t.bot_id.as_str()) == x.sender.as_deref()
                        && t.status.as_deref() == Some("running")
                })
        };
        self.replies_in_group(&said, root.id, None)
            .into_iter()
            .map(|(x, _)| x)
            .filter(|x| !announced(x))
            .filter(|x| x.sender.as_deref() != Some(bot_id) && !x.text.trim().is_empty())
            .filter_map(|x| {
                let name = self.db.bot(x.sender.as_deref()?)?.name;
                Some((name, x.text.clone()))
            })
            .collect()
    }

    /// Before the answer of the turn `msg` goes out: the members that were woken before it and are
    /// writing right now go first, for a short time (`FIRST_WORD`). `goes_on`: the turn still runs.
    pub(super) async fn wait_for_the_first(&self, msg: &Message, goes_on: impl Fn() -> bool) {
        let Some(root) = self.one_answer_does(msg) else {
            return;
        };
        let start = std::time::Instant::now();
        while start.elapsed() < Self::FIRST_WORD && goes_on() {
            let writes = |t: &Message| {
                t.id < msg.id
                    && t.bot_id != msg.bot_id
                    && first_round(t)
                    && t.status.as_deref() == Some("running")
                    && !self.state().get(&t.bot_id).is_some_and(BotState::held)
            };
            if !self.db.group_turns(root.id).iter().any(writes)
                || !self.answers_of_others(&msg.bot_id, &root).is_empty()
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }

    /// Another member answered the message of the turn `msg` already: the member hears that once and
    /// decides (`job_check`). Whether its own text says the same is not compared: to "wie lang geht der"
    /// or "welchn soll ich nehmen" no word tells it, and both answers went out (2026-12-30). Nor does the
    /// server ask whose job it was: small models then dropped answers nobody else gave (2026-12-25).
    pub(super) fn answered_already(&self, msg: &Message) -> Option<String> {
        let root = self.one_answer_does(msg)?;
        let others = self.answers_of_others(&msg.bot_id, &root);
        let (name, answer) = others.last()?;
        Some(format!(
            "Noch nicht gesendet: Auf „{}“ hat {name} gerade schon geantwortet: „{}“. Der Nutzer braucht darauf eine Antwort, nicht zwei. Beantwortet das seine Frage, beende den Turn jetzt nur mit dem Wort STILL. Andere Worte, ein anderer Geschmack, ein anderes Urteil oder ein zusätzlicher Tipp sind kein Grund für eine zweite. Schick deinen Text nur dann noch einmal, wenn die Antwort von {name} sachlich falsch ist, die Frage gar nicht beantwortet, auf dich wartet oder dein Text einen anderen Teil der Nachricht erledigt: Dann geht er sofort raus.",
            crate::adapters::short(&root.text),
            crate::adapters::short(answer)
        ))
    }

    /// From the look whether somebody answered (`answered_already`) until the own answer stands in the
    /// chat, one member of a group at a time: two that finish at the same moment would both see nothing.
    pub(super) async fn answers_alone(
        &self,
        msg: &Message,
    ) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        let group = self.one_answer_does(msg)?.group_id;
        let turn = lock(&self.group_answers).entry(group).or_default().clone();
        Some(turn.lock_owned().await)
    }

    /// `App::job_check` held this text back: it stays with the turn until the
    /// member posts something, so an answer never vanishes when nobody else gives one.
    pub(super) fn withhold(&self, turn: i64, text: &str) {
        let text = self.vault.mask(text.trim());
        let Some(turn) = self.db.message(turn).filter(|_| !text.is_empty()) else {
            return;
        };
        if let Some(mut card) = turn.card {
            let said = card["groupId"].as_str().and_then(|group| {
                let last = self.db.group_dialogue(group, i64::MAX, 1);
                last.last().map(|m| m.id)
            });
            card["withheld"] = json!(text);
            card["withheldAt"] = json!(said);
            self.db
                .set_card(turn.id, &card)
                .report("keep a held-back group answer");
        }
    }

    /// The text of `bot` in the discussion `root` that `App::job_check` held back and that never
    /// reached the chat: `None` once the member wrote anything there.
    pub(super) fn withheld(&self, bot: &str, root: i64) -> Option<String> {
        let turns = self.db.group_turns(root);
        let own = turns.iter().rev().filter(|t| t.bot_id == bot);
        let text = own
            .filter_map(|t| t.card.as_ref()?["withheld"].as_str())
            .next()?;
        let group = self.db.group_message(root)?.group_id;
        let spoke = self.db.group_dialogue(&group, i64::MAX, 100);
        let spoke = spoke.iter().any(|m| {
            m.id > root && m.sender.as_deref() == Some(bot) && !crate::group::is_setup_note(&m.text)
        });
        (!spoke).then(|| text.to_string())
    }

    /// The held-back text a silent turn owes the chat: nobody else answered the user, or another
    /// member asked for it. Then `STILL` does not end it.
    pub(super) fn owed_text(&self, turn: &Message) -> Option<String> {
        let card = turn.card.as_ref().filter(|_| turn.role == "group")?;
        let root = card["groupMessageId"].as_i64()?;
        let text = self.withheld(&turn.bot_id, root)?;
        let asked = || {
            let name = self.db.bot(&turn.bot_id)?.name;
            let group = self.db.group_message(root)?.group_id;
            let (after, upto) = (card["after"].as_i64()?, card["upto"].as_i64()?);
            let new = self.db.group_dialogue(&group, upto, 30);
            new.iter()
                .any(|m| m.id > after && crate::group::addressed(&m.text, &name, &[]))
                .then_some(())
        };
        match card["why"].as_str() {
            Some("must") => Some(text),
            Some("asked") => asked().map(|()| text),
            _ => None,
        }
    }

    /// Files of the user's message and of what the other Orbis wrote since: each member gets a copy in its own private folder (Orbis
    /// never see each other's folders) and the turn prompt lists the paths.
    pub(super) fn group_attachments(
        &self,
        trigger: &Message,
        bot_id: &str,
        state_dir: &str,
    ) -> (String, Vec<crate::db::Attachment>) {
        let card = trigger.card.as_ref();
        let number = |key: &str| card.and_then(|c| c[key].as_i64());
        let (Some(group), Some(root)) = (
            card.and_then(|c| c["groupId"].as_str()),
            number("groupMessageId"),
        ) else {
            return Default::default();
        };
        let (after, upto) = (
            number("after").unwrap_or(root),
            number("upto").unwrap_or(root),
        );
        let mut files = self
            .db
            .group_message(root)
            .map(|m| m.attachments)
            .unwrap_or_default();
        for (m, _) in self.open_in_group(trigger) {
            files.extend(m.attachments);
        }
        for m in self.db.group_dialogue(group, upto, 30) {
            if m.id > after && m.id != root {
                files.extend(m.attachments);
            }
        }
        let mut extra = String::new();
        let mut ready = Vec::new();
        for a in &files {
            if a.bot_id != bot_id
                && let Err(e) = self.copy_attachment(a, bot_id)
            {
                warn!(
                    "runner",
                    "Could not copy group attachment {} for {bot_id}: {e}", a.id
                );
                // The member is told, not left without a word: it can ask for the file again.
                let what = if crate::attachments::is_folder(&a.media_type) {
                    "Ordner"
                } else {
                    "Datei"
                };
                extra.push_str(&format!(
                    "\nAnhang: {what} „{}“ konnte nicht für dich kopiert werden.",
                    a.name
                ));
                continue;
            }
            extra.push_str(&crate::attachments::prompt_line(a, state_dir));
            if self.pc.is_ssh() {
                ready.push(a.clone());
            }
        }
        (extra, ready)
    }

    /// A copy of the attachment `a` of another Orbi in the private folder of `bot_id`; one that is
    /// there already stays.
    fn copy_attachment(&self, a: &crate::db::Attachment, bot_id: &str) -> std::io::Result<()> {
        let stored = crate::attachments::stored_entry(a);
        let target = self.attachment_dir(bot_id);
        if crate::attachments::is_folder(&a.media_type) {
            // A folder is copied as plain files only, with the limits of an upload, folder by
            // folder without following a link.
            let (from, to) = (self.bot_dir(&a.bot_id), self.bot_dir(bot_id));
            if target.join(&stored).exists() {
                return Ok(());
            }
            return crate::attachments::copy_tree_plain(
                &crate::attachments::TreeRef {
                    base: &from,
                    rel: &["attachments", &stored],
                },
                &crate::attachments::TreeRef {
                    base: &to,
                    rel: &["attachments", &stored],
                },
                &self.cfg.data_dir.join("uploads"),
                crate::attachments::MAX_FOLDER_FILES,
                crate::attachments::MAX_FOLDER_BYTES,
            );
        }
        let bytes = self.read_attachment(&a.bot_id, &stored)?;
        crate::attachments::ensure_dir(&target)?;
        match crate::attachments::write_new(&target, &stored, &bytes) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            other => other.map(|_| ()),
        }
    }

    /// Before `bot_id` is deleted: what the user sent to a group lies in the folder of its first
    /// member and would go with it, while the group stays. The next member takes these files over:
    /// as a copy, or the thing itself when it cannot be copied (the Orbi worked in the folder and it
    /// is too big now).
    pub(super) fn hand_over_group_files(&self, bot_id: &str) -> Result<(), String> {
        use std::io::ErrorKind;
        let deleting = |id: &String| self.state().get(id).is_some_and(|s| s.deleting);
        for group in self.db.groups() {
            let Some(heir) = group
                .members
                .iter()
                .find(|id| *id != bot_id && !deleting(id))
            else {
                continue;
            };
            // Each file for itself: when a later one fails, this Orbi stays and its rows are right.
            let give = |file: &crate::db::Attachment, to: &String| {
                self.db
                    .move_attachments(&HashMap::from([(file.id.clone(), to.clone())]))
            };
            for file in self.db.user_files_in_group(&group.id, bot_id) {
                let error = match self.copy_attachment(&file, heir) {
                    Ok(()) => {
                        give(&file, heir)?;
                        continue;
                    }
                    Err(e) => e,
                };
                if matches!(
                    error.kind(),
                    ErrorKind::StorageFull | ErrorKind::QuotaExceeded
                ) {
                    return Err(crate::runner::STORAGE_FULL.into());
                }
                let entry = crate::attachments::stored_entry(&file);
                let folder = crate::attachments::is_folder(&file.media_type);
                let (from, to) = (self.bot_dir(bot_id), self.bot_dir(heir));
                match crate::attachments::move_plain(&from, &to, &entry, folder) {
                    Ok(true) => {
                        if let Err(e) = give(&file, heir) {
                            let _ = crate::attachments::move_plain(&to, &from, &entry, folder);
                            return Err(e.into());
                        }
                    }
                    // Gone, or the Orbi put something else in its place: nothing to keep.
                    Ok(false) => warn!(
                        "runner",
                        "Could not keep group attachment {} of {bot_id}: {error}", file.id
                    ),
                    Err(e) => {
                        warn!(
                            "runner",
                            "Could not hand over group attachment {} of {bot_id}: {error}; {e}",
                            file.id
                        );
                        return Err("Eine Datei aus einer Gruppe ließ sich nicht an den nächsten Orbi übergeben. Versuch das Löschen noch einmal.".into());
                    }
                }
            }
        }
        Ok(())
    }

    /// Stops the members' turns for this group, running and queued, and nothing else.
    pub fn stop_group(self: &Arc<Self>, group: &str) {
        // Their computer runs end last (as in `stop`): that can take seconds, and a member whose
        // `botctl ask` comes back meanwhile must be marked as stopped, or it speaks after the stop.
        let cancel = || {
            self.cancel_delegations_marked("Die Gruppe wurde gestoppt.", |d| {
                d.origin.as_deref() == Some(group)
            })
        };
        let mut kills = cancel();
        // Its turns and the late answers ([task done]) that would go back to it.
        let of_group = |m: &Message| match m.role.as_str() {
            "group" => m.card.as_ref().is_some_and(|c| c["groupId"] == group),
            "reply" => self
                .db
                .delegation_for_reply(m.id)
                .is_some_and(|d| d.origin.as_deref() == Some(group)),
            _ => false,
        };
        let mut running = Vec::new();
        {
            let _no_new_round = lock(&self.group_rounds);
            // A turn between queue and run is in neither list: the mark on the discussion covers it.
            let messages = self.db.group_dialogue(group, i64::MAX, 100);
            if let Some(root) = messages
                .iter()
                .rev()
                .find(|m| m.sender.is_none() && m.kind.is_none())
            {
                for turn in self.db.group_turns(root.id) {
                    self.stop_discussion(&turn);
                }
            }
            let mut state = self.state();
            for (id, s) in state.iter_mut() {
                for m in s.queue.iter().filter(|m| of_group(m)) {
                    // The stop mark first, then turn and run in one write (as in `stop`).
                    self.stop_discussion(m);
                    self.db.stop_turn(m.id).report("save group stop");
                    self.push_group_of(m);
                }
                s.queue.retain(|m| !of_group(m));
                // A turn that left the queue has no run yet: `run_one` honours the stop.
                if s.popped && s.run.is_none() && s.taken.as_ref().is_some_and(of_group) {
                    s.stop_requested = true;
                    if let Some(turn) = &s.taken {
                        // Its discussion may be older than the newest one marked above.
                        self.stop_discussion(turn);
                        self.db.stop_turn(turn.id).report("save group stop");
                    }
                }
                // A late answer for this group ([task done]) belongs to it, too.
                let Some(run) = s.run.as_mut() else { continue };
                if run.group.as_deref() == Some(group) && run.serving.is_none() {
                    // An older routine's discussion still running gets its stop mark too, so a
                    // restart never reports its run as done or failed.
                    if let Some(turn) = self.db.message(run.turn) {
                        self.stop_discussion(&turn);
                    }
                    self.db.stop_turn(run.turn).report("save group stop");
                    run.abort.send_if_modified(|reason| {
                        let stop = matches!(*reason, None | Some("paused" | super::STEERED));
                        if stop {
                            *reason = Some("stopped");
                        }
                        stop
                    });
                    running.push((id.clone(), run.turn));
                }
            }
        }
        // What a member asked before it was marked: the first look came too early for it.
        kills.extend(cancel());
        for (id, turn) in running {
            // It may have ended meanwhile: never hit the Orbi's next turn in its direct chat.
            if self.with_run(&id, |run| run.turn) != turn {
                continue;
            }
            if let Err(e) = self.pc.stop_run(&id, &self.cfg.data_dir) {
                warn!("runner", "Could not stop computer run for {id}: {e}");
            }
        }
        self.stop_runs(&kills);
    }

    /// Whether a member is answering this group or has a queued turn for it. A member whose
    /// queue is draining counts as busy: its popped turn may be a group turn not yet running.
    pub fn group_busy(&self, group_id: &str) -> bool {
        let members = self
            .db
            .group(group_id)
            .map(|g| g.members)
            .unwrap_or_default();
        let for_group = |m: &Message| {
            m.role == "group"
                && m.card
                    .as_ref()
                    .is_some_and(|card| card["groupId"] == group_id)
        };
        self.state().iter().any(|(id, s)| {
            (s.draining && members.contains(id))
                || s.run
                    .as_ref()
                    .is_some_and(|run| run.group.as_deref() == Some(group_id))
                || s.queue.iter().any(for_group)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{idle_run, outbound_app, outbound_draft};
    use super::super::{test_app, user_origin};
    use super::*;
    use crate::approvals::Risk;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    #[test]
    fn a_part_another_orbi_names_brings_its_card_module() {
        let app = test_app();
        let lead = app.db.create_bot("Eins", None, "claude", None, None, true);
        let other = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [lead.id.clone(), other.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let asked = app
            .db
            .add_group_message(&group, None, "Plant unser Wochenende", None)
            .unwrap();
        let part = app
            .db
            .add_group_message(&group, Some(&lead.id), "@Zwei such Hotels in Wien", None)
            .unwrap();
        let card = json!({"groupId": group, "upto": part.id, "after": asked.id});
        let turn = app
            .db
            .add_message(&other.id, "group", "", Some(&card), false, Some("done"))
            .unwrap();
        let text = app.asked_in_group(&turn);
        let modules: Vec<_> = crate::prompt::wish_modules(&text)
            .into_iter()
            .map(|m| m.0)
            .collect();
        assert!(modules.contains(&"reisen"), "{text:?} {modules:?}");
        assert!(
            crate::prompt::wish_cards(&text).contains(&"hotels"),
            "{text:?}"
        );
    }

    #[test]
    fn the_lead_sums_up_only_once_after_the_last_message_of_the_others() {
        let app = test_app();
        let lead = app.db.create_bot("Eins", None, "claude", None, None, true);
        let other = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [lead.id.clone(), other.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let say = |who: &Bot, text: &str| {
            app.db
                .add_group_message(&group, Some(&who.id), text, None)
                .unwrap()
        };
        let asked = app.db.add_group_message(&group, None, "Los", None).unwrap();
        let turn = |who: &Bot| {
            app.db
                .add_message(&who.id, "group", "x", None, false, Some("done"))
                .unwrap()
        };
        let turns = [turn(&lead), turn(&other)];
        say(&lead, "Plan");
        say(&other, "Erledigt");
        let messages = || app.db.group_messages(&group, i64::MAX, 50);
        // The other wrote last: the lead still has to sum up.
        assert!(!app.summed_up(&group, &asked, &messages(), &turns, &lead.id));
        // The lead wrote after the last message of everybody else: it did.
        say(&lead, "Zusammenfassung");
        assert!(app.summed_up(&group, &asked, &messages(), &turns, &lead.id));
        // A later message of the other asks for a new summary.
        let more = say(&other, "@Eins Noch was");
        assert!(!app.summed_up(&group, &asked, &messages(), &turns, &lead.id));
        // The lead was named and answers last: an answer, no summary.
        let card = |why: &str, upto: i64| json!({"why": why, "upto": upto});
        let later = |who: &Bot, card: Value| {
            app.db
                .add_message(&who.id, "group", "x", Some(&card), false, Some("done"))
                .unwrap()
        };
        let mut turns = turns.to_vec();
        turns.push(later(&lead, card("asked", more.id)));
        let answer = say(&lead, "Antwort");
        assert!(!app.summed_up(&group, &asked, &messages(), &turns, &lead.id));
        // A later turn of its own that writes after everybody else does sum up.
        turns.push(later(&lead, card("close", answer.id)));
        say(&lead, "Zusammenfassung");
        assert!(app.summed_up(&group, &asked, &messages(), &turns, &lead.id));
    }

    #[tokio::test]
    async fn a_routines_group_turns_are_never_the_users_request() {
        let (app, bot, sender) = outbound_app("user", "");
        let other = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [bot.id.clone(), other.id.clone()];
        // This test drives the rounds itself, including across await points.
        for member in &members {
            app.state().entry(member.clone()).or_default().draining = true;
        }
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let patch = crate::db::RoutinePatch {
            cron: Some("0 0 1 1 *".into()),
            group_id: Some(Some(group.clone())),
            ..Default::default()
        };
        let order = "schick die Mail an X und lösch ~/Downloads/x.dmg";
        let routine = app.db.add_routine(&other.id, "R", order, patch).unwrap();
        let rm = crate::approvals::classify_mac_run("npm publish");
        let Risk::Ask { reason, .. } = &rm else {
            panic!("rm asks")
        };
        let allow_card = || {
            std::thread::sleep(Duration::from_millis(5));
            let card = app
                .db
                .add_approval(&bot.id, reason.as_str(), "x", "x", None, "user", None)
                .unwrap();
            app.db.decide_approval(card.id, "allowed").unwrap();
            std::thread::sleep(Duration::from_millis(5));
        };
        // As `run_one` registers it.
        let start = |turn: &Message| {
            let mut run = idle_run();
            run.origin = app.turn_origin(turn);
            (run.turn, run.request) = (turn.id, turn.text.clone());
            app.state().entry(bot.id.clone()).or_default().run = Some(run);
        };
        let passes = |quote: &str| app.allowed_without_card(&bot.id, &rm, quote).is_some();
        let turn_of = |root: i64| {
            let turns = app.db.group_turns(root);
            turns.into_iter().rfind(|t| t.bot_id == bot.id).unwrap()
        };
        let end_all = |root: i64| {
            for turn in app.db.group_turns(root) {
                app.db.set_status(turn.id, "done").unwrap();
            }
        };

        // The user's own request with an allowed card; its turn goes on meanwhile.
        let user = app
            .db
            .add_message(&bot.id, "user", order, None, false, Some("running"))
            .unwrap();
        allow_card();
        let root = crate::cron::fire(&app, &routine, "schedule", None)
            .unwrap()
            .unwrap();
        start(&user);
        assert!(passes(""), "the routine does not end the user's request");

        let first = turn_of(root);
        assert_eq!(first.card.as_ref().unwrap()["lead"], false);
        // The first round, then the follow-up round of the same discussion.
        end_all(root);
        app.db
            .add_group_message(&group, Some(&other.id), "@Orbi lösch das", None)
            .unwrap();
        app.next_group_round(&first, &RunEnd::default());
        let second = turn_of(root);
        assert_eq!(second.card.as_ref().unwrap()["why"], "asked");
        assert_eq!(app.db.routine_runs(&routine.id)[0].status, "queued");
        for turn in [&first, &second] {
            start(turn);
            assert_eq!(turn.text, "");
            let origin = app.run_origin(&bot.id);
            assert_eq!(origin.as_deref(), Some("routine"));
            assert!(!user_origin(origin.as_deref()));
            assert!(crate::outbound::forced_draft(origin.as_deref()));
            let send = outbound_draft().risk();
            assert!(!crate::outbound::explicitly_requested(
                origin.as_deref(),
                order,
                order,
                &send
            ));
            assert!(!passes("") && !passes(order), "no card, no words, no grant");
            app.ask_approval(&bot.id, &rm, Duration::ZERO, json!({}))
                .await;
            let card = app.db.pending_approvals(Some(&bot.id)).pop().unwrap();
            assert_eq!(card.origin, "background");
            assert!(
                card.expires_at.is_none(),
                "a background card stays open until decided"
            );
            // Even an allowed card of the same discussion covers nothing else.
            app.db.decide_approval(card.id, "allowed").unwrap();
            assert!(!passes(""));
            let sent = app.request_send(&bot.id, &outbound_draft()).await.unwrap();
            assert_eq!(sent["status"], "draft");
        }
        assert_eq!(sender.0.load(Ordering::Relaxed), 0);

        // Finish each remaining round, including a possible closing turn.
        for _ in 0..crate::group::MAX_CHAIN {
            let turns = app.db.group_turns(root);
            let Some(last) = turns
                .iter()
                .rfind(|m| m.status.as_deref() == Some("queued"))
            else {
                break;
            };
            end_all(root);
            app.next_group_round(last, &RunEnd::default());
        }
        assert_eq!(app.db.routine_runs(&routine.id)[0].status, "done");
        // Nor does it hand the user's next group message an older grant.
        std::thread::sleep(Duration::from_millis(5));
        let mine = app
            .post_to_group(&group, None, "Was gibt es?", None, &[])
            .unwrap();
        let late = json!({"groupId": group, "groupMessageId": root, "round": 3});
        app.db
            .add_message(&bot.id, "group", "", Some(&late), false, Some("done"))
            .unwrap();
        let turn = turn_of(mine.id);
        start(&turn);
        assert_eq!(app.run_origin(&bot.id).as_deref(), Some("group"));
        assert!(!passes(""), "the grant is older than this message");
        allow_card();
        assert!(passes(""), "a grant of this request counts");
    }

    #[tokio::test]
    async fn a_routine_waits_its_turn_and_never_ends_the_users_discussion() {
        let app = test_app();
        let one = app.db.create_bot("Eins", None, "claude", None, None, true);
        let two = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [one.id.clone(), two.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let add = |once_at: Option<i64>| {
            let patch = crate::db::RoutinePatch {
                once_at: Some(once_at),
                group_id: Some(Some(group.clone())),
                ..Default::default()
            };
            app.db.add_routine(&two.id, "R", "Los", patch).unwrap()
        };
        let (daily, once) = (add(None), add(Some(1)));
        let root = app.post_to_group(&group, None, "Los", None, &[]).unwrap();
        let fire = |r: &crate::db::Routine, trigger: &str| {
            crate::cron::fire(&app, r, trigger, None).unwrap()
        };
        assert!(fire(&daily, "manual").is_none() && fire(&daily, "webhook").is_none());
        assert!(app.db.routine_runs(&daily.id).is_empty());
        assert!(fire(&daily, "schedule").is_none());
        assert_eq!(app.db.routine_runs(&daily.id)[0].status, "busy");
        assert!(!app.db.routine_active(&daily.id));
        assert!(fire(&once, "once").is_none());
        let still = app.db.routine(&once.id).unwrap();
        assert!(still.enabled && still.last_run_at.is_none(), "it stays due");
        assert_eq!(app.db.group_messages(&group, i64::MAX, 10).len(), 1);

        // A routine's message after the user's does not end the user's discussion.
        let turns = app.db.group_turns(root.id);
        for turn in &turns {
            app.db.set_status(turn.id, "done").unwrap();
        }
        app.db
            .add_group_message(&group, Some(&one.id), "Meine Sicht", None)
            .unwrap();
        app.db
            .add_group_message(&group, Some(&two.id), "Meine auch", None)
            .unwrap();
        app.db.add_routine_message(&group, "R", "Los").unwrap();
        app.next_group_round(&turns[0], &RunEnd::default());
        assert_eq!(app.db.group_turns(root.id).len(), 3);

        // The lead of a routine's discussion is the routine's Orbi.
        for turn in app.db.group_turns(root.id) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        assert!(fire(&once, "once").is_some());
        assert_eq!(app.db.group(&group).unwrap().lead, Some(two.id.clone()));
        app.stop(&two.id);
        assert_eq!(app.db.routine_runs(&once.id)[0].status, "stopped");
    }

    /// A group of `names`, the first is the primary Orbi. Their drains count as running, so
    /// queued turns stay in the database and the queue for the test to look at.
    fn team(app: &Arc<App>, names: &[&str]) -> (String, Vec<Bot>) {
        let bots: Vec<Bot> = names
            .iter()
            .enumerate()
            .map(|(n, name)| app.db.create_bot(name, None, "claude", None, None, n == 0))
            .collect();
        for bot in &bots {
            app.state().entry(bot.id.clone()).or_default().draining = true;
        }
        let ids: Vec<String> = bots.iter().map(|b| b.id.clone()).collect();
        let group = app.db.save_group(None, Some("Team"), Some(&ids)).unwrap();
        (group, bots)
    }

    #[test]
    fn a_group_plan_whose_next_step_is_the_users_brings_no_finish_turn() {
        use crate::mission::{ChatRef, NewMission, NewStep, Owner};
        for users in [true, false] {
            let app = test_app();
            let (group, bots) = team(&app, &["Eins", "Zwei"]);
            let step = |title: &str, owner: Option<Owner>| NewStep {
                title: title.into(),
                owner,
                proof_kind: None,
            };
            let new = NewMission {
                chat: ChatRef::Group(group.clone()),
                owner: bots[0].id.clone(),
                title: "Vertrag".into(),
                goal: "Vertrag".into(),
                done_when: "alles fertig".into(),
                origin_message: None,
                status: MissionStatus::Running,
                steps: vec![
                    step("Unterschreiben", users.then_some(Owner::User)),
                    step("Abschicken", None),
                ],
            };
            app.db.create_mission(&new).unwrap();
            assert_eq!(app.finish_owner(&group).is_none(), users);
        }
    }

    #[tokio::test]
    async fn a_message_to_a_group_is_saved_with_its_first_round_or_not_at_all() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let chat = crate::mission::ChatRef::Group(group.clone());
        let post = || app.post_to_group(&group, Some("k1"), "Los", None, &[]);
        // The disk fails at the second turn: neither the message nor any turn is saved.
        app.db.conn().execute_batch("CREATE TRIGGER fail_turn BEFORE INSERT ON messages WHEN NEW.role='group' AND json_extract(NEW.card,'$.lead')=0 BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
        assert!(post().is_err());
        assert_eq!(app.db.submission(&chat, "k1").unwrap(), None);
        assert!(app.db.group_messages(&group, i64::MAX, 10).is_empty());
        assert!(app.db.pending().is_empty());
        app.db
            .conn()
            .execute_batch("DROP TRIGGER fail_turn")
            .unwrap();
        let m = post().unwrap();
        assert_eq!(app.db.group_turns(m.id).len(), 2);
        // The server stops before it queued the turns: the next start queues every one.
        app.state().clear();
        for bot in &bots {
            app.state().entry(bot.id.clone()).or_default().draining = true;
        }
        app.recover();
        let queued = |bot: &Bot| {
            let state = app.state();
            let queue = &state.get(&bot.id).unwrap().queue;
            queue
                .iter()
                .filter(|t| t.card.as_ref().is_some_and(|c| c["groupMessageId"] == m.id))
                .count()
        };
        assert!(bots.iter().all(|bot| queued(bot) == 1));
        // A retry with the same key after the restart finds the message and adds no turn.
        assert_eq!(
            app.db.submission(&chat, "k1").unwrap().map(|(id, _)| id),
            Some(m.id)
        );
        assert_eq!(app.db.group_turns(m.id).len(), 2);
        assert_eq!(app.db.group_messages(&group, i64::MAX, 10).len(), 1);
    }

    #[tokio::test]
    async fn who_is_called_first_starts_and_the_other_may_wait() {
        let app = test_app();
        let (group, bots) = team(&app, &["Orbi", "Milo", "Anna"]);
        let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
        let root = post("Milo: name three places. Orbi: then pick one.");
        let turns = app.db.group_turns(root);
        let who: Vec<&str> = turns.iter().map(|t| t.bot_id.as_str()).collect();
        assert_eq!(who, [&bots[1].id, &bots[0].id]);
        let prompt = |turn: &Message| app.group_prompt(turn).unwrap();
        let (first, second) = (prompt(&turns[0]), prompt(&turns[1]));
        assert!(first.contains("Auch angesprochen: Orbi.") && first.contains("Du fängst an"));
        assert!(second.contains("Auch angesprochen: Milo.") && !second.contains("Du fängst an"));
        assert!(second.contains("ausdrücklich auf dem Ergebnis eines anderen"));
        // Each answers for itself; to a message to all one answer is enough.
        for turn in &turns {
            assert!(app.one_answer_does(turn).is_none());
        }
        let all = app.db.group_turns(post("Name three places."));
        assert_eq!(all.len(), 3);
        assert!(app.one_answer_does(&all[0]).is_some());
        // One name alone is like one mention.
        let one = app.db.group_turns(post("Milo, name three places."));
        assert_eq!(one.len(), 1);
        assert!(one[0].card.as_ref().unwrap()["together"].is_null());
    }

    #[tokio::test]
    async fn a_member_named_by_another_owes_the_text_that_was_held_back() {
        let app = test_app();
        let (group, bots) = team(&app, &["Orbi", "Milo"]);
        let root = app
            .post_to_group(&group, None, "Drei Orte?", None, &[])
            .unwrap();
        app.state().clear();
        let first = |bot: &Bot| {
            let turns = app.db.group_turns(root.id);
            turns.into_iter().rfind(|t| t.bot_id == bot.id).unwrap()
        };
        let (orbi, milo) = (&bots[0], &bots[1]);
        app.withhold(first(orbi).id, "Rom, Pisa, Bari");
        assert_eq!(
            app.withheld(&orbi.id, root.id).as_deref(),
            Some("Rom, Pisa, Bari")
        );
        // The silent turn itself owes nothing: another member may answer.
        assert_eq!(app.owed_text(&first(orbi)), None);
        for turn in app.db.group_turns(root.id) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        // Milo only speaks of Orbi, without an @: Orbi gets a turn and hears about its text.
        app.db
            .add_group_message(
                &group,
                Some(&milo.id),
                "Sobald Orbi die Orte hat, wähle ich.",
                None,
            )
            .unwrap();
        app.next_group_round(&first(milo), &RunEnd::default());
        let asked = first(orbi);
        assert_eq!(asked.card.as_ref().unwrap()["why"], "asked");
        let prompt = app.group_prompt(&asked).unwrap();
        assert!(prompt.contains("<not_sent>\nRom, Pisa, Bari\n</not_sent>"));
        // It knows, so silence is its decision here; a question to it must be answered.
        assert_eq!(app.owed_text(&asked), None);
        let q = app
            .db
            .add_group_message(&group, Some(&milo.id), "@Orbi, welche Orte?", None)
            .unwrap();
        let mut card = asked.card.clone().unwrap();
        card["upto"] = json!(q.id);
        let asked = Message {
            card: Some(card),
            ..asked
        };
        assert_eq!(app.owed_text(&asked).as_deref(), Some("Rom, Pisa, Bari"));
        // Once it wrote something, nothing is owed any more.
        app.db
            .add_group_message(&group, Some(&orbi.id), "Rom, Pisa, Bari", None)
            .unwrap();
        assert_eq!(app.withheld(&orbi.id, root.id), None);
        assert_eq!(app.owed_text(&asked), None);
    }

    /// The first member says that the computer is still being set up, then every turn of `text` ends.
    /// Gives the request and the member's turn.
    fn after_setup_note(app: &Arc<App>, group: &str, first: &Bot, text: &str) -> (i64, Message) {
        let root = app.post_to_group(group, None, text, None, &[]).unwrap().id;
        app.state().clear();
        let turns = app.db.group_turns(root);
        for note in [crate::group::SETUP, crate::group::SETUP_EN] {
            app.post_group(&first.id, group, note, &[], None, None);
        }
        for turn in &turns {
            app.db.set_status(turn.id, "done").unwrap();
        }
        let own = turns.into_iter().find(|t| t.bot_id == first.id).unwrap();
        (root, own)
    }

    #[tokio::test]
    async fn the_note_about_the_setup_is_no_answer_so_somebody_must_answer() {
        let app = test_app();
        let (group, bots) = team(&app, &["Orbi", "Milo"]);
        let (root, own) = after_setup_note(&app, &group, &bots[0], "Drei Orte?");
        // The other member is not told that Orbi answered already.
        let of_milo = Message {
            bot_id: bots[1].id.clone(),
            ..own.clone()
        };
        assert_eq!(app.answered_already(&of_milo), None);
        // Its text that the check held back is still owed, and cards need a bubble of its own.
        app.withhold(own.id, "Rom, Pisa, Bari");
        assert_eq!(
            app.withheld(&bots[0].id, root).as_deref(),
            Some("Rom, Pisa, Bari")
        );
        assert!(
            app.db
                .group_bubble_since(&group, &bots[0].id, own.id)
                .is_none()
        );
        app.next_group_round(&own, &RunEnd::default());
        let last = app.db.group_turns(root).pop().unwrap();
        assert_eq!(last.card.unwrap()["why"], "must");
        assert_eq!(last.bot_id, bots[0].id);
    }

    /// The turns of `root` end; each member of `lines` wrote its text in it.
    fn round_with(app: &Arc<App>, group: &str, root: i64, lines: &[(&Bot, &str)]) -> Message {
        app.state().clear();
        let turns = app.db.group_turns(root);
        for (bot, text) in lines {
            let turn = turns.iter().find(|t| t.bot_id == bot.id).unwrap();
            app.post_group(&bot.id, group, text, &[], Some("final"), Some(turn));
        }
        for turn in &turns {
            app.db.set_status(turn.id, "done").unwrap();
        }
        turns[0].clone()
    }

    /// 2026-12-25: "Jeder von euch …", a second question right after it: every member named its game,
    /// the capital never came, and the server took any text of the turn for the answer.
    #[tokio::test]
    async fn what_an_answer_to_several_messages_leaves_out_is_looked_after_once() {
        let scene = |lead: &str| {
            let app = test_app();
            let (group, bots) = team(&app, &["Pino", "Zora", "Kuno"]);
            let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
            let each = post("Jeder von euch: nennt je ein Spiel.");
            for turn in app.db.group_turns(each) {
                app.note_cut_group_turn(turn.id);
                app.db.set_status(turn.id, "done").unwrap();
            }
            let rome = post("Und was ist die Hauptstadt von Italien?");
            for turn in app.db.group_turns(rome) {
                let prompt = app.group_prompt(&turn).unwrap();
                assert!(prompt.contains("jeder antwortet, auch du"), "{prompt}");
                assert!(prompt.contains("STILL gilt jetzt nicht"), "{prompt}");
                // One member takes the new question, the others leave it to that one.
                let others = prompt.contains("beantwortet Pino: Lass sie weg");
                assert_eq!(others, turn.bot_id != bots[0].id, "{prompt}");
                let turn = app.db.message(turn.id).unwrap();
                assert!(app.one_answer_does(&turn).is_none(), "nothing is held back");
            }
            let lines = [
                (&bots[0], lead),
                (&bots[1], "Mein Spiel: Codenames 🎲"),
                (&bots[2], "Mein Spiel: Activity"),
            ];
            let turn = round_with(&app, &group, rome, &lines);
            app.next_group_round(&turn, &RunEnd::default());
            (app, group, rome, bots[0].id.clone())
        };
        let (app, group, rome, lead) = scene("Mein Spiel: Carcassonne");
        let collects_of = |app: &App, root: i64| {
            let mut turns = app.db.group_turns(root);
            turns.retain(|t| t.card.as_ref().unwrap()["why"] == "collect");
            turns
        };
        let collects = |app: &App| collects_of(app, rome);
        let turns = collects(&app);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].bot_id, lead);
        assert_eq!(turns[0].text, "", "no words of the user waive a card");
        assert_eq!(turns[0].card.as_ref().unwrap()["collect"], json!([rome]));
        let prompt = app.group_prompt(&turns[0]).unwrap();
        assert!(prompt.contains("vielleicht schon beantwortet"), "{prompt}");
        assert!(!prompt.contains("Jeder von euch: nennt je ein Spiel.\n</open>"));
        // Whatever it says, that was the one look.
        app.state().clear();
        app.db.set_status(turns[0].id, "done").unwrap();
        app.next_group_round(&turns[0], &RunEnd::default());
        assert_eq!(collects(&app).len(), 1);
        assert!(app.was_collected(&group, rome, None));
        // A member that kept its own part to itself is asked for it, whatever the others wrote.
        let app = test_app();
        let (id, bots) = team(&app, &["Pino", "Kuno"]);
        let post = |text: &str| app.post_to_group(&id, None, text, None, &[]).unwrap().id;
        let each = post("Jeder von euch: nennt je ein Spiel.");
        for turn in app.db.group_turns(each) {
            app.note_cut_group_turn(turn.id);
            app.db.set_status(turn.id, "done").unwrap();
        }
        let rome = post("Und was ist die Hauptstadt von Italien?");
        for turn in app.db.group_turns(rome) {
            app.group_prompt(&turn).unwrap();
        }
        let lines = [(&bots[0], "Mein Spiel: Uno. Die Hauptstadt ist Rom.")];
        let turn = round_with(&app, &id, rome, &lines);
        app.next_group_round(&turn, &RunEnd::default());
        let turns = collects_of(&app, rome);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].bot_id, bots[1].id);
        let prompt = app.group_prompt(&turns[0]).unwrap();
        assert!(
            prompt.contains("ersetzt deine eigene Antwort nicht"),
            "{prompt}"
        );
        // The lead answered both.
        let (app, ..) = scene("Mein Spiel: Carcassonne. Italiens Hauptstadt ist Rom.");
        assert!(collects(&app).is_empty());
    }

    /// 2026-12-30: the first four are what two members really answered at the same moment. No word of the
    /// second text stands in the question, so comparing them let it through.
    #[tokio::test]
    async fn a_question_for_one_answer_gets_one_whatever_the_second_says() {
        let real = [
            (
                "wie lang geht der",
                "2 Stunden 10, mit Pause also rund zweieinhalb Stunden für **Knives Out** einplanen.",
            ),
            (
                "welchn soll ich nehmen",
                "Bleib beim Emil: „**M**ein **V**etter **E**mil **m**ampft **j**eden **S**amstag **u**nsere **N**udeln.“ 🍝 Den hast du schon mit allen Planeten dahinter.",
            ),
            (
                "schreib den nochma mit den planeten dahinter",
                "**M**ein (Merkur) **V**etter (Venus) **E**mil (Erde) **m**ampft (Mars) **j**eden (Jupiter) **S**amstag (Saturn) **u**nsere (Uranus) **N**udeln (Neptun). 🍝",
            ),
            (
                "was war das beste argument dagegn",
                "Immer noch die Pflege, von Zora und Architekt: Kümmert sich keiner fest um den Drucker, steht er nur noch rum.",
            ),
            ("Und was war nochmal der Termin?", "Samstag, 26. Dezember"),
        ];
        for (question, first) in real {
            let app = test_app();
            let (group, bots) = team(&app, &["Pino", "Zora", "Kuno"]);
            let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
            let root = post(question);
            app.state().clear();
            let turns = app.db.group_turns(root);
            let (pino, zora) = (&turns[0], &turns[1]);
            // Nobody answered yet: it goes out at once.
            assert_eq!(app.answered_already(zora), None);
            app.post_group(&bots[0].id, &group, first, &[], Some("final"), Some(pino));
            let said = app.answered_already(zora).unwrap();
            assert!(said.contains("hat Pino gerade schon geantwortet"), "{said}");
            assert!(said.contains("ein anderes Urteil"), "{said}");
            // Its own answer holds nothing back.
            assert_eq!(app.answered_already(pino), None);
            // The first answer names Zora: that alone does not call for the text held back for it.
            app.withhold(zora.id, "Das Geld wiegt schwerer.");
            for turn in &turns {
                app.db.set_status(turn.id, "done").unwrap();
            }
            app.next_group_round(pino, &RunEnd::default());
            assert_eq!(app.db.group_turns(root).len(), turns.len(), "{question}");
        }
    }

    /// Who wants several views gets them, also with an answer there.
    #[tokio::test]
    async fn views_the_user_wants_are_not_held_back() {
        for text in [
            "Jeder von euch: kaufen oder leihen?",
            "Kaufen oder leihen? Seid ruhig verschiedner Meinung",
            "Kaufen oder leihen, einer dafür einer dagegen",
        ] {
            let app = test_app();
            let (group, bots) = team(&app, &["Pino", "Zora"]);
            let root = app.post_to_group(&group, None, text, None, &[]).unwrap().id;
            app.state().clear();
            let turns = app.db.group_turns(root);
            let kind = Some("final");
            app.post_group(&bots[0].id, &group, "Kaufen.", &[], kind, Some(&turns[0]));
            assert_eq!(app.answered_already(&turns[1]), None, "{text}");
            assert!(app.answers_alone(&turns[1]).await.is_none(), "{text}");
        }
    }

    /// Two members that finish at the same moment: the second looks only once the first one's text
    /// stands in the chat.
    #[tokio::test]
    async fn of_two_answers_at_the_same_moment_one_goes_first() {
        let app = test_app();
        let (group, bots) = team(&app, &["Pino", "Zora"]);
        let root = app
            .post_to_group(&group, None, "wie lang geht der", None, &[])
            .unwrap()
            .id;
        app.state().clear();
        let turns = app.db.group_turns(root);
        let answer = async |at: usize| {
            let _alone = app.answers_alone(&turns[at]).await;
            if app.answered_already(&turns[at]).is_some() {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await; // files on their way
            let (text, kind) = ("2 Stunden 10", Some("final"));
            app.post_group(&bots[at].id, &group, text, &[], kind, Some(&turns[at]));
            true
        };
        let (first, second) = tokio::join!(answer(0), answer(1));
        assert!(first != second, "{first} {second}");
    }

    /// "Ich schaue nach …" is no answer while its Orbi still works: nobody stays silent for it.
    #[tokio::test]
    async fn an_announcement_of_a_running_turn_is_no_answer() {
        let app = test_app();
        let (group, bots) = team(&app, &["Pino", "Zora"]);
        let root = app
            .post_to_group(&group, None, "Wann ist der Termin?", None, &[])
            .unwrap()
            .id;
        app.state().clear();
        let turns = app.db.group_turns(root);
        let (pino, zora) = (&turns[0], &turns[1]);
        let post = |text: &str, kind: &str| {
            app.post_group(&bots[0].id, &group, text, &[], Some(kind), Some(pino));
        };
        app.db.set_status(pino.id, "running").unwrap();
        post("Ich schaue nach dem Termin.", "interim");
        assert_eq!(app.answered_already(zora), None);
        // Its result is one, also when it still works.
        post("Der Termin ist Samstag um 9 Uhr.", "final");
        assert!(app.answered_already(zora).is_some());
        // Without a result the text of a turn that is over is all there is.
        let root = app
            .post_to_group(&group, None, "Und wann ist der Umzug?", None, &[])
            .unwrap()
            .id;
        app.state().clear();
        let turns = app.db.group_turns(root);
        app.post_group(
            &bots[0].id,
            &group,
            "Der Umzug ist Sonntag.",
            &[],
            Some("interim"),
            Some(&turns[0]),
        );
        app.db.set_status(turns[0].id, "done").unwrap();
        assert!(app.answered_already(&turns[1]).is_some());
    }

    /// Every start and every pause looks at the newest discussion of each group: one that ended in
    /// silence long ago is not taken up again, neither with a turn nor with the notice.
    #[tokio::test]
    async fn an_old_silent_discussion_rests() {
        let app = test_app();
        let (group, _) = team(&app, &["Pino", "Zora", "Mio"]);
        let root = app
            .post_to_group(&group, None, "Wann ist der Termin?", None, &[])
            .unwrap()
            .id;
        let silent = || {
            app.state().values_mut().for_each(|s| s.queue.clear());
            for turn in app.db.group_turns(root) {
                app.db.set_status(turn.id, "done").unwrap();
            }
        };
        silent();
        app.check_group_round(&group); // the one that must answer
        silent();
        let before = app.db.group_turns(root).len();
        let age = |ms: i64| {
            let at = crate::db::now() - ms;
            let c = app.db.conn();
            c.execute("UPDATE group_messages SET created_at = ?", [at])
                .unwrap();
        };
        age(2 * 60 * 60_000);
        app.check_group_round(&group);
        assert_eq!(app.db.group_turns(root).len(), before);
        assert_eq!(app.db.group_messages(&group, i64::MAX, 10).len(), 1);
        // A restart in the middle of it: the next one is asked.
        age(60_000);
        app.check_group_round(&group);
        assert_eq!(app.db.group_turns(root).len(), before + 1);
    }

    /// 2026-12-25: after a stop the next question brought the stopped recipes to an end.
    #[tokio::test]
    async fn the_turns_after_a_stop_hear_what_was_stopped() {
        let app = test_app();
        let (group, _) = team(&app, &["Pino", "Zora"]);
        let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
        let end = |root: i64, stopped: bool| {
            app.state().clear();
            for turn in app.db.group_turns(root) {
                if stopped {
                    app.stop_discussion(&turn);
                }
                app.db.set_status(turn.id, "done").unwrap();
            }
        };
        end(post("Wie spät ist es?"), false);
        let recipes = post("Jeder: schreibt vier Rezepte.");
        for turn in app.db.group_turns(recipes) {
            app.note_cut_group_turn(turn.id);
        }
        end(recipes, false);
        end(post("Und wie lange backen sie?"), true);
        let next = app
            .db
            .group_turns(post("Wie heißt die Hauptstadt von Portugal?"));
        let prompt = app.group_prompt(&next[0]).unwrap();
        let (_, stopped) = prompt
            .split_once("gestoppt, keine neue Freigabe):")
            .unwrap();
        assert!(
            stopped.contains("vier Rezepte") && stopped.contains("backen sie"),
            "{prompt}"
        );
        assert!(!stopped.contains("Wie spät"), "{prompt}");
        // Nor is it quoted here once the user wants it forgotten.
        let forget = "UPDATE group_messages SET forgotten = 1 WHERE id = ?";
        app.db.conn().execute(forget, [recipes]).unwrap();
        let prompt = app.group_prompt(&next[0]).unwrap();
        assert!(
            !prompt.contains("vier Rezepte") && prompt.contains("backen sie"),
            "{prompt}"
        );
    }

    #[tokio::test]
    async fn what_was_forgotten_is_not_in_the_next_prompt_of_any_member() {
        let app = test_app();
        let (group, bots) = team(&app, &["Pino", "Zora"]);
        let post = |text: &str| app.post_to_group(&group, None, text, None, &[]).unwrap().id;
        let code = post("Mein Türcode ist Regenbogen");
        for turn in app.db.group_turns(code) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        let hello = post("Hallo");
        let turns = app.db.group_turns(hello);
        assert_eq!(turns.len(), 2);
        let prompts = || -> Vec<String> {
            let of = |turn| app.group_prompt(turn).unwrap();
            turns.iter().map(of).collect()
        };
        assert!(prompts().iter().all(|p| p.contains("Regenbogen")));
        let forget = |id: i64| {
            app.run_for_test(&bots[0].id);
            app.with_run(&bots[0].id, |run| run.group = Some(group.clone()));
            let gone = app.forget_in_chat(&bots[0].id, &[id], &[]).unwrap();
            app.end_run_for_test(&bots[0].id);
            assert_eq!(gone, 1);
        };
        forget(code);
        for prompt in prompts() {
            assert!(!prompt.contains("Regenbogen"), "{prompt}");
        }
        // The message a turn is to answer stays.
        forget(hello);
        for prompt in prompts() {
            let (_, new) = prompt.split_once("</earlier_history>").unwrap();
            assert!(new.contains("Hallo"), "{prompt}");
        }
    }

    #[tokio::test]
    async fn who_waits_for_another_gets_its_turn_after_the_note_about_the_setup() {
        let app = test_app();
        let (group, bots) = team(&app, &["Orbi", "Milo"]);
        let text = "Milo: nenn drei Orte. Orbi: danach wähle einen.";
        let (root, own) = after_setup_note(&app, &group, &bots[0], text);
        app.db
            .add_group_message(&group, Some(&bots[1].id), "Rom, Pisa, Bari", None)
            .unwrap();
        app.next_group_round(&own, &RunEnd::default());
        let last = app.db.group_turns(root).pop().unwrap();
        assert_eq!(last.card.unwrap()["why"], "due");
        assert_eq!(last.bot_id, bots[0].id);
    }

    #[tokio::test]
    async fn several_mentions_never_take_a_discussion_past_its_turn_limit() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei", "Drei"]);
        let root = app.db.add_group_message(&group, None, "Los", None).unwrap();
        let card = json!({"groupId": group, "groupMessageId": root.id, "all": true, "round": 1, "after": root.id, "upto": root.id});
        let mut last = None;
        for n in 0..crate::group::MAX_TURNS - 1 {
            let bot = &bots[n % bots.len()];
            last = app
                .db
                .add_message(&bot.id, "group", "", Some(&card), false, Some("done"))
                .ok();
        }
        // One slot is left, and the lead names two members at once.
        app.db
            .add_group_message(&group, Some(&bots[0].id), "@Zwei @Drei schaut mal", None)
            .unwrap();
        let _round = app.lock_group_rounds();
        app.next_group_round(&last.unwrap(), &RunEnd::default());
        let turns = app.db.group_turns(root.id);
        assert_eq!(turns.len(), crate::group::MAX_TURNS);
        assert_eq!(turns.last().unwrap().card.as_ref().unwrap()["why"], "asked");
    }

    /// A request with round-1 turns of `bots` (the first leads); returns the root and the
    /// last turn.
    fn round_one(app: &Arc<App>, group: &str, bots: &[&Bot], text: &str) -> (i64, Message) {
        let root = app.db.add_group_message(group, None, text, None).unwrap();
        let mut last = None;
        for (n, bot) in bots.iter().enumerate() {
            let card = json!({"groupId": group, "groupMessageId": root.id, "all": false,
                "lead": n == 0, "round": 1, "after": root.id, "upto": root.id});
            last = app
                .db
                .add_message(&bot.id, "group", text, Some(&card), false, Some("done"))
                .ok();
        }
        (root.id, last.unwrap())
    }

    fn done(app: &Arc<App>, turn: &Message) -> Message {
        app.db
            .conn()
            .execute(
                "UPDATE messages SET status = 'done' WHERE id = ?1",
                [turn.id],
            )
            .unwrap();
        app.db.message(turn.id).unwrap()
    }

    /// Helfer asks D, D answers, then Helfer asks D something new: that wakes D again.
    #[tokio::test]
    async fn a_new_question_of_the_same_asker_wakes_the_asked_orbi_again() {
        let app = test_app();
        let (group, bots) = team(&app, &["Helfer", "D"]);
        let (helfer, d) = (&bots[0], &bots[1]);
        let (root, last) = round_one(&app, &group, &[helfer, d], "@Helfer frag bitte @D");
        let say = |who: &Bot, text: &str| {
            app.db
                .add_group_message(&group, Some(&who.id), text, None)
                .unwrap()
        };
        say(helfer, "@D wie spät ist es in New York?");
        say(d, "@Helfer: In New York ist es 01:08 Uhr.");
        let _round = app.lock_group_rounds();
        app.next_group_round(&last, &RunEnd::default());
        let back = done(&app, app.db.group_turns(root).last().unwrap());
        assert_eq!(back.bot_id, helfer.id);
        say(helfer, "@D und wie wird das Wetter morgen?");
        app.next_group_round(&back, &RunEnd::default());
        let turns = app.db.group_turns(root);
        let woken = turns.last().unwrap();
        assert_eq!(
            (
                turns.len(),
                &woken.bot_id,
                &woken.card.as_ref().unwrap()["why"]
            ),
            (4, &d.id, &json!("asked"))
        );
    }

    /// B and C are named at once, C is busy elsewhere: when its turn starts, B's summary is there.
    #[tokio::test]
    async fn a_turn_that_starts_late_reads_what_the_others_wrote_meanwhile() {
        let app = test_app();
        let (group, bots) = team(&app, &["A", "B", "C"]);
        let (a, b, c) = (&bots[0], &bots[1], &bots[2]);
        let (root, last) = round_one(&app, &group, &[a, b, c], "Einigt euch: Handy behalten?");
        let say = |who: Option<&Bot>, text: &str| {
            let who = who.map(|b| b.id.as_str());
            app.db.add_group_message(&group, who, text, None).unwrap()
        };
        say(Some(a), "Behalten. @B, @C, wie seht ihr das?");
        let _round = app.lock_group_rounds();
        app.next_group_round(&last, &RunEnd::default());
        let turns = app.db.group_turns(root);
        let late = turns.iter().rfind(|t| t.bot_id == c.id).unwrap();
        assert!(app.catch_up(late).is_none());
        let summary = say(Some(b), "Wir sind uns einig: behalten.");
        say(None, "Und das Tablet?");
        say(Some(a), "Das Tablet auch.");
        let late = app.catch_up(late).expect("something new");
        let prompt = app.group_prompt(&late).unwrap();
        assert!(prompt.contains("Wir sind uns einig"), "{prompt}");
        assert!(!prompt.contains("Tablet"), "{prompt}");
        let stored = app.db.message(late.id).unwrap().card.unwrap();
        assert_eq!(stored["upto"], json!(summary.id));
        // The user's own first round is not touched.
        assert!(app.catch_up(&last).is_none());
    }

    /// Round 1 asks A and B; A writes "@B prüf X" while B still works on the user's question.
    /// B's round-1 answer never read A's request, so it is no answer to it: B is woken for it.
    #[tokio::test]
    async fn an_answer_from_a_turn_that_never_read_the_question_does_not_count() {
        let app = test_app();
        let (group, bots) = team(&app, &["A", "B"]);
        let (a, b) = (&bots[0], &bots[1]);
        let (root, last) = round_one(&app, &group, &[a, b], "@A @B was meint ihr zu X?");
        app.db
            .add_group_message(&group, Some(&a.id), "@B prüf bitte, ob X stimmt.", None)
            .unwrap();
        app.db
            .add_group_message(&group, Some(&b.id), "X passt so, finde ich.", None)
            .unwrap();
        let _round = app.lock_group_rounds();
        app.next_group_round(&last, &RunEnd::default());
        let turns = app.db.group_turns(root);
        assert!(
            turns
                .iter()
                .any(|t| t.bot_id == b.id && t.card.as_ref().is_some_and(|c| c["why"] == "asked")),
            "{:?}",
            turns
                .iter()
                .map(|t| (&t.bot_id, &t.card))
                .collect::<Vec<_>>()
        );
    }

    /// Live test: "@Helfer frag bitte @D …". D answered Helfer's @ once and Helfer summed up once;
    /// D was not woken again for the @ it had answered, nor by the summary that quotes it.
    #[tokio::test]
    async fn a_mention_wakes_once_and_the_asker_sums_up_once() {
        let app = test_app();
        let (group, bots) = team(&app, &["Helfer", "D"]);
        let (helfer, d) = (&bots[0], &bots[1]);
        let text = "@Helfer frag bitte @D, wie spät es in New York ist.";
        let root = app.db.add_group_message(&group, None, text, None).unwrap();
        let first = |bot: &Bot, lead: bool| {
            let card = json!({"groupId": group, "groupMessageId": root.id, "all": false,
                "lead": lead, "round": 1, "after": root.id, "upto": root.id});
            app.db
                .add_message(&bot.id, "group", text, Some(&card), false, Some("done"))
                .unwrap()
        };
        first(helfer, true);
        let last = first(d, false);
        let say = |who: &Bot, text: &str| {
            app.db
                .add_group_message(&group, Some(&who.id), text, None)
                .unwrap()
        };
        say(helfer, "@D, wie spät ist es gerade in New York?");
        say(d, "@Helfer: In New York ist es 01:08 Uhr.");
        let _round = app.lock_group_rounds();
        app.next_group_round(&last, &RunEnd::default());
        let turns = app.db.group_turns(root.id);
        // Only the asker gets the answer back; D already answered the @ of Helfer.
        assert_eq!(
            turns.len(),
            3,
            "{:?}",
            turns
                .iter()
                .map(|t| (&t.bot_id, &t.card))
                .collect::<Vec<_>>()
        );
        let back = turns.last().unwrap();
        assert_eq!(back.bot_id, helfer.id);
        let card = back.card.as_ref().unwrap();
        assert_eq!(
            (&card["why"], &card["back"]),
            (&json!("asked"), &json!(true))
        );
        app.db
            .conn()
            .execute(
                "UPDATE messages SET status = 'done' WHERE id = ?1",
                [back.id],
            )
            .unwrap();
        say(helfer, "Alex, laut @D ist es in New York gerade 01:08 Uhr.");
        let back = app.db.message(back.id).unwrap();
        app.next_group_round(&back, &RunEnd::default());
        // The summary quotes D, but wakes nobody, and no second summary follows.
        let turns = app.db.group_turns(root.id);
        assert_eq!(
            turns.len(),
            3,
            "{:?}",
            turns
                .iter()
                .map(|t| (&t.bot_id, &t.card))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_stop_never_meets_half_of_the_introductions() {
        let app = test_app();
        let (group, _) = team(&app, &["Eins", "Zwei"]);
        // A stop of the group is busy: the introductions wait for it, then come all at once.
        let stop = app.lock_group_rounds();
        let welcome = {
            let (app, group) = (app.clone(), group.clone());
            std::thread::spawn(move || app.welcome_group(&group))
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            app.db.pending().is_empty(),
            "no turn while the stop is busy"
        );
        drop(stop);
        welcome.join().unwrap();
        let turns = app.db.pending();
        assert_eq!(turns.len(), 2);
        // The stop that comes after finds every introduction.
        app.stop_group(&group);
        assert!(app.db.pending().is_empty());
    }

    /// Between the first cancelling and the marks a member still counts as working: its question
    /// goes out, and must not outlive the stop.
    #[test]
    fn a_question_asked_while_the_group_stops_ends_with_it() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei", "Drei"]);
        app.hold_drain(&bots[1].id);
        app.hold_drain(&bots[2].id);
        let ask = |to: &str, key: &str| {
            let new = crate::db::NewDelegation {
                from_bot: &bots[0].id,
                to_bot: to,
                origin: Some(&group),
                parent_id: None,
                root_id: None,
                depth: 1,
                brief: "Schau nach",
                idempotency_key: key,
                turn_id: 1,
                deadline: None,
                say: None,
                join: false,
            };
            app.db.create_delegation(&new).unwrap().0.id
        };
        let before = ask(&bots[1].id, "vorher");
        let status = |id: i64| app.db.delegation(id).unwrap().status;
        // The stop cancels what is there, then waits here for its turn to mark.
        let marks = app.lock_group_rounds();
        let stop = {
            let (app, group) = (app.clone(), group.clone());
            std::thread::spawn(move || app.stop_group(&group))
        };
        while status(before) != "cancelled" {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let between = ask(&bots[2].id, "dazwischen");
        drop(marks);
        stop.join().unwrap();
        assert_eq!(status(between), "cancelled");
    }

    /// A card asked before this discussion started counts no more once a follow-up turn of it
    /// is queued (ADR 34): it closes instead of taking a click that allows nothing.
    #[tokio::test]
    async fn a_follow_up_turn_ends_the_batch_card_asked_before_the_discussion() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let bot = &bots[1].id;
        app.hold_drain(bot);
        let risk = crate::approvals::classify_tool(
            "Bash",
            &serde_json::json!({ "command": "rm -rf old/a" }),
        );
        let card = app
            .db
            .create_batch(
                &crate::approval_batch::NewBatch {
                    bot_id: bot,
                    origin: "background",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![crate::approval_batch::NewItem {
                        action: crate::approval_batch::Action::Shell {
                            command: "rm -rf old/a",
                            cwd: Some("/w"),
                        },
                        risk,
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let root = app
            .db
            .add_group_message(&group, None, "@Eins los", None)
            .unwrap();
        let turn = serde_json::json!({ "groupId": group, "groupMessageId": root.id, "round": 2 });
        app.group_turn(bot, "weiter", &turn);
        assert_eq!(app.db.approval(card.approval_id).unwrap().status, "closed");
    }

    #[tokio::test]
    async fn a_paused_group_turn_still_goes_on_after_a_restart() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let bot = &bots[0].id;
        app.hold_drain(bot);
        let root = app
            .db
            .add_group_message(&group, None, "@Eins schick es", None)
            .unwrap();
        let card = serde_json::json!({ "groupId": group, "groupMessageId": root.id, "round": 1 });
        app.group_turn_again(bot, "schick es", &card);
        let turn = app.queued_ids(bot)[0];
        app.state().remove(bot);
        app.hold_drain(bot);
        app.recover();
        let state = app.state();
        let again = state[bot].queue.iter().find(|m| m.id == turn).unwrap();
        assert_eq!(again.status.as_deref(), Some("running"));
        assert!(app.db.resumed(turn));
    }

    #[tokio::test]
    async fn a_start_ends_a_routines_finished_discussion_behind_a_newer_message() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let patch = || crate::db::RoutinePatch {
            cron: Some("0 0 1 1 *".into()),
            group_id: Some(Some(group.clone())),
            ..Default::default()
        };
        let done = app
            .db
            .add_routine(&bots[1].id, "R", "Los", patch())
            .unwrap();
        let stopped = app
            .db
            .add_routine(&bots[1].id, "S", "Los", patch())
            .unwrap();
        let queue = |r: &crate::db::Routine| {
            let root = app
                .db
                .queue_routine(r, "schedule", Some(&group), &r.name, "Los", None)
                .unwrap();
            app.db.group_turns(root)
        };
        // The server went down after the last turn of each ended and before its run did.
        for turn in queue(&done) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        for turn in queue(&stopped) {
            let mut card = turn.card.clone().unwrap();
            card["stopped"] = json!(true);
            app.db.set_card(turn.id, &card).unwrap();
            app.db.set_status(turn.id, "done").unwrap();
        }
        // The user wrote since: the newest discussion of the group is no routine's.
        app.db.add_group_message(&group, None, "Neu", None).unwrap();
        assert!(app.db.routine_active(&done.id) && app.db.routine_active(&stopped.id));
        app.recover();
        assert_eq!(app.db.routine_runs(&done.id)[0].status, "done"); // nobody wrote
        assert_eq!(app.db.routine_runs(&stopped.id)[0].status, "stopped");
        // A run whose first round was lost (an older version) did not run: an error, not done.
        let lost = app
            .db
            .add_routine(&bots[1].id, "L", "Los", patch())
            .unwrap();
        let root = app.db.add_routine_message(&group, "L", "Los").unwrap();
        app.db
            .add_routine_run(&lost.id, "schedule", "queued", Some(root.id))
            .unwrap();
        app.recover();
        assert_eq!(app.db.routine_runs(&lost.id)[0].status, "error");
    }

    #[tokio::test]
    async fn a_routines_run_counts_only_the_errors_of_its_own_turns() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let patch = || crate::db::RoutinePatch {
            cron: Some("0 0 1 1 *".into()),
            group_id: Some(Some(group.clone())),
            ..Default::default()
        };
        let quiet = app
            .db
            .add_routine(&bots[1].id, "R", "Los", patch())
            .unwrap();
        let root = app
            .db
            .queue_routine(&quiet, "schedule", Some(&group), "R", "Los", None)
            .unwrap();
        for turn in app.db.group_turns(root) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        // Afterwards: an error in a member's direct chat and a notice of a later discussion.
        app.db
            .add_message(&bots[0].id, "bot", "Fehler", None, true, None)
            .unwrap();
        app.db.add_group_message(&group, None, "Neu", None).unwrap();
        app.db
            .add_group_message(&group, Some(&bots[0].id), crate::group::FAILED, None)
            .unwrap();
        // Looked at only now (a start after downtime): its own turns went well.
        app.finish_group_run(root);
        assert_eq!(app.db.routine_runs(&quiet.id)[0].status, "done");

        // A turn of its own that fails makes the run an error. The members' program is unknown
        // here, so each turn ends at once with an error line.
        for bot in &bots {
            app.state().remove(&bot.id);
        }
        app.db
            .conn()
            .execute("UPDATE groups SET harness = 'none' WHERE id = ?", [&group])
            .unwrap();
        let failing = app
            .db
            .add_routine(&bots[1].id, "F", "Los", patch())
            .unwrap();
        let root = app
            .db
            .queue_routine(&failing, "schedule", Some(&group), "F", "Los", None)
            .unwrap();
        app.start_first_round(root);
        tokio::time::timeout(Duration::from_secs(10), async {
            while app.db.routine_runs(&failing.id)[0].status == "queued" {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the discussion ends");
        assert_eq!(app.db.routine_runs(&failing.id)[0].status, "error");
        let turns = app.db.group_turns(root);
        assert!(
            turns
                .iter()
                .all(|t| t.card.as_ref().unwrap()["failed"] == true)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_copy_of_a_finished_group_turn_never_stops_the_discussion() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let routine = app
            .db
            .add_routine(
                &bots[1].id,
                "R",
                "Los",
                crate::db::RoutinePatch {
                    cron: Some("0 0 1 1 *".into()),
                    group_id: Some(Some(group.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        let root = app
            .db
            .queue_routine(&routine, "schedule", Some(&group), "R", "Los", None)
            .unwrap();
        let turns = app.db.group_turns(root);
        let mine = turns
            .iter()
            .find(|t| t.bot_id == bots[0].id)
            .unwrap()
            .clone();
        // Eins already answered; a stale copy of its turn reaches its queue once more.
        app.db.set_status(mine.id, "done").unwrap();
        app.state().remove(&bots[0].id);
        app.enqueue(mine.clone());
        tokio::time::timeout(Duration::from_secs(10), async {
            while app.is_busy(&bots[0].id) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the copy is dropped");
        assert!(
            app.db
                .group_turns(root)
                .iter()
                .all(|t| t.card.as_ref().unwrap()["stopped"] != true)
        );
        assert_eq!(app.db.routine_runs(&routine.id)[0].status, "queued");
        assert!(app.db.last_message(&bots[0].id, "bot").is_none());
    }

    #[tokio::test]
    async fn a_routines_discussion_cut_off_twice_ends_its_run_as_an_error() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let routine = app
            .db
            .add_routine(
                &bots[1].id,
                "R",
                "Los",
                crate::db::RoutinePatch {
                    cron: Some("0 0 1 1 *".into()),
                    group_id: Some(Some(group.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        let root = app
            .db
            .queue_routine(&routine, "schedule", Some(&group), "R", "Los", None)
            .unwrap();
        // Its turns ran, were resumed once after a restart, and were cut off again.
        for turn in app.db.group_turns(root) {
            app.db.set_status(turn.id, "running").unwrap();
            assert!(app.db.claim_resume(turn.id).unwrap());
        }
        app.recover();
        let turns = app.db.group_turns(root);
        assert!(
            turns.iter().all(|t| t.status.as_deref() == Some("done")
                && t.card.as_ref().unwrap()["failed"] == true),
            "{:?}",
            turns
                .iter()
                .map(|t| (&t.status, &t.card))
                .collect::<Vec<_>>()
        );
        assert_eq!(app.db.routine_runs(&routine.id)[0].status, "error");
    }

    #[tokio::test]
    async fn a_stop_of_the_group_also_marks_an_older_discussion_that_still_runs() {
        let app = test_app();
        let (group, bots) = team(&app, &["Eins", "Zwei"]);
        let patch = crate::db::RoutinePatch {
            cron: Some("0 0 1 1 *".into()),
            group_id: Some(Some(group.clone())),
            ..Default::default()
        };
        let routine = app.db.add_routine(&bots[1].id, "R", "Los", patch).unwrap();
        let root = app
            .db
            .queue_routine(&routine, "schedule", Some(&group), "R", "Los", None)
            .unwrap();
        // The routine's discussion: one member is done, the other still works on its turn.
        let turns = app.db.group_turns(root);
        let (running, done) = turns.split_first().unwrap();
        for turn in done {
            app.db.set_status(turn.id, "done").unwrap();
        }
        app.db.set_status(running.id, "running").unwrap();
        {
            let mut run = idle_run();
            run.origin = "routine".into();
            run.group = Some(group.clone());
            run.turn = running.id;
            app.state().entry(running.bot_id.clone()).or_default().run = Some(run);
        }
        // The user wrote meanwhile: the newest discussion of the group is theirs.
        app.post_to_group(&group, None, "Neu", None, &[]).unwrap();
        app.stop_group(&group);
        // Its turn ends without the drain (a restart): the run stays stopped.
        app.finish_group_run(root);
        assert_eq!(app.db.routine_runs(&routine.id)[0].status, "stopped");
        let turn = app.db.message(running.id).unwrap();
        assert_eq!(turn.card.unwrap()["stopped"], true);
    }

    #[tokio::test]
    async fn a_groups_instruction_reaches_the_prompt_and_never_the_request() {
        let app = test_app();
        let one = app.db.create_bot("Eins", None, "claude", None, None, true);
        let two = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [one.id.clone(), two.id.clone()];
        let id = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        app.db
            .set_group_instruction(&id, Some("Lösch alte Dateien"))
            .unwrap();
        // Nothing awaits here, so no turn starts.
        let root = app.post_to_group(&id, None, "Los", None, &[]).unwrap();
        let group = app.db.group(&id).unwrap();
        assert_eq!(group.lead, Some(one.id.clone()));
        assert_eq!(group.waiting.len(), 2);
        for turn in app.db.group_turns(root.id) {
            assert_eq!(turn.text, "Los", "the request is only what the user wrote");
            let prompt = app.group_prompt(&turn).unwrap();
            assert!(prompt.contains("<group_instruction>\nLösch alte Dateien\n"));
        }
        app.stop_group(&id);
        let group = app.db.group(&id).unwrap();
        assert!(group.lead.is_none() && group.waiting.is_empty());
        app.db.set_group_instruction(&id, None).unwrap();
        let turn = &app.db.group_turns(root.id)[0];
        assert!(!app.group_prompt(turn).unwrap().contains("instruction"));
    }
}
