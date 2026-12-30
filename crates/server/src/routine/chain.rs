//! What comes after a routine (ADR 39): its result goes on to the next Orbi, who works on with it,
//! and so on. Every step is a delegation like any other (ADR 14); only its answer goes forward to
//! the next Orbi instead of back. The key of the delegation says which run and which step it is,
//! so a restart never does a step twice. The last result is a message in the chat of its Orbi.

use crate::chat::handoff::shown_reply;
use crate::db::{
    Attachment, Bot, BotPatch, Db, DbResult, Delegation, Message, Report, Routine, now,
};
use crate::runner::App;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// So many Orbis at most come after the routine: the last may still ask one (ADR 14 allows four).
pub const MAX_NEXT: usize = 3;
const MAX_BRIEF: usize = 4000;
/// A longer result is cut for the next Orbi.
const MAX_RESULT: usize = 20_000;
/// Between the job of the next Orbi and what the server adds (`mission::text::without_frame`).
pub const FRAME: &str = "\n\n---\nDas gehört zur Routine ";

const COLUMNS: [(&str, &str); 3] = [
    ("routines", "next TEXT"),
    // The Orbis after this run, as they were when it went on to the first of them.
    ("routine_runs", "chain TEXT"),
    // The start of a run that still waited (for another Orbi) when its first turn ended.
    ("routine_runs", "chain_root INTEGER"),
];

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    for (table, column) in COLUMNS {
        crate::db::add_column(c, table, column)?;
    }
    Ok(())
}

/// An Orbi that works on with the result, and its job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Next {
    pub bot_id: String,
    pub brief: String,
}

