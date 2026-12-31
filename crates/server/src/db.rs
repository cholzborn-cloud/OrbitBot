//! SQLite storage: Orbis (table `bots`), messages, routines, approvals, groups, attachments,
//! usage, task notes, vault, plugins and the work log.
//! One connection behind a mutex; every call is short.

use crate::approval_review::ApprovalMode;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// An entry the memory upkeep removed (ADR 41).
#[derive(Debug, Clone)]
pub struct MemoryTrash {
    pub id: i64,
    /// The Orbi whose `MEMORY.md` it was, `""` for `USER.md`.
    pub owner: String,
    pub text: String,
    pub section: String,
    pub reason: String,
    pub replacement: String,
    pub removed_at: i64,
}

#[derive(Clone, Serialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub job: Option<String>,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The harness's fast mode, where it has one.
    pub fast: bool,
    pub figure: String,
    pub color: Option<String>,
    #[serde(skip)]
    pub session_id: Option<String>,
    /// The harness session for work other Orbis delegate ([agent] turns), so it never grows
    /// the context of the Orbi's own task.
    #[serde(skip)]
    pub peer_session_id: Option<String>,
    pub primary: bool,
    /// Bumped on every profile change, for optimistic `botctl orbi update`.
    pub version: i64,
    /// New messages of the Orbi since the user last read its chat.
    pub unread: i64,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// What happens to an action that would get a card (ADR 33). Only the user changes it.
    #[serde(rename = "approvalMode")]
    pub approval_mode: ApprovalMode,
    /// The user chose the mode of this Orbi by hand: a change of the default leaves it alone.
    #[serde(rename = "approvalModeOwn")]
    pub approval_mode_own: bool,
}

#[derive(Clone, Serialize, serde::Deserialize)]
pub struct Attachment {
    pub id: String,
    #[serde(rename = "botId")]
    pub bot_id: String,
    pub name: String,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    pub size: i64,
    /// The number of files of a folder (type `inode/directory`); nothing for a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// Where the original lies on the user's Mac (ADR 43). Shown in the chat, never sent back.
    #[serde(default, rename = "macPath", skip_serializing_if = "Option::is_none")]
    pub mac_path: Option<String>,
    /// The server holds no bytes: the card is only a pointer to the file on the Mac.
    #[serde(
        default,
        rename = "onlyOnMac",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub only_on_mac: bool,
}

#[derive(Clone, Serialize)]
pub struct Message {
    pub id: i64,
    #[serde(rename = "botId")]
    pub bot_id: String,
    /// "user", "bot", "routine", "peer", "reply", "sent", "event", "wake" or "status" (the
    /// server's answer to a status question)
    pub role: String,
    pub text: String,
    /// A card: `{kind: "question"|"handoff"|"approval", …}`
    pub card: Option<Value>,
    pub error: bool,
    /// "queued" | "running" | "done" for messages that start a run
    #[serde(skip)]
    pub status: Option<String>,
    /// For "peer", "reply" and "sent" messages: the other Orbi's id.
    #[serde(rename = "fromBot")]
    pub from_bot: Option<String>,
    #[serde(rename = "replyTo")]
    pub reply_to: Option<i64>,
    pub reactions: Value,
    pub attachments: Vec<Attachment>,
    /// The answer to a card (question, handoff). The Orbi gets it as a turn; the chat shows it
    /// only inside the card, so no client lists it (history, live, preview, search).
    #[serde(rename = "cardAnswer")]
    pub card_answer: bool,
    /// A "Stand?" question of the user (phase 3): never a turn of its own.
    #[serde(rename = "statusAsk")]
    pub status_ask: bool,
    /// For "sent", "peer" and "reply" messages: the delegation they belong to (ADR 23). Old rows
    /// the migration could not match stay None. The asked Orbi's `--here` bubble (`msg_kind`
    /// "here") is linked to its delegation too, so it is posted once per delegation.
    #[serde(rename = "delegationId")]
    pub delegation_id: Option<i64>,
    /// The request an Orbi's bubble answers (the key of `order_of`). None for old and server rows.
    #[serde(rename = "requestId")]
    pub request_id: Option<i64>,
    /// "interim", "final" or "notice" (a server text) for a bubble of a request; "here" for the
    /// asked Orbi's one sentence about a delegation (`botctl say --here`, no request); "stopped"
    /// for the server's line under stopped work (role "status"); None otherwise.
    #[serde(rename = "msgKind")]
    pub msg_kind: Option<String>,
    /// Set when a final bubble got a new text.
    #[serde(rename = "correctedAt")]
    pub corrected_at: Option<i64>,
    /// "14 Schritte · 3 min": the steps of the turn that ended on this bubble (D5), `{turn, count, ms}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Value>,
    /// Set on a user message the working Orbi heard (steering).
    #[serde(rename = "heardAt")]
    pub heard_at: Option<i64>,
    /// Why a user message waits: "group", "agent", "card", "file" or "status".
    #[serde(rename = "waitReason")]
    pub wait_reason: Option<String>,
    /// The `clientId` of the user's send: a window that never got the answer to it sees it here.
    #[serde(rename = "clientId", skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(rename = "at")]
    pub created_at: i64,
}

#[derive(Clone, Serialize)]
pub struct UsageRun {
    pub id: i64,
    pub status: Option<String>,
    #[serde(rename = "botId")]
    pub bot_id: String,
    pub harness: String,
    pub model: String,
    #[serde(rename = "startedAt")]
    pub started_at: i64,
    #[serde(rename = "durationMs")]
    pub duration_ms: i64,
    #[serde(rename = "inputTokens")]
    pub input_tokens: Option<i64>,
    #[serde(rename = "outputTokens")]
    pub output_tokens: Option<i64>,
    #[serde(rename = "costUsd")]
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Serialize)]
pub struct Routine {
    pub id: String,
    #[serde(rename = "botId")]
    pub bot_id: String,
    pub name: String,
    /// Five-field cron; empty for a one-time routine.
    pub cron: String,
    /// A one-time routine's moment (ms). It disables itself after its run.
    #[serde(rename = "onceAt")]
    pub once_at: Option<i64>,
    pub instruction: String,
    pub enabled: bool,
    /// After downtime: run a missed routine once (true) or skip it (false).
    #[serde(rename = "catchUp")]
    pub catch_up: bool,
    /// The group its runs start a discussion in; None = the Orbi's own chat (ADR 21).
    #[serde(rename = "groupId")]
    pub group_id: Option<String>,
    /// Bearer key for `POST /hooks/routines/:id`. Never shown to Orbis.
    #[serde(skip)]
    pub webhook_key: Option<String>,
    #[serde(rename = "lastRunAt")]
    pub last_run_at: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// What starts the routine instead of a schedule: `{kind:"mail", …}` (step 7). None = the schedule.
    pub trigger: Option<Value>,
    /// When a run writes: "always", "news" or "open". `None`: nobody chose, it runs as in 0.5.11 (ADR 39).
    pub report: Option<String>,
    /// The program and model its runs use; `None` = those of the Orbi (ADR 39).
    #[serde(rename = "model")]
    pub own_model: Option<crate::routine::model::OwnModel>,
    /// The script that looks for news before a run (ADR 39).
    pub check: Option<crate::routine::check::Check>,
    /// The Orbis that work on with its result, in order (ADR 39).
    pub next: Vec<crate::routine::chain::Next>,
}

#[derive(Clone, Serialize)]
pub struct RoutineRun {
    pub id: i64,
    #[serde(rename = "routineId")]
    pub routine_id: String,
    #[serde(rename = "messageId")]
    pub message_id: Option<i64>,
    /// "schedule", "once", "catch-up", "webhook" or "manual"
    pub trigger: String,
    /// "queued", "done", "quiet" (nothing new, no message), "error", "stopped", "skipped" or
    /// "busy" (its group was working)
    pub status: String,
    pub at: i64,
    /// One line for the user: why the run went the way it did.
    pub note: Option<String>,
}

/// A turn whose discussion the user stopped (`card.stopped`, see `stop_discussion`) never runs.
const NOT_STOPPED: &str = "COALESCE(json_extract(card, '$.stopped'), 0) != 1";

/// What `submit_message` writes.
#[derive(Default)]
pub struct Submission<'a> {
    pub key: Option<&'a str>,
    pub text: &'a str,
    pub reply_to: Option<i64>,
    pub files: &'a [Attachment],
    /// A turn runs for it; otherwise the server handled it (a handoff answer).
    pub queued: bool,
    /// It answers a card: the Orbi gets it, no chat lists it.
    pub card_answer: bool,
    /// Cards of the same Orbi to store with it (picked options), by message id.
    pub cards: &'a [(i64, Value)],
    /// Each stored card names this message as its answer (`answeredBy`).
    pub link_cards: bool,
}

#[derive(Default)]
pub struct RoutinePatch {
    pub mail: Option<Option<crate::mail::store::MailTrigger>>,
    pub revoke_grants: bool,
    pub name: Option<String>,
    pub cron: Option<String>,
    pub once_at: Option<Option<i64>>,
    pub instruction: Option<String>,
    pub enabled: Option<bool>,
    pub catch_up: Option<bool>,
    pub webhook_key: Option<Option<String>>,
    pub group_id: Option<Option<String>>,
    pub report: Option<Option<String>>,
    pub own_model: Option<Option<crate::routine::model::OwnModel>>,
    pub check: Option<Option<String>>,
    pub next: Option<Vec<crate::routine::chain::Next>>,
    /// A reminder an Orbi notes in a check-in: its run is one, too (ADR 40).
    pub nudge: bool,
    /// Made by a run from outside: its own runs count as one too.
    pub outside: Option<bool>,
}

#[derive(Clone, Serialize)]
pub struct TaskNote {
    pub goal: String,
    pub done: String,
    pub next: String,
    pub revision: i64,
    #[serde(rename = "updatedAt")]
    pub updated_at: i64,
}

/// One Orbi asked another (`botctl ask`). Ends exactly once: answered, failed, cancelled or
/// expired; the answer reaches the asker exactly once (`delivered_at`). See ADR 14.
#[derive(Clone, Serialize, Debug)]
pub struct Delegation {
    pub id: i64,
    #[serde(rename = "fromBot")]
    pub from_bot: String,
    #[serde(rename = "toBot")]
    pub to_bot: String,
    /// The group chat the asker was answering in; None = its direct chat.
    pub origin: Option<String>,
    #[serde(rename = "parentId")]
    pub parent_id: Option<i64>,
    #[serde(rename = "rootId")]
    pub root_id: i64,
    pub depth: i64,
    pub brief: String,
    /// queued, running, answered, failed, cancelled or expired
    pub status: String,
    pub reply: Option<String>,
    #[serde(rename = "deliveredAt")]
    pub delivered_at: Option<i64>,
    /// The asker's turn (message id) that created it.
    #[serde(rename = "turnId")]
    pub turn_id: i64,
    /// The asked Orbi's turn that works on it.
    #[serde(rename = "messageId")]
    pub message_id: Option<i64>,
    /// The `[task done]` turn that brought the answer to the asker.
    #[serde(rename = "replyMessageId")]
    pub reply_message_id: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    pub deadline: Option<i64>,
    pub attempts: i64,
    #[serde(rename = "finishedAt")]
    pub finished_at: Option<i64>,
    /// The one sentence the asker wrote for the user (`botctl ask --say`), masked, at most 200 characters.
    pub say: Option<String>,
}

pub const DELEGATION_OPEN: [&str; 2] = ["queued", "running"];

/// At most this many messages with files of the asked Orbi count for one delegation
/// (`Db::delegation_files`).
pub const DELEGATION_FILE_ROWS: usize = 50;

impl Delegation {
    pub fn is_open(&self) -> bool {
        DELEGATION_OPEN.contains(&self.status.as_str())
    }
}

/// Where the asker's note of a new delegation went: its direct chat (`sent` row) or, when the
/// asker was in a group turn, the group (a `handoff` row of `group_messages`, D15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentRow {
    Direct(i64),
    Group(i64),
}

/// The asked Orbi's `peer` turn and the asker's note of a new delegation.
pub type NewTurns = Option<(i64, SentRow)>;

/// What `create_delegation` needs besides the two Orbis.
pub struct NewDelegation<'a> {
    pub from_bot: &'a str,
    pub to_bot: &'a str,
    pub origin: Option<&'a str>,
    pub parent_id: Option<i64>,
    pub root_id: Option<i64>,
    pub depth: i64,
    pub brief: &'a str,
    pub idempotency_key: &'a str,
    pub turn_id: i64,
    pub deadline: Option<i64>,
    /// The sentence for the user's handoff line. Not part of the idempotency key.
    pub say: Option<&'a str>,
    /// Join an open delegation from the same asker to the same Orbi in the same task instead.
    pub join: bool,
}

#[derive(Clone, Serialize)]
pub struct Approval {
    pub id: i64,
    #[serde(rename = "botId")]
    pub bot_id: String,
    #[serde(rename = "messageId")]
    pub message_id: Option<i64>,
    /// The chat that shows the card: always the Orbi's own, also for work in a group.
    #[serde(rename = "chatType")]
    pub chat_type: &'static str,
    #[serde(rename = "chatId")]
    pub chat_id: String,
    pub reason: String,
    pub kind: String,
    pub text: String,
    pub detail: Option<String>,
    /// "pending" | "allowed" | "denied" | "expired" | "closed" (a new user message)
    pub status: String,
    /// "Immer erlauben" can be offered for this card's reason (see `RiskReason`).
    #[serde(rename = "alwaysAllow")]
    pub always_allow: bool,
    /// "user": from a turn the user started, never expires; "background": expires.
    pub origin: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: Option<i64>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    #[serde(rename = "decidedAt")]
    pub decided_at: Option<i64>,
}

#[derive(Clone, Serialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: String,
    pub command: String,
    pub args: Vec<String>,
    pub headers: Value,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

#[derive(Clone, Serialize)]
pub struct VaultEntry {
    pub id: String,
    pub name: String,
    pub kind: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: i64,
    #[serde(skip)]
    pub created_at: i64,
    #[serde(skip)]
    pub ciphertext: Vec<u8>,
    #[serde(skip)]
    pub nonce: Vec<u8>,
}

/// Who answers in the first round of a group discussion: `team` in order (the first leads when
/// there are several), `all` when nobody in particular was named, `together` when the user called
/// several by name in one message, `why` for the turn prompt.
pub struct FirstRound<'a> {
    pub team: &'a [String],
    pub all: bool,
    pub together: bool,
    pub why: Option<&'a str>,
}

#[derive(Clone, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// The user's standing instruction for every member. It never waives an approval card.
    pub instruction: Option<String>,
    /// Orbi ids, in team order.
    pub members: Vec<String>,
    /// What every member runs with in this group, apart from its direct chat.
    #[serde(flatten)]
    pub model: GroupModel,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// Time of the newest group message, for sorting the chat list.
    #[serde(rename = "lastMessageAt")]
    pub last_message_at: Option<i64>,
    /// Messages from an Orbi since the user last opened the group chat.
    pub unread: i64,
    /// The member that keeps the running discussion together.
    pub lead: Option<String>,
    /// Members whose turn for this group is queued and has not started.
    pub waiting: Vec<String>,
}

#[derive(Clone, Serialize)]
pub struct GroupModel {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct GroupMessage {
    pub id: i64,
    #[serde(rename = "groupId")]
    pub group_id: String,
    /// The Orbi that wrote it; None = the user, or the routine below.
    pub sender: Option<String>,
    /// Name of the routine that started this discussion: background work, never the user's words.
    pub routine: Option<String>,
    pub text: String,
    #[serde(rename = "replyTo")]
    pub reply_to: Option<i64>,
    pub reactions: Value,
    pub attachments: Vec<Attachment>,
    /// `None`, `"status_ask"` or `"status_answer"` (phase 3). Only `None` messages are part of
    /// the discussion: Orbis never see the others and no round starts from them.
    pub kind: Option<String>,
    /// "14 Schritte · 3 min" of the turn that ended on this bubble (D5), `{turn, count, ms}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Value>,
    /// The delegation a `handoff` row belongs to (D15).
    #[serde(rename = "delegationId", skip_serializing_if = "Option::is_none")]
    pub delegation_id: Option<i64>,
    /// `member`: the text of a member that did not get the voice; shown as an openable row under
    /// the routing line. Never the `kind` column: that would drop it from the discussion (D15).
    #[serde(rename = "msgKind", skip_serializing_if = "Option::is_none")]
    pub msg_kind: Option<String>,
    /// The user's root message of the request this row belongs to.
    #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
    pub request_id: Option<i64>,
    /// The result cards under this bubble (`botctl show` in a group turn).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<Value>,
    /// The `clientId` of the user's send: a window that never got the answer to it sees it here.
    #[serde(rename = "clientId", skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(rename = "at")]
    pub created_at: i64,
}

fn steps_column(r: &Row) -> rusqlite::Result<Option<Value>> {
    let text: Option<String> = r.get("steps")?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

/// Without the fingerprint that is stored behind it (`main.rs` client_key).
fn client_id_column(r: &Row) -> rusqlite::Result<Option<String>> {
    let key: Option<String> = r.get("client_id")?;
    Ok(key.map(|key| {
        key.split_once('.')
            .map_or(key.as_str(), |(id, _)| id)
            .to_owned()
    }))
}

fn json_column(r: &Row, column: &str) -> rusqlite::Result<Value> {
    let text: String = r.get(column)?;
    Ok(serde_json::from_str(&text).unwrap_or_else(|_| json!([])))
}

fn attachment_column(r: &Row) -> rusqlite::Result<Vec<Attachment>> {
    let text: String = r.get("attachments")?;
    Ok(serde_json::from_str(&text).unwrap_or_default())
}

fn group_message_row(r: &Row) -> rusqlite::Result<GroupMessage> {
    Ok(GroupMessage {
        id: r.get("id")?,
        group_id: r.get("group_id")?,
        sender: r.get("sender")?,
        routine: r.get("routine")?,
        text: r.get("text")?,
        reply_to: r.get("reply_to")?,
        reactions: json_column(r, "reactions")?,
        attachments: attachment_column(r)?,
        kind: r.get("kind")?,
        steps: steps_column(r)?,
        delegation_id: r.get("delegation_id")?,
        msg_kind: r.get("msg_kind")?,
        request_id: r.get("request_id")?,
        card: r
            .get::<_, Option<String>>("card")?
            .and_then(|card| serde_json::from_str(&card).ok()),
        client_id: client_id_column(r)?,
        created_at: r.get("created_at")?,
    })
}

/// "Always allow" (`mode: "allow"`) or "ask first" (`mode: "ask"`) for one approval
/// reason, optionally only for one Orbi and only when the card text contains `contains`.
#[derive(Clone, Serialize)]
pub struct ApprovalRule {
    pub id: i64,
    pub reason: String,
    pub mode: String,
    #[serde(rename = "botId")]
    pub bot_id: Option<String>,
    pub contains: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

#[derive(Default)]
pub struct BotPatch {
    pub name: Option<String>,
    pub job: Option<Option<String>>,
    pub harness: Option<String>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    pub figure: Option<String>,
    pub color: Option<Option<String>>,
    pub fast: Option<bool>,
    pub approval_mode: Option<ApprovalMode>,
    pub approval_mode_own: Option<bool>,
    /// `Some(None)` resets both harness sessions (main and delegated work).
    pub session_id: Option<Option<String>>,
    pub peer_session_id: Option<Option<String>>,
    /// `Some(true)` adds one new message to the unread count, `Some(false)` clears it.
    pub unread: Option<bool>,
}

/// A database write that failed (disk full, locked file, broken file). Callers answer 500 or log
/// it; nothing in the server panics for it.
#[derive(Debug, Clone)]
pub struct DbError(pub String);

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<rusqlite::Error> for DbError {
    fn from(error: rusqlite::Error) -> Self {
        DbError(error.to_string())
    }
}

impl From<serde_json::Error> for DbError {
    fn from(error: serde_json::Error) -> Self {
        DbError(error.to_string())
    }
}

impl From<DbError> for String {
    fn from(error: DbError) -> Self {
        format!("Database error: {}", error.0)
    }
}

impl From<DbError> for crate::error::ApiError {
    fn from(error: DbError) -> Self {
        warn!("db", "Could not write: {error}");
        crate::error::ApiError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "The database could not save this",
        )
    }
}

pub type DbResult<T> = Result<T, DbError>;

/// A row that was just written and cannot be read back is a failed write.
pub(crate) fn found<T>(row: Option<T>) -> DbResult<T> {
    row.ok_or_else(|| DbError("the saved row is missing".into()))
}

/// For code that has nobody to tell: log the failure and go on without the value.
pub trait Report<T> {
    fn report(self, what: &str) -> Option<T>;
}

impl<T> Report<T> for DbResult<T> {
    fn report(self, what: &str) -> Option<T> {
        self.map_err(|error| warn!("db", "Could not {what}: {error}"))
            .ok()
    }
}

pub struct Db(Mutex<Connection>);

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn default_figure(id: &str, primary: bool) -> &'static str {
    if primary {
        return "strobi"; // the old Orbit app's main Orbi
    }
    crate::settings::FIGURES[look_hash(id) % 15]
}

/// The same number as `hash` in orbis.js, which colours an Orbi without a colour of its own.
fn look_hash(id: &str) -> usize {
    id.bytes().fold(7u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    }) as usize
}

/// Figure and colour of a new Orbi: a pair no other Orbi has, and of those one whose figure and
/// colour are the least used. `figure` and `color` are what was asked for already. The same rule as
/// `freeLook` in orbis.js. Only the 15 figures the app draws: the others are old names.
fn free_look(
    bots: &[Bot],
    id: &str,
    figure: Option<&str>,
    color: Option<&str>,
) -> (String, String) {
    use crate::settings::{COLORS, FIGURES};
    let own = &COLORS[..COLORS.len() - 2];
    let taken: Vec<(&str, &str)> = bots
        .iter()
        .map(|bot| {
            let auto = own[look_hash(&bot.id) % own.len()];
            let color = match bot.color.as_deref() {
                Some("#e74897") => "#de3a8e", // the main Orbi's pink, stored as the dark value
                color => color.unwrap_or(auto),
            };
            (bot.figure.as_str(), color)
        })
        .collect();
    let start = look_hash(id);
    let figures: Vec<&str> = figure.map_or_else(|| FIGURES[..15].to_vec(), |figure| vec![figure]);
    let colors: Vec<&str> = color.map_or_else(|| own.to_vec(), |color| vec![color]);
    let count =
        |same: &dyn Fn(&(&str, &str)) -> bool| taken.iter().filter(|look| same(look)).count();
    let (figure, color) = figures
        .iter()
        .enumerate()
        .flat_map(|(f, figure)| {
            colors
                .iter()
                .enumerate()
                .map(move |(c, color)| (f, *figure, c, *color))
        })
        .min_by_key(|&(f, figure, c, color)| {
            (
                count(&|look| look.0 == figure && look.1.eq_ignore_ascii_case(color)),
                count(&|look| look.0 == figure) + count(&|look| look.1.eq_ignore_ascii_case(color)),
                (f + start) % 15,
                (c + start) % own.len(),
            )
        })
        .map(|(_, figure, _, color)| (figure, color))
        .expect("there is always a figure and a colour");
    (figure.to_string(), color.to_string())
}

fn bot_row(r: &Row) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: r.get("id")?,
        name: r.get("name")?,
        job: r.get("job")?,
        harness: r.get("harness")?,
        model: r.get("model")?,
        effort: r.get("effort")?,
        fast: r.get("fast")?,
        figure: r.get("figure")?,
        color: r.get("color")?,
        session_id: r.get("session_id")?,
        peer_session_id: r.get("peer_session_id")?,
        primary: r.get("primary_bot")?,
        version: r.get("version")?,
        unread: r.get("unread")?,
        created_at: r.get("created_at")?,
        // A value nobody wrote asks, the safe side.
        approval_mode: ApprovalMode::parse(&r.get::<_, String>("approval_mode")?)
            .unwrap_or(ApprovalMode::Ask),
        approval_mode_own: r.get("approval_mode_own")?,
    })
}

pub(crate) fn message_row(r: &Row) -> rusqlite::Result<Message> {
    let card: Option<String> = r.get("card")?;
    Ok(Message {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        role: r.get("role")?,
        text: r.get("text")?,
        card: card.and_then(|s| serde_json::from_str(&s).ok()),
        error: r.get("error")?,
        status: r.get("status")?,
        from_bot: r.get("from_bot")?,
        reply_to: r.get("reply_to")?,
        reactions: json_column(r, "reactions")?,
        attachments: attachment_column(r)?,
        card_answer: r.get("card_answer")?,
        status_ask: r.get("status_ask")?,
        delegation_id: r.get("delegation_id")?,
        request_id: r.get("request_id")?,
        msg_kind: r.get("msg_kind")?,
        corrected_at: r.get("corrected_at")?,
        steps: steps_column(r)?,
        heard_at: r.get("heard_at")?,
        wait_reason: r.get("wait_reason")?,
        client_id: client_id_column(r)?,
        created_at: r.get("created_at")?,
    })
}

fn attachment_row(r: &Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        name: r.get("name")?,
        media_type: r.get("media_type")?,
        size: r.get("size")?,
        files: r.get("files")?,
        created_at: r.get("created_at")?,
        mac_path: r.get("mac_path")?,
        only_on_mac: r.get::<_, Option<bool>>("only_mac")?.unwrap_or(false),
    })
}

fn usage_row(r: &Row) -> rusqlite::Result<UsageRun> {
    Ok(UsageRun {
        id: r.get("id")?,
        status: r.get("status")?,
        bot_id: r.get("bot_id")?,
        harness: r.get("harness")?,
        model: r.get("model")?,
        started_at: r.get("started_at")?,
        duration_ms: r.get("duration_ms")?,
        input_tokens: r.get("input_tokens")?,
        output_tokens: r.get("output_tokens")?,
        cost_usd: r.get("cost_usd")?,
    })
}

fn routine_row(r: &Row) -> rusqlite::Result<Routine> {
    Ok(Routine {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        name: r.get("name")?,
        cron: r.get("cron")?,
        once_at: r.get("once_at")?,
        instruction: r.get("instruction")?,
        enabled: r.get("enabled")?,
        catch_up: r.get("catch_up")?,
        group_id: r.get("group_id")?,
        webhook_key: r.get("webhook_key")?,
        last_run_at: r.get("last_run_at")?,
        created_at: r.get("created_at")?,
        trigger: r
            .get::<_, Option<String>>("trigger")?
            .and_then(|text| serde_json::from_str(&text).ok()),
        report: r.get("report")?,
        own_model: crate::routine::model::row(r)?,
        check: crate::routine::check::row(r)?,
        next: crate::routine::chain::row(r)?,
    })
}

fn note_order_key(bot_id: &str) -> String {
    format!("note_order:{bot_id}")
}

fn task_note_row(r: &Row) -> rusqlite::Result<TaskNote> {
    Ok(TaskNote {
        goal: r.get("goal")?,
        done: r.get("done")?,
        next: r.get("next")?,
        revision: r.get("revision")?,
        updated_at: r.get("updated_at")?,
    })
}

fn delegation_row(r: &Row) -> rusqlite::Result<Delegation> {
    Ok(Delegation {
        id: r.get("id")?,
        from_bot: r.get("from_bot")?,
        to_bot: r.get("to_bot")?,
        origin: r.get("origin")?,
        parent_id: r.get("parent_id")?,
        root_id: r.get("root_id")?,
        depth: r.get("depth")?,
        brief: r.get("brief")?,
        status: r.get("status")?,
        reply: r.get("reply")?,
        delivered_at: r.get("delivered_at")?,
        turn_id: r.get("turn_id")?,
        message_id: r.get("message_id")?,
        reply_message_id: r.get("reply_message_id")?,
        created_at: r.get("created_at")?,
        deadline: r.get("deadline")?,
        attempts: r.get("attempts")?,
        finished_at: r.get("finished_at")?,
        say: r.get("say")?,
    })
}

