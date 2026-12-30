//! The batch approval card (ADR 34): several actions, each allowed on its own and each usable
//! once, for exactly the action the server saw. This module holds what is stored and decided; the
//! routes, the cards and the wake-up of the Orbi are wired around it.

use crate::approvals::{
    BODY_KEYS, NotExact, Risk, RiskReason, SUBJECT_KEYS, exact_command, hidden_char,
    reasons_within, risk_reasons,
};
use crate::db::{Db, DbError, DbResult, now};
use hmac::{Hmac, Mac};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha1::Sha1;

/// At most this many actions on one card.
pub const MAX_ITEMS: usize = 10;
/// At most this many characters of one action, and of one reason: the card shows all of it.
pub const MAX_CHARS: usize = 4000;
/// An allowed item stays usable this long after the decision, so a night run gets through.
pub const VALID_MS: i64 = 12 * 60 * 60 * 1000;

const KEY: &str = "batch_digest_key";
/// A plugin target longer than this cannot be read in the card's line.
const MAX_TARGET: usize = 400;

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS approval_batches (
           approval_id INTEGER PRIMARY KEY REFERENCES approvals(id) ON DELETE CASCADE,
           order_id INTEGER,
           turn INTEGER NOT NULL,
           event_message_id INTEGER,
           list_digest TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS approval_items (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           approval_id INTEGER NOT NULL REFERENCES approvals(id) ON DELETE CASCADE,
           position INTEGER NOT NULL,
           action TEXT NOT NULL,
           digest TEXT NOT NULL,
           reason TEXT NOT NULL,
           reasons TEXT NOT NULL,
           overwrite INTEGER NOT NULL DEFAULT 0,
           rule INTEGER NOT NULL DEFAULT 0,
           text TEXT NOT NULL,
           detail TEXT NOT NULL,
           why TEXT,
           status TEXT NOT NULL DEFAULT 'pending',
           waived_by TEXT,
           decided_at INTEGER,
           used_at INTEGER,
           folder TEXT,
           account TEXT,
           sentence TEXT
         );
         CREATE INDEX IF NOT EXISTS approval_items_digest ON approval_items(digest);
         CREATE INDEX IF NOT EXISTS approval_items_approval ON approval_items(approval_id);",
    )?;
    // A table made before these fields existed.
    for column in ["folder TEXT", "account TEXT", "sentence TEXT"] {
        crate::db::add_column(c, "approval_items", column)?;
    }
    Ok(())
}

/// The files a shell item sends along.
#[derive(Debug, Clone, PartialEq)]
pub struct Files {
    pub names: String,
    /// What stands in them, as on the card of a single command.
    pub shown: String,
    /// Name and digest of each, as they were when the card came.
    pub digests: Value,
}

/// One action exactly as a route will run it. What the card says about it comes from here and
/// from the server's own risk check, never from a description of the Orbi.
pub enum Action<'a> {
    /// A command on the user's Mac.
    Mac {
        command: &'a str,
        cwd: Option<&'a str>,
    },
    /// A shell command in the Orbi's computer.
    Shell {
        command: &'a str,
        cwd: Option<&'a str>,
    },
    /// A file copied to this path on the Mac.
    /// A shell command that sends files along: the row names them and shows what stands in them.
    Upload {
        command: &'a str,
        cwd: Option<&'a str>,
        files: &'a Files,
    },
    Push {
        path: &'a str,
    },
    Plugin {
        tool: &'a str,
        account: Option<&'a str>,
        arguments: &'a Value,
    },
    /// The finished draft of the server (`outbound::Draft`), `delivery` included.
    Send {
        draft: &'a Value,
    },
    /// A step with no call of its own; the text is the Orbi's.
    Approve {
        reason: RiskReason,
        text: &'a str,
    },
}

impl Action<'_> {
    /// The action as the routes hand it to a card, and whether it runs on the user's Mac.
    fn acted(&self) -> (Value, bool) {
        match self {
            Action::Mac { command, cwd } => (
                json!({"mac": "run", "command": bare(command), "cwd": cwd}),
                true,
            ),
            Action::Shell { command, cwd } | Action::Upload { command, cwd, .. } => {
                (json!({"command": bare(command), "cwd": cwd}), false)
            }
            Action::Push { path } => (json!({"push": path}), true),
            Action::Plugin {
                tool, arguments, ..
            } => (json!({"plugin": tool, "arguments": arguments}), false),
            Action::Approve { text, .. } => (json!({"approve": text}), false),
            _ => (Value::Null, false),
        }
    }
}

/// Outer whitespace and a leading `# warum:` / `# why:` line say nothing about what runs.
pub(crate) fn bare(command: &str) -> &str {
    // Only what a shell takes as a gap: a hard space is part of a file's name.
    let command = command.trim_matches([' ', '\t', '\n']);
    if command.starts_with("# warum:") || command.starts_with("# why:") {
        command
            .split_once('\n')
            .map_or("", |(_, rest)| rest.trim_matches([' ', '\t', '\n']))
    } else {
        command
    }
}

/// JSON with the keys of every object in order, so the same arguments give the same digest.
fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .iter()
                .map(|key| format!("{}:{}", json!(key), canonical(&map[key.as_str()])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(values) => {
            let values: Vec<String> = values.iter().map(canonical).collect();
            format!("[{}]", values.join(","))
        }
        other => other.to_string(),
    }
}

