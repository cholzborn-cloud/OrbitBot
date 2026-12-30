//! The handoff line (ADR 23): what the user sees of one delegation. It is read from the
//! delegation row, never written, so "exactly once" of ADR 14 is untouched. The brief and the
//! reply are cleaned here, in Rust: the answer-format frame and the list of copied files are
//! the server's own words for the Orbi, not for the user.

use crate::db::Delegation;
use crate::mission::text::without_frame;
use serde::Serialize;

/// Starts the block `carry_files` appends to a brief; the list of copies follows.
const FILES_START: &str = "\n\nDateien von ";
const FILES_MARK: &str = " liegen als Kopie ";
/// Start and end of the line that names the files which stayed behind.
const LEFT_OUT_START: &str = "\n\nNicht mitgegeben: ";
const LEFT_OUT_END: &str = ". Frag nach einer kleineren Fassung oder einzeln danach.";
/// In the line of `carry_files` about whole folders.
const FOLDERS_MARK: &str = " gezeigt, aber ganze Ordner werden nicht weitergegeben.";

/// One handoff as the user's chat shows it (`handoff` on a `sent` or `peer` message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffView {
    pub id: i64,
    pub root_id: i64,
    pub from_bot: String,
    pub to_bot: String,
    /// The one sentence for the user, the asker's `--say`; empty without one, because the brief
    /// speaks to the other Orbi and is never a bubble of the user's chat.
    pub say: String,
    pub brief: String,
    /// The answer of the asked Orbi; only in the state `replied`.
    pub reply: Option<String>,
    /// `asked`, `working`, `replied`, `quiet`, `failed`, `stopped` or `expired`.
    pub state: &'static str,
    /// Why a handoff ended without an answer (`quiet`, `failed`, `stopped`, `expired`).
    pub reason: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    /// Corrections the asker joined to the running job, oldest first (ADR 14 addendum).
    pub notes: Vec<NoteView>,
    /// "Korrektur an X weitergegeben" when there are notes.
    pub note_label: Option<String>,
    /// The files the asked Orbi showed in its own chat during the job: the diff it made is a
    /// card inside the opened line (D17).
    pub files: Vec<FileView>,
    /// The open approval card of the asked Orbi while it works on this job: it waits for the
    /// user in its own chat, so the line says so and links there.
    pub approval: Option<i64>,
}

/// A file of the chat as the handoff line lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub size: i64,
}

/// One correction as the user sees it: the cleaned text, when it was joined, and whether the
/// working Orbi has heard it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteView {
    pub text: String,
    pub at: i64,
    pub delivered: bool,
}

/// The state of a delegation for the user.
pub fn state(d: &Delegation) -> &'static str {
    match d.status.as_str() {
        "queued" => "asked",
        "running" => "working",
        "answered" if has_text(d.reply.as_deref()) => "replied",
        "answered" => "quiet",
        "cancelled" => "stopped",
        "expired" => "expired",
        _ => "failed",
    }
}

fn has_text(text: Option<&str>) -> bool {
    text.is_some_and(|t| !t.trim().is_empty() && t.trim() != "(Keine Antwort.)")
}

/// The line `carry_files` adds for the files that did not go along; "" without one.
pub fn left_out_line(files: &[String]) -> String {
    if files.is_empty() {
        return String::new();
    }
    format!("{LEFT_OUT_START}{}{LEFT_OUT_END}", files.join(", "))
}

/// Where the last block of `carry_files` starts in `text`, if there is one.
fn last_block(text: &str) -> Option<usize> {
    let block = |start: &str, mark: &str| {
        text.rfind(start)
            .filter(|at| text[*at..].contains(mark))
            .unwrap_or(text.len())
    };
    let at = block(FILES_START, FILES_MARK).min(block(LEFT_OUT_START, LEFT_OUT_END));
    (at < text.len()).then_some(at)
}

