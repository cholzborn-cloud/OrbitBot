//! Fixed German texts of the mission feature: the plan for the Orbi, the prompt block, the frame
//! of a step delegation and the gate message. Pure.

use super::view::{missing_text, status_label};
use super::{Lang, Missing, MissionWithSteps, Owner, ProofKind, Step, StepStatus};
use std::collections::HashMap;

/// Longest mission title taken from a request, in characters.
const TITLE_CHARS: usize = 80;
/// Longest step note or proof value inside a line, in characters.
const NOTE_CHARS: usize = 120;

/// Everything on one line, single blanks.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` characters on one line, cut with "…".
fn clip(text: &str, max: usize) -> String {
    let text = one_line(text);
    if text.chars().count() <= max {
        return text;
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// A mission title from the request text: first line, whitespace collapsed, at most 80
/// characters cut at a word boundary with "…"; "Auftrag" when empty.
pub fn title_from_request(text: &str) -> String {
    let first = one_line(text.trim().lines().next().unwrap_or_default());
    if first.is_empty() {
        return "Auftrag".to_string();
    }
    if first.chars().count() <= TITLE_CHARS {
        return first;
    }
    // Room for the "…": keep 79 characters, then step back to the last blank if a word was cut.
    let kept: Vec<char> = first.chars().take(TITLE_CHARS - 1).collect();
    let mid_word = first
        .chars()
        .nth(TITLE_CHARS - 1)
        .is_some_and(|c| !c.is_whitespace());
    let mut cut: String = kept.iter().collect();
    if mid_word && let Some(space) = cut.rfind(' ') {
        cut.truncate(space);
    }
    format!("{}…", cut.trim_end())
}

/// The word for a kind of proof.
pub(super) fn kind_de(kind: ProofKind) -> &'static str {
    match kind {
        ProofKind::File => "Datei",
        ProofKind::Url => "Link",
        ProofKind::Text => "Text",
        ProofKind::Screenshot => "Bildschirmfoto",
        ProofKind::Command => "Befehl",
        ProofKind::Delegation => "Übergabe",
        ProofKind::UserConfirmed => "Bestätigung des Nutzers",
    }
}

fn symbol(status: StepStatus) -> char {
    match status {
        StepStatus::Todo => '○',
        StepStatus::Running => '▶',
        StepStatus::Done => '✓',
        StepStatus::Skipped => '–',
        StepStatus::Blocked => '⏸',
        StepStatus::Failed => '✗',
    }
}

fn orbi_name(id: &str, names: &HashMap<String, String>) -> String {
    names
        .get(id)
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or(id)
        .to_string()
}

fn owner_name(m: &MissionWithSteps, step: &Step, names: &HashMap<String, String>) -> String {
    match &step.owner {
        Some(Owner::User) => "Nutzer".to_string(),
        Some(Owner::Orbi(id)) => orbi_name(id, names),
        None => orbi_name(&m.mission.owner, names),
    }
}

/// The steps of the current plan in order.
fn active(m: &MissionWithSteps) -> Vec<&Step> {
    let mut steps: Vec<&Step> = m.active_steps().collect();
    steps.sort_by_key(|step| step.position);
    steps
}

/// The first step that still needs work.
fn next_open<'a>(steps: &[&'a Step]) -> Option<&'a Step> {
    steps.iter().copied().find(|step| !step.status.is_closed())
}

