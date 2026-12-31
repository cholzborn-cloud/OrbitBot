//! Missions inside runs (step 6 phase 2): which mission a turn belongs to, plan and step moves
//! for `botctl plan/step/finish`, the delegation links and the mission part of the turn prompt.
//! A child module of `runner`, so it shares its private state.

use super::{App, lock};
use crate::db::{Bot, Message, Report, TaskNote};
use crate::mission::Lang;
use crate::mission::spec::{self, DelegationEnd, StepEffect};
use crate::mission::view::{self, MissionView};
use crate::mission::{
    ChatRef, EventKind, MissionError, MissionId, MissionStatus, MissionWithSteps, NewMission,
    NewStep, Owner, PlanChange, Proof, Step, StepStatus, gate, text,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A mission with no change for this long and no open linked delegation is cancelled on lookup.
pub const MISSION_STALE_MS: i64 = 12 * 3_600_000;

/// A finished mission without a report gets one without text after this long (D3).
pub(crate) const REPORT_GRACE_MS: i64 = 10 * 60_000;

/// What a run knows about its turn, copied out of the run state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionTurn {
    pub chat: ChatRef,
    /// The id for the idempotent creation of a mission (E1).
    pub order: Option<i64>,
    /// The request text of the turn.
    pub request: String,
}

/// A delegation tied to a step, with the frame to append to its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepLink {
    pub mission: MissionId,
    pub position: i64,
    pub frame: String,
}

/// Options of `App::ask`.
#[derive(Debug, Clone)]
pub struct AskOptions {
    pub wait: Duration,
    pub fresh: bool,
    pub link: Option<StepLink>,
    /// One sentence for the user's handoff line (`--say`); masked and cut to 200 characters by `ask`.
    pub say: Option<String>,
}

/// `botctl plan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRequest {
    pub title: Option<String>,
    pub goal: String,
    pub done_when: String,
    pub steps: Vec<NewStep>,
    pub revise: Option<String>,
    pub new: bool,
}

/// `botctl step <action>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepAction {
    Start,
    Done(Option<Proof>),
    Fail(String),
    Skip(String),
}

/// `botctl finish`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed(String),
    Cancelled(String),
}

/// Why a mission call failed.
#[derive(Debug, Clone)]
pub enum MissionCallError {
    /// `[agent]` turns have no mission of their own (403).
    NotHere,
    NoMission,
    /// No turn of this Orbi is running, so there is no chat to plan in.
    NoRun,
    NoPlan,
    PlanExists {
        id: MissionId,
        revision: i64,
    },
    DoneWhenRequired,
    Store(MissionError),
}

impl From<MissionError> for MissionCallError {
    fn from(error: MissionError) -> Self {
        Self::Store(error)
    }
}

/// What a mission call needs from the run, copied out under the lock.
pub(crate) struct RunFacts {
    pub(crate) group: Option<String>,
    pub(crate) turn: i64,
    pub(crate) serving: Option<i64>,
    pub(crate) followup: Option<i64>,
    pub(crate) continues: Option<i64>,
    pub(crate) request: String,
}

/// The title of a mission made from a request text; never empty.
fn title_of(request: &str) -> String {
    let title = text::title_from_request(request);
    if title.trim().is_empty() {
        "Auftrag".to_string()
    } else {
        title
    }
}

/// German name of a step status given as its stored text.
fn status_de(stored: &str) -> &'static str {
    stored
        .parse::<StepStatus>()
        .map_or("in einem anderen Zustand", text::step_status_de)
}

impl App {
    pub(crate) fn run_facts(&self, bot_id: &str) -> Option<RunFacts> {
        let state = self.state();
        let run = state.get(bot_id)?.run.as_ref()?;
        Some(RunFacts {
            group: run.group.clone(),
            turn: run.turn,
            serving: run.serving,
            followup: run.followup,
            continues: run.continues,
            request: run.request.clone(),
        })
    }

    /// The id for the idempotent creation of a mission (E1).
    pub(crate) fn order_of(&self, facts: &RunFacts) -> Option<i64> {
        if facts.group.is_some()
            && let Some(id) = self
                .db
                .message(facts.turn)
                .filter(|m| m.role == "group")
                .and_then(|m| m.card.as_ref()?["groupMessageId"].as_i64())
        {
            return Some(id);
        }
        facts
            .continues
            .or_else(|| {
                facts
                    .followup
                    .and_then(|id| self.db.delegation(id))
                    .map(|d| d.turn_id)
            })
            .or((facts.turn > 0).then_some(facts.turn))
    }

    /// The mission fields of the running turn of `bot_id`; `None` while it serves a delegation
    /// (`serving`) or has no run. Reads the run under the lock, the database after it.
    pub(crate) fn mission_turn(&self, bot_id: &str) -> Option<MissionTurn> {
        let facts = self.run_facts(bot_id).filter(|f| f.serving.is_none())?;
        let order = self.order_of(&facts);
        let chat = match facts.group {
            Some(group) => ChatRef::Group(group),
            None => ChatRef::Direct(bot_id.to_string()),
        };
        Some(MissionTurn {
            chat,
            order,
            request: facts.request,
        })
    }

    /// How many open delegations are tied to this mission (to one step with `position`).
    pub(crate) fn open_linked(
        &self,
        mission: MissionId,
        position: Option<i64>,
        except: i64,
    ) -> usize {
        self.db
            .open_delegations()
            .into_iter()
            .filter(|d| d.id != except)
            .filter_map(|d| self.db.mission_of_delegation(d.id))
            .filter(|(id, at)| *id == mission && position.is_none_or(|p| p == *at))
            .count()
    }

    pub(crate) fn stop_plan(&self, chat: &ChatRef) {
        if let Some(active) = self.current_mission(chat) {
            let id = active.mission.id;
            match self.mission_write(id, |db| {
                db.set_mission_status(id, MissionStatus::Cancelled, Some("Vom Nutzer gestoppt."))
            }) {
                // Like every other end of a plan: the next turn must not find the stopped plan in
                // the mirrored task note.
                Ok(_) => {
                    self.clear_mirrored_note(&active, "clear the task note of a stopped mission")
                }
                Err(e) => warn!("mission", "Could not stop mission {id}: {e}"),
            }
        }
    }

    /// `stop_plan` after a stop in the chat of `bot_id`: a plan with a handoff that goes on belongs
    /// to an earlier job and goes on with it.
    pub(crate) fn stop_plan_of_job(&self, bot_id: &str) {
        let chat = ChatRef::Direct(bot_id.to_owned());
        let goes_on = self
            .current_mission(&chat)
            .is_some_and(|m| self.open_linked(m.mission.id, None, 0) > 0);
        if !goes_on {
            self.stop_plan(&chat);
        }
    }

    /// After an Orbi was deleted: a plan of this group whose owner is gone ends, unless a member
    /// still works there and may end it. It would keep the group from being cleared for hours.
    pub(crate) fn stop_orphaned_plan(&self, group: &str) {
        let _one_at_a_time = self.lock_group_rounds();
        let chat = ChatRef::Group(group.to_owned());
        let orphaned = self.current_mission(&chat).is_some_and(|m| {
            self.db.bot(&m.mission.owner).is_none()
                && !self.group_busy(group)
                && !self.db.group_turn_open(group)
                && self.open_linked(m.mission.id, None, 0) == 0
        });
        if orphaned {
            self.stop_plan(&chat);
        }
    }

    /// Drops the task note that `mirror_note` wrote for this mission (direct chats with a plan);
    /// a note of a chat without a plan is the Orbi's own and stays.
    fn clear_mirrored_note(&self, m: &MissionWithSteps, what: &str) {
        if let ChatRef::Direct(bot) = &m.mission.chat
            && m.mission.revision >= 1
        {
            self.db.clear_task_note(bot).report(what);
        }
    }

    /// Whether an open mission keeps this chat from being cleared: a plan, or a handoff that still
    /// runs. What is left of a plain ask is bookkeeping the user never sees and cannot stop.
    pub(crate) fn blocks_clearing(&self, chat: &ChatRef) -> bool {
        self.current_mission(chat)
            .is_some_and(|m| m.mission.revision >= 1 || self.open_linked(m.mission.id, None, 0) > 0)
    }

    /// The open mission of a chat, if any. One that did not change for 12 hours and waits for no
    /// delegation is cancelled here (E2). A wait for the Mac has its own, longer limit: when it runs
    /// out, `drop_stale_mac_waiters` sets the mission back to running and the 12 hours start anew.
    pub(crate) fn current_mission(&self, chat: &ChatRef) -> Option<MissionWithSteps> {
        let m = self
            .db
            .latest_mission(chat)
            .filter(|m| !m.mission.status.is_terminal())?;
        let idle = crate::db::now() - m.mission.updated_at;
        if idle >= MISSION_STALE_MS
            && m.mission.status != MissionStatus::WaitingMac
            && self.open_linked(m.mission.id, None, 0) == 0
        {
            match self.mission_write(m.mission.id, |db| {
                db.set_mission_status(
                    m.mission.id,
                    MissionStatus::Cancelled,
                    Some("Über 12 Stunden ohne Änderung."),
                )
            }) {
                Ok(_) => {
                    // The mirrored note must not bring the dead plan back after a restart.
                    self.clear_mirrored_note(&m, "clear the task note of a stale mission");
                    return None;
                }
                Err(error) => warn!("mission", "Could not cancel a stale mission: {error}"),
            }
        }
        Some(m)
    }

    /// The open mission of the running turn. `Err(NotHere)` in `[agent]` turns.
    pub(crate) fn turn_mission(
        &self,
        bot_id: &str,
    ) -> Result<Option<MissionWithSteps>, MissionCallError> {
        let Some(facts) = self.run_facts(bot_id) else {
            return Ok(None);
        };
        if facts.serving.is_some() {
            return Err(MissionCallError::NotHere);
        }
        Ok(self
            .mission_turn(bot_id)
            .and_then(|turn| self.current_mission(&turn.chat)))
    }

    fn open_turn_mission(&self, bot_id: &str) -> Result<MissionWithSteps, MissionCallError> {
        self.turn_mission(bot_id)?
            .ok_or(MissionCallError::NoMission)
    }

    /// Creates a mission. When its id (`origin_message`) belongs to one that ended already, the
    /// new one starts without it (E1).
    fn create_fresh(&self, mut new: NewMission) -> Result<MissionWithSteps, MissionCallError> {
        let made = self.mission_create(&new)?;
        if !made.mission.status.is_terminal() {
            return Ok(made);
        }
        new.origin_message = None;
        Ok(self.mission_create(&new)?)
    }

    /// Writes the task note from the plan (E3): direct chats, plans only, never through the
    /// run's own note.
    fn mirror_note(&self, m: &MissionWithSteps) {
        let ChatRef::Direct(bot) = &m.mission.chat else {
            return;
        };
        if m.mission.revision < 1 || m.mission.status.is_terminal() {
            return;
        }
        let (goal, done, next) = text::note_fields(m);
        let revision = self.db.task_note(bot).map_or(0, |note| note.revision) + 1;
        let note = TaskNote {
            goal: self.vault.mask(&goal),
            done: self.vault.mask(&done),
            next: self.vault.mask(&next),
            revision,
            updated_at: crate::db::now(),
        };
        if let Some(order) = m.mission.origin_message {
            self.claim_note(bot, order);
        }
        self.db
            .put_task_note(bot, &note)
            .report("mirror the plan into the task note");
    }

    fn reread(&self, id: MissionId, fallback: MissionWithSteps) -> MissionWithSteps {
        self.db.mission(id).unwrap_or(fallback)
    }