/// Removes the block that lists the files copied to the asked Orbi and those that stayed behind.
fn without_files(text: &str) -> &str {
    let Some(at) = last_block(text) else {
        return text;
    };
    let mut own = &text[..at];
    // Every turn of a job brings a block of its own: they stand one behind the other.
    let only_files = |part: &str| {
        part.lines().all(|line| {
            let starts = |start: &str| line.starts_with(start.trim_start());
            line.is_empty()
                || line.starts_with("- ")
                || starts(FILES_START)
                || starts(LEFT_OUT_START)
                || line.contains(FOLDERS_MARK)
        })
    };
    while let Some(at) = last_block(own).filter(|at| only_files(&own[*at..])) {
        own = &own[..at];
    }
    own
}

/// The block that lists the files copied to the asked Orbi, or "".
pub fn files_block(text: &str) -> &str {
    &text[without_files(text).len()..]
}

/// The request as the user wrote or the asker meant it: no answer-format frame, no file list.
pub fn shown_brief(raw: &str) -> String {
    without_frame(without_files(raw)).trim().to_string()
}

/// The answer without the file list.
pub fn shown_reply(raw: &str) -> String {
    without_files(raw).trim().to_string()
}

/// The view of one delegation; `to_name` is the asked Orbi's name for the reasons.
pub fn view(d: &Delegation, to_name: &str) -> HandoffView {
    let state = state(d);
    let text = d
        .reply
        .as_deref()
        .map(shown_reply)
        .filter(|t| !t.is_empty() && t != "(Keine Antwort.)");
    let (reply, reason) = match state {
        "replied" => (text, None),
        "quiet" => (None, Some(format!("{to_name} hat ohne Text geantwortet."))),
        "failed" => (
            None,
            Some(text.unwrap_or_else(|| format!("{to_name} ist fehlgeschlagen."))),
        ),
        "stopped" => (
            None,
            Some(text.unwrap_or_else(|| format!("{to_name} wurde gestoppt."))),
        ),
        "expired" => (
            None,
            Some(text.unwrap_or_else(|| format!("{to_name} hat nicht rechtzeitig geantwortet."))),
        ),
        _ => (None, None),
    };
    HandoffView {
        id: d.id,
        root_id: d.root_id,
        from_bot: d.from_bot.clone(),
        to_bot: d.to_bot.clone(),
        say: d.say.as_deref().unwrap_or("").trim().to_string(),
        brief: shown_brief(&d.brief),
        reply,
        state,
        reason,
        created_at: d.created_at,
        finished_at: d.finished_at,
        notes: Vec::new(),
        note_label: None,
        files: Vec::new(),
        approval: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delegation(status: &str, reply: Option<&str>, brief: &str) -> Delegation {
        Delegation {
            id: 7,
            from_bot: "a".into(),
            to_bot: "b".into(),
            origin: None,
            parent_id: None,
            root_id: 7,
            depth: 1,
            brief: brief.into(),
            status: status.into(),
            reply: reply.map(str::to_string),
            delivered_at: None,
            turn_id: 1,
            message_id: None,
            reply_message_id: None,
            created_at: 100,
            deadline: None,
            attempts: 0,
            finished_at: None,
            say: None,
        }
    }

    #[test]
    fn every_status_has_one_state() {
        let state_of = |status, reply| state(&delegation(status, reply, "x"));
        assert_eq!(state_of("queued", None), "asked");
        assert_eq!(state_of("running", None), "working");
        assert_eq!(state_of("answered", Some("Fertig.")), "replied");
        assert_eq!(state_of("answered", Some("  ")), "quiet");
        assert_eq!(state_of("answered", None), "quiet");
        assert_eq!(state_of("answered", Some("(Keine Antwort.)")), "quiet");
        assert_eq!(state_of("failed", Some("Fehler")), "failed");
        assert_eq!(
            state_of("cancelled", Some("Bea wurde gestoppt.")),
            "stopped"
        );
        assert_eq!(
            state_of(
                "expired",
                Some("Darauf hat niemand rechtzeitig geantwortet.")
            ),
            "expired"
        );
    }

    #[test]
    fn only_the_askers_own_sentence_is_shown_never_the_brief() {
        // A follow-up ask without `--say`: the brief speaks to the other Orbi, not to the user.
        let mut d = delegation("queued", None, "Prüf die Zahlen. Danach mail sie weiter.");
        assert_eq!(view(&d, "Bea").say, "");
        d.say = Some("  Ich frage Bea.  ".into());
        assert_eq!(view(&d, "Bea").say, "Ich frage Bea.");
    }

    #[test]
    fn what_stayed_behind_is_for_the_orbi_only() {
        assert_eq!(left_out_line(&[]), "");
        let left = left_out_line(&["„film.mp4“ (über 25 MB)".into()]);
        let list = "\n\nDateien von Ava liegen als Kopie auf deinem Rechner:\n- a.txt → /x/a.txt";
        for block in [left.clone(), format!("{list}{left}")] {
            let raw = format!("Ja.{block}");
            assert_eq!(shown_reply(&raw), "Ja.");
            assert_eq!(files_block(&raw), block);
        }
        // Two turns of one job brought a block each.
        assert_eq!(shown_reply(&format!("Ja.{list}{left}{list}")), "Ja.");
        assert_eq!(shown_reply(&format!("Ja.{left}{left}")), "Ja.");
        let folder = "\n\nAva hat dir „app“ gezeigt, aber ganze Ordner werden nicht weitergegeben. Frag nach den Dateien, die du brauchst.";
        assert_eq!(shown_reply(&format!("Ja.{list}{folder}{list}")), "Ja.");
        // The Orbi's own words stay.
        let between = format!("Eins.{list}\n\nZwei.{list}");
        assert!(shown_reply(&between).ends_with("Zwei."));
        let own = "Fertig.\n\nNicht mitgegeben: die Preise.";
        assert_eq!(shown_reply(own), own);
    }

    #[test]
    fn frame_and_file_list_never_show() {
        let frame = "\n\n---\nGehört zu Auftrag, Schritt 1.\nSchließ deine Antwort mit Status ab.";
        let files = "\n\nDateien von Ava liegen als Kopie auf deinem Rechner (links der Name im Text, rechts dein Pfad):\n- a.txt → /x/a.txt";
        let brief = format!("Lies a.txt{frame}{files}");
        assert_eq!(shown_brief(&brief), "Lies a.txt");
        assert_eq!(shown_brief(&format!("Lies a.txt{files}")), "Lies a.txt");
        assert_eq!(
            shown_brief("Zeig --- nichts\n\n---\nnur ein Strich"),
            "Zeig --- nichts\n\n---\nnur ein Strich"
        );
        assert_eq!(shown_reply(&format!("Fertig.{files}")), "Fertig.");
        let d = delegation("answered", Some(&format!("Fertig.{files}")), &brief);
        let v = view(&d, "Bea");
        assert_eq!(
            (v.brief.as_str(), v.reply.as_deref()),
            ("Lies a.txt", Some("Fertig."))
        );
        assert!(!serde_json::to_string(&v).unwrap().contains("Dateien von"));
    }

    #[test]
    fn an_end_without_an_answer_gives_a_reason_and_no_reply() {
        let quiet = view(&delegation("answered", Some(""), "x"), "Bea");
        assert_eq!((quiet.state, quiet.reply), ("quiet", None));
        assert!(quiet.reason.unwrap().contains("Bea"));
        let failed = view(
            &delegation("failed", Some("Zeitlimit erreicht."), "x"),
            "Bea",
        );
        assert_eq!(
            (failed.reply, failed.reason.as_deref()),
            (None, Some("Zeitlimit erreicht."))
        );
        let stopped = view(&delegation("cancelled", None, "x"), "Bea");
        assert_eq!(stopped.reason.as_deref(), Some("Bea wurde gestoppt."));
        let expired = view(&delegation("expired", None, "x"), "Bea");
        assert!(expired.reason.is_some() && expired.reply.is_none());
        let open = view(&delegation("running", None, "x"), "Bea");
        assert!(open.reason.is_none() && open.reply.is_none());
    }
}