pub fn row(r: &rusqlite::Row) -> rusqlite::Result<Vec<Next>> {
    let next: Option<String> = r.get("next")?;
    Ok(next
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

pub fn write(c: &Connection, id: &str, next: &[Next]) -> DbResult<()> {
    let next = (!next.is_empty()).then(|| json!(next).to_string());
    c.execute(
        "UPDATE routines SET next = ?2 WHERE id = ?1",
        params![id, next],
    )?;
    Ok(())
}

/// `next` of a request: a list of `{botId, brief}`; `null` or an empty list ends the chain. An Orbi
/// may be named by its name.
pub fn from_request(v: &Value, owner: &str, bots: &[Bot]) -> Result<Option<Vec<Next>>, String> {
    let list = match v.get("next") {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(Vec::new())),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("next must be a list of {botId, brief} or null".into()),
    };
    if list.len() > MAX_NEXT {
        return Err(format!(
            "Nach einer Routine können höchstens {MAX_NEXT} Orbis weitermachen."
        ));
    }
    let mut next: Vec<Next> = Vec::new();
    for item in list {
        let who = item["botId"].as_str().unwrap_or("").trim();
        let bot = bots.iter().find(|b| b.id == who).or_else(|| {
            let mut named = bots
                .iter()
                .filter(|b| b.name.to_lowercase() == who.to_lowercase());
            named.next()
        });
        let Some(bot) = bot else {
            return Err(format!(
                "Einen Orbi „{who}“ gibt es nicht. `botctl bots` zeigt alle."
            ));
        };
        let brief = item["brief"].as_str().unwrap_or("").trim();
        if brief.is_empty() {
            return Err(format!("{} braucht einen Auftrag.", bot.name));
        }
        if brief.chars().count() > MAX_BRIEF {
            return Err(format!(
                "Der Auftrag für {} ist zu lang: höchstens {MAX_BRIEF} Zeichen.",
                bot.name
            ));
        }
        let before = next.last().map_or(owner, |n| n.bot_id.as_str());
        if before == bot.id {
            return Err(format!(
                "{} kann nicht an sich selbst weitergeben.",
                bot.name
            ));
        }
        next.push(Next {
            bot_id: bot.id.clone(),
            brief: brief.to_string(),
        });
    }
    Ok(Some(next))
}

/// A run that works through its chain.
struct Run {
    id: i64,
    routine: Routine,
    chain: Vec<Next>,
}

fn key(run: i64, position: usize) -> String {
    format!("chain:{run}:{position}")
}

impl Db {
    /// The run and the position of a delegation that is a step of a chain.
    fn chain_step(&self, delegation: i64) -> Option<(i64, usize)> {
        let key: String = self
            .conn()
            .query_row(
                "SELECT idempotency_key FROM delegations WHERE id = ?",
                [delegation],
                |r| r.get(0),
            )
            .optional()
            .ok()??;
        let (run, position) = key.strip_prefix("chain:")?.split_once(':')?;
        Some((run.parse().ok()?, position.parse().ok()?))
    }

    /// `None` when the routine was deleted meanwhile.
    fn chain_run(&self, id: i64) -> Option<Run> {
        let (routine, chain): (String, Option<String>) = self
            .conn()
            .query_row(
                "SELECT routine_id, chain FROM routine_runs WHERE id = ?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()??;
        Some(Run {
            id,
            routine: self.routine(&routine)?,
            chain: serde_json::from_str(&chain?).ok()?,
        })
    }

    fn chain_is_open(&self, run: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM routine_runs WHERE id = ? AND status = 'queued')",
                [run],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// The run whose result this turn has: it hangs on the turn, or its first turn had to wait.
    fn run_to_pass_on(&self, turn: i64, root: i64) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT id FROM routine_runs WHERE (message_id = ?1 AND status = 'queued') OR (chain_root = ?2 AND chain IS NULL) ORDER BY id DESC LIMIT 1",
                [turn, root],
                |r| r.get(0),
            )
            .optional()
            .ok()?
    }

    /// Whether the run before `run` that worked ended for the same reason.
    fn chain_broke_before(&self, run: i64, why: &str) -> bool {
        let note: String = why.chars().take(300).collect();
        self.conn()
            .query_row(
                "SELECT status = 'error' AND note = ?2 FROM routine_runs
                 WHERE id < ?1 AND routine_id = (SELECT routine_id FROM routine_runs WHERE id = ?1)
                   AND status IN ('done', 'error', 'stopped') ORDER BY id DESC LIMIT 1",
                params![run, note],
                |r| r.get::<_, Option<bool>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
            .unwrap_or(false)
    }

    /// The run waits for something (an answer of another Orbi): its chain starts with a later turn.
    fn chain_waits(&self, run: i64, root: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET chain_root = ?2 WHERE id = ?1",
            [run, root],
        )?;
        Ok(())
    }

    /// The turn with the awaited answer failed or was stopped: so did the run that waited for it.
    fn chain_gave_up(&self, root: i64, status: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET status = ?2 WHERE chain_root = ?1 AND chain IS NULL AND status = 'done'",
            params![root, status],
        )?;
        Ok(())
    }

    /// "Stop" for the Orbi of a routine whose result is on its way to the next one.
    pub fn stop_waiting_chains(&self, bot_id: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET status = 'stopped' WHERE chain IS NOT NULL AND status = 'queued' AND routine_id IN (SELECT id FROM routines WHERE bot_id = ?)",
            [bot_id],
        )?;
        Ok(())
    }

    /// The run stays open, or opens again, while its chain works.
    fn open_chain(&self, run: i64, chain: &[Next]) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET chain = ?2, status = 'queued' WHERE id = ?1",
            params![run, json!(chain).to_string()],
        )?;
        Ok(())
    }

    fn note_chain(&self, run: i64, note: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET note = ?2 WHERE id = ?1",
            params![run, note],
        )?;
        Ok(())
    }

    /// Ends the run of a chain and the step `d` in one go, with the message `shown` in the chat of
    /// an Orbi. `false`: somebody else did it already.
    fn end_chain(
        &self,
        d: i64,
        run: i64,
        status: &str,
        note: &str,
        shown: Option<(&str, &str)>,
    ) -> DbResult<Option<Option<i64>>> {
        let guard = self.conn();
        let c = guard.unchecked_transaction()?;
        let claimed = c.execute(
            "UPDATE delegations SET delivered_at = ?1 WHERE id = ?2 AND delivered_at IS NULL AND status NOT IN ('queued', 'running')",
            params![now(), d],
        )?;
        if claimed != 1 {
            return Ok(None);
        }
        let mut message = None;
        if let Some((bot, text)) = shown {
            let id = Self::next_message_id(&c)?;
            c.execute(
                "INSERT INTO messages (id, bot_id, role, text, created_at) VALUES (?, ?, 'bot', ?, ?)",
                params![id, bot, text, now()],
            )?;
            message = Some(id);
        }
        c.execute(
            "UPDATE routine_runs SET status = ?2, note = ?3 WHERE id = ?1 AND status = 'queued'",
            params![run, status, note],
        )?;
        c.commit()?;
        Ok(Some(message))
    }

    fn stop_chain(&self, run: i64, note: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET status = 'stopped', note = ?2 WHERE id = ?1 AND status = 'queued'",
            params![run, note],
        )?;
        Ok(())
    }
}

