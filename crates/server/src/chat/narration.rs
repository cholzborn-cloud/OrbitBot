//! Which in-between bubbles are noise: too short, repeated, or a bare announcement.
//! Pure text checks, no database.

/// Why a bubble was held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Fewer than two words.
    TooShort,
    /// The same text (ignoring case and punctuation) was already said in this request.
    Repeated,
    /// Only "I am about to look" with nothing new, after the first sentence went out.
    Announcement,
}

/// Words that mark a problem report. Such a text is never held.
/// Matched anywhere in the normalised clause; see [`COUNTED_FAILURE_WORDS`] for the stems that
/// a "kein"/"0" in front turns into a success.
const FAILURE_WORDS: &[&str] = &[
    "geht nicht",
    "gehen nicht",
    "konnte nicht",
    "konnten nicht",
    "kann nicht",
    "cannot",
    "can't",
    "couldn't",
    "could not",
    "unable to",
    "doesn't work",
    "does not work",
];

/// Openers of a pure announcement (matched on the normalised text, word-bounded).
const ANNOUNCEMENTS: &[&str] = &[
    "ich schaue",
    "ich schau",
    "ich prüfe",
    "ich pruefe",
    "ich mache jetzt",
    "ich mache das",
    "ich sehe nach",
    "ich kümmere mich",
    "ich kuemmere mich",
    "ich lege los",
    "ich starte",
    "ich fange an",
    "ich versuche",
    "ich suche",
    "moment",
    "einen moment",
    "gleich",
    "let me",
    "i'll check",
    "i will check",
    "i'll look",
    "i will look",
    "i'll take a look",
    "i'm going to",
    "i am going to",
    "i'm checking",
    "i'm looking",
    "one moment",
    "just a moment",
    "hold on",
    "working on it",
    "checking",
    "looking",
];

/// Longest text (in words) that can still be a bare announcement.
const ANNOUNCEMENT_MAX_WORDS: usize = 8;

/// Lower-case, punctuation replaced by spaces, whitespace collapsed.
/// The apostrophe stays, so "I'll" keeps its shape; the typographic one is mapped to it.
pub(crate) fn normalise(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| match c {
            '\u{2019}' => "'".to_string(),
            c if c.is_alphanumeric() || c == '\'' => c.to_lowercase().collect(),
            _ => " ".to_string(),
        })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Stems of a problem that can also be counted away: matched inside a word, so compounds and
/// plurals ("Verbindungsfehler", "errors") count, unless the word before says none of them
/// ("keine Fehler", "no errors", "0 failed") or the word says free of them ("fehlerfrei").
const COUNTED_FAILURE_WORDS: &[&str] = &[
    "fehler",
    "fehlgeschlagen",
    "gescheitert",
    "failed",
    "failure",
    "error",
];

/// Words in front of a [`COUNTED_FAILURE_WORDS`] stem that say there are none.
const NONE_WORDS: &[&str] = &[
    "kein",
    "keine",
    "keinen",
    "keinem",
    "keiner",
    "keines",
    "keinerlei",
    "ohne",
    "null",
    "0",
    "no",
    "without",
    "zero",
];

/// The bare problem words a [`NONE_WORDS`] word can count away. A longer word with the same stem
/// is not counted away: "ohne Fehlermeldung" is a crash without a message, not "no error".
const COUNTABLE_FAILURES: &[&str] = &[
    "fehler",
    "fehlern",
    "fehlers",
    "fehlgeschlagen",
    "fehlgeschlagene",
    "fehlgeschlagenen",
    "fehlgeschlagener",
    "gescheitert",
    "gescheiterte",
    "gescheiterten",
    "error",
    "errors",
    "failed",
    "failure",
    "failures",
];

/// Words that say "free of problems"; with "nicht"/"not" in front they are a problem again.
const PROBLEM_FREE: &[&str] = &["fehlerfrei", "fehlerlos"];