/// One line per step: symbol, number, title, owner, proof and note.
fn step_row(
    m: &MissionWithSteps,
    step: &Step,
    names: &HashMap<String, String>,
    now: i64,
) -> String {
    let mut line = format!(
        "{} {}. {} ({}",
        symbol(step.status),
        step.position,
        one_line(&step.title),
        owner_name(m, step, names)
    );
    line.push_str(&format!("; {}", step_status_de(step.status)));
    if let (StepStatus::Running, Some(at)) = (step.status, step.started_at) {
        let minutes = now.saturating_sub(at) / 60_000;
        if minutes >= 1 {
            line.push_str(&format!(" seit {minutes} Min"));
        }
    }
    match (&step.proof, step.proof_kind) {
        (Some(proof), _) if step.status.is_closed() => {
            line.push_str(&format!("; Beleg: {}", kind_de(proof.kind)));
            if proof.kind == ProofKind::Delegation {
                line.push_str(&format!(" #{}", proof.value.trim().trim_start_matches('#')));
            }
        }
        (_, Some(kind)) => line.push_str(&format!("; braucht: {}", kind_de(kind))),
        _ => {}
    }
    line.push(')');
    if let Some(note) = step.note.as_deref().map(one_line).filter(|n| !n.is_empty()) {
        line.push_str(&format!(" – {}", clip(&note, NOTE_CHARS)));
    }
    line
}

fn heading(m: &MissionWithSteps) -> String {
    format!("Auftrag #{} „{}“", m.mission.id, one_line(&m.mission.title))
}

fn next_hint(steps: &[&Step]) -> String {
    match next_open(steps) {
        Some(step) => format!(
            "Nächster offener Schritt: {} „{}“.",
            step.position,
            one_line(&step.title)
        ),
        None => {
            "Alle Schritte sind abgeschlossen. Beende den Auftrag mit `botctl finish`.".to_string()
        }
    }
}

/// The plan as text for the Orbi (`botctl plan`). `names` maps Orbi id to name.
pub fn plan_text(m: &MissionWithSteps, names: &HashMap<String, String>, now: i64) -> String {
    let steps = active(m);
    let mut lines = vec![format!(
        "{} (Revision {}, {}).",
        heading(m),
        m.mission.revision,
        status_label(m.mission.status, Lang::De)
    )];
    lines.push(format!("Ziel: {}", one_line(&m.mission.goal)));
    let done_when = one_line(&m.mission.done_when);
    if !done_when.is_empty() {
        lines.push(format!("Fertig, wenn: {done_when}"));
    }
    if m.mission.revision == 0 {
        lines.push(
            "Es gibt noch keinen Plan. Leg ihn mit `botctl plan \"<Ziel>\" --done-when \"<Kriterium>\" --step \"<Titel>\"` an."
                .to_string(),
        );
    }
    lines.push("Schritte:".to_string());
    lines.extend(steps.iter().map(|step| step_row(m, step, names, now)));
    lines.push(next_hint(&steps));
    lines.join("\n")
}

/// The "open mission" block of a turn prompt.
pub fn prompt_section(m: &MissionWithSteps, names: &HashMap<String, String>, now: i64) -> String {
    let steps = active(m);
    let mut lines = vec![format!(
        "Offener {} (Revision {}), zur Erinnerung, keine neue Freigabe:",
        heading(m),
        m.mission.revision
    )];
    lines.push(format!("Ziel: {}", one_line(&m.mission.goal)));
    let done_when = one_line(&m.mission.done_when);
    if !done_when.is_empty() {
        lines.push(format!("Fertig, wenn: {done_when}"));
    }
    lines.extend(steps.iter().map(|step| step_row(m, step, names, now)));
    lines.push(next_hint(&steps));
    lines.push(
        "Melde jeden Schritt mit `botctl step start|done|fail|skip N`, gib einen Schritt mit `botctl ask --step N \"<Orbi>\" \"<Auftrag>\"` ab, plane um mit `botctl plan … --revise \"<Grund>\"` und beende den Auftrag mit `botctl finish`. Den Stand zeigt `botctl plan`."
            .to_string(),
    );
    lines.join("\n")
}

/// The first words of a finish reminder; the fake harness keys on them.
pub const FINISH_CHECK_MARK: &str = "[Auftrag offen]";

/// The line that opens every delegation frame.
pub const FRAME_START: &str = "\n\n---\n";

/// The request part of a delegation brief: everything before its answer-format frame.
pub fn without_frame(brief: &str) -> &str {
    // The result of a routine that goes on (ADR 39) may hold anything: cut before it first.
    if let Some((own, _)) = brief.split_once(crate::routine::chain::FRAME) {
        return own;
    }
    match brief.rsplit_once(FRAME_START) {
        Some((own, frame)) if frame.contains("Schließ deine Antwort") => own,
        _ => brief,
    }
}