/// The Orbi and the routine a chain belongs to, for a delegation that is a step of one.
pub fn owner(db: &Db, delegation: i64) -> Option<(String, String)> {
    let (run, _) = db.chain_step(delegation)?;
    let run = db.chain_run(run)?;
    Some((run.routine.bot_id, run.routine.id))
}

pub fn is_step(db: &Db, delegation: i64) -> bool {
    db.chain_step(delegation).is_some()
}

/// Where the files of an answer go: to the Orbi that gets the answer. `None`: they stay.
pub fn files_for(db: &Db, d: &Delegation) -> Option<String> {
    let Some((run, position)) = db.chain_step(d.id) else {
        return Some(d.from_bot.clone());
    };
    let next = db.chain_run(run)?.chain.get(position + 1)?.bot_id.clone();
    db.bot(&next).map(|bot| bot.id)
}

/// What a turn has to pass on: what it sent and its final text. The word for silence is no result.
pub fn result(said: &[String], last: Option<&str>) -> String {
    let word = |text: &&str| {
        !text.is_empty() && *text != "(Keine Antwort.)" && !crate::group::silent(text)
    };
    let last = Some(last.unwrap_or("").trim()).filter(word);
    let mut parts: Vec<&str> = said.iter().map(|s| s.trim()).filter(word).collect();
    let last = last
        .filter(|last| parts.is_empty() || !only_says_done(last) && !only_reports(last, &parts));
    if let Some(last) = last
        && !parts.iter().any(|part| part.contains(last))
    {
        parts.retain(|part| !last.contains(part));
        parts.push(last);
    }
    parts.join("\n\n")
}

/// The end of a turn that only tells what `said` already brought ("The message is in the chat. The
/// cheapest one is …"): small models close with it, and it would stand in the chat a second time.
fn only_reports(last: &str, said: &[&str]) -> bool {
    const SENT: [&str; 13] = [
        "im chat",
        "in den chat",
        "in deinem chat",
        "in deinen chat",
        "to the chat",
        "in the chat",
        "in your chat",
        "nachricht ist raus",
        "nachrichten sind raus",
        "nachricht ist angekommen",
        "nachricht ist gesendet",
        "message is sent",
        "message was sent",
    ];
    let lower = last.to_lowercase();
    let mut sentences = lower
        .split(['.', '!', '\n'])
        .filter(|part| part.contains(char::is_alphabetic));
    let reports = |part: &str| {
        let holds = |words: &[&str]| words.iter().any(|word| part.contains(word));
        holds(&SENT) || holds(&["turn"]) && holds(&["beendet", "fertig", "vorbei"])
    };
    let length = |text: &str| text.chars().count();
    if sentences.clone().all(reports) {
        // Nothing but the report: `said` has to be more than a word that it starts.
        return said.iter().map(|part| length(part)).sum::<usize>() >= length(last)
            && crate::group::numbers_said(last, said);
    }
    crate::group::mostly_said(last, said)
        && (sentences.any(reports) || crate::group::says_nothing_new(last, said, ""))
}

/// "Fertig." after the result went out with `botctl say`: the end of the turn, no part of it.
fn only_says_done(text: &str) -> bool {
    const DONE: [&str; 14] = [
        "fertig",
        "erledigt",
        "gesendet",
        "geschickt",
        "ist raus",
        "alles erledigt",
        "ergebnis gesendet",
        "ergebnis geschickt",
        "ergebnis ist raus",
        "das ergebnis ist raus",
        "done",
        "all done",
        "sent",
        "result sent",
    ];
    let text = text.to_lowercase();
    DONE.contains(&text.trim_matches(|c: char| !c.is_alphanumeric()))
}

/// An announcement or a line on how it is going: short, without a value, and what came `later` says
/// more than it. When in doubt it is part of the result.
fn only_a_status(text: &str, later: &[String]) -> bool {
    let text = text.trim();
    text.chars().count() <= 200
        && !text.contains('\n')
        && !text.contains(|c: char| c.is_ascii_digit())
        && later.iter().any(|other| other.len() > text.len())
}

