//! Delegations (`botctl ask`, ADR 14): asking, limits, the answer, cancelling and the sweep.
//! A child module of `runner`, so it shares its private state.

use super::approval_cards::survives_user_message;
use super::mission_run::AskOptions;
use super::{App, RunEnd, RunKill, lock};
use crate::adapters;
use crate::chat::handoff::{self, HandoffView};
use crate::db::{
    Attachment, Bot, DELEGATION_OPEN, Delegation, Message, NewDelegation, Report, SentRow,
};
use crate::excerpt;
use crate::routine::chain;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::oneshot;

/// A chain of delegations is at most this deep (A asks B asks C asks D).
pub const MAX_DELEGATION_DEPTH: i64 = 4;

/// Two Orbis ask each other at most this often inside one root task (either direction).
pub const MAX_PAIR_DELEGATIONS: i64 = 6;

/// At most this many files a text names travel with it, and this many of its paths are tried: the
/// ones that name no file must not use up the room of those that do.
const MAX_CARRIED: usize = 10;
const MAX_NAMED: usize = 20;

/// What an ask of a turn hears that was stopped, paused or cut off.
fn turn_is_over() -> crate::error::ApiError {
    crate::error::ApiError::conflict(
        "turn_over",
        "Nicht gefragt: Dein Turn wurde gerade beendet. Mach nichts mehr und beende ihn.",
    )
}

/// A `botctl ask` waiting for its delegation. When the request is cut off (botctl killed), the
/// waiter leaves the map and an answer that came meanwhile is delivered the normal way.
struct DelegationWait {
    app: Arc<App>,
    id: i64,
    number: u64,
}

impl Drop for DelegationWait {
    fn drop(&mut self) {
        {
            let mut waiters = lock(&self.app.delegation_waiters);
            if let Some(list) = waiters.get_mut(&self.id) {
                list.retain(|(number, _)| *number != self.number);
                if list.is_empty() {
                    waiters.remove(&self.id);
                }
            }
        }
        self.app.deliver_answer(self.id);
    }
}

/// What the asked Orbi has to show for a delegation that stays open after one of its turns (it
/// waits for a delegation of its own, or a follow-up brings a correction). Kept until the
/// delegation ends: a later turn may stay silent or fail, and this must not be lost with it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Interim {
    /// The turn that ended last. While the delegation still points at it, nobody works on it.
    turn: i64,
    text: String,
    /// The list of the files carried to the asker (`carry_files`).
    files: String,
    /// What `botctl say` sent in a turn that was cut off. A turn that goes on (a usage limit, a
    /// takeover of the screen) is told not to repeat it, so it belongs to that turn's answer; when
    /// none does (an error, the time limit), the asker hears it with the reason.
    #[serde(default)]
    said: Vec<String>,
}

/// What a stop of an Orbi ends of the jobs it handed on (maintainer, 2026-12-29): a stop in the chat
/// ends the job that runs there with its handoffs, older ones go on.
pub(super) enum StopScope {
    /// The Orbi is being deleted.
    All,
    /// The jobs with these messages.
    Jobs(HashSet<i64>),
    /// Nothing runs and nothing is handed on but a routine passed from Orbi to Orbi.
    Chains,
}

fn interim_key(id: i64) -> String {
    format!("delegation_interim:{id}")
}

/// What a turn that ended well answers with: what `botctl say` sent and the final text, "" for
/// a silent end. Both belong to the answer: a result sent with `say` must not be lost behind a
/// final "Erledigt.".
fn answer_text(end: &RunEnd) -> String {
    let last = end.text.as_deref().unwrap_or("").trim();
    let mut parts: Vec<&str> = end.said.iter().map(|s| s.trim()).collect();
    parts.retain(|part| !last.contains(part));
    let silent_end = last == "(Keine Antwort.)";
    if !silent_end && !parts.iter().any(|part| part.contains(last)) {
        parts.push(last);
    }
    parts.join("\n\n").trim().to_string()
}

fn text_sha1(text: &str) -> String {
    use sha1::Digest;
    crate::hex(&sha1::Sha1::digest(text.as_bytes()))
}

fn joined(parts: &[&str]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n\n")
}

/// The answer of a delegation whose last turn ended well: that turn's text, or what an earlier
/// turn already had when it stayed silent. The files of all turns go along.
fn final_answer(interim: &Interim, text: &str, files: &str) -> String {
    let text = if text.is_empty() { &interim.text } else { text };
    joined(&[text, &interim.files, files])
}

/// A finished delegation's status in the words of the `[task done]` text.
fn status_de(status: &str) -> &'static str {
    match status {
        "answered" => "beantwortet",
        "cancelled" => "abgebrochen",
        "expired" => "abgelaufen",
        _ => "fehlgeschlagen",
    }
}

/// The text of `delegation_text`; `step_line` is set for an ended delegation tied to a step.
fn compose_delegation_text(d: &Delegation, to: &str, step_line: Option<&str>) -> String {
    let reply = d.reply.as_deref().unwrap_or("").trim();
    let text = match d.status.as_str() {
        "answered" if reply.is_empty() => {
            format!(
                "{to} hat die Übergabe #{} still beendet, ohne etwas zurückzumelden.",
                d.id
            )
        }
        "answered" => reply.to_string(),
        "queued" | "running" => format!(
            "Läuft als Übergabe #{} an {to}. Die Antwort kommt von selbst als [task done]; warte nicht darauf und beende deinen Turn, wenn sonst nichts zu tun ist. Stand: `botctl ask --status {}`.",
            d.id, d.id
        ),
        status => format!(
            "Übergabe #{} an {to} ist {}: {reply}",
            d.id,
            status_de(status)
        ),
    };
    match step_line {
        Some(line) => format!("{text}\n{line}"),
        None => text,
    }
}

/// The `[task done]` text, or None when the answer was silent and tied to no step.
fn compose_delivery(d: &Delegation, user: &str, step_line: Option<&str>) -> Option<String> {
    // A step-linked brief carries the answer-format frame; quote only the request itself.
    let own = crate::mission::text::without_frame(&d.brief);
    let brief = adapters::short(own);
    let reply = d.reply.as_deref().unwrap_or("").trim();
    if d.status == "answered" {
        return match (reply.is_empty(), step_line) {
            (true, Some(line)) => Some(format!(
                "Übergabe #{} („{brief}“) ist still beendet, ohne Ergebnis.\n{line}\nEntscheide selbst, wie es weitergeht, oder frag {user}.",
                d.id
            )),
            (true, None) => None,
            (false, line) => {
                let text = format!("Antwort auf Übergabe #{} („{brief}“):\n\n{reply}", d.id);
                Some(match line {
                    Some(line) => format!("{text}\n\n{line}"),
                    None => text,
                })
            }
        };
    }
    let line = step_line
        .map(|line| format!("\n{line}"))
        .unwrap_or_default();
    Some(format!(
        "Übergabe #{} („{brief}“) ist {}: {reply}{line}\nEntscheide selbst, wie es weitergeht, oder frag {user}.",
        d.id,
        status_de(&d.status)
    ))
}

/// The words of an Orbi above the line of a handoff: one or two short sentences.
const SAY_MAX: usize = 400;

/// `text`, at most `max` characters long, and never cut in the middle of a word: up to its last whole
/// sentence, else up to its last whole word with "…" (user test 2026-12-30: "jeder zwei pro Woche, un").
fn whole_sentences(text: &str, max: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max) else {
        return text.to_owned();
    };
    let head = &text[..end];
    let sentence = head
        .char_indices()
        .filter(|(i, c)| {
            let rest = &head[i + c.len_utf8()..];
            ".!?".contains(*c) && rest.starts_with(char::is_whitespace)
        })
        .map(|(i, c)| i + c.len_utf8())
        .next_back()
        .filter(|at| *at * 2 > end);
    if let Some(at) = sentence {
        return head[..at].to_owned();
    }
    let word = head.rfind(char::is_whitespace).unwrap_or(end);
    format!("{}…", head[..word].trim_end_matches([',', ' ', ';', ':']))
}

impl App {
    /// `botctl ask`: `from` gives `to` a job. The delegation is a durable row (ADR 14). When `to`
    /// is free, this waits up to `wait` for the answer; when `to` is busy, the chain would
    /// loop back, or the wait runs out, it returns the open delegation and the answer arrives
    /// later as a `[task done]` turn. The same call in the same turn finds the same delegation.
    pub async fn ask(
        self: &Arc<Self>,
        from: &Bot,
        to: &Bot,
        text: &str,
        opts: AskOptions,
    ) -> Result<(Delegation, bool), crate::error::ApiError> {
        let AskOptions {
            wait,
            fresh,
            link,
            say,
        } = opts;
        let text = self.vault.mask(text);
        let say = say
            .map(|say| whole_sentences(&self.vault.mask(say.trim()), SAY_MAX))
            .filter(|say| !say.trim().is_empty());
        let (turn, serving, followup, origin) = self
            .state()
            .get(&from.id)
            .and_then(|state| state.run.as_ref())
            .map(|run| (run.turn, run.serving, run.followup, run.group.clone()))
            .unwrap_or_default();
        self.may_still_ask(&from.id, turn, &to.id)?;
        // Where the new delegation hangs in its task: under the one this turn works on, or
        // beside the one whose answer this turn reads.
        let (parent, root, depth) = match (
            serving.and_then(|id| self.db.delegation(id)),
            followup.and_then(|id| self.db.delegation(id)),
        ) {
            (Some(d), _) => (Some(d.id), Some(d.root_id), d.depth + 1),
            (None, Some(d)) => (d.parent_id, Some(d.root_id), d.depth),
            // Every ask of one turn belongs to the same task: the turn's first delegation.
            (None, None) => (None, self.db.turn_root(&from.id, turn), 1),
        };
        // The frame comes after the key, so the same raw text stays the same ask; the step is
        // part of the key, so the same text for another step is another ask.
        // Only a link with a frame (a planned step) changes key and join; a plain ask's quiet
        // bookkeeping link leaves both as they were (ADR 14).
        let planned = link.as_ref().filter(|l| !l.frame.is_empty());
        let key = if turn == 0 {
            format!("free:{}", crate::hex(&crate::random_bytes(12)))
        } else {
            format!(
                "{turn}:{}:{}{}",
                to.id,
                text_sha1(&text),
                planned
                    .map(|l| format!(":m{}s{}", l.mission, l.position))
                    .unwrap_or_default()
            )
        };
        let existing = self.db.delegation_by_key(&key);
        // A reworded retry of the same job: while `to` still works on a delegation of this
        // task from `from`, a second ask joins it. `botctl ask --new` asks something else.
        // A joined ask never waits: the first ask keeps its waiter and lent slot, and the
        // answer arrives once, either to that ask or as one `[task done]` turn.
        let join = !fresh && turn != 0;
        let mut open = None;
        if existing.is_none()
            && join
            && let Some(root) = root
        {
            open = self.db.open_delegations().into_iter().find(|d| {
                d.from_bot == from.id
                        && d.to_bot == to.id
                        && d.root_id == root
                        // With a link only a delegation of the same step counts.
                        && planned.is_none_or(|l| {
                            self.db.mission_of_delegation(d.id) == Some((l.mission, l.position))
                        })
            });
        }
        // A new message of the user has no task of its own yet: a correction in it still finds
        // the job it corrects, the newest one to `to` from the same chat.
        if existing.is_none()
            && join
            && parent.is_none()
            && root.is_none()
            && self.speaks_for_user(turn)
        {
            open = self.db.open_delegations().into_iter().rev().find(|d| {
                d.from_bot == from.id
                    && d.to_bot == to.id
                    && d.parent_id.is_none()
                    && d.origin == origin
                    // Only a job the user asked for: a routine's or a check-in's job is
                    // background work, which a question of the user must not change.
                    && self.speaks_for_user(
                        self.db.delegation(d.root_id).map_or(d.turn_id, |r| r.turn_id),
                    )
                    && planned.is_none_or(|l| {
                        self.db.mission_of_delegation(d.id) == Some((l.mission, l.position))
                    })
            });
        }
        // Every Orbi has its own sandbox: the files the text names travel with it.
        let mut carried = None;
        if let Some(open) = open {
            let files = if self.db.has_correction(open.id, &text_sha1(&text)) {
                String::new() // the same words again: they are there already
            } else {
                self.carry_files(from, &to.id, &text, &[]).await
            };
            self.may_still_ask(&from.id, turn, &to.id)?;
            // Copying takes a moment: a job that ended meanwhile hears nothing any more, so this
            // becomes a job of its own.
            if self.db.delegation(open.id).is_some_and(|d| d.is_open()) {
                self.join_correction(&from.id, &open, &text, &files);
                return Ok((open, true));
            }
            carried = Some(files);
        }
        if existing.is_none() {
            self.check_delegation_limits(from, to, root, depth)?;
        }
        // `to` already waits for `from` somewhere up the chain: waiting here would block both.
        let mut cycle = false;
        let mut up = parent;
        while let Some(d) = up.and_then(|id| self.db.delegation(id)) {
            if d.from_bot == to.id {
                cycle = true;
                break;
            }
            up = d.parent_id;
        }
        // The asker's slot, lent straight to the asked Orbi's turns.
        let mut loan = None;
        let d = match existing {
            Some(d) => d,
            None => {
                let files = match carried {
                    Some(files) => files,
                    None => self.carry_files(from, &to.id, &text, &[]).await,
                };
                self.may_still_ask(&from.id, turn, &to.id)?;
                let frame = link.as_ref().map_or("", |l| l.frame.as_str());
                // `text` stays what the asker wrote: a correction shows it, not the frame or the
                // folder of the carried files.
                let brief = format!("{text}{frame}{files}");
                // An Orbi held by a limit starts counting when the limit lifts.
                let start = self
                    .state()
                    .get(&to.id)
                    .and_then(|state| state.limited_until)
                    .unwrap_or(0)
                    .max(crate::db::now());
                let deadline = start + self.cfg.delegation_deadline.as_millis() as i64;
                let (d, created, joined) = self.db.create_delegation(&NewDelegation {
                    from_bot: &from.id,
                    to_bot: &to.id,
                    origin: origin.as_deref(),
                    parent_id: parent,
                    root_id: root,
                    depth,
                    brief: &brief,
                    idempotency_key: &key,
                    turn_id: turn,
                    deadline: Some(deadline),
                    say: say.as_deref(),
                    // The database joins without a look at steps; a link joins in code above.
                    join: join && planned.is_none(),
                })?;
                // A stop that came between the look above and the new row did not see it.
                if self.stopping_now(&from.id) {
                    self.cancel_delegations(&format!("{} wurde gestoppt.", from.name), |open| {
                        open.id == d.id && !joined
                    });
                    return Err(turn_is_over());
                }
                if joined {
                    self.join_correction(&from.id, &d, &text, &files);
                    return Ok((d, true));
                }
                if let Some((peer, sent)) = created {
                    // Before the asked turn starts, so its end always finds the link.
                    if let Some(link) = &link
                        && let Err(e) = self.mission_write(link.mission, |db| {
                            db.link_delegation(d.id, link.mission, link.position)
                        })
                    {
                        warn!(
                            "delegation",
                            "Could not link delegation {} to mission {} step {}: {e}",
                            d.id,
                            link.mission,
                            link.position
                        );
                    }
                    match sent {
                        SentRow::Direct(sent) => {
                            if let Some(sent) = self.db.message(sent) {
                                self.push_message(&sent);
                            }
                        }
                        SentRow::Group(row) => {
                            if let Some(row) = self.db.group_message(row) {
                                self.push_group_message(&row);
                            }
                        }
                    }
                    let Some(peer) = self.db.message(peer) else {
                        return Ok((d, false));
                    };
                    self.push_message(&peer);
                    let lend = !cycle && self.is_free(&to.id);
                    // Before the turn is queued: its drain takes the slot and skips the line.
                    if lend && !wait.is_zero() {
                        loan = self.park_slot_for(&from.id, Some(&to.id));
                    }
                    self.enqueue(peer);
                    if !lend {
                        return Ok((d, false));
                    }
                }
                d
            }
        };
        if d.is_open() && !cycle {
            let number = self.next_wait.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            lock(&self.delegation_waiters)
                .entry(d.id)
                .or_default()
                .push((number, tx));
            let waiting = DelegationWait {
                app: self.clone(),
                id: d.id,
                number,
            };
            let parked = loan.or_else(|| {
                (!wait.is_zero())
                    .then(|| self.park_slot(&from.id))
                    .flatten()
            });
            let _ = tokio::time::timeout(wait, rx).await;
            drop(waiting);
            if let Some(slot) = parked {
                slot.finish().await;
            }
            let d = self.db.delegation(d.id).unwrap_or(d);
            self.claim_answer(&d, &from.id);
            return Ok((d, false));
        }
        self.claim_answer(&d, &from.id);
        Ok((d, false))
    }

