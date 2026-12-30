//! Missions: a long request of a user turned into a plan with steps, proofs and a status.
//!
//! This file holds the shared types. The parts are small and mostly pure:
//! [`state`] (allowed moves), [`gate`] (may the mission be called done), [`contract`]
//! (answer block parser), [`view`] (card, status answer,
//! report) and [`store`] (SQLite). Step 6 phase 2 wires the module into the runner.

pub mod contract;
pub mod gate;
pub mod spec;
pub mod state;
pub mod store;
pub mod text;
pub mod view;

use crate::db::DbError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub type MissionId = i64;
pub type StepId = i64;

/// Most steps one mission may have. A plausibility limit, not the group rule.
pub const MAX_STEPS: usize = 30;
/// Longest title (mission or step) in characters.
pub const MAX_TITLE_CHARS: usize = 200;

/// Declares a fieldless enum with `ALL`, `as_str` (the SQL and JSON value) and `FromStr`.
macro_rules! str_enum {
    ($(#[$meta:meta])* $name:ident, $count:literal, { $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            /// Every variant, in declaration order.
            #[cfg_attr(not(test), allow(dead_code, reason = "not every enum needs the list yet"))]
            pub const ALL: [Self; $count] = [$(Self::$variant),+];

            /// The value stored in SQL and sent as JSON.
            #[cfg_attr(not(test), allow(dead_code, reason = "not every enum is stored yet"))]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl FromStr for $name {
            type Err = ();

            fn from_str(text: &str) -> Result<Self, ()> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(()),
                }
            }
        }
    };
}

str_enum! {
    /// Where a mission is in its life.
    MissionStatus, 9, {
        Planning => "planning",
        Running => "running",
        WaitingUser => "waiting_user",
        WaitingMac => "waiting_mac",
        PausedLimit => "paused_limit",
        Verifying => "verifying",
        Done => "done",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

impl MissionStatus {
    /// Done, failed or cancelled: nothing moves any more.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

str_enum! {
    /// Where one step is.
    StepStatus, 6, {
        Todo => "todo",
        Running => "running",
        Blocked => "blocked",
        Done => "done",
        Skipped => "skipped",
        Failed => "failed",
    }
}

impl StepStatus {
    /// Done or skipped: the step needs nothing more.
    pub fn is_closed(self) -> bool {
        matches!(self, Self::Done | Self::Skipped)
    }
}

str_enum! {
    /// What kind of evidence closes a step.
    ProofKind, 7, {
        File => "file",
        Url => "url",
        Text => "text",
        Screenshot => "screenshot",
        Command => "command",
        Delegation => "delegation",
        UserConfirmed => "user_confirmed",
    }
}

str_enum! {
    /// The status an Orbi reports at the end of a delegated piece of work.
    ContractStatus, 3, {
        Done => "done",
        Partial => "partial",
        Blocked => "blocked",
    }
}

str_enum! {
    /// What an entry in the event log records.
    EventKind, 12, {
        Created => "created",
        PlanSet => "plan_set",
        PlanRevised => "plan_revised",
        StepAdded => "step_added",
        StepStarted => "step_started",
        StepDone => "step_done",
        StepFailed => "step_failed",
        StepSkipped => "step_skipped",
        StepBlocked => "step_blocked",
        StatusChanged => "status_changed",
        DelegationLinked => "delegation_linked",
        Note => "note",
    }
}

impl EventKind {
    /// Whether this event shows the mission moved forward. Starting a step does not count.
    pub fn is_step_progress(self) -> bool {
        matches!(
            self,
            Self::StepDone
                | Self::StepSkipped
                | Self::StepFailed
                | Self::StepBlocked
                | Self::PlanSet
                | Self::PlanRevised
        )
    }
}

/// The chat a mission lives in. Two columns in SQL, because the ids of an Orbi and of a group
/// are both short ids and could collide.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ChatRef {
    Direct(String),
    Group(String),
}

impl ChatRef {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Direct(_) => "direct",
            Self::Group(_) => "group",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Direct(id) | Self::Group(id) => id,
        }
    }

    /// Rebuilds a chat from its two SQL columns; `None` for an unknown kind or an empty id.
    pub fn from_parts(kind: &str, id: String) -> Option<Self> {
        if id.is_empty() {
            return None;
        }
        match kind {
            "direct" => Some(Self::Direct(id)),
            "group" => Some(Self::Group(id)),
            _ => None,
        }
    }
}

