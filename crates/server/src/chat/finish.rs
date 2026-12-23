//! Does a final answer look finished? Pure text checks, no database.

/// What is wrong with a final answer that sounds unfinished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The last sentence announces more work ("now let me", "ich mache jetzt").
    Announces,
    /// The text admits that something is not done yet.
    AdmitsUndone,
}

/// The last sentence starts with one of these (normalised text, word-bounded).
const OPENERS: &[&str] = &[
    "now let me",
    "now i'll",
    "now i will",
    "next let me",
    "let me now",
    "next i'll",
    "next i will",
    "ich mache jetzt",
    "ich mache nun",
    "jetzt mache ich",
    "als nächstes mache ich",
    "als nächstes werde ich",
    "als nächstes baue ich",
    "als nächstes prüfe ich",
    "als nächstes schaue ich",
    "als nächster schritt mache ich",
];

/// Promises anywhere in the closing words.
const PROMISES: &[&str] = &["folgt gleich", "folgt in kürze"];

/// Admissions that work is still open, anywhere in the closing words.
const UNDONE: &[&str] = &[
    "noch nicht erledigt",
    "noch nicht fertig",
    "noch nicht umgesetzt",
    "noch nicht gemacht",
    "not done yet",
    "not yet done",
    "not finished yet",
];

/// How much of the end of the text the promise and admission checks read.
const TAIL_CHARS: usize = 240;

fn last_sentence(text: &str) -> &str {
    let line = text.trim_end().lines().next_back().unwrap_or("");
    let body = line.trim_end_matches(['.', '!', '…']);
    match body.rfind(['.', '!', '?', ':']) {
        Some(i) => &body[i + 1..],
        None => body,
    }
}

/// `Some` when the text promises or admits more work. A text that ends with a
/// question is left alone (that is `refuses_question`'s job).
pub fn open_work(text: &str) -> Option<Reason> {
    use super::narration::normalise;
    let trimmed = text.trim_end();
    if trimmed.ends_with('?') {
        return None;
    }
    let tail_start = trimmed
        .char_indices()
        .rev()
        .nth(TAIL_CHARS)
        .map_or(0, |(i, _)| i);
    let tail = normalise(&trimmed[tail_start..]);
    if UNDONE.iter().any(|p| tail.contains(p)) {
        return Some(Reason::AdmitsUndone);
    }
    if PROMISES.iter().any(|p| tail.contains(p)) {
        return Some(Reason::Announces);
    }
    let last = normalise(last_sentence(trimmed));
    let announces = OPENERS.iter().any(|o| {
        last.strip_prefix(o)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    });
    announces.then_some(Reason::Announces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_work_catches_announcements_in_both_languages() {
        for text in [
            "Der Build läuft. Jetzt mache ich noch den Test.",
            "Fertig mit Teil 1. Ich mache jetzt Teil 2.",
            "Teil 1 steht. Now let me run the tests.",
            "Done with the parser. Now let me wire it up.",
            "Alles gebaut. Als Nächstes schaue ich mir die Logs an.",
            "Erster Teil ist da. Der Rest folgt gleich.",
            "Next I'll update the docs",
        ] {
            assert_eq!(open_work(text), Some(Reason::Announces), "{text}");
        }
    }

    #[test]
    fn open_work_catches_admitted_undone_work() {
        assert_eq!(
            open_work("Die Migration läuft. Der Deploy ist noch nicht erledigt."),
            Some(Reason::AdmitsUndone)
        );
        assert_eq!(
            open_work("Backend ok. Frontend not done yet."),
            Some(Reason::AdmitsUndone)
        );
    }

    #[test]
    fn open_work_leaves_finished_answers_alone() {
        for text in [
            "Alles erledigt. Die Datei liegt auf dem Desktop.",
            "Erledigt. Als Nächstes kannst du die App neu starten.",
            "Done. Now the tests pass and the build is green.",
            "Fertig. Jetzt läuft alles.",
            "Ich habe es gemacht.",
            "",
        ] {
            assert_eq!(open_work(text), None, "{text}");
        }
    }

    #[test]
    fn open_work_leaves_trailing_questions_to_the_question_check() {
        assert_eq!(open_work("Soll ich jetzt das Deployment machen?"), None);
        assert_eq!(open_work("Teil 1 steht. Ich mache jetzt Teil 2?"), None);
        assert_eq!(open_work("Noch nicht erledigt: Deploy. Soll ich?"), None);
    }

    #[test]
    fn open_work_only_reads_the_last_sentence_for_openers() {
        assert_eq!(
            open_work("Ich mache jetzt den Test. Er ist grün, alles ist fertig."),
            None
        );
    }

    #[test]
    fn open_work_reads_only_the_tail_for_admissions() {
        let mut text = String::from("Das ist noch nicht erledigt gewesen.\n");
        text.push_str(&"Alles andere ist inzwischen fertig. ".repeat(20));
        assert_eq!(open_work(&text), None);
    }
}