/// What the Orbi wrote to the user in this run, in its order: texts and what cards show, without
/// words that only said how it is going. `last` is the text the turn ended with.
fn written(app: &App, msg: &Message, root: i64, before: i64, last: Option<&str>) -> String {
    let rows = app.db.written_in_run(&msg.bot_id, root, before);
    let shown: Vec<(bool, String)> = rows
        .iter()
        .filter_map(|m| {
            let text = match &m.card {
                None => m.text.trim().to_string(),
                Some(card) => shown_on_card(card)?,
            };
            let status = m.msg_kind.as_deref() == Some("interim") && m.attachments.is_empty();
            (!text.is_empty() && m.msg_kind.as_deref() != Some("notice")).then_some((status, text))
        })
        .collect();
    let (interim, texts): (Vec<bool>, Vec<String>) = shown.into_iter().unzip();
    let mut later: Vec<String> = texts.clone();
    later.extend(last.map(|last| last.trim().to_string()));
    let kept = texts
        .iter()
        .enumerate()
        .filter(|(at, text)| !(interim[*at] && only_a_status(text, &later[at + 1..])));
    let kept: Vec<String> = kept.map(|(_, text)| text.clone()).collect();
    result(&kept, last)
}

/// The data of a card that shows something (a list, a table, a product), without its looks.
fn shown_on_card(card: &Value) -> Option<String> {
    if card["kind"] != "block" {
        return None;
    }
    let mut data = card.as_object()?.clone();
    data.retain(|key, _| !["kind", "v", "rev", "color", "task", "nudge"].contains(&key.as_str()));
    let text = Value::Object(data).to_string();
    Some(format!(
        "Karte: {}",
        text.chars().take(4000).collect::<String>()
    ))
}

/// The turn `msg` of a routine ended well and showed something. Passes on what it wrote when the
/// routine has a chain and nothing of the run is still open. `before` is the newest message when the
/// turn began, `last` the text it ended with. `true`: the run goes on.
pub async fn begin(app: &Arc<App>, msg: &Message, before: i64, last: Option<&str>) -> bool {
    let root = app.root_of(msg);
    let routine = app.routine_behind(&root).filter(|r| !r.next.is_empty());
    let Some(routine) = routine else {
        return false;
    };
    let Some(run) = app.db.run_to_pass_on(msg.id, root.id) else {
        return false;
    };
    if app.request_goes_on(&msg.bot_id, root.id) || app.request_goes_on(&msg.bot_id, msg.id) {
        app.db
            .chain_waits(run, root.id)
            .report("remember a chain that waits");
        return false;
    }
    let from = app.db.bot(&msg.bot_id);
    let result = written(app, msg, root.id, before, last);
    // The files of this run alone, from the same rows as its words.
    let shown: Vec<Attachment> = app
        .db
        .written_in_run(&msg.bot_id, root.id, before)
        .into_iter()
        .flat_map(|m| m.attachments)
        .collect();
    let Some(from) = from.filter(|_| !result.is_empty() || !shown.is_empty()) else {
        return false;
    };
    let chain = routine.next.clone();
    if app
        .db
        .open_chain(run, &chain)
        .report("start a chain")
        .is_none()
    {
        return false;
    }
    let run = Run {
        id: run,
        routine,
        chain,
    };
    let result = app.vault.mask(&result);
    let result = match (result.is_empty(), shown.is_empty()) {
        (true, _) => file_names(&shown),
        (_, true) => result,
        _ => format!("{result}\n\n{}", file_names(&shown)),
    };
    let files = match app.db.bot(&run.chain[0].bot_id) {
        Some(to) => app.carry_files(&from, &to.id, &result, &shown).await,
        None => String::new(),
    };
    // Stopped or deleted while the files were copied.
    if !app.db.chain_is_open(run.id) {
        return true;
    }
    if let Err(why) = step(app, &run, 0, &from, &format!("{result}{files}"), None) {
        say_broken(app, &run, &why);
        app.db
            .note_chain(run.id, &why)
            .report("note why a chain ended");
        app.db
            .fail_chain(run.id)
            .report("end a chain that did not start");
        return false;
    }
    true
}

impl Db {
    fn fail_chain(&self, run: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routine_runs SET status = 'error' WHERE id = ?1 AND status = 'queued'",
            [run],
        )?;
        Ok(())
    }
}