fn approval_row(r: &Row) -> rusqlite::Result<Approval> {
    let reason: String = r.get("reason")?;
    let kind: String = r.get("kind")?;
    let bot_id: String = r.get("bot_id")?;
    let detail: Option<String> = r.get("detail")?;
    Ok(Approval {
        id: r.get("id")?,
        chat_type: "bot",
        chat_id: bot_id.clone(),
        bot_id,
        message_id: r.get("message_id")?,
        // The same answer as on the card in the chat.
        always_allow: crate::approvals::RiskReason::parse(&reason).is_some_and(|reason| {
            crate::runner::rule_can_waive(&crate::approvals::Risk::Ask {
                reason,
                kind: kind.clone(),
                text: String::new(),
                detail: detail.clone(),
            })
        }),
        reason,
        kind,
        text: r.get("text")?,
        detail,
        status: r.get("status")?,
        origin: r.get("origin")?,
        expires_at: r.get("expires_at")?,
        created_at: r.get("created_at")?,
        decided_at: r.get("decided_at")?,
    })
}

fn vault_row(r: &Row) -> rusqlite::Result<VaultEntry> {
    Ok(VaultEntry {
        id: r.get("id")?,
        name: r.get("name")?,
        kind: r.get("kind")?,
        ciphertext: r.get("ciphertext")?,
        nonce: r.get("nonce")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

fn mcp_row(r: &Row) -> rusqlite::Result<McpServer> {
    let args: String = r.get("args")?;
    let headers: String = r.get("headers")?;
    Ok(McpServer {
        id: r.get("id")?,
        name: r.get("name")?,
        kind: r.get("kind")?,
        url: r.get("url")?,
        command: r.get("command")?,
        args: serde_json::from_str(&args).unwrap_or_default(),
        headers: serde_json::from_str(&headers).unwrap_or_else(|_| json!([])),
        created_at: r.get("created_at")?,
    })
}

/// The LIKE pattern (`ESCAPE '\\'`) that narrows the rows whose text contains the lowercased
/// `query`, `%` and `_` taken literally. SQLite's LIKE folds ASCII case only, so it narrows
/// exactly for ASCII queries; any other query matches every row, and the caller checks the
/// text with Unicode case folding (`str::to_lowercase`).
fn contains_pattern(query: &str) -> String {
    if query.is_ascii() {
        format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        )
    } else {
        "%".into()
    }
}

/// `Db::submission`: ?1 chat, ?2 bare id. Two ranges of the key's index ('/' follows '.').
fn submission_sql(chat: &crate::mission::ChatRef) -> &'static str {
    match chat {
        crate::mission::ChatRef::Direct(_) => {
            "SELECT id, client_id FROM messages WHERE bot_id=?1 AND client_id=?2 UNION ALL SELECT id, client_id FROM messages WHERE bot_id=?1 AND client_id>=?2||'.' AND client_id<?2||'/'"
        }
        crate::mission::ChatRef::Group(_) => {
            "SELECT id, client_id FROM group_messages WHERE group_id=?1 AND client_id=?2 UNION ALL SELECT id, client_id FROM group_messages WHERE group_id=?1 AND client_id>=?2||'.' AND client_id<?2||'/'"
        }
    }
}

/// What a group chat leaves outside its own rows: the hidden turns of its members with the user's
/// words, texts the gate held back, and what `sessions::clear` takes. A turn that still waits for
/// another Orbi stays: its answer looks it up.
fn clear_group_traces(tx: &rusqlite::Transaction, group_id: &str) -> DbResult<()> {
    tx.execute(
        "DELETE FROM held_says WHERE released_message_id IS NOT NULL
           AND bot_id IN (SELECT bot_id FROM group_members WHERE group_id = ?1)
           AND request_id IN (SELECT id FROM group_messages WHERE group_id = ?1)",
        [group_id],
    )?;
    tx.execute(
        "DELETE FROM messages WHERE role = 'group' AND status = 'done'
           AND json_extract(card, '$.groupId') = ?1
           AND id NOT IN (SELECT turn_id FROM delegations WHERE delivered_at IS NULL)",
        [group_id],
    )?;
    crate::sessions::clear(tx, &crate::sessions::group(group_id), None)
}

/// Adds a column to a table of an older version. `false`: it is there already, or the table is
/// not yet and is made with it. Every other failure (a full disk, a locked file) ends the start:
/// without the column, rows would silently stay away.
pub(crate) fn add_column(c: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    match c.execute(&format!("ALTER TABLE {table} ADD COLUMN {column}"), []) {
        Ok(_) => Ok(true),
        Err(error) => {
            let said = error.to_string();
            match said.contains("duplicate column name") || said.contains("no such table") {
                true => Ok(false),
                false => Err(error),
            }
        }
    }
}

impl Db {
    pub fn open(path: &std::path::Path) -> rusqlite::Result<Db> {
        let c = Connection::open(path)?;
        c.execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS bots (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              job TEXT,
              harness TEXT NOT NULL,
              model TEXT,
              effort TEXT,
              figure TEXT NOT NULL DEFAULT '',
              color TEXT,
              session_id TEXT,
              primary_bot INTEGER NOT NULL DEFAULT 0,
              unread INTEGER NOT NULL DEFAULT 0,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              role TEXT NOT NULL,
              text TEXT NOT NULL,
              card TEXT,
              error INTEGER NOT NULL DEFAULT 0,
              status TEXT,
              from_bot TEXT,
              reply_to INTEGER,
              reactions TEXT NOT NULL DEFAULT '[]',
              attachments TEXT NOT NULL DEFAULT '[]',
              created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS messages_bot ON messages(bot_id, id);
            CREATE INDEX IF NOT EXISTS messages_open_group ON messages(id) WHERE role = 'group' AND status != 'done';
            CREATE TABLE IF NOT EXISTS routines (
              id TEXT PRIMARY KEY,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              name TEXT NOT NULL,
              cron TEXT NOT NULL,
              instruction TEXT NOT NULL,
              enabled INTEGER NOT NULL DEFAULT 1,
              last_run_at INTEGER,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS approvals (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              message_id INTEGER,
              reason TEXT NOT NULL,
              kind TEXT NOT NULL,
              text TEXT NOT NULL,
              detail TEXT,
              status TEXT NOT NULL DEFAULT 'pending',
              created_at INTEGER NOT NULL,
              decided_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS groups (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS group_members (
              group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              PRIMARY KEY (group_id, bot_id)
            );
            CREATE TABLE IF NOT EXISTS group_messages (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
              sender TEXT,
              text TEXT NOT NULL,
              reply_to INTEGER,
              reactions TEXT NOT NULL DEFAULT '[]',
              attachments TEXT NOT NULL DEFAULT '[]',
              created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS group_messages_group ON group_messages(group_id, id);
            CREATE TABLE IF NOT EXISTS routine_runs (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              routine_id TEXT NOT NULL REFERENCES routines(id) ON DELETE CASCADE,
              message_id INTEGER,
              trigger TEXT NOT NULL,
              status TEXT NOT NULL,
              at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS worklog (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              text TEXT NOT NULL,
              at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS worklog_bot ON worklog(bot_id, id);
            CREATE TABLE IF NOT EXISTS task_notes (
              bot_id TEXT PRIMARY KEY REFERENCES bots(id) ON DELETE CASCADE,
              goal TEXT NOT NULL DEFAULT '',
              done TEXT NOT NULL DEFAULT '',
              next TEXT NOT NULL DEFAULT '',
              revision INTEGER NOT NULL DEFAULT 1,
              updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS approval_rules (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              reason TEXT NOT NULL,
              mode TEXT NOT NULL,
              bot_id TEXT REFERENCES bots(id) ON DELETE CASCADE,
              contains TEXT,
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS vault_entries (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL UNIQUE COLLATE NOCASE,
              kind TEXT NOT NULL,
              ciphertext BLOB NOT NULL,
              nonce BLOB NOT NULL,
              created_at INTEGER NOT NULL,
              updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS mcp_servers (
              id TEXT PRIMARY KEY,
              name TEXT NOT NULL UNIQUE COLLATE NOCASE,
              kind TEXT NOT NULL,
              url TEXT NOT NULL DEFAULT '',
              command TEXT NOT NULL DEFAULT '',
              args TEXT NOT NULL DEFAULT '[]',
              headers TEXT NOT NULL DEFAULT '[]',
              created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS attachments (
              id TEXT PRIMARY KEY,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              name TEXT NOT NULL,
              media_type TEXT NOT NULL,
              size INTEGER NOT NULL,
              created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS attachments_bot ON attachments(bot_id, created_at);
            CREATE TABLE IF NOT EXISTS usage_runs (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
              harness TEXT NOT NULL,
              model TEXT NOT NULL,
              started_at INTEGER NOT NULL,
              duration_ms INTEGER NOT NULL,
              input_tokens INTEGER,
              output_tokens INTEGER,
              cost_usd REAL
            );
            CREATE INDEX IF NOT EXISTS usage_runs_started ON usage_runs(started_at, id);
            -- No foreign keys to bots: a delegation must outlive a deleted Orbi until the
            -- other side has been told (ADR 14).
            CREATE TABLE IF NOT EXISTS delegations (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              from_bot TEXT NOT NULL,
              to_bot TEXT NOT NULL,
              origin TEXT,
              parent_id INTEGER,
              root_id INTEGER NOT NULL DEFAULT 0,
              depth INTEGER NOT NULL DEFAULT 1,
              brief TEXT NOT NULL,
              status TEXT NOT NULL DEFAULT 'queued',
              reply TEXT,
              delivered_at INTEGER,
              idempotency_key TEXT NOT NULL UNIQUE,
              turn_id INTEGER NOT NULL DEFAULT 0,
              message_id INTEGER,
              reply_message_id INTEGER,
              created_at INTEGER NOT NULL,
              deadline INTEGER,
              attempts INTEGER NOT NULL DEFAULT 0,
              finished_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS delegations_status ON delegations(status, delivered_at);
            CREATE INDEX IF NOT EXISTS delegations_message ON delegations(message_id);
            CREATE INDEX IF NOT EXISTS delegations_root ON delegations(root_id);
            -- The handoff_links migration matches rows by (asker, answerer, time) and by reply row; without these it scans per row.
            CREATE INDEX IF NOT EXISTS delegations_pair ON delegations(from_bot, to_bot, created_at);
            CREATE INDEX IF NOT EXISTS delegations_reply ON delegations(reply_message_id);
            -- The task note of one delegation, apart from the Orbi's own note.
            CREATE TABLE IF NOT EXISTS delegation_notes (
              delegation_id INTEGER PRIMARY KEY,
              goal TEXT NOT NULL DEFAULT '',
              done TEXT NOT NULL DEFAULT '',
              next TEXT NOT NULL DEFAULT '',
              revision INTEGER NOT NULL DEFAULT 1,
              updated_at INTEGER NOT NULL
            );
            -- Memory upkeep (ADR 41): the file before a change while it is written, and what was removed.
            CREATE TABLE IF NOT EXISTS memory_changes (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              owner TEXT NOT NULL,
              old TEXT NOT NULL,
              new TEXT NOT NULL,
              pending INTEGER NOT NULL DEFAULT 1,
              at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS memory_trash (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              change_id INTEGER NOT NULL,
              owner TEXT NOT NULL,
              text TEXT NOT NULL,
              section TEXT NOT NULL,
              reason TEXT NOT NULL,
              replacement TEXT NOT NULL,
              removed_at INTEGER NOT NULL
            );",
        )?;
        // Columns added after the first release. Adding an existing column fails harmlessly.
        for (table, column) in [
            ("bots", "version INTEGER NOT NULL DEFAULT 1"),
            ("bots", "fast INTEGER NOT NULL DEFAULT 0"),
            ("bots", "figure TEXT NOT NULL DEFAULT ''"),
            ("bots", "color TEXT"),
            ("messages", "reply_to INTEGER"),
            ("messages", "client_id TEXT"),
            ("group_messages", "client_id TEXT"),
            ("messages", "reactions TEXT NOT NULL DEFAULT '[]'"),
            ("messages", "attachments TEXT NOT NULL DEFAULT '[]'"),
            ("messages", "card_answer INTEGER NOT NULL DEFAULT 0"),
            // A "Stand?" question of the user: never a turn of its own (phase 3).
            ("messages", "status_ask INTEGER NOT NULL DEFAULT 0"),
            // The delegation a `sent`, `peer` or `reply` row belongs to, and the sentence for the user (ADR 23).
            ("messages", "delegation_id INTEGER"),
            ("delegations", "say TEXT"),
            ("group_messages", "kind TEXT"),
            ("group_messages", "reactions TEXT NOT NULL DEFAULT '[]'"),
            ("group_messages", "attachments TEXT NOT NULL DEFAULT '[]'"),
            ("attachments", "files INTEGER"),
            ("attachments", "mac_path TEXT"),
            ("attachments", "only_mac INTEGER"),
            ("routines", "once_at INTEGER"),
            ("routines", "catch_up INTEGER NOT NULL DEFAULT 1"),
            ("routines", "webhook_key TEXT"),
            ("approvals", "origin TEXT NOT NULL DEFAULT 'background'"),
            ("approvals", "expires_at INTEGER"),
            // What the card asks about (`approval_batch::action_digest`); NULL: never taken up again.
            ("approvals", "fingerprint TEXT"),
            // The chat it belongs to (`sessions::clear`); NULL: from before or without a turn.
            ("approvals", "chat TEXT"),
            ("worklog", "chat TEXT"),
            // A note a summary left (`chat_search.rs`), and the message it is about.
            ("worklog", "note INTEGER NOT NULL DEFAULT 0"),
            ("worklog", "message INTEGER"),
            // "Vergiss das": the user still sees it, no Orbi finds it any more.
            ("messages", "forgotten INTEGER NOT NULL DEFAULT 0"),
            ("group_messages", "forgotten INTEGER NOT NULL DEFAULT 0"),
            ("groups", "read_up_to INTEGER NOT NULL DEFAULT 0"),
            ("bots", "peer_session_id TEXT"),
            // ADR 33: Orbis that exist already become "auto".
            ("bots", "approval_mode TEXT NOT NULL DEFAULT 'auto'"),
            ("bots", "approval_mode_own INTEGER NOT NULL DEFAULT 0"),
            ("usage_runs", "status TEXT"),
            ("groups", "harness TEXT"),
            ("groups", "model TEXT"),
            ("groups", "effort TEXT"),
            ("group_members", "session_id TEXT"),
            ("groups", "instruction TEXT"),
            ("group_messages", "routine TEXT"),
            ("group_messages", "card TEXT"),
            // The mission step a delegation belongs to. No foreign keys, like the rest of delegations.
            ("delegations", "mission_id INTEGER"),
            ("delegations", "step_id INTEGER"),
            (
                "routines",
                "group_id TEXT REFERENCES groups(id) ON DELETE SET NULL",
            ),
            // ADR 40: work a check-in handed on may no more than the check-in (`Db::in_nudge`).
            ("delegations", "nudge INTEGER NOT NULL DEFAULT 0"),
            ("routines", "nudge INTEGER NOT NULL DEFAULT 0"),
            // Made or changed by a run from outside (`Db::outside_turn`).
            ("routines", "outside INTEGER NOT NULL DEFAULT 0"),
        ] {
            // What rows from before get, once, together with the column.
            let old_rows = match column.split(' ').next() {
                // Groups that exist already start with everything read.
                Some("read_up_to") => {
                    "UPDATE groups SET read_up_to = COALESCE((SELECT MAX(id) FROM group_messages WHERE group_id = groups.id), 0)"
                }
                // Orbis that exist already count as chosen by hand only where they differ from the default.
                Some("approval_mode_own") => {
                    "UPDATE bots SET approval_mode_own = approval_mode != COALESCE(
                       (SELECT json_extract(value, '$.approvalMode') FROM meta WHERE key = 'settings'), 'auto')"
                }
                // Approvals from before origins existed expire like they did on restart.
                Some("expires_at") => {
                    "UPDATE approvals SET expires_at = created_at WHERE status = 'pending'"
                }
                _ => "",
            };
            let step = c.unchecked_transaction()?;
            if add_column(&step, table, column)? && !old_rows.is_empty() {
                step.execute(old_rows, [])?;
            }
            step.commit()?;
        }
        c.execute(
            "CREATE INDEX IF NOT EXISTS messages_delegation ON messages(delegation_id) WHERE delegation_id IS NOT NULL",
            [],
        )?;
        // An Orbi's rows with files, found without walking all its messages. After the loop: old
        // databases get `attachments` there.
        c.execute(
            "CREATE INDEX IF NOT EXISTS messages_bot_files ON messages(bot_id, id) WHERE role = 'bot' AND attachments != '[]'",
            [],
        )?;
        // One open relay card per Orbi and kind, even for two calls at the same moment (D20). Older
        // doubles are closed first so the index can be made.
        c.execute(
            "UPDATE approvals SET status = 'denied', decided_at = created_at WHERE status = 'pending' AND kind LIKE 'relay:%' AND id NOT IN (SELECT MAX(id) FROM approvals WHERE status = 'pending' AND kind LIKE 'relay:%' GROUP BY bot_id, kind)",
            [],
        )?;
        c.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS approvals_one_open_relay ON approvals(bot_id, kind) WHERE status = 'pending' AND kind LIKE 'relay:%'",
            [],
        )?;
        // Every 15 seconds the tidying asks for open cards: not through every decided one.
        c.execute_batch(
            "CREATE INDEX IF NOT EXISTS approvals_open ON approvals(expires_at) WHERE status = 'pending';
             CREATE INDEX IF NOT EXISTS approvals_bot ON approvals(bot_id, id);",
        )?;
        // Missions, their steps and events. After the loop: an index reads delegations.mission_id.
        c.execute_batch(crate::mission::store::SCHEMA)?;
        // How routines report, and what else they do besides starting a turn (ADR 39).
        // Before the runs a crash left open are ended: a chain goes on.
        crate::routine::store::migrate(&c)?;
        // After the loop: old databases get the session columns there.
        crate::sessions::create(&c)?;
        c.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS messages_client ON messages(bot_id,client_id) WHERE client_id IS NOT NULL;
            CREATE UNIQUE INDEX IF NOT EXISTS group_messages_client ON group_messages(group_id,client_id) WHERE client_id IS NOT NULL;
            UPDATE routine_runs SET status='stopped' WHERE status='queued' AND message_id IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM messages WHERE id=routine_runs.message_id)
            AND NOT EXISTS (SELECT 1 FROM group_messages WHERE id=routine_runs.message_id)
            AND (chain IS NULL OR NOT EXISTS (SELECT 1 FROM delegations WHERE delivered_at IS NULL AND idempotency_key LIKE 'chain:' || routine_runs.id || ':%'));
            UPDATE routine_runs SET status='error' WHERE status='queued' AND EXISTS
            (SELECT 1 FROM messages WHERE id=routine_runs.message_id AND role IN ('routine', 'event') AND status='done')
            AND (chain IS NULL OR NOT EXISTS (SELECT 1 FROM delegations WHERE delivered_at IS NULL AND idempotency_key LIKE 'chain:' || routine_runs.id || ':%'));")?;
        crate::mission::store::migrate(&c)?;
        // Request marks, held says, corrections and check images (ADR 23).
        crate::chat::store::migrate(&c)?;
        // The steps of a turn and the summary on its last bubble (D5).
        crate::chat::steps::migrate(&c)?;
        // The voice of a group request (who sums up), the routing line and group handoff rows (D15).
        crate::chat::voice::migrate(&c)?;
        // Mail triggers and their events (step 7).
        crate::mail::store::migrate(&c)?;
        // Cart, orders, parcels and watches of the shopping track (ADR 29).
        crate::shop::store::migrate(&c)?;
        // Purchase grants of routines (ADR 30) and the watch trigger kind (ADR 29 D9).
        crate::shop::grant::migrate(&c)?;
        // Items of batch approval cards (ADR 34).
        crate::approval_batch::migrate(&c)?;
        // Steps on the Mac (ADR 36); what a crash left begun becomes unclear.
        crate::operate::ledger::migrate(&c)?;
        // The occasions the server already reminded of (ADR 40).
        crate::nudge::migrate(&c)?;
        // Where a turn comes from: after every table it marks.
        crate::outside::migrate(&c)?;
        let db = Db(Mutex::new(c));
        db.migrate_looks();
        db.migrate_unknown_figures();
        db.migrate_removed_harness("pi");
        db.migrate_risky_allow_rules();
        // One build (2026-12-02) kept a model per member: the first member's becomes the group's, and
        // the sessions go, because they may belong to another program. Other databases have no such
        // column, then this fails harmlessly.
        let moved = db.c().execute_batch(
            "BEGIN;
             UPDATE group_members SET session_id = NULL
               WHERE harness IS NOT NULL AND group_id IN (SELECT id FROM groups WHERE harness IS NULL);
             UPDATE groups SET (harness, model, effort) =
               (SELECT m.harness, m.model, m.effort FROM group_members m JOIN bots b ON b.id = m.bot_id
                WHERE m.group_id = groups.id ORDER BY b.primary_bot DESC, b.created_at LIMIT 1)
             WHERE harness IS NULL;
             COMMIT;",
        );
        if moved.is_err() {
            let _ = db.c().execute_batch("ROLLBACK");
        }
        // A group without a model of its own starts with that of its first member.
        db.c().execute(
            "UPDATE groups SET (harness, model, effort) =
               (SELECT b.harness, b.model, b.effort FROM group_members m JOIN bots b ON b.id = m.bot_id
                WHERE m.group_id = groups.id ORDER BY b.primary_bot DESC, b.created_at LIMIT 1)
             WHERE harness IS NULL",
            [],
        )?;
        db.migrate_models_5_6();
        db.migrate_plugin_orbis();
        db.migrate_message_ids()?;
        db.migrate_handoff_links()?;
        db.migrate_handoff_files()?;
        Ok(db)
    }

    /// A saved figure this version does not know (it was renamed) becomes the round one, so an Orbi keeps a fixed face.
    fn migrate_unknown_figures(&self) {
        let known = crate::settings::FIGURES.map(|figure| format!("'{figure}'"));
        self.c()
            .execute(
                &format!(
                    "UPDATE bots SET figure = 'rundi' WHERE figure != '' AND figure NOT IN ({})",
                    known.join(",")
                ),
                [],
            )
            .unwrap();
    }

    fn migrate_looks(&self) {
        for bot in self.bots().into_iter().filter(|bot| bot.figure.is_empty()) {
            let figure = default_figure(&bot.id, bot.primary);
            let color = bot.primary.then_some("#e74897");
            self.c()
                .execute(
                    "UPDATE bots SET figure = ?1, color = COALESCE(color, ?2) WHERE id = ?3",
                    params![figure, color, bot.id],
                )
                .unwrap();
        }
        // Once: main Orbis still on the former untouched default look get the old app's Strobi.
        if self.meta("primary_strobi").is_none() {
            self.c()
                .execute(
                    "UPDATE bots SET figure = 'strobi' WHERE primary_bot = 1 AND figure = 'citrus' AND color = '#e74897'",
                    [],
                )
                .unwrap();
            self.set_meta("primary_strobi", "1")
                .report("record a migration");
        }
    }

    /// Once per removed program: its Orbis move to Claude Code. Model, effort, fast mode and
    /// the program's own session do not carry over. Past usage rows stay as history.
    fn migrate_removed_harness(&self, name: &str) {
        let key = format!("harness_removed_{name}");
        if self.meta(&key).is_some() {
            return;
        }
        self.c()
            .execute(
                "UPDATE bots SET harness = 'claude', model = NULL, effort = NULL, fast = 0, session_id = NULL, peer_session_id = NULL WHERE harness = ?1",
                [name],
            )
            .unwrap();
        self.set_meta(&key, "1").report("record a migration");
    }

    /// Once: "always allow" rules for money, permanent deletion, sending, publishing and account
    /// settings no longer exist. They are deleted here and ignored at runtime in any case.
    fn migrate_risky_allow_rules(&self) {
        if self.meta("risky_allow_rules_removed").is_some() {
            return;
        }
        for reason in crate::approvals::RiskReason::never_always_allowed() {
            self.c()
                .execute(
                    "DELETE FROM approval_rules WHERE mode = 'allow' AND reason = ?1",
                    [reason],
                )
                .unwrap();
        }
        self.set_meta("risky_allow_rules_removed", "1")
            .report("record a migration");
    }

    /// Once: Claude Code Orbis (and groups) on Opus 5.5 or Sonnet 5.5 move to the same family's 5.6.
    /// Every other model stays. The session id stays too: a model change between turns goes on
    /// with the same session everywhere else in the code (`runner.rs`), so this does the same.
    fn migrate_models_5_6(&self) {
        if self.meta("models_5_6").is_some() {
            return;
        }
        for table in ["bots", "groups"] {
            self.c()
                .execute(
                    &format!(
                        "UPDATE {table} SET model = CASE model
                           WHEN 'claude-opus-5-5[1m]' THEN 'claude-opus-5-6[1m]'
                           WHEN 'claude-opus-5-5' THEN 'claude-opus-5-6'
                           WHEN 'claude-sonnet-5-5' THEN 'claude-sonnet-5-6'
                         END
                         WHERE COALESCE(harness, 'claude') = 'claude'
                           AND model IN ('claude-opus-5-5[1m]', 'claude-opus-5-5', 'claude-sonnet-5-5')"
                    ),
                    [],
                )
                .unwrap();
        }
        self.set_meta("models_5_6", "1")
            .report("record a migration");
    }

    /// Plugins are shared by every Orbi now. The old per-plugin Orbi list only restricted
    /// access, so dropping it loses no user data. Deleting a missing row is a no-op.
    fn migrate_plugin_orbis(&self) {
        self.c()
            .execute("DELETE FROM meta WHERE key = 'plugin_orbis'", [])
            .unwrap();
    }

    /// Once: links the `sent`, `peer` and `reply` rows that exist already to their delegation. It
    /// only fills empty `delegation_id` values and deletes nothing; a row it cannot match stays unlinked.
    /// `peer` and `sent` rows are matched by the brief and the time (the delegation's `message_id`
    /// can point at a later continuation), `reply` rows by `reply_message_id`.
    fn migrate_handoff_links(&self) -> rusqlite::Result<()> {
        if self.meta("handoff_links").is_some() {
            return Ok(());
        }
        let guard = self.c();
        let c = guard.unchecked_transaction()?;
        for (role, asker_side) in [("sent", true), ("peer", false)] {
            let (bot, other) = if asker_side {
                ("from_bot", "to_bot")
            } else {
                ("to_bot", "from_bot")
            };
            c.execute(
                &format!(
                    "UPDATE messages SET delegation_id = (
                       SELECT d.id FROM delegations d
                       WHERE d.{bot} = messages.bot_id AND d.{other} = messages.from_bot
                         AND d.brief = messages.text AND ABS(d.created_at - messages.created_at) < 5000
                       ORDER BY ABS(d.created_at - messages.created_at), d.id LIMIT 1)
                     WHERE role = '{role}' AND delegation_id IS NULL"
                ),
                [],
            )?;
        }
        c.execute(
            "UPDATE messages SET delegation_id = (SELECT d.id FROM delegations d WHERE d.reply_message_id = messages.id)
             WHERE role = 'reply' AND delegation_id IS NULL",
            [],
        )?;
        c.commit()?;
        drop(guard);
        self.set_meta("handoff_links", "1")
            .report("record a migration");
        Ok(())
    }

    /// Once: links the files an asked Orbi showed before such rows named their delegation. Only a row
    /// that belongs to no request and lies in the time of exactly one delegation; what is unclear
    /// stays unlinked, so no file turns up at the wrong handoff.
    fn migrate_handoff_files(&self) -> rusqlite::Result<()> {
        if self.meta("handoff_files").is_some() {
            return Ok(());
        }
        const JOBS: &str = "FROM delegations d WHERE d.to_bot = messages.bot_id
              AND COALESCE((SELECT MIN(p.id) FROM messages p WHERE p.delegation_id = d.id AND p.role = 'peer'), d.message_id) < messages.id
              AND (d.finished_at IS NULL OR messages.created_at <= d.finished_at)";
        self.c().execute(
            &format!(
                "UPDATE messages SET delegation_id = (SELECT d.id {JOBS})
                 WHERE role = 'bot' AND attachments != '[]' AND text = '' AND card IS NULL
                   AND request_id IS NULL AND msg_kind IS NULL AND delegation_id IS NULL
                   AND (SELECT COUNT(*) {JOBS}) = 1"
            ),
            [],
        )?;
        self.set_meta("handoff_files", "1")
            .report("record a migration");
        Ok(())
    }

    fn migrate_message_ids(&self) -> rusqlite::Result<()> {
        let guard = self.c();
        // One transaction: a crash mid-way must not leave half-renumbered replies.
        let c = guard.unchecked_transaction()?;
        // On any collision, move every group message above all ids, keeping their order.
        let collides: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM group_messages JOIN messages ON messages.id = group_messages.id)",
            [],
            |row| row.get(0),
        )?;
        let duplicates: Vec<i64> = if !collides {
            Vec::new()
        } else {
            let mut statement = c.prepare("SELECT id FROM group_messages ORDER BY id")?;
            statement
                .query_map([], |row| row.get(0))?
                .filter_map(Result::ok)
                .collect()
        };
        let max_id: i64 = c.query_row(
            "SELECT MAX(COALESCE((SELECT MAX(id) FROM messages), 0), COALESCE((SELECT MAX(id) FROM group_messages), 0))",
            [],
            |row| row.get(0),
        )?;
        let mut changed = std::collections::HashMap::new();
        for (offset, old) in duplicates.into_iter().enumerate() {
            let new = max_id + offset as i64 + 1;
            c.execute(
                "UPDATE group_messages SET id = ?1 WHERE id = ?2",
                params![new, old],
            )?;
            c.execute(
                "UPDATE group_messages SET reply_to = ?1 WHERE reply_to = ?2",
                params![new, old],
            )?;
            changed.insert(old, new);
        }
        if !changed.is_empty() {
            let cards: Vec<(i64, String)> = {
                let mut statement =
                    c.prepare("SELECT id, card FROM messages WHERE card IS NOT NULL")?;
                statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .filter_map(Result::ok)
                    .collect()
            };
            for (id, text) in cards {
                let Ok(mut card) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let Some(old) = card["groupMessageId"].as_i64() else {
                    continue;
                };
                let Some(new) = changed.get(&old) else {
                    continue;
                };
                card["groupMessageId"] = json!(new);
                c.execute(
                    "UPDATE messages SET card = ?1 WHERE id = ?2",
                    params![card.to_string(), id],
                )?;
            }
        }
        // Never move the counter back: after a clear and a restart, max(id) is smaller than ids
        // that routine runs, approvals and cards may still reference.
        let stored: i64 = c
            .query_row(
                "SELECT value FROM meta WHERE key = 'message_id'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let next = stored.max(max_id + changed.len() as i64 + 1);
        c.execute(
            "INSERT INTO meta (key, value) VALUES ('message_id', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
            [next.to_string()],
        )?;
        c.commit()
    }

    pub(crate) fn next_message_id(c: &Connection) -> rusqlite::Result<i64> {
        let current: Option<String> = c
            .query_row(
                "SELECT value FROM meta WHERE key = 'message_id'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let id = current.and_then(|id| id.parse::<i64>().ok()).unwrap_or(1);
        c.execute(
            "INSERT INTO meta (key, value) VALUES ('message_id', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
            [(id + 1).to_string()],
        )?;
        Ok(id)
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The connection for the `mission` module. Never call another `Db` method while holding it:
    /// the lock is not reentrant.
    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.c()
    }

    /// Tests: makes every insert into `table` fail, like a full disk would.
    #[cfg(test)]
    pub fn break_inserts(&self, table: &str) {
        self.c()
            .execute_batch(&format!(
                "CREATE TRIGGER broken_{table} BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
            ))
            .unwrap();
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.c()
            .query_row("SELECT value FROM meta WHERE key = ?", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    /// Every key that starts with `prefix` and still holds a value.
    pub fn meta_with_prefix(&self, prefix: &str) -> Vec<(String, String)> {
        let conn = self.c();
        let read = || -> rusqlite::Result<Vec<(String, String)>> {
            conn.prepare(
                "SELECT key, value FROM meta WHERE substr(key, 1, length(?1)) = ?1 AND value != ''",
            )?
            .query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
        };
        read().unwrap_or_default()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> DbResult<()> {
        self.c()
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                params![key, value],
            )
            ?;
        Ok(())
    }

    /// Every key that begins with `prefix`, with its value.
    pub fn meta_from(&self, prefix: &str) -> DbResult<Vec<(String, String)>> {
        let c = self.c();
        let mut s =
            c.prepare("SELECT key, value FROM meta WHERE substr(key, 1, length(?1)) = ?1")?;
        let rows = s.query_map([prefix], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Removes `key`; with `only_if`, only while it still holds that value (a newer writer's
    /// value stays).
    pub fn delete_meta(&self, key: &str, only_if: Option<&str>) -> DbResult<()> {
        match only_if {
            Some(value) => self.c().execute(
                "DELETE FROM meta WHERE key = ?1 AND value = ?2",
                params![key, value],
            )?,
            None => self.c().execute("DELETE FROM meta WHERE key = ?", [key])?,
        };
        Ok(())
    }

    // Memory upkeep (ADR 41)

    /// The newest message the user wrote in any chat.
    pub fn last_user_message_at(&self) -> Option<i64> {
        self.c()
            .query_row(
                "SELECT MAX(at) FROM (
                   SELECT MAX(created_at) AS at FROM messages WHERE role = 'user'
                   UNION ALL SELECT MAX(created_at) FROM group_messages WHERE sender IS NULL)",
                [],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    /// Keeps the old file and what goes, before it is written: the id of the pending change.
    pub fn keep_memory_change(
        &self,
        owner: &str,
        old: &str,
        new: &str,
        removed: &[crate::memory_care::Removed],
        at: i64,
    ) -> Option<i64> {
        let mut conn = self.c();
        let mut keep = || -> rusqlite::Result<i64> {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO memory_changes (owner, old, new, at) VALUES (?1, ?2, ?3, ?4)",
                params![owner, old, new, at],
            )?;
            let change = tx.last_insert_rowid();
            for r in removed {
                tx.execute(
                    "INSERT INTO memory_trash
                       (change_id, owner, text, section, reason, replacement, removed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        change,
                        owner,
                        r.text,
                        r.section,
                        r.reason,
                        r.replacement,
                        at
                    ],
                )?;
            }
            tx.commit()?;
            Ok(change)
        };
        keep()
            .map_err(DbError::from)
            .report("keep the memory before the upkeep")
    }

    /// The file is written: the old and the new version go at once, only the removed entries
    /// stay.
    pub fn finish_memory_change(&self, id: i64) {
        self.c()
            .execute("DELETE FROM memory_changes WHERE id = ?", [id])
            .map_err(DbError::from)
            .report("finish a memory change");
    }

    /// The file is neither the old nor the new one: the version stays for 30 days.
    pub fn park_memory_change(&self, id: i64) {
        self.c()
            .execute("UPDATE memory_changes SET pending = 2 WHERE id = ?", [id])
            .map_err(DbError::from)
            .report("park a memory change");
    }

    /// The file was not written: nothing was removed.
    pub fn drop_memory_change(&self, id: i64) {
        let conn = self.c();
        conn.execute("DELETE FROM memory_trash WHERE change_id = ?", [id])
            .map_err(DbError::from)
            .report("drop the entries of a memory change");
        conn.execute("DELETE FROM memory_changes WHERE id = ?", [id])
            .map_err(DbError::from)
            .report("drop a memory change");
    }

    /// `(id, owner, old, new)` of the changes a restart cut off.
    pub fn unfinished_memory_changes(&self) -> Vec<(i64, String, String, String)> {
        let conn = self.c();
        let read = || -> rusqlite::Result<Vec<_>> {
            conn.prepare("SELECT id, owner, old, new FROM memory_changes WHERE pending = 1")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
        };
        read().unwrap_or_default()
    }

    /// The removed entries of written changes, newest first.
    pub fn memory_trash(&self) -> Vec<MemoryTrash> {
        let conn = self.c();
        let read = || -> rusqlite::Result<Vec<_>> {
            conn.prepare(
                "SELECT t.id, t.owner, t.text, t.section, t.reason, t.replacement, t.removed_at
                 FROM memory_trash t LEFT JOIN memory_changes c ON c.id = t.change_id
                 WHERE IFNULL(c.pending, 0) != 1 ORDER BY t.removed_at DESC, t.id",
            )?
            .query_map([], |r| {
                Ok(MemoryTrash {
                    id: r.get(0)?,
                    owner: r.get(1)?,
                    text: r.get(2)?,
                    section: r.get(3)?,
                    reason: r.get(4)?,
                    replacement: r.get(5)?,
                    removed_at: r.get(6)?,
                })
            })?
            .collect()
        };
        read().unwrap_or_default()
    }

    pub fn drop_memory_entry(&self, id: i64) {
        self.c()
            .execute("DELETE FROM memory_trash WHERE id = ?", [id])
            .map_err(DbError::from)
            .report("remove a restored memory entry");
    }

    #[cfg(test)]
    pub fn memory_changes_count(&self) -> i64 {
        self.c()
            .query_row("SELECT COUNT(*) FROM memory_changes", [], |r| r.get(0))
            .unwrap_or(-1)
    }

    /// Forgets entries and old files from before `before`.
    pub fn purge_memory_trash(&self, before: i64) {
        let conn = self.c();
        conn.execute("DELETE FROM memory_trash WHERE removed_at < ?", [before])
            .map_err(DbError::from)
            .report("empty the memory trash");
        conn.execute(
            "DELETE FROM memory_changes WHERE at < ? AND pending != 1",
            [before],
        )
        .map_err(DbError::from)
        .report("remove old memory versions");
    }

    /// A turn interrupted by a restart runs again at most once: true only for the first claim.
    /// The mark is written before the turn is queued, so a crash in the resumed run ends it.
    pub fn claim_resume(&self, message_id: i64) -> DbResult<bool> {
        Ok(self.c().execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?, '1')",
            [format!("resume:{message_id}")],
        )? == 1)
    }

    /// A turn that runs again after it was cut off (pause, message, limit, retry): like one resumed
    /// after a restart it may have done something already. Apart from `claim_resume`, so it can
    /// still be resumed once after a restart.
    pub fn mark_cut(&self, message_id: i64) -> DbResult<()> {
        self.set_meta(&format!("cut:{message_id}"), "1")
    }

    /// Whether this turn was put back after it was cut off (`mark_cut`).
    pub fn was_cut(&self, message_id: i64) -> bool {
        self.meta(&format!("cut:{message_id}")).is_some()
    }

    /// Whether this turn runs again: after a restart (`claim_resume`) or a cut (`mark_cut`).
    pub fn resumed(&self, message_id: i64) -> bool {
        self.meta(&format!("resume:{message_id}")).is_some() || self.was_cut(message_id)
    }

    // Vault metadata and encrypted payloads. Plain values never belong in these records.

    pub fn vault_entries(&self) -> Vec<VaultEntry> {
        let c = self.c();
        let mut statement = c
            .prepare("SELECT * FROM vault_entries ORDER BY name COLLATE NOCASE")
            .unwrap();
        statement
            .query_map([], vault_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn vault_entry(&self, id: &str) -> Option<VaultEntry> {
        self.c()
            .query_row("SELECT * FROM vault_entries WHERE id = ?", [id], vault_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn vault_entry_by_name(&self, name: &str) -> Option<VaultEntry> {
        self.c()
            .query_row(
                "SELECT * FROM vault_entries WHERE name = ? COLLATE NOCASE",
                [name],
                vault_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn put_vault_entry(&self, entry: &VaultEntry) -> DbResult<()> {
        self.c()
            .execute(
                "INSERT INTO vault_entries (id, name, kind, ciphertext, nonce, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET name = ?2, kind = ?3, ciphertext = ?4, nonce = ?5, updated_at = ?7",
                params![
                    entry.id,
                    entry.name,
                    entry.kind,
                    entry.ciphertext,
                    entry.nonce,
                    entry.created_at,
                    entry.updated_at
                ],
            )
            ?;
        Ok(())
    }

    pub fn delete_vault_entry(&self, id: &str) -> DbResult<bool> {
        self.c()
            .execute("DELETE FROM vault_entries WHERE id = ?", [id])
            .map(|rows| rows == 1)
            .map_err(DbError::from)
    }

    // Custom MCP configuration contains secret references, never secret header values.

    pub fn mcp_servers(&self) -> Vec<McpServer> {
        let c = self.c();
        let mut statement = c
            .prepare("SELECT * FROM mcp_servers ORDER BY name COLLATE NOCASE")
            .unwrap();
        statement
            .query_map([], mcp_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn mcp_server(&self, id_or_name: &str) -> Option<McpServer> {
        self.c()
            .query_row(
                "SELECT * FROM mcp_servers WHERE id = ?1 OR name = ?1 COLLATE NOCASE",
                [id_or_name],
                mcp_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn put_mcp_server(&self, server: &McpServer) -> DbResult<()> {
        self.c()
            .execute(
                "INSERT INTO mcp_servers (id, name, kind, url, command, args, headers, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET name = ?2, kind = ?3, url = ?4, command = ?5, args = ?6, headers = ?7",
                params![
                    server.id,
                    server.name,
                    server.kind,
                    server.url,
                    server.command,
                    serde_json::to_string(&server.args)?,
                    serde_json::to_string(&server.headers)?,
                    server.created_at
                ],
            )
            ?;
        Ok(())
    }

    pub fn delete_mcp_server(&self, id: &str) -> DbResult<bool> {
        self.c()
            .execute("DELETE FROM mcp_servers WHERE id = ?", [id])
            .map(|rows| rows == 1)
            .map_err(DbError::from)
    }

    // Orbis

    pub fn bots(&self) -> Vec<Bot> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM bots ORDER BY primary_bot DESC, created_at")
            .unwrap();
        s.query_map([], bot_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn bot(&self, id: &str) -> Option<Bot> {
        self.c()
            .query_row("SELECT * FROM bots WHERE id = ?", [id], bot_row)
            .optional()
            .ok()
            .flatten()
    }

    #[cfg(test)]
    pub fn create_bot(
        &self,
        name: &str,
        job: Option<&str>,
        harness: &str,
        model: Option<&str>,
        effort: Option<&str>,
        primary: bool,
    ) -> Bot {
        self.create_bot_with_look(name, job, harness, model, effort, primary, None, None)
            .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_bot_with_look(
        &self,
        name: &str,
        job: Option<&str>,
        harness: &str,
        model: Option<&str>,
        effort: Option<&str>,
        primary: bool,
        figure: Option<&str>,
        color: Option<Option<&str>>,
    ) -> DbResult<Bot> {
        let id = crate::short_id();
        let free = (!primary && (figure.is_none() || color.is_none()))
            .then(|| free_look(&self.bots(), &id, figure, color.flatten()));
        let figure = figure.unwrap_or_else(|| {
            free.as_ref()
                .map_or(default_figure(&id, primary), |look| look.0.as_str())
        });
        let color = color.unwrap_or_else(|| {
            free.as_ref()
                .map_or(Some("#e74897"), |look| Some(look.1.as_str()))
        });
        self.c()
            .execute(
                "INSERT INTO bots (id, name, job, harness, model, effort, figure, color, primary_bot, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![id, name, job, harness, model, effort, figure, color, primary, now()],
            )
            ?;
        found(self.bot(&id))
    }

    /// The mode of an Orbi just created. No profile change: its version stays 1.
    pub fn set_new_approval_mode(&self, id: &str, mode: ApprovalMode) -> DbResult<()> {
        self.c().execute(
            "UPDATE bots SET approval_mode = ?1 WHERE id = ?2",
            params![mode.as_str(), id],
        )?;
        Ok(())
    }

    /// Every Orbi whose mode the user did not choose by hand takes the new default. Returns the changed ones.
    pub fn follow_default_approval_mode(&self, mode: ApprovalMode) -> DbResult<Vec<String>> {
        let c = self.c();
        let mut rows = c.prepare(
            "UPDATE bots SET approval_mode = ?1, version = version + 1
             WHERE approval_mode_own = 0 AND approval_mode != ?1 RETURNING id",
        )?;
        let ids = rows
            .query_map(params![mode.as_str()], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(ids)
    }

    pub fn set_approval_mode_own(&self, id: &str, own: bool) -> DbResult<()> {
        self.c().execute(
            "UPDATE bots SET approval_mode_own = ?1 WHERE id = ?2",
            params![own, id],
        )?;
        Ok(())
    }

    pub fn update_bot(&self, id: &str, p: BotPatch) -> DbResult<()> {
        self.update_bot_if(id, p, None).map(|_| ())
    }

    /// Applies the patch if the Orbi still has `expected` version (any version with None).
    /// Profile changes bump the version. False if the version was stale.
    pub fn update_bot_if(&self, id: &str, p: BotPatch, expected: Option<i64>) -> DbResult<bool> {
        let c = self.c();
        if let Some(v) = expected {
            let current: Option<i64> = c
                .query_row("SELECT version FROM bots WHERE id = ?", [id], |r| r.get(0))
                .optional()?;
            if current != Some(v) {
                return Ok(false);
            }
        }
        let set = |col: &str, v: &dyn rusqlite::ToSql| -> DbResult<()> {
            c.execute(
                &format!("UPDATE bots SET {col} = ? WHERE id = ?"),
                params![v, id],
            )?;
            Ok(())
        };
        let profile = p.name.is_some()
            || p.job.is_some()
            || p.harness.is_some()
            || p.model.is_some()
            || p.effort.is_some()
            || p.figure.is_some()
            || p.color.is_some()
            || p.fast.is_some()
            || p.approval_mode.is_some();
        if let Some(v) = p.name {
            set("name", &v)?;
        }
        if let Some(v) = p.job {
            set("job", &v)?;
        }
        if let Some(v) = p.harness {
            set("harness", &v)?;
        }
        if let Some(v) = p.model {
            set("model", &v)?;
        }
        if let Some(v) = p.effort {
            set("effort", &v)?;
        }
        if let Some(v) = p.figure {
            set("figure", &v)?;
        }
        if let Some(v) = p.color {
            set("color", &v)?;
        }
        if let Some(v) = p.fast {
            set("fast", &v)?;
        }
        if let Some(v) = p.approval_mode {
            set("approval_mode", &v.as_str())?;
        }
        if let Some(v) = p.approval_mode_own {
            set("approval_mode_own", &v)?;
        }
        if let Some(v) = p.session_id {
            if v.is_none() {
                set("peer_session_id", &v)?;
            }
            set("session_id", &v)?;
        }
        if let Some(v) = p.peer_session_id {
            set("peer_session_id", &v)?;
        }
        // `unread` counts the Orbi's new messages since the user last read the chat: every new
        // message adds one, reading sets it back to 0.
        match p.unread {
            Some(true) => {
                c.execute("UPDATE bots SET unread = unread + 1 WHERE id = ?", [id])?;
            }
            Some(false) => set("unread", &0)?,
            None => {}
        }
        if profile {
            c.execute("UPDATE bots SET version = version + 1 WHERE id = ?", [id])?;
        }
        Ok(true)
    }

    /// Makes `id` the only primary Orbi, or clears the primary role of `id` with `on = false`.
    pub fn set_primary(&self, id: &str, on: bool) -> DbResult<()> {
        let c = self.c();
        let sql = if on {
            "UPDATE bots SET primary_bot = (id = ?1), version = version + 1 WHERE primary_bot != (id = ?1)"
        } else {
            "UPDATE bots SET primary_bot = 0, version = version + 1 WHERE id = ?1 AND primary_bot = 1"
        };
        c.execute(sql, [id])?;
        Ok(())
    }

    pub fn delete_bot(&self, id: &str) -> DbResult<()> {
        self.c().execute("DELETE FROM bots WHERE id = ?", [id])?;
        // What the memory upkeep kept of this Orbi goes with it.
        self.c()
            .execute("DELETE FROM memory_trash WHERE owner = ?", [id])?;
        self.c()
            .execute("DELETE FROM memory_changes WHERE owner = ?", [id])?;
        Ok(())
    }

    // Messages

    /// The `limit` newest messages of the chat before `before`, oldest first. With `query`,
    /// only those whose text contains it, case ignored for every letter (as `Db::search`); `%`
    /// and `_` are literal. The limit counts matches, so paging by `before` misses none.
    pub fn messages_page(
        &self,
        bot_id: &str,
        before: Option<i64>,
        limit: i64,
        query: Option<&str>,
    ) -> Vec<Message> {
        let before = before.unwrap_or(i64::MAX);
        let Some(query) = query else {
            let c = self.c();
            let mut s = c
                .prepare(
                    "SELECT * FROM (SELECT * FROM messages WHERE bot_id = ?1 AND role != 'group'
                       AND id < ?2 ORDER BY id DESC LIMIT ?3) ORDER BY id",
                )
                .unwrap();
            return s
                .query_map(params![bot_id, before, limit], message_row)
                .unwrap()
                .filter_map(Result::ok)
                .collect();
        };
        let query = query.to_lowercase();
        let pattern = contains_pattern(&query);
        // LIKE narrows (exactly for ASCII queries); the Rust check folds the case of every letter.
        // Newest first and lazily, so the scan stops at the `limit`-th match (negative: all, as
        // SQLite's LIMIT).
        let mut ids: Vec<i64> = {
            let c = self.c();
            let mut s = c
                .prepare(
                    "SELECT id, text FROM messages WHERE bot_id = ?1 AND role != 'group'
                       AND id < ?2 AND text LIKE ?3 ESCAPE '\\' ORDER BY id DESC",
                )
                .unwrap();
            s.query_map(params![bot_id, before, pattern], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .unwrap()
            .filter_map(Result::ok)
            .filter(|(_, text)| text.to_lowercase().contains(&query))
            .map(|(id, _)| id)
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .collect()
        };
        ids.reverse();
        ids.into_iter().filter_map(|id| self.message(id)).collect()
    }

    /// Whether the user denied a card of exactly this action at or after `since` (ms).
    pub fn denied_since(
        &self,
        bot_id: &str,
        kind: &str,
        text: &str,
        detail: Option<&str>,
        since: i64,
    ) -> bool {
        self.c()
            .query_row(
                "SELECT 1 FROM approvals WHERE bot_id = ?1 AND kind = ?2 AND text = ?3
                 AND detail IS ?4 AND status = 'denied' AND created_at >= ?5 LIMIT 1",
                params![bot_id, kind, text, detail, since],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// `chat`: the chat the line is about, as `sessions` names it.
    pub fn add_log(&self, bot_id: &str, chat: Option<&str>, text: &str) -> DbResult<()> {
        self.c().execute(
            // A turn that was stopped because its group was deleted ends after that: nothing is kept.
            &format!(
                "INSERT INTO worklog (bot_id, chat, text, at) SELECT ?1, ?2, ?3, ?4
                 WHERE NOT {}",
                crate::sessions::GROUP_GONE
            ),
            params![bot_id, chat, text, now()],
        )?;
        Ok(())
    }

    pub fn worklog(&self, bot_id: &str, limit: i64) -> Vec<Value> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT at, text FROM worklog WHERE bot_id = ? AND note = 0 ORDER BY id DESC LIMIT ?")
            .unwrap();
        s.query_map(params![bot_id, limit], |r| {
            Ok(json!({ "at": r.get::<_, i64>(0)?, "text": r.get::<_, String>(1)? }))
        })
        .unwrap()
        .filter_map(Result::ok)
        .collect()
    }

    pub fn task_note(&self, bot_id: &str) -> Option<TaskNote> {
        self.c()
            .query_row(
                "SELECT * FROM task_notes WHERE bot_id = ?",
                [bot_id],
                task_note_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn put_task_note(&self, bot_id: &str, note: &TaskNote) -> DbResult<()> {
        self.c()
            .execute(
                "INSERT INTO task_notes (bot_id, goal, done, next, revision, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(bot_id) DO UPDATE SET goal = ?2, done = ?3, next = ?4, revision = ?5, updated_at = ?6",
                params![bot_id, note.goal, note.done, note.next, note.revision, note.updated_at],
            )
            ?;
        Ok(())
    }

    pub fn clear_task_note(&self, bot_id: &str) -> DbResult<()> {
        self.c()
            .execute("DELETE FROM task_notes WHERE bot_id = ?", [bot_id])?;
        self.delete_meta(&note_order_key(bot_id), None)
    }

    /// The order (message id) the task note of the direct chat belongs to.
    pub fn note_order(&self, bot_id: &str) -> Option<i64> {
        self.meta(&note_order_key(bot_id))?.parse().ok()
    }

    pub fn set_note_order(&self, bot_id: &str, order: i64) -> DbResult<()> {
        self.set_meta(&note_order_key(bot_id), &order.to_string())
    }

    /// Whether the Orbi has answered a message of the user with words of its own (an error line
    /// is a card and no answer).
    pub fn has_answered_user(&self, bot_id: &str) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages u JOIN messages b ON b.bot_id = u.bot_id AND b.id > u.id
                 WHERE u.bot_id = ?1 AND u.role = 'user' AND u.status = 'done'
                 AND b.role = 'bot' AND b.card IS NULL AND b.text != '')",
                [bot_id],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }

    /// The newest message with one of these roles. A group turn a routine started is none of the
    /// user's requests, so it never counts as role "group" here (ADR 21).
    pub fn last_message(&self, bot_id: &str, roles: &str) -> Option<Message> {
        self.c()
            .query_row(
                "SELECT * FROM messages WHERE bot_id = ? AND instr(?, ',' || role || ',') > 0
                   AND NOT (role = 'user' AND status_ask = 1)
                   AND NOT (role = 'group' AND EXISTS (SELECT 1 FROM group_messages g
                     WHERE g.id = json_extract(messages.card, '$.groupMessageId') AND g.routine IS NOT NULL))
                 ORDER BY id DESC LIMIT 1",
                params![bot_id, format!(",{roles},")],
                message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The user's newest messages in their own words, newest first: no answers to cards.
    pub fn own_words(&self, bot_id: &str, count: i64) -> DbResult<Vec<String>> {
        let c = self.c();
        let mut messages = c.prepare_cached(
            "SELECT text FROM messages WHERE bot_id = ? AND role = 'user' AND card_answer = 0
               AND status_ask = 0 ORDER BY id DESC LIMIT ?",
        )?;
        let rows = messages.query_map(params![bot_id, count], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The Orbi's last reply with text before message `before`: what the user answered. Its
    /// `--here` sentence about a delegation is skipped: it tells what another Orbi asked, so it
    /// never lists anything for an approval (ADR 23: handoff text never widens an approval).
    pub fn reply_before(&self, bot_id: &str, before: i64) -> Option<String> {
        self.c()
            .query_row(
                "SELECT text FROM messages WHERE bot_id = ? AND role = 'bot' AND text != '' AND msg_kind IS NOT 'here' AND id < ? ORDER BY id DESC LIMIT 1",
                params![bot_id, before],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Like `last_message`, without card answers: what the chat list shows as the preview.
    pub fn last_shown_message(&self, bot_id: &str, roles: &str) -> Option<Message> {
        self.c()
            .query_row(
                "SELECT * FROM messages WHERE bot_id = ? AND card_answer = 0 AND status_ask = 0 AND instr(?, ',' || role || ',') > 0 ORDER BY id DESC LIMIT 1",
                params![bot_id, format!(",{roles},")],
                message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether the Orbi asked a question card after message `id`.
    pub fn asked_since(&self, bot_id: &str, id: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE bot_id = ? AND id > ? AND json_extract(card, '$.kind') = 'question' AND json_extract(card, '$.next') IS NOT 1)",
                params![bot_id, id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Whether a question card of this Orbi from `since` on still waits for the user: nobody
    /// answered or closed it, and the user wrote nothing after it. Never the "how do we go on" card.
    pub fn open_question(&self, bot_id: &str, since: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages q WHERE q.bot_id = ?1 AND q.created_at >= ?2
                   AND json_extract(q.card, '$.kind') = 'question'
                   AND json_extract(q.card, '$.next') IS NOT 1
                   AND coalesce(json_extract(q.card, '$.picked'), json_extract(q.card, '$.answer'),
                     json_extract(q.card, '$.skipped'), json_extract(q.card, '$.confirmed'),
                     json_extract(q.card, '$.answeredBy')) IS NULL
                   AND NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = q.bot_id
                     AND u.role = 'user' AND u.status_ask = 0 AND u.id > q.id))",
                params![bot_id, since],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Whether the user has only answered cards so far, up to message `id` (the first questions).
    pub fn only_card_answers(&self, bot_id: &str, id: i64) -> bool {
        self.c()
            .query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM messages WHERE bot_id = ? AND role = 'user' AND card_answer = 0 AND status_ask = 0 AND id <= ?)",
                params![bot_id, id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Marks a message as the answer to a card: the Orbi still gets it, no chat lists it.
    pub fn mark_card_answer(&self, id: i64) -> DbResult<Message> {
        self.c()
            .execute("UPDATE messages SET card_answer = 1 WHERE id = ?", [id])?;
        found(self.message(id))
    }

    pub fn message(&self, id: i64) -> Option<Message> {
        self.c()
            .query_row("SELECT * FROM messages WHERE id = ?", [id], message_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn add_message(
        &self,
        bot_id: &str,
        role: &str,
        text: &str,
        card: Option<&Value>,
        error: bool,
        status: Option<&str>,
    ) -> DbResult<Message> {
        self.add_message_from(bot_id, role, text, card, error, status, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_message_from(
        &self,
        bot_id: &str,
        role: &str,
        text: &str,
        card: Option<&Value>,
        error: bool,
        status: Option<&str>,
        from_bot: Option<&str>,
    ) -> DbResult<Message> {
        self.add_message_full(bot_id, role, text, card, error, status, from_bot, None, &[])
    }

    #[cfg(test)]
    pub fn add_message_with(
        &self,
        bot_id: &str,
        text: &str,
        status: Option<&str>,
        reply_to: Option<i64>,
        attachments: &[Attachment],
    ) -> DbResult<Message> {
        self.add_message_full(
            bot_id,
            "user",
            text,
            None,
            false,
            status,
            None,
            reply_to,
            attachments,
        )
    }

    /// A status question of the user ("Stand?"): saved as done, because it never starts a turn.
    #[cfg(test)]
    pub fn add_status_ask(&self, bot_id: &str, text: &str) -> DbResult<Message> {
        self.save_handled_message(bot_id, text, None, true)
    }

    /// A server-handled message (status, stop or live handoff) never runs a new turn.
    pub fn save_handled_message(
        &self,
        bot_id: &str,
        text: &str,
        key: Option<&str>,
        status_ask: bool,
    ) -> DbResult<Message> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO messages (id, bot_id, role, text, status, status_ask, created_at,client_id) VALUES (?, ?, 'user', ?, 'done', ?, ?, ?)",
            params![id, bot_id, text, status_ask, now(), key],
        )?;
        drop(c);
        found(self.message(id))
    }

    /// An answer of the server to a status question, as versions before 0.5.0 wrote them.
    #[cfg(test)]
    pub fn add_status_answer(&self, bot_id: &str, text: &str, reply_to: i64) -> DbResult<Message> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO messages (id, bot_id, role, text, reply_to, status, created_at) VALUES (?, ?, 'status', ?, ?, 'done', ?)",
            params![id, bot_id, text, reply_to, now()],
        )?;
        drop(c);
        found(self.message(id))
    }

    /// The quiet line under work the user stopped: a server row no Orbi reads (`role` "status").
    pub fn add_stop_line(&self, bot_id: &str) -> DbResult<Message> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO messages (id, bot_id, role, text, msg_kind, status, created_at) VALUES (?, ?, 'status', 'Angehalten', 'stopped', 'done', ?)",
            params![id, bot_id, now()],
        )?;
        drop(c);
        found(self.message(id))
    }

    /// An Orbi's message with files (`botctl say --file`).
    pub fn add_bot_message_with(
        &self,
        bot_id: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> DbResult<Message> {
        self.add_message_full(
            bot_id,
            "bot",
            text,
            None,
            false,
            None,
            None,
            None,
            attachments,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn add_message_full(
        &self,
        bot_id: &str,
        role: &str,
        text: &str,
        card: Option<&Value>,
        error: bool,
        status: Option<&str>,
        from_bot: Option<&str>,
        reply_to: Option<i64>,
        attachments: &[Attachment],
    ) -> DbResult<Message> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO messages (id, bot_id, role, text, card, error, status, from_bot, reply_to, attachments, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, bot_id, role, text, card.map(|q| q.to_string()), error, status, from_bot, reply_to, serde_json::to_string(attachments)?, now()],
        )
        ?;
        drop(c);
        found(self.message(id))
    }

    /// A plain turn message (no card, attachments or quote) inside an open transaction.
    fn insert_turn(
        c: &Connection,
        bot_id: &str,
        role: &str,
        text: &str,
        status: &str,
        from_bot: &str,
        delegation: Option<i64>,
    ) -> rusqlite::Result<i64> {
        let id = Self::next_message_id(c)?;
        c.execute(
            "INSERT INTO messages (id, bot_id, role, text, status, from_bot, delegation_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, bot_id, role, text, status, from_bot, delegation, now()],
        )?;
        Ok(id)
    }

    /// The message a `clientId` saved, with the stored key: the bare id (before 0.3.1) or
    /// `id.fingerprint` of what that send carried.
    pub fn submission(
        &self,
        chat: &crate::mission::ChatRef,
        id: &str,
    ) -> DbResult<Option<(i64, String)>> {
        Ok(self
            .c()
            .query_row(submission_sql(chat), params![chat.id(), id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?)
    }

    /// A message of the user in a direct chat, its retry key and the cards it answers in one
    /// write: a retry after a failure or a crash finds all of it or nothing (a card is never
    /// picked without the answer that picked it). `queued` starts a turn; else it was handled.
    pub fn submit_message(&self, bot_id: &str, s: &Submission<'_>) -> DbResult<Message> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        tx.execute(
            "INSERT INTO messages (id, bot_id, client_id, text, reply_to, attachments, created_at, card_answer, role, status) VALUES (?,?,?,?,?,?,?,?,'user',?)",
            params![
                id,
                bot_id,
                s.key,
                s.text,
                s.reply_to,
                serde_json::to_string(s.files)?,
                now(),
                s.card_answer,
                if s.queued { "queued" } else { "done" },
            ],
        )?;
        for (card_id, card) in s.cards {
            let mut card = card.clone();
            if s.link_cards {
                card["answeredBy"] = json!(id);
            }
            tx.execute(
                "UPDATE messages SET card = ? WHERE id = ? AND bot_id = ?",
                params![card.to_string(), card_id, bot_id],
            )?;
        }
        tx.commit()?;
        drop(c);
        found(self.message(id))
    }

    pub fn clear_messages(&self, bot_id: &str) -> DbResult<bool> {
        let mut c = self.c();
        let tx = c.transaction()?;
        // A scheduler can have committed the turn but not yet called enqueue.
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE bot_id=? AND status IN ('queued','running'))",[bot_id],|r|r.get::<_,bool>(0))? {
            return Ok(false);
        }
        // An open approval stays with its card (maintainer, 2026-12-25).
        // The cards of an order that is open or whose money may still move stay: the pay card is
        // the only place to pay or to decline, the order card the only one for "Ja, wurde
        // bezahlt". Once paid, declined or expired, the next clear takes them.
        tx.execute(
            "WITH open AS (SELECT id, message_id FROM orders WHERE bot_id = ?1
               AND status IN ('awaiting_approval','approved','paying','waiting_3ds','unknown'))
             DELETE FROM messages WHERE bot_id = ?1
               AND id NOT IN (SELECT message_id FROM open WHERE message_id IS NOT NULL)
               AND id NOT IN (SELECT message_id FROM approvals
                              WHERE bot_id = ?1 AND status = 'pending' AND message_id IS NOT NULL)
               AND coalesce(json_extract(card, '$.orderId'), '') NOT IN (SELECT id FROM open)",
            [bot_id],
        )?;
        tx.execute(
            "UPDATE bots SET unread=0, session_id=NULL, version=version+1 WHERE id=?",
            [bot_id],
        )?;
        // What the gate held back is text of this chat too. The Orbi rests: none is still needed.
        tx.execute(
            "DELETE FROM held_says WHERE bot_id=? AND released_message_id IS NOT NULL",
            [bot_id],
        )?;
        crate::sessions::clear(&tx, crate::sessions::DIRECT, Some(bot_id))?;
        tx.execute("DELETE FROM task_notes WHERE bot_id=?", [bot_id])?;
        tx.execute("DELETE FROM meta WHERE key=?", [note_order_key(bot_id)])?;
        tx.commit()?;
        Ok(true)
    }

    pub fn toggle_reaction(&self, id: i64, emoji: &str) -> DbResult<Option<Value>> {
        let c = self.c();
        let table = if c
            .query_row("SELECT 1 FROM messages WHERE id = ?", [id], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
        {
            "messages"
        } else {
            "group_messages"
        };
        let text: Option<String> = c
            .query_row(
                &format!("SELECT reactions FROM {table} WHERE id = ?"),
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(text) = text else { return Ok(None) };
        let mut reactions = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!([]));
        let Some(list) = reactions.as_array_mut() else {
            return Ok(None);
        };
        if let Some(index) = list.iter().position(|reaction| reaction["emoji"] == emoji) {
            list.remove(index);
        } else {
            list.push(json!({"emoji":emoji,"count":1,"me":true}));
        }
        c.execute(
            &format!("UPDATE {table} SET reactions = ?1 WHERE id = ?2"),
            params![reactions.to_string(), id],
        )?;
        Ok(Some(reactions))
    }

    /// Deletes check-in wakes that already ran and are older than `before` (ms). A wake is only
    /// the queue entry of a silent turn: it has no text and no reader, so it does not pile up.
    pub fn prune_checkins(&self, before: i64) -> DbResult<usize> {
        Ok(self.c().execute(
            "DELETE FROM messages WHERE role = 'checkin' AND status = 'done' AND created_at < ?",
            [before],
        )?)
    }

    /// Deletes the turns of check scripts that are over, older than `before` (ms) and in no history of a
    /// routine any more. No chat shows them.
    pub fn prune_looks(&self, before: i64) -> DbResult<usize> {
        // One that a card names stays: a link that leads nowhere counts as a check-in (`nudge_turn`).
        Ok(self.c().execute(
            "DELETE FROM messages WHERE role = 'event' AND card_answer = 1 AND status = 'done'
               AND created_at < ?1 AND json_extract(card, '$.routineCheck') = 1
               AND id NOT IN (SELECT message_id FROM routine_runs WHERE message_id IS NOT NULL)
               AND id NOT IN (SELECT link.value FROM messages m
                 JOIN json_each(json_array(json_extract(m.card, '$.continues'), json_extract(m.card, '$.macOrder'))) link
                 WHERE m.card IS NOT NULL AND link.type = 'integer')",
            [before],
        )?)
    }

    /// The newest id of all chats. Direct and group messages share one numbering, so a mark taken
    /// from only one of them could lie below older messages of the other.
    pub fn last_id(&self) -> i64 {
        self.c()
            .query_row(
                "SELECT MAX(COALESCE((SELECT MAX(id) FROM messages), 0), COALESCE((SELECT MAX(id) FROM group_messages), 0))",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    pub fn set_status(&self, id: i64, status: &str) -> DbResult<()> {
        self.c().execute(
            "UPDATE messages SET status = ?1 WHERE id = ?2 AND (?1 != 'running' OR status IS NOT 'done')",
            params![status, id],
        )?;
        Ok(())
    }

    /// A turn starts: only one still waiting (`queued`) or cut off by a restart (`running`, the
    /// resumed run), and never one of a stopped discussion. False for a turn that is already
    /// done (stopped by hand, or a second copy of one that finished): it must not run.
    pub fn start_turn(&self, id: i64) -> DbResult<bool> {
        Ok(self.c().execute(
            &format!("UPDATE messages SET status = 'running' WHERE id = ? AND status IN ('queued', 'running') AND {NOT_STOPPED}"),
            [id],
        )? == 1)
    }

    /// Whether this turn is neither done nor stopped nor deleted.
    pub fn is_open_turn(&self, id: i64) -> bool {
        self.c()
            .query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM messages WHERE id = ? AND status IN ('queued', 'running') AND {NOT_STOPPED})"),
                [id],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
    }

    /// Whether this message still waits for its turn (`queued`, not of a stopped discussion).
    pub fn still_queued(&self, id: i64) -> bool {
        self.c()
            .query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM messages WHERE id = ? AND status = 'queued' AND {NOT_STOPPED})"),
                [id],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
    }

    /// A group turn that ended with an error, a timeout or a usage limit: done, and marked
    /// `failed` for its routine run's result. One write that keeps the rest of the card, so a
    /// stop mark written meanwhile stays.
    pub fn finish_failed_turn(&self, id: i64) -> DbResult<()> {
        self.c().execute(
            "UPDATE messages SET status = 'done', card = json_set(COALESCE(card, '{}'), '$.failed', json('true')) WHERE id = ?",
            [id],
        )?;
        Ok(())
    }

    /// An explicit stop survives a restart even while the worker is still exiting.
    pub fn stop_turn(&self, id: i64) -> DbResult<()> {
        self.finish_routine_turn(id, "stopped")
    }

    pub fn finish_routine_turn(&self, id: i64, status: &str) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute("UPDATE messages SET status='done' WHERE id=?", [id])?;
        tx.execute(
            "UPDATE routine_runs SET status=? WHERE message_id=? AND status='queued'",
            params![status, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Whether this turn is a one-time routine the clock started in the Orbi's own chat and that
    /// has not run yet: a dropped one never comes again.
    pub fn is_waiting_reminder(&self, id: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM routine_runs r JOIN routines t ON t.id = r.routine_id
                 WHERE r.message_id = ? AND r.status = 'queued' AND r.trigger IN ('once', 'catch-up')
                 AND t.once_at IS NOT NULL AND t.group_id IS NULL)",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
    }

    /// Ends the runs of a routine whose turn has not started: all of a deleted one, those the clock
    /// queued (`clock_only`) of one that is switched off. Returns their messages.
    pub fn end_queued_runs(&self, routine_id: &str, clock_only: bool) -> DbResult<Vec<i64>> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let ids = tx
            .prepare(
                "SELECT m.id FROM routine_runs r JOIN messages m ON m.id = r.message_id
                 WHERE r.routine_id = ?1 AND r.status = 'queued' AND m.status = 'queued'
                 AND (NOT ?2 OR r.trigger IN ('schedule', 'once', 'catch-up'))",
            )?
            .query_map(params![routine_id, clock_only], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        for id in &ids {
            tx.execute("UPDATE messages SET status='done' WHERE id=?", [id])?;
            tx.execute(
                "UPDATE routine_runs SET status='stopped' WHERE message_id=? AND status='queued'",
                [id],
            )?;
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Draft cards that still say `sending`.
    pub fn sending_drafts(&self) -> Vec<i64> {
        let c = self.c();
        let Ok(mut s) = c.prepare(
            "SELECT id FROM messages WHERE json_extract(card, '$.kind') = 'draft' AND json_extract(card, '$.status') = 'sending'",
        ) else {
            return Vec::new();
        };
        s.query_map([], |r| r.get(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The open routine run of turn `from` goes on with turn `to`.
    pub fn move_routine_run(&self, from: i64, to: i64) -> DbResult<()> {
        self.c().execute(
            "UPDATE routine_runs SET message_id=?2 WHERE message_id=?1 AND status='queued'",
            params![from, to],
        )?;
        Ok(())
    }

    /// The failed routine run of turn `message_id` runs again with it.
    pub fn reopen_routine_run(&self, message_id: i64) -> DbResult<()> {
        self.c().execute(
            "UPDATE routine_runs SET status='queued' WHERE message_id=? AND status='error'",
            [message_id],
        )?;
        Ok(())
    }

    pub fn set_card(&self, id: i64, card: &Value) -> DbResult<()> {
        self.c().execute(
            "UPDATE messages SET card = ? WHERE id = ?",
            params![card.to_string(), id],
        )?;
        Ok(())
    }

    pub fn pending(&self) -> Vec<Message> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM messages WHERE status IN ('queued', 'running') ORDER BY id")
            .unwrap();
        s.query_map([], message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    // Routines

    pub fn routines(&self, bot_id: Option<&str>) -> Vec<Routine> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM routines WHERE ?1 IS NULL OR bot_id = ?1 ORDER BY created_at")
            .unwrap();
        s.query_map([bot_id], routine_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn routine(&self, id: &str) -> Option<Routine> {
        self.c()
            .query_row("SELECT * FROM routines WHERE id = ?", [id], routine_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn add_routine(
        &self,
        bot_id: &str,
        name: &str,
        instruction: &str,
        p: RoutinePatch,
    ) -> DbResult<Routine> {
        let id = crate::short_id();
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute(
                "INSERT INTO routines (id, bot_id, name, cron, instruction, created_at) VALUES (?, ?, ?, '', ?, ?)",
                params![id, bot_id, name, instruction, now()],
            )
            ?;
        Self::write_routine(&tx, &id, p)?;
        tx.commit()?;
        drop(c);
        found(self.routine(&id))
    }

    pub fn update_routine(&self, id: &str, p: RoutinePatch) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        Self::write_routine(&tx, id, p)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn mark_routine_outside(&self, id: &str) -> DbResult<()> {
        self.conn()
            .execute("UPDATE routines SET outside = 1 WHERE id = ?", [id])?;
        Ok(())
    }

    fn write_routine(c: &Connection, id: &str, p: RoutinePatch) -> DbResult<()> {
        if p.revoke_grants {
            Self::revoke_routine_grants(c, id, now())?;
        }
        match p.mail {
            Some(Some(trigger)) => Self::write_mail_trigger(c, id, &trigger)?,
            Some(None) => Self::clear_mail_trigger(c, id)?,
            None => {}
        }
        let set = |col: &str, v: &dyn rusqlite::ToSql| -> DbResult<()> {
            c.execute(
                &format!("UPDATE routines SET {col} = ? WHERE id = ?"),
                params![v, id],
            )?;
            Ok(())
        };
        if let Some(v) = p.name {
            set("name", &v)?;
        }
        // Whoever gives it a new task or time outside a check-in makes it a routine like any other.
        if p.nudge || p.cron.is_some() || p.once_at.is_some() || p.instruction.is_some() {
            set("nudge", &p.nudge)?;
        }
        // Set by a run from outside; only the user's own new words take it away again.
        if let Some(v) = p.outside {
            set("outside", &v)?;
        }
        if let Some(v) = p.cron {
            set("cron", &v)?;
        }
        if let Some(v) = p.once_at {
            set("once_at", &v)?;
            if v.is_some() {
                set("last_run_at", &None::<i64>)?; // a new moment runs again
            }
        }
        if let Some(v) = p.instruction {
            set("instruction", &v)?;
        }
        if let Some(v) = p.enabled {
            set("enabled", &v)?;
            Self::write_mail_pause(c, id, !v)?;
        }
        if let Some(v) = p.catch_up {
            set("catch_up", &v)?;
        }
        if let Some(v) = p.webhook_key {
            set("webhook_key", &v)?;
        }
        if let Some(v) = p.group_id {
            set("group_id", &v)?;
        }
        if let Some(v) = p.report {
            set("report", &v)?;
        }
        if let Some(v) = p.own_model {
            crate::routine::model::write(c, id, v.as_ref())?;
        }
        if let Some(v) = p.check {
            crate::routine::check::write(c, id, v.as_deref())?;
        }
        if let Some(v) = p.next {
            crate::routine::chain::write(c, id, &v)?;
        }
        Ok(())
    }

    /// The clock, turn and run must agree even after a crash or a full disk.
    #[cfg(test)]
    pub fn queue_routine(
        &self,
        r: &Routine,
        trigger: &str,
        group: Option<&str>,
        name: &str,
        text: &str,
        card: Option<&Value>,
    ) -> DbResult<i64> {
        self.queue_routine_after(r, trigger, group, name, text, card, None, &[])
    }

    /// `after`: the look of its check script, whose run goes on with this turn (ADR 39). `paused`:
    /// members of the group that take no part (ADR 21); the first of the others leads.
    #[allow(clippy::too_many_arguments)]
    pub fn queue_routine_after(
        &self,
        r: &Routine,
        trigger: &str,
        group: Option<&str>,
        name: &str,
        text: &str,
        card: Option<&Value>,
        after: Option<&crate::routine::store::After>,
        paused: &[String],
    ) -> DbResult<i64> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        let at = now();
        if let Some(g) = group {
            tx.execute("INSERT INTO group_messages (id,group_id,routine,text,created_at) VALUES (?,?,?,?,?)",params![id,g,name,text,at])?;
            // Commit the whole first round with its root. A restart between commit and
            // enqueue can recover every participant through the ordinary pending queue.
            let mut members = tx.prepare("SELECT b.id FROM group_members m JOIN bots b ON b.id=m.bot_id WHERE m.group_id=?1 ORDER BY b.id=?2 DESC,b.primary_bot DESC,b.created_at")?;
            let mut team = members
                .query_map(params![g, r.bot_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            if team.first() != Some(&r.bot_id) {
                return Err(DbError("Routine owner is no longer in the group".into()));
            }
            drop(members);
            team.retain(|id| !paused.contains(id));
            if team.is_empty() {
                return Err(DbError("Every member of the group is paused".into()));
            }
            let round = FirstRound {
                team: &team,
                all: true,
                together: false,
                why: None,
            };
            Self::insert_first_round(&tx, g, id, &round, "")?;
        } else {
            tx.execute("INSERT INTO messages (id,bot_id,role,text,card,status,created_at,routine_id) VALUES (?,?,'routine',?,?,'queued',?,?)",params![id,r.bot_id,text,card.map(Value::to_string),at,r.id])?;
        }
        if let Some(after) = after {
            crate::routine::store::hand_on(&tx, after, id)?;
            tx.commit()?;
            return Ok(id);
        }
        Self::record_routine_run(&tx, &r.id, trigger, "queued", Some(id))?;
        if !matches!(trigger, "manual" | "webhook") {
            Self::advance_clock(&tx, &r.id, at)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// The turn in which the check script of a routine looks (ADR 39). No chat shows it.
    pub fn queue_look(&self, r: &Routine, trigger: &str, card: &Value) -> DbResult<i64> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        let at = now();
        tx.execute("INSERT INTO messages (id,bot_id,role,text,card,status,created_at,card_answer) VALUES (?,?,'event',?,?,'queued',?,1)",params![id,r.bot_id,r.name,card.to_string(),at])?;
        Self::record_routine_run(&tx, &r.id, trigger, "queued", Some(id))?;
        if trigger != "manual" {
            Self::advance_clock(&tx, &r.id, at)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// One queued turn per member of `round.team`, in order, for the discussion `root` starts.
    /// In the caller's transaction: root and participants are saved together, so a restart
    /// between commit and enqueue recovers every turn through the ordinary pending queue.
    fn insert_first_round(
        tx: &Connection,
        group: &str,
        root: i64,
        round: &FirstRound,
        text: &str,
    ) -> DbResult<()> {
        let at = now();
        for (n, bot) in round.team.iter().enumerate() {
            let mut card = json!({
                "groupId": group, "groupMessageId": root, "all": round.all,
                "lead": n == 0 && round.team.len() > 1, "round": 1, "after": root, "upto": root,
                "why": round.why,
                // Only these can be collected when nobody answers (`collect_open`).
                "track": true,
            });
            if round.together {
                card["together"] = json!(true);
            }
            let turn = Self::next_message_id(tx)?;
            tx.execute("INSERT INTO messages (id,bot_id,role,text,card,status,created_at) VALUES (?,?,'group',?,?,'queued',?)",params![turn,bot,text,card.to_string(),at])?;
        }
        Ok(())
    }

    /// A message of the user to a group with its retry key, its request (lead, and the voice when
    /// one member was named) and the first round, in one write.
    pub fn submit_group_message(
        &self,
        group: &str,
        key: Option<&str>,
        text: &str,
        reply_to: Option<i64>,
        files: &[Attachment],
        round: &FirstRound,
    ) -> DbResult<i64> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        tx.execute(
            "INSERT INTO group_messages (id, group_id, client_id, text, reply_to, attachments, created_at) VALUES (?,?,?,?,?,?,?)",
            params![id, group, key, text, reply_to, serde_json::to_string(files)?, now()],
        )?;
        let first = round.team.first().map(String::as_str);
        let lead = first.filter(|_| round.team.len() > 1);
        let voice = first.filter(|_| !round.all && round.team.len() == 1);
        Self::open_group_request(&tx, id, group, lead, voice)?;
        Self::insert_first_round(&tx, group, id, round, text)?;
        tx.commit()?;
        Ok(id)
    }

    /// A discussion the server starts (the introductions of a new group) with its first round,
    /// in one write.
    pub fn add_routine_round(
        &self,
        group: &str,
        routine: &str,
        text: &str,
        round: &FirstRound,
    ) -> DbResult<i64> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = Self::next_message_id(&tx)?;
        tx.execute(
            "INSERT INTO group_messages (id, group_id, routine, text, created_at) VALUES (?, ?, ?, ?, ?)",
            params![id, group, routine, text, now()],
        )?;
        Self::insert_first_round(&tx, group, id, round, "")?;
        tx.commit()?;
        Ok(id)
    }

    /// Records a routine run and keeps the newest 20 per routine, and one whose script state the next
    /// look still has to take over.
    #[cfg(test)]
    pub fn add_routine_run(
        &self,
        routine_id: &str,
        trigger: &str,
        status: &str,
        message_id: Option<i64>,
    ) -> DbResult<()> {
        Self::record_routine_run(&self.c(), routine_id, trigger, status, message_id)
    }

    fn record_routine_run(
        c: &Connection,
        routine_id: &str,
        trigger: &str,
        status: &str,
        message_id: Option<i64>,
    ) -> DbResult<()> {
        c.execute(
            "INSERT INTO routine_runs (routine_id, message_id, trigger, status, at) VALUES (?, ?, ?, ?, ?)",
            params![routine_id, message_id, trigger, status, now()],
        )
        ?;
        c.execute(
            // The last run that worked before a series of failures stays, too: it tells when the series
            // began.
            "DELETE FROM routine_runs WHERE routine_id = ?1 AND status != 'queued' AND NOT (check_state IS NOT NULL AND status IN ('done', 'quiet')) AND id NOT IN (SELECT id FROM routine_runs WHERE routine_id = ?1 ORDER BY id DESC LIMIT 20)
             AND id != (SELECT COALESCE(MAX(id), 0) FROM routine_runs WHERE routine_id = ?1 AND status IN ('done', 'quiet', 'stopped'))",
            [routine_id],
        )
        ?;
        Ok(())
    }

    pub fn finish_routine_run(&self, message_id: i64, status: &str) -> DbResult<()> {
        self.c().execute(
            "UPDATE routine_runs SET status = ? WHERE message_id = ? AND status = 'queued'",
            params![status, message_id],
        )?;
        Ok(())
    }

    /// The group messages that started a routine run which is still queued, oldest first.
    pub fn queued_group_runs(&self) -> Vec<i64> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT r.message_id FROM routine_runs r JOIN group_messages g ON g.id = r.message_id WHERE r.status = 'queued' ORDER BY r.id")
            .unwrap();
        s.query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// How many runs of the routine are queued or running.
    pub fn routine_queued(&self, routine_id: &str) -> i64 {
        self.c()
            .query_row(
                "SELECT COUNT(*) FROM routine_runs WHERE routine_id = ? AND status = 'queued'",
                [routine_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
    }

    /// Whether a run of the routine is queued or running.
    pub fn routine_active(&self, routine_id: &str) -> bool {
        self.routine_queued(routine_id) > 0
    }

    /// The newest run records first.
    pub fn routine_runs(&self, routine_id: &str) -> Vec<RoutineRun> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM routine_runs WHERE routine_id = ? ORDER BY id DESC")
            .unwrap();
        s.query_map([routine_id], |r| {
            Ok(RoutineRun {
                id: r.get("id")?,
                routine_id: r.get("routine_id")?,
                message_id: r.get("message_id")?,
                trigger: r.get("trigger")?,
                status: r.get("status")?,
                at: r.get("at")?,
                note: r.get("note")?,
            })
        })
        .unwrap()
        .filter_map(Result::ok)
        .collect()
    }

    /// Whether the Orbi showed an error bubble after message `after`.
    pub fn error_after(&self, bot_id: &str, after: i64) -> bool {
        self.c()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE bot_id = ? AND id > ? AND error = 1",
                params![bot_id, after],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0
    }

    fn advance_clock(c: &Connection, id: &str, at: i64) -> DbResult<()> {
        c.execute(
            "UPDATE routines SET last_run_at=?, enabled=CASE WHEN once_at IS NOT NULL THEN 0 ELSE enabled END WHERE id=?",
            params![at, id],
        )?;
        Ok(())
    }

    pub fn record_without_turn(&self, id: &str, trigger: &str, status: &str) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        Self::advance_clock(&tx, id, now())?;
        Self::record_routine_run(&tx, id, trigger, status, None)?;
        tx.commit()?;
        Ok(())
    }

    /// A run left out, with the reason for the user. `clock`: it was due; one that was asked for by
    /// hand or by a webhook leaves the schedule as it is.
    pub fn record_skipped(&self, id: &str, trigger: &str, why: &str, clock: bool) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        if clock {
            Self::advance_clock(&tx, id, now())?;
        }
        Self::record_routine_run(&tx, id, trigger, "skipped", None)?;
        tx.execute(
            "UPDATE routine_runs SET note = ?2 WHERE id = (SELECT MAX(id) FROM routine_runs WHERE routine_id = ?1)",
            params![id, why],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_routine(&self, id: &str) -> DbResult<()> {
        self.c()
            .execute("DELETE FROM routines WHERE id = ?", [id])?;
        Ok(())
    }

    // Group chats

    pub fn groups(&self) -> Vec<Group> {
        let ids: Vec<String> = {
            let c = self.c();
            let mut s = c
                .prepare("SELECT id FROM groups ORDER BY created_at")
                .unwrap();
            s.query_map([], |r| r.get(0))
                .unwrap()
                .filter_map(Result::ok)
                .collect()
        };
        ids.iter().filter_map(|id| self.group(id)).collect()
    }

    pub fn group(&self, id: &str) -> Option<Group> {
        let c = self.c();
        let mut group = c
            .query_row(
                // The newest message the sidebar shows: status questions and answers are not news of the chat.
                "SELECT name, created_at, (SELECT MAX(created_at) FROM group_messages WHERE group_id = groups.id AND hidden = 0 AND (kind IS NULL OR kind NOT IN ('status_ask', 'status_answer'))),
                        (SELECT COUNT(*) FROM group_messages WHERE group_id = groups.id AND sender IS NOT NULL AND kind IS NULL AND (msg_kind IS NULL OR msg_kind != 'member') AND id > groups.read_up_to),
                        COALESCE(harness, 'claude'), model, effort, instruction
                 FROM groups WHERE id = ?",
                [id],
                |r| {
                    Ok(Group {
                        id: id.into(),
                        name: r.get(0)?,
                        instruction: r.get(7)?,
                        members: Vec::new(),
                        lead: None,
                        waiting: Vec::new(),
                        model: GroupModel {
                            harness: r.get(4)?,
                            model: r.get(5)?,
                            effort: r.get(6)?,
                        },
                        created_at: r.get(1)?,
                        last_message_at: r.get(2)?,
                        unread: r.get(3)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()?;
        let mut s = c
            .prepare("SELECT m.bot_id FROM group_members m JOIN bots b ON b.id = m.bot_id WHERE m.group_id = ? ORDER BY b.primary_bot DESC, b.created_at")
            .unwrap();
        group.members = s
            .query_map([id], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        let mut s = c
            .prepare("SELECT bot_id, status, json_extract(card, '$.groupMessageId') FROM messages WHERE role = 'group' AND status != 'done' AND json_extract(card, '$.groupId') = ? ORDER BY id")
            .unwrap();
        let open: Vec<(String, String, Option<i64>)> = s
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        group.lead = open.iter().filter_map(|(_, _, root)| *root).max().and_then(|root| {
            c.query_row(
                "SELECT bot_id FROM messages WHERE role = 'group' AND id > ?1 AND json_extract(card, '$.groupMessageId') = ?1 AND json_extract(card, '$.lead') = 1",
                [root],
                |r| r.get(0),
            )
            .ok()
        });
        group.waiting = open
            .into_iter()
            .filter(|(_, status, _)| status == "queued")
            .map(|(bot, _, _)| bot)
            .collect();
        group.waiting.sort();
        group.waiting.dedup();
        Some(group)
    }

    pub fn set_group_instruction(&self, id: &str, text: Option<&str>) -> DbResult<()> {
        self.c().execute(
            "UPDATE groups SET instruction = ? WHERE id = ?",
            params![text, id],
        )?;
        Ok(())
    }

    /// The user opened the group chat: everything in it counts as read.
    pub fn mark_group_read(&self, id: &str) -> DbResult<()> {
        self.c()
            .execute(
                "UPDATE groups SET read_up_to = COALESCE((SELECT MAX(id) FROM group_messages WHERE group_id = groups.id), 0) WHERE id = ?",
                [id],
            )
            ?;
        Ok(())
    }

    /// Creates or updates a group; `members` replaces the membership when given.
    pub fn save_group(
        &self,
        id: Option<&str>,
        name: Option<&str>,
        members: Option<&[String]>,
    ) -> DbResult<String> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let id = match id {
            Some(id) => id.to_string(),
            None => {
                let id = crate::short_id();
                tx.execute(
                    "INSERT INTO groups (id, name, created_at) VALUES (?, ?, ?)",
                    params![id, name.unwrap_or_default(), now()],
                )?;
                id
            }
        };
        if let Some(n) = name {
            tx.execute("UPDATE groups SET name = ? WHERE id = ?", params![n, id])?;
        }
        if let Some(members) = members {
            // Who stays keeps its session.
            tx.execute(
                "DELETE FROM group_members WHERE group_id = ?1 AND bot_id NOT IN (SELECT value FROM json_each(?2))",
                params![id, serde_json::to_string(members)?],
            )?;
            // The routines of an Orbi that left run in its own chat again.
            tx.execute(
                "UPDATE routines SET group_id = NULL WHERE group_id = ?1 AND bot_id NOT IN (SELECT value FROM json_each(?2))",
                params![id, serde_json::to_string(members)?],
            )?;
            for m in members {
                tx.execute(
                    "INSERT OR IGNORE INTO group_members (group_id, bot_id) VALUES (?, ?)",
                    params![id, m],
                )?;
            }
            // A new group starts with the model of its first member; later both are independent.
            tx.execute(
                "UPDATE groups SET (harness, model, effort) =
                   (SELECT b.harness, b.model, b.effort FROM group_members m JOIN bots b ON b.id = m.bot_id
                    WHERE m.group_id = groups.id ORDER BY b.primary_bot DESC, b.created_at LIMIT 1)
                 WHERE id = ? AND harness IS NULL",
                [&id],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// The model every member uses in this group. Sessions do not carry across programs.
    pub fn set_group_model(&self, group: &str, m: &GroupModel) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE group_members SET session_id = NULL
             WHERE group_id = ?1 AND (SELECT harness FROM groups WHERE id = ?1) IS NOT ?2",
            params![group, m.harness],
        )?;
        tx.execute(
            "UPDATE groups SET harness = ?2, model = ?3, effort = ?4 WHERE id = ?1",
            params![group, m.harness, m.model, m.effort],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// What a member runs with in this group and its harness session there, read together.
    pub fn group_member(&self, group: &str, bot: &str) -> Option<(GroupModel, Option<String>)> {
        self.c()
            .query_row(
                "SELECT COALESCE(g.harness, 'claude'), g.model, g.effort, m.session_id
                 FROM group_members m JOIN groups g ON g.id = m.group_id WHERE g.id = ? AND m.bot_id = ?",
                [group, bot],
                |r| {
                    let model = GroupModel {
                        harness: r.get(0)?,
                        model: r.get(1)?,
                        effort: r.get(2)?,
                    };
                    Ok((model, r.get(3)?))
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Kept only while the group still uses the program the session belongs to.
    pub fn set_group_session(
        &self,
        group: &str,
        bot: &str,
        harness: &str,
        session: Option<&str>,
    ) -> DbResult<()> {
        self.c().execute(
            "UPDATE group_members SET session_id = ?4 WHERE group_id = ?1 AND bot_id = ?2 AND (SELECT harness FROM groups WHERE id = ?1) = ?3",
            params![group, bot, harness, session],
        )?;
        Ok(())
    }

    /// The Orbi's computer was wiped: its group sessions are gone too.
    pub fn forget_group_sessions(&self, bot: &str) -> DbResult<()> {
        self.c().execute(
            "UPDATE group_members SET session_id = NULL WHERE bot_id = ?",
            [bot],
        )?;
        Ok(())
    }

    /// Every turn the members got for one group message of the user, follow-up rounds included.
    pub fn group_turns(&self, root: i64) -> Vec<Message> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM messages WHERE role = 'group' AND id > ?1 AND json_extract(card, '$.groupMessageId') = ?1 ORDER BY id")
            .unwrap();
        s.query_map([root], message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Orbis that run this program, in their direct chat, in a group or for a routine.
    pub fn bots_using(&self, harness: &str) -> Vec<Bot> {
        let groups: Vec<String> = {
            let c = self.c();
            let mut s = c
                .prepare("SELECT m.bot_id FROM group_members m JOIN groups g ON g.id = m.group_id WHERE g.harness = ?1 UNION SELECT bot_id FROM routines WHERE harness = ?1")
                .unwrap();
            s.query_map([harness], |r| r.get(0))
                .unwrap()
                .filter_map(Result::ok)
                .collect()
        };
        self.bots()
            .into_iter()
            .filter(|bot| bot.harness == harness || groups.contains(&bot.id))
            .collect()
    }

    pub fn delete_group(&self, id: &str) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        clear_group_traces(&tx, id)?;
        tx.execute("DELETE FROM groups WHERE id = ?", [id])?;
        tx.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub fn add_group_message(
        &self,
        group_id: &str,
        sender: Option<&str>,
        text: &str,
        reply_to: Option<i64>,
    ) -> DbResult<GroupMessage> {
        self.add_group_message_with(group_id, sender, text, reply_to, &[])
    }

    pub fn add_group_message_with(
        &self,
        group_id: &str,
        sender: Option<&str>,
        text: &str,
        reply_to: Option<i64>,
        attachments: &[Attachment],
    ) -> DbResult<GroupMessage> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO group_messages (id, group_id, sender, text, reply_to, attachments, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![id, group_id, sender, text, reply_to, serde_json::to_string(attachments)?, now()],
        )
        ?;
        drop(c);
        found(self.group_message(id))
    }

    /// A status question of the user in a group (`kind = "status_ask"`) or the server's answer
    /// (`"status_answer"`, a reply to the question), as versions before 0.5.0 wrote them. Not
    /// part of the discussion.
    #[cfg(test)]
    pub fn add_group_status(
        &self,
        group_id: &str,
        kind: &str,
        text: &str,
        reply_to: Option<i64>,
        key: Option<&str>,
    ) -> DbResult<GroupMessage> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO group_messages (id, group_id, text, reply_to, kind, created_at, client_id) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![id, group_id, text, reply_to, kind, now(),key],
        )?;
        drop(c);
        found(self.group_message(id))
    }

    /// The message a routine starts a group discussion with, without turns (tests).
    #[cfg(test)]
    pub fn add_routine_message(
        &self,
        group_id: &str,
        routine: &str,
        text: &str,
    ) -> DbResult<GroupMessage> {
        let c = self.c();
        let id = Self::next_message_id(&c)?;
        c.execute(
            "INSERT INTO group_messages (id, group_id, routine, text, created_at) VALUES (?, ?, ?, ?, ?)",
            params![id, group_id, routine, text, now()],
        )?;
        drop(c);
        found(self.group_message(id))
    }

    /// The members that still have a turn of this group to finish.
    pub fn open_group_turns(&self, group_id: &str) -> Vec<String> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT DISTINCT bot_id FROM messages WHERE role = 'group' AND status != 'done' AND json_extract(card, '$.groupId') = ?")
            .unwrap();
        s.query_map([group_id], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Whether a member still has a turn of this group to finish, a paused member's included.
    pub fn group_turn_open(&self, group_id: &str) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE role = 'group' AND status != 'done' AND json_extract(card, '$.groupId') = ?)",
                [group_id],
                |r| r.get(0),
            )
            .unwrap_or(true)
    }

    /// The newest bubble an Orbi wrote in a group since its turn `turn`: the one its cards go on.
    /// The note about the setup came before the turn did anything.
    pub fn group_bubble_since(&self, group: &str, sender: &str, turn: i64) -> Option<GroupMessage> {
        self.c()
            .query_row(
                "SELECT * FROM group_messages WHERE group_id = ?1 AND sender = ?2 AND id > ?3
                 AND kind IS NULL AND (msg_kind IS NULL OR msg_kind IN ('interim', 'final'))
                 AND text NOT IN (?4, ?5)
                 AND (card IS NULL OR json_extract(card, '$.kind') IS NOT 'question')
                 ORDER BY id DESC LIMIT 1",
                params![
                    group,
                    sender,
                    turn,
                    crate::group::SETUP,
                    crate::group::SETUP_EN
                ],
                group_message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_group_card(&self, id: i64, card: &Value) -> DbResult<()> {
        self.c().execute(
            "UPDATE group_messages SET card = ?1 WHERE id = ?2",
            params![card.to_string(), id],
        )?;
        Ok(())
    }

    pub fn clear_group_messages(&self, group_id: &str) -> DbResult<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        clear_group_traces(&tx, group_id)?;
        tx.execute("DELETE FROM group_messages WHERE group_id = ?", [group_id])?;
        tx.execute(
            "UPDATE group_members SET session_id = NULL WHERE group_id = ?",
            [group_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn group_message(&self, id: i64) -> Option<GroupMessage> {
        self.c()
            .query_row(
                "SELECT * FROM group_messages WHERE id = ?",
                [id],
                group_message_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The newest `limit` messages up to and including `until`, oldest first.
    pub fn group_messages(&self, group_id: &str, until: i64, limit: i64) -> Vec<GroupMessage> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM (SELECT * FROM group_messages WHERE group_id = ? AND id <= ? AND hidden = 0 AND routine IS NOT 'orbitbot:welcome' ORDER BY id DESC LIMIT ?) ORDER BY id")
            .unwrap();
        s.query_map(params![group_id, until, limit], group_message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Like `group_messages`, without the status questions and answers: what the Orbis and the
    /// round logic see of the discussion.
    pub fn group_dialogue(&self, group_id: &str, until: i64, limit: i64) -> Vec<GroupMessage> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM (SELECT * FROM group_messages WHERE group_id = ? AND id <= ? AND hidden = 0 AND kind IS NULL AND routine IS NOT 'orbitbot:welcome' ORDER BY id DESC LIMIT ?) ORDER BY id")
            .unwrap();
        s.query_map(params![group_id, until, limit], group_message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    // Attachments, usage and global chat search

    pub fn add_attachment(
        &self,
        id: &str,
        bot_id: &str,
        name: &str,
        media_type: &str,
        size: i64,
    ) -> DbResult<Attachment> {
        let created_at = now();
        self.c()
            .execute(
                "INSERT INTO attachments (id, bot_id, name, media_type, size, created_at) VALUES (?, ?, ?, ?, ?, ?)",
                params![id, bot_id, name, media_type, size, created_at],
            )
            ?;
        found(self.attachment(id))
    }

    /// A folder: one attachment of the type `inode/directory` with its number of files.
    pub fn add_folder_attachment(
        &self,
        id: &str,
        bot_id: &str,
        name: &str,
        size: i64,
        files: i64,
    ) -> DbResult<Attachment> {
        self.c().execute(
            "INSERT INTO attachments (id, bot_id, name, media_type, size, files, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![id, bot_id, name, crate::attachments::FOLDER_TYPE, size, files, now()],
        )?;
        found(self.attachment(id))
    }

    /// A card for a file that lies only on the Mac (ADR 43): no bytes on the server.
    pub fn add_mac_attachment(
        &self,
        id: &str,
        bot_id: &str,
        name: &str,
        media_type: &str,
        size: i64,
        mac_path: &str,
    ) -> DbResult<Attachment> {
        self.c().execute(
            "INSERT INTO attachments (id, bot_id, name, media_type, size, mac_path, only_mac, created_at) VALUES (?, ?, ?, ?, ?, ?, 1, ?)",
            params![id, bot_id, name, media_type, size, mac_path, now()],
        )?;
        found(self.attachment(id))
    }

    pub fn set_mac_path(&self, id: &str, mac_path: &str) -> DbResult<()> {
        self.c().execute(
            "UPDATE attachments SET mac_path = ? WHERE id = ?",
            params![mac_path, id],
        )?;
        Ok(())
    }

    pub fn set_message_files(&self, id: i64, files: &[Attachment]) -> DbResult<()> {
        self.c().execute(
            "UPDATE messages SET attachments = ? WHERE id = ?",
            params![serde_json::to_string(files)?, id],
        )?;
        Ok(())
    }

    pub fn set_group_message_files(&self, id: i64, files: &[Attachment]) -> DbResult<()> {
        self.c().execute(
            "UPDATE group_messages SET attachments = ? WHERE id = ?",
            params![serde_json::to_string(files)?, id],
        )?;
        Ok(())
    }

    /// The Orbi's own chat messages after the message `after`.
    pub fn bot_messages_after(&self, bot_id: &str, after: i64) -> Vec<Message> {
        let c = self.c();
        let Ok(mut statement) = c.prepare(
            "SELECT * FROM messages WHERE bot_id = ? AND id > ? AND role = 'bot' ORDER BY id",
        ) else {
            return Vec::new();
        };
        statement
            .query_map(params![bot_id, after], message_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The files the Orbi's own chat bubbles show since `since` (milliseconds).
    pub fn chat_files_of(&self, bot_id: &str, since: i64) -> Vec<Attachment> {
        let c = self.c();
        let Ok(mut statement) = c.prepare(
            "SELECT * FROM messages WHERE bot_id = ? AND role = 'bot' AND created_at >= ? AND attachments != '[]'",
        ) else {
            return Vec::new();
        };
        statement
            .query_map(params![bot_id, since], message_row)
            .map(|rows| {
                rows.filter_map(Result::ok)
                    .flat_map(|m| m.attachments)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The newest message of the chat, hidden check-in wakes aside.
    pub fn last_message_of(&self, bot_id: &str) -> Option<i64> {
        self.c()
            .query_row(
                "SELECT MAX(id) FROM messages WHERE bot_id = ? AND role != 'checkin' AND card_answer = 0",
                [bot_id],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    pub fn last_group_message(&self, group_id: &str) -> Option<i64> {
        self.c()
            .query_row(
                "SELECT MAX(id) FROM group_messages WHERE group_id = ?",
                [group_id],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    /// The group bubbles an Orbi wrote since `since` (milliseconds).
    pub fn group_messages_of(&self, bot_id: &str, since: i64) -> Vec<GroupMessage> {
        let c = self.c();
        let Ok(mut statement) = c.prepare(
            "SELECT * FROM group_messages WHERE sender = ? AND created_at >= ? ORDER BY id",
        ) else {
            return Vec::new();
        };
        statement
            .query_map(params![bot_id, since], group_message_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn attachment(&self, id: &str) -> Option<Attachment> {
        self.c()
            .query_row(
                "SELECT * FROM attachments WHERE id = ?",
                [id],
                attachment_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn attachments(&self, bot_id: &str) -> Vec<Attachment> {
        let c = self.c();
        let mut statement = c
            .prepare("SELECT * FROM attachments WHERE bot_id = ? ORDER BY created_at DESC, id DESC")
            .unwrap();
        statement
            .query_map([bot_id], attachment_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// `attachments` for whoever deletes what is not listed: a row that cannot be read is an error,
    /// never a file that is missing from the list.
    pub fn attachments_read(&self, bot_id: &str) -> DbResult<Vec<Attachment>> {
        let c = self.c();
        let mut statement = c.prepare("SELECT * FROM attachments WHERE bot_id = ?")?;
        let files = statement
            .query_map([bot_id], attachment_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(files)
    }

    /// Every file a message of this group shows, the user's and the members', newest first. A file
    /// shown twice is there once, a deleted one no longer.
    pub fn group_attachments(&self, group_id: &str) -> Vec<Attachment> {
        let c = self.c();
        let mut statement = c
            .prepare(
                "SELECT * FROM attachments WHERE id IN (
                   SELECT json_extract(file.value, '$.id')
                   FROM group_messages m, json_each(m.attachments) file WHERE m.group_id = ?)
                 ORDER BY created_at DESC, id DESC",
            )
            .unwrap();
        statement
            .query_map([group_id], attachment_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// The files of every message in the direct chat of this Orbi since `since` (milliseconds),
    /// user uploads included, but only from the latest message of the user on: what was shown
    /// before the user last wrote may be asked for again.
    pub fn chat_files_since(&self, bot_id: &str, since: i64) -> Vec<Attachment> {
        let c = self.c();
        let mut statement = c
            .prepare(
                "SELECT * FROM messages WHERE bot_id = ?1 AND created_at >= ?2 AND attachments != '[]'
                   AND id >= COALESCE((SELECT MAX(id) FROM messages
                         WHERE bot_id = ?1 AND role = 'user' AND card_answer = 0 AND status_ask = 0), 0)",
            )
            .unwrap();
        statement
            .query_map(params![bot_id, since], message_row)
            .unwrap()
            .filter_map(Result::ok)
            .flat_map(|m| m.attachments)
            .collect()
    }

    #[cfg(test)]
    pub fn set_message_created_at_for_test(&self, id: i64, at: i64) {
        self.c()
            .execute(
                "UPDATE messages SET created_at = ? WHERE id = ?",
                params![at, id],
            )
            .unwrap();
    }

    /// The files of every message of a group (all members) since `since` (milliseconds), from the
    /// latest message of the user on (see `chat_files_since`).
    pub fn group_files_since(&self, group_id: &str, since: i64) -> Vec<Attachment> {
        let c = self.c();
        let mut statement = c
            .prepare(
                "SELECT * FROM group_messages WHERE group_id = ?1 AND created_at >= ?2 AND attachments != '[]'
                   AND id >= COALESCE((SELECT MAX(id) FROM group_messages
                         WHERE group_id = ?1 AND sender IS NULL AND routine IS NULL AND kind IS NULL), 0)",
            )
            .unwrap();
        statement
            .query_map(params![group_id, since], group_message_row)
            .unwrap()
            .filter_map(Result::ok)
            .flat_map(|m| m.attachments)
            .collect()
    }

    /// The files of the user's messages in this group that belong to `bot_id`.
    pub fn user_files_in_group(&self, group_id: &str, bot_id: &str) -> Vec<Attachment> {
        let files: Vec<Attachment> = {
            let c = self.c();
            let mut statement = c
                .prepare(
                    "SELECT * FROM group_messages WHERE group_id = ? AND sender IS NULL AND attachments != '[]' ORDER BY id",
                )
                .unwrap();
            statement
                .query_map([group_id], group_message_row)
                .unwrap()
                .filter_map(Result::ok)
                .flat_map(|m| m.attachments)
                .collect()
        };
        files
            .into_iter()
            .filter_map(|file| self.attachment(&file.id))
            .filter(|file| file.bot_id == bot_id)
            .collect()
    }

    /// Gives attachments (id -> new Orbi) to other Orbis, in every group message that shows them, too.
    pub fn move_attachments(&self, moved: &HashMap<String, String>) -> DbResult<()> {
        if moved.is_empty() {
            return Ok(());
        }
        let mut c = self.c();
        let tx = c.transaction()?;
        for (id, bot) in moved {
            tx.execute(
                "UPDATE attachments SET bot_id = ? WHERE id = ?",
                params![bot, id],
            )?;
        }
        let rows: Vec<(i64, Vec<Attachment>)> = tx
            .prepare("SELECT id, attachments FROM group_messages WHERE attachments != '[]'")?
            .query_map([], |r| Ok((r.get("id")?, attachment_column(r)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (message, mut files) in rows {
            let mut changed = false;
            for file in &mut files {
                if let Some(bot) = moved.get(&file.id) {
                    file.bot_id.clone_from(bot);
                    changed = true;
                }
            }
            if changed {
                tx.execute(
                    "UPDATE group_messages SET attachments = ? WHERE id = ?",
                    params![serde_json::to_string(&files)?, message],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_attachment(&self, id: &str) -> DbResult<Option<Attachment>> {
        let Some(attachment) = self.attachment(id) else {
            return Ok(None);
        };
        self.c()
            .execute("DELETE FROM attachments WHERE id = ?", [id])?;
        Ok(Some(attachment))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_usage_run(
        &self,
        bot_id: &str,
        status: &str,
        harness: &str,
        model: &str,
        started_at: i64,
        duration_ms: i64,
        input_tokens: Option<i64>,
        output_tokens: Option<i64>,
        cost_usd: Option<f64>,
    ) -> DbResult<UsageRun> {
        let c = self.c();
        c.execute(
            "INSERT INTO usage_runs (bot_id, status, harness, model, started_at, duration_ms, input_tokens, output_tokens, cost_usd) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![bot_id, status, harness, model, started_at, duration_ms, input_tokens, output_tokens, cost_usd],
        )
        ?;
        let id = c.last_insert_rowid();
        drop(c);
        self.usage_runs(Some(started_at), Some(started_at))
            .into_iter()
            .find(|run| run.id == id)
            .ok_or_else(|| DbError("the saved row is missing".into()))
    }

    /// An Orbi has worked on this server: a program ran to its end without an error.
    pub fn a_run_worked(&self) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_runs WHERE status IS NOT 'compact' AND (status = 'done' OR output_tokens > 0))",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Start and end of the Orbi's last finished run.
    pub fn last_run(&self, bot_id: &str) -> Option<(i64, i64)> {
        self.conn()
            .query_row(
                "SELECT started_at, started_at + duration_ms FROM usage_runs WHERE bot_id = ? AND status IS NOT 'compact' ORDER BY id DESC LIMIT 1",
                [bot_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
    }

    /// Whether the page of a handoff made since `left` is still in use: nobody answered it yet, or
    /// the card or its answer came after the turn that began at `turn`.
    pub fn handoff_in_use(&self, bot_id: &str, turn: i64, left: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = ?1 AND m.created_at >= ?3
                   AND json_extract(m.card, '$.kind') = 'handoff'
                   AND (json_extract(m.card, '$.picked') IS NULL OR m.created_at >= ?2
                     OR EXISTS (SELECT 1 FROM messages a WHERE a.bot_id = ?1 AND a.reply_to = m.id
                       AND a.card_answer = 1 AND a.created_at >= ?2)))",
                params![bot_id, turn, left],
                |r| r.get(0),
            )
            // Unreadable: nobody loses the page over that.
            .unwrap_or(true)
    }

    /// Whether an unanswered handoff still waits for the user on the Orbi's screen. One the user
    /// went past with a new message counts only when it is younger than `left_since`.
    pub fn waits_on_screen(&self, bot_id: &str, left_since: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = ?1
                   AND json_extract(m.card, '$.kind') = 'handoff' AND json_extract(m.card, '$.picked') IS NULL
                   AND (m.created_at >= ?2 OR NOT EXISTS (SELECT 1 FROM messages u WHERE u.bot_id = ?1
                     AND u.id > m.id AND u.role = 'user' AND u.card_answer = 0 AND u.status_ask = 0)))",
                params![bot_id, left_since],
                |r| r.get(0),
            )
            // Unreadable: nobody loses the page over that.
            .unwrap_or(true)
    }

    /// When the last run of this Orbi ended (ms), if it ever ran.
    pub fn last_run_end(&self, bot_id: &str) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT MAX(started_at + duration_ms) FROM usage_runs WHERE bot_id = ? AND status IS NOT 'compact'",
                [bot_id],
                |r| r.get(0),
            )
            .unwrap_or_default()
    }

    pub fn usage_runs(&self, from: Option<i64>, to: Option<i64>) -> Vec<UsageRun> {
        let c = self.c();
        let mut statement = c
            .prepare(
                "SELECT * FROM usage_runs WHERE (?1 IS NULL OR started_at >= ?1) AND (?2 IS NULL OR started_at <= ?2) ORDER BY started_at DESC, id DESC",
            )
            .unwrap();
        statement
            .query_map(params![from, to], usage_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn search(&self, query: &str, limit: i64) -> Vec<Value> {
        // Every text is read: on a connection of its own, so nothing else waits for it meanwhile.
        let hits = match self.reader() {
            Some(own) => Self::best_hits(&own, query, limit),
            None => Self::best_hits(&self.c(), query, limit),
        };
        hits.report("search the chats")
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(group, id)| {
                if group {
                    let message = self.group_message(id)?;
                    Some(json!({"kind":"message","chatType":"group","chatId":message.group_id,"message":message}))
                } else {
                    let message = self.message(id)?;
                    Some(json!({"kind":"message","chatType":"bot","chatId":message.bot_id,"message":message}))
                }
            })
            .collect()
    }

    /// A second connection to the same file that only reads (WAL: it waits for no writer and no
    /// writer waits for it). `None` for a database in memory.
    pub(crate) fn reader(&self) -> Option<Connection> {
        let path = self.c().path().filter(|path| !path.is_empty())?.to_string();
        let flags =
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let own = Connection::open_with_flags(path, flags).ok()?;
        own.busy_timeout(std::time::Duration::from_secs(5)).ok()?;
        Some(own)
    }

    /// The best `limit` messages for `query`, the best first: whether it is in a group, and its id.
    /// No more than about twice as many are kept while reading, and never their texts.
    fn best_hits(c: &Connection, query: &str, limit: i64) -> DbResult<Vec<(bool, i64)>> {
        let query = query.to_lowercase();
        let limit = usize::try_from(limit).unwrap_or(0);
        // Queries that are not ASCII scan (id, text) only and are ranked with Unicode case
        // folding below.
        let pattern = contains_pattern(&query);
        let rank = |text: &str| {
            let text = text.to_lowercase();
            text.contains(&query).then(|| usize::from(text != query))
        };
        let mut hits: Vec<(usize, i64, bool, i64)> = Vec::new();
        let best = |hits: &mut Vec<(usize, i64, bool, i64)>| {
            // Where the word stands in a text says nothing about how much it matters: a message that
            // is the query itself, then the newest.
            hits.sort_by_key(|hit| (hit.0, std::cmp::Reverse((hit.1, hit.3))));
            hits.truncate(limit);
        };
        for (group, sql) in [
            (
                false,
                "SELECT id, text, created_at FROM messages WHERE role NOT IN ('group', 'wake', 'event', 'checkin') AND card_answer = 0 AND text LIKE ?1 ESCAPE '\\'",
            ),
            (
                true,
                "SELECT id, text, created_at FROM group_messages WHERE hidden = 0 AND routine IS NOT 'orbitbot:welcome' AND text LIKE ?1 ESCAPE '\\'",
            ),
        ] {
            let mut statement = c.prepare(sql)?;
            let mut rows = statement.query([&pattern])?;
            while let Some(row) = rows.next()? {
                let found = row.get_ref(1)?.as_str().ok().and_then(rank);
                if let Some(kind) = found {
                    hits.push((kind, row.get(2)?, group, row.get(0)?));
                }
                if hits.len() >= 2 * limit + 64 {
                    best(&mut hits);
                }
            }
        }
        best(&mut hits);
        Ok(hits
            .into_iter()
            .map(|(_, _, group, id)| (group, id))
            .collect())
    }

    // Approvals

    #[allow(clippy::too_many_arguments)]
    pub fn add_approval(
        &self,
        bot_id: &str,
        reason: &str,
        kind: &str,
        text: &str,
        detail: Option<&str>,
        origin: &str,
        expires_at: Option<i64>,
    ) -> DbResult<Approval> {
        let c = self.c();
        c.execute(
            "INSERT INTO approvals (bot_id, reason, kind, text, detail, origin, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![bot_id, reason, kind, text, detail, origin, expires_at, now()],
        )
        ?;
        let id = c.last_insert_rowid();
        drop(c);
        found(self.approval(id))
    }

    pub fn set_approval_fingerprint(&self, id: i64, fingerprint: &str) -> DbResult<()> {
        self.c().execute(
            "UPDATE approvals SET fingerprint = ? WHERE id = ?",
            params![fingerprint, id],
        )?;
        Ok(())
    }

    pub fn approval_fingerprint(&self, id: i64) -> Option<String> {
        self.c()
            .query_row(
                "SELECT fingerprint FROM approvals WHERE id = ?",
                [id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    pub fn approval(&self, id: i64) -> Option<Approval> {
        self.c()
            .query_row("SELECT * FROM approvals WHERE id = ?", [id], approval_row)
            .optional()
            .ok()
            .flatten()
    }

    /// The approval with this exact kind (`order:<id>`), newest first.
    pub fn approval_by_kind(&self, kind: &str) -> Option<Approval> {
        let id: i64 = self
            .c()
            .query_row(
                "SELECT id FROM approvals WHERE kind = ? ORDER BY id DESC LIMIT 1",
                [kind],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        self.approval(id)
    }

    /// The chat message that shows the card of this approval.
    pub fn approval_card_message(&self, bot_id: &str, id: i64) -> Option<i64> {
        self.c()
            .query_row(
                "SELECT id FROM messages WHERE bot_id = ?1 AND json_extract(card, '$.approvalId') = ?2 ORDER BY id DESC LIMIT 1",
                params![bot_id, id],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn set_approval_message(&self, id: i64, message_id: i64) -> DbResult<()> {
        self.c().execute(
            "UPDATE approvals SET message_id = ? WHERE id = ?",
            params![message_id, id],
        )?;
        Ok(())
    }

    /// Whether the user allowed a card for this reason in a turn they started, after `since`.
    /// A batch card never counts: each of its items covers only its own action (ADR 34).
    pub fn allowed_since(&self, bot_id: &str, reason: &str, since: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM approvals WHERE bot_id = ? AND reason = ? AND status = 'allowed' AND origin = 'user' AND kind <> 'batch' AND created_at > ?)",
                params![bot_id, reason, since],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// The same for a card of exactly this kind.
    pub fn allowed_kind_since(&self, bot_id: &str, kind: &str, since: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM approvals WHERE bot_id = ? AND kind = ? AND status = 'allowed' AND origin = 'user' AND created_at > ?)",
                params![bot_id, kind, since],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Uses up one allowed relay card (D20) of this Orbi for exactly this action: the card then
    /// reads `relay-used:...`, so it covers one call and never a second one.
    pub fn use_relay_grant(&self, bot_id: &str, kind: &str) -> bool {
        self.c()
            .execute(
                "UPDATE approvals SET kind = 'relay-used:' || kind WHERE id = (SELECT id FROM approvals WHERE bot_id = ? AND kind = ? AND status = 'allowed' ORDER BY id LIMIT 1)",
                params![bot_id, kind],
            )
            .is_ok_and(|rows| rows == 1)
    }

    /// The open card this Orbi showed for the handoff `delegation`, also after it answered "blocked".
    pub fn open_relay_card(&self, bot_id: &str, delegation: i64) -> Option<i64> {
        self.c()
            .query_row(
                "SELECT id FROM approvals WHERE bot_id = ?1 AND status = 'pending' AND kind LIKE 'relay:d' || ?2 || ':%' ORDER BY id LIMIT 1",
                params![bot_id, delegation],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether this Orbi has an allowed relay card of exactly this kind (not used up).
    pub fn has_relay_grant(&self, bot_id: &str, kind: &str) -> bool {
        self.c()
            .query_row(
                "SELECT 1 FROM approvals WHERE bot_id = ? AND kind = ? AND status = 'allowed' LIMIT 1",
                params![bot_id, kind],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// The status of the newest approval of this Orbi with exactly this kind.
    /// The status of the Orbi's newest approval card.
    pub fn newest_approval_status(&self, bot_id: &str) -> Option<String> {
        self.c()
            .query_row(
                "SELECT status FROM approvals WHERE bot_id = ? ORDER BY id DESC LIMIT 1",
                [bot_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether an approval was closed in this span.
    pub fn approval_closed_between(&self, bot_id: &str, from: i64, to: i64) -> bool {
        self.c()
            .query_row(
                "SELECT 1 FROM approvals WHERE bot_id = ? AND status = 'closed' AND decided_at BETWEEN ? AND ?",
                params![bot_id, from, to],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn last_approval_status(&self, bot_id: &str, kind: &str) -> Option<String> {
        self.c()
            .query_row(
                "SELECT status FROM approvals WHERE bot_id = ? AND kind = ? ORDER BY id DESC LIMIT 1",
                params![bot_id, kind],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The state of the newest card about a search in all chats that `scope` (one job of another
    /// Orbi) got, whatever the words were.
    pub fn last_chat_search_status(&self, bot_id: &str, scope: &str) -> Option<String> {
        self.c()
            .query_row(
                "SELECT status FROM approvals WHERE bot_id = ?1 AND kind LIKE 'relay:' || ?2 || ':find:%'
                 ORDER BY id DESC LIMIT 1",
                params![bot_id, scope],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Whether a bridge card for exactly this call (its fingerprint) is open, however old it is:
    /// the user may still answer it.
    pub fn app_card_open(&self, bot_id: &str, fingerprint: &str) -> bool {
        self.c()
            .query_row(
                "SELECT 1 FROM approvals WHERE bot_id = ? AND kind = 'app' AND status = 'pending' AND fingerprint = ? LIMIT 1",
                params![bot_id, fingerprint],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Uses up the oldest allowed bridge card of this Orbi for exactly this call (its
    /// fingerprint: two bodies that differ only in a covered value read the same), created since
    /// `since`: the card then reads `app-used`, in the database, so it opens one call for good,
    /// also after a restart and for two calls at once.
    pub fn use_app_card(&self, bot_id: &str, fingerprint: &str, since: i64) -> bool {
        self.c()
            .execute(
                "UPDATE approvals SET kind = 'app-used' WHERE id = (SELECT id FROM approvals WHERE bot_id = ? AND kind = 'app' AND status = 'allowed' AND fingerprint = ? AND created_at >= ? ORDER BY id LIMIT 1)",
                params![bot_id, fingerprint, since],
            )
            .is_ok_and(|rows| rows == 1)
    }

    /// Like `use_app_card`, for a card the user allowed since `since`, however long it was open.
    pub fn use_decided_app_card(&self, bot_id: &str, fingerprint: &str, since: i64) -> bool {
        self.c()
            .execute(
                "UPDATE approvals SET kind = 'app-used' WHERE id = (SELECT id FROM approvals WHERE bot_id = ? AND kind = 'app' AND status = 'allowed' AND fingerprint = ? AND decided_at >= ? ORDER BY id LIMIT 1)",
                params![bot_id, fingerprint, since],
            )
            .is_ok_and(|rows| rows == 1)
    }

    /// Pending approvals, for one Orbi or all.
    pub fn pending_approvals(&self, bot_id: Option<&str>) -> Vec<Approval> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM approvals WHERE status = 'pending' AND (?1 IS NULL OR bot_id = ?1) ORDER BY id")
            .unwrap();
        s.query_map([bot_id], approval_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// Pending approvals whose expiry time has passed.
    pub fn expired_approvals(&self, now: i64) -> Vec<Approval> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM approvals WHERE status = 'pending' AND expires_at IS NOT NULL AND expires_at <= ? ORDER BY id")
            .unwrap();
        s.query_map([now], approval_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    pub fn approval_rules(&self) -> Vec<ApprovalRule> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM approval_rules ORDER BY id")
            .unwrap();
        s.query_map([], |r| {
            Ok(ApprovalRule {
                id: r.get("id")?,
                reason: r.get("reason")?,
                mode: r.get("mode")?,
                bot_id: r.get("bot_id")?,
                contains: r.get("contains")?,
                created_at: r.get("created_at")?,
            })
        })
        .unwrap()
        .filter_map(Result::ok)
        .collect()
    }

    pub fn add_approval_rule(
        &self,
        reason: &str,
        mode: &str,
        bot_id: Option<&str>,
        contains: Option<&str>,
    ) -> DbResult<ApprovalRule> {
        // The same rule twice would only be a second row that does nothing: the existing one
        // comes back instead (same reason, mode and Orbi, the same text with case ignored).
        let same_text = |a: Option<&str>, b: Option<&str>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => a.trim().to_lowercase() == b.trim().to_lowercase(),
            _ => false,
        };
        if let Some(existing) = self.approval_rules().into_iter().find(|rule| {
            rule.reason == reason
                && rule.mode == mode
                && rule.bot_id.as_deref() == bot_id
                && same_text(rule.contains.as_deref(), contains)
        }) {
            return Ok(existing);
        }
        let c = self.c();
        c.execute(
            "INSERT INTO approval_rules (reason, mode, bot_id, contains, created_at) VALUES (?, ?, ?, ?, ?)",
            params![reason, mode, bot_id, contains, now()],
        )
        ?;
        let id = c.last_insert_rowid();
        drop(c);
        self.approval_rules()
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| DbError("the saved row is missing".into()))
    }

    pub fn delete_approval_rule(&self, id: i64) -> DbResult<bool> {
        self.c()
            .execute("DELETE FROM approval_rules WHERE id = ?", [id])
            .map(|rows| rows == 1)
            .map_err(DbError::from)
    }

    /// Moves a pending approval to `status`. False if it was already decided.
    pub fn decide_approval(&self, id: i64, status: &str) -> DbResult<bool> {
        self.c()
            .execute(
                "UPDATE approvals SET status = ?, decided_at = ? WHERE id = ? AND status = 'pending'",
                params![status, now(), id],
            )
            .map(|rows| rows == 1)
            .map_err(DbError::from)
    }

    // Delegations (`botctl ask`, ADR 14)

    /// Creates a delegation together with the asked Orbi's queued `peer` turn and the asker's
    /// `sent` note, in one transaction. A second call with the same idempotency key creates
    /// nothing and returns the existing delegation with `None`; with `join`, so does a call
    /// while the same asker has an open delegation to the same Orbi in the same task (then
    /// the flag is true). Root, lookup and insert share the transaction, so two concurrent
    /// asks never both miss each other.
    pub fn create_delegation(&self, new: &NewDelegation) -> DbResult<(Delegation, NewTurns, bool)> {
        let guard = self.c();
        let c = guard.unchecked_transaction()?;
        if let Some(existing) = c
            .query_row(
                "SELECT * FROM delegations WHERE idempotency_key = ?",
                [new.idempotency_key],
                delegation_row,
            )
            .optional()?
        {
            return Ok((existing, None, false));
        }
        // The first ask of a turn may have committed since the caller looked (see `turn_root`).
        let root = match new.root_id {
            None if new.parent_id.is_none() && new.turn_id != 0 => c
                .query_row(
                    "SELECT root_id FROM delegations WHERE from_bot = ? AND turn_id = ? AND parent_id IS NULL ORDER BY id LIMIT 1",
                    params![new.from_bot, new.turn_id],
                    |r| r.get(0),
                )
                .optional()?,
            root => root,
        };
        let nudge = Self::nudge_turn(&c, new.turn_id)?;
        if new.join
            && let Some(root) = root
            && let Some(open) = c
                .query_row(
                    "SELECT * FROM delegations WHERE from_bot = ? AND to_bot = ? AND root_id = ? AND nudge = ? AND status IN ('queued', 'running') ORDER BY id LIMIT 1",
                    params![new.from_bot, new.to_bot, root, nudge],
                    delegation_row,
                )
                .optional()?
        {
            return Ok((open, None, true));
        }
        c.execute(
            "INSERT INTO delegations (from_bot, to_bot, origin, parent_id, root_id, depth, brief, idempotency_key, turn_id, created_at, deadline, say, nudge) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![new.from_bot, new.to_bot, new.origin, new.parent_id, root.unwrap_or(0), new.depth, new.brief, new.idempotency_key, new.turn_id, now(), new.deadline, new.say, nudge],
        )?;
        let id = c.last_insert_rowid();
        let peer = Self::insert_turn(
            &c,
            new.to_bot,
            "peer",
            new.brief,
            "queued",
            new.from_bot,
            Some(id),
        )?;
        // The note of the asker: in a group turn it belongs to the group, in the same transaction
        // as the delegation (ADR 14), so a retry or a join never writes it twice (D15).
        let group = new
            .origin
            .filter(|g| {
                c.query_row("SELECT 1 FROM groups WHERE id = ?", [g], |_| Ok(()))
                    .optional()
                    .ok()
                    .flatten()
                    .is_some()
            })
            .map(str::to_string);
        let sent = match group {
            Some(group) => {
                let request: Option<i64> = c
                    .query_row(
                        "SELECT json_extract(card, '$.groupMessageId') FROM messages WHERE id = ? AND role = 'group'",
                        [new.turn_id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                let row = Self::next_message_id(&c)?;
                c.execute(
                    "INSERT INTO group_messages (id, group_id, sender, text, kind, delegation_id, request_id, created_at) VALUES (?, ?, ?, ?, 'handoff', ?, ?, ?)",
                    params![row, group, new.from_bot, new.brief, id, request, now()],
                )?;
                SentRow::Group(row)
            }
            None => SentRow::Direct(Self::insert_turn(
                &c,
                new.from_bot,
                "sent",
                new.brief,
                "done",
                new.to_bot,
                Some(id),
            )?),
        };
        c.execute(
            "UPDATE delegations SET message_id = ?1, root_id = CASE WHEN root_id = 0 THEN id ELSE root_id END WHERE id = ?2",
            params![peer, id],
        )?;
        let created = c.query_row(
            "SELECT * FROM delegations WHERE id = ?",
            [id],
            delegation_row,
        )?;
        c.commit()?;
        Ok((created, Some((peer, sent)), false))
    }

    /// The group rows of one delegation (its `handoff` row), oldest first.
    pub fn group_rows_of_delegation(&self, id: i64) -> Vec<GroupMessage> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM group_messages WHERE delegation_id = ? ORDER BY id")
            .unwrap();
        s.query_map([id], group_message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// The `sent`, `peer` and `reply` rows of one delegation (and the asked Orbi's `--here`
    /// bubble, a `bot` row), oldest first.
    pub fn messages_of_delegation(&self, id: i64) -> Vec<Message> {
        let c = self.c();
        let mut s = c
            .prepare("SELECT * FROM messages WHERE delegation_id = ? ORDER BY id")
            .unwrap();
        s.query_map([id], message_row)
            .unwrap()
            .filter_map(Result::ok)
            .collect()
    }

    /// An Orbi held by a provider limit until `deadline` minus the usual time: its open
    /// delegations get that long again, persisted, so neither the sweep nor a restart expires
    /// them while it waits or before its continuation gets a slot.
    pub fn extend_delegations_to(&self, to_bot: &str, deadline: i64) -> DbResult<usize> {
        self.c()
            .execute(
                "UPDATE delegations SET deadline = MAX(COALESCE(deadline, 0), ?1) WHERE to_bot = ?2 AND status IN ('queued', 'running')",
                params![deadline, to_bot],
            )
            .map_err(DbError::from)
    }

    /// Nobody could answer for `ms` (the computer slept): every open delegation gets that long more.
    pub fn shift_delegation_deadlines(&self, ms: i64) -> DbResult<usize> {
        self.c()
            .execute(
                "UPDATE delegations SET deadline = deadline + ?1 WHERE status IN ('queued', 'running') AND deadline IS NOT NULL",
                [ms],
            )
            .map_err(DbError::from)
    }

    pub fn delegation(&self, id: i64) -> Option<Delegation> {
        self.c()
            .query_row(
                "SELECT * FROM delegations WHERE id = ?",
                [id],
                delegation_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn delegation_by_key(&self, key: &str) -> Option<Delegation> {
        self.c()
            .query_row(
                "SELECT * FROM delegations WHERE idempotency_key = ?",
                [key],
                delegation_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The open delegation an Orbi's turn works on.
    pub fn delegation_for_message(&self, message_id: i64) -> Option<Delegation> {
        self.c()
            .query_row(
                "SELECT * FROM delegations WHERE message_id = ? ORDER BY id DESC LIMIT 1",
                [message_id],
                delegation_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The delegation whose answer a `[task done]` turn brings.
    pub fn delegation_for_reply(&self, message_id: i64) -> Option<Delegation> {
        self.c()
            .query_row(
                "SELECT * FROM delegations WHERE reply_message_id = ?",
                [message_id],
                delegation_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    fn delegations_where(&self, filter: &str, values: &[&dyn rusqlite::ToSql]) -> Vec<Delegation> {
        let c = self.c();
        let Ok(mut s) = c.prepare(&format!("SELECT * FROM delegations WHERE {filter}")) else {
            return Vec::new();
        };
        s.query_map(values, delegation_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Every queued or running delegation, oldest first.
    pub fn open_delegations(&self) -> Vec<Delegation> {
        self.delegations_where("status IN ('queued', 'running') ORDER BY id", &[])
    }

    /// Finished delegations whose answer has not reached the asker yet.
    pub fn undelivered_delegations(&self) -> Vec<Delegation> {
        self.delegations_where(
            "status NOT IN ('queued', 'running') AND delivered_at IS NULL ORDER BY id",
            &[],
        )
    }

    /// An Orbi's delegations in both directions, newest first.
    pub fn delegations_of(&self, bot_id: &str, limit: i64) -> Vec<Delegation> {
        self.delegations_where(
            "from_bot = ?1 OR to_bot = ?1 ORDER BY id DESC LIMIT ?2",
            &[&bot_id, &limit],
        )
    }

    /// Every delegation between two Orbis in both directions, oldest first (at most the `limit`
    /// newest): the pair page of the app shows them as one conversation.
    pub fn delegations_between(&self, a: &str, b: &str, limit: i64) -> Vec<Delegation> {
        let mut rows = self.delegations_where(
            "(from_bot = ?1 AND to_bot = ?2) OR (from_bot = ?2 AND to_bot = ?1) ORDER BY id DESC LIMIT ?3",
            &[&a, &b, &limit],
        );
        rows.reverse();
        rows
    }

    /// The files the asked Orbi showed for each of `jobs`, in their order: `(delegation, after)`
    /// takes the rows of that delegation after the message `after`, at most `DELEGATION_FILE_ROWS`,
    /// oldest first, also those that came after its end (a card of the user's Mac, a turn after a late
    /// approval). Only rows linked to the delegation count
    /// (`add_files_message`): what the Orbi showed meanwhile for somebody else, the user's own order
    /// or another handoff, never goes along (2026-12-30: a private table went to another Orbi).
    pub fn delegation_files(&self, jobs: &[(i64, i64)]) -> Vec<Vec<Attachment>> {
        let c = self.c();
        let Ok(mut s) = c.prepare(
            "SELECT attachments FROM messages
              WHERE delegation_id = ?1 AND role = 'bot' AND attachments != '[]' AND id > ?2
              ORDER BY id LIMIT ?3",
        ) else {
            return vec![Vec::new(); jobs.len()];
        };
        jobs.iter()
            .map(|&(id, after)| {
                let limit = DELEGATION_FILE_ROWS as i64;
                s.query_map(params![id, after, limit], |r| r.get::<_, String>(0))
                    .map(|rows| {
                        rows.filter_map(Result::ok)
                            .flat_map(|files| {
                                serde_json::from_str::<Vec<Attachment>>(&files).unwrap_or_default()
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect()
    }

    /// All delegations, newest first (user API and the live test).
    pub fn delegations(&self, limit: i64) -> Vec<Delegation> {
        self.delegations_where("1 ORDER BY id DESC LIMIT ?1", &[&limit])
    }

    /// Open delegations started by one of the given delegations (one level of the tree).
    pub fn open_children(&self, parent: i64) -> Vec<Delegation> {
        self.delegations_where(
            "parent_id = ?1 AND status IN ('queued', 'running') ORDER BY id",
            &[&parent],
        )
    }

    /// Every delegation started by delegation `parent`, in any state.
    pub fn child_delegations(&self, parent: i64) -> Vec<Delegation> {
        self.delegations_where("parent_id = ?1 ORDER BY id", &[&parent])
    }

    /// Whether delegation `parent` still waits for a child: one is open, its answer is not
    /// delivered yet, or the [task done] turn with the answer has not run.
    pub fn children_pending(&self, parent: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM delegations d WHERE d.parent_id = ?1 AND (d.status IN ('queued', 'running') OR d.delivered_at IS NULL OR EXISTS(SELECT 1 FROM messages m WHERE m.id = d.reply_message_id AND m.status IN ('queued', 'running'))))",
                [parent],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
    }

    /// Whether an answer delegation `parent` waits for is already queued or running as a turn.
    pub fn child_answer_queued(&self, parent: i64) -> bool {
        self.c()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM delegations d JOIN messages m ON m.id = d.reply_message_id WHERE d.parent_id = ?1 AND m.status IN ('queued', 'running'))",
                [parent],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
    }

    /// The first turn of each of these delegations (its `peer` row), from one query: a
    /// delegation that went on in later turns still owns what it showed in the first one.
    pub fn first_turns(&self, ids: &[i64]) -> std::collections::HashMap<i64, i64> {
        let c = self.c();
        let Ok(mut s) = c.prepare(
            "SELECT delegation_id, MIN(id) FROM messages WHERE role = 'peer' AND delegation_id IN (SELECT value FROM json_each(?1)) GROUP BY delegation_id",
        ) else {
            return Default::default();
        };
        s.query_map([serde_json::json!(ids).to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    /// The root task of the delegations an Orbi's turn started itself (None before the first).
    pub fn turn_root(&self, from_bot: &str, turn_id: i64) -> Option<i64> {
        if turn_id == 0 {
            return None;
        }
        self.c()
            .query_row(
                "SELECT root_id FROM delegations WHERE from_bot = ? AND turn_id = ? AND parent_id IS NULL ORDER BY id LIMIT 1",
                params![from_bot, turn_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// How often the two Orbis asked each other inside one root task, in either direction.
    pub fn pair_count(&self, root_id: i64, a: &str, b: &str) -> i64 {
        self.c()
            .query_row(
                "SELECT COUNT(*) FROM delegations WHERE root_id = ?1 AND ((from_bot = ?2 AND to_bot = ?3) OR (from_bot = ?3 AND to_bot = ?2))",
                params![root_id, a, b],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }

    /// The only way a delegation changes state: atomic, and only from one of `from`.
    /// False when it was in another state (someone else got there first).
    pub fn move_delegation(
        &self,
        id: i64,
        from: &[&str],
        to: &str,
        reply: Option<&str>,
    ) -> DbResult<bool> {
        let open = DELEGATION_OPEN.contains(&to);
        let list = from
            .iter()
            .map(|s| format!("'{}'", s.replace('\'', "")))
            .collect::<Vec<_>>()
            .join(", ");
        let c = self.c();
        let rows = c.execute(
            &format!(
                "UPDATE delegations SET status = ?1, reply = COALESCE(?2, reply), finished_at = ?3, attempts = attempts + ?4 WHERE id = ?5 AND status IN ({list})"
            ),
            params![
                to,
                reply,
                (!open).then(now),
                i64::from(to == "running"),
                id
            ],
        )?;
        if rows == 1 && !open {
            c.execute("DELETE FROM delegation_notes WHERE delegation_id = ?", [id])?;
        }
        Ok(rows == 1)
    }

    /// Cancels an open delegation and counts it as delivered in the same UPDATE: whoever stopped
    /// it wants no notice, and a turn that ends at this moment must not send one.
    pub fn cancel_delegation(&self, id: i64, reply: &str) -> DbResult<bool> {
        let c = self.c();
        let rows = c.execute(
            "UPDATE delegations SET status = 'cancelled', reply = ?1, finished_at = ?2, delivered_at = ?2 WHERE id = ?3 AND status IN ('queued', 'running')",
            params![reply, now(), id],
        )?;
        if rows == 1 {
            c.execute("DELETE FROM delegation_notes WHERE delegation_id = ?", [id])?;
        }
        Ok(rows == 1)
    }

    /// Expires an open delegation whose deadline has passed, checked in the same UPDATE, so a
    /// deadline a provider limit just pushed (`extend_delegations_to`) is never overtaken.
    pub fn expire_delegation(&self, id: i64, now_ms: i64, reply: &str) -> DbResult<bool> {
        let c = self.c();
        let rows = c.execute(
            "UPDATE delegations SET status = 'expired', reply = COALESCE(?1, reply), finished_at = ?2 WHERE id = ?3 AND status IN ('queued', 'running') AND deadline IS NOT NULL AND deadline <= ?4",
            params![reply, now(), id, now_ms],
        )?;
        if rows == 1 {
            c.execute("DELETE FROM delegation_notes WHERE delegation_id = ?", [id])?;
        }
        Ok(rows == 1)
    }

    pub fn delegation_note(&self, id: i64) -> Option<TaskNote> {
        self.c()
            .query_row(
                "SELECT * FROM delegation_notes WHERE delegation_id = ?",
                [id],
                task_note_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn put_delegation_note(&self, id: i64, note: &TaskNote) -> DbResult<()> {
        self.c().execute(
            "INSERT INTO delegation_notes (delegation_id, goal, done, next, revision, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(delegation_id) DO UPDATE SET goal = ?2, done = ?3, next = ?4, revision = ?5, updated_at = ?6",
            params![id, note.goal, note.done, note.next, note.revision, note.updated_at],
        )?;
        Ok(())
    }

    pub fn clear_delegation_note(&self, id: i64) -> DbResult<()> {
        self.c()
            .execute("DELETE FROM delegation_notes WHERE delegation_id = ?", [id])?;
        Ok(())
    }

    /// Points an open delegation at the turn that now works on it (a continuation).
    pub fn relink_delegation(&self, id: i64, message_id: i64) -> DbResult<()> {
        self.c().execute(
            "UPDATE delegations SET message_id = ?1, status = 'queued' WHERE id = ?2 AND status IN ('queued', 'running')",
            params![message_id, id],
        )?;
        self.c().execute(
            "UPDATE messages SET outside = 1 WHERE id = ?1 AND EXISTS (SELECT 1 FROM delegations d
               JOIN outside_ids o ON o.id = d.turn_id WHERE d.id = ?2)",
            params![message_id, id],
        )?;
        Ok(())
    }

    /// A row that only displays "Nachricht von <Orbi>" (or "Keine Antwort von <Orbi>") in the
    /// asker's chat, at the moment the answer reached the asker: it read the answer itself
    /// (`botctl ask` waited, or `--status`), or the delegation ended while the asker was still in
    /// the turn that asked, so the line sits before the summary that uses it. Status `done`, never
    /// queued; a later `[task done]` turn is its own row. Once per delegation; None while open
    /// and for a silent answer.
    pub fn add_shown_reply(&self, d: &Delegation) -> DbResult<Option<i64>> {
        let reply = d.reply.as_deref().map(str::trim).unwrap_or("");
        let silent = d.status == "answered" && reply.is_empty();
        if d.is_open() || silent || d.reply_message_id.is_some() {
            return Ok(None);
        }
        let guard = self.c();
        let c = guard.unchecked_transaction()?;
        if c.query_row("SELECT 1 FROM bots WHERE id = ?", [&d.from_bot], |_| Ok(()))
            .optional()?
            .is_none()
        {
            return Ok(None);
        }
        let message = Self::insert_turn(
            &c,
            &d.from_bot,
            "reply",
            reply,
            "done",
            &d.to_bot,
            Some(d.id),
        )?;
        // Two callers at once (a `--status` while the answer settles): only the first row stays.
        let linked = c.execute(
            "UPDATE delegations SET reply_message_id = ?1 WHERE id = ?2 AND reply_message_id IS NULL",
            params![message, d.id],
        )?;
        if linked != 1 {
            return Ok(None); // dropping the transaction takes the row back
        }
        c.commit()?;
        Ok(Some(message))
    }

    /// Claims the delivery of a finished delegation and, with `text`, queues the asker's
    /// `[task done]` turn in the same transaction. None = someone else delivered it already
    /// (or it is still open). Some(None) = delivered without a turn (silent, or the asker is gone).
    pub fn deliver_delegation(&self, id: i64, text: Option<&str>) -> DbResult<Option<Option<i64>>> {
        let guard = self.c();
        let c = guard.unchecked_transaction()?;
        let claimed = c.execute(
            "UPDATE delegations SET delivered_at = ?1 WHERE id = ?2 AND delivered_at IS NULL AND status NOT IN ('queued', 'running')",
            params![now(), id],
        )?;
        if claimed != 1 {
            return Ok(None);
        }
        let d = c.query_row(
            "SELECT * FROM delegations WHERE id = ?",
            [id],
            delegation_row,
        )?;
        let asker_exists = c
            .query_row("SELECT 1 FROM bots WHERE id = ?", [&d.from_bot], |_| Ok(()))
            .optional()?
            .is_some();
        let mut turn = None;
        if let (Some(text), true) = (text, asker_exists) {
            let message = Self::insert_turn(
                &c,
                &d.from_bot,
                "reply",
                text,
                "queued",
                &d.to_bot,
                Some(id),
            )?;
            c.execute(
                "UPDATE delegations SET reply_message_id = ?1 WHERE id = ?2",
                params![message, id],
            )?;
            turn = Some(message);
        }
        c.commit()?;
        Ok(Some(turn))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts `Db::search` found, in order.
    fn found_texts(db: &Db, query: &str, limit: i64) -> Vec<String> {
        db.search(query, limit)
            .iter()
            .map(|hit| hit["message"]["text"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn search_takes_percent_and_underscore_literally() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        for text in ["Rabatt 50% heute", "Rabatt 500 heute", "a_b", "axb"] {
            db.add_message(&bot.id, "user", text, None, false, None)
                .unwrap();
        }
        assert_eq!(found_texts(&db, "50%", 10), ["Rabatt 50% heute"]);
        assert_eq!(found_texts(&db, "a_b", 10), ["a_b"]);
        assert_eq!(found_texts(&db, "%", 10), ["Rabatt 50% heute"]);
    }

    /// Reading every chat takes a while: the rest of the server must not wait for it.
    #[test]
    fn a_search_reads_on_a_connection_of_its_own_and_keeps_the_best() {
        let path = crate::runner::test_dir().join("search.sqlite");
        let db = Db::open(&path).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        for n in 0..300 {
            db.add_message(
                &bot.id,
                "user",
                &format!("nr {n} kuchen"),
                None,
                false,
                None,
            )
            .unwrap();
        }
        db.add_message(&bot.id, "user", "kuchen", None, false, None)
            .unwrap();
        let own = db.reader().expect("a file has a second connection");
        assert!(own.execute("DELETE FROM messages", []).is_err());
        let held = db.c(); // somebody writes right now
        let hits = Db::best_hits(&own, "Kuchen", 3).unwrap();
        drop(held);
        let texts: Vec<String> = hits
            .iter()
            .map(|(_, id)| db.message(*id).unwrap().text)
            .collect();
        assert_eq!(texts[0], "kuchen");
        assert!(texts.len() == 3 && texts[1].starts_with("nr "), "{texts:?}");
        assert_eq!(found_texts(&db, "kuchen", 1), ["kuchen"]);
    }

    /// A cleared chat takes the message of a routine run with it. While its chain still works at
    /// another Orbi, the run stays open over a restart; without one it ends.
    #[test]
    fn a_run_without_its_message_stays_open_while_its_chain_works() {
        let path = crate::runner::test_dir().join("chain.sqlite");
        let db = Db::open(&path).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let run = |name: &str| {
            let r = db
                .add_routine(&bot.id, name, "x", RoutinePatch::default())
                .unwrap();
            db.add_routine_run(&r.id, "manual", "queued", Some(999_999))
                .unwrap();
            db.c()
                .execute(
                    "UPDATE routine_runs SET chain = '[]' WHERE routine_id = ?",
                    [&r.id],
                )
                .unwrap();
            r.id
        };
        let (works, over) = (run("Works"), run("Over"));
        db.c()
            .execute(
                "INSERT INTO delegations(from_bot, to_bot, brief, idempotency_key, created_at)
                 SELECT ?1, ?1, 'x', 'chain:' || id || ':0', 1 FROM routine_runs WHERE routine_id = ?2",
                params![bot.id, works],
            )
            .unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert!(db.routine_active(&works));
        assert!(!db.routine_active(&over));
    }

    /// The tidying looks for open cards every 15 seconds: not through every decided one.
    #[test]
    fn open_approvals_are_found_by_an_index() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        for (sql, index) in [
            (
                "SELECT * FROM approvals WHERE status = 'pending' AND expires_at IS NOT NULL AND expires_at <= 1 ORDER BY id",
                "approvals_open",
            ),
            (
                "SELECT status FROM approvals WHERE bot_id = 'b' ORDER BY id DESC LIMIT 1",
                "approvals_bot",
            ),
        ] {
            let plan: String = db
                .c()
                .query_row(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3))
                .unwrap();
            assert!(plan.contains(index), "{plan}");
        }
    }

    #[test]
    fn search_puts_the_newest_first_wherever_the_word_stands() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        for (at, text) in ["Rechnung", "Rechnung vom Mai", "Hier ist die Rechnung"]
            .into_iter()
            .enumerate()
        {
            let id = db
                .add_message(&bot.id, "user", text, None, false, None)
                .unwrap()
                .id;
            db.c()
                .execute(
                    "UPDATE messages SET created_at = ? WHERE id = ?",
                    params![at as i64, id],
                )
                .unwrap();
        }
        assert_eq!(
            found_texts(&db, "rechnung", 10),
            ["Rechnung", "Hier ist die Rechnung", "Rechnung vom Mai"]
        );
        assert_eq!(found_texts(&db, "rechnung", 2).len(), 2);
    }

    #[test]
    fn search_ignores_case_for_umlauts_too() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        db.add_message(&bot.id, "user", "Äpfel und Birnen", None, false, None)
            .unwrap();
        db.add_message(&bot.id, "user", "grüße aus ÖSTERREICH", None, false, None)
            .unwrap();
        assert_eq!(found_texts(&db, "äpfel", 10), ["Äpfel und Birnen"]);
        assert_eq!(found_texts(&db, "Ä", 10), ["Äpfel und Birnen"]);
        assert_eq!(found_texts(&db, "österreich", 10), ["grüße aus ÖSTERREICH"]);
        assert_eq!(found_texts(&db, "ÖSTER", 10), ["grüße aus ÖSTERREICH"]);
    }

    #[test]
    fn chat_search_ignores_case_for_umlauts_like_global_search() {
        // Regression: the chat search used SQLite LIKE, which folds ASCII case only.
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        for text in [
            "Äpfel und Birnen",
            "grüße aus ÖSTERREICH",
            "Hallo Welt",
            "50% off_now",
        ] {
            db.add_message(&bot.id, "user", text, None, false, None)
                .unwrap();
        }
        let texts = |query: &str, limit: i64| -> Vec<String> {
            db.messages_page(&bot.id, None, limit, Some(query))
                .into_iter()
                .map(|message| message.text)
                .collect()
        };
        assert_eq!(texts("äpfel", 10), ["Äpfel und Birnen"]);
        assert_eq!(texts("österreich", 10), ["grüße aus ÖSTERREICH"]);
        assert_eq!(texts("GRÜ", 10), ["grüße aus ÖSTERREICH"]);
        assert_eq!(texts("hallo", 10), ["Hallo Welt"]);
        assert_eq!(texts("0%", 10), ["50% off_now"]);
        assert_eq!(texts("f_n", 10), ["50% off_now"]);
        assert_eq!(texts("%", 10), ["50% off_now"]);
        assert_eq!(texts("_", 10), ["50% off_now"]);
        // The limit counts matches only, newest kept, oldest first.
        assert_eq!(texts("e", 2), ["grüße aus ÖSTERREICH", "Hallo Welt"]);
    }

    #[test]
    fn chat_search_pages_non_ascii_matches_by_limit() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let mut ids = std::collections::HashMap::new();
        for text in [
            "Über A", "eins", "zwei", "drei", "vier", "über B", "fünf", "sechs", "ÜBER C",
        ] {
            let id = db
                .add_message(&bot.id, "user", text, None, false, None)
                .unwrap()
                .id;
            ids.insert(text, id);
        }
        let texts = |before: Option<i64>, limit: i64| -> Vec<String> {
            db.messages_page(&bot.id, before, limit, Some("über"))
                .into_iter()
                .map(|message| message.text)
                .collect()
        };
        assert_eq!(texts(None, 10), ["Über A", "über B", "ÜBER C"]);
        assert_eq!(texts(None, 2), ["über B", "ÜBER C"]);
        assert_eq!(texts(Some(ids["über B"]), 2), ["Über A"]);
        assert_eq!(texts(Some(ids["Über A"]), 2), Vec::<String>::new());
    }

    #[test]
    fn search_ranks_exact_before_start_before_middle_and_newer_first() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let mut ids = Vec::new();
        for text in [
            "im Mittel kuchen",
            "kuchen backen",
            "kuchen",
            "kuchen essen",
        ] {
            ids.push(
                db.add_message(&bot.id, "user", text, None, false, None)
                    .unwrap()
                    .id,
            );
        }
        // "kuchen essen" is the newest of the two start hits.
        for (id, at) in ids.iter().zip([100, 200, 300, 400]) {
            db.c()
                .execute(
                    "UPDATE messages SET created_at = ? WHERE id = ?",
                    params![at, id],
                )
                .unwrap();
        }
        assert_eq!(
            found_texts(&db, "kuchen", 10),
            [
                "kuchen",
                "kuchen essen",
                "kuchen backen",
                "im Mittel kuchen"
            ]
        );
        assert_eq!(found_texts(&db, "kuchen", 2), ["kuchen", "kuchen essen"]);
        assert!(found_texts(&db, "kuchen", 0).is_empty());
    }

    #[test]
    fn finished_checkin_wakes_are_pruned_and_waiting_ones_stay() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        db.add_message(&bot.id, "checkin", "", None, false, Some("done"))
            .unwrap();
        db.add_message(&bot.id, "checkin", "", None, false, Some("queued"))
            .unwrap();
        db.add_message(&bot.id, "user", "hi", None, false, Some("done"))
            .unwrap();
        assert_eq!(db.prune_checkins(i64::MAX).unwrap(), 1);
        let roles: Vec<String> = db
            .messages_page(&bot.id, None, 10, None)
            .into_iter()
            .map(|m| m.role)
            .collect();
        assert_eq!(roles, ["checkin", "user"]);
    }

    #[test]
    fn looks_that_are_over_are_pruned_and_the_others_stay() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let look = json!({"routineCheck": true});
        let add = |text: &str, card: &Value, status: &str| {
            let m = db.add_message(&bot.id, "event", text, Some(card), false, Some(status));
            let m = m.unwrap();
            db.mark_card_answer(m.id).unwrap();
            m.id
        };
        add("vorbei", &look, "done");
        add("wartet", &look, "queued");
        let named = add("genannt", &look, "done");
        add("Verweis", &json!({"continues": named}), "done");
        let r = db
            .add_routine(&bot.id, "R", "Los", RoutinePatch::default())
            .unwrap();
        let listed = db.queue_look(&r, "schedule", &look).unwrap();
        db.finish_routine_turn(listed, "quiet").unwrap();
        assert_eq!(db.prune_looks(0).unwrap(), 0, "too young");
        assert_eq!(db.prune_looks(i64::MAX).unwrap(), 1);
        let left = db.messages_page(&bot.id, None, 10, None);
        let left: Vec<&str> = left.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(left, ["wartet", "genannt", "Verweis", "R"]);
    }

    #[test]
    fn search_skips_internal_messages() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        for role in ["group", "wake", "event", "checkin"] {
            db.add_message(&bot.id, role, &format!("geheim {role}"), None, false, None)
                .unwrap();
        }
        let answer = db
            .add_message(&bot.id, "user", "geheim Kartenantwort", None, false, None)
            .unwrap();
        db.mark_card_answer(answer.id).unwrap();
        db.add_message(&bot.id, "user", "geheim sichtbar", None, false, None)
            .unwrap();
        let group = db
            .save_group(None, Some("Team"), Some(std::slice::from_ref(&bot.id)))
            .unwrap();
        let welcome = db
            .add_group_message(&group, None, "geheim Begrüßung", None)
            .unwrap();
        db.c()
            .execute(
                "UPDATE group_messages SET routine = 'orbitbot:welcome' WHERE id = ?",
                [welcome.id],
            )
            .unwrap();
        db.add_group_message(&group, None, "geheim in der Gruppe", None)
            .unwrap();
        let mut texts = found_texts(&db, "geheim", 10);
        texts.sort();
        assert_eq!(texts, ["geheim in der Gruppe", "geheim sichtbar"]);
        let kinds: Vec<_> = db
            .search("geheim", 10)
            .iter()
            .map(|hit| hit["chatType"].as_str().unwrap().to_string())
            .collect();
        assert!(kinds.contains(&"group".to_string()) && kinds.contains(&"bot".to_string()));
    }

    /// A silent routine hides its line again: the group keeps its old time, so an archive mark stays.
    #[test]
    fn a_hidden_line_does_not_move_a_group() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let group = db
            .save_group(None, Some("Team"), Some(std::slice::from_ref(&bot.id)))
            .unwrap();
        let shown = db.add_group_message(&group, None, "Alt", None).unwrap();
        let line = db
            .add_routine_message(&group, "Paket", "Schau nach")
            .unwrap();
        db.c()
            .execute(
                "UPDATE group_messages SET created_at = 1000 WHERE id = ?",
                [shown.id],
            )
            .unwrap();
        db.c()
            .execute(
                "UPDATE group_messages SET created_at = 2000, hidden = 1 WHERE id = ?",
                [line.id],
            )
            .unwrap();
        assert_eq!(db.group(&group).unwrap().last_message_at, Some(1000));
    }

    #[test]
    fn a_failing_write_is_an_error_and_not_a_panic() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        db.break_inserts("messages");
        let Err(failed) = db.add_message(&bot.id, "user", "x", None, false, None) else {
            panic!("the insert should fail");
        };
        assert!(failed.to_string().contains("disk full"), "{failed}");
        // Other tables still work, and the Orbi's data is untouched.
        db.set_meta("k", "v").unwrap();
        assert_eq!(db.meta("k").as_deref(), Some("v"));
        assert!(db.bot(&bot.id).is_some());
        let api: crate::error::ApiError = failed.into();
        assert_eq!(api.status.as_u16(), 500);
        assert_eq!(api.code, "internal");
    }

    /// A full disk or a locked file while an older version is brought up: the start says so.
    #[test]
    fn a_column_that_cannot_be_added_ends_the_start() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE routines (id TEXT); CREATE TABLE routine_runs (id INTEGER);
             CREATE TABLE messages (id INTEGER); CREATE TABLE group_messages (id INTEGER);
             PRAGMA query_only = ON;",
        )
        .unwrap();
        for migrate in [
            crate::routine::store::migrate,
            crate::chat::store::migrate,
            crate::outside::migrate,
        ] {
            let failed = migrate(&c).unwrap_err().to_string();
            assert!(failed.contains("readonly"), "{failed}");
        }
        c.execute_batch("PRAGMA query_only = OFF;").unwrap();
        crate::routine::store::migrate(&c).unwrap();
        crate::routine::store::migrate(&c).unwrap();
        c.prepare("SELECT report, harness, check_told, chain_root FROM routines, routine_runs")
            .unwrap();
    }

    /// The new column and what old rows get in it come together: after a start that broke off
    /// between them, the next one still does both.
    #[test]
    fn old_rows_get_their_values_also_after_a_start_that_broke_off() {
        let dir = std::env::temp_dir().join(format!("orbitbot-oldrows-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let db = Db::open(&path).unwrap();
        let a = db.create_bot("A", None, "claude", None, None, true);
        let group = db
            .save_group(None, Some("Team"), Some(std::slice::from_ref(&a.id)))
            .unwrap();
        db.add_group_message(&group, Some(&a.id), "Gelesen", None)
            .unwrap();
        db.add_message(&a.id, "user", "Hallo", None, false, None)
            .unwrap();
        let breaks_off = |table: &str| {
            db.c()
                .execute_batch(&format!(
                    "CREATE TRIGGER full_disk BEFORE UPDATE ON {table}
                     BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
                ))
                .unwrap();
            let failed = Db::open(&path).err().expect("the start fails").to_string();
            assert!(failed.contains("disk full"), "{failed}");
            db.c().execute_batch("DROP TRIGGER full_disk;").unwrap();
            Db::open(&path).unwrap()
        };

        // As before `read_up_to`: what is there counts as read.
        db.c()
            .execute_batch("ALTER TABLE groups DROP COLUMN read_up_to;")
            .unwrap();
        assert_eq!(breaks_off("groups").group(&group).unwrap().unread, 0);

        // As before `approval_mode_own`: a mode chosen by hand does not follow the default later.
        db.c()
            .execute_batch(
                "UPDATE bots SET approval_mode = 'ask';
                 ALTER TABLE bots DROP COLUMN approval_mode_own;",
            )
            .unwrap();
        let own: bool = breaks_off("bots")
            .c()
            .query_row("SELECT approval_mode_own FROM bots", [], |r| r.get(0))
            .unwrap();
        assert!(own);

        // As before `outside`: an old message without a sign of it does not come from outside.
        let made: Vec<String> = {
            let c = db.c();
            let mut s = c
                .prepare("SELECT 'DROP ' || type || ' ' || name || ';' FROM sqlite_master WHERE type IN ('trigger', 'view')")
                .unwrap();
            let rows = s.query_map([], |r| r.get(0)).unwrap();
            rows.collect::<rusqlite::Result<_>>().unwrap()
        };
        db.c()
            .execute_batch(&format!(
                "{} ALTER TABLE messages DROP COLUMN outside;",
                made.concat()
            ))
            .unwrap();
        let mark: Option<i64> = breaks_off("messages")
            .c()
            .query_row("SELECT outside FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mark, Some(0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_model_per_member_becomes_the_groups_model_once() {
        let dir = std::env::temp_dir().join(format!("orbitbot-groupmodel-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("db.sqlite");
        let db = Db::open(&path).unwrap();
        let a = db.create_bot("A", None, "claude", None, None, true);
        let group = db
            .save_group(None, Some("Team"), Some(std::slice::from_ref(&a.id)))
            .unwrap();
        db.c()
            .execute_batch(
                "ALTER TABLE group_members ADD COLUMN harness TEXT;
                 ALTER TABLE group_members ADD COLUMN model TEXT;
                 ALTER TABLE group_members ADD COLUMN effort TEXT;
                 UPDATE group_members SET harness = 'codex', model = 'm', session_id = 's';
                 UPDATE groups SET harness = NULL, model = NULL;",
            )
            .unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        let (model, session) = db.group_member(&group, &a.id).unwrap();
        assert_eq!(
            (model.harness.as_str(), model.model.as_deref()),
            ("codex", Some("m"))
        );
        assert!(session.is_none());
        db.set_group_session(&group, &a.id, "codex", Some("new"))
            .unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        let session = db.group_member(&group, &a.id).unwrap().1;
        assert_eq!(session.as_deref(), Some("new"), "only once");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_group_counts_the_messages_of_orbis_the_user_has_not_seen() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let a = db.create_bot("A", None, "claude", None, None, true);
        let b = db.create_bot("B", None, "claude", None, None, false);
        let group = db
            .save_group(None, Some("Team"), Some(&[a.id.clone(), b.id.clone()]))
            .unwrap();
        assert_eq!(db.group(&group).unwrap().unread, 0);
        db.add_group_message(&group, None, "Frage vom Nutzer", None)
            .unwrap();
        assert_eq!(
            db.group(&group).unwrap().unread,
            0,
            "the user's own message is not unread"
        );
        db.add_group_message(&group, Some(&a.id), "Antwort A", None)
            .unwrap();
        db.add_group_message(&group, Some(&b.id), "Antwort B", None)
            .unwrap();
        assert_eq!(db.group(&group).unwrap().unread, 2);
        db.mark_group_read(&group).unwrap();
        assert_eq!(db.group(&group).unwrap().unread, 0);
        db.add_group_message(&group, Some(&a.id), "Noch eine", None)
            .unwrap();
        assert_eq!(db.group(&group).unwrap().unread, 1);
    }

    #[test]
    fn an_orbi_counts_its_messages_the_user_has_not_seen() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("A", None, "claude", None, None, true);
        let mark = |unread| {
            db.update_bot(
                &bot.id,
                BotPatch {
                    unread: Some(unread),
                    ..Default::default()
                },
            )
            .unwrap();
        };
        assert_eq!(db.bot(&bot.id).unwrap().unread, 0);
        mark(true);
        mark(true);
        mark(true);
        assert_eq!(db.bot(&bot.id).unwrap().unread, 3, "one per new message");
        mark(false);
        assert_eq!(db.bot(&bot.id).unwrap().unread, 0, "read clears the count");
        mark(true);
        assert_eq!(db.bot(&bot.id).unwrap().unread, 1);
    }

    #[test]
    fn old_allow_rules_for_risky_reasons_are_removed_once() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        for reason in ["geld", "loeschen", "nachricht", "veroeffentlichen"] {
            db.add_approval_rule(reason, "allow", None, None).unwrap();
            db.add_approval_rule(reason, "ask", None, None).unwrap();
        }
        // These reasons may be always allowed, so their allow rules stay.
        db.add_approval_rule("dauerhaft", "allow", None, None)
            .unwrap();
        db.add_approval_rule("system", "allow", None, None).unwrap();
        db.c()
            .execute(
                "DELETE FROM meta WHERE key = 'risky_allow_rules_removed'",
                [],
            )
            .unwrap();
        db.migrate_risky_allow_rules();
        let rules = db.approval_rules();
        assert_eq!(
            rules.len(),
            6,
            "4 ask rules and the dauerhaft and system allow rules stay"
        );
        assert!(
            rules.iter().all(|rule| rule.mode == "ask"
                || ["dauerhaft", "system"].contains(&rule.reason.as_str()))
        );
        // It runs once: a rule added later (an old client) is not touched by the migration.
        db.add_approval_rule("geld", "allow", None, None).unwrap();
        db.migrate_risky_allow_rules();
        assert_eq!(db.approval_rules().len(), 7);
    }

    #[test]
    fn orbis_on_the_5_5_models_move_to_5_6_once_and_keep_their_session() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let make = |model: &str, harness: &str| {
            let bot = db.create_bot("T", None, harness, Some(model), None, false);
            db.update_bot(
                &bot.id,
                BotPatch {
                    session_id: Some(Some("s1".into())),
                    ..Default::default()
                },
            )
            .unwrap();
            bot.id
        };
        let opus = make("claude-opus-5-5[1m]", "claude");
        let sonnet = make("claude-sonnet-5-5", "claude");
        let fable = make("claude-fable-5-2", "claude");
        let codex = make("claude-sonnet-5-5", "codex");
        db.c()
            .execute("DELETE FROM meta WHERE key = 'models_5_6'", [])
            .unwrap();
        db.migrate_models_5_6();
        let model = |id: &str| db.bot(id).unwrap().model.unwrap();
        assert_eq!(model(&opus), "claude-opus-5-6[1m]");
        assert_eq!(model(&sonnet), "claude-sonnet-5-6");
        assert_eq!(model(&fable), "claude-fable-5-2");
        assert_eq!(
            model(&codex),
            "claude-sonnet-5-5",
            "another program's id stays"
        );
        assert_eq!(db.bot(&opus).unwrap().session_id.as_deref(), Some("s1"));
        // Once: a later choice of 5.5 stays.
        db.update_bot(
            &opus,
            BotPatch {
                model: Some(Some("claude-opus-5-5[1m]".into())),
                ..Default::default()
            },
        )
        .unwrap();
        db.migrate_models_5_6();
        assert_eq!(model(&opus), "claude-opus-5-5[1m]");
    }

    /// Every send looks for its key first: in a long chat, too, that must not read the whole chat.
    #[test]
    fn a_send_finds_its_key_without_reading_the_chat() {
        use crate::mission::ChatRef;
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Ava", None, "claude", None, None, true);
        for (chat, table, of) in [
            (ChatRef::Direct(bot.id.clone()), "messages", "bot_id"),
            (ChatRef::Group("g".into()), "group_messages", "group_id"),
        ] {
            let sql = format!("EXPLAIN QUERY PLAN {}", submission_sql(&chat));
            let c = db.conn();
            let mut plan = c.prepare(&sql).unwrap();
            let steps: Vec<String> = plan
                .query_map(params![chat.id(), "k1"], |r| r.get(3))
                .unwrap()
                .map(Result::unwrap)
                .filter(|step: &String| step.contains(table))
                .collect();
            let by_key = |step: &String| step.contains(&format!("({of}=? AND client_id"));
            assert!(!steps.is_empty() && steps.iter().all(by_key), "{steps:?}");
        }
        let chat = ChatRef::Direct(bot.id.clone());
        let saved = |key: &str| {
            let id = db
                .add_message(&bot.id, "user", "x", None, false, None)
                .unwrap()
                .id;
            db.conn()
                .execute(
                    "UPDATE messages SET client_id=? WHERE id=?",
                    params![key, id],
                )
                .unwrap();
            Some((id, key.to_string()))
        };
        let (old, new, near) = (saved("k1"), saved("k2.f1"), saved("k22.f2"));
        assert_eq!(db.submission(&chat, "k1").unwrap(), old);
        assert_eq!(db.submission(&chat, "k2").unwrap(), new);
        assert_eq!(db.submission(&chat, "k22").unwrap(), near);
        for other in ["k", "k2.f", "k3", "k1.f1"] {
            assert_eq!(db.submission(&chat, other).unwrap(), None, "{other}");
        }
    }

    #[test]
    fn the_same_approval_rule_is_not_added_twice() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let first = db
            .add_approval_rule("dauerhaft", "ask", None, Some("T3-Testwerkzeug"))
            .unwrap();
        let again = db
            .add_approval_rule("dauerhaft", "ask", None, Some(" t3-testwerkzeug "))
            .unwrap();
        assert_eq!(first.id, again.id, "the existing rule comes back");
        assert_eq!(db.approval_rules().len(), 1);
        // Another mode or another text is another rule.
        db.add_approval_rule("dauerhaft", "allow", None, Some("T3-Testwerkzeug"))
            .unwrap();
        db.add_approval_rule("dauerhaft", "ask", None, Some("Gmail"))
            .unwrap();
        db.add_approval_rule("dauerhaft", "ask", None, None)
            .unwrap();
        assert_eq!(db.approval_rules().len(), 4);
    }

    #[test]
    fn the_old_plugin_orbi_list_is_dropped_on_open() {
        let dir =
            std::env::temp_dir().join(format!("orbitbot-plugin-orbis-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("orbitbot.db");
        let db = Db::open(&path).unwrap();
        db.set_meta("plugin_orbis", r#"{"github":["x"]}"#).unwrap();
        db.set_meta("other", "kept").unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.meta("plugin_orbis"), None);
        assert_eq!(db.meta("other").as_deref(), Some("kept"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn orbis_of_a_removed_program_move_to_claude_once() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let old = db.create_bot("Alt", None, "pi", Some("x/y"), Some("high"), false);
        db.c()
            .execute("UPDATE bots SET session_id = 's-1'", [])
            .unwrap();
        db.c()
            .execute("DELETE FROM meta WHERE key = 'harness_removed_pi'", [])
            .unwrap();
        db.migrate_removed_harness("pi");
        let moved = db.bot(&old.id).unwrap();
        assert_eq!(moved.harness, "claude");
        assert!(moved.model.is_none() && moved.effort.is_none() && moved.session_id.is_none());
        let other = db.create_bot("Neu", None, "codex", Some("m"), None, false);
        db.migrate_removed_harness("pi");
        assert_eq!(db.bot(&other.id).unwrap().harness, "codex", "runs once");
    }

    /// Every new Orbi looks different from the ones there: first a colour and a figure of its own, then
    /// still no pair twice.
    #[test]
    fn a_new_orbi_gets_a_look_no_other_has() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        db.create_bot("Orbi", None, "claude", None, None, true); // strobi in pink
        let mut looks = std::collections::HashSet::new();
        for n in 0..40 {
            let bot = db.create_bot(&format!("Orbi {n}"), None, "claude", None, None, false);
            let color = bot.color.expect("a colour of its own");
            assert!(looks.insert((bot.figure, color)), "{n}: a look twice");
            let figures: std::collections::HashSet<_> = looks.iter().map(|l| &l.0).collect();
            let colors: std::collections::HashSet<_> = looks.iter().map(|l| &l.1).collect();
            assert!(colors.len() >= looks.len().min(11), "{n}: a colour twice");
            assert!(figures.len() >= looks.len().min(14), "{n}: a figure twice");
        }
        // What was asked for stays; the other half is still a free one.
        let bot = db
            .create_bot_with_look(
                "Wunsch",
                None,
                "claude",
                None,
                None,
                false,
                Some("citrus"),
                None,
            )
            .unwrap();
        assert_eq!(bot.figure, "citrus");
        assert!(!looks.contains(&(bot.figure, bot.color.unwrap())));
    }

    #[test]
    fn an_orbi_with_an_unknown_figure_gets_the_round_one() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db
            .create_bot_with_look("A", None, "claude", None, None, false, Some("nova"), None)
            .unwrap();
        db.migrate_unknown_figures();
        assert_eq!(db.bot(&bot.id).unwrap().figure, "nova");
        db.c()
            .execute("UPDATE bots SET figure = 'renamed'", [])
            .unwrap();
        db.migrate_unknown_figures();
        assert_eq!(db.bot(&bot.id).unwrap().figure, "rundi");
    }

    #[test]
    fn untouched_citrus_main_orbi_becomes_strobi_once() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db
            .create_bot_with_look("A", None, "claude", None, None, true, Some("citrus"), None)
            .unwrap();
        db.c()
            .execute("DELETE FROM meta WHERE key = 'primary_strobi'", [])
            .unwrap();
        db.migrate_looks();
        assert_eq!(db.bot(&bot.id).unwrap().figure, "strobi");
        db.c()
            .execute("UPDATE bots SET figure = 'citrus'", [])
            .unwrap();
        db.migrate_looks();
        assert_eq!(
            db.bot(&bot.id).unwrap().figure,
            "citrus",
            "a later own choice stays"
        );
    }

    fn new_delegation<'a>(
        from: &'a str,
        to: &'a str,
        brief: &'a str,
        key: &'a str,
    ) -> NewDelegation<'a> {
        NewDelegation {
            from_bot: from,
            to_bot: to,
            origin: None,
            parent_id: None,
            root_id: None,
            depth: 1,
            brief,
            idempotency_key: key,
            turn_id: 5,
            deadline: None,
            say: Some("Ich frage Bea."),
            join: false,
        }
    }

    #[test]
    fn a_new_delegation_links_its_rows_and_keeps_the_sentence() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let (d, created, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Prüf das", "k1"))
            .unwrap();
        let (peer, SentRow::Direct(sent)) = created.unwrap() else {
            panic!("a direct ask writes a direct row");
        };
        assert_eq!(d.say.as_deref(), Some("Ich frage Bea."));
        assert_eq!(db.message(peer).unwrap().delegation_id, Some(d.id));
        assert_eq!(db.message(sent).unwrap().delegation_id, Some(d.id));
        assert_eq!(db.messages_of_delegation(d.id).len(), 2);
        db.deliver_delegation(d.id, Some("x")).unwrap();
        // Not delivered while open: no reply row, and a retry with the same key adds nothing.
        let (again, created, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Prüf das", "k1"))
            .unwrap();
        assert!(created.is_none() && again.id == d.id);
        assert_eq!(db.messages_of_delegation(d.id).len(), 2);
    }

    #[test]
    fn an_answer_the_asker_read_itself_still_gets_a_line_for_the_user_once() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let (d, _, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Wie spät?", "k1"))
            .unwrap();
        db.move_delegation(d.id, &DELEGATION_OPEN, "answered", Some("09:13 Uhr"))
            .unwrap();
        // The asker's `botctl ask` read the answer: claimed without a turn, then the display row.
        assert_eq!(db.deliver_delegation(d.id, None).unwrap(), Some(None));
        let d = db.delegation(d.id).unwrap();
        let row = db.add_shown_reply(&d).unwrap().unwrap();
        let row = db.message(row).unwrap();
        assert_eq!(
            (row.role.as_str(), row.delegation_id),
            ("reply", Some(d.id))
        );
        assert_eq!(row.status.as_deref(), Some("done"));
        // Once: the row is linked now, even for a caller with an old snapshot.
        let stale = d.clone();
        let d = db.delegation(d.id).unwrap();
        assert_eq!(db.add_shown_reply(&d).unwrap(), None);
        assert_eq!(db.add_shown_reply(&stale).unwrap(), None);
        assert_eq!(db.messages_of_delegation(d.id).len(), 3);
    }

    #[test]
    fn an_answer_shown_during_the_askers_turn_comes_before_its_summary_and_its_task_done() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let (open, _, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Ein Tier?", "k1"))
            .unwrap();
        // Open or silent: no line.
        assert_eq!(db.add_shown_reply(&open).unwrap(), None);
        db.move_delegation(open.id, &DELEGATION_OPEN, "answered", Some("Adler"))
            .unwrap();
        // Ended while Ava still works on the turn that asked: the line goes in now ...
        let d = db.delegation(open.id).unwrap();
        let shown = db.add_shown_reply(&d).unwrap().unwrap();
        let summary = db
            .add_message(&ava.id, "bot", "Bea sagt Adler.", None, false, None)
            .unwrap()
            .id;
        // ... and the `[task done]` at the end of the turn is a later row of its own.
        let turn = db
            .deliver_delegation(d.id, Some("Antwort"))
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            shown < summary && summary < turn,
            "{shown} {summary} {turn}"
        );
        assert_eq!(db.message(shown).unwrap().status.as_deref(), Some("done"));
        // A failed one gets its line too (the chat says "Keine Antwort von Bea").
        let (other, _, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Noch eins?", "k2"))
            .unwrap();
        db.move_delegation(other.id, &DELEGATION_OPEN, "failed", Some("Zeitlimit."))
            .unwrap();
        let failed = db.delegation(other.id).unwrap();
        assert!(db.add_shown_reply(&failed).unwrap().is_some());
    }

    #[test]
    fn time_nobody_could_answer_in_moves_only_open_deadlines() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let [open, ended, free] = ["k1", "k2", "k3"].map(|key| {
            let mut new = new_delegation(&ava.id, &bea.id, "Prüf das", key);
            new.deadline = (key != "k3").then_some(1_000);
            db.create_delegation(&new).unwrap().0.id
        });
        db.move_delegation(ended, &DELEGATION_OPEN, "answered", Some("ja"))
            .unwrap();
        assert_eq!(db.shift_delegation_deadlines(500).unwrap(), 1);
        let deadline = |id| db.delegation(id).unwrap().deadline;
        assert_eq!(deadline(open), Some(1_500));
        assert_eq!(deadline(ended), Some(1_000));
        assert_eq!(deadline(free), None);
    }

    #[test]
    fn handoff_links_backfill_once_without_loss() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let (d, created, _) = db
            .create_delegation(&new_delegation(&ava.id, &bea.id, "Prüf das", "k1"))
            .unwrap();
        let (peer, SentRow::Direct(sent)) = created.unwrap() else {
            panic!("a direct ask writes a direct row");
        };
        db.move_delegation(d.id, &DELEGATION_OPEN, "answered", Some("fertig"))
            .unwrap();
        let reply = db
            .deliver_delegation(d.id, Some("fertig"))
            .unwrap()
            .unwrap()
            .unwrap();
        // A continuation re-points the delegation's message_id, and an old row has no link at all.
        let old = db
            .add_message_from(
                &ava.id,
                "sent",
                "Etwas ganz Altes",
                None,
                false,
                None,
                Some(&bea.id),
            )
            .unwrap();
        {
            let c = db.c();
            c.execute("UPDATE messages SET delegation_id = NULL", [])
                .unwrap();
            c.execute("UPDATE delegations SET message_id = ?1", [old.id])
                .unwrap();
            c.execute("DELETE FROM meta WHERE key = 'handoff_links'", [])
                .unwrap();
        }
        let count = |db: &Db| -> i64 {
            db.c()
                .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
                .unwrap()
        };
        let before = count(&db);
        db.migrate_handoff_links().unwrap();
        assert_eq!(count(&db), before);
        for id in [peer, sent, reply] {
            assert_eq!(
                db.message(id).unwrap().delegation_id,
                Some(d.id),
                "message {id}"
            );
        }
        assert_eq!(db.message(old.id).unwrap().delegation_id, None);
        db.c()
            .execute(
                "UPDATE messages SET delegation_id = NULL WHERE id = ?",
                [sent],
            )
            .unwrap();
        db.migrate_handoff_links().unwrap();
        assert_eq!(
            db.message(sent).unwrap().delegation_id,
            None,
            "a second run changes nothing"
        );
    }

    #[test]
    fn handoff_links_backfill_is_indexed_and_fast_on_a_large_database() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        {
            let c = db.c();
            let tx = c.unchecked_transaction().unwrap();
            for i in 0..2000i64 {
                let at = 1_000_000 + i * 10_000;
                tx.execute(
                    "INSERT INTO messages (bot_id, role, text, from_bot, created_at) VALUES (?1, 'sent', ?2, ?3, ?4)",
                    rusqlite::params![ava.id, format!("brief {i}"), bea.id, at],
                )
                .unwrap();
                tx.execute(
                    "INSERT INTO messages (bot_id, role, text, from_bot, created_at) VALUES (?1, 'reply', ?2, ?3, ?4)",
                    rusqlite::params![ava.id, format!("answer {i}"), bea.id, at + 1],
                )
                .unwrap();
                tx.execute(
                    "INSERT INTO delegations (from_bot, to_bot, brief, idempotency_key, reply_message_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, last_insert_rowid(), ?5)",
                    rusqlite::params![ava.id, bea.id, format!("brief {i}"), format!("k{i}"), at],
                )
                .unwrap();
            }
            for i in 0..1000i64 {
                tx.execute(
                    "INSERT INTO messages (bot_id, role, text, created_at) VALUES (?1, 'bot', 'x', ?2)",
                    rusqlite::params![ava.id, i],
                )
                .unwrap();
            }
            tx.execute("DELETE FROM meta WHERE key = 'handoff_links'", [])
                .unwrap();
            tx.commit().unwrap();
        }
        // The lookups use an index instead of scanning `delegations` once per message.
        for sql in [
            "SELECT d.id FROM delegations d WHERE d.from_bot = 'a' AND d.to_bot = 'b' AND ABS(d.created_at - 5) < 5000",
            "SELECT d.id FROM delegations d WHERE d.reply_message_id = 7",
        ] {
            let plan: Vec<String> = db
                .c()
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(
                plan.iter()
                    .any(|line| line.contains("USING INDEX")
                        || line.contains("USING COVERING INDEX")),
                "{sql}: {plan:?}"
            );
        }
        db.migrate_handoff_links().unwrap();
        let linked: i64 = db
            .c()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE delegation_id IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(linked, 4000);
    }

    /// A file named `name` of the Orbi `bot`.
    fn file_of(bot: &str, name: &str) -> Attachment {
        Attachment {
            id: name.into(),
            bot_id: bot.into(),
            name: name.into(),
            media_type: "text/plain".into(),
            size: 1,
            files: None,
            created_at: 0,
            mac_path: None,
            only_on_mac: false,
        }
    }

    /// Ava asks Bea; the delegation and the message of Bea's turn.
    fn job_for(db: &Db, ava: &Bot, bea: &Bot, key: &str) -> (i64, i64) {
        let (d, _, _) = db
            .create_delegation(&NewDelegation {
                from_bot: &ava.id,
                to_bot: &bea.id,
                origin: None,
                parent_id: None,
                root_id: None,
                depth: 1,
                brief: key,
                idempotency_key: key,
                turn_id: 1,
                deadline: None,
                say: None,
                join: false,
            })
            .unwrap();
        (d.id, d.message_id.unwrap())
    }

    #[test]
    fn delegation_files_are_only_those_of_that_job() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let at = |id: i64, ms: i64| db.set_message_created_at_for_test(id, ms);
        let show = |name: &str, ms: i64, job: Option<i64>, request: Option<i64>| {
            let files = [file_of(&bea.id, name)];
            let row = db.add_files_message(&bea.id, "", &files, job, request);
            at(row.unwrap().id, ms);
        };
        let ask = |text: &str| {
            db.add_message(&bea.id, "user", text, None, false, Some("done"))
                .unwrap()
                .id
        };
        // The user's own order still runs while Ava's jobs wait in the queue (B006 and B016).
        let excel = ask("mach excel draus");
        let (page, page_turn) = job_for(&db, &ava, &bea, "Tafel-Seite");
        let (second, second_turn) = job_for(&db, &ava, &bea, "Noch ein Bau");
        let final_row = db
            .add_request_message(
                &bea.id,
                "Deine Tabelle",
                &[file_of(&bea.id, "pflanzen.xlsx")],
                excel,
                "final",
            )
            .unwrap();
        at(final_row.id, 1000);
        show("nachzuegler.csv", 1010, None, Some(excel));
        show("minutentopf.html", 1100, Some(page), None);
        show("vom-mac.pdf", 1150, None, None);
        show("zweiter.html", 1200, Some(second), None);
        // A turn that goes on with the same job.
        show("minutentopf-2.html", 1300, Some(page), None);
        let lists = |jobs: &[(i64, i64)]| -> Vec<Vec<String>> {
            db.delegation_files(jobs)
                .iter()
                .map(|files| files.iter().map(|f| f.name.clone()).collect())
                .collect()
        };
        assert_eq!(
            lists(&[(page, page_turn), (second, second_turn),]),
            [
                vec!["minutentopf.html", "minutentopf-2.html"],
                vec!["zweiter.html"],
            ]
        );
        // What went out before the turn that goes on is not told twice.
        let later = db.last_id();
        assert_eq!(lists(&[(page, later)]), [Vec::<String>::new()]);
        assert!(lists(&[]).is_empty());
        // Of a job with very many files the oldest rows count, whatever others show in between.
        let (busy, busy_turn) = job_for(&db, &ava, &bea, "Viele Bilder");
        for n in 0..DELEGATION_FILE_ROWS + 5 {
            show(&format!("fremd{n}.png"), 5000 + n as i64, None, Some(excel));
            show(&format!("bild{n}.png"), 5000 + n as i64, Some(busy), None);
        }
        let names = lists(&[(busy, busy_turn)]).remove(0);
        assert_eq!(names.len(), DELEGATION_FILE_ROWS);
        assert_eq!(names[0], "bild0.png");
        assert!(names.iter().all(|n| n.starts_with("bild")));
    }

    #[test]
    fn files_from_before_the_link_go_to_their_job_only_when_it_is_clear() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let ava = db.create_bot("Ava", None, "claude", None, None, true);
        let bea = db.create_bot("Bea", None, "claude", None, None, false);
        let old = |name: &str| {
            let files = [file_of(&bea.id, name)];
            db.add_files_message(&bea.id, "", &files, None, None)
                .unwrap()
                .id
        };
        let job = |id: i64| db.message(id).unwrap().delegation_id;
        let before = old("vorher.txt");
        let (first, _) = job_for(&db, &ava, &bea, "eins");
        let clear = old("eins.txt");
        let own = db
            .add_request_message(
                &bea.id,
                "Hier",
                &[file_of(&bea.id, "privat.txt")],
                1,
                "final",
            )
            .unwrap()
            .id;
        let _ = job_for(&db, &ava, &bea, "zwei");
        let unclear = old("eins-oder-zwei.txt");
        db.c()
            .execute("DELETE FROM meta WHERE key = 'handoff_files'", [])
            .unwrap();
        db.migrate_handoff_files().unwrap();
        assert_eq!(job(clear), Some(first));
        assert_eq!([job(before), job(own), job(unclear)], [None; 3]);
        // Only once: from now on every row says itself what it belongs to.
        let later = old("spaeter.txt");
        db.migrate_handoff_files().unwrap();
        assert_eq!(job(later), None);
    }

    #[test]
    fn colliding_direct_and_group_ids_are_renumbered_once() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        {
            let c = db.c();
            c.execute(
                "INSERT INTO groups (id, name, created_at) VALUES ('g', 'G', 0)",
                [],
            )
            .unwrap();
            // The old schema numbered both tables separately.
            c.execute("INSERT INTO messages (id, bot_id, role, text, created_at) VALUES (1, ?, 'user', 'a', 0)", [&bot.id]).unwrap();
            c.execute("INSERT INTO messages (id, bot_id, role, text, card, created_at) VALUES (2, ?, 'group', 'b', '{\"groupMessageId\":1}', 0)", [&bot.id]).unwrap();
            c.execute("INSERT INTO group_messages (id, group_id, text, created_at) VALUES (1, 'g', 'x', 0)", []).unwrap();
            c.execute("INSERT INTO group_messages (id, group_id, text, reply_to, created_at) VALUES (2, 'g', 'y', 1, 0)", []).unwrap();
            c.execute("INSERT INTO group_messages (id, group_id, text, created_at) VALUES (3, 'g', 'newest', 0)", []).unwrap();
        }
        db.migrate_message_ids().unwrap();
        let groups = db.group_messages("g", i64::MAX, 10);
        let ids: Vec<i64> = groups.iter().map(|m| m.id).collect();
        assert_eq!(ids, [4, 5, 6]);
        assert_eq!(groups[1].reply_to, Some(4));
        assert_eq!(groups[2].text, "newest");
        assert_eq!(db.message(2).unwrap().card.unwrap()["groupMessageId"], 4);
        db.migrate_message_ids().unwrap();
        assert_eq!(
            db.group_messages("g", i64::MAX, 10)[0].id,
            4,
            "second start changes nothing"
        );
        let next = db
            .add_message(&bot.id, "user", "c", None, false, None)
            .unwrap();
        let group = db.add_group_message("g", None, "z", None).unwrap();
        assert_eq!((next.id, group.id), (7, 8));
    }

    #[test]
    fn message_ids_are_never_reused_after_clear_and_restart() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let first = db
            .add_message(&bot.id, "user", "a", None, false, None)
            .unwrap();
        let second = db
            .add_message(&bot.id, "user", "b", None, false, None)
            .unwrap();
        db.clear_messages(&bot.id).unwrap();
        // A restart runs the id migration again with empty tables.
        db.migrate_message_ids().unwrap();
        let next = db
            .add_message(&bot.id, "user", "c", None, false, None)
            .unwrap();
        assert!(next.id > second.id && second.id > first.id, "{}", next.id);
    }

    #[test]
    fn approval_is_decided_once_and_expires_by_age() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let a = db
            .add_approval(
                &bot.id,
                "geld",
                "approve",
                "Buy a domain",
                None,
                "background",
                Some(now() + 1000),
            )
            .unwrap();
        assert_eq!(a.status, "pending");
        assert_eq!(db.pending_approvals(None).len(), 1);
        assert!(db.expired_approvals(a.created_at).is_empty());
        assert_eq!(db.expired_approvals(a.created_at + 1000).len(), 1);
        let user = db
            .add_approval(&bot.id, "geld", "approve", "x", None, "user", None)
            .unwrap();
        assert!(
            db.expired_approvals(i64::MAX)
                .iter()
                .all(|x| x.id != user.id)
        );
        assert!(db.decide_approval(user.id, "closed").unwrap());

        assert!(db.decide_approval(a.id, "allowed").unwrap());
        assert!(
            !db.decide_approval(a.id, "denied").unwrap(),
            "a decision is final"
        );
        let a = db.approval(a.id).unwrap();
        assert_eq!(a.status, "allowed");
        assert!(a.decided_at.is_some());
        assert!(db.pending_approvals(None).is_empty());
    }

    #[test]
    fn a_bridge_card_opens_one_call_and_stays_used() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let card = db
            .add_approval(
                &bot.id,
                "löschen",
                "app",
                "Skill löschen",
                Some("{}"),
                "user",
                None,
            )
            .unwrap();
        assert!(!db.app_card_open(&bot.id, "a"), "nobody knows for what");
        db.set_approval_fingerprint(card.id, "a").unwrap();
        assert!(db.app_card_open(&bot.id, "a") && !db.app_card_open(&bot.id, "b"));
        assert!(!db.use_app_card(&bot.id, "a", 0));
        assert!(db.decide_approval(card.id, "allowed").unwrap());
        // The same words for another call.
        assert!(!db.use_app_card(&bot.id, "b", 0));
        assert!(db.use_app_card(&bot.id, "a", 0));
        // Used for good: the database says so, no memory of the process is needed.
        assert!(!db.use_app_card(&bot.id, "a", 0));
        assert!(!db.app_card_open(&bot.id, "a"));
    }

    #[test]
    fn a_bridge_card_older_than_since_is_not_used() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let add = || {
            let c = db
                .add_approval(&bot.id, "x", "app", "Skill löschen", None, "user", None)
                .unwrap();
            db.set_approval_fingerprint(c.id, "a").unwrap();
            db.decide_approval(c.id, "allowed").unwrap();
            c.id
        };
        let old = add();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let since = now();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let new = add();
        assert!(db.use_app_card(&bot.id, "a", since));
        assert_eq!(db.approval(new).unwrap().kind, "app-used");
        assert_eq!(db.approval(old).unwrap().kind, "app");
        // The older one is out of reach for `since`, but not for an earlier start.
        assert!(!db.use_app_card(&bot.id, "a", since));
        assert!(db.use_app_card(&bot.id, "a", 0));
    }

    #[test]
    fn primary_moves_and_versions_guard_updates() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let a = db.create_bot("A", None, "claude", None, None, true);
        let b = db.create_bot("B", None, "claude", None, None, false);
        db.set_primary(&b.id, true).unwrap();
        assert!(!db.bot(&a.id).unwrap().primary && db.bot(&b.id).unwrap().primary);
        db.set_primary(&b.id, false).unwrap();
        assert!(db.bots().iter().all(|x| !x.primary));
        let v = db.bot(&a.id).unwrap().version;
        let rename = || BotPatch {
            name: Some("A2".into()),
            ..Default::default()
        };
        assert!(db.update_bot_if(&a.id, rename(), Some(v)).unwrap());
        assert!(
            !db.update_bot_if(&a.id, rename(), Some(v)).unwrap(),
            "stale version"
        );
        assert_eq!(db.bot(&a.id).unwrap().version, v + 1);
    }

    #[test]
    fn status_questions_are_no_order_and_no_group_dialogue() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        let order = db
            .add_message(&bot.id, "user", "kauf die Domain", None, false, None)
            .unwrap();
        let ask = db.add_status_ask(&bot.id, "Stand?").unwrap();
        let answer = db.add_status_answer(&bot.id, "Läuft.", ask.id).unwrap();
        assert!(ask.status_ask && ask.role == "user" && !order.status_ask);
        assert_eq!(
            (answer.role.as_str(), answer.reply_to),
            ("status", Some(ask.id))
        );
        assert_eq!(db.last_message(&bot.id, "user").unwrap().id, order.id);
        assert_eq!(
            db.last_message(&bot.id, "user,status").unwrap().id,
            answer.id
        );
        assert_eq!(db.last_shown_message(&bot.id, "user").unwrap().id, order.id);
        assert!(!db.only_card_answers(&bot.id, ask.id));
        let members = [bot.id.clone()];
        let group = db.save_group(None, Some("Team"), Some(&members)).unwrap();
        let root = db.add_group_message(&group, None, "Los", None).unwrap();
        let q = db
            .add_group_status(&group, "status_ask", "Stand?", None, None)
            .unwrap();
        let a = db
            .add_group_status(&group, "status_answer", "Läuft.", Some(q.id), None)
            .unwrap();
        let all: Vec<i64> = db
            .group_messages(&group, i64::MAX, 10)
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(all, [root.id, q.id, a.id]);
        let talk: Vec<i64> = db
            .group_dialogue(&group, i64::MAX, 10)
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(talk, [root.id]);
        // An old database gets the columns, and its rows read as plain messages.
        assert!(!db.message(order.id).unwrap().status_ask);
        assert_eq!(db.group_message(root.id).unwrap().kind, None);
    }

    #[test]
    fn last_message_filters_roles() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        db.add_message(&bot.id, "user", "kauf die Domain", None, false, None)
            .unwrap();
        db.add_message(&bot.id, "bot", "ok", None, false, None)
            .unwrap();
        assert_eq!(
            db.last_message(&bot.id, "user").unwrap().text,
            "kauf die Domain"
        );
        assert_eq!(db.last_message(&bot.id, "user,bot").unwrap().text, "ok");
        assert!(db.last_message(&bot.id, "use").is_none());
    }
}