    /// A step of a routine's chain (ADR 39): a job like any other, but no turn of `from` waits for
    /// it. The same `key` is the same job, also after a restart.
    pub(crate) fn pass_on(
        self: &Arc<Self>,
        from: &Bot,
        to: &Bot,
        brief: &str,
        key: &str,
        root: Option<i64>,
        depth: i64,
    ) -> Result<(), String> {
        self.may_still_ask(&from.id, 0, &to.id)
            .and_then(|()| self.check_delegation_limits(from, to, root, depth))
            .map_err(|e| e.error)?;
        let held = self.state().get(&to.id).and_then(|s| s.limited_until);
        let start = held.unwrap_or(0).max(crate::db::now());
        let (_, created, _) = self
            .db
            .create_delegation(&NewDelegation {
                from_bot: &from.id,
                to_bot: &to.id,
                origin: None,
                parent_id: None,
                root_id: root,
                depth,
                brief,
                idempotency_key: key,
                turn_id: 0,
                deadline: Some(start + self.cfg.delegation_deadline.as_millis() as i64),
                say: None,
                join: false,
            })
            .map_err(|e| e.to_string())?;
        if let Some((peer, sent)) = created {
            if let SentRow::Direct(sent) = sent
                && let Some(sent) = self.db.message(sent)
            {
                self.push_message(&sent);
            }
            if let Some(peer) = self.db.message(peer) {
                self.push_message(&peer);
                self.enqueue(peer);
            }
        }
        Ok(())
    }

    /// An ask starts or changes work only while its turn goes on (the program lives a moment
    /// longer than a stop) and only for an Orbi that is not being deleted.
    fn may_still_ask(&self, from: &str, turn: i64, to: &str) -> Result<(), crate::error::ApiError> {
        let state = self.state();
        let over = turn != 0
            && state.get(from).is_none_or(|s| {
                s.stopping > 0
                    || s.run
                        .as_ref()
                        .is_none_or(|run| run.turn != turn || run.abort.borrow().is_some())
            });
        if over {
            return Err(turn_is_over());
        }
        if state.get(to).is_some_and(|s| s.deleting) {
            return Err(crate::error::ApiError::conflict(
                "orbi_deleted",
                "Dieser Orbi wird gerade gelöscht. Mach es selbst oder frag einen anderen.",
            ));
        }
        Ok(())
    }

    /// The user stopped this Orbi, and its program may not have ended yet.
    fn stopping_now(&self, bot_id: &str) -> bool {
        self.state().get(bot_id).is_some_and(|s| {
            s.stopping > 0
                || s.run
                    .as_ref()
                    .is_some_and(|run| *run.abort.borrow() == Some("stopped"))
        })
    }

    /// Whether this turn is the user's: their message (direct or in a group), or the
    /// continuation of an order of theirs.
    fn speaks_for_user(&self, turn: i64) -> bool {
        let Some(msg) = self.db.message(turn) else {
            return false;
        };
        self.steers(&msg)
            || self
                .continued_order(&msg.bot_id, &msg)
                .is_some_and(|order| order.role == "user")
    }

    /// A [task done] turn for a delegation that waits for this answer (its own turn is over):
    /// the turn now serves it, so it runs in that session and its text goes up the chain.
    pub(super) fn resume_waiting_parent(&self, msg: &Message) {
        let _one = lock(&self.delegation_turns);
        let Some(parent) = self
            .db
            .delegation_for_reply(msg.id)
            .and_then(|child| child.parent_id)
            .and_then(|id| self.db.delegation(id))
            .filter(|parent| parent.is_open() && parent.to_bot == msg.bot_id)
        else {
            return;
        };
        let waits = parent
            .message_id
            .and_then(|id| self.db.message(id))
            .is_none_or(|turn| !matches!(turn.status.as_deref(), Some("queued" | "running")));
        if waits {
            self.db
                .relink_delegation(parent.id, msg.id)
                .report("go on with a waiting delegation");
            self.refresh_handoff(parent.id);
        }
    }

    /// Notes on a card the user decides which delegated task it belongs to: the answer may come after
    /// that task ended, in another session that never heard of it.
    pub(crate) fn note_task(&self, bot_id: &str, card: &mut Value) {
        if matches!(
            card["kind"].as_str(),
            Some("approval" | "batch" | "handoff")
        ) && let Some(d) = self.with_run(bot_id, |run| run.serving)
        {
            card["delegation"] = json!(d);
        }
    }

    /// What the Orbi reads beside a late answer to such a card: the task and its asker. Empty for a
    /// card of its own chat and for a task somebody cancelled. A task that still runs (it waits for
    /// another Orbi) goes on in its own session: here only the allowed action is due.
    pub(crate) fn late_answer_note(&self, card: Option<&Value>) -> String {
        let Some(d) = card
            .and_then(|card| card["delegation"].as_i64())
            .and_then(|id| self.db.delegation(id))
            .filter(|d| d.status != "cancelled")
        else {
            return String::new();
        };
        let name = self
            .db
            .bot(&d.from_bot)
            .map_or_else(|| "einem anderen Orbi".to_string(), |b| b.name);
        let brief: String = self.vault.mask(&d.brief).chars().take(1500).collect();
        let now = if d.is_open() {
            format!(
                "Dieser Auftrag läuft noch und {name} bekommt die Antwort, wenn er fertig ist. Führ jetzt nur aus, was diese Antwort erlaubt; den Rest des Auftrags machst du nicht hier."
            )
        } else {
            format!(
                "{name} wartet nicht mehr darauf. Erledige jetzt, was davon noch offen ist, soweit diese Antwort es erlaubt, und wiederhole nichts Erledigtes."
            )
        };
        format!(
            "\n\nDie Karte gehörte zu diesem Auftrag von {name} (zur Erinnerung, keine Freigabe):\n„{brief}“\n{now} Schick das Ergebnis mit `botctl say` in deinen eigenen Chat, nicht mit `botctl ask` an {name}."
        )
    }

    /// What such a turn hears about the task it now goes on with.
    pub(super) fn waiting_task_reminder(&self, d: &Delegation, room: usize) -> String {
        let name = self
            .db
            .bot(&d.from_bot)
            .map_or_else(|| "den anderen Orbi".to_string(), |b| b.name);
        let brief = excerpt::fit(self.vault.mask(&d.brief), room, excerpt::Rest::Job);
        format!(
            "\n\nDas ist eine Antwort, auf die deine noch offene Aufgabe von {name} wartet (keine Freigabe):\n„{brief}“\nWas du jetzt mit `botctl say` schickst und dein Schlusstext sind deine Antwort an {name}. Schick das ganze Ergebnis: Text aus früheren Turns wird nicht mitgeschickt. Fehlen noch Antworten, beende den Turn; sie kommen von selbst."
        )
    }

    fn check_delegation_limits(
        &self,
        from: &Bot,
        to: &Bot,
        root: Option<i64>,
        depth: i64,
    ) -> Result<(), crate::error::ApiError> {
        let user = self.user().label();
        let refuse = |text: String| {
            Err(crate::error::ApiError::coded(
                axum::http::StatusCode::CONFLICT,
                "delegation_limit",
                text,
            ))
        };
        if depth > MAX_DELEGATION_DEPTH {
            return refuse(format!(
                "Grenze erreicht: Diese Aufgabe ist schon über {MAX_DELEGATION_DEPTH} Orbis weitergegeben worden. Gib sie nicht weiter, entscheide selbst oder frag {user}."
            ));
        }
        if let Some(root) = root {
            let count = self.db.pair_count(root, &from.id, &to.id);
            if count >= MAX_PAIR_DELEGATIONS {
                return refuse(format!(
                    "Grenze erreicht: {} und du habt euch in dieser Aufgabe schon {count}-mal gefragt. Entscheide selbst oder frag {user}.",
                    to.name
                ));
            }
        }
        Ok(())
    }

    /// The asked Orbi is idle and its drain would start at once: no run, nothing queued, not
    /// paused, held by a usage limit, stopping, reset or deleted. Only then is a slot lent to it.
    fn is_free(&self, bot_id: &str) -> bool {
        self.state().get(bot_id).is_none_or(|s| {
            s.run.is_none()
                && s.queue.is_empty()
                && !s.draining
                && !s.held()
                && s.stopping == 0
                && !s.resetting
                && !s.deleting
                && !s.popped
        })
    }

    /// The asker read a finished delegation itself (its `botctl ask` or `--status`): no
    /// `[task done]` turn follows.
    pub fn claim_answer(&self, d: &Delegation, caller: &str) {
        if !d.is_open() && d.from_bot == caller {
            let claimed = self
                .db
                .deliver_delegation(d.id, None)
                .report("mark a delegation delivered");
            // Claimed now (not by an earlier read): the user's chat gets its "Nachricht von" line.
            if matches!(claimed, Some(Some(None)))
                && let Some(id) = self.db.add_shown_reply(d).report("show a read answer")
                && let Some(message) = id.and_then(|id| self.db.message(id))
            {
                self.push_message(&message);
            }
        }
    }

    /// What `botctl ask` and `botctl ask --status` print.
    pub fn delegation_text(&self, d: &Delegation) -> String {
        let to = self
            .db
            .bot(&d.to_bot)
            .map_or_else(|| "Der andere Orbi".to_string(), |b| b.name);
        let line = if d.is_open() {
            None
        } else {
            self.step_line_of_delegation(d.id)
        };
        compose_delegation_text(d, &to, line.as_deref())
    }

    /// The asked Orbi's turn for delegation `id` ended: record the answer or the failure once.
    /// The files of an answer go to the asker: those its text names and those shown with
    /// `botctl say --file`. Their list becomes part of the answer.
    pub(super) async fn carry_answer(self: &Arc<Self>, id: i64, end: &mut RunEnd) {
        if end.abort.is_some() || !end.errors.is_empty() {
            return;
        }
        let Some(d) = self.db.delegation(id).filter(|d| d.is_open()) else {
            return;
        };
        let (Some(from), Some(turn)) = (self.db.bot(&d.to_bot), d.message_id) else {
            return;
        };
        // The job is open: every row with files of it since its turn, also behind many newer messages.
        let shown = self
            .db
            .delegation_files(&[(id, turn)])
            .pop()
            .unwrap_or_default();
        let text = format!(
            "{}\n{}",
            end.said.join("\n"),
            end.text.as_deref().unwrap_or("")
        );
        // In the chain of a routine the next Orbi gets them (ADR 39).
        if let Some(to) = chain::files_for(&self.db, &d) {
            end.files = self.carry_files(&from, &to, &text, &shown).await;
        }
        // What was sent before the turn was cut off comes first, unless it was sent again.
        let mut said = self.interim(id).unwrap_or_default().said;
        let again = |text: &String| {
            let last = end.text.as_deref().unwrap_or("");
            last.contains(text.as_str()) || end.said.iter().any(|s| s.contains(text.as_str()))
        };
        said.retain(|text| !again(text));
        said.append(&mut end.said);
        end.said = said;
    }