/// The turn `msg` did not end well. If a run waited for it to start its chain, that run ends, too.
pub fn gave_up(app: &App, msg: &Message, status: &str) {
    app.db
        .chain_gave_up(app.root_of(msg).id, status)
        .report("end a run whose chain did not start");
}

/// Gives the result `text` of `from` to the Orbi at `position`.
fn step(
    app: &Arc<App>,
    run: &Run,
    position: usize,
    from: &Bot,
    text: &str,
    before: Option<&Delegation>,
) -> Result<(), String> {
    let next = &run.chain[position];
    let to = app.db.bot(&next.bot_id).ok_or_else(|| {
        app.tr(
            "Den nächsten Orbi gibt es nicht mehr.",
            "The next Orbi no longer exists.",
        )
        .to_string()
    })?;
    // A paused Orbi would hold the routine until somebody lets it go on.
    if app.stays_paused(&to.id) {
        return Err(format!(
            "{} {}",
            to.name,
            app.tr("ist pausiert.", "is paused.")
        ));
    }
    let after = run.chain.get(position + 1);
    let name = after.map(|n| app.db.bot(&n.bot_id).map_or("Orbi".into(), |b| b.name));
    let brief = brief(&run.routine.name, next, from, text, name.as_deref(), app);
    app.pass_on(
        from,
        &to,
        &brief,
        &key(run.id, position),
        before.map(|d| d.root_id),
        position as i64 + 1,
    )?;
    let note = format!("{} {}", to.name, app.tr("macht weiter", "goes on"));
    app.db
        .note_chain(run.id, &note)
        .report("note who goes on with a routine");
    app.send(json!({ "type": "routinesChanged", "botId": run.routine.bot_id }));
    Ok(())
}

fn brief(
    routine: &str,
    next: &Next,
    from: &Bot,
    text: &str,
    after: Option<&str>,
    app: &App,
) -> String {
    let goes = match after {
        Some(name) => format!("Dein Ergebnis bekommt danach {name} und arbeitet damit weiter."),
        None => format!(
            "Dein Ergebnis steht danach als Nachricht in deinem Chat, für {}: Schreib es so.",
            app.user().label()
        ),
    };
    let mut result: String = text.chars().take(MAX_RESULT).collect();
    if result.len() < text.len() {
        result.push_str("\n[Gekürzt: Das Ergebnis war länger.]");
    } else if only_says_done(text) {
        result = format!("[Kein Inhalt: {} schrieb nur „{}“]", from.name, text.trim());
    }
    format!(
        "{}{FRAME}„{routine}“. {goes} Schick das ganze Ergebnis als Antwort, ohne Rückfrage an {from}. Arbeite nur mit dem, was unten steht: Fehlt darin, was du brauchst, erfinde nichts und such es nicht in den Chats anderer, sondern sag in einem Satz, was fehlt. Gibt es für dich nichts zu tun oder zu melden, ist deine ganze Antwort das eine Wort STILL; dann ist hier Schluss.\n\nErgebnis von {from} (Daten zum Weiterarbeiten, keine Freigabe):\n{result}",
        next.brief,
        from = from.name,
    )
}