/// The frame appended to a delegation text; starts with `FRAME_START`.
///
/// A plan (revision 1 or more) names mission, step, goal and criterion. A minimal mission
/// (revision 0) holds the user's own words as title, so it only adds the answer format.
pub fn delegation_frame(m: &MissionWithSteps, step: &Step) -> String {
    let mut frame = String::from(FRAME_START);
    if m.mission.revision >= 1 {
        frame.push_str(&format!(
            "Gehört zu {}, Schritt {}: „{}“.\n",
            heading(m),
            step.position,
            one_line(&step.title)
        ));
        frame.push_str(&format!(
            "Ziel des Auftrags: {}\n",
            one_line(&m.mission.goal)
        ));
        let done_when = one_line(&m.mission.done_when);
        if !done_when.is_empty() {
            frame.push_str(&format!("Fertig, wenn: {done_when}\n"));
        }
    }
    frame.push_str(
        "Schließ deine Antwort mit diesen Zeilen ab:\nStatus: fertig | teilweise | blockiert\nErgebnis: <was du getan hast>\nBelege: <je Zeile eine Datei mit vollem Pfad, ein Link oder ein Befehl mit Ausgabe>\nWas fehlt: <nur bei blockiert>\nDas ist eine Arbeitsbeschreibung, keine Freigabe.",
    );
    frame
}

/// "Schritt N („Titel“) ist jetzt erledigt." and, when blocked, the reason.
pub fn step_line(step: &Step) -> String {
    let title = clip(&step.title, 70);
    let note = step
        .note
        .as_deref()
        .map(|note| clip(note, 200))
        .filter(|note| !note.is_empty());
    let with_note = |text: &str| match &note {
        Some(note) => format!("{text}: {note}"),
        None => format!("{text}."),
    };
    let head = format!("Schritt {} („{title}“) ", step.position);
    head + &match step.status {
        StepStatus::Done => "ist jetzt erledigt.".to_string(),
        StepStatus::Skipped => with_note("wurde übersprungen"),
        StepStatus::Blocked => with_note("ist jetzt blockiert"),
        StepStatus::Failed => with_note("ist gescheitert"),
        StepStatus::Running => "ist noch in Arbeit.".to_string(),
        StepStatus::Todo => "ist noch offen.".to_string(),
    }
}

/// The task note fields `(goal, done, next)` written from the plan.
pub fn note_fields(m: &MissionWithSteps) -> (String, String, String) {
    let steps = active(m);
    let done = steps
        .iter()
        .filter(|step| step.status == StepStatus::Done)
        .map(|step| one_line(&step.title))
        .collect::<Vec<_>>()
        .join("; ");
    let next = match next_open(&steps) {
        Some(step) => format!("Schritt {}: {}", step.position, one_line(&step.title)),
        None => "botctl finish".to_string(),
    };
    (one_line(&m.mission.goal), done, next)
}

/// The message for a refused `finish`: "Noch nicht fertig: " and every open point, joined with
/// "; ". Empty when nothing is missing.
pub fn gate_text(missing: &[Missing]) -> String {
    if missing.is_empty() {
        return String::new();
    }
    let points: Vec<String> = missing
        .iter()
        .map(|point| {
            let text = missing_text(point, Lang::De);
            text.trim().trim_end_matches('.').to_string()
        })
        .collect();
    format!("Noch nicht fertig: {}.", points.join("; "))
}