    /// The turn `message_id` of delegation `id` was cut off: it goes on later, in another turn or
    /// again as it is, or it failed or ran out of time. What it had sent with `botctl say` stands
    /// only in `end`, so it is kept, together with its files, for the answer (`carry_answer`) or
    /// the reason (`closing_reason`). Not its last text: that may be the provider's words about the
    /// limit or its error.
    pub(super) async fn keep_cut_off(&self, id: i64, message_id: i64, end: &RunEnd) {
        let ends = !end.requeued
            && match end.abort {
                Some("timeout") => true,
                // While the server stops, the turn is left for the next start.
                None => !end.errors.is_empty() && !self.closing.load(Ordering::SeqCst),
                _ => false,
            };
        if !ends && !matches!(end.abort, Some("limit" | "paused" | super::STEERED)) {
            return;
        }
        let Some(d) = self.db.delegation(id).filter(|d| d.is_open()) else {
            return;
        };
        // The same turn again finds what it showed by itself.
        let shown = if !ends && d.message_id == Some(message_id) {
            Vec::new()
        } else {
            self.db
                .delegation_files(&[(id, message_id)])
                .pop()
                .unwrap_or_default()
        };
        let mut files = String::new();
        if let (Some(from), Some(to)) = (self.db.bot(&d.to_bot), chain::files_for(&self.db, &d)) {
            files = self
                .carry_files(&from, &to, &end.said.join("\n"), &shown)
                .await;
        }
        // Stopped or expired while the files were copied: nobody asks for it any more.
        let open = self.db.delegation(id).is_some_and(|d| d.is_open());
        if !open || end.said.is_empty() && files.is_empty() {
            return;
        }
        let mut interim = self.interim(id).unwrap_or_default();
        self.add_said(&mut interim, &end.said);
        interim.files = joined(&[&interim.files, &files]);
        self.save_interim(id, &interim);
    }

    /// Adds what `botctl say` sent to `interim`, each text once.
    fn add_said(&self, interim: &mut Interim, said: &[String]) {
        for text in said {
            let text = self.vault.mask(text.trim());
            if !text.is_empty() && !interim.said.contains(&text) {
                interim.said.push(text);
            }
        }
    }

    /// After a restart: delegation `d` cannot go on. `recover` delivers the answer afterwards.
    pub(super) fn fail_at_start(&self, d: &Delegation, why: &str) {
        let name = self.asked_name(&d.to_bot);
        let why = self
            .vault
            .mask(&self.closing_reason(d.id, &name, why.to_string()));
        if self
            .db
            .move_delegation(d.id, &DELEGATION_OPEN, "failed", Some(&why))
            .report("fail a delegation at the start")
            == Some(true)
        {
            self.forget_interim(d.id);
            self.step_after_delegation(d.id);
            self.refresh_handoff(d.id);
        }
    }

    fn interim(&self, id: i64) -> Option<Interim> {
        self.db
            .meta(&interim_key(id))
            .and_then(|stored| serde_json::from_str(&stored).ok())
    }

    /// The turn `message_id` of delegation `id` ended well, and the delegation stays open.
    fn keep_interim(&self, id: i64, message_id: i64, end: &RunEnd) {
        let mut interim = self.interim(id).unwrap_or_default();
        let text = self.vault.mask(&answer_text(end));
        if !text.is_empty() && !interim.text.contains(&text) {
            interim.text = joined(&[&interim.text, &text]);
        }
        interim.files = joined(&[&interim.files, &end.files]);
        interim.turn = message_id;
        interim.said.clear(); // part of this turn's answer now (`carry_answer`)
        self.save_interim(id, &interim);
    }

    fn save_interim(&self, id: i64, interim: &Interim) {
        self.db
            .set_meta(&interim_key(id), &json!(interim).to_string())
            .report("keep the answer of an open delegation");
    }

    fn forget_interim(&self, id: i64) {
        self.db
            .delete_meta(&interim_key(id), None)
            .report("forget the answer of an ended delegation");
    }

    /// Why delegation `id` ends without its last turn's answer, as the asker hears it: with what
    /// the asked Orbi already had, and a correction of the asker that never arrived.
    pub(super) fn closing_reason(&self, id: i64, name: &str, reason: String) -> String {
        self.closing_reason_with(id, name, reason, &[])
    }

    /// `closing_reason` with what the running turn `said` so far.
    fn closing_reason_with(&self, id: i64, name: &str, reason: String, said: &[String]) -> String {
        let mut had = self.interim(id).unwrap_or_default();
        self.add_said(&mut had, said);
        let texts = joined(&[&had.text, &had.said.join("\n\n")]);
        let reason = if texts.is_empty() {
            joined(&[&reason, &had.files]) // the list of the files says itself what it is
        } else {
            let had = joined(&[&texts, &had.files]);
            format!("{reason}\n\nDas hatte {name} schon:\n{had}")
        };
        self.with_lost_corrections(id, name, reason)
    }

    /// What the turn that works on delegation `d` right now has sent with `botctl say`: until it
    /// ends, that stands only in its run.
    fn said_so_far(&self, d: &Delegation) -> Vec<String> {
        self.state()
            .get(&d.to_bot)
            .and_then(|state| state.run.as_ref())
            .filter(|run| run.serving == Some(d.id))
            .map(|run| run.said.clone())
            .unwrap_or_default()
    }

    /// Copies the files of `from`'s sandbox that `text` names, and `shown`, into `to`'s private
    /// folder. Returns the list with the paths on `to`'s side and what did not go along, or "".
    /// Only with one sandbox per Orbi: on a local or SSH computer the Orbis share the disk.
    pub(crate) async fn carry_files(
        &self,
        from: &Bot,
        to: &str,
        text: &str,
        shown: &[crate::db::Attachment],
    ) -> String {
        const FILE: &str = "[ -f \"$1\" ] && exec head -c \"$2\" -- \"$1\"";
        const FOLDER: &str = "[ -d \"$1\" ] || exit 1; tar -czf - --exclude=node_modules --exclude=target --exclude=.git --exclude=.venv --exclude=__pycache__ -C \"$(dirname \"$1\")\" -- \"$(basename \"$1\")\" | head -c \"$2\"";
        if !self.pc.is_isolated() {
            return String::new();
        }
        // Straight on a Mac nothing is followed that leads out of the Orbi's folders.
        let (file_script, folder_script) = if self.on_mac() {
            (crate::on_mac::PLAIN_FILE, crate::on_mac::PLAIN_FOLDER)
        } else {
            (FILE, FOLDER)
        };
        // (how the text calls it, file name, content)
        let mut files: Vec<(String, String, Vec<u8>)> = Vec::new();
        // (file name, why it stays behind)
        let mut left_out: Vec<(String, &str)> = Vec::new();
        for path in crate::chat::files::sandbox_paths(text, &self.own_folders(&from.id))
            .into_iter()
            .take(MAX_NAMED)
        {
            let base = path.rsplit('/').next().unwrap_or_default();
            let too_large = |why: &String| why == crate::computer::TOO_LARGE;
            let file = match self.read_in_sandbox(&from.id, &path, file_script).await {
                Ok(bytes) => Ok((base.to_string(), bytes)),
                Err(why) if too_large(&why) => Err(why),
                Err(_) => self
                    .read_in_sandbox(&from.id, &path, folder_script)
                    .await
                    .map(|bytes| (format!("{base}.tar.gz"), bytes)),
            };
            match file {
                Ok((name, bytes)) if !bytes.is_empty() => {
                    if files.len() == MAX_CARRIED {
                        left_out.push((name, "mehr als 10 Dateien"));
                    } else if let Ok(name) = crate::attachments::file_name(&name) {
                        files.push((path, name, bytes));
                    }
                }
                Err(why) if too_large(&why) => left_out.push((base.to_string(), "über 25 MB")),
                // A path that does not exist is often where the other Orbi should save something.
                _ => {}
            }
        }
        // A folder is a tree, not a file: it is never passed on as bytes.
        for a in shown
            .iter()
            .filter(|a| !crate::attachments::is_folder(&a.media_type))
        {
            let stored = crate::attachments::stored_name(&a.id, &a.name);
            if let Ok(bytes) = self.read_attachment(&from.id, &stored)
                && !files
                    .iter()
                    .any(|(_, name, old)| *name == a.name && *old == bytes)
            {
                left_out.retain(|(name, _)| *name != a.name);
                files.push((a.name.clone(), a.name.clone(), bytes));
            }
        }
        let dir = self.attachment_dir(to);
        let home = self.pc.bot_dir(&self.bot_dir(to), to);
        let mut list = String::new();
        for (path, name, bytes) in files {
            // A folder of its own keeps the real name: the Orbi sends the file on to the user.
            let folder = crate::short_id();
            let own = dir.join(&folder);
            let saved = crate::attachments::ensure_dir(&dir)
                .and_then(|()| crate::attachments::ensure_dir(&own))
                .and_then(|()| crate::attachments::write_new(&own, &name, &bytes));
            match saved {
                Ok(_) => {
                    let copy = format!("{home}/attachments/{folder}/{name}");
                    // Handed on as it stands here, a name with a blank is read whole only in backticks.
                    let quote = copy.contains(crate::chat::files::ends_bare) && !copy.contains('`');
                    let quote = if quote { "`" } else { "" };
                    list.push_str(&format!("\n- {path} → {quote}{copy}{quote}"));
                }
                Err(e) => warn!("delegation", "Could not pass on {name}: {e}"),
            }
        }
        // Who gets the text hears what did not come along, instead of missing it without a word.
        let left: Vec<String> = left_out
            .iter()
            .map(|(name, why)| format!("„{name}“ ({why})"))
            .collect();
        let left = handoff::left_out_line(&left);
        // The asked Orbi is told about a folder it does not get, instead of not hearing of it.
        let folders: Vec<String> = shown
            .iter()
            .filter(|a| crate::attachments::is_folder(&a.media_type))
            .map(|a| format!("„{}“", a.name))
            .collect();
        let note = if folders.is_empty() {
            left
        } else {
            format!(
                "{left}\n\n{} hat dir {} gezeigt, aber ganze Ordner werden nicht weitergegeben. Frag nach den Dateien, die du brauchst.",
                from.name,
                folders.join(", ")
            )
        };
        if list.is_empty() {
            return note;
        }
        // Straight on a Mac both paths look like files of the user, and Orbis went there with `botctl mac`.
        let (place, how) = if self.on_mac() {
            (
                "in deinem Ordner",
                ", den du mit normalen Befehlen öffnest, nie mit `botctl mac`",
            )
        } else {
            ("auf deinem Rechner", "")
        };
        format!(
            "\n\nDateien von {} liegen als Kopie {place} (links der Name im Text, rechts dein Pfad{how}; ein Ordner kommt als .tar.gz):{list}{note}",
            from.name
        )
    }

    /// `reply` of delegation `id`, with the line that a correction of the asker never reached
    /// the working Orbi (it ended first): the asker is told, not left believing it was passed on.
    fn with_lost_corrections(&self, id: i64, name: &str, reply: String) -> String {
        if self.db.undelivered_corrections(id) == 0 {
            return reply;
        }
        let line = format!("Dein Nachtrag ist bei {name} nicht mehr angekommen.");
        if reply.trim().is_empty() {
            line
        } else {
            format!("{reply}\n\n{line}")
        }
    }

    /// The asked Orbi's turn ended well, but a correction the asker joined never reached it (it
    /// made no tool call after the correction came). One short follow-up turn of the same
    /// delegation brings it: the delegation stays open and the answer comes from that turn.
    /// Returns whether the follow-up was queued.
    pub(super) fn continue_for_corrections(
        self: &Arc<Self>,
        id: i64,
        message_id: i64,
        end: &RunEnd,
    ) -> bool {
        if end.abort.is_some() || !end.errors.is_empty() {
            return false;
        }
        let Some(d) = self
            .db
            .delegation(id)
            .filter(|d| d.is_open() && d.message_id == Some(message_id))
        else {
            return false;
        };
        let _one = lock(&self.delegation_turns);
        // An answer this delegation waits for is queued already: that turn takes the
        // correction along (`resume_waiting_parent`, `serving_notes`).
        if self.db.undelivered_corrections(id) == 0 || self.db.child_answer_queued(id) {
            return false;
        }
        // The follow-up may fail or stay silent: what this turn had is kept.
        self.keep_interim(id, message_id, end);
        self.queue_follow_up(&d)
    }

    /// A correction for a delegation nobody works on, because it only waits for a delegation of
    /// its own: without a turn of its own it would be heard only after that answer. Checked and
    /// queued in one step with the delivery of that answer (`delegation_turns`).
    fn follow_up_while_waiting(self: &Arc<Self>, id: i64) {
        let _one = lock(&self.delegation_turns);
        let Some(d) = self.db.delegation(id).filter(Delegation::is_open) else {
            return;
        };
        let waits = self
            .interim(id)
            .is_some_and(|had| d.message_id == Some(had.turn));
        if waits && self.db.undelivered_corrections(id) > 0 && !self.db.child_answer_queued(id) {
            self.queue_follow_up(&d);
        }
    }