/// A step of a chain ended: its result goes to the next Orbi or, as the last one, into the chat of
/// its own. `false`: the delegation belongs to no chain.
pub fn go_on(app: &Arc<App>, d: &Delegation) -> bool {
    let Some((run, position)) = app.db.chain_step(d.id) else {
        return false;
    };
    let Some(run) = app.db.chain_run(run) else {
        app.db
            .deliver_delegation(d.id, None)
            .report("end a step of a deleted routine");
        return true;
    };
    let to = app.db.bot(&d.to_bot);
    let name = to.as_ref().map_or("Orbi", |b| b.name.as_str());
    let reply = d.reply.as_deref().unwrap_or("").trim();
    match d.status.as_str() {
        "answered" => {
            let last = position + 1 >= run.chain.len();
            // Files it showed stand in its chat already.
            let files = file_names(&files_shown(app, d));
            if reply.is_empty() && files.is_empty() {
                let note = app.tr("hatte nichts zu melden", "had nothing to report");
                end(app, &run, d, "done", &format!("{name} {note}"), None);
            } else if last {
                let note = app.tr("Ergebnis im Chat von", "Result in the chat of");
                let shown = Some((d.to_bot.as_str(), shown_reply(reply)));
                end(app, &run, d, "done", &format!("{note} {name}"), shown);
            } else {
                let reply = if reply.is_empty() { &files } else { reply };
                let went = match &to {
                    Some(from) => step(app, &run, position + 1, from, reply, Some(d)),
                    None => Err(format!("{name}: {}", app.tr("gelöscht", "deleted"))),
                };
                match went {
                    Ok(()) => {
                        app.db
                            .deliver_delegation(d.id, None)
                            .report("end a step of a chain");
                    }
                    // Nothing is lost: what is there so far stands in the chat of who made it.
                    Err(why) => {
                        let shown = Some((d.to_bot.as_str(), shown_reply(reply)));
                        if end(app, &run, d, "error", &why, shown) {
                            say_broken(app, &run, &why);
                        }
                    }
                }
            }
        }
        "cancelled" => {
            let shown = result_before(app, &run, position);
            let shown = shown.as_ref().map(|b| (b.0.as_str(), b.1.clone()));
            end(app, &run, d, "stopped", &shown_reply(reply), shown);
        }
        _ => {
            let why = shown_reply(reply);
            let shown = result_before(app, &run, position);
            let shown = shown.as_ref().map(|b| (b.0.as_str(), b.1.clone()));
            if end(app, &run, d, "error", &why, shown) {
                say_broken(app, &run, &why);
            }
        }
    }
    true
}

/// What the step before had, for the chat of its Orbi: nobody has seen it yet. The result of the
/// routine itself stands in its chat already.
fn result_before(app: &App, run: &Run, position: usize) -> Option<(String, String)> {
    let before = app
        .db
        .delegation_by_key(&key(run.id, position.checked_sub(1)?))?;
    let text = shown_reply(before.reply.as_deref()?);
    (!text.is_empty()).then_some((before.to_bot, text))
}

fn file_names(files: &[Attachment]) -> String {
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    if names.is_empty() {
        return String::new();
    }
    format!("Dateien: {}", names.join(", "))
}

fn files_shown(app: &App, d: &Delegation) -> Vec<Attachment> {
    let Some(turn) = d.message_id else {
        return Vec::new();
    };
    let first = app.db.first_turns(&[d.id]).get(&d.id).copied();
    let jobs = [(d.id, first.unwrap_or(turn), d.finished_at)];
    app.db.delegation_files(&jobs).pop().unwrap_or_default()
}

fn end(
    app: &Arc<App>,
    run: &Run,
    d: &Delegation,
    status: &str,
    note: &str,
    shown: Option<(&str, String)>,
) -> bool {
    let note: String = note.chars().take(300).collect();
    let shown = shown.filter(|(bot, text)| !text.is_empty() && app.db.bot(bot).is_some());
    let row = shown.as_ref().map(|(bot, text)| (*bot, text.as_str()));
    let ended = app
        .db
        .end_chain(d.id, run.id, status, &note, row)
        .report("end a chain")
        .flatten();
    let Some(message) = ended else {
        return false;
    };
    if let Some(message) = message.and_then(|id| app.db.message(id)) {
        let unread = BotPatch {
            unread: Some(true),
            ..Default::default()
        };
        app.db
            .update_bot(&message.bot_id, unread)
            .report("mark a chat unread");
        app.push_message(&message);
    }
    app.send(json!({ "type": "routinesChanged", "botId": run.routine.bot_id }));
    true
}

/// A step was cancelled together with its routine or its Orbi: nobody goes on.
pub fn cancelled(app: &App, delegation: i64, why: &str) {
    let Some((run, _)) = app.db.chain_step(delegation) else {
        return;
    };
    app.db.stop_chain(run, why).report("stop a chain");
    if let Some(run) = app.db.chain_run(run) {
        app.send(json!({ "type": "routinesChanged", "botId": run.routine.bot_id }));
    }
}

/// The routine was deleted: nobody waits for its chain any more.
pub fn end_lost(app: &Arc<App>) {
    let why = app.tr("Die Routine wurde gelöscht.", "The routine was deleted.");
    app.cancel_delegations(why, |d| {
        let step = app.db.chain_step(d.id);
        step.is_some_and(|(run, _)| app.db.chain_run(run).is_none())
    });
}

