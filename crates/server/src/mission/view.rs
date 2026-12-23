//! Views: the mission card, the plain status answer and the final report.
//!
//! Everything here is pure: the caller passes the current time (`now`, in milliseconds) and the
//! display names of the Orbis (`names`, short id to name; the id itself is the fallback). The
//! texts are meant for people without technical knowledge, so proofs only ever show as a short
//! label (a file name, a host, "note") and never as a raw value, a path or a tool name.

use super::{
    ChatRef, Event, EventKind, Lang, Missing, MissionId, MissionStatus, MissionWithSteps, Owner,
    Proof, ProofKind, Step, StepStatus, gate,
};
use serde::Serialize;
use std::collections::HashMap;

/// Longest step title inside a sentence of the status answer, in characters.
const TITLE_CHARS: usize = 70;
/// Longest Orbi name inside a sentence, in characters.
const NAME_CHARS: usize = 30;
/// Longest note on the card or in the status answer, in characters.
const NOTE_CHARS: usize = 80;
/// Longest title inside a "what is missing" sentence, in characters.
const MISSING_TITLE_CHARS: usize = 60;

/// Longest note taken over into the open points of the report, in characters.
const OPEN_NOTE_CHARS: usize = 120;
/// Longest label of a proof (a file name or a host), in characters.
const LABEL_CHARS: usize = 60;

/// The mission card the app shows: one glance at status, steps and what the user has to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: MissionId,
    pub title: String,
    pub status: MissionStatus,
    pub status_label: String,
    /// Display name of the Orbi that owns the mission.
    pub owner: String,
    pub elapsed_secs: i64,
    pub done_when: String,
    pub steps: Vec<CardStep>,
    /// Titles of the open steps the user has to do.
    pub waits_for_user: Vec<String>,
    /// What still stops the mission from being done, as plain sentences.
    pub open: Vec<String>,
}

/// One step of the current plan on the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardStep {
    pub position: i64,
    pub title: String,
    pub owner: String,
    pub status: StepStatus,
    /// Short label of the proof, never the raw value.
    pub proof: Option<String>,
    /// How long a running step has been running.
    pub since_secs: Option<i64>,
    /// First sentence of the note, at most 80 characters.
    pub note: Option<String>,
}

/// The report at the end of a mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: MissionId,
    pub title: String,
    pub status: MissionStatus,
    pub result: String,
    /// The file names of all file proofs, never the paths.
    pub files: Vec<String>,
    /// One short line per proof: step and label.
    pub proofs: Vec<String>,
    /// What is still open: the gate result and the notes of the log.
    pub open: Vec<String>,
    /// What nothing checked: done steps without a required proof, skipped steps with their reason.
    pub not_checked: Vec<String>,
}

/// Longest task or result text inside a lane, in characters.
const LANE_CHARS: usize = 240;

/// Where one handoff of a mission is, as the lane shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneState {
    /// Asked, the other Orbi has not started yet.
    Queued,
    /// The other Orbi works on it.
    Working,
    /// Answered.
    Done,
    /// Failed, cancelled or expired.
    Failed,
}

/// One handoff (a delegation tied to the mission) as the user sees it. Never holds the brief.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lane {
    /// The delegation id. Only a stable key for the browser; never shown as text.
    pub id: i64,
    /// Display name of the asking Orbi.
    pub from: String,
    /// Display name of the asked Orbi.
    pub to: String,
    /// Position of the step this handoff belongs to; `None` for a minimal mission.
    pub step: Option<i64>,
    pub state: LaneState,
    /// "arbeitet", "fertig" ... in the language of the user.
    pub state_label: String,
    /// How long it ran, or has been running.
    pub elapsed_secs: i64,
    /// "Auftrag": the step title (the mission title for a minimal mission), never the brief.
    pub task: String,
    /// "Ergebnis": the `Result` of the answer, or its first two sentences. `None` while open.
    pub result: Option<String>,
}

/// What the server knows about one delegation of a mission; `lane` turns it into a [`Lane`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneInput {
    pub id: i64,
    pub from_bot: String,
    pub to_bot: String,
    /// The delegation status: queued, running, answered, failed, cancelled or expired.
    pub status: String,
    pub step_position: Option<i64>,
    pub step_title: Option<String>,
    pub mission_title: String,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    pub reply: Option<String>,
}

/// One mission as every screen gets it: the chat feed, the overview and the live event.
/// The live event is `{"type":"mission","mission":MissionView,"changed":{"from","to"}|null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionView {
    pub id: MissionId,
    /// The chat as the browser keys it: `bot:<id>` or `group:<id>`.
    pub chat_key: String,
    pub chat_name: String,
    /// A plain ask (no plan yet, revision 0): a compact card and never a report.
    pub minimal: bool,
    pub card: Card,
    pub lanes: Vec<Lane>,
    /// The saved report, only for a done or failed mission with a plan.
    pub report: Option<Report>,
    /// When the report was saved; the browser places the report card by it.
    pub report_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    /// The newest id of the mission log; part of the notification key.
    pub last_event_id: i64,
    /// The server clock when the view was built; the browser ticks from it.
    pub server_now: i64,
}

/// The view of a mission. The report shows only when it was saved (`report_at`), the mission
/// ended done or failed and it has a plan. `events` is the log of the mission.
#[allow(clippy::too_many_arguments)]
pub fn mission_view(
    m: &MissionWithSteps,
    lanes: Vec<Lane>,
    events: &[Event],
    report_text: Option<&str>,
    report_at: Option<i64>,
    last_event_id: i64,
    chat_name: &str,
    names: &HashMap<String, String>,
    lang: Lang,
    now: i64,
) -> MissionView {
    let mission = &m.mission;
    let chat_key = match &mission.chat {
        ChatRef::Direct(id) => format!("bot:{id}"),
        ChatRef::Group(id) => format!("group:{id}"),
    };
    let shows_report = report_at.is_some()
        && mission.revision >= 1
        && matches!(mission.status, MissionStatus::Done | MissionStatus::Failed);
    MissionView {
        id: mission.id,
        chat_key,
        chat_name: chat_name.to_string(),
        minimal: mission.revision == 0,
        card: card(m, names, lang, now),
        lanes,
        report: shows_report.then(|| final_report(m, events, report_text, names, lang)),
        report_at,
        created_at: mission.created_at,
        updated_at: mission.updated_at,
        finished_at: mission.finished_at,
        last_event_id,
        server_now: now,
    }
}

/// One lane. The task is the step title, never the brief; the result is plain text.
pub fn lane(input: &LaneInput, names: &HashMap<String, String>, lang: Lang, now: i64) -> Lane {
    let state = match input.status.as_str() {
        "queued" => LaneState::Queued,
        "running" => LaneState::Working,
        "answered" => LaneState::Done,
        _ => LaneState::Failed,
    };
    let state_label = match (state, lang) {
        (LaneState::Queued, Lang::De) => "wartet",
        (LaneState::Queued, Lang::En) => "waiting",
        (LaneState::Working, Lang::De) => "arbeitet",
        (LaneState::Working, Lang::En) => "working",
        (LaneState::Done, Lang::De) => "fertig",
        (LaneState::Done, Lang::En) => "done",
        (LaneState::Failed, Lang::De) => "nicht geklappt",
        (LaneState::Failed, Lang::En) => "did not work",
    };
    let task = input
        .step_title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or(&input.mission_title);
    let result = match state {
        LaneState::Queued | LaneState::Working => None,
        LaneState::Done | LaneState::Failed => input
            .reply
            .as_deref()
            .map(|reply| clip(&first_sentences(&without_ids(&plain(reply)), 2), LANE_CHARS))
            .filter(|reply| !reply.is_empty()),
    };
    Lane {
        id: input.id,
        from: orbi_name(&input.from_bot, names, lang),
        to: orbi_name(&input.to_bot, names, lang),
        step: input.step_position,
        state,
        state_label: state_label.to_string(),
        elapsed_secs: secs_between(input.created_at, input.finished_at.unwrap_or(now)),
        task: clip(&clean(task), LANE_CHARS),
        result,
    }
}