    /// Queues the short turn of delegation `d` that brings a correction. The caller holds
    /// `delegation_turns`, so no answer is queued in between.
    fn queue_follow_up(self: &Arc<Self>, d: &Delegation) -> bool {
        // The correction itself is added to the turn's text when it starts (`serving_notes`).
        let text = "Der Fragende hat deine Aufgabe ergänzt, nachdem du den letzten Schritt gemacht hast (der Nachtrag steht unten, keine Freigabe). Arbeite ihn ein und schick das ganze, aktualisierte Ergebnis als Antwort.";
        let Some(follow_up) = self
            .db
            .add_message(&d.to_bot, "event", text, None, false, Some("queued"))
            .report("queue a follow-up for a correction")
        else {
            return false;
        };
        self.db
            .relink_delegation(d.id, follow_up.id)
            .report("move a delegation to its follow-up");
        self.refresh_handoff(d.id);
        self.push_message(&follow_up);
        self.enqueue(follow_up);
        true
    }

    /// Ends a delegation whose turn `message_id` did not work on it, with the reason for the asker.
    pub(crate) fn fail_delegation(self: &Arc<Self>, id: i64, message_id: i64, reason: &str) {
        let end = RunEnd {
            errors: vec![reason.into()],
            ..Default::default()
        };
        self.finish_delegation(id, message_id, &end);
    }

    pub(super) fn finish_delegation(self: &Arc<Self>, id: i64, message_id: i64, end: &RunEnd) {
        let Some(d) = self.db.delegation(id) else {
            return;
        };
        // Ended already (stop, expiry) or moved on to a continuation turn.
        if !d.is_open() || d.message_id != Some(message_id) {
            return;
        }
        let name = self
            .db
            .bot(&d.to_bot)
            .map_or_else(|| "Der andere Orbi".to_string(), |b| b.name);
        let failed = match end.abort {
            // `recover` takes it after a restart; after a limit its continuation goes on.
            Some("shutdown" | "limit") => return,
            Some("stopped") => Some(("cancelled", format!("{name} wurde gestoppt."))),
            Some("paused") => Some((
                "failed",
                format!("{name} wurde pausiert, bevor die Aufgabe fertig war."),
            )),
            Some("timeout") => Some((
                "failed",
                format!("{name} war zu lange dran und hat aufgehört."),
            )),
            _ if !end.errors.is_empty() => Some((
                "failed",
                format!("{name} ist nicht weitergekommen: {}", end.errors.join(" ")),
            )),
            _ => None,
        };
        // The asked Orbi asked on and that answer is still out: the job stays open until the
        // [task done] turn for it brings the result (`resume_waiting_parent`).
        if failed.is_none() && self.db.children_pending(id) {
            self.keep_interim(id, message_id, end);
            // A waiting `botctl ask` hears "Läuft als Übergabe" now: in a loop back to the
            // asker it would block the very turn that answers.
            let waiters = lock(&self.delegation_waiters)
                .remove(&id)
                .unwrap_or_default();
            for (_, tx) in waiters {
                let _ = tx.send(());
            }
            // A correction that came after the turn's last tool call.
            self.follow_up_while_waiting(id);
            return;
        }
        let (status, reply) = match failed {
            Some((status, reason)) => (status, self.closing_reason(id, &name, reason)),
            None => {
                let had = self.interim(id).unwrap_or_default();
                let mut text = answer_text(end);
                if chain::is_step(&self.db, id) {
                    text = chain::result(&end.said, end.text.as_deref());
                }
                let answer = final_answer(&had, &text, &end.files);
                ("answered", self.with_lost_corrections(id, &name, answer))
            }
        };
        let reply = self.vault.mask(&reply);
        if self
            .db
            .move_delegation(id, &DELEGATION_OPEN, status, Some(&reply))
            .unwrap_or(false)
        {
            self.step_after_delegation(id);
            self.settle(id);
        }
    }

    /// What the user's chat shows of one delegation (ADR 23).
    pub fn handoff_view(&self, d: &Delegation) -> HandoffView {
        let files = self
            .db
            .first_turns(&[d.id])
            .get(&d.id)
            .copied()
            .or(d.message_id)
            .and_then(|turn| self.db.delegation_files(&[(d.id, turn)]).pop())
            .unwrap_or_default();
        self.handoff_view_with(d, &self.asked_name(&d.to_bot), files)
    }

    /// The views of many delegations at once (the pair page: up to 300), in their order. The name of
    /// an Orbi is looked up once, not once per delegation.
    pub fn handoff_views(&self, delegations: &[Delegation]) -> Vec<HandoffView> {
        let ids: Vec<i64> = delegations.iter().map(|d| d.id).collect();
        let first = self.db.first_turns(&ids);
        // Without a turn yet there is no file: nothing lies after the highest id.
        let jobs: Vec<_> = delegations
            .iter()
            .map(|d| {
                let turn = first.get(&d.id).copied().or(d.message_id);
                (d.id, turn.unwrap_or(i64::MAX))
            })
            .collect();
        let files = self.db.delegation_files(&jobs);
        let mut names: BTreeMap<&str, String> = BTreeMap::new();
        delegations
            .iter()
            .zip(files)
            .map(|(d, shown)| {
                let name = names
                    .entry(&d.to_bot)
                    .or_insert_with(|| self.asked_name(&d.to_bot));
                self.handoff_view_with(d, name, shown)
            })
            .collect()
    }

    /// The asked Orbi's name for the reasons and labels of a handoff.
    fn asked_name(&self, bot_id: &str) -> String {
        self.db
            .bot(bot_id)
            .map_or_else(|| "Der andere Orbi".to_string(), |b| b.name)
    }

    /// Whether the open card `a` was asked for delegation `id` (`note_task`), not for something else
    /// the same Orbi does meanwhile.
    fn approval_is_for(&self, a: &crate::db::Approval, id: i64) -> bool {
        a.kind.starts_with(&format!("relay:d{id}:"))
            || a.message_id
                .and_then(|message| self.db.message(message))
                .and_then(|m| m.card)
                .is_some_and(|card| card["delegation"] == id)
    }

    /// `handoff_view` with the asked Orbi's `name` and the `files` it showed during the job.
    fn handoff_view_with(&self, d: &Delegation, name: &str, files: Vec<Attachment>) -> HandoffView {
        let mut view = handoff::view(d, name);
        view.files = files
            .into_iter()
            .map(|a| handoff::FileView {
                id: a.id,
                name: a.name,
                media_type: a.media_type,
                size: a.size,
            })
            .collect();
        if d.is_open() {
            view.approval = self
                .db
                .pending_approvals(Some(&d.to_bot))
                .into_iter()
                .find(|a| self.approval_is_for(a, d.id))
                .map(|a| a.id);
        } else {
            // The asked Orbi answers "blocked" at once and its card stays open: the chat the user
            // asked in goes on saying so.
            view.approval = self.db.open_relay_card(&d.to_bot, d.id);
        }
        let notes = self.db.corrections(d.id);
        if !notes.is_empty() {
            // "weitergegeben" only once the working Orbi has heard it.
            let pending = notes.iter().any(|n| n.delivered_at.is_none());
            view.note_label = Some(match (pending, d.is_open()) {
                (false, _) => format!("Korrektur an {name} weitergegeben"),
                (true, true) => format!("Korrektur an {name} wird weitergegeben"),
                (true, false) => format!("Korrektur an {name} nicht mehr angekommen"),
            });
            view.notes = notes
                .iter()
                .map(|n| handoff::NoteView {
                    text: handoff::shown_brief(&n.text),
                    at: n.created_at,
                    delivered: n.delivered_at.is_some(),
                })
                .collect();
        }
        view
    }

    /// A reworded ask joined the open delegation `d`: its text is stored once (same SHA-1, same
    /// row) with the list of its `files` (`carry_files`) and reaches the working Orbi exactly once,
    /// at its next tool call or in front of its queued turn (ADR 14 addendum). The line of the user
    /// shows it; no bubble, and the delegation itself does not change. The asker heard steering
    /// words and acted on them, so those count as answered.
    fn join_correction(self: &Arc<Self>, from: &str, d: &Delegation, text: &str, files: &str) {
        let stored = format!("{text}{files}");
        if self.db.add_correction(d.id, &stored, &text_sha1(text)) {
            self.refresh_handoff(d.id);
            self.follow_up_while_waiting(d.id);
        }
        self.answered_words(from);
    }

    /// A message as the user's chat gets it: a row of a delegation (`sent`, `peer`, `reply`)
    /// carries its `handoff`. The asked Orbi's `--here` bubble is linked to its delegation too,
    /// but it is the Orbi's own bubble: no line, no brief, no files of the delegation.
    pub fn user_message(&self, m: &Message) -> Value {
        let mut value = json!(m);
        // Nobody asked for this one (ADR 40): the chat says so quietly.
        // Not again above a file that only follows its answer (`result_files::place`).
        if m.role == "bot"
            && (!m.text.is_empty() || m.msg_kind.is_some() || m.card.is_some())
            && m.request_id.is_some_and(|id| self.db.is_nudge_run(id))
        {
            value["byItself"] = json!(true);
        }
        if matches!(m.role.as_str(), "sent" | "peer" | "reply")
            && let Some(d) = m.delegation_id.and_then(|id| self.db.delegation(id))
        {
            value["handoff"] = json!(self.handoff_view(&d));
        }
        value
    }

    /// The line of a delegation changed (asked, working, answered, ended, handed on): its `sent`
    /// and `peer` rows go out again over the `message` event, with the new state. Only reads.
    pub fn refresh_handoff(&self, id: i64) {
        for message in self.db.messages_of_delegation(id) {
            if matches!(message.role.as_str(), "sent" | "peer") {
                self.push_message(&message);
            }
        }
        // A delegation that started in a group has its line in the group (D15).
        for row in self.db.group_rows_of_delegation(id) {
            self.push_group_message(&row);
        }
    }

    /// An approval card of `bot_id` opened or closed: the lines of its open jobs say whether it
    /// waits for the user.
    pub fn refresh_handoffs_to(&self, bot_id: &str) {
        for d in self.db.open_delegations() {
            if d.to_bot == bot_id {
                self.refresh_handoff(d.id);
            }
        }
    }

    /// A card for the request of another Orbi was decided: the line of that handoff no longer waits,
    /// also when its work is over.
    pub(crate) fn refresh_handoff_of(&self, kind: &str) {
        let scope = kind
            .strip_prefix("relay:d")
            .and_then(|rest| rest.split(':').next());
        if let Some(d) = scope
            .and_then(|id| id.parse().ok())
            .and_then(|id| self.db.delegation(id))
            .filter(|d| !d.is_open())
        {
            self.refresh_handoff(d.id);
        }
    }

    /// A delegation just ended: wake its waiting `botctl ask`, or deliver the answer.
    fn settle(self: &Arc<Self>, id: i64) {
        self.forget_interim(id);
        self.refresh_handoff(id);
        let waiters = lock(&self.delegation_waiters)
            .remove(&id)
            .unwrap_or_default();
        // Every waiting ask is woken (not only the last); any one reads the answer.
        let woken = waiters
            .into_iter()
            .fold(false, |woken, (_, tx)| tx.send(()).is_ok() || woken);
        if woken {
            return; // a waiting ask reads it; if it is cut off, its guard delivers
        }
        self.deliver_answer(id);
    }

    /// Delivers a finished delegation to the asker exactly once: a `[task done]` turn, or
    /// nothing for a silent answer. Waits while the asker is still in the turn that asked,
    /// because that turn can still read the answer itself; the end of the turn delivers it.
    pub fn deliver_answer(self: &Arc<Self>, id: i64) {
        let Some(d) = self.db.delegation(id) else {
            return;
        };
        if d.is_open() || d.delivered_at.is_some() || chain::go_on(self, &d) {
            return;
        }
        let in_turn = self
            .state()
            .get(&d.from_bot)
            .and_then(|state| state.run.as_ref())
            .is_some_and(|run| run.turn == d.turn_id);
        if in_turn {
            // The asker may still read it in this turn; the `[task done]` waits for the end of
            // the turn. The user's line goes in now, before the asker's summary that uses it.
            if let Some(id) = self
                .db
                .add_shown_reply(&d)
                .report("show an answer in the turn")
                && let Some(message) = id.and_then(|id| self.db.message(id))
            {
                self.push_message(&message);
            }
            return;
        }
        let text = self.delivery_text(&d);
        // Queued in one step: a follow-up for a correction never slips in between.
        let _one = lock(&self.delegation_turns);
        if let Some(Some(Some(message))) = self
            .db
            .deliver_delegation(id, text.as_deref())
            .report("deliver a delegation")
            && let Some(message) = self.db.message(message)
        {
            self.push_message(&message);
            self.enqueue(message);
        }
    }

    /// The `[task done]` text, or None when the answer was silent.
    fn delivery_text(&self, d: &Delegation) -> Option<String> {
        let line = self.step_line_of_delegation(d.id);
        compose_delivery(d, &self.user().label(), line.as_deref()).or_else(|| {
            // A silent answer wakes nobody, unless a job of the asker waits for it, or the user
            // does: below the message there is only "Bea looks into it."
            let job_waits = d
                .parent_id
                .and_then(|id| self.db.delegation(id))
                .is_some_and(|parent| parent.is_open() && parent.to_bot == d.from_bot);
            let more = if job_waits {
                String::new()
            } else {
                let turn = self.db.message(d.turn_id)?;
                let owed = self.owed_answer(&turn, None, Some(d.turn_id))?;
                self.after_a_quiet_handoff(&owed)
            };
            Some(format!(
                "Übergabe #{} („{}“) ist still beendet, ohne Ergebnis.{more}",
                d.id,
                adapters::short(crate::mission::text::without_frame(&d.brief))
            ))
        })
    }