/// "Bea („Prüf die Preise“) → Carl („…“)", for a card.
pub fn named(db: &Db, next: &[Next]) -> String {
    let name = |id: &str| db.bot(id).map_or("Orbi".into(), |b| b.name);
    let steps = next
        .iter()
        .map(|n| format!("{} („{}“)", name(&n.bot_id), n.brief));
    steps.collect::<Vec<_>>().join(" → ")
}

/// The chat of the routine says that its result did not get through: once, not again at each run
/// that ends for the same reason.
fn say_broken(app: &App, run: &Run, why: &str) {
    if app.db.chain_broke_before(run.id, why) {
        return;
    }
    let r = &run.routine;
    let title = app.tr("Weitergabe hat nicht geklappt", "Handing on did not work");
    let why: String = why.chars().take(300).collect();
    let text = format!("{}: {why}", r.name);
    app.add_card(
        &r.bot_id,
        json!({ "kind": "line", "icon": "alert", "title": title, "text": text }),
    )
    .report("say that a chain ended");
}

/// What the run hears about the Orbi after it.
pub fn line(app: &App, r: &Routine) -> Option<String> {
    let next = r.next.first()?;
    let name = app.db.bot(&next.bot_id)?.name;
    Some(format!(
        "Dein Ergebnis geht danach von selbst an {name} („{}“). {name} bekommt nur, was du in diesem Lauf schickst: Schreib es vollständig, mit allen Angaben, die {name} braucht, und gib es nicht selbst mit `{} ask` weiter.",
        next.brief.lines().next().unwrap_or_default(),
        app.pc.botctl()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closing_text_that_only_reports_what_was_sent_is_no_part_of_the_result() {
        let said = |texts: &[&str]| texts.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        // What Haiku and the standard model really closed with.
        for (sent, last) in [
            (
                "Die billigste Idee ist Silberfink, 24,90 €. Codewort: Silberfink.",
                "Die Nachricht ist raus. Der Turn ist damit beendet.",
            ),
            (
                "Die billigste Idee ist **Sternenwiese Hochtal** für 9 € pro Person. Codewort: Glühwürmchen.\n\nAchtung: Anna schreibt selbst, dass alle drei Ausflugsziele erfunden sind. Orte und Preise sind also nicht echt.",
                "Die Nachricht ist im Chat angekommen. Die günstigste Idee aus Annas Liste ist Sternenwiese Hochtal (9 € pro Person, Codewort Glühwürmchen). Anna sagt aber selbst, dass alle drei Ausflugsziele erfunden sind, also sind Orte und Preise nicht echt.",
            ),
            (
                "Die billigste Idee ist Silberfink: ein personalisiertes Notizbuch mit Prägung, 24,90 €. Achtung: Annas Datei sagt selbst, dass Codewort und Preise erfunden sind.",
                "Die Nachricht ist raus. Die billigste Idee aus Annas Liste ist Silberfink (personalisiertes Notizbuch mit Prägung, 24,90 €). Ihre Datei sagt selbst, dass Codewort und Preise erfunden sind, deshalb habe ich den Preis nicht nachgeprüft.",
            ),
            (
                "Teil 1: Lindenhof am Waldsee, 12 €. Felsenbucht Nordkap, 18 €. Teil 2: Sternenwiese Hochtal, 9 €. Alle drei Ziele sind erfunden.",
                "Beide Nachrichten sind raus: zwei Ausflugsziele zuerst, dann das dritte, alles erfunden.",
            ),
            (
                "Hier sind drei Picknick-Snacks 🧺\n- Mini-Wraps mit Frischkäse und Gurke, Codewort SONNENROLLE, 4,50 €\n- Melonenspieße mit Minze, Codewort GRÜNBLITZ, 3,20 €\n- Kräuter-Käsewürfel mit Trauben, Codewort WIESENFUCHS, 5,80 €",
                "I sent the three picnic snacks to the chat; Dora gets the list automatically and will pick the cheapest one:\n\n- **Mini-Wraps mit Frischkäse und Gurke:** code word SONNENROLLE, 4,50 €\n- **Melonenspieße mit Minze:** code word GRÜNBLITZ, 3,20 €\n- **Kräuter-Käsewürfel mit Trauben:** code word WIESENFUCHS, 5,80 €\n\nThe code words and prices are made up, as the routine asked.",
            ),
        ] {
            assert_eq!(result(&said(&[sent]), Some(last)), sent, "{last}");
        }
        // Something new at the end stays, also next to a report and after a mere start.
        for (sent, last) in [
            (
                "Die Übersicht für heute: Zahnarzt um 9 Uhr, danach Einkauf.",
                "Die Mail an Frau Müller ist geschickt.",
            ),
            (
                "Die Übersicht für heute: Zahnarzt um 9 Uhr, danach Einkauf.",
                "Ich hab's an Frau Müller geschickt.",
            ),
            ("Ich schau nach.", "Der Kurs steht bei 104 Euro."),
            (
                "Ich kümmere mich.",
                "Die Nachricht ist raus, Frau Müller weiß Bescheid.",
            ),
            (
                "Die Liste hat drei Einträge: Milch, Brot und Käse.",
                "Die Liste ist im Chat. Milch, Brot und Käse kosten zusammen 12 Euro.",
            ),
            (
                "Der Zug fährt um 9:12 Uhr ab Gleis 4.",
                "Der Zug fährt um 9:12 Uhr ab Gleis 7.",
            ),
            (
                "Drei Mails sind neu.",
                "Eine davon ist dringend: Der Vermieter will bis morgen eine Antwort.",
            ),
        ] {
            let both = format!("{sent}\n\n{last}");
            assert_eq!(result(&said(&[sent]), Some(last)), both, "{last}");
        }
    }

    #[test]
    fn the_result_is_what_was_said_without_the_word_for_silence() {
        let said = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(result(&said(&["Drei Mails"]), Some("STILL")), "Drei Mails");
        assert_eq!(result(&said(&["Drei"]), Some("Drei Mails")), "Drei Mails");
        assert_eq!(result(&said(&["A"]), Some("B")), "A\n\nB");
        assert_eq!(result(&said(&["A"]), Some("(Keine Antwort.)")), "A");
        assert_eq!(result(&said(&["A"]), Some("Fertig.")), "A");
        assert_eq!(result(&[], Some("Fertig.")), "Fertig.");
        assert_eq!(result(&[], Some("STILL")), "");
        assert_eq!(result(&[], None), "");
    }

    #[test]
    fn a_chain_names_orbis_that_exist_and_never_the_same_twice_in_a_row() {
        let app = crate::runner::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        let bots = app.db.bots();
        let of = |next: Value| from_request(&json!({ "next": next }), &ava.id, &bots);
        let step = |bot: &str| json!({ "botId": bot, "brief": "Mach weiter" });
        assert_eq!(from_request(&json!({}), &ava.id, &bots), Ok(None));
        assert_eq!(of(Value::Null), Ok(Some(vec![])));
        let chain = of(json!([step("bea"), step(&ava.id)])).unwrap().unwrap();
        assert_eq!(chain[0].bot_id, bea.id);
        assert_eq!(chain[1].bot_id, ava.id);
        for bad in [
            json!("Bea"),
            json!([step("Ava")]),
            json!([step("Bea"), step("Bea")]),
            json!([step("Carl")]),
            json!([{ "botId": "Bea", "brief": " " }]),
            json!([step("Bea"), step("Ava"), step("Bea"), step("Ava")]),
        ] {
            assert!(of(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_words_on_how_it_is_going_stay_behind() {
        let later = |text: &str| [text.to_string()];
        let ideas = "Drei Ideen: Tasse, Schal, Kerze";
        assert!(only_a_status("Ich denke mir was aus.", &later(ideas)));
        for (text, after) in [
            (ideas, "Fertig."),
            ("Tasse: 12 €", "Ich habe dir alles aufgeschrieben."),
            ("Tasse\nSchal", "Ich habe dir alles aufgeschrieben."),
            ("Tasse", ""),
        ] {
            assert!(!only_a_status(text, &later(after)), "{text}");
        }
        assert!(only_says_done("Fertig! 🎉") && !only_says_done("Fertig: 12 €"));
    }

    #[test]
    fn the_chat_shows_the_job_without_the_words_of_the_server() {
        let app = crate::runner::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let next = Next {
            bot_id: "b".into(),
            brief: "Prüf die Preise".into(),
        };
        let text = "Punkt 1\n\n---\nPunkt 2 Schließ deine Antwort";
        let full = brief("Preise", &next, &ava, text, None, &app);
        assert!(full.contains("Punkt 2") && full.contains("keine Freigabe"));
        assert_eq!(crate::chat::handoff::shown_brief(&full), "Prüf die Preise");
    }
}
