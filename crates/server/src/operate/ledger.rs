//! What a batch began and finished (table `ui_steps`), so a restart or a repeated call never runs
//! a step twice. Typed text is never kept, only its length.
//!
//! A step is written down as begun **before** it goes to the Mac. Whatever is still begun when the
//! server starts may have happened: it becomes unclear. `ui_batches` keeps the result of a batch
//! until `botctl` says that it has it (`delivered`): a closed connection or a written answer
//! proves nothing, so without that word the same batch gets its old result instead of a second run.

use super::State;
use crate::db::{Db, DbResult, Report as _, now};
use rusqlite::{Connection, OptionalExtension, params};

/// Rows are only needed while an order can still go on.
const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// How long an undelivered batch is remembered in another turn: words of the user that cut a turn
/// off start a new one, in which the Orbi may repeat what it never got an answer to.
const OTHER_TURN_MS: i64 = 60 * 60 * 1000;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ui_batches (
  id TEXT PRIMARY KEY,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  turn_id INTEGER NOT NULL,
  order_id INTEGER NOT NULL,
  hash TEXT NOT NULL,
  steps INTEGER NOT NULL,
  report TEXT,
  delivered_at INTEGER,
  created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS ui_batches_hash ON ui_batches(bot_id, hash);
CREATE TABLE IF NOT EXISTS ui_steps (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  batch_id TEXT NOT NULL REFERENCES ui_batches(id) ON DELETE CASCADE,
  bot_id TEXT NOT NULL,
  turn_id INTEGER NOT NULL,
  order_id INTEGER NOT NULL,
  n INTEGER NOT NULL,
  kind TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT '',
  name TEXT NOT NULL DEFAULT '',
  text_len INTEGER,
  state TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER);
CREATE INDEX IF NOT EXISTS ui_steps_turn ON ui_steps(bot_id, turn_id);
CREATE INDEX IF NOT EXISTS ui_steps_batch ON ui_steps(batch_id, n);
";

/// Runs at every start of the server, before any turn goes on.
pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)?;
    c.execute(
        "UPDATE ui_steps SET state = 'unclear' WHERE state = 'begun'",
        [],
    )?;
    prune(c)
}

impl Db {
    pub fn prune_ui_steps(&self) -> DbResult<()> {
        Ok(prune(&self.conn())?)
    }
}

/// Rows nobody needs any more go: at every start and once a day.
fn prune(c: &Connection) -> rusqlite::Result<()> {
    let before = now() - KEEP_MS;
    c.execute("DELETE FROM ui_steps WHERE started_at < ?", [before])?;
    c.execute("DELETE FROM ui_batches WHERE created_at < ?", [before])?;
    Ok(())
}

/// The batch a step belongs to.
#[derive(Debug, Clone)]
pub struct Batch {
    pub id: String,
    pub me: String,
    /// The message that started the turn.
    pub turn: i64,
    /// The order the turn works on: `turn` itself, or the one it continues.
    pub order: i64,
}

/// A step as the ledger names it: never its text.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub n: usize,
    pub kind: &'static str,
    pub role: String,
    /// Already masked.
    pub name: String,
    pub text_len: Option<usize>,
}

/// One step of a turn that ran or may have run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Past {
    pub batch: String,
    pub n: usize,
    pub kind: String,
    pub role: String,
    pub name: String,
    pub state: State,
}

/// An earlier run of the same batch whose answer never arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undelivered {
    pub id: String,
    pub steps: usize,
    /// The report without the window; `None` when the server ended in the middle.
    pub report: Option<String>,
}

fn word(state: State) -> &'static str {
    match state {
        State::Done => "done",
        State::Failed => "failed",
        State::Unclear => "unclear",
    }
}

/// A step still begun may have happened.
fn state_of(word: &str) -> State {
    match word {
        "done" => State::Done,
        "failed" => State::Failed,
        _ => State::Unclear,
    }
}

/// `hash` is empty for a batch whose caller sits in the server itself: its answer always arrives.
pub fn open(db: &Db, batch: &Batch, hash: &str, steps: usize) -> DbResult<()> {
    db.conn().execute(
        "INSERT INTO ui_batches (id, bot_id, turn_id, order_id, hash, steps, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![batch.id, batch.me, batch.turn, batch.order, hash, steps as i64, now()],
    )?;
    Ok(())
}

/// Writes a step down, before it runs (`state` `None`) or as already over. Returns its row.
pub fn write(db: &Db, batch: &Batch, entry: &Entry, state: Option<State>) -> DbResult<i64> {
    let at = now();
    let c = db.conn();
    c.execute(
        "INSERT INTO ui_steps (batch_id, bot_id, turn_id, order_id, n, kind, role, name, text_len, state, started_at, ended_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            batch.id,
            batch.me,
            batch.turn,
            batch.order,
            entry.n as i64,
            entry.kind,
            entry.role,
            entry.name,
            entry.text_len.map(|n| n as i64),
            state.map_or("begun", word),
            at,
            state.map(|_| at),
        ],
    )?;
    Ok(c.last_insert_rowid())
}

