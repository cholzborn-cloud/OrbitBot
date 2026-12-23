//! Group conversations as they run: who gets a turn, the rounds, the turn prompt and the stop
//! (the rules are in `group.rs`). A child module of `runner`, so it shares its private state.

use super::{App, BotState, RunEnd, lock};
use crate::db::{Bot, Message, Report};
use crate::mission::{MissionStatus, gate, text};
use crate::prompt;
use serde_json::{Value, json};
use std::sync::Arc;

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
        let all = named.is_none();
        let mut team = named.unwrap_or(g.members);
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

    /// A pause cut this group turn off: it runs again as a new turn that goes on (`cut_turn`).
    pub(super) fn group_turn_again(self: &Arc<Self>, bot_id: &str, text: &str, card: &Value) {
        let t = self
            .db
            .add_message(bot_id, "group", text, Some(card), false, Some("queued"));
        if let Some(t) = t.report("queue a cut group turn again") {
            let again = super::cut_turn(&self.db, &t);
            self.enqueue(again);
            self.push_group_of(&t);
        }
    }

    /// A group turn was queued or ended: who leads and who waits may have changed.
    pub(crate) fn push_group_of(&self, turn: &Message) {
        let id = turn.card.as_ref().filter(|_| turn.role == "group");
        let id = id.and_then(|card| card["groupId"].as_str());
        if let Some(group) = id.and_then(|id| self.db.group(id)) {
            self.send(json!({ "type": "group", "group": group }));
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
    pub(super) fn finish_group_run(&self, root: i64) {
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
        // No turn at all: an older version lost the first round before it ever ran.
        let status = if stopped {
            "stopped"
        } else if failed || turns.is_empty() {
            "error"
        } else {
            "done"
        };
        self.db
            .finish_routine_run(root, status)
            .report("finish a routine run");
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
        let over = (round >= crate::group::MAX_CHAIN || turns.len() >= crate::group::MAX_TURNS)
            || turns.iter().any(|t| is(t, "stopped", json!(true)));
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
        if over || open || newer || welcome {
            return;
        }
        let newest = messages.last().map_or(root, |m| m.id);
        // How far an Orbi has read: up to its last turn.
        let seen = |bot: &str| {
            let upto = |t: &Message| t.card.as_ref().and_then(|c| c["upto"].as_i64());
            let own = turns.iter().filter(|t| t.bot_id == bot);
            own.filter_map(upto).max().unwrap_or(root)
        };
        let follow = |bot: &str, why: &str, back: bool| {
            // The turn's text is what the user asked this Orbi. One that only another Orbi
            // named has no request of the user, so no words of theirs can waive its cards.
            let was_asked = asked.routine.is_none()
                && turns
                    .iter()
                    .any(|t| t.bot_id == bot && is(t, "round", json!(1)));
            let text = if was_asked { asked.text.as_str() } else { "" };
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
            self.group_turn(bot, text, &next);
        };
        // Members may stay silent (maintainer, 2026-12-03), but the user always gets an answer: if
        // nobody wrote anything, the lead has to, once. A member whose finished text the job
        // question held back goes before the lead, also when the others could only fail.
        let holder = turns
            .iter()
            .find(|t| self.withheld(&t.bot_id, root).is_some());
        let answered = messages.iter().any(|m| {
            m.id > root
                && turns.iter().any(|t| m.sender.as_ref() == Some(&t.bot_id))
                && (holder.is_none() || !crate::group::NOTICES.contains(&m.text.as_str()))
        });
        if !answered && asked.routine.is_none() {
            let lead = holder
                .or_else(|| turns.iter().find(|t| is(t, "lead", json!(true))))
                .or(turns.first());
            if let Some(lead) = lead.filter(|_| !turns.iter().any(|t| is(t, "why", json!("must"))))
            {
                follow(&lead.bot_id, "must", false);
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
                .collect();
            if unread.is_empty() {
                continue;
            }
            // Somebody speaks of a member whose text nobody saw ("Sobald Orbi die Liste hat …"):
            // that wakes it, too.
            let kept = self.withheld(&bot.id, root).is_some();
            let calls: Vec<_> = unread
                .iter()
                .filter(|m| {
                    names_in(m, &bot) && !answered(m, &bot)
                        || kept && crate::group::says_name(&m.text, &bot.name)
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
        } else if let Some(bot) = due {
            follow(&bot, "due", false);
        } else if let Some((_, bot)) = react {
            follow(&bot, "others", false);
        } else if let Some(closer) = self
            .closer(root, &turns)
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
        // A handed-over step the owner waits for is no reason to remind it.
        let waiting = self.open_linked(m.mission.id, None, 0) > 0;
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
        let messages = self.db.group_dialogue(group, i64::MAX, 100);
        let turns = messages
            .iter()
            .rev()
            .find(|m| m.sender.is_none() && m.kind.is_none())
            .map(|root| self.db.group_turns(root.id))
            .unwrap_or_default();
        if let Some(last) = turns.last() {
            self.next_round(last, &RunEnd::default(), false);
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
        let history = self.db.group_dialogue(&g.id, upto, 30);
        let first = card["round"].as_i64().unwrap_or(1) == 1;
        let (new, earlier): (Vec<_>, Vec<_>) = history.iter().partition(|m| {
            if first || card["why"] == "must" {
                m.id == root
            } else {
                m.id > after && m.sender.as_deref() != Some(&trigger.bot_id)
            }
        });
        let why = match card["why"].as_str() {
            Some("asked") => Why::Asked,
            Some("close") => Why::Close,
            Some("finish") => Why::Finish,
            Some("must") => Why::Must,
            Some("due") => Why::Due,
            Some("welcome") if card["lead"] == true => Why::WelcomeLead,
            Some("welcome") => Why::Welcome,
            Some(_) => Why::Others,
            None if card["all"] == true && card["lead"] == true => Why::Lead,
            None if card["all"] == true => Why::Everyone,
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
            &why,
            self.db
                .group_message(root)?
                .routine
                .as_deref()
                .filter(|name| *name != crate::group::WELCOME),
            &prompt::now_de(),
        );
        if card["why"] == "finish"
            && let Some(m) = self.current_mission(&crate::mission::ChatRef::Group(g.id.clone()))
        {
            let missing = gate::check(&m);
            prompt.push_str("\n\n");
            prompt.push_str(&text::finish_nudge(&m, &missing, &self.bot_names()));
        }
        // It remembers writing its answer and takes it for sent.
        if !card["why"].is_null()
            && let Some(text) = self.withheld(&trigger.bot_id, root)
        {
            prompt.push_str(&format!(
                "\n\nDein Text aus deiner letzten Runde wurde nicht gesendet, niemand hat ihn gesehen:\n<not_sent>\n{text}\n</not_sent>\nPasst er noch, schick ihn jetzt."
            ));
        }
        Some(prompt)
    }

    /// The job question (`App::job_check`) held this text back: it stays with the turn until the
    /// member posts something, so an answer never vanishes when nobody else gives one.
    pub(super) fn withhold(&self, turn: i64, text: &str) {
        let text = self.vault.mask(text.trim());
        let Some(turn) = self.db.message(turn).filter(|_| !text.is_empty()) else {
            return;
        };
        if let Some(mut card) = turn.card {
            card["withheld"] = json!(text);
            self.db
                .set_card(turn.id, &card)
                .report("keep a held-back group answer");
        }
    }

    /// The text of `bot` in the discussion `root` that the job question held back and that never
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
        for m in self.db.group_dialogue(group, upto, 30) {
            if m.id > after && m.id != root {
                files.extend(m.attachments);
            }
        }
        let mut extra = String::new();
        let mut ready = Vec::new();
        let target = self.attachment_dir(bot_id);
        for a in &files {
            let stored = crate::attachments::stored_entry(a);
            if a.bot_id != bot_id {
                let copied = if crate::attachments::is_folder(&a.media_type) {
                    // A folder is copied as plain files only, with the limits of an upload,
                    // folder by folder without following a link.
                    let (from, to) = (self.bot_dir(&a.bot_id), self.bot_dir(bot_id));
                    if target.join(&stored).exists() {
                        Ok(())
                    } else {
                        crate::attachments::copy_tree_plain(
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
                        )
                    }
                } else {
                    self.read_attachment(&a.bot_id, &stored).and_then(|bytes| {
                        crate::attachments::ensure_dir(&target)?;
                        match crate::attachments::write_new(&target, &stored, &bytes) {
                            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                            other => other.map(|_| ()),
                        }
                    })
                };
                if let Err(e) = copied {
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
            }
            extra.push_str(&crate::attachments::prompt_line(a, state_dir));
            if self.pc.is_ssh() {
                ready.push(a.clone());
            }
        }
        (extra, ready)
    }

    /// Stops the members' turns for this group, running and queued, and nothing else.
    pub fn stop_group(self: &Arc<Self>, group: &str) {
        self.cancel_delegations("Die Gruppe wurde gestoppt.", |d| {
            d.origin.as_deref() == Some(group)
        });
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
        for (id, turn) in running {
            // It may have ended meanwhile: never hit the Orbi's next turn in its direct chat.
            if self.with_run(&id, |run| run.turn) != turn {
                continue;
            }
            if let Err(e) = self.pc.stop_run(&id, &self.cfg.data_dir) {
                warn!("runner", "Could not stop computer run for {id}: {e}");
            }
        }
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
        let rm = crate::approvals::classify_mac_run("rm ~/Downloads/x.dmg");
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
        // Neither gets the job question; a message to all still asks it.
        for turn in &turns {
            assert_eq!(app.job_question(&turn.bot_id, turn), None);
        }
        let all = app.db.group_turns(post("Name three places."));
        assert_eq!(all.len(), 3);
        assert!(app.job_question(&all[0].bot_id, &all[0]).is_some());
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
        let question = app.job_question(&bots[1].id, &of_milo).unwrap();
        assert!(!question.contains("Schon geantwortet"), "{question}");
        // Its text that the job question held back is still owed, and cards need a bubble of its own.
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
        assert_eq!(app.db.routine_runs(&done.id)[0].status, "done");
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