/// True when one counted stem in `words[i]` reports a problem. `words` is lower case, `raw` the
/// same words as written: "NULL" in capitals is a value in code or a database, not "zero".
fn counted_failure_at(words: &[&str], raw: &[String], i: usize) -> bool {
    let word = words[i];
    if !COUNTED_FAILURE_WORDS.iter().any(|w| word.contains(w)) {
        return false;
    }
    let before = i.checked_sub(1);
    let negated_before = before.is_some_and(|j| matches!(words[j], "nicht" | "not"));
    let free = PROBLEM_FREE.iter().any(|w| word.contains(w))
        || (word.starts_with("error") && words.get(i + 1) == Some(&"free"));
    if free {
        return negated_before;
    }
    let none_before = before.is_some_and(|j| NONE_WORDS.contains(&words[j]) && raw[j] != "NULL");
    !(none_before && COUNTABLE_FAILURES.contains(&word))
}

/// Whether the `.` or `,` at `chars[k]` sits between two digits ("2.0", "1,5"): part of a number.
fn inside_number(chars: &[char], k: usize) -> bool {
    let digit = |j: Option<usize>| {
        j.and_then(|j| chars.get(j))
            .is_some_and(char::is_ascii_digit)
    };
    matches!(chars[k], '.' | ',') && digit(k.checked_sub(1)) && digit(Some(k + 1))
}

/// The clauses of a text: split at sentence and list marks, never inside a number.
fn clauses(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = vec![String::new()];
    for (k, &c) in chars.iter().enumerate() {
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\n') && !inside_number(&chars, k) {
            out.push(String::new());
        } else if let Some(clause) = out.last_mut() {
            clause.push(c);
        }
    }
    out
}

/// The words of one clause as written: punctuation is a gap, except the apostrophe and a `.` or
/// `,` inside a number, so "Version 2.0" keeps "2.0" and has no "0" in it.
fn clause_words(clause: &str) -> Vec<String> {
    let chars: Vec<char> = clause.chars().collect();
    let spaced: String = chars
        .iter()
        .enumerate()
        .map(|(k, &c)| match c {
            '\u{2019}' => '\'',
            c if c.is_alphanumeric() || c == '\'' => c,
            _ if inside_number(&chars, k) => c,
            _ => ' ',
        })
        .collect();
    spaced.split_whitespace().map(str::to_string).collect()
}

/// True when the text reports a problem; such a bubble must always come through.
/// Checked per clause, so "No. Error while saving" is not read as "no error".
/// "Keine Fehler", "0 errors", "ohne Fehler", "fehlerfrei" and "error-free" are no problem;
/// "Version 2.0 failed", "ohne Fehlermeldung" and "NULL error" are one.
pub(crate) fn has_failure_words(text: &str) -> bool {
    clauses(text).iter().any(|clause| {
        let raw = clause_words(clause);
        let lower: Vec<String> = raw.iter().map(|w| w.to_lowercase()).collect();
        let words: Vec<&str> = lower.iter().map(String::as_str).collect();
        let norm = words.join(" ");
        FAILURE_WORDS.iter().any(|w| norm.contains(w))
            || (0..words.len()).any(|i| counted_failure_at(&words, &raw, i))
    })
}

fn is_announcement(text: &str) -> bool {
    if text.contains('?') || text.contains(':') || text.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    let norm = normalise(text);
    if norm.split(' ').count() > ANNOUNCEMENT_MAX_WORDS {
        return false;
    }
    // More than one sentence means something is said besides the announcement.
    let sentences = text
        .split(['.', '!', '\n'])
        .filter(|s| !s.trim().is_empty())
        .count();
    if sentences > 1 {
        return false;
    }
    let padded = format!("{norm} ");
    ANNOUNCEMENTS
        .iter()
        .any(|a| padded.starts_with(&format!("{a} ")))
}

/// Fewest content words (no [`FILLER_WORDS`]) an interim needs before a later final may take
/// its place: below this it is a status line, never the answer.
const DUPLICATE_MIN_WORDS: usize = 8;

/// Share of the interim's distinct content words that the final must repeat.
const DUPLICATE_SHARE: f64 = 0.6;

/// Words that carry no content: two texts that share only these say different things.
const FILLER_WORDS: &[&str] = &[
    "ich", "du", "er", "sie", "es", "wir", "ihr", "mir", "dir", "mich", "dich", "uns", "euch",
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines",
    "und", "oder", "aber", "denn", "doch", "ja", "so", "wie", "was", "wenn", "dass", "ob", "als",
    "ist", "sind", "war", "bin", "bist", "sein", "hat", "habe", "hast", "haben", "wird", "werden",
    "kann", "mal", "jetzt", "noch", "einmal", "auch", "schon", "gerade", "hier", "da", "dann",
    "für", "fuer", "mit", "von", "vom", "zu", "zum", "zur", "in", "im", "an", "am", "auf", "aus",
    "bei", "nach", "über", "um", "gut", "gern", "gerne", "bitte", "danke", "okay", "ok", "the",
    "a", "an", "and", "or", "but", "i", "you", "it", "we", "is", "are", "was", "be", "have", "has",
    "to", "of", "on", "at", "for", "with", "this", "that", "so", "just", "here", "now", "i'm",
    "i'll", "it's", "let", "me",
];