/// A path with characters nobody sees, or a space that is not the plain one.
fn odd_path(path: &str) -> bool {
    hidden_char(path, false) || path.contains(|c: char| c.is_whitespace() && c != ' ')
}

/// Emoji joiners are fine in a subject or a text, nowhere in an address or an id.
fn hidden_json(value: &Value, prose: bool) -> bool {
    match value {
        Value::String(text) => hidden_char(text, prose),
        Value::Array(values) => values.iter().any(|value| hidden_json(value, prose)),
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| hidden_char(key, false) || hidden_json(value, prose_key(key))),
        _ => false,
    }
}

/// `markdown_text` and `messageBody` are the same kind of argument.
fn plain_key(key: &str) -> String {
    key.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn prose_key(key: &str) -> bool {
    let key = plain_key(key);
    SUBJECT_KEYS.contains(&key.as_str()) || BODY_KEYS.contains(&key.as_str())
}

/// `GITHUB_DELETE_A_REPOSITORY` as words: "Github delete a repository".
fn tool_words(tool: &str) -> String {
    let words = tool
        .trim_start_matches("mcp__")
        .split(['_', ':'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What a plugin call acts on: every argument but its texts. `None` when that names nothing,
/// or cannot be said in one line.
fn plugin_target(arguments: &Value) -> Option<String> {
    let plain = |value: &Value| match value {
        Value::String(text) => Some(text.split_whitespace().collect::<Vec<_>>().join(" ")),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    };
    let mut parts = Vec::new();
    let mut named = false;
    for (key, value) in arguments.as_object()? {
        if BODY_KEYS.contains(&plain_key(key).as_str()) || value.is_null() {
            continue;
        }
        let said = match value {
            Value::Array(values) if values.is_empty() => continue,
            Value::Array(values) => values
                .iter()
                .map(plain)
                .collect::<Option<Vec<_>>>()?
                .join(", "),
            other => plain(other)?,
        };
        if said.is_empty() {
            continue;
        }
        // A flag alone ("force: true") says nothing about what is hit.
        named |= !value.is_boolean() && !SUBJECT_KEYS.contains(&plain_key(key).as_str());
        parts.push(format!("{key}: {said}"));
    }
    let line = parts.join(", ");
    (named && line.chars().count() <= MAX_TARGET).then_some(line)
}

impl<'a> Action<'a> {
    pub fn shell(command: &'a str, cwd: Option<&'a str>, files: Option<&'a Files>) -> Self {
        match files {
            Some(files) => Action::Upload {
                command,
                cwd,
                files,
            },
            None => Action::Shell { command, cwd },
        }
    }
}

impl Action<'_> {
    pub fn kind(&self) -> &'static str {
        match self {
            Action::Mac { .. } => "mac",
            Action::Shell { .. } | Action::Upload { .. } => "shell",
            Action::Push { .. } => "push",
            Action::Plugin { .. } => "plugin",
            Action::Send { .. } => "send",
            Action::Approve { .. } => "approve",
        }
    }

    /// What the digest covers, with the type in front.
    fn content(&self) -> Value {
        let cwd = |cwd: &Option<&str>| cwd.filter(|c| !c.is_empty()).map(str::to_owned);
        match self {
            Action::Mac { command, cwd: at } | Action::Shell { command, cwd: at } => {
                json!([self.kind(), bare(command), cwd(at)])
            }
            // A file that changed after the yes is another action.
            Action::Upload {
                command,
                cwd: at,
                files,
            } => json!([self.kind(), bare(command), cwd(at), files.digests]),
            Action::Push { path } => json!([self.kind(), path]),
            Action::Plugin {
                tool,
                account,
                arguments,
            } => json!([self.kind(), tool, account, arguments]),
            Action::Send { draft } => json!([self.kind(), draft]),
            Action::Approve { reason, text } => json!([self.kind(), reason.as_str(), text]),
        }
    }

    /// The folder it runs in or writes to, when what it names may be relative: a field of its
    /// own on the card, never part of the command's text. Without one a Mac call starts at home.
    fn folder(&self) -> Option<String> {
        let named = |cwd: &Option<&str>| cwd.filter(|c| !c.is_empty()).map(str::to_owned);
        match self {
            Action::Mac { cwd, .. } => named(cwd).or_else(|| Some("~".into())),
            Action::Shell { cwd, .. } | Action::Upload { cwd, .. } => named(cwd),
            Action::Push { path } => (!path.starts_with(['/', '~'])).then(|| "~".into()),
            _ => None,
        }
    }

    /// The line the card shows: from the server, naming everything that counts. `said` is the
    /// risk check's own text.
    fn line(&self, risk: &Risk, said: &str) -> Result<String, BatchError> {
        Ok(match self {
            Action::Send { draft } => {
                send_line(draft, risk_reasons(risk).contains(&RiskReason::Publish))
            }
            Action::Plugin {
                tool, arguments, ..
            } => {
                let target = plugin_target(arguments).ok_or(BatchError::Alone)?;
                format!("{said}: {} ({target})", tool_words(tool))
            }
            Action::Upload { files, .. } => format!("{said} (Datei: {})", files.names),
            _ => said.to_owned(),
        })
    }

    /// The whole action as the card shows it under "Details".
    fn detail(&self) -> String {
        match self {
            Action::Mac { command, .. } | Action::Shell { command, .. } => {
                command.trim().to_owned()
            }
            Action::Upload { command, files, .. } => {
                format!("{}\n\n{}", command.trim(), files.shown)
            }
            Action::Push { path } => (*path).to_owned(),
            Action::Plugin {
                tool, arguments, ..
            } => {
                let arguments = serde_json::to_string_pretty(arguments).unwrap_or_default();
                format!("{tool}\n{arguments}")
            }
            Action::Send { draft } => send_detail(draft),
            Action::Approve { text, .. } => (*text).to_owned(),
        }
    }

    /// Refuses what a card could not show or bind exactly.
    pub fn check(&self, risk: &Risk) -> Result<(), BatchError> {
        let Risk::Ask { kind, .. } = risk else {
            return Err(BatchError::Free);
        };
        if crate::approvals::has_money_part(risk) {
            return Err(BatchError::Money);
        }
        const ASKED_ALONE: [&str; 7] = [
            "mac_ui:",
            crate::approvals::ESCAPE_KIND,
            "1password:",
            crate::approvals::FOREIGN_LOGIN_KIND,
            "order:",
            "grant:",
            "relay:",
        ];
        if kind.ends_with(":unklar")
            || kind == "login"
            || ASKED_ALONE.iter().any(|prefix| kind.starts_with(prefix))
        {
            return Err(BatchError::Alone);
        }
        let hidden = match self {
            Action::Mac { command, cwd }
            | Action::Shell { command, cwd }
            | Action::Upload { command, cwd, .. } => {
                let deletes = risk_reasons(risk).contains(&RiskReason::Delete);
                match exact_command(command, deletes) {
                    Err(NotExact::Hidden) => true,
                    Err(_) => return Err(BatchError::NotExact),
                    Ok(()) => cwd.is_some_and(odd_path),
                }
            }
            Action::Push { path } => odd_path(path),
            Action::Plugin {
                tool,
                account,
                arguments,
            } => {
                hidden_char(tool, false)
                    || account.is_some_and(|a| hidden_char(a, false))
                    || hidden_json(arguments, false)
            }
            Action::Send { draft } => {
                // Files and the answered mail are not part of what the card shows.
                let filled = |key: &str| {
                    !draft[key].is_null() && draft[key].as_array().is_none_or(|a| !a.is_empty())
                };
                if filled("attachments") || filled("in_reply_to") || filled("inReplyTo") {
                    return Err(BatchError::Alone);
                }
                hidden_json(draft, false)
            }
            Action::Approve { text, .. } => hidden_char(text, true),
        };
        if hidden {
            return Err(BatchError::Hidden);
        }
        // A plugin whose target has no name gets no card.
        let Risk::Ask { text, .. } = risk else {
            return Err(BatchError::Free);
        };
        self.line(risk, text)?;
        if self.detail().chars().count() > MAX_CHARS {
            return Err(BatchError::TooLong);
        }
        Ok(())
    }
}

fn send_detail(draft: &Value) -> String {
    let list = |key: &str| {
        draft[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut head = vec![format!("An: {}", list("recipients"))];
    for (label, key) in [("Cc", "cc"), ("Bcc", "bcc")] {
        if !list(key).is_empty() {
            head.push(format!("{label}: {}", list(key)));
        }
    }
    if let Some(subject) = draft["subject"].as_str() {
        head.push(format!("Betreff: {subject}"));
    }
    let mut text = format!(
        "{}\n\n{}",
        head.join("\n"),
        draft["body"].as_str().unwrap_or_default()
    );
    // What the send really does, when it is more than the fields above.
    if let Some(tool) = draft["delivery"]["tool"].as_str() {
        text.push_str(&format!("\n\nWerkzeug: {tool}"));
    }
    text
}

/// One action for a new card.
pub struct NewItem<'a> {
    pub action: Action<'a>,
    /// What the server's own check found for it.
    pub risk: Risk,
    /// The Orbi's reason in plain words.
    pub why: Option<&'a str>,
    /// The user has an "ask first" rule for it (the card says so).
    pub rule: bool,
    /// The mode that let it through without a card ("auto", "all"); it is stored, not shown.
    pub waived_by: Option<&'a str>,
    /// The name of the connected account that will be used.
    pub account: Option<&'a str>,
}

pub struct NewBatch<'a> {
    pub bot_id: &'a str,
    /// "user" or "background", like every approval.
    pub origin: &'a str,
    /// The running turn and the order it belongs to (`App::order_of`).
    pub turn: i64,
    pub order_id: Option<i64>,
    /// When the running request started (`Caller::request_since`).
    pub request_since: i64,
    pub items: Vec<NewItem<'a>>,
    /// The question cards shown with it, as built for `botctl question`.
    pub questions: &'a [Value],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchError {
    Count,
    Money,
    /// Screen actions, unreadable commands, logins, files the card cannot show: each asks alone.
    Alone,
    NotExact,
    Hidden,
    TooLong,
    Duplicate,
    /// An item that needs no approval does not belong on a card.
    Free,
    /// A decision that names an item the card does not have.
    NoSuchItem,
    Db(String),
}

impl BatchError {
    /// The `code` of the API answer.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Count => "batch_count",
            Self::Money => "batch_money",
            Self::Alone => "batch_alone",
            Self::NotExact => "batch_not_exact",
            Self::Hidden => "batch_hidden",
            Self::TooLong => "batch_too_long",
            Self::Duplicate => "batch_duplicate",
            Self::Free => "batch_free",
            Self::NoSuchItem => "batch_item_unknown",
            Self::Db(_) => "batch_db",
        }
    }
}