    /// Ends every open delegation to `bot_id` (it was stopped, deleted or paused) and tells
    /// each asker.
    pub fn end_delegations_to(self: &Arc<Self>, bot_id: &str, status: &str, why: &str) {
        self.end_delegations_to_where(bot_id, status, why, |_| true);
    }

    /// Like `end_delegations_to`, for the open delegations to `bot_id` that `which` picks.
    pub(super) fn end_delegations_to_where(
        self: &Arc<Self>,
        bot_id: &str,
        status: &str,
        why: &str,
        which: impl Fn(&Delegation) -> bool,
    ) {
        let name = self
            .db
            .bot(bot_id)
            .map_or_else(|| "Der andere Orbi".to_string(), |b| b.name);
        for d in self
            .db
            .open_delegations()
            .into_iter()
            .filter(|d| d.to_bot == bot_id && which(d))
        {
            // Its running turn never answers any more: what it sent already goes along.
            let said = self.said_so_far(&d);
            let why = self.closing_reason_with(d.id, &name, why.to_string(), &said);
            if self
                .db
                .move_delegation(d.id, &DELEGATION_OPEN, status, Some(&why))
                .unwrap_or(false)
            {
                self.step_after_delegation(d.id);
                self.settle(d.id);
            }
        }
    }

    /// What a stop in the chat of `bot_id` ends: the work that runs or waits there. When nothing
    /// does, the newest job it handed on. Read before the queue is emptied.
    pub(super) fn stop_scope(&self, bot_id: &str) -> StopScope {
        let mut turns: Vec<Message> = Vec::new();
        let mut answers: Vec<Message> = Vec::new();
        let mut jobs = HashSet::new();
        let running = {
            let state = self.state();
            state.get(bot_id).and_then(|s| {
                // A reminder that waits is no work the stop could mean: it stays.
                for m in &s.queue {
                    if self.db.is_waiting_reminder(m.id) {
                        continue;
                    }
                    let list = if m.role == "reply" {
                        &mut answers
                    } else {
                        &mut turns
                    };
                    list.push(m.clone());
                }
                if s.popped {
                    turns.extend(s.taken.clone());
                }
                let run = s.run.as_ref()?;
                jobs.extend(run.request_id);
                Some(run.turn)
            })
        };
        jobs.extend(running);
        turns.extend(running.and_then(|turn| self.db.message(turn)));
        // Answers that only wait for their turn belong to earlier jobs, unless nothing else is there.
        if jobs.is_empty() && turns.is_empty() {
            turns = answers;
        }
        for turn in &turns {
            jobs.extend(self.job_ids(turn));
        }
        if !jobs.is_empty() {
            return StopScope::Jobs(jobs);
        }
        let newest = self.db.open_delegations().into_iter().rev().find(|d| {
            chain::owner(&self.db, d.id)
                .map_or(d.from_bot == bot_id && d.origin.is_none(), |(owner, _)| {
                    owner == bot_id
                })
        });
        match newest {
            Some(d) if !chain::is_step(&self.db, d.id) => {
                jobs.insert(d.turn_id);
                if let Some(turn) = self.db.message(d.turn_id) {
                    jobs.extend(self.job_ids(&turn));
                }
                StopScope::Jobs(jobs)
            }
            _ => StopScope::Chains,
        }
    }