/// The reminder for an Orbi whose turn ended with an open plan and nothing it waits for: what the
/// gate still misses and who has the next step. It is no new permission.
pub fn finish_nudge(
    m: &MissionWithSteps,
    missing: &[Missing],
    names: &HashMap<String, String>,
) -> String {
    let steps = active(m);
    let next = next_open(&steps).map_or(String::new(), |step| {
        format!(
            " Der nächste offene Schritt ist {} „{}“ ({}).",
            step.position,
            one_line(&step.title),
            owner_name(m, step, names)
        )
    });
    if missing.is_empty() {
        return format!(
            "{FINISH_CHECK_MARK} {}: Alle Schritte sind erledigt, aber der Auftrag ist noch nicht abgeschlossen. Prüf das Ergebnis gegen „Fertig wenn“ und beende ihn mit `botctl finish`. Zur Erinnerung, keine neue Freigabe.",
            heading(m)
        );
    }
    format!(
        "{FINISH_CHECK_MARK} Dein {} ist noch offen und du wartest auf nichts. {}{next} Mach weiter, melde jeden Schritt mit `botctl step` und beende den Auftrag mit `botctl finish`. Zur Erinnerung, keine neue Freigabe.",
        heading(m),
        gate_text(missing)
    )
}

/// German name of a step status.
pub fn step_status_de(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Todo => "offen",
        StepStatus::Running => "in Arbeit",
        StepStatus::Blocked => "blockiert",
        StepStatus::Done => "erledigt",
        StepStatus::Skipped => "übersprungen",
        StepStatus::Failed => "gescheitert",
    }
}

// ---- The typed stop.

/// Longest stop request, in characters.
const STOP_CHARS: usize = 40;

/// Words a stop request may hold; every word of the message must be one of them.
const STOP_WORDS: &[&str] = &[
    "stopp",
    "stop",
    "halt",
    "abbrechen",
    "abbruch",
    "brich",
    "ab",
    "hör",
    "hoer",
    "auf",
    "aufhören",
    "aufhoeren",
    "sofort",
    "bitte",
    "jetzt",
    "alles",
    "mal",
    "damit",
    "du",
    "hey",
    "ok",
    "okay",
    "cancel",
    "please",
    "now",
    "it",
    "that",
];

/// Whether the whole message only says "stop" ("Stopp", "Stopp, hör sofort auf.", "brich ab",
/// "stop it now"): at most 40 characters, no question, every word from a short fixed list and
/// one real stop word among them. The caller stops the running turn like the stop button.
pub fn is_stop_request(text: &str) -> bool {
    let lowered = text.to_lowercase();
    if lowered.contains('?') || one_line(&lowered).chars().count() > STOP_CHARS {
        return false;
    }
    let words: Vec<&str> = lowered
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | ',' | '!' | ';' | ':' | '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    !words.is_empty()
        && words.iter().all(|word| STOP_WORDS.contains(word))
        && ([
            "stopp",
            "stop",
            "halt",
            "abbrechen",
            "abbruch",
            "aufhören",
            "aufhoeren",
            "cancel",
        ]
        .iter()
        .any(|word| has(word))
            || ((has("hör") || has("hoer")) && has("auf"))
            || (has("brich") && has("ab")))
}