    /// `botctl plan`: creates or revises the plan of the open mission.
    pub(crate) fn plan_mission(
        &self,
        bot_id: &str,
        request: PlanRequest,
    ) -> Result<MissionWithSteps, MissionCallError> {
        let facts = self.run_facts(bot_id).ok_or(MissionCallError::NoRun)?;
        if facts.serving.is_some() {
            return Err(MissionCallError::NotHere);
        }
        let order = self.order_of(&facts);
        let chat = match facts.group {
            Some(group) => ChatRef::Group(group),
            None => ChatRef::Direct(bot_id.to_string()),
        };
        let mut existing = self.current_mission(&chat);
        let given_title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let fresh_title = || given_title.map_or_else(|| title_of(&request.goal), str::to_string);
        let done_when = request.done_when.trim();
        if request.new && existing.is_some() {
            // Check the new plan first: an invalid one must not end the old mission.
            if done_when.is_empty() {
                return Err(MissionCallError::DoneWhenRequired);
            }
            self.db.check_plan_input(&fresh_title(), &request.steps)?;
        }
        if request.new
            && let Some(old) = existing.take()
        {
            self.mission_write(old.mission.id, |db| {
                db.set_mission_status(
                    old.mission.id,
                    MissionStatus::Cancelled,
                    Some("Durch einen neuen Plan ersetzt."),
                )
            })?;
            self.clear_mirrored_note(&old, "clear the task note of a replaced mission");
        }
        let planned = match existing {
            None => {
                if done_when.is_empty() {
                    return Err(MissionCallError::DoneWhenRequired);
                }
                let title = fresh_title();
                let goal = match request.goal.trim() {
                    "" => title.clone(),
                    goal => goal.to_string(),
                };
                let chat_order = if request.new { None } else { order };
                let made = self.create_fresh(NewMission {
                    chat,
                    owner: bot_id.to_string(),
                    title,
                    goal: goal.clone(),
                    done_when: done_when.to_string(),
                    origin_message: chat_order,
                    status: MissionStatus::Running,
                    steps: request.steps.clone(),
                })?;
                if made.mission.revision == 0 {
                    // One step with the title of the mission still is a plan.
                    self.mission_write(made.mission.id, |db| {
                        db.set_plan(
                            made.mission.id,
                            0,
                            &PlanChange {
                                goal,
                                done_when: done_when.to_string(),
                                steps: request.steps,
                                reason: None,
                            },
                        )
                    })?
                } else {
                    made
                }
            }
            Some(open) if open.mission.revision == 0 => {
                if done_when.is_empty() {
                    return Err(MissionCallError::DoneWhenRequired);
                }
                let goal = match request.goal.trim() {
                    "" => open.mission.goal.clone(),
                    goal => goal.to_string(),
                };
                // The minimal mission carries the title of an earlier request; the plan names it.
                let title = given_title
                    .map(str::to_string)
                    .or_else(|| (!request.goal.trim().is_empty()).then(|| title_of(&request.goal)));
                self.mission_write(open.mission.id, |db| {
                    db.set_plan_titled(
                        open.mission.id,
                        0,
                        &PlanChange {
                            goal,
                            done_when: done_when.to_string(),
                            steps: request.steps,
                            reason: None,
                        },
                        title.as_deref(),
                    )
                })?
            }
            Some(open) => {
                let Some(reason) = request.revise else {
                    return Err(MissionCallError::PlanExists {
                        id: open.mission.id,
                        revision: open.mission.revision,
                    });
                };
                let keep = |new: &str, old: &str| match new.trim() {
                    "" => old.to_string(),
                    new => new.to_string(),
                };
                self.mission_write(open.mission.id, |db| {
                    db.set_plan(
                        open.mission.id,
                        open.mission.revision,
                        &PlanChange {
                            goal: keep(&request.goal, &open.mission.goal),
                            done_when: keep(&request.done_when, &open.mission.done_when),
                            steps: request.steps,
                            reason: Some(reason),
                        },
                    )
                })?
            }
        };
        if planned.mission.origin_message.is_none()
            && let ChatRef::Direct(bot) = &planned.mission.chat
            && let Some(order) = order
        {
            self.claim_note(bot, order);
        }
        self.mirror_note(&planned);
        Ok(planned)
    }

    /// `botctl step add`.
    pub(crate) fn add_mission_step(
        &self,
        bot_id: &str,
        step: NewStep,
    ) -> Result<(MissionWithSteps, Step), MissionCallError> {
        let open = self.open_turn_mission(bot_id)?;
        if open.mission.revision == 0 {
            return Err(MissionCallError::NoPlan);
        }
        let added =
            self.mission_write(open.mission.id, |db| db.add_step(open.mission.id, &step))?;
        let m = self.reread(open.mission.id, open);
        self.mirror_note(&m);
        Ok((m, added))
    }

    /// `botctl step start|done|fail|skip N`.
    pub(crate) fn move_mission_step(
        &self,
        bot_id: &str,
        position: i64,
        action: StepAction,
    ) -> Result<(MissionWithSteps, Step), MissionCallError> {
        let open = self.open_turn_mission(bot_id)?;
        let id = open.mission.id;
        let step = match action {
            StepAction::Start => self.mission_write(id, |db| db.start_step(id, position))?,
            StepAction::Done(proof) => {
                self.mission_write(id, |db| db.finish_step(id, position, proof.as_ref()))?
            }
            StepAction::Fail(reason) => {
                self.mission_write(id, |db| db.fail_step(id, position, &reason))?
            }
            StepAction::Skip(reason) => {
                self.mission_write(id, |db| db.skip_step(id, position, &reason))?
            }
        };
        let m = self.reread(id, open);
        self.mirror_note(&m);
        Ok((m, step))
    }

    /// Closes a mission as done, also one that a wait for the Mac holds: that wait belongs to the
    /// Orbi and may be for other work, so it stays.
    fn close_done(&self, id: MissionId, reason: Option<&str>) -> Result<(), MissionError> {
        self.mission_write(id, |db| {
            let held = db
                .mission(id)
                .is_some_and(|m| m.mission.status == MissionStatus::WaitingMac);
            if held {
                db.set_mission_status(id, MissionStatus::Running, None)?;
            }
            db.close_mission_done(id, reason).map(|_| ())
        })
    }

    /// `botctl finish`.
    pub(crate) fn end_mission(
        &self,
        bot_id: &str,
        outcome: Outcome,
    ) -> Result<MissionWithSteps, MissionCallError> {
        let open = self.open_turn_mission(bot_id)?;
        let id = open.mission.id;
        // A refused finish changes nothing, the promised wake-up included.
        if outcome == Outcome::Done {
            let missing = gate::check(&open);
            if !missing.is_empty() {
                return Err(MissionError::GateOpen(missing).into());
            }
        }
        // Closing ends the wait for the Mac. Only a direct chat has one: a group must not end it.
        if matches!(open.mission.chat, ChatRef::Direct(_)) {
            self.forget_mac_wait(bot_id);
        }
        self.reconcile_mission_hold(bot_id);
        match outcome {
            Outcome::Done => self.close_done(id, None)?,
            Outcome::Failed(reason) => {
                self.mission_write(id, |db| {
                    db.set_mission_status(id, MissionStatus::Failed, Some(&reason))
                })?;
            }
            Outcome::Cancelled(reason) => {
                self.mission_write(id, |db| {
                    db.set_mission_status(id, MissionStatus::Cancelled, Some(&reason))
                })?;
            }
        }
        self.clear_mirrored_note(&open, "clear the task note of a finished mission");
        Ok(self.reread(id, open))
    }