/// Words of a warning: such an interim keeps its own bubble.
const WARNING_WORDS: &[&str] = &[
    "achtung", "warn", "vorsicht", "risik", "beacht", "caution", "careful",
];

/// Words of money: an interim that names a price or a payment keeps its own bubble.
const MONEY_WORDS: &[&str] = &[
    "euro", "dollar", "preis", "kostet", "kosten", "bezahl", "zahlung", "rechnung", "abbuch",
    "price", "payment", "charged",
];

/// Short words of a warning or of money that match only as a whole word ("eur", not "eure").
const WHOLE_WORDS: &[&str] = &[
    "eur", "usd", "chf", "geld", "gefahr", "danger", "risk", "risky", "cost", "costs", "paid",
    "pay", "warning",
];

/// The interim reports a problem, warns or names money: a final never takes its place.
fn must_stay(text: &str) -> bool {
    let norm = normalise(text);
    let starts = |words: &[&str]| {
        norm.split(' ')
            .any(|w| words.iter().any(|p| w.starts_with(p)))
    };
    has_failure_words(text)
        || text.contains(['€', '$', '£'])
        || starts(WARNING_WORDS)
        || starts(MONEY_WORDS)
        || norm.split(' ').any(|w| WHOLE_WORDS.contains(&w))
}

/// The distinct content words of a normalised text.
fn content_words(norm: &str) -> std::collections::HashSet<&str> {
    norm.split(' ')
        .filter(|w| !w.is_empty() && !FILLER_WORDS.contains(w))
        .collect()
}

/// `interim` shares words with `final_text` but says far less: the start of the work, not the answer.
pub(crate) fn says_far_less(interim: &str, final_text: &str) -> bool {
    let count = |text: &str| content_words(&normalise(text)).len();
    count(interim) * 3 < count(final_text)
}

/// True when `interim` is the answer said once too early: not a short status line, an
/// announcement, or a problem, warning or money text, and at least [`DUPLICATE_SHARE`] of its
/// distinct content words come back in `final_text` (the model sent its whole answer as `say`
/// and again as `say --final`).
pub(crate) fn is_early_final(interim: &str, final_text: &str) -> bool {
    if is_announcement(interim) || must_stay(interim) {
        return false;
    }
    let norm = normalise(interim);
    let words = content_words(&norm);
    if words.len() < DUPLICATE_MIN_WORDS {
        return false;
    }
    let later = normalise(final_text);
    let later = content_words(&later);
    let shared = words.iter().filter(|w| later.contains(*w)).count();
    shared as f64 / words.len() as f64 >= DUPLICATE_SHARE
}

/// The same sentence again, however short, also a warning or a price: nothing is lost when only
/// one of the two stays.
pub(crate) fn same_text(a: &str, b: &str) -> bool {
    let norm = normalise(a);
    a.trim() == b.trim() || !norm.is_empty() && norm == normalise(b)
}

/// The interim a final may take the place of: only the newest open one of the request
/// (`open` newest first), and only when the final repeats it.
pub(crate) fn early_twin<'a, T>(
    open: &'a [T],
    text: impl Fn(&T) -> &str,
    final_text: &str,
) -> Option<&'a T> {
    open.first()
        .filter(|m| same_text(text(m), final_text) || is_early_final(text(m), final_text))
}