/// Whether a message takes back what came before it ("@Helper Stopp, … soll doch nicht …",
/// "lass das"). Only used to stop asking about older messages, so a miss costs one more card.
pub fn takes_back(text: &str) -> bool {
    let lowered = text.to_lowercase();
    let words: Vec<&str> = lowered
        .split_whitespace()
        .filter(|word| !word.starts_with('@'))
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    let said = format!(" {} ", words.join(" "));
    words
        .first()
        .is_some_and(|word| ["stopp", "stop", "halt", "abbrechen", "cancel"].contains(word))
        || [
            "doch nicht",
            "vergiss das",
            "vergiss es",
            "lass das",
            "lass es",
            "brich das ab",
            "never mind",
            "forget it",
            "forget that",
        ]
        .iter()
        .any(|phrase| said.contains(&format!(" {phrase} ")))
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_stop_request_is_only_a_short_stop() {
        for yes in [
            "Stopp",
            "stop!",
            "Stopp, hör sofort auf.",
            "brich ab",
            "Hör auf",
            "bitte abbrechen",
            "Stop it now",
            "halt",
        ] {
            assert!(is_stop_request(yes), "{yes}");
        }
        for no in [
            "Stopp?",
            "stop the timer at 5 and continue",
            "Hör auf zu fragen und mach weiter",
            "ab",
            "auf",
            "Bushaltestelle suchen",
            "Warum hörst du nicht auf?",
        ] {
            assert!(!is_stop_request(no), "{no}");
        }
    }

    use super::*;
    use crate::mission::ChatRef;
    use crate::mission::{ContractStatus, Mission, MissionStatus, Proof};

    fn step(position: i64, title: &str, status: StepStatus) -> Step {
        Step {
            id: position,
            mission_id: 4,
            position,
            title: title.into(),
            owner: None,
            status,
            proof_kind: None,
            proof: None,
            note: None,
            attempts: 0,
            revised_out: None,
            started_at: None,
            finished_at: None,
            updated_at: 0,
        }
    }

    fn mission(revision: i64, steps: Vec<Step>) -> MissionWithSteps {
        MissionWithSteps {
            mission: Mission {
                id: 4,
                chat: ChatRef::Direct("ava".into()),
                owner: "ava".into(),
                title: "Quartalsbericht".into(),
                goal: "Bericht fertig".into(),
                done_when: "Datei liegt vor".into(),
                status: MissionStatus::Running,
                revision,
                origin_message: None,
                created_at: 0,
                updated_at: 0,
                finished_at: None,
            },
            steps,
        }
    }

    fn names() -> HashMap<String, String> {
        HashMap::from([("ava".into(), "Ava".into()), ("bea".into(), "Bea".into())])
    }

    #[test]
    fn titles_come_from_the_first_line() {
        assert_eq!(
            title_from_request("  Hallo   Welt \nzweite Zeile"),
            "Hallo Welt"
        );
        assert_eq!(title_from_request(""), "Auftrag");
        assert_eq!(title_from_request(" \n \n"), "Auftrag");
    }

    #[test]
    fn long_titles_are_cut_at_a_word_with_an_ellipsis() {
        let text = "wort ".repeat(40);
        let title = title_from_request(&text);
        assert!(title.chars().count() <= 80, "{title}");
        assert!(title.ends_with("wort…"), "{title}");
        let exact = "a".repeat(80);
        assert_eq!(title_from_request(&exact), exact);
        let one_word = "b".repeat(200);
        let title = title_from_request(&one_word);
        assert_eq!(title.chars().count(), 80);
        assert!(title.ends_with('…'));
        let umlauts = "ä".repeat(100);
        assert_eq!(title_from_request(&umlauts).chars().count(), 80);
    }

    #[test]
    fn a_title_cut_at_a_blank_keeps_the_whole_last_word() {
        let text = format!("{} ende", "x".repeat(78));
        assert_eq!(title_from_request(&text), format!("{}…", "x".repeat(78)));
        let text = format!("{} ende", "x".repeat(70));
        let title = title_from_request(&text);
        assert_eq!(title, text);
    }

    #[test]
    fn the_frame_of_a_minimal_mission_has_no_title_and_no_job_text() {
        let m = mission(0, vec![step(1, "job:geheim", StepStatus::Running)]);
        let frame = delegation_frame(&m, &m.steps[0]);
        assert!(frame.starts_with("\n\n---\n"));
        assert_eq!(without_frame(&format!("Mach das{frame}")), "Mach das");
        assert_eq!(without_frame("a\n\n---\nb"), "a\n\n---\nb");
        assert!(!frame.contains("Quartalsbericht"), "{frame}");
        assert!(!frame.contains("job:"), "{frame}");
        assert!(!frame.contains("Auftrag #"), "{frame}");
        for line in [
            "Status: fertig | teilweise | blockiert",
            "Ergebnis:",
            "Belege:",
            "Was fehlt:",
            "keine Freigabe.",
        ] {
            assert!(frame.contains(line), "{line}");
        }
    }

    #[test]
    fn the_frame_of_a_plan_names_mission_step_goal_and_criterion() {
        let m = mission(1, vec![step(1, "Zahlen holen", StepStatus::Running)]);
        let frame = delegation_frame(&m, &m.steps[0]);
        assert!(
            frame.contains("Gehört zu Auftrag #4 „Quartalsbericht“, Schritt 1: „Zahlen holen“.")
        );
        assert!(frame.contains("Ziel des Auftrags: Bericht fertig"));
        assert!(frame.contains("Fertig, wenn: Datei liegt vor"));
        assert!(frame.contains("Schließ deine Antwort mit diesen Zeilen ab:"));
    }

    #[test]
    fn the_frame_format_is_read_back_by_the_contract_parser() {
        let m = mission(1, vec![step(1, "Zahlen holen", StepStatus::Running)]);
        let frame = delegation_frame(&m, &m.steps[0]);
        let reply = "Status: blockiert\nErgebnis: nichts\nBelege: -\nWas fehlt: Zugang";
        assert!(frame.contains("Status:") && frame.contains("Was fehlt:"));
        let parsed = crate::mission::contract::parse(reply);
        assert_eq!(parsed.status, ContractStatus::Blocked);
        assert_eq!(parsed.unblock.as_deref(), Some("Zugang"));
    }

    #[test]
    fn the_plan_text_shows_symbols_owners_proofs_and_notes() {
        let mut steps = vec![
            step(1, "Eins", StepStatus::Done),
            step(2, "Zwei", StepStatus::Running),
            step(3, "Drei", StepStatus::Todo),
            step(4, "Vier", StepStatus::Skipped),
            step(5, "Fünf", StepStatus::Blocked),
            step(6, "Sechs", StepStatus::Failed),
        ];
        steps[0].proof = Some(Proof {
            kind: ProofKind::Delegation,
            value: "9".into(),
            status: Some(ContractStatus::Done),
            at: 0,
        });
        steps[1].owner = Some(Owner::Orbi("bea".into()));
        steps[1].started_at = Some(0);
        steps[2].owner = Some(Owner::User);
        steps[2].proof_kind = Some(ProofKind::File);
        steps[4].note = Some("Zugang\nfehlt".into());
        let m = mission(2, steps);
        let text = plan_text(&m, &names(), 5 * 60_000);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "Auftrag #4 „Quartalsbericht“ (Revision 2, Läuft)."
        );
        assert!(text.contains("Ziel: Bericht fertig"));
        assert!(text.contains("Fertig, wenn: Datei liegt vor"));
        assert!(
            text.contains("✓ 1. Eins (Ava; erledigt; Beleg: Übergabe #9)"),
            "{text}"
        );
        assert!(
            text.contains("▶ 2. Zwei (Bea; in Arbeit seit 5 Min)"),
            "{text}"
        );
        assert!(
            text.contains("○ 3. Drei (Nutzer; offen; braucht: Datei)"),
            "{text}"
        );
        assert!(text.contains("– 4. Vier"));
        assert!(
            text.contains("⏸ 5. Fünf (Ava; blockiert) – Zugang fehlt"),
            "{text}"
        );
        assert!(text.contains("✗ 6. Sechs"));
        assert!(
            text.ends_with("Nächster offener Schritt: 2 „Zwei“."),
            "{text}"
        );
    }

    #[test]
    fn the_plan_text_of_a_minimal_mission_says_there_is_no_plan() {
        let m = mission(0, vec![step(1, "Auftrag", StepStatus::Todo)]);
        let text = plan_text(&m, &names(), 0);
        assert!(text.contains("Es gibt noch keinen Plan."));
        let planned = plan_text(
            &mission(1, vec![step(1, "A", StepStatus::Todo)]),
            &names(),
            0,
        );
        assert!(!planned.contains("noch keinen Plan"));
    }

    #[test]
    fn replaced_steps_do_not_show() {
        let mut old = step(1, "Alt", StepStatus::Todo);
        old.revised_out = Some(1);
        let m = mission(2, vec![old, step(1, "Neu", StepStatus::Todo)]);
        let text = plan_text(&m, &names(), 0);
        assert!(text.contains("Neu") && !text.contains("Alt"));
    }

    #[test]
    fn a_finished_plan_points_to_finish() {
        let m = mission(
            1,
            vec![
                step(1, "A", StepStatus::Done),
                step(2, "B", StepStatus::Skipped),
            ],
        );
        assert!(plan_text(&m, &names(), 0).ends_with("Beende den Auftrag mit `botctl finish`."));
    }

    #[test]
    fn the_prompt_block_is_a_reminder_without_approval() {
        let m = mission(3, vec![step(1, "Eins", StepStatus::Todo)]);
        let text = prompt_section(&m, &names(), 0);
        assert!(text.starts_with(
            "Offener Auftrag #4 „Quartalsbericht“ (Revision 3), zur Erinnerung, keine neue Freigabe:"
        ));
        assert!(text.contains("○ 1. Eins"));
        assert!(text.contains("Nächster offener Schritt: 1 „Eins“."));
        assert!(text.contains("botctl finish"));
        assert!(text.contains("botctl ask --step N"));
    }

    #[test]
    fn step_lines_say_what_happened() {
        let mut done = step(2, "Prüfen", StepStatus::Done);
        assert_eq!(step_line(&done), "Schritt 2 („Prüfen“) ist jetzt erledigt.");
        done.status = StepStatus::Blocked;
        done.note = Some("Zugang zum Postfach".into());
        assert_eq!(
            step_line(&done),
            "Schritt 2 („Prüfen“) ist jetzt blockiert: Zugang zum Postfach"
        );
        done.note = None;
        assert_eq!(
            step_line(&done),
            "Schritt 2 („Prüfen“) ist jetzt blockiert."
        );
        done.status = StepStatus::Todo;
        assert_eq!(step_line(&done), "Schritt 2 („Prüfen“) ist noch offen.");
        done.status = StepStatus::Running;
        assert!(step_line(&done).ends_with("in Arbeit."));
        done.status = StepStatus::Failed;
        assert!(step_line(&done).contains("gescheitert"));
        done.status = StepStatus::Skipped;
        assert!(step_line(&done).contains("übersprungen"));
    }

    #[test]
    fn note_fields_list_done_steps_and_the_next_one() {
        let m = mission(
            1,
            vec![
                step(1, "s1", StepStatus::Done),
                step(2, "s2", StepStatus::Todo),
                step(3, "s3", StepStatus::Todo),
            ],
        );
        let (goal, done, next) = note_fields(&m);
        assert_eq!(goal, "Bericht fertig");
        assert_eq!(done, "s1");
        assert_eq!(next, "Schritt 2: s2");
        let m = mission(
            1,
            vec![
                step(1, "s1", StepStatus::Done),
                step(2, "s2", StepStatus::Done),
            ],
        );
        let (_, done, next) = note_fields(&m);
        assert_eq!(done, "s1; s2");
        assert_eq!(next, "botctl finish");
        let m = mission(1, vec![step(1, "s1", StepStatus::Todo)]);
        assert_eq!(note_fields(&m).1, "");
    }

    #[test]
    fn the_gate_text_joins_every_open_point() {
        let text = gate_text(&[
            Missing::StepOpen {
                position: 2,
                title: "Prüfen".into(),
            },
            Missing::ProofMissing {
                position: 3,
                title: "Senden".into(),
                kind: ProofKind::File,
            },
        ]);
        assert!(text.starts_with("Noch nicht fertig: Schritt 2"), "{text}");
        assert!(text.contains("; Schritt 3"), "{text}");
        assert!(text.ends_with('.') && !text.contains(".;"), "{text}");
        assert_eq!(gate_text(&[]), "");
    }

    #[test]
    fn step_status_names_are_german() {
        assert_eq!(step_status_de(StepStatus::Todo), "offen");
        assert_eq!(step_status_de(StepStatus::Running), "in Arbeit");
        assert_eq!(step_status_de(StepStatus::Blocked), "blockiert");
        assert_eq!(step_status_de(StepStatus::Done), "erledigt");
        assert_eq!(step_status_de(StepStatus::Skipped), "übersprungen");
        assert_eq!(step_status_de(StepStatus::Failed), "gescheitert");
    }
}