impl std::fmt::Display for BatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Count => "A batch holds 1 to 10 items and at most 10 questions",
            Self::Money => "Money is never part of a batch; ask for it on its own",
            Self::Alone => {
                "Diese Handlung kommt nicht auf die Sammelkarte (Bildschirm, Anmeldung, unlesbarer Befehl, Zugangsdaten oder eine Datei, die sich nicht zeigen lässt). Lass sie weg und führ sie einzeln aus, dann kommt ihre eigene Karte. Frag die übrigen noch einmal zusammen an."
            }
            Self::NotExact => {
                "Give the exact command: no variables, no $(…) or backticks, no wildcards when deleting"
            }
            Self::Hidden => "The text holds invisible or direction characters",
            Self::TooLong => "An item is longer than 4000 characters",
            Self::Duplicate => "The same action is listed twice; each item is used once",
            Self::Free => "An item needs no approval",
            Self::NoSuchItem => "The card has no such item",
            Self::Db(error) => error,
        })
    }
}

impl std::error::Error for BatchError {}

impl From<rusqlite::Error> for BatchError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(error.to_string())
    }
}

impl From<DbError> for BatchError {
    fn from(error: DbError) -> Self {
        Self::Db(error.0)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Created {
    pub approval_id: i64,
    /// The same list was already open in this order: no new card.
    pub reused: bool,
    /// Something to decide; false when every item was waived.
    pub pending: bool,
    /// The same list was already decided in this request: its result counts, no new card.
    pub decided: bool,
    /// Open batch cards of this order that this list replaces: close them.
    pub superseded: Vec<i64>,
}

pub enum Decision<'a> {
    /// The positions (`n` of the card) that stay ticked; the rest is denied.
    Allow(&'a [i64]),
    Deny,
}

/// The turn that wants to run an action.
pub struct Caller<'a> {
    pub bot_id: &'a str,
    pub now: i64,
    /// When the running request started: the newest message that starts a user turn (ADR 16).
    pub request_since: i64,
    pub turn: i64,
    pub order_id: Option<i64>,
    /// The Orbi's approval mode now (ADR 33).
    pub mode: &'a str,
    /// When the newest "ask first" rule that matches this action was made.
    pub ask_rule_at: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Redeem {
    /// Run it: the item is used up now.
    Use { approval_id: i64, item_id: i64 },
    /// Its card is still open: no second card.
    Waiting { approval_id: i64 },
    /// The user took it off the list: no new card.
    Denied { approval_id: i64 },
    /// Nothing here covers it: the normal gate decides.
    Gate,
}

fn key_in(c: &Connection) -> rusqlite::Result<String> {
    c.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
        params![KEY, crate::hex(&crate::random_bytes(32))],
    )?;
    c.query_row("SELECT value FROM meta WHERE key = ?1", [KEY], |r| r.get(0))
}

fn mac_hex(key: &str, content: &str) -> String {
    // HMAC takes a key of any length, so this cannot fail.
    let Ok(mut mac) = <Hmac<Sha1> as Mac>::new_from_slice(key.as_bytes()) else {
        return String::new();
    };
    mac.update(content.as_bytes());
    crate::hex(&mac.finalize().into_bytes())
}

/// The lightest rank is the worst reason: it is the reason of the card itself.
fn heaviest<'a>(items: impl Iterator<Item = &'a RiskReason>) -> RiskReason {
    items
        .copied()
        .min_by_key(RiskReason::rank)
        .unwrap_or(RiskReason::Permanent)
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Ends the unused items a `WHERE` clause on `approval_items` picks; returns their cards.
fn end_where(
    tx: &Transaction,
    wanted: &str,
    values: impl rusqlite::Params + Clone,
) -> rusqlite::Result<Vec<i64>> {
    let open = "status IN ('pending','allowed','waived')";
    let ids = tx
        .prepare(&format!(
            "SELECT DISTINCT approval_id FROM approval_items WHERE {open} AND {wanted}"
        ))?
        .query_map(values.clone(), |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    tx.execute(
        &format!("UPDATE approval_items SET status = 'ended' WHERE {open} AND {wanted}"),
        values,
    )?;
    Ok(ids)
}

impl Db {
    /// The digest of one action: an HMAC with a key only this database knows.
    pub fn batch_digest(&self, action: &Action) -> DbResult<String> {
        let key = key_in(&self.conn())?;
        Ok(mac_hex(&key, &canonical(&action.content())))
    }

    /// Keyed digest of what an open card asks about, so a stored one holds no value in the clear.
    pub fn action_digest(&self, action: &Value) -> DbResult<String> {
        let key = key_in(&self.conn())?;
        Ok(mac_hex(&key, &canonical(action)))
    }

    /// Checks every item and stores the card's rows. `mask` hides vault values in what is shown.
    pub fn create_batch(
        &self,
        new: &NewBatch,
        mask: &dyn Fn(&str) -> String,
    ) -> Result<Created, BatchError> {
        if !(1..=MAX_ITEMS).contains(&new.items.len()) || new.questions.len() > MAX_ITEMS {
            return Err(BatchError::Count);
        }
        for item in &new.items {
            item.action.check(&item.risk)?;
            if let Some(why) = item.why {
                if hidden_char(why, true) {
                    return Err(BatchError::Hidden);
                }
                if why.chars().count() > MAX_CHARS {
                    return Err(BatchError::TooLong);
                }
            }
        }
        let mut digests = Vec::new();
        for item in &new.items {
            let digest = self.batch_digest(&item.action)?;
            if digests.contains(&digest) {
                return Err(BatchError::Duplicate);
            }
            digests.push(digest);
        }
        let list = mac_hex(
            &key_in(&self.conn())?,
            &canonical(&json!([digests, new.questions])),
        );

        let mut c = self.conn();
        let tx = c.transaction()?;
        let open: Vec<(i64, String)> = tx
            .prepare(
                "SELECT a.id, b.list_digest FROM approvals a JOIN approval_batches b ON b.approval_id = a.id
                 WHERE a.bot_id = ?1 AND a.status = 'pending' AND b.order_id IS ?2",
            )?
            .query_map(params![new.bot_id, new.order_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        if let Some((approval_id, _)) = open.iter().find(|(_, other)| *other == list) {
            return Ok(Created {
                approval_id: *approval_id,
                reused: true,
                pending: true,
                decided: false,
                superseded: Vec::new(),
            });
        }
        // The same list in the same request and the same work after the decision: while an item
        // of it can still be used or one is refused, that decision is the answer.
        let decided: Option<i64> = tx
            .query_row(
                "SELECT a.id FROM approvals a JOIN approval_batches b ON b.approval_id = a.id
                 WHERE a.bot_id = ?1 AND b.list_digest = ?2 AND a.status IN ('allowed','denied')
                   AND a.created_at > ?3
                   AND (b.turn = ?4 OR b.event_message_id = ?4 OR b.order_id = ?5)
                   AND EXISTS (SELECT 1 FROM approval_items i WHERE i.approval_id = a.id
                       AND (i.status = 'denied'
                            OR i.status IN ('allowed','waived') AND i.decided_at >= ?6))
                 ORDER BY a.id DESC LIMIT 1",
                params![
                    new.bot_id,
                    list,
                    new.request_since,
                    new.turn,
                    new.order_id,
                    now() - VALID_MS
                ],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(approval_id) = decided {
            return Ok(Created {
                approval_id,
                reused: true,
                pending: false,
                decided: true,
                superseded: Vec::new(),
            });
        }

        let asked: Vec<_> = new.items.iter().filter(|i| i.waived_by.is_none()).collect();
        let reasons: Vec<Vec<RiskReason>> =
            new.items.iter().map(|i| risk_reasons(&i.risk)).collect();
        let pending = !asked.is_empty();
        // The heaviest item gives the card its reason.
        let shown = reasons
            .iter()
            .zip(&new.items)
            .filter(|(_, item)| !pending || item.waived_by.is_none())
            .flat_map(|(reasons, _)| reasons);
        let mut text = count(asked.len(), "Freigabe", "Freigaben");
        if !new.questions.is_empty() {
            text = format!("{text}, {}", count(new.questions.len(), "Frage", "Fragen"));
        }
        let at = now();
        let name: String =
            tx.query_row("SELECT name FROM bots WHERE id = ?1", [new.bot_id], |r| {
                r.get(0)
            })?;
        tx.execute(
            "INSERT INTO approvals (bot_id, reason, kind, text, origin, status, created_at, decided_at)
             VALUES (?1, ?2, 'batch', ?3, ?4, ?5, ?6, ?7)",
            params![
                new.bot_id,
                heaviest(shown).as_str(),
                text,
                new.origin,
                if pending { "pending" } else { "allowed" },
                at,
                (!pending).then_some(at),
            ],
        )?;
        let approval_id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO approval_batches (approval_id, order_id, turn, list_digest) VALUES (?1, ?2, ?3, ?4)",
            params![approval_id, new.order_id, new.turn, list],
        )?;
        for (position, ((item, digest), reasons)) in
            new.items.iter().zip(&digests).zip(&reasons).enumerate()
        {
            let Risk::Ask {
                reason, kind, text, ..
            } = &item.risk
            else {
                return Err(BatchError::Free);
            };
            let (action, on_mac) = item.action.acted();
            let sentence = crate::card_sentence::sentence(&name, &item.risk, Some(&action), on_mac);
            let text = item.action.line(&item.risk, text)?;
            let names: Vec<&str> = reasons.iter().map(RiskReason::as_str).collect();
            tx.execute(
                "INSERT INTO approval_items (approval_id, position, action, digest, reason, reasons, overwrite, rule, text, detail, why, status, waived_by, decided_at, folder, account, sentence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    approval_id,
                    position as i64 + 1,
                    item.action.kind(),
                    digest,
                    reason.as_str(),
                    json!(names).to_string(),
                    kind.starts_with("mac_overwrite:"),
                    item.rule,
                    mask(&text),
                    mask(&item.action.detail()),
                    item.why.map(str::trim).filter(|w| !w.is_empty()).map(mask),
                    if item.waived_by.is_some() { "waived" } else { "pending" },
                    item.waived_by,
                    item.waived_by.map(|_| at),
                    item.action.folder().map(|folder| crate::runner::shown_path(&mask(&folder))),
                    item.account.map(mask),
                    sentence.map(|sentence| mask(&sentence.to_string())),
                ],
            )?;
        }
        tx.commit()?;
        Ok(Created {
            approval_id,
            reused: false,
            pending,
            decided: false,
            superseded: open.into_iter().map(|(id, _)| id).collect(),
        })
    }

    /// The user's click, in one transaction: the card and every item of it. `None` when the card
    /// is no open batch card (already decided, closed, another kind).
    pub fn decide_batch(
        &self,
        approval_id: i64,
        decision: &Decision,
    ) -> Result<Option<&'static str>, BatchError> {
        let allow: &[i64] = match decision {
            Decision::Allow(items) => items,
            Decision::Deny => &[],
        };
        let mut c = self.conn();
        let tx = c.transaction()?;
        let status = if allow.is_empty() {
            "denied"
        } else {
            "allowed"
        };
        let at = now();
        let rows = tx.execute(
            "UPDATE approvals SET status = ?2, decided_at = ?3 WHERE id = ?1 AND status = 'pending' AND kind = 'batch'",
            params![approval_id, status, at],
        )?;
        if rows == 0 {
            return Ok(None);
        }
        for position in allow {
            let rows = tx.execute(
                "UPDATE approval_items SET status = 'allowed', decided_at = ?3 WHERE approval_id = ?1 AND position = ?2 AND status = 'pending'",
                params![approval_id, position, at],
            )?;
            let known: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM approval_items WHERE approval_id = ?1 AND position = ?2 AND status = 'allowed')",
                params![approval_id, position],
                |r| r.get(0),
            )?;
            // A position twice is one tick; an unknown or waived one undoes the whole click.
            if rows == 0 && !known {
                return Err(BatchError::NoSuchItem);
            }
        }
        tx.execute(
            "UPDATE approval_items SET status = 'denied', decided_at = ?2 WHERE approval_id = ?1 AND status = 'pending'",
            params![approval_id, at],
        )?;
        tx.commit()?;
        Ok(Some(status))
    }

    /// Uses up the item of exactly this action, if one still covers it (ADR 34). `risk` is the
    /// server's check of the action as it is about to run.
    pub fn redeem_batch(&self, caller: &Caller, action: &Action, risk: &Risk) -> DbResult<Redeem> {
        let digest = self.batch_digest(action)?;
        let Risk::Ask { kind, .. } = risk else {
            return Ok(Redeem::Gate);
        };
        // What the user refused in this request also stops what a mode had waived for it.
        let refused = self.batch_denied_reasons(caller.bot_id, caller.request_since)?;
        let c = self.conn();
        let found = c
            .query_row(
                "SELECT i.id, i.status, i.reasons, i.overwrite, i.waived_by, i.decided_at,
                        a.id, a.status, a.created_at, b.turn, b.order_id, b.event_message_id, i.text
                 FROM approval_items i
                 JOIN approvals a ON a.id = i.approval_id
                 JOIN approval_batches b ON b.approval_id = i.approval_id
                 WHERE a.bot_id = ?1 AND i.digest = ?2 ORDER BY i.id DESC LIMIT 1",
                params![caller.bot_id, digest],
                |r| {
                    Ok(Found {
                        item: r.get(0)?,
                        status: r.get(1)?,
                        reasons: r.get(2)?,
                        overwrite: r.get(3)?,
                        waived_by: r.get(4)?,
                        decided_at: r.get(5)?,
                        approval: r.get(6)?,
                        card: r.get(7)?,
                        asked_at: r.get(8)?,
                        turn: r.get(9)?,
                        order_id: r.get(10)?,
                        event: r.get(11)?,
                        text: r.get(12)?,
                    })
                },
            )
            .optional()?;
        let Some(found) = found else {
            return Ok(Redeem::Gate);
        };
        let approval_id = found.approval;
        // Alive: nothing new from the user, decided not too long ago, and the same work.
        let same_work = caller.turn == found.turn
            || Some(caller.turn) == found.event
            || found.order_id.is_some() && caller.order_id == found.order_id;
        let fresh = found
            .decided_at
            .is_none_or(|at| caller.now - at <= VALID_MS);
        if found.asked_at <= caller.request_since || !fresh || !same_work {
            return Ok(Redeem::Gate);
        }
        match (found.status.as_str(), found.card.as_str()) {
            ("pending", "pending") => return Ok(Redeem::Waiting { approval_id }),
            ("denied", "allowed" | "denied") => return Ok(Redeem::Denied { approval_id }),
            ("allowed" | "waived", "allowed") | ("waived", "pending" | "denied") => {}
            _ => return Ok(Redeem::Gate),
        }
        // The action must not ask for more now than the card showed.
        let seen: Vec<RiskReason> = serde_json::from_str::<Vec<String>>(&found.reasons)?
            .iter()
            .filter_map(|name| RiskReason::parse(name))
            .collect();
        if crate::approvals::has_money_part(risk)
            || kind.ends_with(":unklar")
            || kind.starts_with("mac_ui:")
            || kind.starts_with(crate::approvals::ESCAPE_KIND)
            || !reasons_within(risk, &seen)
            || kind.starts_with("mac_overwrite:") && !found.overwrite
            // A yes to the action is none to losing the old version, unless its card said so.
            || crate::approvals::cannot_keep(risk) && !found.text.contains(crate::approvals::NOT_KEPT)
        {
            return Ok(Redeem::Gate);
        }
        // An "ask first" rule made after the click wants its own card. What a mode waived holds
        // only without any such rule and while the mode is still the same.
        let overruled = match &found.waived_by {
            Some(mode) => {
                caller.ask_rule_at.is_some()
                    || mode != caller.mode
                    || seen.iter().any(|reason| refused.contains(reason))
            }
            None => caller
                .ask_rule_at
                .zip(found.decided_at)
                .is_some_and(|(rule, decided)| rule > decided),
        };
        if overruled {
            return Ok(Redeem::Gate);
        }
        // Used up before it runs: after a crash it must not run again.
        let rows = c.execute(
            "UPDATE approval_items SET status = 'used', used_at = ?2 WHERE id = ?1 AND status IN ('allowed','waived')",
            params![found.item, caller.now],
        )?;
        Ok(if rows == 1 {
            Redeem::Use {
                approval_id,
                item_id: found.item,
            }
        } else {
            Redeem::Gate
        })
    }

    /// Gives an item back that surely did not run (the Mac was not connected).
    pub fn give_back_batch_item(&self, item_id: i64) -> DbResult<()> {
        self.conn().execute(
            // A stop or a new message since then took the decision back (`end_batch_items`).
            "UPDATE approval_items SET status = CASE WHEN decided_at IS NULL THEN 'ended' WHEN waived_by IS NULL THEN 'allowed' ELSE 'waived' END, used_at = NULL WHERE id = ?1 AND status = 'used'",
            [item_id],
        )?;
        Ok(())
    }

    /// Stop or a new message: nothing unused of this Orbi stays. Returns the cards that changed.
    pub fn end_batch_items(&self, bot_id: &str) -> DbResult<Vec<i64>> {
        self.end_items_of(
            bot_id,
            "approval_id IN (SELECT id FROM approvals WHERE bot_id = ?1)",
        )
    }

    /// A stopped handoff: only the unused items of the cards the Orbi put up for it (`note_task`).
    pub fn end_batch_items_for(&self, bot_id: &str, delegation: i64) -> DbResult<Vec<i64>> {
        const OF_HANDOFF: &str = "approval_id IN (SELECT a.id FROM approvals a
             JOIN messages m ON m.id = a.message_id
             WHERE a.bot_id = ?1 AND json_extract(m.card, '$.delegation') = ?2)";
        let mut c = self.conn();
        let tx = c.transaction()?;
        let ids = end_where(&tx, OF_HANDOFF, (bot_id, delegation))?;
        // As in `end_items_of`: one that runs right now must not come back.
        tx.execute(
            &format!(
                "UPDATE approval_items SET decided_at = NULL WHERE status = 'used' AND {OF_HANDOFF}"
            ),
            (bot_id, delegation),
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// "Chat leeren": the same without the cards that still wait for the user.
    pub fn end_decided_batch_items(&self, bot_id: &str) -> DbResult<Vec<i64>> {
        self.end_items_of(
            bot_id,
            "approval_id IN (SELECT id FROM approvals WHERE bot_id = ?1 AND status != 'pending')",
        )
    }

    fn end_items_of(&self, bot_id: &str, which: &str) -> DbResult<Vec<i64>> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let ids = end_where(&tx, which, [bot_id])?;
        // One that runs right now must not come back through `give_back_batch_item`.
        tx.execute(
            "UPDATE approval_items SET decided_at = NULL WHERE status = 'used'
             AND approval_id IN (SELECT id FROM approvals WHERE bot_id = ?1)",
            [bot_id],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// The sweep: items past their 12 hours, and items of cards that were closed unanswered.
    pub fn end_dead_batch_items(&self, at: i64) -> DbResult<Vec<i64>> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let ids = end_where(
            &tx,
            "(decided_at < ?1 OR status = 'pending' AND approval_id IN
             (SELECT id FROM approvals WHERE status != 'pending'))",
            [at - VALID_MS],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// The reasons the user refused in this request. For them no reviewer, no earlier card and no
    /// quote waives a card any more (ADR 34).
    pub fn batch_denied_reasons(
        &self,
        bot_id: &str,
        request_since: i64,
    ) -> DbResult<Vec<RiskReason>> {
        let c = self.conn();
        let lists = c
            .prepare(
                "SELECT i.reasons FROM approval_items i JOIN approvals a ON a.id = i.approval_id
                 WHERE a.bot_id = ?1 AND i.status = 'denied' AND a.created_at > ?2",
            )?
            .query_map(params![bot_id, request_since], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut reasons = Vec::new();
        for list in lists {
            for name in serde_json::from_str::<Vec<String>>(&list)? {
                if let Some(reason) = RiskReason::parse(&name).filter(|r| !reasons.contains(r)) {
                    reasons.push(reason);
                }
            }
        }
        Ok(reasons)
    }

    /// Whether this Orbi has an item of this kind in this request that waits, was decided and
    /// not ended: only then is it worth finding out what a call would exactly do, to use it, to
    /// wait for the card or to stay refused.
    pub fn has_batch_item(&self, bot_id: &str, kind: &str, since: i64) -> DbResult<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM approval_items i JOIN approvals a ON a.id = i.approval_id
             WHERE a.bot_id = ?1 AND i.action = ?2 AND a.created_at > ?3
             AND i.status IN ('pending','allowed','waived','denied'))",
            params![bot_id, kind, since],
            |r| r.get(0),
        )?)
    }

    /// "Chat leeren": what the user unticked before is history, like the messages.
    pub fn forget_batch_denials(&self, bot_id: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE approval_items SET status = 'ended' WHERE status = 'denied'
             AND approval_id IN (SELECT id FROM approvals WHERE bot_id = ?1)",
            [bot_id],
        )?;
        Ok(())
    }

    /// Position, state and card line of every item, waived ones too.
    pub fn batch_items(&self, approval_id: i64) -> DbResult<Vec<(i64, String, String)>> {
        let c = self.conn();
        let items = c
            .prepare(
                "SELECT position, status, text FROM approval_items WHERE approval_id = ?1 ORDER BY position",
            )?
            .query_map([approval_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    /// The positions of the allowed items that are only words (`approve`): no command, plugin
    /// call or send is bound to them.
    pub fn batch_worded_items(&self, approval_id: i64) -> DbResult<Vec<i64>> {
        let c = self.conn();
        let items = c
            .prepare(
                "SELECT position FROM approval_items WHERE approval_id = ?1 AND action = 'approve' AND status IN ('allowed', 'used') ORDER BY position",
            )?
            .query_map([approval_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(items)
    }

    /// The `[event]` message that brings a late decision: its turn belongs to the card.
    pub fn set_batch_event(&self, approval_id: i64, message_id: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE approval_batches SET event_message_id = ?2 WHERE approval_id = ?1",
            params![approval_id, message_id],
        )?;
        Ok(())
    }

    /// The chat card of a batch, `None` when there is nothing to show (every item waived).
    pub fn batch_card(&self, approval_id: i64, questions: &[Value]) -> DbResult<Option<Value>> {
        let Some(a) = self.approval(approval_id) else {
            return Ok(None);
        };
        let c = self.conn();
        let items = c
            .prepare(
                "SELECT position, reason, text, detail, why, rule, overwrite, status, folder, account, sentence FROM approval_items
                 WHERE approval_id = ?1 AND waived_by IS NULL ORDER BY position",
            )?
            .query_map([approval_id], |r| {
                let reason: String = r.get(1)?;
                Ok(json!({
                    "n": r.get::<_, i64>(0)?,
                    "label": RiskReason::parse(&reason).map_or("", |r| r.label_de()),
                    "reason": reason,
                    "text": r.get::<_, String>(2)?,
                    "detail": r.get::<_, String>(3)?,
                    "why": r.get::<_, Option<String>>(4)?,
                    "rule": r.get::<_, bool>(5)?,
                    "overwrite": r.get::<_, bool>(6)?,
                    "status": r.get::<_, String>(7)?,
                    "folder": r.get::<_, Option<String>>(8)?,
                    "account": r.get::<_, Option<String>>(9)?,
                    "sentence": r.get::<_, Option<String>>(10)?
                        .and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((!items.is_empty()).then(|| {
            json!({
                "kind": "batch", "approvalId": a.id, "status": a.status, "origin": a.origin,
                "text": a.text, "items": items, "questions": questions,
            })
        }))
    }

    /// Writes the stored states into an existing batch card; the questions stay as they are.
    pub fn refresh_batch_card(&self, approval_id: i64, card: &mut Value) -> DbResult<()> {
        let questions = card["questions"].as_array().cloned().unwrap_or_default();
        if let Some(mut fresh) = self.batch_card(approval_id, &questions)? {
            // What was decided reads as decided: a later message ends the yes, not the answer.
            for item in fresh["items"].as_array_mut().into_iter().flatten() {
                let before = card["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|old| old["n"] == item["n"]);
                if let Some(old) = before.filter(|old| {
                    item["status"] == "ended"
                        && matches!(old["status"].as_str(), Some("allowed" | "denied"))
                }) {
                    item["status"] = old["status"].clone();
                }
            }
            // Fields added around the card (name of the Orbi, …) stay.
            if let (Some(old), Some(new)) = (card.as_object_mut(), fresh.as_object_mut()) {
                old.append(new);
            }
        }
        Ok(())
    }
}

/// The card line of a send: the channel, every recipient and what it is about.
fn send_line(draft: &Value, public: bool) -> String {
    let list = |key: &str| {
        draft[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let channel = draft["channel"].as_str().unwrap_or_default();
    let channel = if channel.to_lowercase().contains("mail") {
        "E-Mail"
    } else {
        channel
    };
    let verb = if public { "Veröffentlicht" } else { "Sendet" };
    let mut to = format!("{verb} per {channel} an {}", list("recipients"));
    for (label, key) in [("Cc", "cc"), ("Bcc", "bcc")] {
        if !list(key).is_empty() {
            to.push_str(&format!(" · {label} {}", list(key)));
        }
    }
    // A post is defined by its tool; a mail's account is a field of its own.
    if let Some(tool) = draft["delivery"]["tool"].as_str().filter(|_| public) {
        to.push_str(&format!(" · mit {tool}"));
    }
    let about = draft["subject"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| draft["body"].as_str())
        .unwrap_or_default();
    let about: String = about.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = about.chars().take(80).collect();
    let dots = if short.len() < about.len() { "…" } else { "" };
    format!("{to}: {short}{dots}")
}

struct Found {
    item: i64,
    status: String,
    reasons: String,
    overwrite: bool,
    waived_by: Option<String>,
    decided_at: Option<i64>,
    approval: i64,
    card: String,
    asked_at: i64,
    turn: i64,
    order_id: Option<i64>,
    event: Option<i64>,
    text: String,
}

#[cfg(test)]
#[path = "approval_batch_tests.rs"]
mod tests;
