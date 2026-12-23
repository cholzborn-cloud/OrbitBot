//! Missions, their steps and their event log in SQLite.
//!
//! Every write is one transaction: one conditional UPDATE plus exactly one event row, so a failed
//! event write undoes the change. `mission_events` can only grow (triggers refuse UPDATE and
//! DELETE). The revision of a plan is the only optimistic counter; only `set_plan` moves it.
//!
//! Locking: a method takes the connection once and works on `&Connection` helpers. It never
//! calls another `Db` method meanwhile, because the lock is not reentrant.

use super::view::LaneInput;
use super::{
    ChatRef, Event, EventKind, MAX_STEPS, MAX_TITLE_CHARS, Missing, Mission, MissionError,
    MissionId, MissionStatus, MissionWithSteps, NewMission, NewStep, Owner, PlanChange, Proof,
    ProofKind, Step, StepStatus, gate, state,
};
use crate::db::{Db, now};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::str::FromStr;

/// Additive columns of later phases, added after [`SCHEMA`] on every start: the saved final
/// report of a mission (`report_at`, `report_text`, phase 3).
pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    let mut have = std::collections::HashSet::new();
    {
        let mut statement = c.prepare("PRAGMA table_info(missions)")?;
        let names = statement.query_map([], |r| r.get::<_, String>(1))?;
        for name in names {
            have.insert(name?);
        }
    }
    for (column, kind) in [("report_at", "INTEGER"), ("report_text", "TEXT")] {
        if !have.contains(column) {
            c.execute(
                &format!("ALTER TABLE missions ADD COLUMN {column} {kind}"),
                [],
            )?;
        }
    }
    Ok(())
}

/// Tables, indexes and triggers of the mission module. Idempotent; run on every start after the
/// `delegations` columns exist.
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS missions (id INTEGER PRIMARY KEY AUTOINCREMENT, chat_kind TEXT NOT NULL,
  chat_id TEXT NOT NULL, owner_bot TEXT NOT NULL, title TEXT NOT NULL, goal TEXT NOT NULL DEFAULT '',
  done_when TEXT NOT NULL DEFAULT '', status TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0,
  origin_message INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, finished_at INTEGER);
CREATE INDEX IF NOT EXISTS missions_chat ON missions(chat_kind, chat_id, id);
CREATE INDEX IF NOT EXISTS missions_status ON missions(status);
CREATE UNIQUE INDEX IF NOT EXISTS missions_origin ON missions(chat_kind, chat_id, origin_message)
  WHERE origin_message IS NOT NULL;
CREATE TABLE IF NOT EXISTS mission_steps (id INTEGER PRIMARY KEY AUTOINCREMENT,
  mission_id INTEGER NOT NULL REFERENCES missions(id), position INTEGER NOT NULL, title TEXT NOT NULL,
  owner TEXT, status TEXT NOT NULL DEFAULT 'todo', proof_kind TEXT, proof TEXT, note TEXT,
  attempts INTEGER NOT NULL DEFAULT 0, revised_out INTEGER, started_at INTEGER, finished_at INTEGER,
  updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS mission_steps_mission ON mission_steps(mission_id, position);
CREATE TABLE IF NOT EXISTS mission_events (id INTEGER PRIMARY KEY AUTOINCREMENT,
  mission_id INTEGER NOT NULL REFERENCES missions(id), step_id INTEGER, kind TEXT NOT NULL, text TEXT,
  data TEXT NOT NULL DEFAULT '{}', at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS mission_events_mission ON mission_events(mission_id, id);
CREATE TRIGGER IF NOT EXISTS mission_events_no_update BEFORE UPDATE ON mission_events
  BEGIN SELECT RAISE(ABORT, 'mission_events is append-only'); END;
CREATE TRIGGER IF NOT EXISTS mission_events_no_delete BEFORE DELETE ON mission_events
  BEGIN SELECT RAISE(ABORT, 'mission_events is append-only'); END;
CREATE INDEX IF NOT EXISTS delegations_mission ON delegations(mission_id) WHERE mission_id IS NOT NULL;
";

type Res<T> = Result<T, MissionError>;

/// The SQL list of the terminal mission states. Checked against `MissionStatus` in the tests.
const TERMINAL: &str = "'done', 'failed', 'cancelled'";

/// `'a', 'b'` for an `IN (...)` list. The words are static enum names, never user input.
fn in_list<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    words
        .into_iter()
        .map(|word| format!("'{word}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

// Reading rows. A value this code does not know becomes a conversion error, never a guess.

#[derive(Debug)]
struct BadValue {
    column: String,
    value: String,
}

impl std::fmt::Display for BadValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "unknown value {:?} in column {}",
            self.value, self.column
        )
    }
}

impl std::error::Error for BadValue {}

fn bad(row: &Row, column: &str, value: &str) -> rusqlite::Error {
    let index = row.as_ref().column_index(column).unwrap_or(0);
    rusqlite::Error::FromSqlConversionFailure(
        index,
        Type::Text,
        Box::new(BadValue {
            column: column.to_string(),
            value: value.to_string(),
        }),
    )
}

fn parse<T: FromStr>(row: &Row, column: &str) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    text.parse().map_err(|_| bad(row, column, &text))
}

fn parse_opt<T: FromStr>(row: &Row, column: &str) -> rusqlite::Result<Option<T>> {
    match row.get::<_, Option<String>>(column)? {
        None => Ok(None),
        Some(text) => text.parse().map(Some).map_err(|_| bad(row, column, &text)),
    }
}

fn mission_row(r: &Row) -> rusqlite::Result<Mission> {
    let kind: String = r.get("chat_kind")?;
    let chat_id: String = r.get("chat_id")?;
    let chat = ChatRef::from_parts(&kind, chat_id).ok_or_else(|| bad(r, "chat_kind", &kind))?;
    Ok(Mission {
        id: r.get("id")?,
        chat,
        owner: r.get("owner_bot")?,
        title: r.get("title")?,
        goal: r.get("goal")?,
        done_when: r.get("done_when")?,
        status: parse(r, "status")?,
        revision: r.get("revision")?,
        origin_message: r.get("origin_message")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        finished_at: r.get("finished_at")?,
    })
}

fn step_row(r: &Row) -> rusqlite::Result<Step> {
    let owner = match r.get::<_, Option<String>>("owner")? {
        None => None,
        Some(text) => Some(Owner::from_db(&text).ok_or_else(|| bad(r, "owner", &text))?),
    };
    let proof = match r.get::<_, Option<String>>("proof")? {
        None => None,
        Some(text) => Some(serde_json::from_str(&text).map_err(|_| bad(r, "proof", &text))?),
    };
    Ok(Step {
        id: r.get("id")?,
        mission_id: r.get("mission_id")?,
        position: r.get("position")?,
        title: r.get("title")?,
        owner,
        status: parse(r, "status")?,
        proof_kind: parse_opt(r, "proof_kind")?,
        proof,
        note: r.get("note")?,
        attempts: r.get("attempts")?,
        revised_out: r.get("revised_out")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        updated_at: r.get("updated_at")?,
    })
}

fn event_row(r: &Row) -> rusqlite::Result<Event> {
    let data: String = r.get("data")?;
    Ok(Event {
        id: r.get("id")?,
        mission_id: r.get("mission_id")?,
        step_id: r.get("step_id")?,
        kind: parse(r, "kind")?,
        text: r.get("text")?,
        data: serde_json::from_str(&data).map_err(|_| bad(r, "data", &data))?,
        at: r.get("at")?,
    })
}

// Helpers on a plain connection, so a method can run them inside its own transaction.

fn load_mission(c: &Connection, id: MissionId) -> rusqlite::Result<Option<Mission>> {
    c.query_row("SELECT * FROM missions WHERE id = ?", [id], mission_row)
        .optional()
}

fn load_steps(c: &Connection, id: MissionId) -> rusqlite::Result<Vec<Step>> {
    let mut statement =
        c.prepare("SELECT * FROM mission_steps WHERE mission_id = ? ORDER BY position, id")?;
    statement.query_map([id], step_row)?.collect()
}

fn load_full(c: &Connection, id: MissionId) -> rusqlite::Result<Option<MissionWithSteps>> {
    match load_mission(c, id)? {
        None => Ok(None),
        Some(mission) => Ok(Some(MissionWithSteps {
            steps: load_steps(c, id)?,
            mission,
        })),
    }
}

fn load_step(c: &Connection, id: MissionId, position: i64) -> rusqlite::Result<Option<Step>> {
    c.query_row(
        "SELECT * FROM mission_steps WHERE mission_id = ? AND position = ? ORDER BY id LIMIT 1",
        params![id, position],
        step_row,
    )
    .optional()
}

fn insert_event(
    c: &Connection,
    mission_id: MissionId,
    step_id: Option<i64>,
    kind: EventKind,
    text: Option<&str>,
    data: Value,
    at: i64,
) -> rusqlite::Result<Event> {
    c.execute(
        "INSERT INTO mission_events (mission_id, step_id, kind, text, data, at) VALUES (?, ?, ?, ?, ?, ?)",
        params![mission_id, step_id, kind.as_str(), text, data.to_string(), at],
    )?;
    Ok(Event {
        id: c.last_insert_rowid(),
        mission_id,
        step_id,
        kind,
        text: text.map(str::to_string),
        data,
        at,
    })
}

fn touch(c: &Connection, id: MissionId, at: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE missions SET updated_at = ? WHERE id = ?",
        params![at, id],
    )?;
    Ok(())
}

fn insert_step(
    c: &Connection,
    mission_id: MissionId,
    position: i64,
    step: &NewStep,
    at: i64,
) -> rusqlite::Result<i64> {
    c.execute(
        "INSERT INTO mission_steps (mission_id, position, title, owner, proof_kind, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
        params![
            mission_id,
            position,
            step.title,
            step.owner.as_ref().map(Owner::to_db),
            step.proof_kind.map(ProofKind::as_str),
            at
        ],
    )?;
    Ok(c.last_insert_rowid())
}

fn next_position(c: &Connection, mission_id: MissionId) -> rusqlite::Result<i64> {
    c.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM mission_steps WHERE mission_id = ?",
        [mission_id],
        |r| r.get(0),
    )
}

// Checking input.

fn clean_title(text: &str) -> Res<String> {
    let title = text.trim();
    if title.is_empty() {
        return Err(MissionError::Invalid("The title is empty"));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(MissionError::Invalid("The title is too long"));
    }
    Ok(title.to_string())
}

fn clean_reason(text: &str) -> Res<&str> {
    let reason = text.trim();
    if reason.is_empty() {
        return Err(MissionError::Invalid("A reason is required"));
    }
    Ok(reason)
}

fn clean_steps(steps: &[NewStep]) -> Res<Vec<NewStep>> {
    if steps.len() > MAX_STEPS {
        return Err(MissionError::Invalid("Too many steps"));
    }
    steps
        .iter()
        .map(|step| {
            if matches!(&step.owner, Some(Owner::Orbi(id)) if id.is_empty()) {
                return Err(MissionError::Invalid("The step owner is empty"));
            }
            Ok(NewStep {
                title: clean_title(&step.title)?,
                ..step.clone()
            })
        })
        .collect()
}