/// Words that turn a sentence around or count something: when one differs, the new text says
/// something new ("geschickt" / "nicht geschickt", "zwei" / "drei").
const MEANINGFUL_WORDS: &[&str] = &[
    "nicht",
    "kein",
    "keine",
    "keinen",
    "keinem",
    "keiner",
    "keines",
    "nie",
    "niemals",
    "nichts",
    "niemand",
    "ohne",
    "not",
    "no",
    "never",
    "none",
    "nothing",
    "without",
    "cannot",
    "can't",
    "won't",
    "don't",
    "doesn't",
    "didn't",
    "isn't",
    "aren't",
    "wasn't",
    "weren't",
    "haven't",
    "hasn't",
    "kaum",
    "nur",
    "only",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "fuenf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "zwoelf",
    "zwanzig",
    "dreißig",
    "dreissig",
    "vierzig",
    "fünfzig",
    "fuenfzig",
    "hundert",
    "tausend",
    "million",
    "millionen",
    "erste",
    "erster",
    "zweite",
    "dritte",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "twenty",
    "thirty",
    "hundred",
    "thousand",
    "first",
    "second",
    "third",
    "keins",
    "beide",
    "both",
];

/// The words of a text as `(lower-case word, meaningful)`: meaningful are negations, number
/// words, anything with a digit and a capitalised word that does not open a sentence (a name).
fn words_of(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut sentence_start = true;
        for raw in line.split_whitespace() {
            let word = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'');
            let ends_sentence = raw.ends_with(['.', '!', '?', ':', '…']);
            if !word.is_empty() {
                let lower = normalise(word);
                let capital = word.chars().next().is_some_and(char::is_uppercase)
                    && word.chars().any(char::is_lowercase);
                let meaningful = MEANINGFUL_WORDS.contains(&lower.as_str())
                    || word.chars().any(|c| c.is_ascii_digit())
                    || (capital && !sentence_start);
                for part in lower.split_whitespace() {
                    out.push((part.to_string(), meaningful));
                }
            }
            sentence_start = ends_sentence;
        }
    }
    out
}

/// A year ("2027") that only one of the texts has: restating a text with the year added is not news.
fn is_year(word: &str) -> bool {
    word.len() == 4
        && (word.starts_with("19") || word.starts_with("20"))
        && word.bytes().all(|b| b.is_ascii_digit())
}

/// Two texts that say the same with a few words changed ("Research recherchiert gerade die
/// Ferien" / "Research recherchiert noch die Ferien"): at least five different words each and at
/// least two thirds of the words shared, and the words that differ are not meaningful: no
/// negation, number word, digit or name among them (a progress count or "nicht" is news). A year
/// that only one text has does not count as news. Takes the raw texts: capitals tell a name.
pub(crate) fn near_duplicate(a: &str, b: &str) -> bool {
    let (a, b) = (words_of(a), words_of(b));
    let set = |words: &[(String, bool)]| -> Vec<String> {
        let mut words: Vec<String> = words.iter().map(|(w, _)| w.clone()).collect();
        words.sort();
        words.dedup();
        words
    };
    let (set_a, set_b) = (set(&a), set(&b));
    if set_a.len() < 5 || set_b.len() < 5 {
        return false;
    }
    let shared = set_a.iter().filter(|w| set_b.contains(w)).count();
    let all = set_a.len() + set_b.len() - shared;
    if shared * 3 < all * 2 {
        return false;
    }
    // The meaningful words that only one side has.
    let only = |from: &[(String, bool)], other: &[String]| {
        from.iter()
            .filter(|(w, meaningful)| *meaningful && !other.contains(w))
            .map(|(w, _)| w.clone())
            .collect::<Vec<_>>()
    };
    let (news_a, news_b) = (only(&a, &set_b), only(&b, &set_a));
    let years_only = |news: &[String]| news.iter().all(|w| is_year(w));
    // A year on one side only is fine; a year against another number or word is not.
    years_only(&news_a) && years_only(&news_b) && (news_a.is_empty() || news_b.is_empty())
}