    /// The step a `botctl ask` should be tied to (E7), with its frame; creates the minimal
    /// mission when none is open (E1).
    pub(crate) fn step_for_ask(
        &self,
        from: &Bot,
        to: &Bot,
        step: Option<i64>,
    ) -> Result<Option<StepLink>, MissionCallError> {
        let Some(facts) = self.run_facts(&from.id) else {
            return Ok(None);
        };
        if facts.serving.is_some() {
            return if step.is_some() {
                Err(MissionCallError::NotHere)
            } else {
                Ok(None)
            };
        }
        let order = self.order_of(&facts);
        let chat = match facts.group {
            Some(group) => ChatRef::Group(group),
            None => ChatRef::Direct(from.id.clone()),
        };
        let open = match self.current_mission(&chat) {
            Some(open) => open,
            None => {
                if step.is_some() {
                    return Err(MissionCallError::NoMission);
                }
                self.create_fresh(NewMission::minimal(
                    chat,
                    from.id.clone(),
                    title_of(&facts.request),
                    order,
                ))?
            }
        };
        let open_steps = || {
            open.active_steps()
                .filter(|s| !s.status.is_closed())
                .collect::<Vec<_>>()
        };
        let chosen = match step {
            Some(position) => {
                let found = open
                    .active_steps()
                    .find(|s| s.position == position)
                    .ok_or(MissionError::NotFound)?;
                if found.status.is_closed() {
                    return Err(MissionError::WrongState {
                        current: found.status.as_str(),
                        wanted: "delegation_linked",
                    }
                    .into());
                }
                Some(found)
            }
            None if open.mission.revision == 0 => open_steps().into_iter().next(),
            None => {
                let mine: Vec<&Step> = open_steps()
                    .into_iter()
                    .filter(|s| s.owner == Some(Owner::Orbi(to.id.clone())))
                    .collect();
                match mine.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                }
            }
        };
        // A plain ask keeps its text, key and join as before; only a plan adds the frame.
        Ok(chosen.map(|chosen| StepLink {
            mission: open.mission.id,
            position: chosen.position,
            frame: if open.mission.revision >= 1 {
                text::delegation_frame(&open, chosen)
            } else {
                String::new()
            },
        }))
    }

    /// Applies the end of a delegation to its step, exactly once (E5). Called by the code that
    /// moved the delegation out of its open states.
    pub(crate) fn step_after_delegation(&self, delegation_id: i64) {
        let Some((mission_id, position)) = self.db.mission_of_delegation(delegation_id) else {
            return;
        };
        let Some(d) = self.db.delegation(delegation_id).filter(|d| !d.is_open()) else {
            return;
        };
        let Some(m) = self
            .db
            .mission(mission_id)
            .filter(|m| !m.mission.status.is_terminal())
        else {
            return;
        };
        let Some(step) = m.steps.iter().find(|s| s.position == position).cloned() else {
            return;
        };
        let note = |text: &str| {
            if let Err(error) = self.mission_write(mission_id, |db| {
                db.add_mission_note_for(mission_id, Some(position), text, Some(delegation_id))
            }) {
                warn!("mission", "Could not write a mission note: {error}");
            }
        };
        if step.revised_out.is_some() {
            note(&format!(
                "Übergabe #{delegation_id} ist beendet, aber Schritt {position} wurde durch einen neuen Plan ersetzt."
            ));
            return;
        }
        let to_name = self
            .db
            .bot(&d.to_bot)
            .map_or_else(|| d.to_bot.clone(), |b| b.name);
        let end = DelegationEnd {
            id: delegation_id,
            status: &d.status,
            reply: d.reply.as_deref().unwrap_or(""),
            to_name: &to_name,
            open_siblings: self.open_linked(mission_id, Some(position), delegation_id),
            now: crate::db::now(),
        };
        // A plain ask (a mission without a plan) carries no answer format: any answer ends its
        // step, unless the answer itself says it is partial or blocked.
        let plain_answer = m.mission.revision == 0
            && d.status == "answered"
            && end.open_siblings == 0
            && !end.reply.trim().is_empty()
            && !crate::mission::contract::parse(end.reply).explicit;
        let effect = if plain_answer {
            StepEffect::Finish(Proof {
                kind: crate::mission::ProofKind::Delegation,
                value: delegation_id.to_string(),
                status: Some(crate::mission::ContractStatus::Done),
                at: end.now,
            })
        } else {
            spec::answer_effect(&step, &end)
        };
        self.apply_effect(&m, &step, delegation_id, effect);
        if let Some(after) = self
            .db
            .mission(mission_id)
            .filter(|m| !m.mission.status.is_terminal())
        {
            self.mirror_note(&after);
        }
        // The lane of the handover changed too, whatever happened to the step.
        self.push_mission(mission_id, None);
    }

    /// Writes what a delegation end means for its step; a move the step no longer allows
    /// becomes a note instead.
    fn apply_effect(
        &self,
        m: &MissionWithSteps,
        step: &Step,
        delegation_id: i64,
        effect: StepEffect,
    ) {
        let (id, position) = (m.mission.id, step.position);
        let (what, moved) = match effect {
            StepEffect::Note(text) => {
                self.note_end(id, position, delegation_id, &text);
                return;
            }
            StepEffect::Finish(proof) => {
                if step.status == StepStatus::Failed {
                    // A failed step is started again before it can be done.
                    let _ = self.mission_write(id, |db| db.start_step(id, position));
                }
                (
                    "fertig.".to_string(),
                    self.mission_write(id, |db| {
                        db.finish_step_for(id, position, Some(&proof), Some(delegation_id))
                    }),
                )
            }
            StepEffect::Block(reason) => {
                let moved = self.mission_write(id, |db| {
                    db.block_step_for(id, position, &reason, Some(delegation_id))
                });
                (reason, moved)
            }
        };
        let Err(error) = moved else {
            return;
        };
        let why = match error {
            MissionError::WrongState { current, .. } => {
                format!("er ist schon {}", status_de(current))
            }
            _ => "das hat gerade nicht geklappt".to_string(),
        };
        let note = format!(
            "Übergabe #{delegation_id} ist beendet: {what} Schritt {position} ließ sich nicht mehr ändern ({why})."
        );
        self.note_end(id, position, delegation_id, &note);
    }

    /// A note about the end of a delegation; it names the delegation, so recovery knows the end
    /// was handled.
    fn note_end(&self, id: MissionId, position: i64, delegation_id: i64, text: &str) {
        if let Err(error) = self.mission_write(id, |db| {
            db.add_mission_note_for(id, Some(position), text, Some(delegation_id))
        }) {
            warn!("mission", "Could not write a mission note: {error}");
        }
    }

    /// After a restart: ends of delegations whose step effect did not happen (the server stopped in
    /// between) are applied now. An end counts as handled once an event names its delegation.
    pub(crate) fn recover_step_effects(&self, report_grace_ms: i64) {
        for id in self.db.delegation_ends_to_apply() {
            self.step_after_delegation(id);
        }
        self.recover_reports(report_grace_ms);
    }

    /// A mission that ended without a saved report (the server stopped before its owner's turn
    /// ended, or the end came in a turn of another chat) gets one without text once it is old
    /// enough (D3). A start passes no wait (no turn is open then); the sweep passes the grace.
    pub(crate) fn recover_reports(&self, report_grace_ms: i64) {
        for id in self
            .db
            .reports_to_recover(crate::db::now() - report_grace_ms)
        {
            self.save_report(id, None, crate::db::now());
        }
    }

    /// A delegation of a mission started working: pushes the mission, so the lane of the Orbi
    /// that took it up turns from waiting to working. Nothing for a plain delegation.
    pub(crate) fn push_mission_of_delegation(&self, delegation_id: i64) {
        if let Some((mission_id, _)) = self.db.mission_of_delegation(delegation_id) {
            self.push_mission(mission_id, None);
        }
    }

    /// The step line of a delegation that is tied to a step, if any.
    pub(crate) fn step_line_of_delegation(&self, delegation_id: i64) -> Option<String> {
        let (mission_id, position) = self.db.mission_of_delegation(delegation_id)?;
        // Plain asks (no plan) keep the delivery text they always had (ADR 14).
        let m = self
            .db
            .mission(mission_id)
            .filter(|m| m.mission.revision >= 1)?;
        let step = m.steps.iter().find(|s| s.position == position)?;
        Some(text::step_line(step))
    }

    /// The mission block to add to the turn prompt; empty when there is none to show.
    pub(crate) fn mission_prompt(
        &self,
        bot_id: &str,
        group: Option<&str>,
        serving: Option<i64>,
    ) -> String {
        if serving.is_some() {
            return String::new();
        }
        let chat = match group {
            Some(group) => ChatRef::Group(group.to_string()),
            None => ChatRef::Direct(bot_id.to_string()),
        };
        match self
            .current_mission(&chat)
            .filter(|m| m.mission.revision >= 1)
        {
            Some(m) => text::prompt_section(&m, &self.bot_names(), crate::db::now()),
            None => String::new(),
        }
    }

    /// The chat whose mission the turn of `msg` belongs to.
    fn mission_chat_of(&self, bot_id: &str, msg: &Message) -> ChatRef {
        let group = match msg.role.as_str() {
            "group" => msg
                .card
                .as_ref()
                .and_then(|c| c["groupId"].as_str().map(String::from)),
            "reply" => self
                .db
                .delegation_for_reply(msg.id)
                .and_then(|d| d.origin)
                .filter(|g| self.db.group(g).is_some()),
            _ => None,
        };
        match group {
            Some(group) => ChatRef::Group(group),
            None => ChatRef::Direct(bot_id.to_string()),
        }
    }

    /// Whether a turn waits whose end looks at the plan of `chat` again. A turn for another Orbi,
    /// for another chat or of a check-in never does: the plan would be left lying.
    fn looked_at_later(&self, bot_id: &str, chat: &ChatRef) -> bool {
        let queued: Vec<Message> = self
            .state()
            .get(bot_id)
            .map(|s| s.queue.iter().cloned().collect())
            .unwrap_or_default();
        queued.iter().any(|m| {
            m.role != "peer"
                && !m.status_ask
                && self.mission_chat_of(bot_id, m) == *chat
                && !self.db.in_nudge(m.id)
        })
    }

    /// End of a turn of the owner: closes a minimal mission when its work is done (E6).
    pub(crate) fn mission_after_turn(
        self: &Arc<Self>,
        bot_id: &str,
        msg: &Message,
        serving: Option<i64>,
        ended_well: bool,
        // The time the turn started: the closing words of the owner are newer than this.
        started_at: i64,
    ) {
        // A check-in only asked about the plan: nothing goes on because of it (ADR 40).
        if serving.is_some() || self.db.in_nudge(msg.id) {
            return;
        }
        let chat = self.mission_chat_of(bot_id, msg);
        // Also a turn that did not end well saves the report of a mission it ended (D3).
        self.report_after_turn(bot_id, &chat, started_at);
        if !ended_well {
            return;
        }
        let Some(m) = self.current_mission(&chat) else {
            return;
        };
        let id = m.mission.id;
        if m.mission.owner == bot_id && m.mission.revision >= 1 {
            self.remind_of_open_plan(bot_id, msg, &chat);
            return;
        }
        if m.mission.owner != bot_id || m.mission.revision != 0 || self.open_linked(id, None, 0) > 0
        {
            return;
        }
        if gate::check(&m).is_empty() {
            let reason = "Vom Server abgeschlossen: die Übergabe ist erledigt.";
            if let Err(error) = self.close_done(id, Some(reason)) {
                warn!("mission", "Could not close a mission: {error}");
            }
            return;
        }
        let linked = self
            .db
            .mission_events(id, 0)
            .iter()
            .any(|e| e.kind == EventKind::DelegationLinked);
        if !linked
            && let Err(error) = self.mission_write(id, |db| {
                db.set_mission_status(id, MissionStatus::Cancelled, Some("Ohne Übergabe beendet."))
            })
        {
            warn!("mission", "Could not cancel a mission: {error}");
        }
    }

    /// A turn of the owner of a plan in a direct chat ended well, yet the plan is open and the
    /// Orbi waits for nothing: queue a reminder with what the gate misses (never a new approval:
    /// the origin stays "event" and the card names the order, like a continuation).
    fn remind_of_open_plan(self: &Arc<Self>, bot_id: &str, msg: &Message, chat: &ChatRef) {
        if matches!(chat, ChatRef::Group(_)) {
            return;
        }
        // A turn for another Orbi (`peer`) works on that Orbi's job, not on this plan. Every
        // other turn (the user's words, a card answer, a delegation's answer, an event) may leave
        // the plan lying open.
        if msg.role == "peer" || msg.status_ask {
            return;
        }
        self.reconcile_mission_hold(bot_id);
        let Some(m) = self
            .current_mission(chat)
            .filter(|m| m.mission.status == MissionStatus::Running)
        else {
            return;
        };
        // The order of the plan, never a routine that ran in between.
        let order = m.mission.origin_message;
        let missing = gate::check(&m);
        let waits = self
            .db
            .open_delegations()
            .iter()
            .any(|d| d.from_bot == bot_id)
            || self.db.asked_since(bot_id, msg.id)
            // An older card still waits, unless it is from before the plan.
            || self.db.open_question(bot_id, m.mission.created_at)
            || self.waits_for_user(bot_id)
            || m.next_is_users()
            || self.looked_at_later(bot_id, chat);
        // An empty gate still reminds: every step is resolved, but `botctl finish` is missing.
        if waits || !self.finish_nudge_due(&m) {
            return;
        }
        let id = m.mission.id;
        let text = text::finish_nudge(&m, &missing, &self.bot_names());
        // The order is quoted again as a reminder, never as a new permission.
        let card = match order {
            Some(order) => json!({ "continues": order, "finishCheck": id }),
            None => json!({ "finishCheck": id }),
        };
        if let Some(reminder) = self
            .db
            .add_message(bot_id, "event", &text, Some(&card), false, Some("queued"))
            .report("queue a finish reminder")
        {
            self.db
                .outside_of_mission(reminder.id, id)
                .report("keep where a mission came from");
            self.note_finish_nudge(id);
            self.push_message(&reminder);
            self.enqueue(reminder);
        }
    }

    /// An approval of this Orbi is pending or a handoff card waits for the user.
    pub(crate) fn waits_for_user(&self, bot_id: &str) -> bool {
        self.waits_for_user_since(bot_id, 0)
    }

    /// The same, only for cards below message `after`: an older one has nothing to do with it.
    pub(crate) fn waits_for_user_since(&self, bot_id: &str, after: i64) -> bool {
        let newer = |id: Option<i64>| id.is_none_or(|id| id > after);
        self.db
            .pending_approvals(Some(bot_id))
            .iter()
            .any(|a| newer(a.message_id))
            || lock(&self.waiters).keys().any(|id| {
                newer(Some(*id))
                    && self.db.message(*id).is_some_and(|m| {
                        m.bot_id == bot_id && m.card.is_some_and(|card| card["kind"] == "handoff")
                    })
            })
    }

    /// Whether the owner of this mission may be reminded again: at most twice, and after the
    /// first time only if a step moved since (so a quiet Orbi is not nagged in a loop).
    pub(crate) fn finish_nudge_due(&self, m: &MissionWithSteps) -> bool {
        let sent = lock(&self.finish_nudges).get(&m.mission.id).copied();
        sent.is_none_or(|n| {
            n.count < 2
                && self
                    .db
                    .mission_events(m.mission.id, 0)
                    .iter()
                    .any(|e| e.kind.is_step_progress() && e.at > n.last_at)
        })
    }

    /// Counts one reminder of the owner of this mission.
    pub(crate) fn note_finish_nudge(&self, id: MissionId) {
        let mut sent = lock(&self.finish_nudges);
        let nudge = sent.entry(id).or_default();
        nudge.count += 1;
        nudge.last_at = crate::db::now();
        self.db
            .set_meta(
                &format!("finish_nudge:{id}"),
                &json!([nudge.count, nudge.last_at]).to_string(),
            )
            .report("save reminder count");
    }

    // ---- Phase 3 (mission chat surface): views for the browser. Interface frozen in step 0;
    // package A fills in lanes, the report and the write path (`mission_write`).

    /// The language of the Settings for texts the server builds for the user (D11).
    pub(crate) fn user_lang(&self) -> Lang {
        Lang::from_code(if self.language() == "Englisch" {
            "en"
        } else {
            "de"
        })
    }

    /// The view of one mission, or `None` for an unknown id.
    pub(crate) fn mission_view_of(&self, id: MissionId) -> Option<MissionView> {
        let m = self.db.mission(id)?;
        let names = self.bot_names();
        let chat_name = match &m.mission.chat {
            ChatRef::Direct(bot) => names.get(bot).cloned().unwrap_or_else(|| bot.clone()),
            ChatRef::Group(group) => self
                .db
                .group(group)
                .map_or_else(|| group.clone(), |g| g.name),
        };
        let lang = self.user_lang();
        let now = crate::db::now();
        let lanes = self
            .db
            .delegations_of_mission(id)
            .into_iter()
            .map(|mut input| {
                input.reply = input.reply.map(|reply| self.vault.mask(&reply));
                view::lane(&input, &names, lang, now)
            })
            .collect();
        let report = self.db.report_of(id);
        let report_text = report
            .as_ref()
            .and_then(|(_, text)| text.as_deref())
            .map(|text| self.vault.mask(text));
        let events = if report.is_some() {
            self.db.mission_events(id, 0)
        } else {
            Vec::new()
        };
        let last_event_id = self.db.last_event_id(id);
        Some(view::mission_view(
            &m,
            lanes,
            &events,
            report_text.as_deref(),
            report.map(|(at, _)| at),
            last_event_id,
            &chat_name,
            &names,
            lang,
            now,
        ))
    }

    /// The newest missions of one chat, newest first.
    pub(crate) fn missions_of_chat(&self, chat: &ChatRef, limit: usize) -> Vec<MissionView> {
        self.db
            .missions_in_chat(chat, limit)
            .into_iter()
            .filter_map(|m| self.mission_view_of(m.id))
            .collect()
    }

    /// Pushes the mission to every client: `{"type":"mission","mission":…,"changed":{from,to}|null}`.
    /// `changed` is set only when this write changed the status. Every mission write calls it
    /// through [`App::mission_write`].
    pub(crate) fn push_mission(
        &self,
        id: MissionId,
        changed: Option<(MissionStatus, MissionStatus)>,
    ) {
        let Some(mission) = self.mission_view_of(id) else {
            return;
        };
        self.send(serde_json::json!({
            "type": "mission",
            "mission": mission,
            "changed": changed.map(|(from, to)| serde_json::json!({"from": from, "to": to})),
        }));
    }

    /// The one path of every mission write (D2): runs `write`, and after a success pushes the
    /// new snapshot, with `changed` when the status moved. A failed write pushes nothing.
    pub(crate) fn mission_write<T>(
        &self,
        id: MissionId,
        write: impl FnOnce(&crate::db::Db) -> Result<T, MissionError>,
    ) -> Result<T, MissionError> {
        // Status before and after belong to this write alone: a second write cannot slip in between
        // and be announced twice (the guard also keeps the pushes in write order).
        let _one_at_a_time = super::lock(&self.mission_writes);
        let before = self.db.mission(id).map(|m| m.mission.status);
        let done = write(&self.db)?;
        let after = self.db.mission(id).map(|m| m.mission.status);
        let changed = match (before, after) {
            (Some(from), Some(to)) if from != to => Some((from, to)),
            _ => None,
        };
        self.push_mission(id, changed);
        Ok(done)
    }

    /// Creates a mission through the write path: the new mission is pushed (no `changed`).
    fn mission_create(&self, new: &NewMission) -> Result<MissionWithSteps, MissionError> {
        let made = self.db.create_mission(new)?;
        self.push_mission(made.mission.id, None);
        Ok(made)
    }

    /// Saves the report of a mission once and pushes it only when this call saved it.
    fn save_report(&self, id: MissionId, text: Option<&str>, at: i64) {
        match self.db.record_report(id, text, at) {
            Ok(true) => self.push_mission(id, None),
            Ok(false) => {}
            Err(error) => warn!("mission", "Could not save a report: {error}"),
        }
    }

    /// After a turn of `bot_id` in `chat`: the newest mission of the chat, when this Orbi owns it,
    /// it ended done or failed during the turn, has a plan and has no report yet, gets its report
    /// (D3): placed right after the closing words of the Orbi.
    fn report_after_turn(&self, bot_id: &str, chat: &ChatRef, started_at: i64) {
        let Some(m) = self.db.latest_mission(chat) else {
            return;
        };
        let mission = &m.mission;
        if mission.owner != bot_id
            || mission.revision < 1
            || !matches!(mission.status, MissionStatus::Done | MissionStatus::Failed)
            || mission.finished_at.is_none_or(|at| at < started_at)
            || self.db.report_of(mission.id).is_some()
        {
            return;
        }
        let closing = self.db.owner_text_since(chat, bot_id, started_at);
        let (text, at) = match closing {
            Some((text, at)) => (Some(text), at + 1),
            None => (None, crate::db::now()),
        };
        self.save_report(mission.id, text.as_deref(), at);
    }

    /// Orbi id to name.
    pub(crate) fn bot_names(&self) -> HashMap<String, String> {
        self.db.bots().into_iter().map(|b| (b.id, b.name)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Run, test_app};
    use super::*;
    use crate::db::{DELEGATION_OPEN, Delegation, NewDelegation};
    use crate::mission::{ContractStatus, ProofKind};
    use serde_json::json;
    use std::sync::Arc;

    fn setup() -> (Arc<App>, Bot, Bot) {
        let app = test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        (app, ava, bea)
    }

    fn run_with(app: &App, bot: &str, f: impl FnOnce(&mut Run)) {
        app.pretend_run(bot);
        app.with_run(bot, f);
    }

    fn user_turn(app: &App, bot: &Bot) -> Message {
        let msg = app
            .db
            .add_message(
                &bot.id,
                "user",
                "Bitte erledige das",
                None,
                false,
                Some("running"),
            )
            .unwrap();
        let id = msg.id;
        run_with(app, &bot.id, |r| {
            r.turn = id;
            r.request = "Bitte erledige das".into();
        });
        msg
    }

    fn step(title: &str) -> NewStep {
        NewStep {
            title: title.into(),
            owner: None,
            proof_kind: None,
        }
    }

    fn plan(goal: &str, steps: &[&str]) -> PlanRequest {
        PlanRequest {
            title: None,
            goal: goal.into(),
            done_when: "alles fertig".into(),
            steps: steps.iter().map(|t| step(t)).collect(),
            revise: None,
            new: false,
        }
    }

    fn delegation(app: &App, from: &Bot, to: &Bot, key: &str) -> Delegation {
        app.db
            .create_delegation(&NewDelegation {
                from_bot: &from.id,
                to_bot: &to.id,
                origin: None,
                parent_id: None,
                root_id: None,
                depth: 1,
                brief: "mach es",
                idempotency_key: key,
                turn_id: 7,
                deadline: None,
                say: None,
                join: false,
            })
            .unwrap()
            .0
    }

    fn end(app: &App, d: &Delegation, status: &str) {
        assert!(
            app.db
                .move_delegation(d.id, &DELEGATION_OPEN, status, Some("fertig"))
                .unwrap()
        );
    }

    fn latest(app: &App, bot: &Bot) -> MissionWithSteps {
        app.db
            .latest_mission(&ChatRef::Direct(bot.id.clone()))
            .unwrap()
    }

    fn proof(kind: ProofKind) -> Proof {
        Proof {
            kind,
            value: "beleg".into(),
            status: Some(ContractStatus::Done),
            at: 1,
        }
    }

    #[test]
    fn the_turn_knows_its_chat_and_order() {
        let (app, ava, _) = setup();
        assert_eq!(app.mission_turn(&ava.id), None);
        run_with(&app, &ava.id, |r| {
            r.turn = 40;
            r.request = "Hallo".into();
        });
        let turn = app.mission_turn(&ava.id).unwrap();
        assert_eq!(turn.chat, ChatRef::Direct(ava.id.clone()));
        assert_eq!(turn.order, Some(40));
        assert_eq!(turn.request, "Hallo");
        // A turn after a usage limit keeps the order it continues.
        app.with_run(&ava.id, |r| r.continues = Some(12));
        assert_eq!(app.mission_turn(&ava.id).unwrap().order, Some(12));
        // An answer brings the turn of the question.
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        let d = delegation(&app, &ava, &bea, "k1");
        app.with_run(&ava.id, |r| {
            r.continues = None;
            r.followup = Some(d.id);
        });
        assert_eq!(app.mission_turn(&ava.id).unwrap().order, Some(7));
        // A group turn counts by the message of the group.
        let msg = app
            .db
            .add_message(
                &ava.id,
                "group",
                "x",
                Some(&json!({"groupId": "g1", "groupMessageId": 55})),
                false,
                None,
            )
            .unwrap();
        run_with(&app, &ava.id, |r| {
            r.turn = msg.id;
            r.group = Some("g1".into());
        });
        let turn = app.mission_turn(&ava.id).unwrap();
        assert_eq!(turn.chat, ChatRef::Group("g1".into()));
        assert_eq!(turn.order, Some(55));
        // A turn that serves a delegation has no mission of its own.
        app.with_run(&ava.id, |r| r.serving = Some(3));
        assert_eq!(app.mission_turn(&ava.id), None);
        assert!(matches!(
            app.turn_mission(&ava.id),
            Err(MissionCallError::NotHere)
        ));
    }

    #[test]
    fn a_stale_mission_is_cancelled_unless_a_delegation_waits() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let made = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let id = made.mission.id;
        let age = |id: MissionId| {
            let old = crate::db::now() - MISSION_STALE_MS - 1000;
            app.db
                .conn()
                .execute(
                    "UPDATE missions SET updated_at = ? WHERE id = ?",
                    rusqlite::params![old, id],
                )
                .unwrap();
        };
        // Fresh: stays.
        assert!(app.turn_mission(&ava.id).unwrap().is_some());
        // Old with an open delegation: stays.
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, id, 1).unwrap();
        age(id);
        assert!(app.turn_mission(&ava.id).unwrap().is_some());
        // Old without one: cancelled with the reason.
        end(&app, &d, "answered");
        age(id);
        assert!(app.turn_mission(&ava.id).unwrap().is_none());
        let gone = app.db.mission(id).unwrap();
        assert_eq!(gone.mission.status, MissionStatus::Cancelled);
        let events = app.db.mission_events(id, 0);
        assert!(
            events
                .iter()
                .any(|e| e.text.as_deref() == Some("Über 12 Stunden ohne Änderung."))
        );
    }

    #[test]
    fn plan_creates_revises_and_replaces() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let mut missing = plan("Ziel", &["a", "b"]);
        missing.done_when = "  ".into();
        assert!(matches!(
            app.plan_mission(&ava.id, missing),
            Err(MissionCallError::DoneWhenRequired)
        ));
        let first = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert_eq!(first.mission.revision, 1);
        assert_eq!(first.mission.owner, ava.id);
        assert_eq!(first.steps.len(), 2);
        // A second plan without a reason is refused and names the mission.
        let Err(MissionCallError::PlanExists { id, revision }) =
            app.plan_mission(&ava.id, plan("Anderes", &["c"]))
        else {
            panic!("plan exists");
        };
        assert_eq!((id, revision), (first.mission.id, 1));
        // Revising keeps empty fields and raises the revision.
        let mut change = plan("", &["c"]);
        change.done_when.clear();
        change.revise = Some("neue Lage".into());
        let revised = app.plan_mission(&ava.id, change).unwrap();
        assert_eq!(revised.mission.id, first.mission.id);
        assert_eq!(revised.mission.revision, 2);
        assert_eq!(revised.mission.goal, "Ziel");
        assert_eq!(revised.mission.done_when, "alles fertig");
        // `new` ends the old one and starts another.
        let mut fresh = plan("Neu", &["x", "y"]);
        fresh.new = true;
        let replaced = app.plan_mission(&ava.id, fresh).unwrap();
        assert_ne!(replaced.mission.id, first.mission.id);
        assert_eq!(
            app.db.mission(first.mission.id).unwrap().mission.status,
            MissionStatus::Cancelled
        );
        assert_eq!(app.db.open_missions().len(), 1);
    }

    #[test]
    fn a_plan_with_one_step_of_the_same_title_still_is_a_plan() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let mut one = plan("Ziel", &["Ziel"]);
        one.title = Some("Ziel".into());
        let made = app.plan_mission(&ava.id, one).unwrap();
        assert_eq!(made.mission.revision, 1);
    }

    #[test]
    fn a_plan_in_an_agent_turn_is_refused() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.with_run(&ava.id, |r| r.serving = Some(1));
        assert!(matches!(
            app.plan_mission(&ava.id, plan("Ziel", &["a"])),
            Err(MissionCallError::NotHere)
        ));
        assert!(matches!(
            app.end_mission(&ava.id, Outcome::Done),
            Err(MissionCallError::NotHere)
        ));
        assert!(app.db.open_missions().is_empty());
    }

    #[test]
    fn a_plan_makes_a_minimal_mission_a_real_one() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let link = app.step_for_ask(&ava, &bea, None).unwrap().unwrap();
        let minimal = latest(&app, &ava);
        assert_eq!(minimal.mission.revision, 0);
        assert_eq!(link.mission, minimal.mission.id);
        // No done-when: refused, the minimal mission stays as it is.
        let mut missing = plan("Ziel", &["a", "b"]);
        missing.done_when.clear();
        assert!(matches!(
            app.plan_mission(&ava.id, missing),
            Err(MissionCallError::DoneWhenRequired)
        ));
        let planned = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert_eq!(planned.mission.id, minimal.mission.id);
        assert_eq!(planned.mission.revision, 1);
    }

    #[test]
    fn a_mission_that_ended_under_the_same_order_starts_over() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let first = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        app.end_mission(&ava.id, Outcome::Cancelled("doch nicht".into()))
            .unwrap();
        let again = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert_ne!(again.mission.id, first.mission.id);
        assert_eq!(again.mission.origin_message, None);
        assert_eq!(again.mission.status, MissionStatus::Running);
    }

    #[test]
    fn steps_move_and_finish_follows_the_gate() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        assert!(matches!(
            app.move_mission_step(&ava.id, 1, StepAction::Start),
            Err(MissionCallError::NoMission)
        ));
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let (_, started) = app
            .move_mission_step(&ava.id, 1, StepAction::Start)
            .unwrap();
        assert_eq!(started.status, StepStatus::Running);
        let (_, added) = app.add_mission_step(&ava.id, step("c")).unwrap();
        assert_eq!(added.position, 3);
        assert!(matches!(
            app.move_mission_step(&ava.id, 9, StepAction::Start),
            Err(MissionCallError::Store(MissionError::NotFound))
        ));
        // Open steps hold the mission back; it stays running.
        assert!(app.end_mission(&ava.id, Outcome::Done).is_err());
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        app.end_mission(&ava.id, Outcome::Failed("kaputt".into()))
            .unwrap();
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Failed);
        assert!(app.db.task_note(&ava.id).is_none());
    }

    #[test]
    fn a_step_cannot_be_added_to_a_minimal_mission() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        app.step_for_ask(&ava, &bea, None).unwrap();
        assert!(matches!(
            app.add_mission_step(&ava.id, step("c")),
            Err(MissionCallError::NoPlan)
        ));
    }

    #[test]
    fn only_a_direct_chat_with_a_plan_gets_the_note() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        // Minimal: no note.
        app.step_for_ask(&ava, &bea, None).unwrap();
        assert!(app.db.task_note(&ava.id).is_none());
        // A plan: the note is written, every change raises its revision, finishing clears it.
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let first = app.db.task_note(&ava.id).unwrap().revision;
        // The minimal step was replaced by the plan: the new steps are 2 and 3.
        app.move_mission_step(&ava.id, 2, StepAction::Start)
            .unwrap();
        assert_eq!(app.db.task_note(&ava.id).unwrap().revision, first + 1);
        app.end_mission(&ava.id, Outcome::Cancelled("egal".into()))
            .unwrap();
        assert!(app.db.task_note(&ava.id).is_none());
        // A group mission never touches a note.
        run_with(&app, &ava.id, |r| {
            r.turn = 90;
            r.group = Some("g1".into());
        });
        let made = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert_eq!(made.mission.chat, ChatRef::Group("g1".into()));
        assert!(app.db.task_note(&ava.id).is_none());
    }

    #[test]
    fn the_mirror_keeps_the_revision_of_the_note_growing() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.db
            .put_task_note(
                &ava.id,
                &TaskNote {
                    goal: "alt".into(),
                    done: String::new(),
                    next: String::new(),
                    revision: 5,
                    updated_at: 1,
                },
            )
            .unwrap();
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert_eq!(app.db.task_note(&ava.id).unwrap().revision, 6);
    }

    #[test]
    fn asks_pick_their_step() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        // A step number without a mission is refused.
        assert!(matches!(
            app.step_for_ask(&ava, &bea, Some(1)),
            Err(MissionCallError::NoMission)
        ));
        let mut request = plan("Ziel", &["a", "b", "c"]);
        request.steps[1].owner = Some(Owner::Orbi(bea.id.clone()));
        app.plan_mission(&ava.id, request).unwrap();
        // The one open step of the asked Orbi.
        let link = app.step_for_ask(&ava, &bea, None).unwrap().unwrap();
        assert_eq!(link.position, 2);
        // Explicit step: any open one; a missing one and a closed one are refused.
        assert_eq!(
            app.step_for_ask(&ava, &bea, Some(3))
                .unwrap()
                .unwrap()
                .position,
            3
        );
        assert!(matches!(
            app.step_for_ask(&ava, &bea, Some(9)),
            Err(MissionCallError::Store(MissionError::NotFound))
        ));
        app.move_mission_step(&ava.id, 1, StepAction::Skip("egal".into()))
            .unwrap();
        assert!(matches!(
            app.step_for_ask(&ava, &bea, Some(1)),
            Err(MissionCallError::Store(MissionError::WrongState { .. }))
        ));
        // Nobody owns a step for Ava: no link.
        assert_eq!(app.step_for_ask(&bea, &ava, None).unwrap(), None);
        // Two open steps of the same Orbi: no guess.
        let mut two = plan("Ziel", &["a", "b"]);
        two.revise = Some("neu".into());
        two.steps[0].owner = Some(Owner::Orbi(bea.id.clone()));
        two.steps[1].owner = Some(Owner::Orbi(bea.id.clone()));
        app.plan_mission(&ava.id, two).unwrap();
        assert_eq!(app.step_for_ask(&ava, &bea, None).unwrap(), None);
    }

    #[test]
    fn an_ask_makes_a_minimal_mission_once_and_not_in_agent_turns() {
        let (app, ava, bea) = setup();
        let msg = user_turn(&app, &ava);
        let first = app.step_for_ask(&ava, &bea, None).unwrap().unwrap();
        let second = app.step_for_ask(&ava, &bea, None).unwrap().unwrap();
        assert_eq!(first.mission, second.mission);
        let minimal = latest(&app, &ava);
        assert_eq!(minimal.mission.revision, 0);
        assert_eq!(minimal.mission.origin_message, Some(msg.id));
        assert_eq!(app.db.open_missions().len(), 1);
        // A turn that serves a delegation asks as before, without any mission.
        app.with_run(&bea.id, |_| {});
        run_with(&app, &bea.id, |r| r.serving = Some(1));
        assert_eq!(app.step_for_ask(&bea, &ava, None).unwrap(), None);
        assert!(matches!(
            app.step_for_ask(&bea, &ava, Some(1)),
            Err(MissionCallError::NotHere)
        ));
    }

    #[test]
    fn delegation_ends_write_or_fall_back_to_a_note() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let mut request = plan("Ziel", &["a", "b", "c"]);
        request.steps[2].proof_kind = Some(ProofKind::Delegation);
        let m = app.plan_mission(&ava.id, request).unwrap();
        let id = m.mission.id;
        let d = delegation(&app, &ava, &bea, "k1");
        let by = |position: i64| {
            app.db
                .mission(id)
                .unwrap()
                .steps
                .into_iter()
                .find(|s| s.position == position)
                .unwrap()
        };
        // Finish with a delegation proof.
        app.apply_effect(
            &m,
            &by(3),
            d.id,
            StepEffect::Finish(proof(ProofKind::Delegation)),
        );
        assert_eq!(by(3).status, StepStatus::Done);
        // Block with a reason.
        app.apply_effect(&m, &by(1), d.id, StepEffect::Block("Zugang fehlt".into()));
        assert_eq!(by(1).status, StepStatus::Blocked);
        assert!(by(1).note.unwrap().contains("Zugang fehlt"));
        // A failed step is started before it is done.
        app.db.start_step(id, 2).unwrap();
        app.db.fail_step(id, 2, "schief").unwrap();
        app.apply_effect(
            &m,
            &by(2),
            d.id,
            StepEffect::Finish(proof(ProofKind::Delegation)),
        );
        assert_eq!(by(2).status, StepStatus::Done);
        // A step that is closed already only gets a note.
        let before = app.db.mission_events(id, 0).len();
        app.apply_effect(&m, &by(3), d.id, StepEffect::Block("zu spät".into()));
        assert_eq!(by(3).status, StepStatus::Done);
        let events = app.db.mission_events(id, 0);
        assert_eq!(events.len(), before + 1);
        let note = events.last().unwrap();
        assert_eq!(note.kind, EventKind::Note);
        assert!(note.text.as_deref().unwrap().contains("erledigt"));
        // A plain note changes nothing else.
        app.apply_effect(&m, &by(1), d.id, StepEffect::Note("teilweise".into()));
        assert_eq!(by(1).status, StepStatus::Blocked);
        assert_eq!(
            app.db.mission_events(id, 0).last().unwrap().text.as_deref(),
            Some("teilweise")
        );
    }

    #[test]
    fn a_replaced_step_and_an_ended_mission_get_no_effect() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let id = m.mission.id;
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, id, 2).unwrap();
        let mut again = plan("Ziel", &["neu"]);
        again.revise = Some("anders".into());
        app.plan_mission(&ava.id, again).unwrap();
        end(&app, &d, "answered");
        app.step_after_delegation(d.id);
        let events = app.db.mission_events(id, 0);
        let note = events.last().unwrap();
        assert_eq!(note.kind, EventKind::Note);
        assert!(note.text.as_deref().unwrap().contains("ersetzt"));
        // Ended mission: nothing at all.
        app.end_mission(&ava.id, Outcome::Cancelled("egal".into()))
            .unwrap();
        let count = app.db.mission_events(id, 0).len();
        app.step_after_delegation(d.id);
        assert_eq!(app.db.mission_events(id, 0).len(), count);
        // A delegation without a link or still open: nothing, no panic.
        let loose = delegation(&app, &ava, &bea, "k2");
        app.step_after_delegation(loose.id);
        app.step_after_delegation(9999);
        assert_eq!(app.step_line_of_delegation(loose.id), None);
    }

    #[test]
    fn the_step_line_comes_for_linked_delegations() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, m.mission.id, 1).unwrap();
        assert!(app.step_line_of_delegation(d.id).is_some());
    }

    fn minimal_with_delegation(app: &App, ava: &Bot, bea: &Bot) -> (Message, Delegation) {
        let msg = user_turn(app, ava);
        let link = app.step_for_ask(ava, bea, None).unwrap().unwrap();
        let d = delegation(app, ava, bea, "k1");
        app.db
            .link_delegation(d.id, link.mission, link.position)
            .unwrap();
        (msg, d)
    }

    #[test]
    fn a_minimal_mission_without_a_delegation_is_cancelled_at_the_end_of_the_turn() {
        let (app, ava, bea) = setup();
        let msg = user_turn(&app, &ava);
        app.step_for_ask(&ava, &bea, None).unwrap();
        // Not well ended: nothing. Serving: nothing.
        app.mission_after_turn(&ava.id, &msg, None, false, 0);
        app.mission_after_turn(&ava.id, &msg, Some(1), true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        let ended = latest(&app, &ava);
        assert_eq!(ended.mission.status, MissionStatus::Cancelled);
        assert!(
            app.db
                .mission_events(ended.mission.id, 0)
                .iter()
                .any(|e| e.text.as_deref() == Some("Ohne Übergabe beendet."))
        );
    }

    #[test]
    fn a_minimal_mission_waits_for_open_delegations_and_stays_after_partial_ones() {
        let (app, ava, bea) = setup();
        let (msg, d) = minimal_with_delegation(&app, &ava, &bea);
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        // Ended without making the step done: still open for the next ask (E2).
        end(&app, &d, "answered");
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        // Another Orbi's turn never closes it.
        app.mission_after_turn(&bea.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
    }

    #[tokio::test]
    async fn a_plan_with_every_step_resolved_is_left_to_the_orbi_but_reminded_to_finish() {
        let (app, ava, _) = setup();
        let msg = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a"])).unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Skip("egal".into()))
            .unwrap();
        // Nothing is missing: the server does not close it, the Orbi does, after one reminder.
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        let reminder = app.db.last_message(&ava.id, "event").unwrap();
        assert!(reminder.text.contains("Alle Schritte sind erledigt"));
        assert_eq!(reminder.card.unwrap()["continues"], msg.id);
    }

    #[test]
    fn a_finish_reminder_is_capped_needs_progress_and_starts_again_with_a_new_mission() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let first = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b", "c"]))
            .unwrap();
        assert!(app.finish_nudge_due(&first));
        app.note_finish_nudge(first.mission.id);
        // Without a step that moved since, the second one is held back.
        assert!(!app.finish_nudge_due(&latest(&app, &ava)));
        for position in 1..=2 {
            std::thread::sleep(Duration::from_millis(5));
            app.move_mission_step(&ava.id, position, StepAction::Skip("egal".into()))
                .unwrap();
            let m = latest(&app, &ava);
            // Only the second one needs this progress; the third never comes.
            assert_eq!(app.finish_nudge_due(&m), position == 1, "step {position}");
            if position == 1 {
                app.note_finish_nudge(m.mission.id);
                assert!(!app.finish_nudge_due(&m));
            }
        }
        // Another mission counts for itself.
        let mut other = latest(&app, &ava);
        other.mission.id += 100;
        assert!(app.finish_nudge_due(&other));
    }

    #[test]
    fn no_finish_reminder_while_the_orbi_waits_for_something_or_serves_another() {
        let (app, ava, bea) = setup();
        let msg = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let quiet = |why: &str| {
            app.mission_after_turn(&ava.id, &msg, None, true, 0);
            assert!(app.db.last_message(&ava.id, "event").is_none(), "{why}");
        };
        // A delegation that is still open.
        let d = delegation(&app, &ava, &bea, "k1");
        quiet("open delegation");
        end(&app, &d, "answered");
        // A question card the turn put in front of the user.
        app.add_card(
            &ava.id,
            json!({"kind": "question", "question": "A oder B?"}),
        )
        .unwrap();
        quiet("open question card");
        // A turn that serves another Orbi and a turn that did not end well.
        app.mission_after_turn(&ava.id, &msg, Some(d.id), true, 0);
        app.mission_after_turn(&ava.id, &msg, None, false, 0);
        assert!(
            app.db.last_message(&ava.id, "event").is_none(),
            "agent turn"
        );
    }

    #[test]
    fn no_finish_reminder_while_a_message_of_the_user_waits() {
        let (app, ava, _) = setup();
        let msg = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let queued = app
            .db
            .add_message(&ava.id, "user", "noch was", None, false, Some("queued"))
            .unwrap();
        app.state()
            .entry(ava.id.clone())
            .or_default()
            .queue
            .push_back(queued);
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert!(app.db.last_message(&ava.id, "event").is_none());
    }

    #[test]
    fn no_finish_reminder_while_any_message_waits_in_the_queue() {
        let (app, ava, _) = setup();
        let msg = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        for role in ["reply", "routine", "wake"] {
            let queued = app
                .db
                .add_message(&ava.id, role, "wartet", None, false, Some("queued"))
                .unwrap();
            app.state()
                .entry(ava.id.clone())
                .or_default()
                .queue
                .push_back(queued);
            app.mission_after_turn(&ava.id, &msg, None, true, 0);
            assert!(app.db.last_message(&ava.id, "event").is_none(), "{role}");
        }
    }

    #[tokio::test]
    async fn the_finish_reminder_quotes_the_order_of_the_plan_not_the_turn() {
        let (app, ava, _) = setup();
        let order = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        // The turn that ended is another message than the order of the plan.
        let other = app
            .db
            .add_message(&ava.id, "reply", "Antwort", None, false, Some("done"))
            .unwrap();
        assert_ne!(other.id, order.id);
        app.mission_after_turn(&ava.id, &other, None, true, 0);
        let reminder = app.db.last_message(&ava.id, "event").unwrap();
        let card = reminder.card.unwrap();
        assert_eq!(card["continues"], order.id);
        assert_eq!(card["finishCheck"], latest(&app, &ava).mission.id);
    }

    #[test]
    fn a_turn_for_another_orbi_never_triggers_a_finish_reminder() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let peer = app
            .db
            .add_message(&ava.id, "peer", "Hilf mir", None, false, Some("done"))
            .unwrap();
        app.mission_after_turn(&ava.id, &peer, None, true, 0);
        assert!(app.db.last_message(&ava.id, "event").is_none());
    }

    #[tokio::test]
    async fn a_queued_finish_check_of_an_ended_mission_runs_no_turn_and_is_done() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        app.db
            .set_mission_status(m.mission.id, MissionStatus::Cancelled, Some("vorbei"))
            .unwrap();
        let reminder = app
            .db
            .add_message(
                &ava.id,
                "event",
                "Erinnerung",
                Some(&json!({ "finishCheck": m.mission.id })),
                false,
                Some("queued"),
            )
            .unwrap();
        app.enqueue(reminder.clone());
        for _ in 0..200 {
            if app.db.message(reminder.id).unwrap().status.as_deref() == Some("done") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            app.db.message(reminder.id).unwrap().status.as_deref(),
            Some("done")
        );
        // No turn started: the Orbi has no run and wrote nothing.
        assert!(app.db.last_message(&ava.id, "bot").is_none());
        assert!(app.state().get(&ava.id).is_none_or(|s| s.run.is_none()));
    }

    #[test]
    fn the_finish_reminder_names_the_gate_and_asks_for_no_new_permission() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["Bauen", "Prüfen"]))
            .unwrap();
        let text = text::finish_nudge(&m, &gate::check(&m), &app.bot_names());
        assert!(text.starts_with(text::FINISH_CHECK_MARK), "{text}");
        assert!(
            text.contains("Schritt 1") && text.contains("Bauen"),
            "{text}"
        );
        assert!(
            text.ends_with("Zur Erinnerung, keine neue Freigabe."),
            "{text}"
        );
    }

    #[test]
    fn the_prompt_block_is_only_for_plans_of_this_chat() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        assert_eq!(app.mission_prompt(&ava.id, None, None), "");
        app.step_for_ask(&ava, &bea, None).unwrap();
        // Minimal missions are bookkeeping and never reach the prompt.
        assert_eq!(app.mission_prompt(&ava.id, None, None), "");
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        // Delegated work and other chats never see it.
        assert_eq!(app.mission_prompt(&ava.id, None, Some(3)), "");
        assert_eq!(app.mission_prompt(&ava.id, Some("g1"), None), "");
        assert_eq!(app.mission_prompt(&bea.id, None, None), "");
    }

    #[test]
    fn the_prompt_block_shows_a_plan() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert!(
            app.mission_prompt(&ava.id, None, None)
                .contains("Offener Auftrag #")
        );
    }

    #[test]
    fn a_minimal_mission_is_closed_when_its_step_is_done() {
        let (app, ava, bea) = setup();
        let (msg, d) = minimal_with_delegation(&app, &ava, &bea);
        end(&app, &d, "answered");
        let m = latest(&app, &ava);
        app.db
            .finish_step(m.mission.id, 1, Some(&proof(ProofKind::Delegation)))
            .unwrap();
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Done);
    }

    /// The messages of the server in this chat: reminders and wake-ups.
    fn events(app: &App, bot: &Bot) -> Vec<Message> {
        let mut all = app.db.messages_page(&bot.id, None, 100, None);
        all.retain(|m| m.role == "event");
        all
    }

    fn age_mission(app: &App, id: MissionId, by: i64) {
        app.db
            .conn()
            .execute(
                "UPDATE missions SET updated_at = ? WHERE id = ?",
                rusqlite::params![crate::db::now() - by, id],
            )
            .unwrap();
    }

    #[test]
    fn closing_a_plain_ask_keeps_the_promised_wake_up_for_the_mac() {
        let (app, ava, bea) = setup();
        // As in a real turn: the queue is draining, so the wake-up only queues.
        app.hold_drain(&ava.id);
        let (msg, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        end(&app, &d, "answered");
        app.db
            .finish_step(id, 1, Some(&proof(ProofKind::Delegation)))
            .unwrap();
        assert!(app.wait_for_mac(&ava.id));
        // The runner looks at the hold before the end of the turn does.
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::WaitingMac);
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Done);
        assert!(app.waits_for_mac(&ava.id));
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(events(&app, &ava).len(), 1);
    }

    #[test]
    fn a_plain_ask_that_stays_open_keeps_the_wait_for_the_mac() {
        let (app, ava, bea) = setup();
        let (msg, d) = minimal_with_delegation(&app, &ava, &bea);
        end(&app, &d, "failed");
        app.step_after_delegation(d.id);
        assert!(app.wait_for_mac(&ava.id));
        app.reconcile_mission_hold(&ava.id);
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::WaitingMac);
        assert!(app.waits_for_mac(&ava.id));
    }

    #[test]
    fn a_refused_finish_and_one_in_a_group_keep_the_wait_for_the_mac() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        // Nothing to finish at all.
        assert!(app.wait_for_mac(&ava.id));
        assert!(matches!(
            app.end_mission(&ava.id, Outcome::Done),
            Err(MissionCallError::NoMission)
        ));
        assert!(app.waits_for_mac(&ava.id));
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert!(matches!(
            app.end_mission(&ava.id, Outcome::Done),
            Err(MissionCallError::Store(MissionError::GateOpen(_)))
        ));
        assert!(app.waits_for_mac(&ava.id));
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        // The wait belongs to the direct chat: a plan that ends in a group leaves it alone.
        run_with(&app, &ava.id, |r| {
            r.turn = 90;
            r.group = Some("g1".into());
        });
        app.plan_mission(&ava.id, plan("Gruppe", &["x"])).unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Skip("egal".into()))
            .unwrap();
        app.reconcile_mission_hold(&ava.id);
        let ended = app.end_mission(&ava.id, Outcome::Done).unwrap();
        assert_eq!(ended.mission.status, MissionStatus::Done);
        assert!(app.waits_for_mac(&ava.id));
    }

    #[test]
    fn a_plan_that_waits_for_the_mac_outlives_the_twelve_hours() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap()
            .mission
            .id;
        assert!(app.wait_for_mac(&ava.id));
        app.reconcile_mission_hold(&ava.id);
        age_mission(&app, id, MISSION_STALE_MS + 1000);
        assert!(
            app.mission_prompt(&ava.id, None, None)
                .contains("Offener Auftrag #")
        );
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::WaitingMac);
        assert!(app.db.task_note(&ava.id).is_some());
        // After a day the wait is over: the plan runs again, and the 12 hours count anew.
        lock(&app.mac_waiters).get_mut(&ava.id).unwrap().since -= 24 * 3_600_000 + 1;
        app.drop_stale_mac_waiters();
        let chat = ChatRef::Direct(ava.id.clone());
        let open = app.current_mission(&chat).unwrap();
        assert_eq!(open.mission.status, MissionStatus::Running);
        age_mission(&app, id, MISSION_STALE_MS + 1000);
        assert!(app.current_mission(&chat).is_none());
    }

    #[test]
    fn no_finish_reminder_while_an_older_question_card_waits_for_the_user() {
        let (app, ava, _) = setup();
        app.hold_drain(&ava.id);
        user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let card = json!({"kind": "question", "question": "A oder B?"});
        app.add_card(&ava.id, card).unwrap();
        let turn = |role: &str| {
            let msg = app
                .db
                .add_message(&ava.id, role, "x", None, false, Some("done"))
                .unwrap();
            app.mission_after_turn(&ava.id, &msg, None, true, 0);
        };
        turn("routine");
        assert!(events(&app, &ava).is_empty(), "the card is still open");
        turn("user");
        assert_eq!(events(&app, &ava).len(), 1, "the user answered");

        // A card from before the plan has nothing to do with it.
        let (app, ava, _) = setup();
        app.hold_drain(&ava.id);
        user_turn(&app, &ava);
        let card = json!({"kind": "question", "question": "A oder B?"});
        let old = app.add_card(&ava.id, card).unwrap();
        app.db
            .conn()
            .execute(
                "UPDATE messages SET created_at = created_at - 1000 WHERE id = ?",
                [old.id],
            )
            .unwrap();
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let msg = app
            .db
            .add_message(&ava.id, "routine", "x", None, false, Some("done"))
            .unwrap();
        app.mission_after_turn(&ava.id, &msg, None, true, 0);
        assert_eq!(events(&app, &ava).len(), 1);
    }

    #[test]
    fn no_finish_reminder_while_the_next_step_is_the_users() {
        for users in [true, false] {
            let (app, ava, bea) = setup();
            app.hold_drain(&ava.id);
            let msg = user_turn(&app, &ava);
            let mut request = plan("Ziel", &["Vertrag schreiben", "Unterschreiben"]);
            request.steps[1].owner = Some(if users {
                Owner::User
            } else {
                Owner::Orbi(bea.id.clone())
            });
            app.plan_mission(&ava.id, request).unwrap();
            app.move_mission_step(&ava.id, 1, StepAction::Skip("egal".into()))
                .unwrap();
            app.mission_after_turn(&ava.id, &msg, None, true, 0);
            assert_eq!(events(&app, &ava).is_empty(), users);
        }
    }

    #[test]
    fn work_for_another_orbi_or_a_group_in_the_queue_does_not_cost_the_finish_reminder() {
        for (role, card) in [("peer", None), ("group", Some(json!({"groupId": "g1"})))] {
            let (app, ava, _) = setup();
            app.hold_drain(&ava.id);
            let msg = user_turn(&app, &ava);
            app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
                .unwrap();
            let queued = app
                .db
                .add_message(
                    &ava.id,
                    role,
                    "wartet",
                    card.as_ref(),
                    false,
                    Some("queued"),
                )
                .unwrap();
            app.state()
                .entry(ava.id.clone())
                .or_default()
                .queue
                .push_back(queued);
            app.mission_after_turn(&ava.id, &msg, None, true, 0);
            let sent = events(&app, &ava);
            assert_eq!(sent.len(), 1, "{role}");
            let id = latest(&app, &ava).mission.id;
            assert_eq!(sent[0].card.as_ref().unwrap()["finishCheck"], id);
        }
    }

    #[test]
    fn a_direct_chat_with_what_is_left_of_a_plain_ask_can_be_cleared() {
        let (app, ava, bea) = setup();
        let rest = |msg: &Message| {
            app.db.set_status(msg.id, "done").unwrap();
            app.state().get_mut(&ava.id).unwrap().run = None;
        };
        let (msg, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        rest(&msg);
        assert!(!app.clear_chat(&ava.id).unwrap(), "the handoff still runs");
        end(&app, &d, "failed");
        app.step_after_delegation(d.id);
        assert!(app.clear_chat(&ava.id).unwrap());
        let left = app.db.mission(id).unwrap().mission.status;
        assert_eq!(left, MissionStatus::Cancelled);
        // An open plan still blocks it.
        let msg = user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        rest(&msg);
        assert!(!app.clear_chat(&ava.id).unwrap());
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
    }

    #[test]
    fn a_group_with_what_is_left_of_a_plain_ask_can_be_cleared() {
        let (app, ava, bea) = setup();
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&[ava.id.clone(), bea.id.clone()]))
            .unwrap();
        let chat = ChatRef::Group(group.clone());
        let new = NewMission::minimal(chat, ava.id.clone(), "Zahlen".into(), None);
        let id = app.db.create_mission(&new).unwrap().mission.id;
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, id, 1).unwrap();
        assert!(crate::clear_group(&app, &group).is_err());
        end(&app, &d, "failed");
        assert!(crate::clear_group(&app, &group).is_ok());
        let left = app.db.mission(id).unwrap().mission.status;
        assert_eq!(left, MissionStatus::Cancelled);
    }

    #[test]
    fn finish_names_what_is_open_and_closes_a_finished_plan() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let Err(MissionCallError::Store(MissionError::GateOpen(missing))) =
            app.end_mission(&ava.id, Outcome::Done)
        else {
            panic!("gate open");
        };
        assert_eq!(missing.len(), 2);
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Running);
        app.move_mission_step(&ava.id, 2, StepAction::Done(None))
            .unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Done(None))
            .unwrap();
        app.end_mission(&ava.id, Outcome::Done).unwrap();
        assert_eq!(latest(&app, &ava).mission.status, MissionStatus::Done);
        assert!(app.db.task_note(&ava.id).is_none());
    }

    fn answer_with(app: &App, d: &Delegation, status: &str, reply: &str) {
        let reply = (!reply.is_empty()).then_some(reply);
        assert!(
            app.db
                .move_delegation(d.id, &DELEGATION_OPEN, status, reply)
                .unwrap()
        );
    }

    fn step_of(app: &App, id: MissionId, position: i64) -> Step {
        app.db
            .mission(id)
            .unwrap()
            .steps
            .into_iter()
            .find(|s| s.position == position && s.revised_out.is_none())
            .unwrap()
    }

    #[test]
    fn a_plain_answer_without_a_status_finishes_the_step_of_a_minimal_mission() {
        let (app, ava, bea) = setup();
        let (_, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        answer_with(&app, &d, "answered", "Habe es erledigt, alles gut.");
        app.step_after_delegation(d.id);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Done);
        // The plain ask never wakes anybody with a step line.
        assert_eq!(app.step_line_of_delegation(d.id), None);
    }

    #[test]
    fn an_answer_that_says_partial_or_blocked_keeps_the_minimal_step_from_finishing() {
        let (app, ava, bea) = setup();
        let (_, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        answer_with(
            &app,
            &d,
            "answered",
            "Status: teilweise\nErgebnis: Die Hälfte ist geprüft.",
        );
        app.step_after_delegation(d.id);
        let kept = step_of(&app, id, 1);
        assert_ne!(kept.status, StepStatus::Done);
        assert_ne!(kept.status, StepStatus::Blocked);
        assert_eq!(
            app.db.mission_events(id, 0).last().unwrap().kind,
            EventKind::Note
        );
        // `blockiert` still blocks, as with a plan.
        let (app, ava, bea) = setup();
        let (_, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        answer_with(
            &app,
            &d,
            "answered",
            "Status: blockiert\nErgebnis: Nichts.\nWas fehlt: Zugang",
        );
        app.step_after_delegation(d.id);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Blocked);
    }

    #[test]
    fn a_silent_answer_blocks_the_step_and_only_a_plan_wakes_the_asker() {
        // Minimal mission: the step is blocked, the delivery text stays what it always was.
        let (app, ava, bea) = setup();
        let (_, d) = minimal_with_delegation(&app, &ava, &bea);
        let id = latest(&app, &ava).mission.id;
        answer_with(&app, &d, "answered", "");
        app.step_after_delegation(d.id);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Blocked);
        assert_eq!(app.step_line_of_delegation(d.id), None);
        // Plan: blocked, and the step line that wakes the asker is there.
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, m.mission.id, 1).unwrap();
        answer_with(&app, &d, "answered", "");
        app.step_after_delegation(d.id);
        assert_eq!(step_of(&app, m.mission.id, 1).status, StepStatus::Blocked);
        assert!(app.step_line_of_delegation(d.id).is_some());
    }

    /// Plan with two steps, the first one linked to an open delegation of Ava to Bea.
    fn planned_with_open_delegation(app: &App, ava: &Bot, bea: &Bot) -> (MissionId, Delegation) {
        user_turn(app, ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let d = delegation(app, ava, bea, "k1");
        app.db.link_delegation(d.id, m.mission.id, 1).unwrap();
        (m.mission.id, d)
    }

    fn handled(app: &App, id: MissionId, d: &Delegation) -> usize {
        app.db
            .mission_events(id, 0)
            .iter()
            .filter(|e| e.kind != EventKind::DelegationLinked && e.data["delegationId"] == d.id)
            .count()
    }

    // A runtime, because delivering an end queues a turn; nothing awaits, so it never runs.
    #[tokio::test]
    async fn stopping_the_asked_orbi_blocks_the_step() {
        let (app, ava, bea) = setup();
        let (id, d) = planned_with_open_delegation(&app, &ava, &bea);
        app.end_delegations_to(&bea.id, "cancelled", "Bea wurde gestoppt.");
        let blocked = step_of(&app, id, 1);
        assert_eq!(blocked.status, StepStatus::Blocked);
        assert!(blocked.note.unwrap().contains("abgebrochen"));
        assert_eq!(handled(&app, id, &d), 1);
    }

    #[test]
    fn stopping_the_asker_blocks_the_step_of_its_delegation() {
        let (app, ava, bea) = setup();
        let (id, d) = planned_with_open_delegation(&app, &ava, &bea);
        let kills = app.cancel_delegations_from(&ava.id);
        app.stop_runs(&kills);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Blocked);
        assert_eq!(handled(&app, id, &d), 1);
    }

    // A runtime, because delivering an end queues a turn; nothing awaits, so it never runs.
    #[tokio::test]
    async fn the_sweep_blocks_the_step_of_an_expired_delegation() {
        let (app, ava, bea) = setup();
        let (id, d) = planned_with_open_delegation(&app, &ava, &bea);
        app.db
            .conn()
            .execute(
                "UPDATE delegations SET deadline = 1 WHERE id = ?",
                rusqlite::params![d.id],
            )
            .unwrap();
        app.sweep_delegations();
        let blocked = step_of(&app, id, 1);
        assert_eq!(blocked.status, StepStatus::Blocked);
        assert!(blocked.note.unwrap().contains("abgelaufen"));
        assert_eq!(handled(&app, id, &d), 1);
    }

    #[test]
    fn recovery_applies_an_end_the_server_missed_exactly_once() {
        let (app, ava, bea) = setup();
        let (id, d) = planned_with_open_delegation(&app, &ava, &bea);
        // The delegation ended, then the server stopped before the step moved.
        answer_with(
            &app,
            &d,
            "answered",
            "Status: fertig\nErgebnis: ok\nBelege: https://example.com/x",
        );
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Todo);
        assert_eq!(app.db.delegation_ends_to_apply(), [d.id]);
        app.recover_step_effects(REPORT_GRACE_MS);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Done);
        assert_eq!(handled(&app, id, &d), 1);
        // A second start changes nothing.
        let before = app.db.mission_events(id, 0).len();
        assert!(app.db.delegation_ends_to_apply().is_empty());
        app.recover_step_effects(REPORT_GRACE_MS);
        assert_eq!(app.db.mission_events(id, 0).len(), before);
        // A delegation that still runs, or one of an ended mission, is left alone.
        let open = delegation(&app, &ava, &bea, "k2");
        app.db.link_delegation(open.id, id, 2).unwrap();
        assert!(app.db.delegation_ends_to_apply().is_empty());
    }

    #[test]
    fn an_end_that_only_became_a_note_counts_as_handled() {
        let (app, ava, bea) = setup();
        let (id, d) = planned_with_open_delegation(&app, &ava, &bea);
        answer_with(&app, &d, "answered", "Status: teilweise\nErgebnis: halb");
        app.step_after_delegation(d.id);
        assert_eq!(handled(&app, id, &d), 1);
        assert!(app.db.delegation_ends_to_apply().is_empty());
    }

    #[test]
    fn a_stale_cancel_clears_the_mirrored_note_of_a_plan() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert!(app.db.task_note(&ava.id).is_some());
        let old = crate::db::now() - MISSION_STALE_MS - 1000;
        app.db
            .conn()
            .execute(
                "UPDATE missions SET updated_at = ? WHERE id = ?",
                rusqlite::params![old, m.mission.id],
            )
            .unwrap();
        assert!(app.turn_mission(&ava.id).unwrap().is_none());
        assert!(app.db.task_note(&ava.id).is_none());
    }

    #[test]
    fn a_stop_clears_the_mirrored_note_of_a_plan_but_not_a_note_without_one() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let m = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        assert!(app.db.task_note(&ava.id).is_some());
        app.stop_plan(&ChatRef::Direct(ava.id.clone()));
        let stopped = app.db.mission(m.mission.id).unwrap();
        assert_eq!(stopped.mission.status, MissionStatus::Cancelled);
        // The next turn's prompt must not bring the stopped plan back.
        assert!(app.db.task_note(&ava.id).is_none());

        // Without an open plan a stop leaves the Orbi's own note alone.
        let own = TaskNote {
            goal: "eigenes Ziel".into(),
            done: String::new(),
            next: "weiter".into(),
            revision: 1,
            updated_at: 1,
        };
        app.db.put_task_note(&bea.id, &own).unwrap();
        app.stop_plan(&ChatRef::Direct(bea.id.clone()));
        assert_eq!(app.db.task_note(&bea.id).unwrap().goal, "eigenes Ziel");
    }

    #[test]
    fn a_plan_on_a_minimal_mission_takes_title_and_replaces_every_open_step() {
        let (app, ava, bea) = setup();
        let (_, d) = minimal_with_delegation(&app, &ava, &bea);
        let minimal = latest(&app, &ava);
        let id = minimal.mission.id;
        // Step 1 is blocked and still replaced by the plan.
        answer_with(&app, &d, "failed", "");
        app.step_after_delegation(d.id);
        assert_eq!(step_of(&app, id, 1).status, StepStatus::Blocked);
        let mut request = plan("Neues Ziel", &["a", "b"]);
        request.title = Some("Mein Titel".into());
        let planned = app.plan_mission(&ava.id, request).unwrap();
        assert_eq!(planned.mission.id, id);
        assert_eq!(planned.mission.title, "Mein Titel");
        let live: Vec<_> = planned
            .active_steps()
            .map(|s| (s.position, s.status))
            .collect();
        assert_eq!(live, [(2, StepStatus::Todo), (3, StepStatus::Todo)]);
        // Without --title the goal names the mission.
        let (app, ava, bea) = setup();
        minimal_with_delegation(&app, &ava, &bea);
        let planned = app.plan_mission(&ava.id, plan("Das Ziel", &["a"])).unwrap();
        assert_eq!(planned.mission.title, "Das Ziel");
    }

    #[test]
    fn plan_new_with_a_bad_plan_keeps_the_old_mission() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let old = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let mut no_criterion = plan("Neu", &["x"]);
        no_criterion.new = true;
        no_criterion.done_when.clear();
        assert!(matches!(
            app.plan_mission(&ava.id, no_criterion),
            Err(MissionCallError::DoneWhenRequired)
        ));
        let mut no_steps = plan("Neu", &[]);
        no_steps.new = true;
        assert!(app.plan_mission(&ava.id, no_steps).is_err());
        let mut too_many = plan("Neu", &["x"]);
        too_many.new = true;
        too_many.steps = (0..40).map(|i| step(&format!("s{i}"))).collect();
        assert!(app.plan_mission(&ava.id, too_many).is_err());
        let kept = latest(&app, &ava);
        assert_eq!(kept.mission.id, old.mission.id);
        assert_eq!(kept.mission.status, MissionStatus::Running);
        assert!(app.db.task_note(&ava.id).is_some());
        // A good one replaces it.
        let mut good = plan("Neu", &["x"]);
        good.new = true;
        let fresh = app.plan_mission(&ava.id, good).unwrap();
        assert_ne!(fresh.mission.id, old.mission.id);
        assert_eq!(
            app.db.mission(old.mission.id).unwrap().mission.status,
            MissionStatus::Cancelled
        );
    }

    #[test]
    fn a_replaced_step_is_not_found_and_a_plan_without_a_run_says_so() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        app.plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let mut again = plan("Ziel", &["neu"]);
        again.revise = Some("anders".into());
        app.plan_mission(&ava.id, again).unwrap();
        assert!(matches!(
            app.move_mission_step(&ava.id, 1, StepAction::Start),
            Err(MissionCallError::Store(MissionError::NotFound))
        ));
        let (app, _, bea) = setup();
        assert!(matches!(
            app.plan_mission(&bea.id, plan("Ziel", &["a"])),
            Err(MissionCallError::NoRun)
        ));
    }

    /// The `mission` events received so far: (mission id, changed from, changed to).
    fn mission_events_of(
        rx: &mut tokio::sync::broadcast::Receiver<(u64, String)>,
    ) -> Vec<(i64, Option<(String, String)>)> {
        let mut out = Vec::new();
        while let Ok((_, text)) = rx.try_recv() {
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            if v["type"] != "mission" {
                continue;
            }
            let changed = v["changed"].as_object().map(|c| {
                (
                    c["from"].as_str().unwrap().to_string(),
                    c["to"].as_str().unwrap().to_string(),
                )
            });
            out.push((v["mission"]["id"].as_i64().unwrap(), changed));
        }
        out
    }

    #[test]
    fn every_write_sends_one_mission_event_and_changed_only_on_a_status_move() {
        let (app, ava, bea) = setup();
        let (mut rx, _, _) = app.subscribe_events(None);
        user_turn(&app, &ava);
        let made = app
            .plan_mission(&ava.id, plan("Ziel", &["a", "b"]))
            .unwrap();
        let id = made.mission.id;
        // The plan makes the mission: one write, one event.
        assert_eq!(mission_events_of(&mut rx), [(id, None)]);
        app.move_mission_step(&ava.id, 1, StepAction::Start)
            .unwrap();
        assert_eq!(mission_events_of(&mut rx), [(id, None)]);
        app.move_mission_step(&ava.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        assert_eq!(mission_events_of(&mut rx), [(id, None)]);
        // A refused write pushes nothing.
        assert!(
            app.move_mission_step(&ava.id, 1, StepAction::Start)
                .is_err()
        );
        assert!(mission_events_of(&mut rx).is_empty());
        // A linked delegation puts a lane on the mission.
        let d = delegation(&app, &ava, &bea, "k1");
        app.db.link_delegation(d.id, id, 2).unwrap();
        app.move_mission_step(&ava.id, 2, StepAction::Start)
            .unwrap();
        mission_events_of(&mut rx);
        end(&app, &d, "answered");
        app.step_after_delegation(d.id);
        let seen = mission_events_of(&mut rx);
        assert!(
            !seen.is_empty() && seen.iter().all(|(_, c)| c.is_none()),
            "{seen:?}"
        );
        let view = app.mission_view_of(id).unwrap();
        assert_eq!(view.lanes.len(), 1);
        assert_eq!(view.lanes[0].task, "b");
        // The close moves the status once: changed carries from and to.
        let _ = app.move_mission_step(&ava.id, 2, StepAction::Start);
        app.move_mission_step(&ava.id, 2, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        mission_events_of(&mut rx);
        app.end_mission(&ava.id, Outcome::Done).unwrap();
        let seen = mission_events_of(&mut rx);
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!(seen[0].1, Some(("running".into(), "done".into())));
    }

    #[test]
    fn the_report_is_saved_once_after_the_closing_bubble() {
        let (app, ava, _) = setup();
        let started = crate::db::now() - 1;
        let msg = user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a"]))
            .unwrap()
            .mission
            .id;
        app.move_mission_step(&ava.id, 1, StepAction::Start)
            .unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        app.end_mission(&ava.id, Outcome::Done).unwrap();
        // The closing words come after `finish`.
        let bubble = app
            .db
            .add_message(
                &ava.id,
                "bot",
                "Alles erledigt. Schau mal rein.",
                None,
                false,
                None,
            )
            .unwrap();
        let (mut rx, _, _) = app.subscribe_events(None);
        // A turn that did not end well saves it too.
        app.mission_after_turn(&ava.id, &msg, None, false, started);
        let seen = mission_events_of(&mut rx);
        assert_eq!(seen, [(id, None)]);
        let view = app.mission_view_of(id).unwrap();
        assert!(view.report_at.unwrap() > bubble.created_at);
        let report = view.report.unwrap();
        assert_eq!(report.result, "Alles erledigt. Schau mal rein.");
        // Exactly once: another turn end writes and pushes nothing.
        app.mission_after_turn(&ava.id, &msg, None, true, started);
        assert!(mission_events_of(&mut rx).is_empty());
        // A turn that serves a delegation never saves a report.
        let (app2, ava2, _) = setup();
        let msg2 = user_turn(&app2, &ava2);
        app2.plan_mission(&ava2.id, plan("Z", &["a"])).unwrap();
        app2.move_mission_step(&ava2.id, 1, StepAction::Start)
            .unwrap();
        app2.move_mission_step(&ava2.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        app2.end_mission(&ava2.id, Outcome::Done).unwrap();
        app2.mission_after_turn(&ava2.id, &msg2, Some(5), true, started);
        let m = latest(&app2, &ava2);
        assert!(app2.db.report_of(m.mission.id).is_none());
    }

    #[test]
    fn a_fresh_report_is_saved_at_a_start_without_waiting_and_by_the_sweep_after_the_grace() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a"]))
            .unwrap()
            .mission
            .id;
        app.move_mission_step(&ava.id, 1, StepAction::Start)
            .unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        app.end_mission(&ava.id, Outcome::Done).unwrap();
        // The sweep leaves a fresh end to its own turn.
        app.recover_reports(REPORT_GRACE_MS);
        assert!(app.db.report_of(id).is_none());
        // A start has no open turn: no waiting.
        app.recover_step_effects(0);
        assert!(app.db.report_of(id).is_some());
        // And an old end is the sweep's.
        let (app2, ava2, _) = setup();
        user_turn(&app2, &ava2);
        let id2 = app2
            .plan_mission(&ava2.id, plan("Zwei", &["a"]))
            .unwrap()
            .mission
            .id;
        app2.move_mission_step(&ava2.id, 1, StepAction::Start)
            .unwrap();
        app2.move_mission_step(&ava2.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        app2.end_mission(&ava2.id, Outcome::Done).unwrap();
        let old = crate::db::now() - REPORT_GRACE_MS - 1000;
        app2.db
            .conn()
            .execute(
                "UPDATE missions SET finished_at = ? WHERE id = ?",
                rusqlite::params![old, id2],
            )
            .unwrap();
        app2.recover_reports(REPORT_GRACE_MS);
        assert!(app2.db.report_of(id2).is_some());
    }

    #[test]
    fn a_delegation_that_starts_working_pushes_its_mission() {
        let (app, ava, bea) = setup();
        user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a"]))
            .unwrap()
            .mission
            .id;
        let d = delegation(&app, &ava, &bea, "k-push");
        app.db.link_delegation(d.id, id, 1).unwrap();
        let (mut rx, _, _) = app.subscribe_events(None);
        app.push_mission_of_delegation(d.id);
        assert_eq!(mission_events_of(&mut rx), [(id, None)]);
        // A plain delegation has no mission: nothing is pushed.
        let plain = delegation(&app, &ava, &bea, "k-plain");
        app.push_mission_of_delegation(plain.id);
        assert!(mission_events_of(&mut rx).is_empty());
    }

    #[test]
    fn two_writes_after_each_other_announce_each_status_change_once() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a"]))
            .unwrap()
            .mission
            .id;
        let (mut rx, _, _) = app.subscribe_events(None);
        app.mission_write(id, |db| {
            db.set_mission_status(id, MissionStatus::WaitingUser, None)
        })
        .unwrap();
        app.mission_write(id, |db| db.add_mission_note_for(id, None, "x", None))
            .unwrap();
        let seen = mission_events_of(&mut rx);
        assert_eq!(
            seen,
            [
                (
                    id,
                    Some(("running".to_string(), "waiting_user".to_string()))
                ),
                (id, None)
            ]
        );
    }

    #[test]
    fn a_report_without_closing_words_and_the_recovery_fallback() {
        let (app, ava, _) = setup();
        user_turn(&app, &ava);
        let id = app
            .plan_mission(&ava.id, plan("Ziel", &["a"]))
            .unwrap()
            .mission
            .id;
        app.move_mission_step(&ava.id, 1, StepAction::Start)
            .unwrap();
        app.move_mission_step(&ava.id, 1, StepAction::Done(Some(proof(ProofKind::Text))))
            .unwrap();
        app.end_mission(&ava.id, Outcome::Done).unwrap();
        // Too fresh: nothing yet.
        app.recover_step_effects(REPORT_GRACE_MS);
        assert!(app.db.report_of(id).is_none());
        let old = crate::db::now() - REPORT_GRACE_MS - 1000;
        app.db
            .conn()
            .execute(
                "UPDATE missions SET finished_at = ? WHERE id = ?",
                rusqlite::params![old, id],
            )
            .unwrap();
        app.recover_step_effects(REPORT_GRACE_MS);
        let (at, text) = app.db.report_of(id).unwrap();
        assert!(at > 0 && text.is_none());
        assert!(app.mission_view_of(id).unwrap().report.is_some());
    }

    #[test]
    fn deleting_an_orbi_ends_its_open_plan() {
        let (app, _, bea) = setup();
        user_turn(&app, &bea);
        let plan = plan("Umzug", &["Kisten", "Wagen"]);
        let id = app.plan_mission(&bea.id, plan).unwrap().mission.id;
        app.state().get_mut(&bea.id).unwrap().run = None;
        assert!(app.delete_bot(&bea.id).unwrap());
        let status = app.db.mission(id).unwrap().mission.status;
        assert_eq!(status, MissionStatus::Cancelled);
    }

    /// Its plan in a group, too: no member would end it, and the group could not be cleared.
    #[test]
    fn deleting_an_orbi_ends_its_open_plan_in_a_group() {
        let team = |app: &App, members: &[&Bot]| {
            let ids: Vec<String> = members.iter().map(|b| b.id.clone()).collect();
            app.db.save_group(None, Some("Team"), Some(&ids)).unwrap()
        };
        let plan_in = |app: &App, bot: &Bot, group: &str| {
            run_with(app, &bot.id, |r| {
                r.turn = 90;
                r.group = Some(group.to_string());
            });
            let made = app
                .plan_mission(&bot.id, plan("Umzug", &["Kisten", "Wagen"]))
                .unwrap();
            app.state().get_mut(&bot.id).unwrap().run = None;
            assert_eq!(made.mission.chat, ChatRef::Group(group.to_string()));
            made.mission.id
        };
        let status = |app: &App, id| app.db.mission(id).unwrap().mission.status;

        for alone in [false, true] {
            let (app, ava, bea) = setup();
            let group = match alone {
                false => team(&app, &[&ava, &bea]),
                true => team(&app, &[&bea]),
            };
            let id = plan_in(&app, &bea, &group);
            assert!(app.delete_bot(&bea.id).unwrap());
            assert_eq!(status(&app, id), MissionStatus::Cancelled, "alone: {alone}");
            assert!(app.current_mission(&ChatRef::Group(group)).is_none());
        }

        // The plan of a member that stays goes on.
        let (app, ava, bea) = setup();
        let group = team(&app, &[&ava, &bea]);
        let id = plan_in(&app, &ava, &group);
        assert!(app.delete_bot(&bea.id).unwrap());
        assert_eq!(status(&app, id), MissionStatus::Running);

        // While another member works, it can end the plan itself. With the last one the plan goes.
        let (app, ava, bea) = setup();
        let group = team(&app, &[&ava, &bea]);
        let id = plan_in(&app, &bea, &group);
        let card = json!({ "groupId": group });
        app.db
            .add_message(&ava.id, "group", "", Some(&card), false, Some("queued"))
            .unwrap();
        assert!(app.delete_bot(&bea.id).unwrap());
        assert_eq!(status(&app, id), MissionStatus::Running);
        assert!(app.delete_bot(&ava.id).unwrap());
        assert_eq!(status(&app, id), MissionStatus::Cancelled);
    }
}