/// The card of a mission. Only the steps of the current plan show.
pub fn card(m: &MissionWithSteps, names: &HashMap<String, String>, lang: Lang, now: i64) -> Card {
    let mission = &m.mission;
    let steps = sorted_active(m);
    let end = mission.finished_at.unwrap_or(now);
    Card {
        id: mission.id,
        title: clean(&mission.title),
        status: mission.status,
        status_label: status_label(mission.status, lang).to_string(),
        owner: orbi_name(&mission.owner, names, lang),
        elapsed_secs: secs_between(mission.created_at, end),
        done_when: clean(&mission.done_when),
        steps: steps
            .iter()
            .map(|step| card_step(step, &mission.owner, names, lang, now))
            .collect(),
        waits_for_user: steps
            .iter()
            .filter(|step| waits_for_user(step))
            .map(|step| clean(&step.title))
            .collect(),
        open: gate::check(m)
            .iter()
            .map(|missing| missing_text(missing, lang))
            .collect(),
    }
}

fn card_step(
    step: &Step,
    mission_owner: &str,
    names: &HashMap<String, String>,
    lang: Lang,
    now: i64,
) -> CardStep {
    let running_since = match (step.status, step.started_at) {
        (StepStatus::Running, Some(at)) => Some(secs_between(at, now)),
        _ => None,
    };
    CardStep {
        position: step.position,
        title: clean(&step.title),
        owner: step_owner(step, mission_owner, names, lang),
        status: step.status,
        proof: step.proof.as_ref().map(|proof| proof_label(proof, lang)),
        since_secs: running_since,
        note: match step.status {
            StepStatus::Blocked | StepStatus::Failed | StepStatus::Skipped => {
                step.note.as_deref().and_then(short_note)
            }
            _ => None,
        },
    }
}

/// The report of a mission: result, files, proofs, open points and what nothing checked.
///
/// `owner_text` is the closing text of the Orbi; its first two sentences become the result.
/// `events` is the log of this mission.
pub fn final_report(
    m: &MissionWithSteps,
    events: &[Event],
    owner_text: Option<&str>,
    names: &HashMap<String, String>,
    lang: Lang,
) -> Report {
    let mission = &m.mission;
    let steps = sorted_active(m);
    let result = owner_text
        .map(|text| first_sentences(&clean(text), 2))
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}: {}.",
                sentence_part(&mission.title, TITLE_CHARS),
                status_label(mission.status, lang)
            )
        });
    let files = steps
        .iter()
        .filter_map(|step| step.proof.as_ref())
        .filter(|proof| proof.kind == ProofKind::File && !proof.value.trim().is_empty())
        .filter_map(|proof| file_name(&proof.value))
        .map(|name| clip(name, LABEL_CHARS))
        .collect();
    // Only proofs that say something: a file already shows as a chip, and "note" or "handover"
    // name no evidence (the lanes show the handover).
    let proofs = steps
        .iter()
        .filter_map(|step| {
            let proof = step.proof.as_ref().filter(|proof| {
                !matches!(
                    proof.kind,
                    ProofKind::File | ProofKind::Text | ProofKind::Delegation
                )
            })?;
            Some(match lang {
                Lang::De => format!("Schritt {}: {}", step.position, proof_label(proof, lang)),
                Lang::En => format!("Step {}: {}", step.position, proof_label(proof, lang)),
            })
        })
        .collect();
    let mut open: Vec<String> = gate::check(m)
        .iter()
        .map(|missing| missing_text(missing, lang))
        .collect();
    for event in events {
        let note = (event.kind == EventKind::Note)
            .then_some(event.text.as_deref())
            .flatten()
            .map(first_sentence_text)
            .map(|note| clip(&note, OPEN_NOTE_CHARS))
            .filter(|note| !note.is_empty());
        if let Some(note) = note
            && !open.contains(&note)
        {
            open.push(note);
        }
    }
    let not_checked = steps
        .iter()
        .filter_map(|step| not_checked_text(step, &mission.owner, names, lang))
        .collect();
    Report {
        id: mission.id,
        title: clean(&mission.title),
        status: mission.status,
        result,
        files,
        proofs,
        open,
        not_checked,
    }
}

fn not_checked_text(
    step: &Step,
    mission_owner: &str,
    names: &HashMap<String, String>,
    lang: Lang,
) -> Option<String> {
    let who = clip(&step_owner(step, mission_owner, names, lang), NAME_CHARS);
    let title = clip(&clean(&step.title), MISSING_TITLE_CHARS);
    let position = step.position;
    match step.status {
        // Done without a planned proof and without any proof given: nothing backs it.
        StepStatus::Done if step.proof_kind.is_none() && step.proof.is_none() => Some(match lang {
            Lang::De => format!("Schritt {position} „{title}“ ({who}): nicht geprüft."),
            Lang::En => format!("Step {position} \"{title}\" ({who}): not checked."),
        }),
        StepStatus::Skipped => {
            let reason = step.note.as_deref().and_then(short_note)?;
            Some(match lang {
                Lang::De => format!("Schritt {position} „{title}“ übersprungen: {reason}"),
                Lang::En => format!("Step {position} \"{title}\" skipped: {reason}"),
            })
        }
        _ => None,
    }
}

/// A short name for a status, for the card and the report.
pub fn status_label(status: MissionStatus, lang: Lang) -> &'static str {
    let (de, en) = match status {
        MissionStatus::Planning => ("Wird geplant", "Planning"),
        MissionStatus::Running => ("Läuft", "Running"),
        MissionStatus::WaitingUser => ("Wartet auf dich", "Waiting for you"),
        MissionStatus::WaitingMac => ("Wartet auf deinen Mac", "Waiting for your Mac"),
        MissionStatus::PausedLimit => ("Pausiert (Limit)", "Paused (limit)"),
        MissionStatus::Verifying => ("Wird geprüft", "Being checked"),
        MissionStatus::Done => ("Fertig", "Done"),
        MissionStatus::Failed => ("Gescheitert", "Failed"),
        MissionStatus::Cancelled => ("Gestoppt", "Stopped"),
    };
    text(lang, de, en)
}