/// Decides whether an in-between bubble is noise.
///
/// `earlier_texts` are the bubbles this request already posted; `first_sent` is
/// true once the request's first sentence went out (an announcement is fine as
/// that first sentence). A text with failure words is never held.
pub fn hold_reason(text: &str, earlier_texts: &[&str], first_sent: bool) -> Option<Reason> {
    if has_failure_words(text) {
        return None;
    }
    let norm = normalise(text);
    if norm.split_whitespace().count() < 2 {
        return Some(Reason::TooShort);
    }
    if earlier_texts
        .iter()
        .any(|t| normalise(t) == norm || near_duplicate(text, t))
    {
        return Some(Reason::Repeated);
    }
    if first_sent && is_announcement(text) {
        return Some(Reason::Announcement);
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_final_repeating_the_interim_takes_its_place() {
        let interim = "Grob so, wenn du die Klausurtage nicht nennst:\n\n- **Mo/Di:** Stoff für die erste Klausur wiederholen\n- **Mi:** Übungsaufgaben rechnen\n- **Do/Fr:** zweite Klausur lernen";
        let last = "Hier ist ein grober Plan für deine Woche:\n\n- **Mo/Di:** Stoff für die erste Klausur wiederholen\n- **Mi:** Übungsaufgaben rechnen\n- **Do/Fr:** zweite Klausur lernen";
        assert!(is_early_final(interim, last));
    }

    #[test]
    fn the_very_same_sentence_is_one_bubble_however_short() {
        for text in ["Ok, jetzt um 16:33 statt 16:32", "Das kostet 5 €.", "👍"] {
            assert!(early_twin(&[text], |m| m, text).is_some(), "{text}");
        }
        assert!(early_twin(&["Ok, um 16:33"], |m| m, "Ok, um 16:34").is_none());
        assert!(early_twin(&["Mach ich!"], |m| m, "Erledigt!").is_none());
    }

    #[test]
    fn a_warning_a_problem_or_money_keeps_its_interim() {
        let warn = "Achtung: Der Zug um 8:12 fällt heute aus, nimm den Bus um 8:20 zur Haltestelle am Markt.";
        assert!(!is_early_final(
            warn,
            &format!("{} Gute Fahrt!", &warn[9..])
        ));
        let money =
            "Die Schuhe gibt es bei Otto für 109,95 € in Größe 43, Lieferung bis Freitag möglich.";
        assert!(!is_early_final(money, money));
        let failed =
            "Die Mail an Anna konnte nicht raus, der Server von Gmail meldet gerade eine Störung.";
        assert!(!is_early_final(failed, failed));
    }

    #[test]
    fn filler_words_alone_make_no_duplicate() {
        let interim = "Ich habe mir das jetzt noch einmal für dich in Ruhe angeschaut und es ist so, wie du es dir gedacht hast: Montag passt.";
        let last = "Ich habe es mir für dich angeschaut und es ist so, wie du es dir gedacht hast: Dienstag ist besser, Montag ist schon voll.";
        assert!(!is_early_final(interim, last));
    }

    #[test]
    fn only_the_newest_open_interim_can_become_the_final() {
        let answer = "Grob so: Montag und Dienstag Stoff wiederholen, Mittwoch Übungsaufgaben rechnen, Donnerstag und Freitag die zweite Klausur lernen.";
        let status = "Ich schau kurz in deinen Kalender.";
        // Newest first: the answer is the newest interim, it is replaced.
        let open = [answer, status];
        assert_eq!(early_twin(&open, |m| m, answer), Some(&answer));
        // A newer status line sits on top: the older answer is no longer the one to replace.
        let open = [status, answer];
        assert_eq!(early_twin(&open, |m| m, answer), None);
    }

    #[test]
    fn a_short_status_line_is_never_an_early_final() {
        let last = "Ich schaue kurz nach. Hier ist der Plan für deine Woche mit allen Klausuren und Terminen.";
        assert!(!is_early_final(
            "Ich schau kurz nach, wann die Klausuren sind.",
            last
        ));
        assert!(!is_early_final("Moment, ich prüfe den Kalender", last));
        // Different content: stays a bubble of its own.
        assert!(!is_early_final(
            "Ich habe den Kalender gelesen und drei Termine gefunden, die sich mit der Klausur überschneiden",
            "Fertig, die Datei liegt im Ordner Downloads."
        ));
    }

    use super::*;

    #[test]
    fn one_word_is_held() {
        assert_eq!(hold_reason("Okay", &[], false), Some(Reason::TooShort));
        assert_eq!(hold_reason("  ...  ", &[], false), Some(Reason::TooShort));
        assert_eq!(hold_reason("", &[], true), Some(Reason::TooShort));
    }

    #[test]
    fn two_words_are_not_too_short() {
        assert_eq!(hold_reason("Alles gut", &[], false), None);
    }

    #[test]
    fn a_repeat_is_held_ignoring_case_and_punctuation() {
        let earlier = ["Die Datei liegt jetzt auf dem Desktop."];
        assert_eq!(
            hold_reason("die datei liegt jetzt auf dem desktop", &earlier, false),
            Some(Reason::Repeated)
        );
        assert_eq!(
            hold_reason("Die Datei liegt jetzt auf dem Desktop!!", &earlier, true),
            Some(Reason::Repeated)
        );
    }

    #[test]
    fn a_near_repeat_with_a_new_fact_is_not_a_repeat() {
        // Negation, a name, a number word or a digit that differs is news.
        assert!(!near_duplicate(
            "Ich habe die Mail an Anna geschickt",
            "Ich habe die Mail an Anna nicht geschickt"
        ));
        assert!(!near_duplicate(
            "Ich habe die Ferien in Bayern jetzt gefunden",
            "Ich habe die Ferien in Berlin jetzt gefunden"
        ));
        assert!(!near_duplicate(
            "Zwei von zehn Seiten sind jetzt fertig geschrieben",
            "Drei von zehn Seiten sind jetzt fertig geschrieben"
        ));
        assert!(!near_duplicate(
            "2 von 10 Seiten sind jetzt fertig geschrieben",
            "3 von 10 Seiten sind jetzt fertig geschrieben"
        ));
        // Harmless words that differ stay a repeat.
        assert!(near_duplicate(
            "Research recherchiert gerade die Ferien in Bayern und schreibt dann",
            "Research recherchiert noch die Ferien in Bayern und schreibt dann"
        ));
        // A capital that only opens a sentence is no name.
        assert!(near_duplicate(
            "Ich suche gerade die Ferien in Bayern heraus. Dann schreibe ich das",
            "Ich suche noch die Ferien in Bayern heraus. Dann schreibe ich das"
        ));
    }

    #[test]
    fn the_long_ferien_pair_is_not_caught_by_the_overlap_rule() {
        // The year is not the reason: only 12 of 20 different words are shared (needs 14).
        assert!(!near_duplicate(
            "Research recherchiert gerade die Ferien und Feiertage 2027 in Bayern. Danach schreibe ich das PDF",
            "Research recherchiert noch die Ferien und Feiertage in Bayern. Sobald das Ergebnis da ist, schreibe ich das PDF"
        ));
    }

    #[test]
    fn a_year_only_one_text_has_is_still_a_repeat() {
        assert!(near_duplicate(
            "Research recherchiert gerade die Ferien und Feiertage 2027 in Bayern schreibe ich",
            "Research recherchiert noch die Ferien und Feiertage in Bayern schreibe ich"
        ));
        assert!(!near_duplicate(
            "Research recherchiert gerade die Ferien und Feiertage 2027 in Bayern schreibe ich",
            "Research recherchiert gerade die Ferien und Feiertage 2028 in Bayern schreibe ich"
        ));
    }

    #[test]
    fn a_near_repeat_is_held() {
        let earlier = ["Research recherchiert gerade die Ferien …"];
        assert_eq!(
            hold_reason("Research recherchiert noch die Ferien …", &earlier, true),
            Some(Reason::Repeated)
        );
        // New facts, a count or a failure are not repeats.
        assert_eq!(
            hold_reason(
                "Research hat die Ferien für Bayern gefunden",
                &earlier,
                true
            ),
            None
        );
        assert_eq!(
            hold_reason(
                "Seite 4 von 10 gelesen und geprüft",
                &["Seite 3 von 10 gelesen und geprüft"],
                true
            ),
            None
        );
        assert_eq!(
            hold_reason("Research kann die Ferien nicht finden", &earlier, true),
            None
        );
    }

    #[test]
    fn a_different_text_is_not_a_repeat() {
        let earlier = ["Die Datei liegt auf dem Desktop."];
        assert_eq!(
            hold_reason("Die Datei liegt im Ordner Dokumente.", &earlier, true),
            None
        );
    }

    #[test]
    fn german_announcements_are_held_after_the_first_sentence() {
        for text in [
            "Ich schaue kurz nach.",
            "Moment, ich prüfe das.",
            "Ich mache jetzt den Screenshot.",
            "Einen Moment bitte.",
            "Ich sehe nach",
        ] {
            assert_eq!(
                hold_reason(text, &[], true),
                Some(Reason::Announcement),
                "{text}"
            );
        }
    }

    #[test]
    fn english_announcements_are_held_after_the_first_sentence() {
        for text in [
            "Let me check that.",
            "I'll take a look.",
            "One moment please.",
            "I\u{2019}ll check the logs.",
            "Checking now.",
        ] {
            assert_eq!(
                hold_reason(text, &[], true),
                Some(Reason::Announcement),
                "{text}"
            );
        }
    }

    #[test]
    fn an_announcement_is_fine_as_the_first_sentence() {
        assert_eq!(hold_reason("Ich schaue kurz nach.", &[], false), None);
        assert_eq!(hold_reason("Let me check that.", &[], false), None);
    }

    #[test]
    fn an_announcement_with_content_is_not_held() {
        assert_eq!(
            hold_reason("Ich prüfe das: 3 Dateien fehlen noch.", &[], true),
            None
        );
        assert_eq!(
            hold_reason("Ich schaue nach. Die Datei hat 12 Zeilen.", &[], true),
            None
        );
        assert_eq!(
            hold_reason(
                "Ich schaue mir jetzt zuerst die komplette Konfiguration des Servers genau an",
                &[],
                true
            ),
            None
        );
        assert_eq!(hold_reason("Soll ich nachsehen?", &[], true), None);
    }

    #[test]
    fn an_opener_must_match_whole_words() {
        assert_eq!(hold_reason("Gleichung gelöst", &[], true), None);
        assert_eq!(hold_reason("Lookup table updated", &[], true), None);
    }

    #[test]
    fn failure_words_are_never_held() {
        for text in [
            "Fehler",
            "Das geht nicht.",
            "Der Upload ist fehlgeschlagen",
            "Ich konnte nicht speichern.",
            "failed",
            "Build failed, one moment.",
            "Moment, das geht nicht.",
        ] {
            assert_eq!(hold_reason(text, &[], true), None, "{text}");
        }
    }

    #[test]
    fn a_repeated_failure_is_still_posted() {
        let earlier = ["Das geht nicht."];
        assert_eq!(hold_reason("Das geht nicht.", &earlier, true), None);
    }

    #[test]
    fn normalise_collapses_noise() {
        assert_eq!(normalise("  Ja,   KLAR!! "), "ja klar");
    }

    #[test]
    fn a_text_saying_there_are_no_errors_is_no_failure() {
        for text in [
            "Der Test lief ohne Fehler durch.",
            "Es gibt keine Fehler mehr.",
            "Kein Fehler gefunden.",
            "Der Build ist fehlerfrei.",
            "Build finished with no errors.",
            "0 errors, 2 warnings.",
            "Ran without errors.",
            "The output is error-free.",
            "test result: ok. 12 passed; 0 failed",
            "Alles lief fehlerlos, null Fehler.",
            "Keine fehlgeschlagenen Tests, 0 Fehlern.",
            "Version 2.0 is out, no errors.",
        ] {
            assert!(!super::has_failure_words(text), "{text}");
        }
        for text in [
            "Ein Fehler ist aufgetreten.",
            "Keine Fehler im Test, aber der Upload ist fehlgeschlagen.",
            "Ohne Fehler ging es nicht: 3 errors.",
            "The build failed.",
            "Error: no such file",
            "1 failed",
            "Fehler beim Speichern.",
            "Der Server meldet einen Verbindungsfehler.",
            "No. Error while saving.",
            "Der Build ist nicht fehlerfrei.",
        ] {
            assert!(super::has_failure_words(text), "{text}");
        }
    }

    /// A "0", "ohne" or "null" in front only counts the bare problem word away: a number like
    /// "2.0" is no "0", a "Fehlermeldung" is no "Fehler", and "NULL" in capitals is a value.
    #[test]
    fn a_number_a_compound_or_a_code_null_is_no_all_clear() {
        for text in [
            "Version 2.0 failed to build.",
            "Version 1,0 failed.",
            "Absturz ohne Fehlermeldung.",
            "Die App stürzt ab, keine Fehlermeldung.",
            "NULL error in Spalte name",
            "Import: NULL Fehler in Zeile 3",
        ] {
            assert!(super::has_failure_words(text), "{text}");
        }
    }

    #[test]
    fn a_repeated_success_text_is_held() {
        assert_eq!(
            hold_reason("Läuft ohne Fehler.", &["Läuft ohne Fehler."], true),
            Some(Reason::Repeated)
        );
    }
}