/// When this fails the step stays begun, which counts as unclear.
pub fn finish(db: &Db, row: i64, state: State) {
    let done = db
        .conn()
        .execute(
            "UPDATE ui_steps SET state = ?, ended_at = ? WHERE id = ?",
            params![word(state), now(), row],
        )
        .map_err(Into::into);
    done.report("save the end of a Mac step");
}

/// Keeps the result of a batch. `report` must not hold the window: it shows what was typed.
pub fn close(db: &Db, id: &str, report: &str) {
    let done = db
        .conn()
        .execute(
            "UPDATE ui_batches SET report = ? WHERE id = ?",
            params![report, id],
        )
        .map_err(Into::into);
    done.report("save the result of Mac steps");
}

/// `botctl` has the answer: the same batch may run again.
pub fn delivered(db: &Db, me: &str, id: &str) -> DbResult<()> {
    db.conn().execute(
        "UPDATE ui_batches SET delivered_at = COALESCE(delivered_at, ?) WHERE id = ? AND bot_id = ?",
        params![now(), id, me],
    )?;
    Ok(())
}

/// The last run of the same batch that did something and whose answer never arrived: in the same
/// order at any time, in another one for an hour.
pub fn undelivered(db: &Db, batch: &Batch, hash: &str) -> DbResult<Option<Undelivered>> {
    let found = db
        .conn()
        .query_row(
            "SELECT id, steps, report FROM ui_batches b
             WHERE bot_id = ?1 AND hash = ?2 AND delivered_at IS NULL
               AND (turn_id IN (?3, ?4) OR order_id IN (?3, ?4) OR created_at > ?5)
               AND EXISTS (SELECT 1 FROM ui_steps s WHERE s.batch_id = b.id AND s.state != 'failed')
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
            params![
                batch.me,
                hash,
                batch.turn,
                batch.order,
                now() - OTHER_TURN_MS
            ],
            |r| {
                Ok(Undelivered {
                    id: r.get(0)?,
                    steps: r.get::<_, i64>(1)? as usize,
                    report: r.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(found)
}

fn past(db: &Db, filter: &str, values: impl rusqlite::Params) -> Vec<Past> {
    let c = db.conn();
    let Ok(mut statement) = c.prepare(&format!(
        "SELECT batch_id, n, kind, role, name, state FROM ui_steps WHERE {filter} ORDER BY id"
    )) else {
        return Vec::new();
    };
    statement
        .query_map(values, |r| {
            Ok(Past {
                batch: r.get(0)?,
                n: r.get::<_, i64>(1)? as usize,
                kind: r.get(2)?,
                role: r.get(3)?,
                name: r.get(4)?,
                state: state_of(&r.get::<_, String>(5)?),
            })
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// The steps of one batch, in order.
pub fn batch_steps(db: &Db, id: &str) -> Vec<Past> {
    past(db, "batch_id = ?", [id])
}

/// Every step this Orbi did, or may have done, in the turn or order `turn`, in order.
pub fn open_steps(db: &Db, me: &str, turn: i64) -> Vec<Past> {
    past(
        db,
        "bot_id = ?1 AND (turn_id = ?2 OR order_id = ?2) AND state != 'failed'",
        params![me, turn],
    )
}

/// At most this many steps are named in the summary, the last ones.
const NAMED: usize = 20;

/// What the turn already did on the Mac, in one German sentence each for the Orbi that goes on
/// with it. `None` when it did nothing there.
pub fn summary(db: &Db, me: &str, turn: i64) -> Option<String> {
    let steps = open_steps(db, me, turn);
    let list = |state: State| {
        let all: Vec<String> = steps
            .iter()
            .filter(|step| step.state == state)
            .map(sentence)
            .collect();
        let hidden = all.len().saturating_sub(NAMED);
        let mut text = all[hidden..].join(", ");
        if hidden > 0 {
            text = format!("{hidden} frühere Schritte, {text}");
        }
        text
    };
    let (done, unclear) = (list(State::Done), list(State::Unclear));
    let mut out = String::new();
    if !done.is_empty() {
        out.push_str(&format!(
            "Am Mac hast du dabei schon erledigt: {done}. Wiederhole das nicht."
        ));
    }
    if !unclear.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!(
            "Am Mac ist unklar, ob das noch geschehen ist: {unclear}. Sieh dir das Fenster an, bevor du es noch einmal tust."
        ));
    }
    (!out.is_empty()).then_some(out)
}

fn sentence(step: &Past) -> String {
    match step.kind.as_str() {
        "click" => format!("Klick auf „{}“", step.name),
        "type" => format!("Text in „{}“", step.name),
        "key" => format!("Taste „{}“", step.name),
        "scroll" => "Scrollen".into(),
        _ => "Warten".into(),
    }
}