/// Who does a step: an Orbi (by short id) or the user.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Owner {
    Orbi(String),
    User,
}

impl Owner {
    /// `"user"` or `"orbi:<id>"`.
    pub fn to_db(&self) -> String {
        match self {
            Self::Orbi(id) => format!("orbi:{id}"),
            Self::User => "user".to_string(),
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        match text.strip_prefix("orbi:") {
            Some("") => None,
            Some(id) => Some(Self::Orbi(id.to_string())),
            None if text == "user" => Some(Self::User),
            None => None,
        }
    }
}

/// The evidence that closed a step. `status` only applies to the kind delegation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proof {
    pub kind: ProofKind,
    pub value: String,
    pub status: Option<ContractStatus>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mission {
    pub id: MissionId,
    pub chat: ChatRef,
    /// Short id of the Orbi that owns the mission.
    pub owner: String,
    pub title: String,
    pub goal: String,
    pub done_when: String,
    pub status: MissionStatus,
    /// Counts plan changes. Only a plan change checks and raises it.
    pub revision: i64,
    /// The user message that started the mission; one mission per message.
    pub origin_message: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: StepId,
    pub mission_id: MissionId,
    pub position: i64,
    pub title: String,
    /// `None`: the owner of the mission does it.
    pub owner: Option<Owner>,
    pub status: StepStatus,
    /// The kind of evidence this step needs to be done, if any.
    pub proof_kind: Option<ProofKind>,
    pub proof: Option<Proof>,
    /// Why the step failed, was skipped or is blocked.
    pub note: Option<String>,
    pub attempts: i64,
    /// The revision that replaced this step; such a step is no longer active.
    pub revised_out: Option<i64>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionWithSteps {
    #[serde(flatten)]
    pub mission: Mission,
    pub steps: Vec<Step>,
}

impl MissionWithSteps {
    /// The steps of the current plan: those no revision has replaced.
    pub fn active_steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.revised_out.is_none())
    }

    /// Whether the first step that still needs work is the user's: the Orbi has nothing to do.
    pub fn next_is_users(&self) -> bool {
        self.active_steps()
            .filter(|s| !s.status.is_closed())
            .min_by_key(|s| s.position)
            .is_some_and(|s| s.owner == Some(Owner::User))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: i64,
    pub mission_id: MissionId,
    pub step_id: Option<StepId>,
    pub kind: EventKind,
    pub text: Option<String>,
    pub data: serde_json::Value,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewStep {
    pub title: String,
    pub owner: Option<Owner>,
    pub proof_kind: Option<ProofKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMission {
    pub chat: ChatRef,
    pub owner: String,
    pub title: String,
    pub goal: String,
    pub done_when: String,
    pub origin_message: Option<i64>,
    pub status: MissionStatus,
    pub steps: Vec<NewStep>,
}

impl NewMission {
    /// The smallest mission: the goal is the title, it runs, and it has one step with that title.
    pub fn minimal(
        chat: ChatRef,
        owner: String,
        title: String,
        origin_message: Option<i64>,
    ) -> Self {
        Self {
            chat,
            owner,
            goal: title.clone(),
            done_when: String::new(),
            origin_message,
            status: MissionStatus::Running,
            steps: vec![NewStep {
                title: title.clone(),
                owner: None,
                proof_kind: None,
            }],
            title,
        }
    }
}

/// A new plan for a running mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanChange {
    pub goal: String,
    pub done_when: String,
    pub steps: Vec<NewStep>,
    /// Why the plan changed; required from the second plan on.
    pub reason: Option<String>,
}

/// What stops a mission from being done. Each entry names the step by position and title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
#[allow(
    clippy::enum_variant_names,
    reason = "the variant names are the planned vocabulary"
)]
pub enum Missing {
    NoSteps,
    StepOpen {
        position: i64,
        title: String,
    },
    ProofMissing {
        position: i64,
        title: String,
        kind: ProofKind,
    },
    ProofWrongKind {
        position: i64,
        title: String,
        expected: ProofKind,
        given: ProofKind,
    },
    DelegationNotDone {
        position: i64,
        title: String,
    },
    SkipWithoutReason {
        position: i64,
        title: String,
    },
}