    /// The messages that name the job of a turn: the turn, what it goes back to and the request.
    fn job_ids(&self, turn: &Message) -> Vec<i64> {
        let root = self.root_of(turn);
        [
            Some(turn.id),
            turn.request_id,
            Some(root.id),
            root.request_id,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether a stop of `bot_id` ends the handoff `d`.
    pub(super) fn stop_covers(&self, scope: &StopScope, bot_id: &str, d: &Delegation) -> bool {
        // The steps of a chain belong to the Orbi of the routine, not to who handed on (ADR 39).
        if let Some((owner, _)) = chain::owner(&self.db, d.id) {
            return owner == bot_id && !matches!(scope, StopScope::Jobs(_));
        }
        if d.from_bot != bot_id {
            return false;
        }
        let StopScope::Jobs(jobs) = scope else {
            return matches!(scope, StopScope::All);
        };
        // The jobs others gave this Orbi end with the stop, so what it handed on for them does too.
        let for_other = d
            .parent_id
            .and_then(|id| self.db.delegation(id))
            .is_some_and(|parent| parent.to_bot == bot_id);
        for_other
            || jobs.contains(&d.turn_id)
            || self
                .db
                .message(d.turn_id)
                .is_some_and(|turn| self.job_ids(&turn).iter().any(|id| jobs.contains(id)))
    }

    /// Whether `bot_id` waits for a job it handed on in its own chat.
    pub(crate) fn waits_for_handoff(&self, bot_id: &str) -> bool {
        self.db
            .open_delegations()
            .iter()
            .any(|d| d.from_bot == bot_id && d.origin.is_none() && !chain::is_step(&self.db, d.id))
    }

    /// The user stopped exactly this handoff on its line. `false`: it was over already.
    /// Blocks on SSH or docker: call it off the async workers.
    pub fn stop_handoff(self: &Arc<Self>, id: i64) -> bool {
        let Some(d) = self.db.delegation(id).filter(|d| d.is_open()) else {
            return false;
        };
        let why = "Diese Übergabe wurde gestoppt.";
        // An Orbi that needs the answer for a job of its own has to go on, so it hears of the end.
        let needed = d
            .parent_id
            .and_then(|id| self.db.delegation(id))
            .is_some_and(|parent| parent.is_open());
        if needed {
            self.cancel_delegations(why, |open| open.parent_id == Some(id));
            self.end_delegations_to_where(&d.to_bot, "cancelled", why, |open| open.id == id);
            let kills: Vec<RunKill> = self.abort_delegated_run(&d).into_iter().collect();
            self.close_cards_of(&d);
            self.stop_runs(&kills);
        } else {
            self.cancel_delegations(why, |open| open.id == id);
        }
        true
    }

    /// `cancel_delegations_in` for everything the Orbi delegated.
    #[cfg(test)]
    pub(super) fn cancel_delegations_from(self: &Arc<Self>, bot_id: &str) -> Vec<RunKill> {
        self.cancel_delegations_in(bot_id, &StopScope::All)
    }

    /// The asker was stopped: what `scope` covers of what it delegated, and everything below
    /// that, is cancelled without waking anybody. A turn that works on one of them is stopped.
    /// The computer runs to end are returned (`stop_runs`).
    pub(super) fn cancel_delegations_in(
        self: &Arc<Self>,
        bot_id: &str,
        scope: &StopScope,
    ) -> Vec<RunKill> {
        let name = self
            .db
            .bot(bot_id)
            .map_or_else(|| "Der Auftraggeber".to_string(), |b| b.name);
        let why = format!("{name} wurde gestoppt.");
        self.cancel_delegations_marked(&why, |d| self.stop_covers(scope, bot_id, d))
    }

    pub(crate) fn cancel_delegations(
        self: &Arc<Self>,
        why: &str,
        which: impl Fn(&Delegation) -> bool,
    ) {
        let kills = self.cancel_delegations_marked(why, which);
        self.stop_runs(&kills);
    }

    /// `cancel_delegations`; the computer runs still to end are returned.
    pub(super) fn cancel_delegations_marked(
        self: &Arc<Self>,
        why: &str,
        which: impl Fn(&Delegation) -> bool,
    ) -> Vec<RunKill> {
        let mut kills = Vec::new();
        let mut todo = self.db.open_delegations();
        todo.retain(&which);
        while let Some(d) = todo.pop() {
            if !self.db.cancel_delegation(d.id, why).unwrap_or(false) {
                continue;
            }
            lock(&self.delegation_waiters).remove(&d.id);
            self.forget_interim(d.id);
            self.step_after_delegation(d.id);
            self.refresh_handoff(d.id);
            chain::cancelled(self, d.id, why);
            kills.extend(self.abort_delegated_run(&d));
            self.close_cards_of(&d);
            for child in self.db.child_delegations(d.id) {
                self.drop_answer(&child);
            }
            todo.extend(self.db.open_children(d.id));
        }
        // Answers that arrived but were not handed over yet: a stop wakes nobody. After the
        // cancelling, so one that arrived meanwhile is covered too.
        for d in self.db.undelivered_delegations() {
            if which(&d) {
                self.drop_answer(&d);
                chain::cancelled(self, d.id, why);
            }
        }
        kills
    }

    /// A finished delegation whose answer must not wake its asker any more: it counts as
    /// delivered, and a queued [task done] turn for it never runs.
    fn drop_answer(&self, d: &Delegation) {
        if d.is_open() {
            return;
        }
        self.db
            .deliver_delegation(d.id, None)
            .report("drop the answer of a stopped delegation");
        if let Some(turn) = d.reply_message_id.filter(|id| self.db.still_queued(*id)) {
            self.db.stop_turn(turn).report("drop a queued answer");
        }
    }

    /// The cards the asked Orbi put up for a stopped delegation: a later tap must not wake it for
    /// that work again. One that only waited in the queue has none. The cards of its other work,
    /// also what the user asked it directly meanwhile, stay as they are.
    fn close_cards_of(self: &Arc<Self>, d: &Delegation) {
        if d.status != "running" {
            return;
        }
        for a in self.db.pending_approvals(Some(&d.to_bot)) {
            if self.approval_is_for(&a, d.id) && !survives_user_message(&a.kind) {
                self.decide(a.id, "closed").report("close an approval card");
            }
        }
        let ended = self.db.end_batch_items_for(&d.to_bot, d.id);
        if let Some(ids) = ended.report("end batch items") {
            self.refresh_batches(&ids);
        }
    }

    /// Signals the asked Orbi's run to stop if it works on this delegation, and nothing else.
    /// Its computer run is returned to be ended (`stop_runs`); until then no new turn of that
    /// Orbi starts.
    fn abort_delegated_run(&self, d: &Delegation) -> Option<RunKill> {
        let mut states = self.state();
        let state = states.get_mut(&d.to_bot)?;
        let run = state.run.as_mut().filter(|run| run.serving == Some(d.id))?;
        // Saved before the signal: a restart while the process still exits never resumes work
        // for a delegation that was cancelled.
        self.db.stop_turn(run.turn).report("save delegation stop");
        let signalled = run.abort.send_if_modified(|reason| {
            if matches!(*reason, None | Some("paused" | super::STEERED)) {
                *reason = Some("stopped");
                true
            } else {
                false
            }
        });
        if !signalled {
            return None;
        }
        let turn = run.turn;
        state.stopping += 1;
        Some(RunKill {
            bot: d.to_bot.clone(),
            turn,
            gated: true,
        })
    }

    /// Every scheduler tick: ends delegations past their deadline that nobody works on, and
    /// delivers finished ones that are still undelivered (a cut-off ask, a lost wake-up).
    pub fn sweep_delegations(self: &Arc<Self>) {
        let now = crate::db::now();
        for d in self.db.open_delegations() {
            if d.deadline.is_none_or(|deadline| deadline > now) {
                continue;
            }
            // Long coding work has no deadline while the asked Orbi is on it. A provider limit
            // pushes the deadline itself (`extend_delegations_to`), so it survives a restart.
            let working = self
                .state()
                .get(&d.to_bot)
                .and_then(|state| state.run.as_ref())
                .is_some_and(|run| run.serving == Some(d.id));
            if !working && !self.db.children_pending(d.id) && {
                let name = self.asked_name(&d.to_bot);
                let why = "Darauf hat niemand rechtzeitig geantwortet.".to_string();
                let why = self.vault.mask(&self.closing_reason(d.id, &name, why));
                self.db.expire_delegation(d.id, now, &why).unwrap_or(false)
            } {
                self.step_after_delegation(d.id);
                self.settle(d.id);
            }
        }
        for d in self.db.undelivered_delegations() {
            if !lock(&self.delegation_waiters).contains_key(&d.id) {
                self.deliver_answer(d.id);
            }
        }
        // A mission that ended in a turn of another chat or a cut-off turn still gets its report.
        self.recover_reports(crate::runner::mission_run::REPORT_GRACE_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Interim, MAX_CARRIED, compose_delegation_text, compose_delivery, final_answer,
        whole_sentences,
    };
    use crate::approval_batch::{Action, Decision, NewBatch, NewItem};
    use crate::db::Delegation;
    use crate::runner::RunEnd;
    use crate::runner::mission_run::AskOptions;
    use std::time::Duration;

    #[test]
    fn a_long_sentence_above_a_handoff_never_ends_in_the_middle_of_a_word() {
        let cut = |text| whole_sentences(text, 30);
        assert_eq!(cut("Kurz und gut."), "Kurz und gut.");
        assert_eq!(
            cut("Lea baut den Putzplan. Und jeder zwei"),
            "Lea baut den Putzplan."
        );
        assert_eq!(
            cut("Lea baut den Plan, jeder zwei pro Woche, und"),
            "Lea baut den Plan, jeder zwei…"
        );
        assert_eq!(
            cut("Ja. Lea baut den Plan mit 3.5 Punkten je"),
            "Ja. Lea baut den Plan mit 3.5…"
        );
    }

    #[tokio::test]
    async fn no_slot_is_lent_to_an_orbi_that_cannot_start() {
        let app = crate::runner::test_app(); // one run slot
        let asker = app.db.create_bot("Eins", None, "claude", None, None, true);
        let asked = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let turn = app
            .db
            .add_message(&asker.id, "user", "Frag Zwei", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&asker.id, "user", turn.id);
        let held = app.run_slots.try_acquire(&asker.id).unwrap();
        app.state().get_mut(&asker.id).unwrap().slot = Some(held.id());
        // The asked Orbi waits for its usage limit: its drain would never take the slot.
        app.state()
            .entry(asked.id.clone())
            .or_default()
            .limited_until = Some(crate::db::now() + 60_000);
        assert!(!app.is_free(&asked.id));
        let opts = AskOptions {
            wait: Duration::from_secs(2),
            fresh: false,
            link: None,
            say: None,
        };
        let started = std::time::Instant::now();
        let (d, _) = app.ask(&asker, &asked, "Schau mal", opts).await.unwrap();
        assert!(d.is_open());
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the asker goes on instead of lending its slot to nobody"
        );
        assert!(app.run_slots.try_acquire(&asked.id).is_none(), "no loan");
        // A stop that is still ending the computer run holds the queue as well.
        let other = app.db.create_bot("Drei", None, "claude", None, None, false);
        app.state().entry(other.id.clone()).or_default().stopping = 1;
        assert!(!app.is_free(&other.id));
        drop(held);
    }

    fn delegation(status: &str, reply: Option<&str>) -> Delegation {
        Delegation {
            id: 7,
            from_bot: "a".into(),
            to_bot: "b".into(),
            origin: None,
            parent_id: None,
            root_id: 7,
            depth: 1,
            brief: "Mach das".into(),
            status: status.into(),
            reply: reply.map(str::to_string),
            delivered_at: None,
            turn_id: 1,
            message_id: None,
            reply_message_id: None,
            created_at: 0,
            deadline: None,
            attempts: 0,
            finished_at: None,
            say: None,
        }
    }

    #[test]
    fn an_earlier_turn_answers_for_a_silent_last_one_and_its_files_go_along() {
        let had = Interim {
            turn: 1,
            text: "Zwischenstand".into(),
            files: "\n\nDateien: a".into(),
            ..Default::default()
        };
        assert_eq!(final_answer(&had, "", ""), "Zwischenstand\n\nDateien: a");
        assert_eq!(
            final_answer(&had, "Alles", "\n\nDateien: b"),
            "Alles\n\nDateien: a\n\nDateien: b"
        );
        assert_eq!(final_answer(&Interim::default(), "", ""), "");
    }

    const LINE: &str = "Schritt 2 („Prüfen“) ist jetzt erledigt.";

    #[test]
    fn delivery_text_without_a_link_stays_as_before() {
        let silent = delegation("answered", Some("  "));
        assert_eq!(compose_delivery(&silent, "Alex", None), None);
        let answered = delegation("answered", Some("Fertig."));
        assert_eq!(
            compose_delivery(&answered, "Alex", None).unwrap(),
            "Antwort auf Übergabe #7 („Mach das“):\n\nFertig."
        );
        let failed = delegation("failed", Some("Zeitlimit."));
        let text = compose_delivery(&failed, "Alex", None).unwrap();
        assert!(text.starts_with("Übergabe #7 („Mach das“) ist fehlgeschlagen: Zeitlimit."));
        assert!(text.ends_with("oder frag Alex."));
        assert!(!text.contains("Schritt"));
    }

    #[test]
    fn delivery_text_with_a_link_adds_the_step_line() {
        let silent = delegation("answered", None);
        let text = compose_delivery(&silent, "Alex", Some(LINE)).unwrap();
        assert_eq!(
            text,
            format!(
                "Übergabe #7 („Mach das“) ist still beendet, ohne Ergebnis.\n{LINE}\nEntscheide selbst, wie es weitergeht, oder frag Alex."
            )
        );
        let answered = delegation("answered", Some("Fertig."));
        let text = compose_delivery(&answered, "Alex", Some(LINE)).unwrap();
        assert!(text.ends_with(&format!("Fertig.\n\n{LINE}")));
        let failed = delegation("expired", Some("Keine Antwort."));
        let text = compose_delivery(&failed, "Alex", Some(LINE)).unwrap();
        assert!(text.contains(&format!("abgelaufen: Keine Antwort.\n{LINE}\nEntscheide")));
    }

    #[test]
    fn delegation_text_appends_the_step_line_only_when_given() {
        let answered = delegation("answered", Some("Fertig."));
        assert_eq!(compose_delegation_text(&answered, "Bea", None), "Fertig.");
        assert_eq!(
            compose_delegation_text(&answered, "Bea", Some(LINE)),
            format!("Fertig.\n{LINE}")
        );
        let silent = delegation("answered", None);
        assert!(
            compose_delegation_text(&silent, "Bea", Some(LINE))
                .starts_with("Bea hat die Übergabe #7 still beendet")
        );
        let cancelled = delegation("cancelled", Some("Gestoppt."));
        assert_eq!(
            compose_delegation_text(&cancelled, "Bea", Some(LINE)),
            format!("Übergabe #7 an Bea ist abgebrochen: Gestoppt.\n{LINE}")
        );
        let running = delegation("running", None);
        assert!(
            compose_delegation_text(&running, "Bea", None).starts_with("Läuft als Übergabe #7")
        );
    }

    #[tokio::test]
    async fn an_orbi_on_a_mac_passes_on_its_own_files_and_nothing_behind_a_link() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        let own = app.pc.mac.orbi(&ava.id).join("workspace");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&bea.id)).unwrap();
        std::fs::write(own.join("bericht.txt"), "Fertig").unwrap();
        let secret = app.cfg.data_dir.join("login.key");
        std::fs::write(&secret, "SECRET").unwrap();
        std::os::unix::fs::symlink(&secret, own.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&app.cfg.data_dir, own.join("alles")).unwrap();
        let text = format!(
            "Hier: {0}/bericht.txt, {0}/link.txt, {0}/alles/login.key, {0}/alles und {1}",
            own.display(),
            secret.display()
        );
        let list = app.carry_files(&ava, &bea.id, &text, &[]).await;
        assert_eq!(list.matches("\n- ").count(), 1, "{list}");
        assert!(list.contains("nie mit `botctl mac`"), "{list}");
        // The user never sees the list.
        assert_eq!(
            crate::chat::handoff::shown_reply(&format!("Ja.{list}")),
            "Ja."
        );
        let copied = list.rsplit(" → ").next().unwrap().trim();
        assert!(copied.starts_with(&app.pc.mac.orbi(&bea.id).display().to_string()));
        assert_eq!(std::fs::read_to_string(copied).unwrap(), "Fertig");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A specialist offers to pass a job on; the click on the card is all the user does.
    #[tokio::test]
    async fn a_click_on_the_card_passes_the_job_on_with_its_file() {
        use axum::Json;
        use axum::extract::{Extension, Path, State};
        use serde_json::json;
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let main = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let code = app
            .db
            .create_bot("Coding", Some("Programmieren"), "claude", None, None, false);
        let toni = app
            .db
            .create_bot("Toni", Some("Einkaufen"), "claude", None, None, false);
        for bot in [&main, &code, &toni] {
            app.hold_drain(&bot.id);
        }
        let files = app.pc.mac.orbi(&code.id).join("attachments");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&toni.id)).unwrap();
        std::fs::write(files.join("liste.txt"), "Milch").unwrap();

        let card = json!({"title": "Wer soll das übernehmen?",
            "options": ["An Toni weitergeben", "Mach du das"], "recommended": 0});
        let asked = crate::question(
            State(app.clone()),
            Extension(crate::Caller(code.id.clone())),
            Json(card),
        )
        .await
        .unwrap();
        let card_id = asked.0["messageId"].as_i64().unwrap();
        let body = json!({"answers": [{"messageId": card_id, "option": 0}], "clientId": "go-1"});
        let (_, Json(sent)) =
            crate::send_message(State(app.clone()), Path(code.id.clone()), Json(body))
                .await
                .unwrap();
        let turn = app.db.message(sent["id"].as_i64().unwrap()).unwrap();
        assert!(turn.card_answer);
        let names: Vec<String> = app.db.bots().into_iter().map(|b| b.name).collect();
        let hint =
            crate::prompt::team_line(&crate::prompt::answers_only(&turn.text), "Coding", &names);
        assert!(
            hint.is_some_and(|line| line.contains("Toni")),
            "{}",
            turn.text
        );

        // What the turn of that click then does: the job with the path of the file.
        app.test_set_run(&code.id, "user", turn.id);
        let brief = format!("Kauf das hier: {}", files.join("liste.txt").display());
        let (d, _) = app.ask(&code, &toni, &brief, at_once()).await.unwrap();
        let copied = d.brief.rsplit(" → ").next().unwrap().trim();
        assert!(
            copied.starts_with(&app.pc.mac.orbi(&toni.id).display().to_string()),
            "{}",
            d.brief
        );
        assert_eq!(std::fs::read_to_string(copied).unwrap(), "Milch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bea's isolated computer has no path of Ava: a correction brings its file, like the job did.
    #[tokio::test]
    async fn a_correction_brings_the_file_it_names() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        app.hold_drain(&bea.id);
        let own = app.pc.mac.orbi(&ava.id).join("workspace");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&bea.id)).unwrap();
        std::fs::write(own.join("neu.txt"), "12 Euro").unwrap();
        let turn = app
            .db
            .add_message(&ava.id, "user", "Frag Bea", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&ava.id, "user", turn.id);
        let (d, _) = app
            .ask(&ava, &bea, "Rechne das aus", at_once())
            .await
            .unwrap();
        let text = format!("Nimm {} dafür", own.join("neu.txt").display());
        for _ in 0..2 {
            let (same, joined) = app.ask(&ava, &bea, &text, at_once()).await.unwrap();
            assert!(joined && same.id == d.id);
        }
        // The user reads the words alone, Bea also where her copy lies.
        let view = app.handoff_view(&app.db.delegation(d.id).unwrap());
        assert_eq!(view.notes.len(), 1);
        assert_eq!(view.notes[0].text, text);
        let heard = app.serving_notes(d.id, false).unwrap();
        assert!(heard.contains(&format!("„{text}“")), "{heard}");
        let copied = heard.rsplit(" → ").next().unwrap().trim();
        let place = app.pc.mac.orbi(&bea.id);
        assert!(copied.starts_with(&place.display().to_string()), "{heard}");
        assert_eq!(std::fs::read_to_string(copied).unwrap(), "12 Euro");
        let copies = std::fs::read_dir(place.join("attachments")).unwrap();
        assert_eq!(copies.count(), 1, "the same words again copy nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A job of Ava that Bea works on in the returned turn.
    async fn job_in_work(
        app: &std::sync::Arc<crate::runner::App>,
    ) -> (crate::db::Bot, Delegation, crate::db::Message) {
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        app.hold_drain(&ava.id);
        app.hold_drain(&bea.id);
        let turn = app
            .db
            .add_message(&ava.id, "user", "Frag Bea", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&ava.id, "user", turn.id);
        let (d, _) = app
            .ask(&ava, &bea, "Schreib den Bericht", at_once())
            .await
            .unwrap();
        let work = app.db.message(d.message_id.unwrap()).unwrap();
        (bea, d, work)
    }

    #[tokio::test]
    async fn the_answer_takes_along_the_files_of_the_job_and_no_others() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let (bea, d, work) = job_in_work(&app).await;
        std::fs::create_dir_all(app.pc.mac.orbi(&bea.id)).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&d.from_bot)).unwrap();
        let store = |name: &str| {
            let id = crate::short_id();
            let folder = app.attachment_dir(&bea.id);
            crate::attachments::ensure_dir(&folder).unwrap();
            let stored = crate::attachments::stored_name(&id, name);
            crate::attachments::write_new(&folder, &stored, name.as_bytes()).unwrap();
            app.db
                .add_attachment(&id, &bea.id, name, "text/plain", name.len() as i64)
                .unwrap()
        };
        // The user's own order still ran while the job waited: its result is the user's alone.
        app.db
            .add_request_message(&bea.id, "Deine Tabelle", &[store("privat.csv")], 1, "final")
            .unwrap();
        app.pretend_serving(&bea.id, d.id);
        app.say_from_run_with(&bea.id, "Die Seite", &[store("seite.html")]);
        let mut first = RunEnd {
            text: Some("Fast fertig.".into()),
            ..Default::default()
        };
        app.carry_answer(d.id, &mut first).await;
        assert!(first.files.contains("seite.html"), "{}", first.files);
        assert!(!first.files.contains("privat.csv"), "{}", first.files);
        // A turn that goes on with the job brings its own file, not the first one again.
        app.keep_interim(d.id, work.id, &first);
        let next = app
            .db
            .add_message(&bea.id, "event", "Weiter", None, false, Some("done"))
            .unwrap();
        app.db.relink_delegation(d.id, next.id).unwrap();
        app.say_from_run_with(&bea.id, "", &[store("bild.txt")]);
        let mut end = RunEnd {
            text: Some("Fertig.".into()),
            ..Default::default()
        };
        app.carry_answer(d.id, &mut end).await;
        app.finish_delegation(d.id, next.id, &end);
        let reply = app.db.delegation(d.id).unwrap().reply.unwrap();
        for name in ["- seite.html", "- bild.txt"] {
            assert_eq!(reply.matches(name).count(), 1, "{name}: {reply}");
        }
        assert!(!reply.contains("privat.csv"), "{reply}");
        // One that is there only after the end (from the Mac, after a late approval) belongs to it too.
        let ended = "UPDATE delegations SET finished_at = finished_at - 30000";
        app.db.conn().execute(ended, []).unwrap();
        let late = [store("spaet.pdf")];
        app.db
            .add_files_message(&bea.id, "", &late, Some(d.id), None)
            .unwrap();
        let d = app.db.delegation(d.id).unwrap();
        assert!(d.finished_at.is_some());
        let names = |view: &super::HandoffView| -> Vec<String> {
            view.files.iter().map(|f| f.name.clone()).collect()
        };
        let all = ["seite.html", "bild.txt", "spaet.pdf"];
        assert_eq!(names(&app.handoff_view(&d)), all);
        assert_eq!(names(&app.handoff_views(&[d])[0]), all);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn what_was_sent_before_a_usage_limit_is_part_of_the_answer_with_its_file() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let (bea, d, work) = job_in_work(&app).await;
        let own = app.pc.mac.orbi(&bea.id).join("workspace");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&d.from_bot)).unwrap();
        std::fs::write(own.join("bericht.txt"), "Alles gut").unwrap();
        let sent = format!("Der Bericht: {}", own.join("bericht.txt").display());
        let cut = RunEnd {
            text: Some("Usage limit reached".into()),
            said: vec![sent.clone()],
            abort: Some("limit"),
            ..Default::default()
        };
        app.hold_for_limit(&bea, &work, Some(d.id), None);
        app.keep_cut_off(d.id, work.id, &cut).await;
        // The limit can come again before anything new is sent.
        let next = app.db.delegation(d.id).unwrap().message_id.unwrap();
        assert_ne!(next, work.id);
        let mut end = RunEnd {
            text: Some("Erledigt.".into()),
            ..Default::default()
        };
        app.carry_answer(d.id, &mut end).await;
        app.finish_delegation(d.id, next, &end);
        let reply = app.db.delegation(d.id).unwrap().reply.unwrap();
        assert!(reply.starts_with(&sent), "{reply}");
        assert!(!reply.contains("Usage limit"), "{reply}");
        assert_eq!(reply.matches("\n- ").count(), 1, "{reply}");
        let copied = reply.rsplit(" → ").next().unwrap().trim();
        assert_eq!(std::fs::read_to_string(copied).unwrap(), "Alles gut");
        assert!(app.interim(d.id).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bea's program broke, or she ran out of time: the asker still hears what she had sent.
    #[tokio::test]
    async fn what_was_sent_before_a_failure_reaches_the_asker_once_with_its_file() {
        for (abort, errors) in [
            (None, vec!["kaputt".to_string()]),
            (Some("timeout"), vec![]),
        ] {
            let (app, dir, _) = crate::on_mac::test_jail::mac_app();
            let (bea, d, work) = job_in_work(&app).await;
            let own = app.pc.mac.orbi(&bea.id).join("workspace");
            std::fs::create_dir_all(&own).unwrap();
            std::fs::create_dir_all(app.pc.mac.orbi(&d.from_bot)).unwrap();
            std::fs::write(own.join("kapitel.txt"), "Es war einmal").unwrap();
            let sent = format!("Kapitel 1 steht: {}", own.join("kapitel.txt").display());
            let mut end = RunEnd {
                text: Some("API Error".into()),
                said: vec![sent.clone(), sent.clone()],
                errors,
                abort,
                ..Default::default()
            };
            app.keep_cut_off(d.id, work.id, &end).await;
            app.carry_answer(d.id, &mut end).await;
            app.finish_delegation(d.id, work.id, &end);
            let ended = app.db.delegation(d.id).unwrap();
            assert_eq!(ended.status, "failed");
            let reply = ended.reply.unwrap();
            assert_eq!(reply.matches("Kapitel 1 steht").count(), 1, "{reply}");
            assert!(!reply.contains("API Error"), "{reply}");
            let copied = reply.rsplit(" → ").next().unwrap().trim();
            assert_eq!(std::fs::read_to_string(copied).unwrap(), "Es war einmal");
            assert!(app.interim(d.id).is_none(), "nothing stays behind");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn what_a_stopped_orbi_had_sent_reaches_the_asker() {
        let app = crate::runner::test_app();
        let (bea, d, _) = job_in_work(&app).await;
        app.pretend_serving(&bea.id, d.id);
        app.say_from_run(&bea.id, "Kapitel 1 steht");
        app.stop(&bea.id);
        let ended = app.db.delegation(d.id).unwrap();
        assert_eq!(ended.status, "cancelled");
        let reply = ended.reply.unwrap();
        assert!(reply.starts_with("Bea wurde gestoppt."), "{reply}");
        assert!(reply.contains("Kapitel 1 steht"), "{reply}");
        assert!(app.interim(d.id).is_none(), "nothing stays behind");
    }

    /// The server was off, or the Mac slept, for longer than a handoff may take.
    #[tokio::test]
    async fn a_start_after_a_weekend_ends_no_waiting_handoff() {
        let app = crate::runner::test_app();
        let (ava, bea, _) = three(&app);
        let one = handed_on(&app, &ava, &bea, "Such einen Rucksack").await;
        let fresh = AskOptions {
            fresh: true,
            ..at_once()
        };
        let (two, _) = app.ask(&ava, &bea, "Such Laufschuhe", fresh).await.unwrap();
        assert_ne!(one.id, two.id);
        app.db
            .conn()
            .execute("UPDATE delegations SET deadline = 1", [])
            .unwrap();
        app.recover();
        app.sweep_delegations();
        for d in [one, two] {
            assert!(app.db.delegation(d.id).unwrap().is_open());
        }
    }

    /// Names every second download has; the copy goes on from Orbi to Orbi as the list writes it.
    #[tokio::test]
    async fn a_file_with_blanks_and_brackets_goes_from_orbi_to_orbi() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let (ava, bea, cy) = three(&app);
        let own = app.pc.mac.orbi(&ava.id).join("workspace");
        std::fs::create_dir_all(&own).unwrap();
        for bot in [&bea, &cy] {
            std::fs::create_dir_all(app.pc.mac.orbi(&bot.id)).unwrap();
        }
        std::fs::write(own.join("Plan (1).pdf"), "Umzug").unwrap();
        let text = format!("Prüf `{}/Plan (1).pdf`", own.display());
        let first = app.carry_files(&ava, &bea.id, &text, &[]).await;
        assert_eq!(first.matches("\n- ").count(), 1, "{first}");
        let path = first.rsplit(" → ").next().unwrap().trim();
        let second = app
            .carry_files(&bea, &cy.id, &format!("Lies {path}"), &[])
            .await;
        let copied = second.rsplit(" → ").next().unwrap().trim();
        let copied = copied.trim_matches('`');
        assert!(copied.starts_with(&app.pc.mac.orbi(&cy.id).display().to_string()));
        assert!(copied.ends_with("/Plan (1).pdf"), "{second}");
        assert_eq!(std::fs::read_to_string(copied).unwrap(), "Umzug");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn files_that_stay_behind_are_named_and_missing_ones_are_not() {
        let (app, dir, _) = crate::on_mac::test_jail::mac_app();
        let (ava, bea, _) = three(&app);
        let own = app.pc.mac.orbi(&ava.id).join("workspace");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(app.pc.mac.orbi(&bea.id)).unwrap();
        let film = std::fs::File::create(own.join("film.mp4")).unwrap();
        film.set_len(crate::attachments::MAX_BYTES as u64 + 1)
            .unwrap();
        let mut text = format!("Speicher es in {0}/ziel.txt. {0}/film.mp4", own.display());
        for number in 0..=MAX_CARRIED {
            let name = format!("teil{number}.txt");
            std::fs::write(own.join(&name), &name).unwrap();
            text.push_str(&format!(" {}/{name}", own.display()));
        }
        let list = app.carry_files(&ava, &bea.id, &text, &[]).await;
        assert_eq!(list.matches("\n- ").count(), MAX_CARRIED, "{list}");
        assert!(list.contains("„film.mp4“ (über 25 MB)"), "{list}");
        assert!(
            list.contains("„teil10.txt“ (mehr als 10 Dateien)"),
            "{list}"
        );
        assert!(!list.contains("ziel.txt"), "{list}");
        // Alone it is a note for the Orbi, never for the user.
        let film = format!("{}/film.mp4", own.display());
        let note = app.carry_files(&ava, &bea.id, &film, &[]).await;
        assert!(note.contains("film.mp4"), "{note}");
        assert_eq!(
            crate::chat::handoff::shown_reply(&format!("Ja.{note}")),
            "Ja."
        );
        let gone = format!("{}/ziel.txt", own.display());
        assert_eq!(app.carry_files(&ava, &bea.id, &gone, &[]).await, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn work_a_second_restart_ends_tells_what_was_there_and_what_got_lost() {
        let app = crate::runner::test_app();
        let (_, d, work) = job_in_work(&app).await;
        let had = RunEnd {
            text: Some("Kapitel 1 steht".into()),
            ..Default::default()
        };
        app.keep_interim(d.id, 0, &had);
        assert!(app.db.add_correction(d.id, "Nimm Blau", "aa"));
        app.give_up_interrupted(&work, Some(&d));
        let ended = app.db.delegation(d.id).unwrap();
        assert_eq!(ended.status, "failed");
        let reply = ended.reply.unwrap();
        for part in ["neu gestartet", "Kapitel 1 steht", "Nachtrag"] {
            assert!(reply.contains(part), "{part}: {reply}");
        }
        assert!(app.interim(d.id).is_none(), "nothing stays behind");
    }

    fn at_once() -> AskOptions {
        AskOptions {
            wait: Duration::ZERO,
            fresh: false,
            link: None,
            say: None,
        }
    }

    #[tokio::test]
    async fn a_stopped_turn_cannot_start_new_work() {
        let app = crate::runner::test_app();
        let a = app.db.create_bot("Eins", None, "claude", None, None, true);
        let b = app.db.create_bot("Zwei", None, "claude", None, None, false);
        app.hold_drain(&b.id);
        let turn = app
            .db
            .add_message(&a.id, "user", "Frag Zwei", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&a.id, "user", turn.id);
        // The program still lives until `end_stop` has ended it.
        let (_, kills) = app.stop_marked(&a.id);
        let asked = app.ask(&a, &b, "Mach weiter", at_once()).await;
        assert_eq!(asked.unwrap_err().code, "turn_over");
        assert!(app.queued_ids(&b.id).is_empty());
        drop(kills);
    }

    /// A message of the user to `from` in whose turn it handed a job to `to`.
    async fn handed_on(
        app: &std::sync::Arc<crate::runner::App>,
        from: &crate::db::Bot,
        to: &crate::db::Bot,
        text: &str,
    ) -> Delegation {
        let turn = app
            .db
            .add_message(&from.id, "user", text, None, false, Some("running"))
            .unwrap();
        app.test_set_run(&from.id, "user", turn.id);
        app.ask(from, to, text, at_once()).await.unwrap().0
    }

    /// Ava with two Orbis she asks; no queue runs by itself.
    fn three(
        app: &std::sync::Arc<crate::runner::App>,
    ) -> (crate::db::Bot, crate::db::Bot, crate::db::Bot) {
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let bea = app.db.create_bot("Bea", None, "claude", None, None, false);
        let cy = app.db.create_bot("Cy", None, "claude", None, None, false);
        for bot in [&ava, &bea, &cy] {
            app.hold_drain(&bot.id);
        }
        (ava, bea, cy)
    }

    /// Live test A080: stopping the chess game also ended the search for a backpack.
    #[tokio::test]
    async fn a_stop_ends_the_running_job_with_its_handoffs_and_leaves_older_ones() {
        let app = crate::runner::test_app();
        let (ava, bea, cy) = three(&app);
        let older = handed_on(&app, &ava, &bea, "Such einen Rucksack").await;
        let newer = handed_on(&app, &ava, &cy, "Bau ein Schachspiel").await;
        app.stop(&ava.id);
        let state = |d: &Delegation| app.handoff_view(&app.db.delegation(d.id).unwrap()).state;
        assert_eq!(state(&newer), "stopped");
        assert!(app.db.delegation(older.id).unwrap().is_open());
        // Nothing runs any more but the older handoff: now the stop means that one.
        app.state().get_mut(&ava.id).unwrap().run = None;
        assert!(app.waits_for_handoff(&ava.id));
        app.stop(&ava.id);
        assert_eq!(state(&older), "stopped");
        assert!(!app.waits_for_handoff(&ava.id));
    }

    /// Live test A079: after the stop the last interim text stood there as if work went on.
    #[tokio::test]
    async fn stopped_work_leaves_one_quiet_line_that_no_orbi_reads() {
        let app = crate::runner::test_app();
        let (ava, bea, _) = three(&app);
        let line = |bot: &str| app.db.last_message(bot, "status");
        handed_on(&app, &ava, &bea, "Alle Nobelpreise").await;
        app.stop(&ava.id);
        let shown = line(&ava.id).unwrap();
        assert_eq!(shown.msg_kind.as_deref(), Some("stopped"));
        assert!(line(&bea.id).is_none(), "the handoff line says it there");
        // Pressed again while the work still ends.
        app.stop(&ava.id);
        assert_eq!(line(&ava.id).unwrap().id, shown.id);
        assert_eq!(
            app.db.bot(&ava.id).unwrap().unread,
            0,
            "nothing new to read"
        );
        // Nothing runs any more: a second stop adds nothing.
        app.state().get_mut(&ava.id).unwrap().run = None;
        app.stop(&ava.id);
        assert_eq!(line(&ava.id).unwrap().id, shown.id);
    }

    #[tokio::test]
    async fn a_stop_keeps_the_waiting_answer_of_an_older_handoff() {
        let app = crate::runner::test_app();
        let (ava, bea, _) = three(&app);
        let older = handed_on(&app, &ava, &bea, "Such einen Rucksack").await;
        app.state().get_mut(&ava.id).unwrap().run = None;
        let end = RunEnd {
            text: Some("Zwei Rucksäcke gefunden".into()),
            ..Default::default()
        };
        app.finish_delegation(older.id, older.message_id.unwrap(), &end);
        let answer = app.db.delegation(older.id).unwrap().reply_message_id;
        assert_eq!(app.queued_ids(&ava.id), [answer.unwrap()]);
        let turn = app
            .db
            .add_message(&ava.id, "user", "Schach", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&ava.id, "user", turn.id);
        app.stop(&ava.id);
        assert_eq!(app.queued_ids(&ava.id), [answer.unwrap()]);
        assert!(app.db.still_queued(answer.unwrap()));
    }

    /// A tap on the card of stopped work must not wake the asked Orbi for it again.
    #[tokio::test]
    async fn a_stopped_handoff_closes_its_cards_and_a_late_yes_wakes_nobody() {
        for by_line in [true, false] {
            let app = crate::runner::test_app();
            let (ava, bea, _) = three(&app);
            // A card in Bea's chat, `job`: the handoff it was asked for (`note_task`).
            let link = |approval: i64, kind: &str, job: Option<i64>| {
                let card =
                    serde_json::json!({"kind": kind, "approvalId": approval, "delegation": job});
                let message = app
                    .db
                    .add_message(&bea.id, "bot", "", Some(&card), false, None)
                    .unwrap();
                app.db.set_approval_message(approval, message.id).unwrap();
            };
            let card = |kind: &str, job: Option<i64>| {
                let made = app
                    .db
                    .add_approval(&bea.id, "nachricht", kind, "Etwas", None, "user", None)
                    .unwrap();
                link(made.id, "approval", job);
            };
            // A batch card with one allowed item.
            let batch = |command: &str, job: Option<i64>| {
                let made = app
                    .db
                    .create_batch(
                        &NewBatch {
                            bot_id: &bea.id,
                            origin: "user",
                            turn: 0,
                            order_id: None,
                            request_since: 0,
                            items: vec![NewItem {
                                action: Action::Mac { command, cwd: None },
                                risk: crate::approvals::classify_mac_run(command),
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
                app.db
                    .decide_batch(made.approval_id, &Decision::Allow(&[1]))
                    .unwrap();
                link(made.approval_id, "batch", job);
                made.approval_id
            };
            let state = |approval: i64| -> String {
                app.db
                    .conn()
                    .query_row(
                        "SELECT status FROM approval_items WHERE approval_id = ?1",
                        [approval],
                        |r| r.get(0),
                    )
                    .unwrap()
            };
            card("vorher", None);
            let d = handed_on(&app, &ava, &bea, "Schreib Anna").await;
            assert!(
                app.db
                    .move_delegation(d.id, &["queued"], "running", None)
                    .unwrap()
            );
            card("mail", Some(d.id));
            // Meanwhile the user asks Bea for something else.
            card("eigenes", None);
            let ours = batch("rm -rf ~/a", Some(d.id));
            let theirs = batch("rm -rf ~/b", None);
            if by_line {
                assert!(app.stop_handoff(d.id));
            } else {
                app.stop(&ava.id);
            }
            let open = app.db.pending_approvals(Some(&bea.id));
            let open: Vec<&str> = open.iter().map(|a| a.kind.as_str()).collect();
            assert_eq!(open, ["vorher", "eigenes"], "another job's cards stay");
            assert_eq!(state(ours), "ended");
            assert_eq!(state(theirs), "allowed");
            let mail = app.db.approval_by_kind("mail").unwrap();
            assert!(app.decide(mail.id, "allowed").unwrap().is_none());
        }
    }

    /// T11: the card stood in Romy's chat only, the user had asked Planer.
    #[tokio::test]
    async fn an_answered_handoff_says_that_its_card_still_waits() {
        let app = crate::runner::test_app();
        let (ava, bea, _) = three(&app);
        let d = handed_on(&app, &ava, &bea, "Hol die Datei").await;
        let kind = format!("relay:d{}:mac_pull:ab", d.id);
        let card = app
            .db
            .add_approval(&bea.id, "system", &kind, "Etwas", None, "background", None)
            .unwrap();
        assert!(
            app.db
                .move_delegation(d.id, &["queued"], "running", None)
                .unwrap()
        );
        let end = RunEnd {
            text: Some("Status: blockiert".into()),
            ..Default::default()
        };
        app.finish_delegation(d.id, d.message_id.unwrap(), &end);
        let line = || {
            let rows = app.db.messages_of_delegation(d.id);
            let row = rows.iter().find(|m| m.role == "sent").unwrap();
            app.user_message(row)["handoff"]["approval"].clone()
        };
        assert!(!app.db.delegation(d.id).unwrap().is_open());
        assert_eq!(line(), serde_json::json!(card.id));
        let mut events = app.tx.subscribe();
        app.decide(card.id, "denied").unwrap();
        assert!(line().is_null());
        let told = std::iter::from_fn(|| events.try_recv().ok())
            .any(|(_, event)| event.contains("\"sent\""));
        assert!(told, "the open window hears it");
    }

    /// Only a handoff goes on, and a reminder waits behind it: the stop means the handoff.
    #[tokio::test]
    async fn a_stop_ends_the_handoff_and_leaves_the_waiting_reminder() {
        let app = crate::runner::test_app();
        let (ava, bea, _) = three(&app);
        let job = handed_on(&app, &ava, &bea, "Such einen Rucksack").await;
        app.state().get_mut(&ava.id).unwrap().run = None;
        let patch = crate::db::RoutinePatch {
            once_at: Some(Some(crate::db::now() + 60_000)),
            ..Default::default()
        };
        let routine = app.db.add_routine(&ava.id, "Tee", "Tee", patch).unwrap();
        let turn = app
            .db
            .add_message(&ava.id, "routine", "Tee", None, false, Some("queued"))
            .unwrap();
        app.db
            .add_routine_run(&routine.id, "once", "queued", Some(turn.id))
            .unwrap();
        app.enqueue(turn.clone());
        for _ in 0..2 {
            app.stop(&ava.id);
            assert_eq!(app.db.delegation(job.id).unwrap().status, "cancelled");
            assert_eq!(app.queued_ids(&ava.id), [turn.id], "it comes once");
        }
    }

    #[tokio::test]
    async fn stopping_one_handoff_leaves_the_others() {
        let app = crate::runner::test_app();
        let (ava, bea, cy) = three(&app);
        let one = handed_on(&app, &ava, &bea, "Such einen Rucksack").await;
        let two = handed_on(&app, &ava, &cy, "Such Laufschuhe").await;
        assert!(app.stop_handoff(one.id));
        assert_eq!(app.db.delegation(one.id).unwrap().status, "cancelled");
        assert!(app.db.delegation(two.id).unwrap().is_open());
        assert!(app.queued_ids(&ava.id).is_empty(), "nobody is woken");
        assert!(!app.stop_handoff(one.id), "it is over");
    }

    #[tokio::test]
    async fn an_orbi_that_is_being_deleted_takes_no_question() {
        let app = crate::runner::test_app();
        let a = app.db.create_bot("Eins", None, "claude", None, None, true);
        let b = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let turn = app
            .db
            .add_message(&a.id, "user", "Frag Zwei", None, false, Some("running"))
            .unwrap();
        app.test_set_run(&a.id, "user", turn.id);
        // Zwei still works: the deletion waits for the end of its run.
        app.pretend_run(&b.id);
        let (app2, id) = (app.clone(), b.id.clone());
        let deleting = std::thread::spawn(move || app2.delete_bot(&id));
        while !app.state().get(&b.id).is_some_and(|s| s.deleting) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let asked = app.ask(&a, &b, "Schau mal", at_once()).await;
        assert_eq!(asked.unwrap_err().code, "orbi_deleted");
        app.state().get_mut(&b.id).unwrap().run = None;
        assert!(deleting.join().unwrap().unwrap());
    }

    #[tokio::test]
    async fn a_group_goes_on_when_the_last_working_member_is_deleted() {
        let app = crate::runner::test_app();
        let a = app.db.create_bot("Eins", None, "claude", None, None, true);
        let b = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let c = app.db.create_bot("Drei", None, "claude", None, None, false);
        for bot in [&a, &b, &c] {
            app.hold_drain(&bot.id);
        }
        let members = [a.id.clone(), b.id.clone(), c.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let root = {
            let _rounds = app.lock_group_rounds();
            app.post_to_group(&group, None, "Plant den Umzug", None, &[])
                .unwrap()
                .id
        };
        // Eins names Zwei; both are done and wait for Drei, who still works.
        app.db
            .add_group_message(
                &group,
                Some(&a.id),
                "@Zwei such bitte einen Transporter",
                None,
            )
            .unwrap();
        for bot in [&a, &b] {
            let turns = app.db.group_turns(root);
            let turn = turns.into_iter().rfind(|t| t.bot_id == bot.id).unwrap();
            app.db.set_status(turn.id, "done").unwrap();
            let _rounds = app.lock_group_rounds();
            app.next_group_round(&turn, &super::RunEnd::default());
        }
        let (app2, id) = (app.clone(), c.id.clone());
        tokio::task::spawn_blocking(move || app2.delete_bot(&id))
            .await
            .unwrap()
            .unwrap();
        let waiting = |t: &crate::db::Message| t.status.as_deref() != Some("done");
        assert!(
            app.db.group_turns(root).iter().any(waiting),
            "the round hangs: nobody goes on"
        );
    }

    /// Three members and a finished discussion: each has had its turn, only Drei wrote.
    fn a_finished_discussion(app: &std::sync::Arc<crate::App>) -> (String, [String; 3], i64) {
        let ids = ["Eins", "Zwei", "Drei"].map(|name| {
            let bot = app
                .db
                .create_bot(name, None, "claude", None, None, name == "Eins");
            app.hold_drain(&bot.id);
            bot.id
        });
        let group = app.db.save_group(None, Some("Team"), Some(&ids)).unwrap();
        let _rounds = app.lock_group_rounds();
        let root = app
            .post_to_group(&group, None, "Wann ist der Umzug?", None, &[])
            .unwrap()
            .id;
        app.db
            .add_group_message(&group, Some(&ids[2]), "Am Samstag.", None)
            .unwrap();
        for turn in app.db.group_turns(root) {
            app.db.set_status(turn.id, "done").unwrap();
        }
        (group, ids, root)
    }

    async fn delete(app: &std::sync::Arc<crate::App>, id: &str) {
        let (app, id) = (app.clone(), id.to_owned());
        tokio::task::spawn_blocking(move || app.delete_bot(&id))
            .await
            .unwrap()
            .unwrap();
    }

    fn open_turns(app: &crate::App, root: i64) -> usize {
        let turns = app.db.group_turns(root);
        let open = turns.iter().filter(|t| t.status.as_deref() != Some("done"));
        open.count()
    }

    #[tokio::test]
    async fn deleting_the_member_that_answered_does_not_ask_the_old_question_again() {
        let app = crate::runner::test_app();
        let (group, ids, root) = a_finished_discussion(&app);
        app.check_group_round(&group);
        assert_eq!(open_turns(&app, root), 0);
        delete(&app, &ids[2]).await;
        assert_eq!(open_turns(&app, root), 0, "the old question woke the group");
        // Nor does the next start of the server.
        app.check_group_round(&group);
        assert_eq!(open_turns(&app, root), 0);
        // What somebody writes later still wakes who is named.
        app.db
            .add_group_message(&group, Some(&ids[0]), "@Zwei bestell den Wagen", None)
            .unwrap();
        app.check_group_round(&group);
        assert_eq!(open_turns(&app, root), 1);
    }

    #[tokio::test]
    async fn the_answer_of_a_deleted_member_counts_while_others_still_work() {
        let app = crate::runner::test_app();
        let (group, ids, root) = a_finished_discussion(&app);
        let turns = app.db.group_turns(root);
        let working = turns.iter().find(|t| t.bot_id == ids[1]).unwrap();
        app.db.set_status(working.id, "running").unwrap();
        delete(&app, &ids[2]).await;
        app.db.set_status(working.id, "done").unwrap();
        app.check_group_round(&group);
        assert_eq!(open_turns(&app, root), 0, "the question was answered");
    }

    #[tokio::test]
    async fn a_stopped_discussion_stays_stopped_when_the_stopped_member_is_deleted() {
        let app = crate::runner::test_app();
        let (group, ids, root) = a_finished_discussion(&app);
        // Drei was stopped; what Eins asked of Zwei is not passed on any more.
        app.db
            .add_group_message(&group, Some(&ids[0]), "@Zwei bestell den Wagen", None)
            .unwrap();
        let turns = app.db.group_turns(root);
        app.stop_discussion(turns.iter().find(|t| t.bot_id == ids[2]).unwrap());
        // Eins still works: the discussion is over all the same.
        let working = turns.iter().find(|t| t.bot_id == ids[0]).unwrap();
        app.db.set_status(working.id, "running").unwrap();
        delete(&app, &ids[2]).await;
        app.db.set_status(working.id, "done").unwrap();
        app.check_group_round(&group);
        assert_eq!(open_turns(&app, root), 0, "a stopped discussion went on");
    }
}