/// A mission that cannot change any more answers every step action with this.
fn refuse_terminal(mission: &Mission, wanted: &'static str) -> Res<()> {
    if mission.status.is_terminal() {
        return Err(MissionError::WrongState {
            current: mission.status.as_str(),
            wanted,
        });
    }
    Ok(())
}

/// One step moving to a new status, with what it carries along.
struct StepMove<'a> {
    to: StepStatus,
    kind: EventKind,
    reason: Option<&'a str>,
    proof: Option<&'a Proof>,
    /// The delegation whose end causes this move; its id goes into the event.
    delegation: Option<i64>,
}

impl Db {
    // Writing.

    /// Creates a mission with its first steps. A second call with the same chat and
    /// `origin_message` returns the existing mission. Revision 1 for a real plan, 0 for the
    /// minimal one (no steps, or just the title as the only step).
    pub fn create_mission(&self, new: &NewMission) -> Res<MissionWithSteps> {
        let title = clean_title(&new.title)?;
        if !matches!(new.status, MissionStatus::Planning | MissionStatus::Running) {
            return Err(MissionError::Invalid(
                "A new mission starts in planning or running",
            ));
        }
        if new.owner.trim().is_empty() || new.chat.id().is_empty() {
            return Err(MissionError::Invalid("The owner or the chat is empty"));
        }
        let steps = clean_steps(&new.steps)?;
        let minimal = match steps.as_slice() {
            [] => true,
            [only] => only.title == title,
            _ => false,
        };
        let revision = i64::from(!minimal);
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        if let Some(origin) = new.origin_message
            && let Some(existing) = tx
                .query_row(
                    "SELECT id FROM missions WHERE chat_kind = ? AND chat_id = ? AND origin_message = ?",
                    params![new.chat.kind(), new.chat.id(), origin],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
        {
            return load_full(&tx, existing)?.ok_or(MissionError::NotFound);
        }
        tx.execute(
            "INSERT INTO missions (chat_kind, chat_id, owner_bot, title, goal, done_when, status, revision, origin_message, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
            params![
                new.chat.kind(),
                new.chat.id(),
                new.owner.trim(),
                title,
                new.goal.trim(),
                new.done_when.trim(),
                new.status.as_str(),
                revision,
                new.origin_message,
                at
            ],
        )?;
        let id = tx.last_insert_rowid();
        for (index, step) in steps.iter().enumerate() {
            insert_step(&tx, id, index as i64 + 1, step, at)?;
        }
        insert_event(
            &tx,
            id,
            None,
            EventKind::Created,
            None,
            json!({"revision": revision, "steps": steps.len(), "status": new.status.as_str()}),
            at,
        )?;
        let created = load_full(&tx, id)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(created)
    }

    /// Replaces the open part of the plan. `expected_revision` must be the current one. Revision 0
    /// needs no reason, every later change does. Open `todo` steps are skipped and marked as
    /// revised out; done, running, blocked and failed steps stay; new steps go to the end. The
    /// first plan of a minimal mission (revision 0, at most its one placeholder step) replaces
    /// that step whatever its state.
    pub fn set_plan(
        &self,
        id: MissionId,
        expected_revision: i64,
        change: &PlanChange,
    ) -> Res<MissionWithSteps> {
        self.set_plan_titled(id, expected_revision, change, None)
    }

    /// Like `set_plan`; on the first plan (revision 0) `title` also becomes the title of the
    /// mission, in the same transaction.
    pub fn set_plan_titled(
        &self,
        id: MissionId,
        expected_revision: i64,
        change: &PlanChange,
        title: Option<&str>,
    ) -> Res<MissionWithSteps> {
        let title = title.map(clean_title).transpose()?;
        let steps = clean_steps(&change.steps)?;
        let reason = change
            .reason
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty());
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let mission = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        refuse_terminal(&mission, "plan")?;
        if mission.revision != expected_revision {
            return Err(MissionError::StaleRevision {
                current: mission.revision,
            });
        }
        if steps.is_empty() {
            return Err(MissionError::Invalid("A plan needs at least one step"));
        }
        if reason.is_none() && mission.revision != 0 {
            return Err(MissionError::Invalid(
                "A reason is required to change the plan",
            ));
        }
        // The placeholder step of a minimal mission goes unless it is done; later plans keep what
        // is under way.
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM mission_steps WHERE mission_id = ? AND revised_out IS NULL",
            [id],
            |r| r.get(0),
        )?;
        let replaced = if mission.revision == 0 && active <= 1 {
            "status != 'done'"
        } else {
            "status = 'todo'"
        };
        let kept: i64 = tx.query_row(
            &format!(
                "SELECT COUNT(*) FROM mission_steps WHERE mission_id = ? AND revised_out IS NULL AND NOT ({replaced})"
            ),
            [id],
            |r| r.get(0),
        )?;
        if kept + steps.len() as i64 > MAX_STEPS as i64 {
            return Err(MissionError::Invalid("Too many steps"));
        }
        let revision = mission.revision + 1;
        let changed = tx.execute(
            &format!(
                "UPDATE missions SET goal = ?1, done_when = ?2, revision = ?3, updated_at = ?4 WHERE id = ?5 AND revision = ?6 AND status NOT IN ({TERMINAL})"
            ),
            params![
                change.goal.trim(),
                change.done_when.trim(),
                revision,
                at,
                id,
                expected_revision
            ],
        )?;
        if changed == 0 {
            return Err(Self::diagnose_plan(&tx, id));
        }
        if let Some(title) = &title
            && mission.revision == 0
        {
            tx.execute(
                "UPDATE missions SET title = ? WHERE id = ?",
                params![title, id],
            )?;
        }
        let removed: Vec<i64> = {
            let mut statement = tx.prepare(&format!(
                "SELECT position FROM mission_steps WHERE mission_id = ? AND {replaced} AND revised_out IS NULL ORDER BY position"
            ))?;
            statement
                .query_map([id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        let note = match reason {
            Some(reason) => format!("Plan geändert: {reason}"),
            None => "Plan gesetzt".to_string(),
        };
        tx.execute(
            &format!(
                "UPDATE mission_steps SET status = 'skipped', revised_out = ?1, note = ?2, finished_at = ?3, updated_at = ?3 WHERE mission_id = ?4 AND {replaced} AND revised_out IS NULL"
            ),
            params![revision, note, at, id],
        )?;
        let first = next_position(&tx, id)?;
        for (position, step) in (first..).zip(&steps) {
            insert_step(&tx, id, position, step, at)?;
        }
        let kind = if revision == 1 {
            EventKind::PlanSet
        } else {
            EventKind::PlanRevised
        };
        insert_event(
            &tx,
            id,
            None,
            kind,
            reason,
            json!({"reason": reason, "revision": revision, "removed": removed}),
            at,
        )?;
        let planned = load_full(&tx, id)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(planned)
    }

    /// Checks the title and the steps of a plan the way `create_mission` and `set_plan` will, so a
    /// caller can refuse before it changes anything else.
    pub fn check_plan_input(&self, title: &str, steps: &[NewStep]) -> Res<()> {
        clean_title(title)?;
        if steps.is_empty() {
            return Err(MissionError::Invalid("A plan needs at least one step"));
        }
        clean_steps(steps).map(|_| ())
    }

    /// Why a conditional plan update changed nothing.
    fn diagnose_plan(c: &Connection, id: MissionId) -> MissionError {
        match load_mission(c, id) {
            Ok(Some(mission)) if mission.status.is_terminal() => MissionError::WrongState {
                current: mission.status.as_str(),
                wanted: "plan",
            },
            Ok(Some(mission)) => MissionError::StaleRevision {
                current: mission.revision,
            },
            Ok(None) => MissionError::NotFound,
            Err(error) => error.into(),
        }
    }

    /// Appends one step at the end of the plan. The revision stays.
    pub fn add_step(&self, id: MissionId, step: &NewStep) -> Res<Step> {
        let step = clean_steps(std::slice::from_ref(step))?.remove(0);
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let mission = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        refuse_terminal(&mission, "step_added")?;
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM mission_steps WHERE mission_id = ? AND revised_out IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if active >= MAX_STEPS as i64 {
            return Err(MissionError::Invalid("Too many steps"));
        }
        let position = next_position(&tx, id)?;
        let step_id = insert_step(&tx, id, position, &step, at)?;
        touch(&tx, id, at)?;
        insert_event(
            &tx,
            id,
            Some(step_id),
            EventKind::StepAdded,
            Some(&step.title),
            json!({"position": position}),
            at,
        )?;
        let added = load_step(&tx, id, position)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(added)
    }

    /// Starts a step (also again after it was blocked or failed) and counts the attempt.
    pub fn start_step(&self, id: MissionId, position: i64) -> Res<Step> {
        self.move_step(
            id,
            position,
            StepMove {
                to: StepStatus::Running,
                kind: EventKind::StepStarted,
                reason: None,
                proof: None,
                delegation: None,
            },
        )
    }

    /// Closes a step as done. A step that asks for a proof kind needs a proof with a value.
    pub fn finish_step(&self, id: MissionId, position: i64, proof: Option<&Proof>) -> Res<Step> {
        self.finish_step_for(id, position, proof, None)
    }

    /// Like `finish_step`, for the end of a delegation: the event names the delegation, in the
    /// same transaction as the change.
    pub fn finish_step_for(
        &self,
        id: MissionId,
        position: i64,
        proof: Option<&Proof>,
        delegation: Option<i64>,
    ) -> Res<Step> {
        self.move_step(
            id,
            position,
            StepMove {
                to: StepStatus::Done,
                kind: EventKind::StepDone,
                reason: None,
                proof,
                delegation,
            },
        )
    }

    /// Marks a step as failed. The reason is required.
    pub fn fail_step(&self, id: MissionId, position: i64, reason: &str) -> Res<Step> {
        self.move_reasoned(
            id,
            position,
            StepStatus::Failed,
            EventKind::StepFailed,
            reason,
            None,
        )
    }

    /// Skips a step. The reason is required, the gate asks for it again.
    pub fn skip_step(&self, id: MissionId, position: i64, reason: &str) -> Res<Step> {
        self.move_reasoned(
            id,
            position,
            StepStatus::Skipped,
            EventKind::StepSkipped,
            reason,
            None,
        )
    }

    /// Marks a step as blocked. The reason is required.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only tests and later phases call it without a delegation"
        )
    )]
    pub fn block_step(&self, id: MissionId, position: i64, reason: &str) -> Res<Step> {
        self.block_step_for(id, position, reason, None)
    }

    /// Like `block_step`, for the end of a delegation (see `finish_step_for`).
    pub fn block_step_for(
        &self,
        id: MissionId,
        position: i64,
        reason: &str,
        delegation: Option<i64>,
    ) -> Res<Step> {
        self.move_reasoned(
            id,
            position,
            StepStatus::Blocked,
            EventKind::StepBlocked,
            reason,
            delegation,
        )
    }

    fn move_reasoned(
        &self,
        id: MissionId,
        position: i64,
        to: StepStatus,
        kind: EventKind,
        reason: &str,
        delegation: Option<i64>,
    ) -> Res<Step> {
        let reason = clean_reason(reason)?;
        self.move_step(
            id,
            position,
            StepMove {
                to,
                kind,
                reason: Some(reason),
                proof: None,
                delegation,
            },
        )
    }

    fn move_step(&self, id: MissionId, position: i64, change: StepMove) -> Res<Step> {
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let mission = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        refuse_terminal(&mission, change.to.as_str())?;
        // A step the plan replaced is gone for every caller; only `botctl plan` shows the live ones.
        let step = load_step(&tx, id, position)?
            .filter(|s| s.revised_out.is_none())
            .ok_or(MissionError::NotFound)?;
        if !state::step_sources(change.to).contains(&step.status) {
            return Err(MissionError::WrongState {
                current: step.status.as_str(),
                wanted: change.to.as_str(),
            });
        }
        if change.to == StepStatus::Done {
            let candidate = Step {
                status: StepStatus::Done,
                proof: change.proof.cloned(),
                ..step.clone()
            };
            if let Some(problem) = gate::proof_problem(&candidate, step.position, String::new()) {
                return Err(MissionError::Invalid(match problem {
                    Missing::ProofMissing {
                        kind: ProofKind::UserConfirmed,
                        ..
                    } => "This step needs the confirmation of the user",
                    Missing::ProofMissing { .. } => "This step needs a proof",
                    Missing::ProofWrongKind { .. } => {
                        "The proof is not of the kind this step needs"
                    }
                    _ => "The delegation of this proof is not done",
                }));
            }
        }
        let proof = change.proof.map(serde_json::to_string).transpose();
        let proof = proof.map_err(|_| MissionError::Invalid("The proof cannot be stored"))?;
        let starting = change.to == StepStatus::Running;
        let finishing = matches!(
            change.to,
            StepStatus::Done | StepStatus::Skipped | StepStatus::Failed
        );
        let sources = in_list(state::step_sources(change.to).iter().map(|s| s.as_str()));
        let changed = tx.execute(
            &format!(
                "UPDATE mission_steps SET status = ?1, note = COALESCE(?2, note), proof = COALESCE(?3, proof), attempts = attempts + ?4, started_at = COALESCE(started_at, ?5), finished_at = ?6, updated_at = ?7 WHERE id = ?8 AND status IN ({sources}) AND EXISTS (SELECT 1 FROM missions WHERE id = ?9 AND status NOT IN ({TERMINAL}))"
            ),
            params![
                change.to.as_str(),
                change.reason,
                proof,
                i64::from(starting),
                starting.then_some(at),
                finishing.then_some(at),
                at,
                step.id,
                id
            ],
        )?;
        if changed == 0 {
            return Err(Self::diagnose_step(&tx, id, position, change.to));
        }
        touch(&tx, id, at)?;
        let mut data = json!({
            "position": position,
            "from": step.status.as_str(),
            "to": change.to.as_str(),
            "proof": change.proof.map(|proof| proof.kind.as_str()),
        });
        if let Some(delegation) = change.delegation {
            data["delegationId"] = json!(delegation);
        }
        insert_event(&tx, id, Some(step.id), change.kind, change.reason, data, at)?;
        let moved = load_step(&tx, id, position)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(moved)
    }

    /// Why a conditional step update changed nothing.
    fn diagnose_step(c: &Connection, id: MissionId, position: i64, to: StepStatus) -> MissionError {
        let mission = match load_mission(c, id) {
            Ok(Some(mission)) => mission,
            Ok(None) => return MissionError::NotFound,
            Err(error) => return error.into(),
        };
        if mission.status.is_terminal() {
            return MissionError::WrongState {
                current: mission.status.as_str(),
                wanted: to.as_str(),
            };
        }
        match load_step(c, id, position) {
            Ok(Some(step)) if step.revised_out.is_none() => MissionError::WrongState {
                current: step.status.as_str(),
                wanted: to.as_str(),
            },
            Ok(_) => MissionError::NotFound,
            Err(error) => error.into(),
        }
    }

    /// Moves a mission to a new status along the allowed paths. `Done` also needs the gate to be
    /// open: every active step done or skipped with what it must show.
    pub fn set_mission_status(
        &self,
        id: MissionId,
        to: MissionStatus,
        reason: Option<&str>,
    ) -> Res<Mission> {
        let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let full = load_full(&tx, id)?.ok_or(MissionError::NotFound)?;
        let from = full.mission.status;
        if !state::mission_can_move(from, to) {
            return Err(MissionError::WrongState {
                current: from.as_str(),
                wanted: to.as_str(),
            });
        }
        if to == MissionStatus::Done {
            let missing = gate::check(&full);
            if !missing.is_empty() {
                return Err(MissionError::GateOpen(missing));
            }
        }
        let sources = in_list(state::mission_sources(to).iter().map(|s| s.as_str()));
        let changed = tx.execute(
            &format!(
                "UPDATE missions SET status = ?1, updated_at = ?2, finished_at = ?3 WHERE id = ?4 AND status IN ({sources})"
            ),
            params![to.as_str(), at, to.is_terminal().then_some(at), id],
        )?;
        if changed == 0 {
            let current = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
            return Err(MissionError::WrongState {
                current: current.status.as_str(),
                wanted: to.as_str(),
            });
        }
        insert_event(
            &tx,
            id,
            None,
            EventKind::StatusChanged,
            reason,
            json!({"from": from.as_str(), "to": to.as_str()}),
            at,
        )?;
        let moved = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(moved)
    }

    /// Closes a mission as done in one transaction: it must be `running` or `verifying` (read
    /// fresh). An open gate means `GateOpen` and nothing changes; otherwise
    /// `running -> verifying -> done`, one event each.
    pub fn close_mission_done(&self, id: MissionId, reason: Option<&str>) -> Res<Mission> {
        let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let full = load_full(&tx, id)?.ok_or(MissionError::NotFound)?;
        let from = full.mission.status;
        if !matches!(from, MissionStatus::Running | MissionStatus::Verifying) {
            return Err(MissionError::WrongState {
                current: from.as_str(),
                wanted: MissionStatus::Done.as_str(),
            });
        }
        let missing = gate::check(&full);
        if !missing.is_empty() {
            return Err(MissionError::GateOpen(missing));
        }
        let mut current = from;
        for (to, text) in [
            (MissionStatus::Verifying, None),
            (MissionStatus::Done, reason),
        ] {
            if current == to {
                continue;
            }
            let changed = tx.execute(
                "UPDATE missions SET status = ?1, updated_at = ?2, finished_at = ?3 WHERE id = ?4 AND status = ?5",
                params![to.as_str(), at, to.is_terminal().then_some(at), id, current.as_str()],
            )?;
            if changed == 0 {
                return Err(MissionError::WrongState {
                    current: current.as_str(),
                    wanted: to.as_str(),
                });
            }
            insert_event(
                &tx,
                id,
                None,
                EventKind::StatusChanged,
                text,
                json!({"from": current.as_str(), "to": to.as_str()}),
                at,
            )?;
            current = to;
        }
        let moved = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        tx.commit()?;
        Ok(moved)
    }

    /// Ties a delegation to a step. Works once per delegation.
    pub fn link_delegation(&self, delegation_id: i64, id: MissionId, position: i64) -> Res<()> {
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let mission = load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        refuse_terminal(&mission, "delegation_linked")?;
        let step = load_step(&tx, id, position)?.ok_or(MissionError::NotFound)?;
        if step.revised_out.is_some()
            || matches!(step.status, StepStatus::Done | StepStatus::Skipped)
        {
            return Err(MissionError::WrongState {
                current: step.status.as_str(),
                wanted: "delegation_linked",
            });
        }
        let changed = tx.execute(
            "UPDATE delegations SET mission_id = ?1, step_id = ?2 WHERE id = ?3 AND mission_id IS NULL",
            params![id, step.id, delegation_id],
        )?;
        if changed == 0 {
            let exists = tx
                .query_row(
                    "SELECT 1 FROM delegations WHERE id = ?",
                    [delegation_id],
                    |_| Ok(()),
                )
                .optional()?;
            return Err(match exists {
                Some(()) => MissionError::WrongState {
                    current: "linked",
                    wanted: "delegation_linked",
                },
                None => MissionError::NotFound,
            });
        }
        touch(&tx, id, at)?;
        insert_event(
            &tx,
            id,
            Some(step.id),
            EventKind::DelegationLinked,
            None,
            json!({"delegationId": delegation_id, "position": position}),
            at,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a free note to the log, for the mission or for one step. Allowed after the end too.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only tests and later phases call it without a delegation"
        )
    )]
    pub fn add_mission_note(&self, id: MissionId, position: Option<i64>, text: &str) -> Res<Event> {
        self.add_mission_note_for(id, position, text, None)
    }

    /// Like `add_mission_note`; `delegation` names the delegation whose end the note tells of.
    pub fn add_mission_note_for(
        &self,
        id: MissionId,
        position: Option<i64>,
        text: &str,
        delegation: Option<i64>,
    ) -> Res<Event> {
        let text = text.trim();
        if text.is_empty() {
            return Err(MissionError::Invalid("The note is empty"));
        }
        let at = now();
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        load_mission(&tx, id)?.ok_or(MissionError::NotFound)?;
        let step_id = match position {
            None => None,
            Some(position) => Some(
                load_step(&tx, id, position)?
                    .ok_or(MissionError::NotFound)?
                    .id,
            ),
        };
        touch(&tx, id, at)?;
        let mut data = json!({"position": position});
        if let Some(delegation) = delegation {
            data["delegationId"] = json!(delegation);
        }
        let event = insert_event(&tx, id, step_id, EventKind::Note, Some(text), data, at)?;
        tx.commit()?;
        Ok(event)
    }

    /// Saves the final report once: only the first call for a mission inserts and returns `true`.
    /// `text` is the closing words of the owner, `at` the time the card is placed by.
    pub fn record_report(&self, id: MissionId, text: Option<&str>, at: i64) -> Res<bool> {
        let changed = self.conn().execute(
            "UPDATE missions SET report_at = ?1, report_text = ?2 WHERE id = ?3 AND report_at IS NULL",
            params![at, text, id],
        )?;
        Ok(changed > 0)
    }

    // Reading. Like the rest of db.rs: a failed read is an empty answer.

    /// The saved report of a mission: when it was saved and the closing words, if any.
    pub fn report_of(&self, id: MissionId) -> Option<(i64, Option<String>)> {
        self.conn()
            .query_row(
                "SELECT report_at, report_text FROM missions WHERE id = ?",
                [id],
                |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|(at, text)| at.map(|at| (at, text)))
    }

    /// The newest event id of a mission, 0 without events.
    pub fn last_event_id(&self, id: MissionId) -> i64 {
        self.conn()
            .query_row(
                "SELECT COALESCE(MAX(id), 0) FROM mission_events WHERE mission_id = ?",
                [id],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// Done or failed missions with a plan and no report that ended before `before`.
    pub fn reports_to_recover(&self, before: i64) -> Vec<MissionId> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(
            "SELECT id FROM missions WHERE status IN ('done', 'failed') AND revision >= 1 AND report_at IS NULL AND finished_at <= ? ORDER BY id",
        ) else {
            return Vec::new();
        };
        statement
            .query_map([before], |r| r.get(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Every delegation tied to the mission, oldest first, as the lanes need it.
    pub fn delegations_of_mission(&self, id: MissionId) -> Vec<LaneInput> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(
            "SELECT d.id, d.from_bot, d.to_bot, d.status, s.position, s.title, m.title, d.created_at, d.finished_at, d.reply FROM delegations d JOIN missions m ON m.id = d.mission_id LEFT JOIN mission_steps s ON s.id = d.step_id WHERE d.mission_id = ? ORDER BY d.id",
        ) else {
            return Vec::new();
        };
        statement
            .query_map([id], |r| {
                Ok(LaneInput {
                    id: r.get(0)?,
                    from_bot: r.get(1)?,
                    to_bot: r.get(2)?,
                    status: r.get(3)?,
                    step_position: r.get(4)?,
                    step_title: r.get(5)?,
                    mission_title: r.get(6)?,
                    created_at: r.get(7)?,
                    finished_at: r.get(8)?,
                    reply: r.get(9)?,
                })
            })
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The last text without error the owner wrote in the chat at or after `since`, with its
    /// time. Direct chat: the Orbi's `bot` messages; group: its group messages.
    pub fn owner_text_since(
        &self,
        chat: &ChatRef,
        owner: &str,
        since: i64,
    ) -> Option<(String, i64)> {
        let c = self.conn();
        let found = match chat {
            ChatRef::Direct(bot) => c.query_row(
                "SELECT text, created_at FROM messages WHERE bot_id = ? AND role = 'bot' AND error = 0 AND created_at >= ? AND TRIM(text) != '' ORDER BY id DESC LIMIT 1",
                params![bot, since],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            ),
            ChatRef::Group(group) => c.query_row(
                "SELECT text, created_at FROM group_messages WHERE group_id = ? AND sender = ? AND created_at >= ? AND TRIM(text) != '' ORDER BY id DESC LIMIT 1",
                params![group, owner, since],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            ),
        };
        found.optional().ok().flatten()
    }

    pub fn mission(&self, id: MissionId) -> Option<MissionWithSteps> {
        load_full(&self.conn(), id).ok().flatten()
    }

    /// The newest missions of one chat, newest first.
    pub fn missions_in_chat(&self, chat: &ChatRef, limit: usize) -> Vec<Mission> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(
            "SELECT * FROM missions WHERE chat_kind = ? AND chat_id = ? ORDER BY id DESC LIMIT ?",
        ) else {
            return Vec::new();
        };
        statement
            .query_map(
                params![
                    chat.kind(),
                    chat.id(),
                    i64::try_from(limit).unwrap_or(i64::MAX)
                ],
                mission_row,
            )
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The newest mission of one chat with its steps.
    pub fn latest_mission(&self, chat: &ChatRef) -> Option<MissionWithSteps> {
        let c = self.conn();
        let id: i64 = c
            .query_row(
                "SELECT id FROM missions WHERE chat_kind = ? AND chat_id = ? ORDER BY id DESC LIMIT 1",
                params![chat.kind(), chat.id()],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        load_full(&c, id).ok().flatten()
    }

    /// Every mission that has not ended, over all chats, oldest first.
    pub fn open_missions(&self) -> Vec<Mission> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(&format!(
            "SELECT * FROM missions WHERE status NOT IN ({TERMINAL}) ORDER BY id"
        )) else {
            return Vec::new();
        };
        statement
            .query_map([], mission_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The log of one mission after the event `after_id` (0 for all), oldest first.
    pub fn mission_events(&self, id: MissionId, after_id: i64) -> Vec<Event> {
        let c = self.conn();
        let Ok(mut statement) =
            c.prepare("SELECT * FROM mission_events WHERE mission_id = ? AND id > ? ORDER BY id")
        else {
            return Vec::new();
        };
        statement
            .query_map(params![id, after_id], event_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Ended delegations tied to a step of an open mission whose end has no event yet: the server
    /// stopped between ending the delegation and moving the step. Oldest first.
    pub fn delegation_ends_to_apply(&self) -> Vec<i64> {
        let c = self.conn();
        let Ok(mut statement) = c.prepare(&format!(
            "SELECT d.id FROM delegations d JOIN missions m ON m.id = d.mission_id WHERE d.step_id IS NOT NULL AND d.status NOT IN ('queued', 'running') AND m.status NOT IN ({TERMINAL}) AND NOT EXISTS (SELECT 1 FROM mission_events e WHERE e.mission_id = d.mission_id AND e.kind != 'delegation_linked' AND json_extract(e.data, '$.delegationId') = d.id) ORDER BY d.id"
        )) else {
            return Vec::new();
        };
        statement
            .query_map([], |r| r.get(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The mission and the step position a delegation is tied to, if any.
    pub fn mission_of_delegation(&self, delegation_id: i64) -> Option<(MissionId, i64)> {
        self.conn()
            .query_row(
                "SELECT d.mission_id, s.position FROM delegations d JOIN mission_steps s ON s.id = d.step_id WHERE d.id = ? AND d.mission_id IS NOT NULL",
                [delegation_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::{ContractStatus, Missing};
    use std::path::Path;
    use std::sync::Arc;

    fn db() -> Db {
        Db::open(Path::new(":memory:")).unwrap()
    }

    fn chat() -> ChatRef {
        ChatRef::Direct("ava".into())
    }

    fn step(title: &str) -> NewStep {
        NewStep {
            title: title.into(),
            owner: None,
            proof_kind: None,
        }
    }

    fn proof_step(title: &str, kind: ProofKind) -> NewStep {
        NewStep {
            proof_kind: Some(kind),
            ..step(title)
        }
    }

    fn proof(kind: ProofKind, value: &str) -> Proof {
        Proof {
            kind,
            value: value.into(),
            status: Some(ContractStatus::Done),
            at: 5,
        }
    }

    /// A running mission in the chat `ava` with the given step titles.
    fn plan(title: &str, steps: &[&str]) -> NewMission {
        NewMission {
            chat: chat(),
            owner: "ava".into(),
            title: title.into(),
            goal: "Goal".into(),
            done_when: "Done when".into(),
            origin_message: None,
            status: MissionStatus::Running,
            steps: steps.iter().map(|title| step(title)).collect(),
        }
    }

    /// A mission with these steps and revision 0, as if its plan had never been revised.
    fn mission_of(db: &Db, steps: &[&str]) -> MissionWithSteps {
        let id = db
            .create_mission(&plan("Mission", steps))
            .unwrap()
            .mission
            .id;
        db.conn()
            .execute("UPDATE missions SET revision = 0 WHERE id = ?", [id])
            .unwrap();
        db.mission(id).unwrap()
    }

    fn count(db: &Db, table: &str) -> i64 {
        db.conn()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn add_delegation(db: &Db, key: &str) -> i64 {
        let c = db.conn();
        c.execute(
            "INSERT INTO delegations (from_bot, to_bot, brief, idempotency_key, created_at) VALUES ('a', 'b', 'x', ?, 0)",
            [key],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    fn to_verifying(db: &Db, id: MissionId) {
        db.set_mission_status(id, MissionStatus::Verifying, None)
            .unwrap();
    }

    #[test]
    fn terminal_list_matches_the_states() {
        let terminal = in_list(
            MissionStatus::ALL
                .iter()
                .filter(|status| status.is_terminal())
                .map(|status| status.as_str()),
        );
        assert_eq!(terminal, TERMINAL);
    }

    #[test]
    fn minimal_mission_is_stored_once_per_origin() {
        let db = db();
        let new = NewMission::minimal(chat(), "ava".into(), "  Tidy up  ".into(), Some(7));
        let first = db.create_mission(&new).unwrap();
        assert_eq!(first.mission.title, "Tidy up");
        assert_eq!(first.mission.revision, 0);
        assert_eq!(first.mission.status, MissionStatus::Running);
        assert_eq!(first.mission.origin_message, Some(7));
        assert_eq!(first.mission.chat, chat());
        assert_eq!(first.mission.finished_at, None);
        assert_eq!(first.steps.len(), 1);
        assert_eq!(first.steps[0].position, 1);
        assert_eq!(first.steps[0].status, StepStatus::Todo);
        assert_eq!(first.steps[0].attempts, 0);
        let again = db.create_mission(&new).unwrap();
        assert_eq!(again.mission.id, first.mission.id);
        assert_eq!(count(&db, "missions"), 1);
        assert_eq!(count(&db, "mission_steps"), 1);
        assert_eq!(count(&db, "mission_events"), 1);
        assert_eq!(db.mission(first.mission.id), Some(first));
    }

    #[test]
    fn a_plan_with_all_fields_is_revision_one() {
        let db = db();
        let mut new = plan("Ship it", &[]);
        new.status = MissionStatus::Planning;
        new.steps = vec![
            NewStep {
                title: "Write".into(),
                owner: Some(Owner::Orbi("bea".into())),
                proof_kind: Some(ProofKind::File),
            },
            NewStep {
                title: "Ask".into(),
                owner: Some(Owner::User),
                proof_kind: Some(ProofKind::UserConfirmed),
            },
        ];
        let created = db.create_mission(&new).unwrap();
        assert_eq!(created.mission.revision, 1);
        assert_eq!(created.mission.status, MissionStatus::Planning);
        assert_eq!(created.mission.goal, "Goal");
        assert_eq!(created.mission.done_when, "Done when");
        assert_eq!(created.steps[0].owner, Some(Owner::Orbi("bea".into())));
        assert_eq!(created.steps[0].proof_kind, Some(ProofKind::File));
        assert_eq!(created.steps[1].owner, Some(Owner::User));
        assert_eq!(created.steps[1].position, 2);
        let empty = db.create_mission(&plan("No steps yet", &[])).unwrap();
        assert_eq!(empty.mission.revision, 0);
        assert!(empty.steps.is_empty());
        let events = db.mission_events(created.mission.id, 0);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::Created);
        assert_eq!(events[0].data["steps"], 2);
    }

    #[test]
    fn creating_checks_its_input() {
        let db = db();
        let invalid = |result: Res<MissionWithSteps>| {
            assert!(
                matches!(result, Err(MissionError::Invalid(_))),
                "{result:?}"
            )
        };
        invalid(db.create_mission(&plan("   ", &["a"])));
        invalid(db.create_mission(&plan(&"x".repeat(MAX_TITLE_CHARS + 1), &["a"])));
        db.create_mission(&plan(&"x".repeat(MAX_TITLE_CHARS), &["a"]))
            .unwrap();
        db.create_mission(&plan("ä", &["ä"])).unwrap();
        let many = vec!["s"; MAX_STEPS + 1];
        invalid(db.create_mission(&plan("Big", &many)));
        db.create_mission(&plan("Big", &many[..MAX_STEPS])).unwrap();
        invalid(db.create_mission(&plan("Blank step", &[" "])));
        let mut bad = plan("Done at once", &["a"]);
        bad.status = MissionStatus::Done;
        invalid(db.create_mission(&bad));
        let mut bad = plan("No owner", &["a"]);
        bad.owner = " ".into();
        invalid(db.create_mission(&bad));
        let mut bad = plan("No chat", &["a"]);
        bad.chat = ChatRef::Group(String::new());
        invalid(db.create_mission(&bad));
        let mut bad = plan("Empty orbi", &["a"]);
        bad.steps[0].owner = Some(Owner::Orbi(String::new()));
        invalid(db.create_mission(&bad));
        assert_eq!(count(&db, "missions"), 3);
    }

    #[test]
    fn the_same_origin_in_another_chat_is_another_mission() {
        let db = db();
        let mut direct = plan("A", &["a"]);
        direct.origin_message = Some(1);
        let mut group = direct.clone();
        group.chat = ChatRef::Group("ava".into());
        let mut other = direct.clone();
        other.chat = ChatRef::Direct("bea".into());
        let a = db.create_mission(&direct).unwrap().mission.id;
        let b = db.create_mission(&group).unwrap().mission.id;
        let c = db.create_mission(&other).unwrap().mission.id;
        assert!(a != b && b != c && a != c);
        assert_eq!(db.create_mission(&group).unwrap().mission.id, b);
        direct.origin_message = None;
        let first = db.create_mission(&direct).unwrap().mission.id;
        let second = db.create_mission(&direct).unwrap().mission.id;
        assert_ne!(first, second);
    }

    #[test]
    fn the_first_plan_needs_no_reason_later_ones_do() {
        let db = db();
        let created = db
            .create_mission(&NewMission::minimal(
                chat(),
                "ava".into(),
                "Do".into(),
                None,
            ))
            .unwrap();
        let id = created.mission.id;
        let change = PlanChange {
            goal: " New goal ".into(),
            done_when: "Shown".into(),
            steps: vec![step("One"), step("Two")],
            reason: None,
        };
        let first = db.set_plan(id, 0, &change).unwrap();
        assert_eq!(first.mission.revision, 1);
        assert_eq!(first.mission.goal, "New goal");
        assert_eq!(first.mission.done_when, "Shown");
        let positions: Vec<_> = first
            .steps
            .iter()
            .map(|s| (s.position, s.revised_out, s.status))
            .collect();
        assert_eq!(
            positions,
            [
                (1, Some(1), StepStatus::Skipped),
                (2, None, StepStatus::Todo),
                (3, None, StepStatus::Todo)
            ]
        );
        assert_eq!(first.steps[0].note.as_deref(), Some("Plan gesetzt"));
        let result = db.set_plan(id, 1, &change);
        assert!(
            matches!(result, Err(MissionError::Invalid(_))),
            "{result:?}"
        );
        let blank = PlanChange {
            reason: Some("  ".into()),
            ..change.clone()
        };
        assert!(matches!(
            db.set_plan(id, 1, &blank),
            Err(MissionError::Invalid(_))
        ));
        assert_eq!(db.mission(id).unwrap().mission.revision, 1);
        let events = db.mission_events(id, 0);
        let kinds: Vec<_> = events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::Created, EventKind::PlanSet]);
        assert_eq!(events[1].data["removed"], json!([1]));
        assert_eq!(events[1].data["revision"], 1);
    }

    #[test]
    fn an_old_revision_is_refused() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let change = PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            steps: vec![step("b")],
            reason: Some("Because".into()),
        };
        db.set_plan(id, 0, &change).unwrap();
        let result = db.set_plan(id, 0, &change);
        assert!(
            matches!(result, Err(MissionError::StaleRevision { current: 1 })),
            "{result:?}"
        );
        let ahead = db.set_plan(id, 5, &change);
        assert!(matches!(
            ahead,
            Err(MissionError::StaleRevision { current: 1 })
        ));
        let second = db.set_plan(id, 1, &change).unwrap();
        assert_eq!(second.mission.revision, 2);
        assert!(matches!(
            db.set_plan(404, 0, &change),
            Err(MissionError::NotFound)
        ));
    }

    #[test]
    fn a_revision_keeps_what_happened_and_replaces_what_is_open() {
        let db = db();
        let id = mission_of(
            &db,
            &["done", "running", "blocked", "failed", "open1", "open2"],
        )
        .mission
        .id;
        db.finish_step(id, 1, None).unwrap();
        db.start_step(id, 2).unwrap();
        db.block_step(id, 3, "waiting").unwrap();
        db.fail_step(id, 4, "broke").unwrap();
        let change = PlanChange {
            goal: "G2".into(),
            done_when: "D2".into(),
            steps: vec![step("new1"), step("new2")],
            reason: Some("Found a better way".into()),
        };
        let revised = db.set_plan(id, 0, &change).unwrap();
        assert_eq!(revised.mission.revision, 1);
        let view: Vec<_> = revised
            .steps
            .iter()
            .map(|s| (s.position, s.title.as_str(), s.status, s.revised_out))
            .collect();
        assert_eq!(
            view,
            [
                (1, "done", StepStatus::Done, None),
                (2, "running", StepStatus::Running, None),
                (3, "blocked", StepStatus::Blocked, None),
                (4, "failed", StepStatus::Failed, None),
                (5, "open1", StepStatus::Skipped, Some(1)),
                (6, "open2", StepStatus::Skipped, Some(1)),
                (7, "new1", StepStatus::Todo, None),
                (8, "new2", StepStatus::Todo, None),
            ]
        );
        assert_eq!(
            revised.steps[4].note.as_deref(),
            Some("Plan geändert: Found a better way")
        );
        assert!(revised.steps[4].finished_at.is_some());
        let again = db
            .set_plan(
                id,
                1,
                &PlanChange {
                    steps: vec![step("last")],
                    reason: Some("Again".into()),
                    ..change
                },
            )
            .unwrap();
        let positions: Vec<_> = again.active_steps().map(|s| s.position).collect();
        assert_eq!(positions, [1, 2, 3, 4, 9]);
        assert_eq!(again.steps[6].revised_out, Some(2));
        assert_eq!(again.steps[4].revised_out, Some(1));
        let kinds: Vec<_> = db
            .mission_events(id, 0)
            .iter()
            .map(|e| e.kind)
            .filter(|k| k.is_step_progress())
            .collect();
        assert_eq!(
            kinds,
            [
                EventKind::StepDone,
                EventKind::StepBlocked,
                EventKind::StepFailed,
                EventKind::PlanSet,
                EventKind::PlanRevised
            ]
        );
    }

    #[test]
    fn a_plan_cannot_outgrow_the_limit() {
        let db = db();
        let titles: Vec<String> = (0..MAX_STEPS).map(|n| format!("s{n}")).collect();
        let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let id = mission_of(&db, &refs).mission.id;
        db.finish_step(id, 1, None).unwrap();
        let change = |n: usize, title: &str| PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            steps: (0..n).map(|_| step(title)).collect(),
            reason: Some("r".into()),
        };
        assert!(matches!(
            db.set_plan(id, 0, &change(MAX_STEPS, "x")),
            Err(MissionError::Invalid(_))
        ));
        assert!(matches!(
            db.set_plan(id, 0, &change(1, " ")),
            Err(MissionError::Invalid(_))
        ));
        assert!(matches!(
            db.add_step(id, &step("one more")),
            Err(MissionError::Invalid(_))
        ));
        let revised = db.set_plan(id, 0, &change(MAX_STEPS - 1, "x")).unwrap();
        assert_eq!(revised.active_steps().count(), MAX_STEPS);
        assert!(matches!(
            db.add_step(id, &step("too many")),
            Err(MissionError::Invalid(_))
        ));
        assert_eq!(db.mission(id).unwrap().mission.revision, 1);
    }

    #[test]
    fn steps_are_appended_without_changing_the_revision() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let added = db
            .add_step(
                id,
                &NewStep {
                    title: " Extra ".into(),
                    owner: Some(Owner::Orbi("bea".into())),
                    proof_kind: Some(ProofKind::Url),
                },
            )
            .unwrap();
        assert_eq!(added.position, 2);
        assert_eq!(added.title, "Extra");
        assert_eq!(added.proof_kind, Some(ProofKind::Url));
        assert_eq!(db.mission(id).unwrap().mission.revision, 0);
        assert!(matches!(
            db.add_step(id, &step("")),
            Err(MissionError::Invalid(_))
        ));
        assert!(matches!(
            db.add_step(404, &step("x")),
            Err(MissionError::NotFound)
        ));
        let events = db.mission_events(id, 0);
        assert_eq!(events.last().unwrap().kind, EventKind::StepAdded);
        assert_eq!(events.last().unwrap().step_id, Some(added.id));
    }

    /// Moves a step to `to` with the public method for it. `Todo` has none.
    fn apply(db: &Db, id: MissionId, to: StepStatus) -> Res<Step> {
        match to {
            StepStatus::Running => db.start_step(id, 1),
            StepStatus::Done => db.finish_step(id, 1, None),
            StepStatus::Blocked => db.block_step(id, 1, "why"),
            StepStatus::Skipped => db.skip_step(id, 1, "why"),
            StepStatus::Failed => db.fail_step(id, 1, "why"),
            StepStatus::Todo => unreachable!("no way back to todo"),
        }
    }

    #[test]
    fn step_moves_follow_the_state_table_exactly() {
        let db = db();
        for from in StepStatus::ALL {
            for to in StepStatus::ALL
                .into_iter()
                .filter(|s| *s != StepStatus::Todo)
            {
                let id = mission_of(&db, &["s"]).mission.id;
                if from != StepStatus::Todo {
                    apply(&db, id, from).unwrap();
                }
                let events = db.mission_events(id, 0).len();
                let result = apply(&db, id, to);
                let before = db.mission(id).unwrap().steps[0].clone();
                if state::step_can_move(from, to) {
                    let moved = result.unwrap_or_else(|e| panic!("{from:?} to {to:?}: {e}"));
                    assert_eq!(moved.status, to);
                    assert_eq!(db.mission_events(id, 0).len(), events + 1);
                } else {
                    assert!(
                        matches!(
                            result,
                            Err(MissionError::WrongState { current, wanted })
                                if current == from.as_str() && wanted == to.as_str()
                        ),
                        "{from:?} to {to:?}: {result:?}"
                    );
                    assert_eq!(before.status, from);
                    assert_eq!(db.mission_events(id, 0).len(), events);
                }
            }
        }
    }

    #[test]
    fn every_start_counts_as_an_attempt() {
        let db = db();
        let id = mission_of(&db, &["s"]).mission.id;
        let first = db.start_step(id, 1).unwrap();
        assert_eq!(first.attempts, 1);
        let started = first.started_at.unwrap();
        assert_eq!(first.finished_at, None);
        db.block_step(id, 1, "waiting").unwrap();
        assert_eq!(db.start_step(id, 1).unwrap().attempts, 2);
        db.fail_step(id, 1, "broke").unwrap();
        let third = db.start_step(id, 1).unwrap();
        assert_eq!(third.attempts, 3);
        assert_eq!(third.started_at, Some(started));
        assert_eq!(third.finished_at, None);
        assert_eq!(third.note.as_deref(), Some("broke"));
        let done = db.finish_step(id, 1, None).unwrap();
        assert_eq!(done.attempts, 3);
        assert!(done.finished_at.is_some());
    }

    #[test]
    fn a_required_proof_must_be_given() {
        let db = db();
        let id = db
            .create_mission(&{
                let mut new = plan("P", &[]);
                new.steps = vec![
                    proof_step("Needs file", ProofKind::File),
                    proof_step("Needs user", ProofKind::UserConfirmed),
                    step("Free"),
                ];
                new
            })
            .unwrap()
            .mission
            .id;
        let before = db.mission_events(id, 0).len();
        let last_id = db.mission_events(id, 0).last().unwrap().id;
        for given in [None, Some(proof(ProofKind::File, "  "))] {
            let result = db.finish_step(id, 1, given.as_ref());
            assert!(
                matches!(result, Err(MissionError::Invalid(_))),
                "{result:?}"
            );
        }
        assert!(matches!(
            db.finish_step(id, 2, None),
            Err(MissionError::Invalid(_))
        ));
        assert_eq!(db.mission_events(id, 0).len(), before);
        assert_eq!(db.mission(id).unwrap().steps[0].status, StepStatus::Todo);
        let given = proof(ProofKind::File, "/tmp/a.txt");
        let done = db.finish_step(id, 1, Some(&given)).unwrap();
        assert_eq!(done.proof, Some(given.clone()));
        assert_eq!(db.mission(id).unwrap().steps[0].proof, Some(given));
        let free = db
            .finish_step(id, 3, Some(&proof(ProofKind::Text, "ok")))
            .unwrap();
        assert_eq!(free.proof.unwrap().kind, ProofKind::Text);
        let events = db.mission_events(id, last_id);
        assert_eq!(events[0].data["proof"], "file");
        assert_eq!(events[0].data["to"], "done");
    }

    #[test]
    fn a_proof_the_gate_would_refuse_is_refused_up_front() {
        let db = db();
        let id = db
            .create_mission(&{
                let mut new = plan("P", &[]);
                new.steps = vec![
                    proof_step("Needs file", ProofKind::File),
                    proof_step("Needs delegation", ProofKind::Delegation),
                    step("Free"),
                    proof_step("Needs user", ProofKind::UserConfirmed),
                ];
                new
            })
            .unwrap()
            .mission
            .id;
        let events = db.mission_events(id, 0).len();
        let wrong = db.finish_step(id, 1, Some(&proof(ProofKind::Text, "x")));
        assert!(matches!(wrong, Err(MissionError::Invalid(_))), "{wrong:?}");
        let mut partial = proof(ProofKind::Delegation, "report");
        partial.status = Some(ContractStatus::Partial);
        let partial = db.finish_step(id, 2, Some(&partial));
        assert!(
            matches!(partial, Err(MissionError::Invalid(_))),
            "{partial:?}"
        );
        let mut open = proof(ProofKind::Delegation, "report");
        open.status = None;
        assert!(matches!(
            db.finish_step(id, 3, Some(&open)),
            Err(MissionError::Invalid(_))
        ));
        assert_eq!(db.mission_events(id, 0).len(), events);
        assert!(
            db.mission(id)
                .unwrap()
                .steps
                .iter()
                .all(|s| s.status == StepStatus::Todo)
        );
        db.finish_step(id, 2, Some(&proof(ProofKind::Delegation, "report")))
            .unwrap();
        db.finish_step(id, 4, Some(&proof(ProofKind::UserConfirmed, "yes")))
            .unwrap();
        db.finish_step(id, 1, Some(&proof(ProofKind::UserConfirmed, "yes")))
            .unwrap();
    }

    #[test]
    fn finishing_a_finished_step_is_a_wrong_state_not_a_missing_proof() {
        let db = db();
        let id = db
            .create_mission(&{
                let mut new = plan("P", &[]);
                new.steps = vec![proof_step("Needs file", ProofKind::File)];
                new
            })
            .unwrap()
            .mission
            .id;
        db.finish_step(id, 1, Some(&proof(ProofKind::File, "/tmp/a")))
            .unwrap();
        let again = db.finish_step(id, 1, None);
        assert!(
            matches!(
                again,
                Err(MissionError::WrongState {
                    current: "done",
                    ..
                })
            ),
            "{again:?}"
        );
    }

    #[test]
    fn a_plan_needs_steps() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let change = PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            reason: None,
            steps: vec![],
        };
        let result = db.set_plan(id, 0, &change);
        assert!(
            matches!(result, Err(MissionError::Invalid(_))),
            "{result:?}"
        );
        assert_eq!(db.mission(id).unwrap().mission.revision, 0);
    }

    #[test]
    fn a_delegation_only_links_to_an_active_open_step() {
        let db = db();
        let id = mission_of(&db, &["a", "b"]).mission.id;
        db.start_step(id, 1).unwrap();
        db.finish_step(id, 1, None).unwrap();
        db.skip_step(id, 2, "not needed").unwrap();
        for position in [1, 2] {
            let d = add_delegation(&db, &format!("k{position}"));
            let result = db.link_delegation(d, id, position);
            assert!(
                matches!(result, Err(MissionError::WrongState { .. })),
                "{result:?}"
            );
            assert!(db.mission_of_delegation(d).is_none());
        }
        let first = mission_of(&db, &["x", "y"]).mission.id;
        let change = PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            reason: Some("new".into()),
            steps: vec![step("z")],
        };
        db.set_plan(first, 0, &change).unwrap();
        let replaced = add_delegation(&db, "kr");
        let result = db.link_delegation(replaced, first, 1);
        assert!(
            matches!(result, Err(MissionError::WrongState { .. })),
            "{result:?}"
        );
        let fresh = add_delegation(&db, "kf");
        db.link_delegation(fresh, first, 3).unwrap();
    }

    #[test]
    fn failing_skipping_and_blocking_need_a_reason() {
        let db = db();
        let id = mission_of(&db, &["s"]).mission.id;
        for reason in ["", "   "] {
            assert!(matches!(
                db.fail_step(id, 1, reason),
                Err(MissionError::Invalid(_))
            ));
            assert!(matches!(
                db.skip_step(id, 1, reason),
                Err(MissionError::Invalid(_))
            ));
            assert!(matches!(
                db.block_step(id, 1, reason),
                Err(MissionError::Invalid(_))
            ));
        }
        assert_eq!(db.mission_events(id, 0).len(), 1);
        let blocked = db.block_step(id, 1, "  need a key ").unwrap();
        assert_eq!(blocked.note.as_deref(), Some("need a key"));
        assert_eq!(blocked.finished_at, None);
        let events = db.mission_events(id, 0);
        assert_eq!(events[1].text.as_deref(), Some("need a key"));
        let skipped = db.skip_step(id, 1, "not needed").unwrap();
        assert!(skipped.finished_at.is_some());
    }

    #[test]
    fn unknown_steps_and_missions_are_not_found() {
        let db = db();
        let id = mission_of(&db, &["s"]).mission.id;
        assert!(matches!(db.start_step(id, 9), Err(MissionError::NotFound)));
        assert!(matches!(db.start_step(404, 1), Err(MissionError::NotFound)));
        assert!(matches!(
            db.finish_step(404, 1, None),
            Err(MissionError::NotFound)
        ));
        assert!(matches!(
            db.set_mission_status(404, MissionStatus::Running, None),
            Err(MissionError::NotFound)
        ));
        assert!(matches!(
            db.link_delegation(1, id, 9),
            Err(MissionError::NotFound)
        ));
        assert!(matches!(
            db.add_mission_note(id, Some(9), "n"),
            Err(MissionError::NotFound)
        ));
        assert!(matches!(
            db.add_mission_note(404, None, "n"),
            Err(MissionError::NotFound)
        ));
        assert!(db.mission(404).is_none());
        assert!(db.mission_events(404, 0).is_empty());
        assert!(db.latest_mission(&ChatRef::Group("none".into())).is_none());
        assert!(db.mission_of_delegation(404).is_none());
        assert_eq!(count(&db, "mission_events"), 1);
    }

    #[test]
    fn an_ended_mission_refuses_every_step_change() {
        let db = db();
        for end in [MissionStatus::Failed, MissionStatus::Cancelled] {
            let id = mission_of(&db, &["a", "b"]).mission.id;
            db.start_step(id, 2).unwrap();
            db.set_mission_status(id, end, Some("stop")).unwrap();
            let events = db.mission_events(id, 0).len();
            let wrong = |result: Res<Step>| {
                assert!(
                    matches!(
                        result,
                        Err(MissionError::WrongState { current, .. }) if current == end.as_str()
                    ),
                    "{result:?}"
                )
            };
            wrong(db.start_step(id, 1));
            wrong(db.finish_step(id, 2, None));
            wrong(db.fail_step(id, 2, "r"));
            wrong(db.skip_step(id, 1, "r"));
            wrong(db.block_step(id, 1, "r"));
            wrong(db.add_step(id, &step("late")));
            let change = PlanChange {
                goal: "G".into(),
                done_when: "D".into(),
                steps: vec![],
                reason: Some("r".into()),
            };
            assert!(matches!(
                db.set_plan(id, 0, &change),
                Err(MissionError::WrongState { .. })
            ));
            let delegation = add_delegation(&db, &format!("late-{end:?}"));
            assert!(matches!(
                db.link_delegation(delegation, id, 1),
                Err(MissionError::WrongState { .. })
            ));
            assert!(matches!(
                db.set_mission_status(id, MissionStatus::Running, None),
                Err(MissionError::WrongState { .. })
            ));
            assert_eq!(db.mission_events(id, 0).len(), events);
            db.add_mission_note(id, None, "afterwards").unwrap();
            assert_eq!(db.mission_events(id, 0).len(), events + 1);
        }
    }

    #[test]
    fn done_needs_the_gate_to_be_open() {
        let db = db();
        let id = db
            .create_mission(&{
                let mut new = plan("G", &[]);
                new.steps = vec![proof_step("Show", ProofKind::Text), step("Skip me")];
                new
            })
            .unwrap()
            .mission
            .id;
        let wrong = db.set_mission_status(id, MissionStatus::Done, None);
        assert!(
            matches!(wrong, Err(MissionError::WrongState { .. })),
            "{wrong:?}"
        );
        to_verifying(&db, id);
        let Err(MissionError::GateOpen(missing)) =
            db.set_mission_status(id, MissionStatus::Done, None)
        else {
            panic!("the gate should be open");
        };
        assert_eq!(missing.len(), 2);
        assert!(matches!(missing[0], Missing::StepOpen { position: 1, .. }));
        db.finish_step(id, 1, Some(&proof(ProofKind::Text, "shown")))
            .unwrap();
        db.skip_step(id, 2, "not needed").unwrap();
        let done = db
            .set_mission_status(id, MissionStatus::Done, Some("All shown"))
            .unwrap();
        assert_eq!(done.status, MissionStatus::Done);
        assert!(done.finished_at.is_some());
        assert!(db.open_missions().is_empty());
        assert!(matches!(
            db.set_mission_status(id, MissionStatus::Done, None),
            Err(MissionError::WrongState { .. })
        ));
        let events = db.mission_events(id, 0);
        let last = events.last().unwrap();
        assert_eq!(last.kind, EventKind::StatusChanged);
        assert_eq!(last.text.as_deref(), Some("All shown"));
        assert_eq!(last.data, json!({"from": "verifying", "to": "done"}));
    }

    #[test]
    fn a_mission_without_steps_cannot_be_done() {
        let db = db();
        let id = db.create_mission(&plan("Empty", &[])).unwrap().mission.id;
        to_verifying(&db, id);
        let result = db.set_mission_status(id, MissionStatus::Done, None);
        assert!(
            matches!(&result, Err(MissionError::GateOpen(m)) if m == &[Missing::NoSteps]),
            "{result:?}"
        );
    }

    #[test]
    fn mission_statuses_follow_the_state_table_exactly() {
        let db = db();
        let reach = |db: &Db, path: &[MissionStatus]| -> MissionId {
            let id = mission_of(db, &["s"]).mission.id;
            for status in path {
                db.set_mission_status(id, *status, None).unwrap();
            }
            id
        };
        use MissionStatus as M;
        let paths: [(M, &[M]); 8] = [
            (M::Running, &[]),
            (M::WaitingUser, &[M::WaitingUser]),
            (M::WaitingMac, &[M::WaitingMac]),
            (M::PausedLimit, &[M::PausedLimit]),
            (M::Verifying, &[M::Verifying]),
            (M::Failed, &[M::Failed]),
            (M::Cancelled, &[M::Cancelled]),
            (M::Planning, &[]),
        ];
        for (from, path) in paths {
            for to in M::ALL {
                if to == M::Done {
                    continue;
                }
                let id = if from == M::Planning {
                    db.create_mission(&{
                        let mut new = plan("Plan", &["s"]);
                        new.status = M::Planning;
                        new
                    })
                    .unwrap()
                    .mission
                    .id
                } else {
                    reach(&db, path)
                };
                let result = db.set_mission_status(id, to, None);
                if state::mission_can_move(from, to) {
                    let moved = result.unwrap_or_else(|e| panic!("{from:?} to {to:?}: {e}"));
                    assert_eq!(moved.status, to);
                    assert_eq!(moved.finished_at.is_some(), to.is_terminal());
                } else {
                    assert!(
                        matches!(result, Err(MissionError::WrongState { .. })),
                        "{from:?} to {to:?}: {result:?}"
                    );
                    assert_eq!(db.mission(id).unwrap().mission.status, from);
                }
            }
        }
    }

    #[test]
    fn a_failed_mission_remembers_why() {
        let db = db();
        let id = mission_of(&db, &["s"]).mission.id;
        let failed = db
            .set_mission_status(id, MissionStatus::Failed, Some("  no network "))
            .unwrap();
        assert!(failed.finished_at.is_some());
        let events = db.mission_events(id, 0);
        assert_eq!(events[1].text.as_deref(), Some("no network"));
        assert_eq!(events[1].data["from"], "running");
        assert_eq!(db.mission(id).unwrap().mission, failed);
    }

    #[test]
    fn every_change_writes_exactly_one_event() {
        let db = db();
        let mut seen = count(&db, "mission_events");
        let mut next = |db: &Db, kind: EventKind| {
            let now = count(db, "mission_events");
            assert_eq!(now, seen + 1, "{kind:?}");
            seen = now;
            assert_eq!(
                db.conn()
                    .query_row(
                        "SELECT kind FROM mission_events ORDER BY id DESC LIMIT 1",
                        [],
                        |r| r.get::<_, String>(0)
                    )
                    .unwrap(),
                kind.as_str()
            );
        };
        let id = mission_of(&db, &["a", "b", "c", "d"]).mission.id;
        next(&db, EventKind::Created);
        db.start_step(id, 1).unwrap();
        next(&db, EventKind::StepStarted);
        db.finish_step(id, 1, None).unwrap();
        next(&db, EventKind::StepDone);
        db.block_step(id, 2, "r").unwrap();
        next(&db, EventKind::StepBlocked);
        db.fail_step(id, 3, "r").unwrap();
        next(&db, EventKind::StepFailed);
        db.skip_step(id, 4, "r").unwrap();
        next(&db, EventKind::StepSkipped);
        db.add_step(id, &step("e")).unwrap();
        next(&db, EventKind::StepAdded);
        db.add_mission_note(id, Some(1), "n").unwrap();
        next(&db, EventKind::Note);
        let delegation = add_delegation(&db, "k");
        db.link_delegation(delegation, id, 2).unwrap();
        next(&db, EventKind::DelegationLinked);
        let change = PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            steps: vec![step("f")],
            reason: Some("r".into()),
        };
        db.set_plan(id, 0, &change).unwrap();
        next(&db, EventKind::PlanSet);
        db.set_plan(id, 1, &change).unwrap();
        next(&db, EventKind::PlanRevised);
        db.set_mission_status(id, MissionStatus::Cancelled, None)
            .unwrap();
        next(&db, EventKind::StatusChanged);
    }

    #[test]
    fn a_failed_event_write_undoes_the_change() {
        let db = db();
        let created = mission_of(&db, &["a", "b"]);
        let id = created.mission.id;
        let delegation = add_delegation(&db, "k");
        db.break_inserts("mission_events");
        let results = [
            db.start_step(id, 1).map(drop),
            db.finish_step(id, 1, None).map(drop),
            db.fail_step(id, 1, "r").map(drop),
            db.add_step(id, &step("c")).map(drop),
            db.set_mission_status(id, MissionStatus::Failed, None)
                .map(drop),
            db.link_delegation(delegation, id, 1),
            db.add_mission_note(id, None, "n").map(drop),
            db.set_plan(
                id,
                0,
                &PlanChange {
                    goal: "G".into(),
                    done_when: "D".into(),
                    steps: vec![step("z")],
                    reason: None,
                },
            )
            .map(drop),
            db.create_mission(&plan("New", &["x"])).map(drop),
        ];
        for result in results {
            assert!(matches!(result, Err(MissionError::Db(_))), "{result:?}");
        }
        let after = db.mission(id).unwrap();
        assert_eq!(after, created);
        assert_eq!(count(&db, "missions"), 1);
        assert_eq!(count(&db, "mission_steps"), 2);
        assert_eq!(count(&db, "mission_events"), 1);
        assert!(db.mission_of_delegation(delegation).is_none());
    }

    #[test]
    fn events_can_only_be_appended() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let c = db.conn();
        for sql in [
            "UPDATE mission_events SET text = 'changed'",
            "DELETE FROM mission_events",
        ] {
            let error = c.execute(sql, []).unwrap_err().to_string();
            assert!(error.contains("append-only"), "{sql}: {error}");
        }
        drop(c);
        assert_eq!(count(&db, "mission_events"), 1);
        assert_eq!(db.mission_events(id, 0).len(), 1);
    }

    #[test]
    fn events_come_in_order_and_can_be_read_from_a_point() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let other = mission_of(&db, &["b"]).mission.id;
        let n1 = db.add_mission_note(id, None, "one").unwrap();
        db.add_mission_note(other, None, "elsewhere").unwrap();
        let n2 = db.add_mission_note(id, Some(1), "two").unwrap();
        assert!(n1.id < n2.id);
        assert_eq!(n1.kind, EventKind::Note);
        assert_eq!(n1.step_id, None);
        assert_eq!(n1.data["position"], Value::Null);
        assert!(n2.step_id.is_some());
        let all = db.mission_events(id, 0);
        assert_eq!(all.len(), 3);
        assert!(all.windows(2).all(|pair| pair[0].id < pair[1].id));
        let after = db.mission_events(id, n1.id);
        assert_eq!(after, std::slice::from_ref(&n2));
        assert!(db.mission_events(id, n2.id).is_empty());
        assert_eq!(all[2], n2);
        assert!(matches!(
            db.add_mission_note(id, None, "  "),
            Err(MissionError::Invalid(_))
        ));
    }

    #[test]
    fn close_mission_done_writes_two_events_and_refuses_an_open_gate() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        let events = db.mission_events(id, 0).len();
        let open = db.close_mission_done(id, Some("x"));
        assert!(matches!(open, Err(MissionError::GateOpen(_))), "{open:?}");
        assert_eq!(db.mission_events(id, 0).len(), events);
        assert_eq!(
            db.mission(id).unwrap().mission.status,
            MissionStatus::Running
        );
        db.start_step(id, 1).unwrap();
        db.finish_step(id, 1, None).unwrap();
        let events = db.mission_events(id, 0).len();
        let done = db.close_mission_done(id, Some(" fertig ")).unwrap();
        assert_eq!(done.status, MissionStatus::Done);
        assert!(done.finished_at.is_some());
        let all = db.mission_events(id, 0);
        assert_eq!(all.len(), events + 2);
        assert_eq!(all[events].data["to"], "verifying");
        assert_eq!(all[events + 1].data["to"], "done");
        assert_eq!(all[events + 1].text.as_deref(), Some("fertig"));
    }

    #[test]
    fn close_mission_done_works_from_verifying_and_refuses_other_states() {
        let db = db();
        let id = mission_of(&db, &["a"]).mission.id;
        db.start_step(id, 1).unwrap();
        db.finish_step(id, 1, None).unwrap();
        to_verifying(&db, id);
        let events = db.mission_events(id, 0).len();
        let done = db.close_mission_done(id, None).unwrap();
        assert_eq!(done.status, MissionStatus::Done);
        assert_eq!(db.mission_events(id, 0).len(), events + 1);
        for end in [
            MissionStatus::Done,
            MissionStatus::Failed,
            MissionStatus::Cancelled,
        ] {
            let other = mission_of(&db, &["a"]).mission.id;
            if end == MissionStatus::Done {
                db.start_step(other, 1).unwrap();
                db.finish_step(other, 1, None).unwrap();
                db.close_mission_done(other, None).unwrap();
            } else {
                db.set_mission_status(other, end, Some("stop")).unwrap();
            }
            assert!(matches!(
                db.close_mission_done(other, None),
                Err(MissionError::WrongState { .. })
            ));
        }
        let waiting = mission_of(&db, &["a"]).mission.id;
        db.set_mission_status(waiting, MissionStatus::WaitingUser, None)
            .unwrap();
        assert!(matches!(
            db.close_mission_done(waiting, None),
            Err(MissionError::WrongState { .. })
        ));
        assert!(matches!(
            db.close_mission_done(9999, None),
            Err(MissionError::NotFound)
        ));
    }

    #[test]
    fn a_delegation_links_to_a_step_once() {
        let db = db();
        let created = mission_of(&db, &["a", "b"]);
        let id = created.mission.id;
        let other = mission_of(&db, &["c"]).mission.id;
        let delegation = add_delegation(&db, "k1");
        assert!(db.mission_of_delegation(delegation).is_none());
        db.link_delegation(delegation, id, 2).unwrap();
        assert_eq!(db.mission_of_delegation(delegation), Some((id, 2)));
        let (mission_id, step_id): (i64, i64) = db
            .conn()
            .query_row(
                "SELECT mission_id, step_id FROM delegations WHERE id = ?",
                [delegation],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (mission_id, step_id),
            (id, db.mission(id).unwrap().steps[1].id)
        );
        let again = db.link_delegation(delegation, other, 1);
        assert!(
            matches!(again, Err(MissionError::WrongState { .. })),
            "{again:?}"
        );
        assert_eq!(db.mission_of_delegation(delegation), Some((id, 2)));
        assert!(matches!(
            db.link_delegation(9999, id, 1),
            Err(MissionError::NotFound)
        ));
        let events = db.mission_events(id, 0);
        let linked: Vec<_> = events
            .iter()
            .filter(|e| e.kind == EventKind::DelegationLinked)
            .collect();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].data["delegationId"], delegation);
        assert_eq!(linked[0].step_id, Some(step_id));
    }

    #[test]
    fn chats_stay_apart_and_missions_are_listed_newest_first() {
        let db = db();
        let direct = ChatRef::Direct("x".into());
        let group = ChatRef::Group("x".into());
        let create = |chat: &ChatRef, title: &str| {
            let mut new = plan(title, &["s"]);
            new.chat = chat.clone();
            db.create_mission(&new).unwrap().mission.id
        };
        let d1 = create(&direct, "d1");
        let g1 = create(&group, "g1");
        let d2 = create(&direct, "d2");
        let d3 = create(&direct, "d3");
        let ids = |missions: Vec<Mission>| missions.iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(db.missions_in_chat(&direct, 10)), [d3, d2, d1]);
        assert_eq!(ids(db.missions_in_chat(&direct, 2)), [d3, d2]);
        assert!(db.missions_in_chat(&direct, 0).is_empty());
        assert_eq!(ids(db.missions_in_chat(&group, 10)), [g1]);
        assert!(
            db.missions_in_chat(&ChatRef::Direct("y".into()), 10)
                .is_empty()
        );
        assert_eq!(db.latest_mission(&direct).unwrap().mission.id, d3);
        assert_eq!(db.latest_mission(&group).unwrap().steps.len(), 1);
    }

    #[test]
    fn open_missions_span_all_chats_and_skip_ended_ones() {
        let db = db();
        let create = |chat: ChatRef, status: MissionStatus| {
            let mut new = plan("M", &["s"]);
            new.chat = chat;
            new.status = status;
            db.create_mission(&new).unwrap().mission.id
        };
        let a = create(ChatRef::Direct("a".into()), MissionStatus::Running);
        let b = create(ChatRef::Group("g".into()), MissionStatus::Planning);
        let c = create(ChatRef::Direct("c".into()), MissionStatus::Running);
        let d = create(ChatRef::Direct("d".into()), MissionStatus::Running);
        db.set_mission_status(c, MissionStatus::Cancelled, None)
            .unwrap();
        db.set_mission_status(d, MissionStatus::WaitingUser, None)
            .unwrap();
        let open: Vec<_> = db.open_missions().iter().map(|m| m.id).collect();
        assert_eq!(open, [a, b, d]);
    }

    #[test]
    fn two_threads_finishing_one_step_get_one_success() {
        let db = Arc::new(db());
        let id = mission_of(&db, &["a"]).mission.id;
        for round in 0..20 {
            let id = if round == 0 {
                id
            } else {
                mission_of(&db, &["a"]).mission.id
            };
            let barrier = Arc::new(std::sync::Barrier::new(4));
            let results: Vec<Res<Step>> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..4)
                    .map(|_| {
                        let (db, barrier) = (Arc::clone(&db), Arc::clone(&barrier));
                        scope.spawn(move || {
                            barrier.wait();
                            db.finish_step(id, 1, None)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            assert_eq!(
                results.iter().filter(|r| r.is_ok()).count(),
                1,
                "{results:?}"
            );
            assert!(results.iter().filter(|r| r.is_err()).all(|r| matches!(
                r,
                Err(MissionError::WrongState {
                    current: "done",
                    ..
                })
            )));
            let done_events = db
                .mission_events(id, 0)
                .iter()
                .filter(|e| e.kind == EventKind::StepDone)
                .count();
            assert_eq!(done_events, 1);
        }
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("orbitbot-{name}-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("db.sqlite")
    }

    #[test]
    fn reopening_keeps_missions_and_the_schema_is_repeatable() {
        let path = temp_path("mission-reopen");
        let db = Db::open(&path).unwrap();
        let id = mission_of(&db, &["a", "b"]).mission.id;
        db.start_step(id, 1).unwrap();
        let delegation = add_delegation(&db, "k");
        db.link_delegation(delegation, id, 2).unwrap();
        let before = db.mission(id).unwrap();
        let events = db.mission_events(id, 0);
        drop(db);
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            assert_eq!(db.mission(id), Some(before.clone()));
            assert_eq!(db.mission_events(id, 0), events);
            assert_eq!(db.mission_of_delegation(delegation), Some((id, 2)));
            db.conn().execute_batch(SCHEMA).unwrap();
        }
    }

    #[test]
    fn an_old_database_gets_the_mission_tables_and_columns() {
        let path = temp_path("mission-old");
        {
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE delegations (
                  id INTEGER PRIMARY KEY AUTOINCREMENT, from_bot TEXT NOT NULL, to_bot TEXT NOT NULL,
                  origin TEXT, parent_id INTEGER, root_id INTEGER NOT NULL DEFAULT 0,
                  depth INTEGER NOT NULL DEFAULT 1, brief TEXT NOT NULL,
                  status TEXT NOT NULL DEFAULT 'queued', reply TEXT, delivered_at INTEGER,
                  idempotency_key TEXT NOT NULL UNIQUE, turn_id INTEGER NOT NULL DEFAULT 0,
                  message_id INTEGER, reply_message_id INTEGER, created_at INTEGER NOT NULL,
                  deadline INTEGER, attempts INTEGER NOT NULL DEFAULT 0, finished_at INTEGER);
                INSERT INTO delegations (from_bot, to_bot, brief, idempotency_key, created_at)
                  VALUES ('a', 'b', 'old', 'old-1', 1);",
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let columns: Vec<String> = {
            let c = db.conn();
            let mut statement = c
                .prepare("SELECT name FROM pragma_table_info('delegations')")
                .unwrap();
            statement
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert!(columns.contains(&"mission_id".to_string()), "{columns:?}");
        assert!(columns.contains(&"step_id".to_string()), "{columns:?}");
        for table in ["missions", "mission_steps", "mission_events"] {
            assert_eq!(count(&db, table), 0, "{table}");
        }
        let id = mission_of(&db, &["a"]).mission.id;
        let old: i64 = db
            .conn()
            .query_row("SELECT id FROM delegations WHERE brief = 'old'", [], |r| {
                r.get(0)
            })
            .unwrap();
        db.link_delegation(old, id, 1).unwrap();
        assert_eq!(db.mission_of_delegation(old), Some((id, 1)));
    }

    #[test]
    fn an_unknown_stored_value_is_not_guessed() {
        let db = db();
        let good = mission_of(&db, &["a"]).mission.id;
        let bad = mission_of(&db, &["a"]).mission.id;
        db.conn()
            .execute("UPDATE missions SET status = 'bogus' WHERE id = ?", [bad])
            .unwrap();
        assert!(db.mission(bad).is_none());
        let open: Vec<_> = db.open_missions().iter().map(|m| m.id).collect();
        assert_eq!(open, [good]);
        db.conn()
            .execute("UPDATE missions SET status = 'running' WHERE id = ?", [bad])
            .unwrap();
        for (column, value) in [
            ("owner", "stranger"),
            ("proof", "not json"),
            ("proof_kind", "magic"),
            ("status", "bogus"),
        ] {
            db.conn()
                .execute(
                    &format!("UPDATE mission_steps SET {column} = ?1 WHERE mission_id = ?2"),
                    params![value, bad],
                )
                .unwrap();
            assert!(db.mission(bad).is_none(), "{column}");
            db.conn()
                .execute(
                    &format!(
                        "UPDATE mission_steps SET {column} = {} WHERE mission_id = ?1",
                        if column == "status" { "'todo'" } else { "NULL" }
                    ),
                    [bad],
                )
                .unwrap();
            assert!(db.mission(bad).is_some(), "{column} repaired");
        }
        let error = {
            let c = db.conn();
            c.execute(
                "UPDATE missions SET chat_kind = 'channel' WHERE id = ?",
                [bad],
            )
            .unwrap();
            load_mission(&c, bad).unwrap_err().to_string()
        };
        assert!(error.contains("channel"), "{error}");
    }

    #[test]
    fn a_report_is_recorded_once_even_when_two_threads_race() {
        let db = Arc::new(db());
        let id = db
            .create_mission(&plan("Auftrag", &["a"]))
            .unwrap()
            .mission
            .id;
        assert_eq!(db.report_of(id), None);
        let wins: usize = (0..2)
            .map(|n| {
                let db = db.clone();
                std::thread::spawn(move || {
                    db.record_report(id, Some(&format!("t{n}")), 10 + n)
                        .unwrap()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| usize::from(h.join().unwrap()))
            .sum();
        assert_eq!(wins, 1);
        let (at, text) = db.report_of(id).unwrap();
        assert_eq!(text, Some(format!("t{}", at - 10)));
        assert!(!db.record_report(id, None, 99).unwrap());
        // Running it again is harmless.
        migrate(&db.conn()).unwrap();
        assert_eq!(db.report_of(id).unwrap().0, at);
    }

    #[test]
    fn the_lanes_of_a_mission_are_its_linked_delegations() {
        let db = db();
        let id = db
            .create_mission(&plan("Auftrag", &["a", "b"]))
            .unwrap()
            .mission
            .id;
        db.conn()
            .execute(
                "INSERT INTO delegations (from_bot, to_bot, brief, status, idempotency_key, created_at, reply) VALUES ('ava', 'bea', 'GEHEIMER BRIEF', 'answered', 'k', 5, 'ok')",
                [],
            )
            .unwrap();
        let delegation = db.conn().last_insert_rowid();
        db.link_delegation(delegation, id, 2).unwrap();
        let lanes = db.delegations_of_mission(id);
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].step_position, Some(2));
        assert_eq!(lanes[0].step_title.as_deref(), Some("b"));
        assert_eq!(lanes[0].to_bot, "bea");
        assert!(db.last_event_id(id) > 0);
    }
}