/// One plain sentence for a point that stops a mission from being done.
pub fn missing_text(missing: &Missing, lang: Lang) -> String {
    match missing {
        Missing::NoSteps => text(
            lang,
            "Es gibt noch keinen Schritt.",
            "There is no step yet.",
        )
        .to_string(),
        Missing::StepOpen { position, title } => {
            let title = clip(&plain(title), MISSING_TITLE_CHARS);
            match lang {
                Lang::De => format!("Schritt {position} „{title}“ ist noch offen."),
                Lang::En => format!("Step {position} \"{title}\" is still open."),
            }
        }
        Missing::ProofMissing {
            position,
            title,
            kind,
        } => {
            let title = clip(&plain(title), MISSING_TITLE_CHARS);
            let kind = kind_word(*kind, lang);
            match lang {
                Lang::De => {
                    format!("Schritt {position} „{title}“: Es fehlt noch ein Beleg ({kind}).")
                }
                Lang::En => {
                    format!("Step {position} \"{title}\": A proof is still missing ({kind}).")
                }
            }
        }
        Missing::ProofWrongKind {
            position,
            title,
            expected,
            given,
        } => {
            let title = clip(&plain(title), MISSING_TITLE_CHARS);
            let expected = kind_word(*expected, lang);
            let given = kind_word(*given, lang);
            match lang {
                Lang::De => format!(
                    "Schritt {position} „{title}“: Der Beleg passt nicht (gebraucht: {expected}, vorhanden: {given})."
                ),
                Lang::En => format!(
                    "Step {position} \"{title}\": The proof does not fit (needed: {expected}, given: {given})."
                ),
            }
        }
        Missing::DelegationNotDone { position, title } => {
            let title = clip(&plain(title), MISSING_TITLE_CHARS);
            match lang {
                Lang::De => {
                    format!("Schritt {position} „{title}“: Die Übergabe ist noch nicht fertig.")
                }
                Lang::En => format!(
                    "Step {position} \"{title}\": The handover to another Orbi is not finished yet."
                ),
            }
        }
        Missing::SkipWithoutReason { position, title } => {
            let title = clip(&plain(title), MISSING_TITLE_CHARS);
            match lang {
                Lang::De => format!("Schritt {position} „{title}“ wurde ohne Grund übersprungen."),
                Lang::En => format!("Step {position} \"{title}\" was skipped without a reason."),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers

fn text<'a>(lang: Lang, de: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::De => de,
        Lang::En => en,
    }
}

/// The steps of the current plan in the order of their positions.
fn sorted_active(m: &MissionWithSteps) -> Vec<&Step> {
    let mut steps: Vec<&Step> = m.active_steps().collect();
    steps.sort_by_key(|step| step.position);
    steps
}

fn waits_for_user(step: &Step) -> bool {
    step.owner == Some(Owner::User) && !step.status.is_closed()
}

/// Whole seconds between two millisecond times; never negative.
fn secs_between(from: i64, to: i64) -> i64 {
    (to.saturating_sub(from) / 1000).max(0)
}

/// The name of an Orbi. One that is gone (deleted) shows as a neutral word, never its id.
fn orbi_name(id: &str, names: &HashMap<String, String>, lang: Lang) -> String {
    names
        .get(id)
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or(text(lang, "ein Orbi", "an Orbi"))
        .to_string()
}

/// A text of the Orbi for the user's screen: no paths, no `#n` ids.
fn clean(text: &str) -> String {
    without_ids(&plain(text))
}

fn step_owner(
    step: &Step,
    mission_owner: &str,
    names: &HashMap<String, String>,
    lang: Lang,
) -> String {
    match &step.owner {
        Some(Owner::User) => text(lang, "du", "you").to_string(),
        Some(Owner::Orbi(id)) => orbi_name(id, names, lang),
        None => orbi_name(mission_owner, names, lang),
    }
}

fn kind_word(kind: ProofKind, lang: Lang) -> &'static str {
    let (de, en) = match kind {
        ProofKind::File => ("Datei", "file"),
        ProofKind::Url => ("Link", "link"),
        ProofKind::Text => ("Notiz", "note"),
        ProofKind::Screenshot => ("Bildschirmfoto", "screenshot"),
        ProofKind::Command => ("geprüfter Befehl", "checked command"),
        ProofKind::Delegation => ("Übergabe", "handover"),
        ProofKind::UserConfirmed => ("deine Bestätigung", "your confirmation"),
    };
    text(lang, de, en)
}

/// A short label for a proof. Never the raw value: a file shows its name, a link its host.
fn proof_label(proof: &Proof, lang: Lang) -> String {
    match proof.kind {
        ProofKind::File => clip(
            file_name(&proof.value).unwrap_or(text(lang, "Datei", "file")),
            LABEL_CHARS,
        ),
        ProofKind::Url => clip(
            host(&proof.value).unwrap_or(text(lang, "Link", "link")),
            LABEL_CHARS,
        ),
        ProofKind::Text => text(lang, "Notiz", "note").to_string(),
        ProofKind::Screenshot => text(lang, "Bildschirmfoto", "screenshot").to_string(),
        ProofKind::Command => text(lang, "Befehl geprüft", "command checked").to_string(),
        ProofKind::Delegation => text(lang, "Übergabe", "Handover").to_string(),
        ProofKind::UserConfirmed => text(lang, "von dir bestätigt", "confirmed by you").to_string(),
    }
}

/// The last part of a path, `None` when nothing is left.
fn file_name(value: &str) -> Option<&str> {
    let trimmed = value.trim().trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then_some(name)
}

/// The host of a link, without scheme, login, port, path, query and fragment.
fn host(value: &str) -> Option<&str> {
    let value = value.trim();
    let rest = value.split_once("://").map_or(value, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if host_port.starts_with('[') {
        host_port.split_inclusive(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let host = host.trim();
    (!host.is_empty()).then_some(host)
}

/// Shortens to `max` characters, ending in "…" when something was cut. Counts characters, so it
/// never cuts inside a UTF-8 character.
fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// The first `count` sentences of a text. A sentence ends at `.`, `!` or `?` followed by white
/// space or the end, so "3.5" stays whole. Without such an end the whole text is one sentence.
fn first_sentences(text: &str, count: usize) -> String {
    let text = text.trim();
    let mut found = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        let ends = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ends && !(c == '.' && is_abbreviation(&text[..index])) {
            found += 1;
            if found == count {
                return text[..index + c.len_utf8()].to_string();
            }
        }
    }
    text.to_string()
}

/// True when the word right before a full stop is no sentence end: a single letter ("z. B."),
/// a number ("Schritt 3."), or a known abbreviation ("bzw.", "ca.", "e.g.").
fn is_abbreviation(before: &str) -> bool {
    let word = before
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or("")
        .trim_start_matches(['(', '"', '\'', '„', '“', '*', '_', '[']);
    if word.is_empty() {
        return false;
    }
    let mut letters = word.chars();
    let single_letter = letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none();
    let number = word.chars().all(|c| c.is_ascii_digit());
    let known = [
        "bzw", "ca", "nr", "usw", "etc", "vgl", "ggf", "evtl", "inkl", "u.a", "d.h", "z.b", "e.g",
        "i.e", "o.ä", "u.ä", "s.o", "s.u",
    ];
    single_letter || number || known.contains(&word.to_lowercase().as_str())
}

/// Replaces paths and links inside a text by what a person can read: a path by its file name,
/// a link by its host. Other words stay as they are; white space becomes single spaces.
fn plain(text: &str) -> String {
    const OPENING: &[char] = &['(', '[', '<', '"', '\'', '„', '“', '»', '«'];
    const CLOSING: &[char] = &[
        '.', ',', ';', ':', '!', '?', ')', ']', '>', '"', '\'', '“', '”', '»', '«',
    ];
    let words: Vec<String> = text
        .split_whitespace()
        .filter_map(|word| {
            let start = word.trim_start_matches(OPENING);
            let lead = &word[..word.len() - start.len()];
            let core = start.trim_end_matches(CLOSING);
            let tail = &start[core.len()..];
            let is_path = looks_like_path(core);
            if !is_path {
                return Some(word.to_string());
            }
            let short = if core.contains("://") {
                host(core)
            } else {
                file_name(core).filter(|name| *name != "~")
            }?;
            Some(format!("{lead}{short}{tail}"))
        })
        .collect();
    words.join(" ")
}

/// A word is a path or link when it has a scheme, starts at a root (`/`, `~/`, `./`, `../`,
/// `\\`, a drive), has two or more separators, or ends in a file name with an extension. A
/// plain word pair such as `und/oder` stays as written.
fn looks_like_path(word: &str) -> bool {
    let separators = word.matches(['/', '\\']).count();
    if separators == 0 {
        return false;
    }
    let rooted = ["/", "~/", "./", "../", "\\"]
        .iter()
        .any(|start| word.starts_with(start))
        || word.as_bytes().get(1..3) == Some(b":\\".as_slice());
    let last = word.rsplit(['/', '\\']).next().unwrap_or("");
    let has_extension = last
        .rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()));
    word.contains("://") || rooted || separators >= 2 || has_extension
}

/// Drops words like `#42` (a delegation or mission number): the user never sees ids.
fn without_ids(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| {
            let core = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '#');
            !(core.len() > 1
                && core.starts_with('#')
                && core[1..].chars().all(|c| c.is_ascii_digit()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first sentence without its closing full stop.
fn first_sentence_text(text: &str) -> String {
    first_sentences(&without_ids(&plain(text)), 1)
        .trim_end_matches(['.', '!', '?', ':', ';', ',', ' '])
        .to_string()
}

/// The first sentence of a note, at most 80 characters; `None` for an empty note.
fn short_note(note: &str) -> Option<String> {
    let first = clip(&first_sentence_text(note), NOTE_CHARS);
    (!first.is_empty()).then_some(first)
}

/// A title or note ready to sit inside a sentence: clipped, without closing punctuation.
fn sentence_part(text: &str, max: usize) -> String {
    clip(&clean(text), max)
        .trim_end_matches(['.', '!', '?', ':', ';', ','])
        .trim_end()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::super::tests::step;
    use super::*;
    use crate::mission::{ChatRef, ContractStatus, Mission};

    const MIN: i64 = 60_000;

    fn names() -> HashMap<String, String> {
        HashMap::from([("ava".to_string(), "Ava".to_string())])
    }

    fn mission(status: MissionStatus, steps: Vec<Step>) -> MissionWithSteps {
        MissionWithSteps {
            mission: Mission {
                id: 7,
                chat: ChatRef::Direct("ava".into()),
                owner: "ava".into(),
                title: "Quartalszahlen prüfen".into(),
                goal: "Quartalszahlen prüfen".into(),
                done_when: "Alle Zahlen stimmen".into(),
                status,
                revision: 1,
                origin_message: None,
                created_at: 0,
                updated_at: 0,
                finished_at: None,
            },
            steps,
        }
    }

    fn titled(position: i64, status: StepStatus, title: &str) -> Step {
        Step {
            title: title.into(),
            ..step(position, status, None)
        }
    }

    fn proven(position: i64, kind: ProofKind, value: &str) -> Step {
        Step {
            proof_kind: Some(kind),
            proof: Some(Proof {
                kind,
                value: value.into(),
                status: None,
                at: 1,
            }),
            ..step(position, StepStatus::Done, None)
        }
    }

    /// Two of four steps done, "Zahlen prüfen" running.
    fn four_steps(status: MissionStatus) -> MissionWithSteps {
        mission(
            status,
            vec![
                step(1, StepStatus::Done, None),
                step(2, StepStatus::Skipped, None),
                titled(3, StepStatus::Running, "Zahlen prüfen"),
                step(4, StepStatus::Todo, None),
            ],
        )
    }

    fn event(kind: EventKind, text: Option<&str>) -> Event {
        Event {
            id: 1,
            mission_id: 7,
            step_id: None,
            kind,
            text: text.map(str::to_string),
            data: serde_json::json!({}),
            at: 1,
        }
    }

    #[test]
    fn replaced_steps_are_hidden_everywhere() {
        let mut m = four_steps(MissionStatus::Running);
        m.steps.push(Step {
            owner: Some(Owner::User),
            ..titled(5, StepStatus::Todo, "Old plan")
        });
        m.steps[4].revised_out = Some(2);
        let card = card(&m, &names(), Lang::En, 12 * MIN);
        assert_eq!(card.steps.len(), 4);
        assert!(card.waits_for_user.is_empty());
        assert!(card.steps.iter().all(|s| s.title != "Old plan"));
        assert!(card.open.iter().all(|text| !text.contains("Old plan")));
    }

    #[test]
    fn status_labels_cover_every_status() {
        let labels: Vec<_> = MissionStatus::ALL
            .into_iter()
            .map(|s| status_label(s, Lang::De))
            .collect();
        assert_eq!(
            labels,
            [
                "Wird geplant",
                "Läuft",
                "Wartet auf dich",
                "Wartet auf deinen Mac",
                "Pausiert (Limit)",
                "Wird geprüft",
                "Fertig",
                "Gescheitert",
                "Gestoppt"
            ]
        );
        let labels: Vec<_> = MissionStatus::ALL
            .into_iter()
            .map(|s| status_label(s, Lang::En))
            .collect();
        assert_eq!(
            labels,
            [
                "Planning",
                "Running",
                "Waiting for you",
                "Waiting for your Mac",
                "Paused (limit)",
                "Being checked",
                "Done",
                "Failed",
                "Stopped"
            ]
        );
    }

    #[test]
    fn card_shows_steps_owner_and_time() {
        let mut m = four_steps(MissionStatus::Running);
        m.mission.created_at = 1_000;
        m.steps[2].started_at = Some(5 * MIN);
        m.steps[2].note = Some("Wartet auf Zahlen. Rest egal.".into());
        m.steps[2].owner = Some(Owner::Orbi("bob".into()));
        let card = card(&m, &names(), Lang::De, 12 * MIN);
        assert_eq!(card.id, 7);
        assert_eq!(card.title, "Quartalszahlen prüfen");
        assert_eq!(card.status, MissionStatus::Running);
        assert_eq!(card.status_label, "Läuft");
        assert_eq!(card.owner, "Ava");
        assert_eq!(card.elapsed_secs, 719);
        assert_eq!(card.done_when, "Alle Zahlen stimmen");
        assert_eq!(card.steps.len(), 4);
        let running = &card.steps[2];
        assert_eq!(running.position, 3);
        assert_eq!(
            running.owner, "ein Orbi",
            "an unknown Orbi never shows its id"
        );
        assert_eq!(running.since_secs, Some(7 * 60));
        // A running step shows no note; a blocked one does.
        assert_eq!(running.note, None);
        assert_eq!(card.steps[0].owner, "Ava");
        assert_eq!(card.steps[0].since_secs, None);
        assert_eq!(card.steps[3].note, None);
        assert_eq!(card.open.len(), 3);
        assert!(card.open[1].starts_with("Schritt 3 „Zahlen prüfen“"));
    }

    #[test]
    fn card_of_a_finished_mission_stops_the_clock() {
        let mut m = mission(MissionStatus::Done, vec![step(1, StepStatus::Done, None)]);
        m.mission.finished_at = Some(3 * MIN);
        let card = card(&m, &names(), Lang::En, 100 * MIN);
        assert_eq!(card.elapsed_secs, 180);
        assert_eq!(card.status_label, "Done");
        assert!(card.open.is_empty());
        let clock_back = card_clock_back();
        assert_eq!(clock_back.elapsed_secs, 0);
    }

    fn card_clock_back() -> Card {
        let mut m = mission(
            MissionStatus::Running,
            vec![step(1, StepStatus::Running, None)],
        );
        m.mission.created_at = 10 * MIN;
        m.steps[0].started_at = Some(10 * MIN);
        card(&m, &names(), Lang::En, MIN)
    }

    #[test]
    fn card_collects_what_waits_for_the_user() {
        let m = mission(
            MissionStatus::WaitingUser,
            vec![
                Step {
                    owner: Some(Owner::User),
                    ..titled(1, StepStatus::Done, "Schon erledigt")
                },
                Step {
                    owner: Some(Owner::User),
                    ..titled(2, StepStatus::Todo, "Vertrag prüfen")
                },
                Step {
                    owner: Some(Owner::User),
                    ..titled(3, StepStatus::Blocked, "Freigabe")
                },
                Step {
                    owner: Some(Owner::User),
                    ..titled(4, StepStatus::Skipped, "Egal")
                },
                titled(5, StepStatus::Todo, "Nicht für dich"),
            ],
        );
        let card = card(&m, &names(), Lang::De, MIN);
        assert_eq!(card.waits_for_user, ["Vertrag prüfen", "Freigabe"]);
        assert_eq!(card.steps[1].owner, "du");
        let en = super::card(&m, &names(), Lang::En, MIN);
        assert_eq!(en.steps[1].owner, "you");
    }

    #[test]
    fn card_orders_steps_by_position() {
        let m = mission(
            MissionStatus::Running,
            vec![
                step(5, StepStatus::Todo, None),
                step(2, StepStatus::Todo, None),
            ],
        );
        let positions: Vec<i64> = card(&m, &names(), Lang::De, MIN)
            .steps
            .iter()
            .map(|s| s.position)
            .collect();
        assert_eq!(positions, [2, 5]);
    }

    #[test]
    fn card_serializes_in_camel_case() {
        let mut m = four_steps(MissionStatus::WaitingUser);
        m.steps[2].started_at = Some(0);
        let json = serde_json::to_value(card(&m, &names(), Lang::De, 12 * MIN)).unwrap();
        let object = json.as_object().unwrap();
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "doneWhen",
                "elapsedSecs",
                "id",
                "open",
                "owner",
                "status",
                "statusLabel",
                "steps",
                "title",
                "waitsForUser"
            ]
        );
        assert_eq!(json["status"], "waiting_user");
        let step = json["steps"][2].as_object().unwrap();
        let mut keys: Vec<_> = step.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "note",
                "owner",
                "position",
                "proof",
                "sinceSecs",
                "status",
                "title"
            ]
        );
        assert_eq!(json["steps"][2]["sinceSecs"], 720);
    }

    fn label(kind: ProofKind, value: &str, lang: Lang) -> String {
        proof_label(
            &Proof {
                kind,
                value: value.into(),
                status: None,
                at: 1,
            },
            lang,
        )
    }

    #[test]
    fn proof_labels_are_short_and_never_raw() {
        let file = "/Users/x/Dokumente/Zahlen Q3.xlsx";
        assert_eq!(label(ProofKind::File, file, Lang::De), "Zahlen Q3.xlsx");
        assert_eq!(
            label(ProofKind::File, "C:\\Temp\\bericht.pdf", Lang::En),
            "bericht.pdf"
        );
        assert_eq!(label(ProofKind::File, "ordner/", Lang::De), "ordner");
        assert_eq!(label(ProofKind::File, "  ", Lang::De), "Datei");
        assert_eq!(label(ProofKind::File, "///", Lang::En), "file");
        let url = "https://user:pw@www.example.com:8443/a/b?token=1#x";
        assert_eq!(label(ProofKind::Url, url, Lang::De), "www.example.com");
        assert_eq!(
            label(ProofKind::Url, "example.org/path", Lang::En),
            "example.org"
        );
        assert_eq!(
            label(ProofKind::Url, "http://[::1]:80/x", Lang::En),
            "[::1]"
        );
        assert_eq!(label(ProofKind::Url, "https://", Lang::De), "Link");
        assert_eq!(label(ProofKind::Url, "", Lang::En), "link");
        assert_eq!(label(ProofKind::Text, "geheimer Text", Lang::De), "Notiz");
        assert_eq!(label(ProofKind::Text, "secret", Lang::En), "note");
        assert_eq!(
            label(ProofKind::Screenshot, "/tmp/s.png", Lang::De),
            "Bildschirmfoto"
        );
        assert_eq!(
            label(ProofKind::Screenshot, "/tmp/s.png", Lang::En),
            "screenshot"
        );
        assert_eq!(
            label(ProofKind::Command, "rm -rf x", Lang::De),
            "Befehl geprüft"
        );
        assert_eq!(
            label(ProofKind::Command, "rm -rf x", Lang::En),
            "command checked"
        );
        assert_eq!(label(ProofKind::Delegation, "42", Lang::De), "Übergabe");
        assert_eq!(label(ProofKind::Delegation, "#42", Lang::En), "Handover");
        assert_eq!(label(ProofKind::Delegation, "abc", Lang::De), "Übergabe");
        assert_eq!(label(ProofKind::Delegation, "", Lang::En), "Handover");
        assert_eq!(
            label(ProofKind::UserConfirmed, "ja", Lang::De),
            "von dir bestätigt"
        );
        assert_eq!(
            label(ProofKind::UserConfirmed, "ja", Lang::En),
            "confirmed by you"
        );
    }

    #[test]
    fn a_long_file_name_is_clipped_on_a_character_border() {
        let name = format!("/x/{}.txt", "ä".repeat(100));
        let text = label(ProofKind::File, &name, Lang::De);
        assert_eq!(text.chars().count(), 60);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn card_steps_show_the_label_of_the_proof() {
        let mut m = mission(
            MissionStatus::Running,
            vec![
                proven(1, ProofKind::File, "/Users/x/zahlen.xlsx"),
                proven(2, ProofKind::Url, "https://example.com/seite"),
            ],
        );
        m.steps[1].proof.as_mut().unwrap().kind = ProofKind::Url;
        let card = card(&m, &names(), Lang::En, MIN);
        assert_eq!(card.steps[0].proof.as_deref(), Some("zahlen.xlsx"));
        assert_eq!(card.steps[1].proof.as_deref(), Some("example.com"));
        assert!(!serde_json::to_string(&card).unwrap().contains("/Users"));
    }

    #[test]
    fn missing_text_in_both_languages() {
        let cases = [
            (
                Missing::NoSteps,
                "Es gibt noch keinen Schritt.",
                "There is no step yet.",
            ),
            (
                Missing::StepOpen {
                    position: 2,
                    title: "Zahlen".into(),
                },
                "Schritt 2 „Zahlen“ ist noch offen.",
                "Step 2 \"Zahlen\" is still open.",
            ),
            (
                Missing::ProofMissing {
                    position: 2,
                    title: "Zahlen".into(),
                    kind: ProofKind::File,
                },
                "Schritt 2 „Zahlen“: Es fehlt noch ein Beleg (Datei).",
                "Step 2 \"Zahlen\": A proof is still missing (file).",
            ),
            (
                Missing::ProofWrongKind {
                    position: 2,
                    title: "Zahlen".into(),
                    expected: ProofKind::File,
                    given: ProofKind::Text,
                },
                "Schritt 2 „Zahlen“: Der Beleg passt nicht (gebraucht: Datei, vorhanden: Notiz).",
                "Step 2 \"Zahlen\": The proof does not fit (needed: file, given: note).",
            ),
            (
                Missing::DelegationNotDone {
                    position: 2,
                    title: "Zahlen".into(),
                },
                "Schritt 2 „Zahlen“: Die Übergabe ist noch nicht fertig.",
                "Step 2 \"Zahlen\": The handover to another Orbi is not finished yet.",
            ),
            (
                Missing::SkipWithoutReason {
                    position: 2,
                    title: "Zahlen".into(),
                },
                "Schritt 2 „Zahlen“ wurde ohne Grund übersprungen.",
                "Step 2 \"Zahlen\" was skipped without a reason.",
            ),
        ];
        for (missing, de, en) in cases {
            assert_eq!(missing_text(&missing, Lang::De), de);
            assert_eq!(missing_text(&missing, Lang::En), en);
        }
    }

    #[test]
    fn missing_text_names_every_proof_kind_and_clips_titles() {
        let kinds: Vec<_> = ProofKind::ALL
            .into_iter()
            .map(|kind| kind_word(kind, Lang::En))
            .collect();
        assert_eq!(
            kinds,
            [
                "file",
                "link",
                "note",
                "screenshot",
                "checked command",
                "handover",
                "your confirmation"
            ]
        );
        let de: Vec<_> = ProofKind::ALL
            .into_iter()
            .map(|kind| kind_word(kind, Lang::De))
            .collect();
        assert_eq!(de[4], "geprüfter Befehl");
        assert_eq!(de[6], "deine Bestätigung");
        let text = missing_text(
            &Missing::StepOpen {
                position: 1,
                title: "Ö".repeat(200),
            },
            Lang::De,
        );
        assert!(text.contains('…'));
        assert!(text.chars().count() < 100);
    }

    #[test]
    fn report_takes_two_sentences_of_the_owner_text() {
        let m = mission(
            MissionStatus::Done,
            vec![proven(1, ProofKind::File, "/x/a.pdf")],
        );
        let owner_text = "  Die Zahlen stimmen. Der Bericht liegt bereit! Mehr gibt es nicht.";
        let report = final_report(&m, &[], Some(owner_text), &names(), Lang::De);
        assert_eq!(
            report.result,
            "Die Zahlen stimmen. Der Bericht liegt bereit!"
        );
        let one = final_report(&m, &[], Some("Version 3.5 ist fertig"), &names(), Lang::De);
        assert_eq!(one.result, "Version 3.5 ist fertig");
        let question = final_report(&m, &[], Some("Passt das? Ja. Super."), &names(), Lang::En);
        assert_eq!(question.result, "Passt das? Ja.");
        let umlauts = final_report(&m, &[], Some("Über Öl. Äpfel."), &names(), Lang::De);
        assert_eq!(umlauts.result, "Über Öl. Äpfel.");
    }

    #[test]
    fn report_without_owner_text_uses_title_and_status() {
        let m = mission(MissionStatus::Done, vec![]);
        for text in [None, Some(""), Some("   \n")] {
            let de = final_report(&m, &[], text, &names(), Lang::De);
            assert_eq!(de.result, "Quartalszahlen prüfen: Fertig.");
            let en = final_report(&m, &[], text, &names(), Lang::En);
            assert_eq!(en.result, "Quartalszahlen prüfen: Done.");
        }
        let failed = mission(MissionStatus::Failed, vec![]);
        let report = final_report(&failed, &[], None, &names(), Lang::En);
        assert_eq!(report.result, "Quartalszahlen prüfen: Failed.");
        assert_eq!(report.status, MissionStatus::Failed);
        assert_eq!(report.id, 7);
        assert_eq!(report.title, "Quartalszahlen prüfen");
    }

    #[test]
    fn report_lists_files_and_proofs() {
        let mut m = mission(
            MissionStatus::Done,
            vec![
                proven(1, ProofKind::File, "/Users/x/a.pdf"),
                proven(2, ProofKind::Url, "https://example.com/x"),
                proven(3, ProofKind::File, "/Users/x/b.csv"),
                proven(4, ProofKind::File, "  "),
                step(5, StepStatus::Done, None),
            ],
        );
        m.steps[3].proof.as_mut().unwrap().value = "  ".into();
        m.steps.push(Step {
            revised_out: Some(2),
            ..proven(6, ProofKind::File, "/Users/x/old.txt")
        });
        let report = final_report(&m, &[], None, &names(), Lang::De);
        assert_eq!(report.files, ["a.pdf", "b.csv"]);
        // Files show as chips, not again as proofs.
        assert_eq!(report.proofs, ["Schritt 2: example.com"]);
        let en = final_report(&m, &[], None, &names(), Lang::En);
        assert_eq!(en.proofs[0], "Step 2: example.com");
    }

    #[test]
    fn a_step_with_a_given_proof_is_not_listed_as_unchecked() {
        let m = mission(
            MissionStatus::Done,
            vec![Step {
                proof_kind: None,
                ..proven(1, ProofKind::Text, "Zusammenfassung gesendet")
            }],
        );
        let report = final_report(&m, &[], None, &names(), Lang::De);
        assert!(report.not_checked.is_empty());
    }

    #[test]
    fn report_not_checked_lists_unproven_done_and_skipped_with_reason() {
        let m = mission(
            MissionStatus::Done,
            vec![
                proven(1, ProofKind::Text, "ok"),
                titled(2, StepStatus::Done, "Kurz geschaut"),
                Step {
                    note: Some("Nicht nötig. Alles da.".into()),
                    ..titled(3, StepStatus::Skipped, "Extra")
                },
                titled(4, StepStatus::Skipped, "Ohne Grund"),
                Step {
                    owner: Some(Owner::User),
                    ..titled(5, StepStatus::Done, "Selbst gemacht")
                },
                titled(6, StepStatus::Todo, "Noch offen"),
            ],
        );
        let de = final_report(&m, &[], None, &names(), Lang::De);
        assert_eq!(
            de.not_checked,
            [
                "Schritt 2 „Kurz geschaut“ (Ava): nicht geprüft.",
                "Schritt 3 „Extra“ übersprungen: Nicht nötig",
                "Schritt 5 „Selbst gemacht“ (du): nicht geprüft.",
            ]
        );
        let en = final_report(&m, &[], None, &names(), Lang::En);
        assert_eq!(
            en.not_checked,
            [
                "Step 2 \"Kurz geschaut\" (Ava): not checked.",
                "Step 3 \"Extra\" skipped: Nicht nötig",
                "Step 5 \"Selbst gemacht\" (you): not checked.",
            ]
        );
    }

    #[test]
    fn report_open_joins_the_gate_and_the_notes() {
        let m = mission(
            MissionStatus::Verifying,
            vec![
                step(1, StepStatus::Done, None),
                titled(2, StepStatus::Todo, "Zahlen"),
            ],
        );
        let events = [
            event(EventKind::StepDone, Some("Wird ignoriert")),
            event(EventKind::Note, Some("Tabelle 3 fehlt noch. Rest egal.")),
            event(EventKind::Note, Some("Tabelle 3 fehlt noch!")),
            event(EventKind::Note, None),
            event(EventKind::Note, Some("   ")),
            event(EventKind::Note, Some(&"Ö".repeat(300))),
        ];
        let report = final_report(&m, &events, None, &names(), Lang::De);
        assert_eq!(report.open.len(), 3);
        assert_eq!(report.open[0], "Schritt 2 „Zahlen“ ist noch offen.");
        assert_eq!(report.open[1], "Tabelle 3 fehlt noch");
        assert_eq!(report.open[2].chars().count(), 120);
        assert!(report.open[2].ends_with('…'));
        assert!(!report.open.iter().any(|text| text.contains("ignoriert")));
        let done = mission(MissionStatus::Done, vec![step(1, StepStatus::Done, None)]);
        assert!(
            final_report(&done, &[], None, &names(), Lang::En)
                .open
                .is_empty()
        );
    }

    #[test]
    fn report_serializes_in_camel_case() {
        let m = mission(
            MissionStatus::Done,
            vec![proven(1, ProofKind::File, "/x/a.pdf")],
        );
        let json = serde_json::to_value(final_report(&m, &[], Some("Fertig."), &names(), Lang::De))
            .unwrap();
        let mut keys: Vec<_> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "files",
                "id",
                "notChecked",
                "open",
                "proofs",
                "result",
                "status",
                "title"
            ]
        );
        assert_eq!(json["status"], "done");
        assert_eq!(json["files"][0], "a.pdf");
    }

    #[test]
    fn handovers_notes_and_files_are_no_listed_proofs() {
        let m = mission(
            MissionStatus::Done,
            vec![Step {
                proof_kind: Some(ProofKind::Delegation),
                proof: Some(Proof {
                    kind: ProofKind::Delegation,
                    value: "9".into(),
                    status: Some(ContractStatus::Done),
                    at: 1,
                }),
                ..step(1, StepStatus::Done, None)
            }],
        );
        let report = final_report(&m, &[], None, &names(), Lang::De);
        assert!(report.proofs.is_empty());
        assert!(report.files.is_empty());
    }

    #[test]
    fn text_helpers_never_split_a_character() {
        assert_eq!(clip("kurz", 10), "kurz");
        assert_eq!(clip("  kurz  ", 10), "kurz");
        assert_eq!(clip("äöüäöü", 6), "äöüäöü");
        assert_eq!(clip("äöüäöüx", 6), "äöüäö…");
        assert_eq!(clip("ab cdefgh", 4), "ab…");
        assert_eq!(clip("日本語のテキスト", 4), "日本語…");
        assert_eq!(clip("x", 0), "…");
        assert_eq!(first_sentences("Ärger. Öl!", 1), "Ärger.");
        assert_eq!(first_sentences("Ärger. Öl!", 2), "Ärger. Öl!");
        assert_eq!(first_sentences("Ärger. Öl!", 5), "Ärger. Öl!");
        assert_eq!(first_sentences("Wert 3.5 ok. Mehr", 1), "Wert 3.5 ok.");
        assert_eq!(first_sentences("Ohne Ende", 2), "Ohne Ende");
        assert_eq!(first_sentences("", 2), "");
        assert_eq!(first_sentence_text("Ende gut!!"), "Ende gut");
        assert_eq!(short_note("  "), None);
        assert_eq!(short_note("..."), None);
        let long = short_note(&"ä".repeat(200)).unwrap();
        assert_eq!(long.chars().count(), 80);
        assert_eq!(sentence_part("Titel.", 10), "Titel");
        assert_eq!(sentence_part("Ein sehr langer Titel", 8), "Ein seh…");
    }

    #[test]
    fn seconds_between_never_goes_negative() {
        assert_eq!(secs_between(0, 59_999), 59);
        assert_eq!(secs_between(10_000, 0), 0);
        assert_eq!(secs_between(i64::MIN, i64::MAX), i64::MAX / 1000);
    }

    #[test]
    fn abbreviations_and_numbers_do_not_end_a_sentence() {
        let text = "Ich habe z. B. die Zahlen geprüft. Alles passt.";
        assert_eq!(first_sentences(text, 2), text);
        assert_eq!(
            first_sentences(text, 1),
            "Ich habe z. B. die Zahlen geprüft."
        );
        assert_eq!(
            first_sentences("Das gilt bzw. ca. so. Dann", 1),
            "Das gilt bzw. ca. so."
        );
        assert_eq!(
            first_sentences("Siehe Nr. 5 usw. weiter. Ende", 1),
            "Siehe Nr. 5 usw. weiter."
        );
        assert_eq!(
            first_sentences("Schritt 1. Dann 2. Ende.", 1),
            "Schritt 1. Dann 2. Ende."
        );
        assert_eq!(
            first_sentences("It is e.g. fine. Next", 1),
            "It is e.g. fine."
        );
        assert_eq!(
            short_note("Fehlt z. B. der Login").as_deref(),
            Some("Fehlt z. B. der Login")
        );
        assert_eq!(first_sentences("Fertig! Weiter", 1), "Fertig!");
    }

    #[test]
    fn paths_and_links_become_names_in_all_texts() {
        let path = "/Users/ava/Berichte/zahlen.xlsx";
        let m = mission(
            MissionStatus::Running,
            vec![Step {
                note: Some(format!(
                    "Lege {path} an, siehe ~/Notizen/a.md und https://x.example/a?b=1."
                )),
                ..titled(1, StepStatus::Running, &format!("Öffne {path}"))
            }],
        );
        let blocked = Step {
            status: StepStatus::Blocked,
            ..m.steps[0].clone()
        };
        let card = card(
            &mission(MissionStatus::Running, vec![blocked.clone()]),
            &names(),
            Lang::De,
            MIN,
        );
        assert_eq!(
            card.steps[0].note.as_deref(),
            Some("Lege zahlen.xlsx an, siehe a.md und x.example")
        );
        let skipped = Step {
            status: StepStatus::Skipped,
            ..blocked
        };
        let report = final_report(
            &mission(MissionStatus::Done, vec![skipped]),
            &[],
            None,
            &names(),
            Lang::De,
        );
        let line = report.not_checked.join(" ");
        assert!(
            line.contains("zahlen.xlsx") && !line.contains('/'),
            "{line}"
        );
        let open = mission(
            MissionStatus::Running,
            vec![titled(1, StepStatus::Todo, &format!("Lies {path}"))],
        );
        let open = final_report(&open, &[], None, &names(), Lang::De)
            .open
            .join(" ");
        assert!(
            open.contains("Lies zahlen.xlsx") && !open.contains('/'),
            "{open}"
        );
        assert_eq!(plain("a/b/c (C:\\x\\y.txt), ok."), "c (y.txt), ok.");
        assert_eq!(
            plain("Lies und/oder prüfe docs/zahlen.csv."),
            "Lies und/oder prüfe zahlen.csv."
        );
        assert_eq!(
            plain("Siehe ~/Desktop und https://example.com/a"),
            "Siehe Desktop und example.com"
        );
    }

    #[test]
    fn card_shows_notes_only_for_blocked_failed_and_skipped() {
        let with_note = |status| Step {
            note: Some("Alter Hinweis".into()),
            ..step(1, status, None)
        };
        for (status, shown) in [
            (StepStatus::Todo, false),
            (StepStatus::Running, false),
            (StepStatus::Done, false),
            (StepStatus::Blocked, true),
            (StepStatus::Failed, true),
            (StepStatus::Skipped, true),
        ] {
            let c = card(
                &mission(MissionStatus::Running, vec![with_note(status)]),
                &names(),
                Lang::De,
                MIN,
            );
            assert_eq!(c.steps[0].note.is_some(), shown, "{status:?}");
        }
    }

    /// The keys of a built `MissionView` are the keys of `tests/web/fixtures/missions.json`: the
    /// browser tests and the server cannot drift apart.
    fn key_paths(
        value: &serde_json::Value,
        prefix: &str,
        out: &mut std::collections::BTreeSet<String>,
    ) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, inner) in map {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    out.insert(path.clone());
                    key_paths(inner, &path, out);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    key_paths(item, &format!("{prefix}[]"), out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn the_fixture_has_the_keys_of_a_mission_view() {
        let mut steps = vec![
            titled(1, StepStatus::Done, "Eins"),
            titled(2, StepStatus::Running, "Zwei"),
            titled(3, StepStatus::Blocked, "Drei"),
        ];
        steps[0].proof = Some(Proof {
            kind: ProofKind::File,
            value: "/a/b/zahlen.xlsx".into(),
            status: None,
            at: 0,
        });
        steps[1].started_at = Some(0);
        steps[2].note = Some("Wartet auf die Freigabe.".into());
        let mut m = mission(MissionStatus::Done, steps);
        m.mission.finished_at = Some(5);
        let input = LaneInput {
            id: 1,
            from_bot: "ava".into(),
            to_bot: "bea".into(),
            status: "answered".into(),
            step_position: Some(2),
            step_title: Some("Zwei".into()),
            mission_title: "Quartalszahlen prüfen".into(),
            created_at: 0,
            finished_at: Some(MIN),
            reply: Some("Alles stimmt. Danke.".into()),
        };
        let lane = lane(&input, &names(), Lang::De, 2 * MIN);
        let built = mission_view(
            &m,
            vec![lane],
            &[],
            Some("Fertig."),
            Some(10),
            3,
            "Ava",
            &names(),
            Lang::De,
            2 * MIN,
        );
        assert!(built.report.is_some());
        let mut ours = std::collections::BTreeSet::new();
        key_paths(&serde_json::to_value(&built).unwrap(), "", &mut ours);

        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tests/web/fixtures/missions.json"))
                .unwrap();
        let mut theirs = std::collections::BTreeSet::new();
        for name in [
            "running",
            "waitingUser",
            "minimal",
            "done",
            "failed",
            "cancelled",
        ] {
            key_paths(&fixture[name], "", &mut theirs);
        }
        assert_eq!(ours, theirs);
    }

    #[test]
    fn a_report_shows_only_when_saved_for_a_planned_mission_that_ended() {
        let m = mission(MissionStatus::Done, vec![]);
        let view = |m: &MissionWithSteps, at: Option<i64>| {
            mission_view(m, vec![], &[], None, at, 0, "Ava", &names(), Lang::De, MIN)
        };
        assert!(view(&m, None).report.is_none());
        assert!(view(&m, Some(1)).report.is_some());
        let mut minimal = m.clone();
        minimal.mission.revision = 0;
        assert!(view(&minimal, Some(1)).report.is_none());
        assert!(view(&minimal, Some(1)).minimal);
        let running = mission(MissionStatus::Running, vec![]);
        assert!(view(&running, Some(1)).report.is_none());
        let cancelled = mission(MissionStatus::Cancelled, vec![]);
        assert!(view(&cancelled, Some(1)).report.is_none());
    }

    #[test]
    fn a_lane_shows_the_step_title_and_never_the_brief() {
        let input = LaneInput {
            id: 9,
            from_bot: "ava".into(),
            to_bot: "bea".into(),
            status: "running".into(),
            step_position: Some(2),
            step_title: None,
            mission_title: "Wetter prüfen".into(),
            created_at: 0,
            finished_at: None,
            reply: Some("noch nicht".into()),
        };
        let lane = lane(&input, &names(), Lang::En, 3 * MIN);
        assert_eq!(lane.task, "Wetter prüfen");
        assert_eq!(lane.result, None);
        assert_eq!(lane.state_label, "working");
        assert_eq!(lane.elapsed_secs, 180);
        assert_eq!(lane.to, "an Orbi", "an unknown Orbi never shows its id");
    }

    #[test]
    fn lanes_and_reports_hold_no_paths_ids_or_brief() {
        let input = LaneInput {
            id: 9,
            from_bot: "ava".into(),
            to_bot: "bea".into(),
            status: "answered".into(),
            step_position: Some(1),
            step_title: Some("Zahlen prüfen".into()),
            mission_title: "Quartal".into(),
            created_at: 0,
            finished_at: Some(MIN),
            reply: Some(
                "Ich habe /Users/x/geheim/zahlen.xlsx gelesen. Übergabe #9 ist fertig.".into(),
            ),
        };
        let lane = lane(&input, &names(), Lang::De, 2 * MIN);
        let json = serde_json::to_string(&lane).unwrap();
        assert!(!json.contains("/Users"), "{json}");
        assert!(!json.contains('#'), "{json}");
        assert!(json.contains("zahlen.xlsx"), "{json}");
        let mut steps = vec![titled(
            1,
            StepStatus::Done,
            "Eins in /Users/x/geheim/a.txt (#4)",
        )];
        steps[0].proof = Some(Proof {
            kind: ProofKind::File,
            value: "/a/b/zahlen.xlsx".into(),
            status: None,
            at: 0,
        });
        let mut m = mission(MissionStatus::Done, steps);
        m.mission.title = "Bericht für #12 aus /Users/x/geheim/b.pdf".into();
        m.mission.done_when = "Datei /Users/x/geheim/c.pdf liegt da (#12)".into();
        let note = Event {
            id: 1,
            mission_id: 1,
            step_id: None,
            kind: EventKind::Note,
            text: Some("Übergabe #7 an Bea ist abgebrochen".into()),
            data: serde_json::json!({}),
            at: 1,
        };
        let view = mission_view(
            &m,
            vec![lane],
            &[note],
            Some("Alles da, siehe /Users/x/geheim/zahlen.xlsx und #12. Zweiter Satz."),
            Some(10),
            1,
            "Ava",
            &names(),
            Lang::De,
            MIN,
        );
        let everything = serde_json::to_string(&view.card).unwrap();
        assert!(!everything.contains("/Users"), "{everything}");
        assert!(!everything.contains('#'), "{everything}");
        let report = view.report.unwrap();
        let shown = serde_json::to_string(&report).unwrap();
        assert!(!shown.contains("/Users"), "{shown}");
        assert!(!shown.contains('#'), "{shown}");
        assert!(report.result.starts_with("Alles da"), "{}", report.result);
        assert_eq!(report.files, ["zahlen.xlsx"]);
        assert!(report.open.iter().any(|o| o.contains("Übergabe an Bea")));
        let json = serde_json::to_string(&view.lanes).unwrap() + &report.open.join(" ");
        assert!(!json.contains('#'), "{json}");
    }
}