/// Why a mission operation was refused or failed.
#[derive(Debug, Clone)]
pub enum MissionError {
    NotFound,
    WrongState {
        current: &'static str,
        wanted: &'static str,
    },
    StaleRevision {
        current: i64,
    },
    Invalid(&'static str),
    GateOpen(Vec<Missing>),
    Db(DbError),
}

impl fmt::Display for MissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("Mission or step not found"),
            Self::WrongState { current, wanted } => {
                write!(f, "Cannot move from {current} to {wanted}")
            }
            Self::StaleRevision { current } => {
                write!(f, "The plan changed meanwhile (revision {current})")
            }
            Self::Invalid(why) => f.write_str(why),
            Self::GateOpen(missing) => write!(f, "Not done yet: {} open point(s)", missing.len()),
            Self::Db(error) => write!(f, "Database error: {error}"),
        }
    }
}

impl std::error::Error for MissionError {}

impl From<DbError> for MissionError {
    fn from(error: DbError) -> Self {
        Self::Db(error)
    }
}

impl From<rusqlite::Error> for MissionError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(error.into())
    }
}

/// The language of texts shown to the user. Not tied to `settings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    De,
    En,
}

impl Lang {
    /// `"de"` is German, anything else English (the default).
    pub fn from_code(code: &str) -> Self {
        if code == "de" { Self::De } else { Self::En }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Debug;

    /// `as_str`, `FromStr`, serde and `ALL` agree for one enum.
    fn check_enum<T>(all: &[T], as_str: fn(T) -> &'static str)
    where
        T: Copy + Debug + PartialEq + FromStr + Serialize + serde::de::DeserializeOwned,
    {
        for &variant in all {
            let text = as_str(variant);
            assert_eq!(text.parse::<T>().ok(), Some(variant), "{text}");
            assert_eq!(
                serde_json::to_value(variant).unwrap(),
                serde_json::json!(text)
            );
            assert_eq!(serde_json::from_value::<T>(text.into()).unwrap(), variant);
        }
        assert!("".parse::<T>().is_err());
        assert!("nonsense".parse::<T>().is_err());
        assert!("Done ".parse::<T>().is_err());
    }

    #[test]
    fn enums_round_trip_through_text_and_json() {
        check_enum(&MissionStatus::ALL, MissionStatus::as_str);
        check_enum(&StepStatus::ALL, StepStatus::as_str);
        check_enum(&ProofKind::ALL, ProofKind::as_str);
        check_enum(&ContractStatus::ALL, ContractStatus::as_str);
        check_enum(&EventKind::ALL, EventKind::as_str);
        assert_eq!(MissionStatus::ALL.len(), 9);
        assert_eq!(StepStatus::ALL.len(), 6);
        assert_eq!(ProofKind::ALL.len(), 7);
        assert_eq!(ProofKind::ALL[4], ProofKind::Command);
        assert_eq!(EventKind::ALL.len(), 12);
    }

    #[test]
    fn terminal_and_closed_states() {
        let terminal: Vec<_> = MissionStatus::ALL
            .into_iter()
            .filter(|s| s.is_terminal())
            .collect();
        assert_eq!(
            terminal,
            [
                MissionStatus::Done,
                MissionStatus::Failed,
                MissionStatus::Cancelled
            ]
        );
        let closed: Vec<_> = StepStatus::ALL
            .into_iter()
            .filter(|s| s.is_closed())
            .collect();
        assert_eq!(closed, [StepStatus::Done, StepStatus::Skipped]);
    }

    #[test]
    fn step_progress_events() {
        let progress: Vec<_> = EventKind::ALL
            .into_iter()
            .filter(|k| k.is_step_progress())
            .collect();
        assert_eq!(
            progress,
            [
                EventKind::PlanSet,
                EventKind::PlanRevised,
                EventKind::StepDone,
                EventKind::StepFailed,
                EventKind::StepSkipped,
                EventKind::StepBlocked,
            ]
        );
        assert!(!EventKind::StepStarted.is_step_progress());
    }

    #[test]
    fn owner_round_trips_and_rejects_garbage() {
        for owner in [Owner::User, Owner::Orbi("ava".into())] {
            assert_eq!(Owner::from_db(&owner.to_db()), Some(owner));
        }
        assert_eq!(Owner::User.to_db(), "user");
        assert_eq!(Owner::Orbi("ava".into()).to_db(), "orbi:ava");
        for bad in ["", "orbi:", "orbi", "User", "bot:ava", " user"] {
            assert_eq!(Owner::from_db(bad), None, "{bad:?}");
        }
        assert_eq!(
            serde_json::to_value(Owner::Orbi("ava".into())).unwrap(),
            serde_json::json!({"kind": "orbi", "id": "ava"})
        );
        assert_eq!(
            serde_json::to_value(Owner::User).unwrap(),
            serde_json::json!({"kind": "user"})
        );
    }

    #[test]
    fn chat_ref_round_trips_and_rejects_garbage() {
        for chat in [ChatRef::Direct("x".into()), ChatRef::Group("x".into())] {
            let back = ChatRef::from_parts(chat.kind(), chat.id().to_string());
            assert_eq!(back, Some(chat));
        }
        assert_ne!(ChatRef::Direct("x".into()), ChatRef::Group("x".into()));
        assert_eq!(ChatRef::Direct("a".into()).kind(), "direct");
        assert_eq!(ChatRef::Group("a".into()).kind(), "group");
        assert_eq!(ChatRef::from_parts("channel", "x".into()), None);
        assert_eq!(ChatRef::from_parts("direct", String::new()), None);
        assert_eq!(ChatRef::from_parts("", "x".into()), None);
        assert_eq!(
            serde_json::to_value(ChatRef::Group("g1".into())).unwrap(),
            serde_json::json!({"kind": "group", "id": "g1"})
        );
    }

    #[test]
    fn minimal_mission_has_one_step_with_the_title() {
        let chat = ChatRef::Direct("ava".into());
        let new = NewMission::minimal(chat.clone(), "ava".into(), "Tidy up".into(), Some(7));
        assert_eq!(new.chat, chat);
        assert_eq!(new.owner, "ava");
        assert_eq!(new.title, "Tidy up");
        assert_eq!(new.goal, "Tidy up");
        assert_eq!(new.done_when, "");
        assert_eq!(new.origin_message, Some(7));
        assert_eq!(new.status, MissionStatus::Running);
        assert_eq!(
            new.steps,
            [NewStep {
                title: "Tidy up".into(),
                owner: None,
                proof_kind: None
            }]
        );
        assert!(new.steps.len() <= MAX_STEPS);
        assert!(new.title.chars().count() <= MAX_TITLE_CHARS);
    }

    #[test]
    fn language_codes() {
        assert_eq!(Lang::from_code("en"), Lang::En);
        assert_eq!(Lang::from_code("de"), Lang::De);
        assert_eq!(Lang::from_code(""), Lang::En);
        assert_eq!(Lang::from_code("fr"), Lang::En);
    }

    pub(crate) fn step(position: i64, status: StepStatus, revised_out: Option<i64>) -> Step {
        Step {
            id: position,
            mission_id: 1,
            position,
            title: format!("Step {position}"),
            owner: None,
            status,
            proof_kind: None,
            proof: None,
            note: None,
            attempts: 0,
            revised_out,
            started_at: None,
            finished_at: None,
            updated_at: 0,
        }
    }

    #[test]
    fn active_steps_skip_replaced_ones() {
        let new = NewMission::minimal(ChatRef::Direct("a".into()), "a".into(), "T".into(), None);
        let mission = Mission {
            id: 1,
            chat: new.chat,
            owner: new.owner,
            title: new.title,
            goal: new.goal,
            done_when: new.done_when,
            status: new.status,
            revision: 2,
            origin_message: None,
            created_at: 0,
            updated_at: 0,
            finished_at: None,
        };
        let m = MissionWithSteps {
            mission,
            steps: vec![
                step(1, StepStatus::Done, None),
                step(2, StepStatus::Skipped, Some(2)),
                step(3, StepStatus::Todo, None),
            ],
        };
        let positions: Vec<i64> = m.active_steps().map(|s| s.position).collect();
        assert_eq!(positions, [1, 3]);
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(json["doneWhen"], "");
        assert_eq!(json["chat"]["kind"], "direct");
        assert_eq!(json["steps"][1]["revisedOut"], 2);
    }

    #[test]
    fn errors_convert_and_print() {
        let from_db: MissionError = DbError("disk full".into()).into();
        assert_eq!(from_db.to_string(), "Database error: disk full");
        let from_sqlite: MissionError = rusqlite::Error::QueryReturnedNoRows.into();
        assert!(matches!(from_sqlite, MissionError::Db(_)));
        assert_eq!(
            MissionError::NotFound.to_string(),
            "Mission or step not found"
        );
        let wrong = MissionError::WrongState {
            current: "done",
            wanted: "running",
        };
        assert_eq!(wrong.to_string(), "Cannot move from done to running");
        assert!(
            MissionError::StaleRevision { current: 3 }
                .to_string()
                .contains('3')
        );
        assert_eq!(MissionError::Invalid("No reason").to_string(), "No reason");
        let gate = MissionError::GateOpen(vec![Missing::NoSteps]);
        assert_eq!(gate.to_string(), "Not done yet: 1 open point(s)");
        let _: &dyn std::error::Error = &gate;
    }

    #[test]
    fn missing_serializes_in_camel_case() {
        let json = serde_json::to_value(Missing::ProofWrongKind {
            position: 2,
            title: "T".into(),
            expected: ProofKind::File,
            given: ProofKind::Text,
        })
        .unwrap();
        assert!(json.get("proof_wrong_kind").is_some());
        assert_eq!(json["proof_wrong_kind"]["given"], "text");
    }

    #[test]
    fn proof_and_event_use_camel_case_keys() {
        let proof = Proof {
            kind: ProofKind::Delegation,
            value: "7".into(),
            status: Some(ContractStatus::Done),
            at: 5,
        };
        let json = serde_json::to_value(&proof).unwrap();
        assert_eq!(json["kind"], "delegation");
        assert_eq!(json["status"], "done");
        let event = Event {
            id: 1,
            mission_id: 2,
            step_id: Some(3),
            kind: EventKind::StepDone,
            text: None,
            data: serde_json::json!({}),
            at: 9,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["missionId"], 2);
        assert_eq!(json["stepId"], 3);
        let change = PlanChange {
            goal: "G".into(),
            done_when: "D".into(),
            steps: Vec::new(),
            reason: Some("why".into()),
        };
        let json = serde_json::to_value(&change).unwrap();
        assert_eq!(json["doneWhen"], "D");
        assert_eq!(serde_json::from_value::<PlanChange>(json).unwrap(), change);
    }
}
