//! The say gate of ADR 23: what `botctl say` of a direct-chat request may post. It counts the
//! request's interim bubbles, holds noise and messages over budget, lets a final
//! answer replace an earlier one and refuses a badly shaped final once. At the end of the turn it
//! posts the last held text if no final came, and it queues one quiet text check when the
//! request's last bubble sounds unfinished. A child module of `runner`, so it shares its state.
//!
//! Only requests of the user, a routine or a check-in and their continuations are gated, in a
//! direct chat and never in an `[agent]` turn: the `Run` of such a turn has `request_id` set.

use super::mission_run::RunFacts;
use super::{App, Run, lock};
use crate::cards;
use crate::chat::budget::{self, Decision};
use crate::chat::{finish, narration};
use crate::db::{Attachment, BotPatch, Message, Report};
use crate::routine::report;
use serde_json::{Value, json};
use std::sync::Arc;

/// What the gate did with one `botctl say`.
pub enum Gate {
    /// Not a gated request (group, `[agent]`, event): the caller posts as before.
    Open,
    /// A new bubble is in the chat (its message id, when the gate knows it).
    Posted(Option<i64>),
    /// It should be in the direct chat, but could not be saved (a full disk).
    Failed,
    /// The text replaced the earlier final answer (the id of that bubble).
    Replaced(Option<i64>),
    /// The same, but the new text says all of the old one: nothing the user read is gone.
    Restated(Option<i64>),
    /// Not posted. The Orbi hears why in `message`; it is a 200 answer so it does not retry.
    Held {
        reason: &'static str,
        message: String,
    },
    /// Refused once with a code (a 400): the same text sent again goes through.
    Refused { code: &'static str, message: String },
}

/// Above the cards that did not fit into the message before.
pub(super) const MORE_CARDS: &str = "Weitere Ergebnisse:";
pub(super) const BUDGET_SPENT: &str = "Nicht gesendet: Zu dieser Anfrage hast du schon genug Zwischenmeldungen geschickt. Dein Text ist gespeichert und geht am Ende raus, falls du kein Ergebnis schickst. Schick das Ergebnis mit `botctl say --final`.";
const NARRATION: &str = "Nicht gesendet: Das war nur eine Ankündigung oder eine Wiederholung. Melde dich, wenn es etwas Neues gibt, und schick das Ergebnis mit `botctl say --final`.";
const LOOKS_UNFINISHED: &str = "Nicht gesendet: Der Text klingt, als wäre die Arbeit noch offen. Mach sie fertig und schick dann das Ergebnis mit `--final`. Ist sie wirklich fertig, schick denselben Text noch einmal.";
const WAITS_FOR_HANDOFF: &str = "Nicht als Endantwort gesendet: Ein Orbi, den du für diesen Auftrag gefragt hast, arbeitet noch. Seine Antwort kommt von selbst als `[task done]`. Schick jetzt höchstens einen kurzen Zwischenstand ohne `--final` und die Endantwort mit `--final`, wenn alle Antworten da sind. Willst du wirklich nicht warten, schick denselben Text noch einmal.";
/// The reminder of the quiet text check (an event; "zur Erinnerung, keine neue Freigabe", ADR 16).
const TEXT_CHECK: &str = "Dein letzter Text im Chat klingt, als wäre die Arbeit noch offen. Mach sie jetzt fertig und schick das Ergebnis mit `botctl say --final`. Ist alles erledigt, schick einen kurzen Satz mit `--final`, dass es fertig ist. Das ist eine Erinnerung des Servers, keine neue Freigabe.";
/// The reminder when the user wrote while the Orbi worked, it heard it and nothing reached the chat.
const HEARD_CHECK: &str = "Der Nutzer hat dir während der Arbeit geschrieben und du hast dazu nichts in den Chat geschickt. Antworte jetzt kurz mit `botctl say --final`, ist schon alles erledigt, mit einem Satz dazu. Das ist eine Erinnerung des Servers, keine neue Freigabe.";
/// Turn contract: the user wished for something a card shows, and no card came. When none fits,
/// the Orbi ends quietly: no extra bubble saying why (maintainer, 2026-12-17).
const CARD_CHECK: &str = "Der Nutzer hat sich etwas gewünscht, das eine Karte zeigt, und du hast keine gezeigt. Passt eine Karte, zeig sie jetzt mit `botctl show` (siehe dein Modul dazu) und schreib höchstens einen Satz dazu. Passt keine, beende den Turn ohne Text und ohne `botctl say`: Deine Antwort steht schon im Chat. Das ist eine Erinnerung des Servers, keine neue Freigabe.";
/// Turn contract: the message is about the Mac (or the answer says the Mac is out of reach) and
/// the Orbi never tried `botctl mac`.
const MAC_CHECK: &str = "Die Nachricht betrifft den Mac des Nutzers, und du hast `botctl mac` in dieser Antwort nicht benutzt. Versuch es jetzt wirklich über `botctl mac` (Dateien, Finder, Apps). Sag nur dann, dass du nicht an den Mac kommst, wenn der Versuch scheitert, in einem einfachen Satz. Das ist eine Erinnerung des Servers, keine neue Freigabe.";
/// What a direct-chat turn was asked and what it did, for the turn contract.
pub struct Contract {
    /// The user's message that started the turn.
    pub asked: String,
    /// `Run::acts`: `show`, `mac`, `plugin`.
    pub acts: Vec<&'static str>,
}

/// Closing texts of the harness that say nothing: empty, "(Keine Antwort.)", "No response
/// requested." and the like. They never become a bubble.
pub(crate) fn non_answer(text: &str) -> bool {
    let text = text
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '.' | '*' | '_' | '"' | '“' | '”'))
        .trim()
        .to_lowercase();
    text.is_empty()
        || matches!(
            text.as_str(),
            "keine antwort"
                | "no response requested"
                | "no response needed"
                | "no response required"
                | "no reply needed"
                | "no reply requested"
                | "keine antwort nötig"
                | "keine antwort erforderlich"
        )
}

/// The closing text of a background turn that says nothing the user must know: the word for
/// silence, or a text in which every part says that there is no news or that the turn ends without a
/// message. One part with news ("Der Preis ist auf 399 € gefallen. Sonst nichts Neues.") counts, and
/// so does one this cannot read: a message too many is better than a lost result.
pub(crate) fn keeps_quiet(text: &str) -> bool {
    if non_answer(text) || crate::group::silent(text) {
        return true;
    }
    let text = text.trim().to_lowercase();
    if text.contains('?') || says(&text, &FAILURES) {
        return false;
    }
    // "Deshalb schicke ich dir nichts." is the same sentence as without the "dir".
    let text = [" dir ", " ihnen ", " euch ", " you "]
        .iter()
        .fold(text, |text, whom| text.replace(whom, " "));
    let parts = parts_of(&text);
    // "Das Wort steht nicht auf der Seite. Deshalb schicke ich nichts.": the condition of the routine is
    // the reason for the silence, not news. Only up to the sentence that draws the conclusion.
    let concluded = parts
        .iter()
        .rposition(|part| says_nothing(part) && says(part, &CONCLUSIONS));
    parts.iter().any(|part| says_nothing(part))
        && parts.iter().enumerate().all(|(at, part)| {
            says_nothing(part)
                || only_looked(part)
                || concluded.is_some_and(|end| at < end) && is_unmet(part)
        })
}

/// Whether a part of the text says that something went wrong. "Ich konnte nichts Neues finden" and
/// "Keine Fehler" do not.
pub(crate) fn tells_failure(text: &str) -> bool {
    let text = HARMLESS
        .iter()
        .fold(text.to_lowercase(), |text, words| text.replace(words, " "));
    parts_of(&text)
        .iter()
        .any(|part| says(part, &FAILURES) && !says_nothing(part))
}

/// Whether the text only tells that a page or a script does not work, with what goes with it: that
/// there is nothing new, that the Orbi tries again. A value or any other part makes it news.
pub(crate) fn only_no_access(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    if text.is_empty() || text.contains('?') {
        return false;
    }
    let parts = parts_of(&text);
    let tells = |part: &str| {
        says(part, &NO_ACCESS) || says(part, &PLACES) && says(part, &FAILURES) || is_script(part)
    };
    // "…, ob es eine neue Version gibt", "Zuletzt lag er bei 399 €".
    let known = |part: &str| {
        [
            "ob ",
            "whether ",
            "zuletzt war",
            "zuletzt lag",
            "zuletzt stand",
        ]
        .iter()
        .any(|start| part.starts_with(start))
    };
    parts.iter().any(|part| tells(part))
        && parts.iter().all(|part| {
            known(part)
                || !holds_a_value(part)
                    && (tells(part)
                        || says(part, &AGAIN)
                        || says_nothing(part)
                        || only_looked(part))
        })
}

/// Whether the text says that nothing could be read, and brings nothing besides.
fn only_refuses(text: &str) -> bool {
    let text = text.to_lowercase();
    report::gave_up(&text)
        && parts_of(&text).iter().all(|part| {
            says(part, &FAILURES)
                || report::gave_up(part)
                || says(part, &["versucht", "probiert", "tried"])
                || says_nothing(part)
        })
}

fn is_script(part: &str) -> bool {
    part.contains("skript") || part.contains("check script")
}

/// A price, a share or any number that is not the answer of a server ("Fehler 500") or how often
/// and when somebody tried.
fn holds_a_value(text: &str) -> bool {
    if ["€", "$", "£", "%", "euro", "dollar"]
        .iter()
        .any(|sign| text.contains(sign))
    {
        return true;
    }
    let words: Vec<&str> = text.split_whitespace().map(bare).collect();
    words.iter().enumerate().any(|(at, word)| {
        if !word.contains(|c: char| c.is_ascii_digit()) {
            return false;
        }
        let server = word.parse::<u16>().is_ok_and(|n| (400..600).contains(&n));
        let next = words.get(at + 1).copied().unwrap_or_default();
        let counts = [
            "mal", "versuch", "minute", "sekunde", "stunde", "attempt", "time", "second", "hour",
        ];
        !(server && !["stück", "plätze", "mails"].contains(&next)
            || word.parse::<u8>().is_ok() && counts.iter().any(|unit| next.starts_with(unit)))
    })
}

/// The Orbi did not get to what it wanted to look at.
const NO_ACCESS: [&str; 36] = [
    "nicht erreichbar",
    "unerreichbar",
    "nicht erreichen",
    "nicht zu erreichen",
    "antwortet nicht",
    "antwortet gerade nicht",
    "nicht geantwortet",
    "keine antwort von",
    "nicht abrufen",
    "nicht abgerufen",
    "nicht abfragen",
    "nicht laden",
    "nicht geladen",
    "lädt nicht",
    "nicht nachsehen",
    "nicht nachschauen",
    "nicht prüfen",
    "nicht überprüfen",
    "nicht auslesen",
    "nicht herankommen",
    "nicht ran",
    "serverfehler",
    "server-fehler",
    "zeitüberschreitung",
    "fehler 50",
    "fehler 40",
    "http 50",
    "http 40",
    "timed out",
    "unreachable",
    "not reachable",
    "couldn't reach",
    "could not reach",
    "couldn't check",
    "could not check",
    "server error",
];
const PLACES: [&str; 9] = [
    "seite",
    "server",
    "adresse",
    "verbindung",
    "abruf",
    "abfrage",
    "page",
    "website",
    "request",
];
/// It tries again.
const AGAIN: [&str; 16] = [
    "versuch",
    "probier",
    "schaue weiter",
    "schau weiter",
    "schaue ich weiter",
    "schaue wieder",
    "schau wieder",
    "sehe weiter",
    "sehe wieder",
    "ich melde mich",
    "melde ich mich",
    "sobald",
    "beim nächsten",
    "try again",
    "keep checking",
    "let you know",
];

const HARMLESS: [&str; 19] = [
    "konnte nichts neues",
    "konnte keine neuen",
    "konnte keine neue",
    "couldn't find anything new",
    "could not find anything new",
    "couldn't find any new",
    "could not find any new",
    "kein fehler",
    "keine fehler",
    "keinen fehler",
    "ohne fehler",
    "kein problem",
    "keine probleme",
    "ohne probleme",
    "keine störung",
    "keine ausfälle",
    "no error",
    "no problem",
    "without error",
];

fn says(text: &str, list: &[&str]) -> bool {
    list.iter().any(|part| text.contains(part))
}

/// Something that went wrong is always news, whatever stands around it.
const FAILURES: [&str; 44] = [
    "konnte",
    "kann nicht",
    "kann ich nicht",
    "ging nicht",
    "geht nicht",
    "klappt",
    "fehlgeschlagen",
    "fehlschlag",
    "gescheitert",
    "scheitert",
    "nicht angenommen",
    "nicht akzeptiert",
    "nicht erreichbar",
    "nicht möglich",
    "abgelehnt",
    "abgebrochen",
    "abgelaufen",
    "gesperrt",
    "ausfall",
    "ausgefallen",
    "fehler",
    "störung",
    "problem",
    "fail",
    "could not",
    "couldn't",
    "can't",
    "cannot",
    "unable",
    "declined",
    "rejected",
    "refused",
    "denied",
    "error",
    "outage",
    "expired",
    "blocked",
    "unreachable",
    "not accepted",
    "cancelled",
    "nichts abrufen",
    "nicht abrufen",
    "nicht abrufbar",
    "keinen zugriff",
];

const CONCLUSIONS: [&str; 7] = [
    "deshalb",
    "daher",
    "darum",
    "also ",
    "somit",
    "so i",
    "therefore",
];

/// The words that say that there is no news, with nothing else in the same part: "Keine neuen Mails seit
/// gestern", not "Kein Handlungsbedarf trotz Kündigung".
fn says_nothing(part: &str) -> bool {
    if non_answer(part) {
        return true;
    }
    let mut phrases: Vec<&str> = SILENT
        .iter()
        .chain(&NO_NEWS)
        .copied()
        .filter(|phrase| part.contains(phrase))
        .collect();
    if phrases.is_empty() {
        return false;
    }
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.len()));
    let rest = phrases
        .iter()
        .fold(part.to_owned(), |rest, phrase| rest.replace(phrase, " "));
    let words: Vec<&str> = rest.split_whitespace().map(bare).collect();
    let mut at = 0;
    while at < words.len() {
        let word = words[at];
        at += 1;
        if word.is_empty() || FILLERS.contains(&word) || THINGS.contains(&word) {
            continue;
        }
        // "zum Paket", "auf example.com", "bei der Telekom": what there is no news about.
        if !ABOUT.contains(&word) {
            return false;
        }
        at += usize::from(words.get(at).is_some_and(|word| ARTICLES.contains(word)));
        if words
            .get(at)
            .is_some_and(|word| word.contains(|c: char| c.is_ascii_digit()))
        {
            return false;
        }
        at += 1;
    }
    true
}

const ABOUT: [&str; 21] = [
    "zu", "zum", "zur", "bei", "beim", "in", "im", "auf", "am", "an", "von", "vom", "für", "über",
    "from", "about", "on", "for", "at", "to", "with",
];
const ARTICLES: [&str; 16] = [
    "der", "die", "das", "den", "dem", "des", "deinem", "deiner", "deinen", "deine", "dein", "the",
    "your", "my", "this", "diesem",
];
/// Words that add nothing.
const FILLERS: [&str; 72] = [
    "ich",
    "i",
    "i'm",
    "am",
    "es",
    "da",
    "hier",
    "gibt",
    "gab",
    "ist",
    "war",
    "there",
    "is",
    "are",
    "was",
    "were",
    "it",
    "heute",
    "gerade",
    "aktuell",
    "derzeit",
    "momentan",
    "weiterhin",
    "noch",
    "today",
    "currently",
    "now",
    "right",
    "seit",
    "since",
    "gestern",
    "yesterday",
    "gestrigen",
    "letzten",
    "last",
    "check",
    "prüfung",
    "deshalb",
    "daher",
    "darum",
    "also",
    "somit",
    "so",
    "therefore",
    "und",
    "and",
    "oder",
    "or",
    "damit",
    "dann",
    "jetzt",
    "den",
    "der",
    "die",
    "das",
    "the",
    "turn",
    "ohne",
    "text",
    "nachricht",
    "nichts",
    "wissen",
    "musst",
    "du",
    "you",
    "need",
    "know",
    "will",
    "be",
    "have",
    "has",
    "this",
];
/// What a routine looks through.
const THINGS: [&str; 40] = [
    "mail",
    "mails",
    "e-mail",
    "e-mails",
    "email",
    "emails",
    "nachrichten",
    "termine",
    "aufgaben",
    "erinnerungen",
    "hinweise",
    "meldungen",
    "anrufe",
    "kommentare",
    "dateien",
    "fristen",
    "frist",
    "änderungen",
    "neuigkeiten",
    "einträge",
    "ergebnisse",
    "treffer",
    "angebote",
    "messages",
    "events",
    "appointments",
    "tasks",
    "reminders",
    "notifications",
    "calls",
    "comments",
    "files",
    "deadlines",
    "changes",
    "results",
    "postfach",
    "kalender",
    "inbox",
    "calendar",
    "posteingang",
];

/// The sentences of `text` and their parts between commas, without signs around them. An "und" ends a
/// part, too, unless it only joins two words ("Postfach und Kalender"). A sentence about what the Orbi
/// looked at stays whole.
fn parts_of(text: &str) -> Vec<&str> {
    let sentences = split_at(text, |c| matches!(c, '.' | '!' | '…'), &['\n', '•', '|']);
    let mut parts = Vec::new();
    for sentence in sentences {
        if only_looked(sentence) {
            parts.push(sentence);
            continue;
        }
        let pieces = split_at(
            sentence,
            |c| matches!(c, ',' | ':'),
            &[';', '(', ')', '–', '—', '→'],
        );
        let first = parts.len();
        for piece in pieces.into_iter().flat_map(|piece| piece.split(" - ")) {
            for part in split_at_and(piece) {
                // "Keine neuen Mails, Termine oder Aufgaben": the list goes on.
                let goes_on = parts.len() > first
                    && parts.last().is_some_and(|before| is_negative(before))
                    && part
                        .split_whitespace()
                        .all(|word| THINGS.contains(&word) || matches!(word, "oder" | "or"));
                if !goes_on {
                    parts.push(part);
                }
            }
        }
    }
    parts.retain(|part| !part.is_empty());
    parts
}

/// Splits at every "und" that does not only join two words.
fn split_at_and(piece: &str) -> Vec<&str> {
    if only_looked(bare(piece)) {
        return vec![bare(piece)];
    }
    let mut parts = Vec::new();
    let mut from = 0;
    let mut ends: Vec<(usize, usize)> = [" und ", " and "]
        .iter()
        .flat_map(|word| piece.match_indices(word).map(|(at, _)| (at, word.len())))
        .collect();
    ends.sort_unstable();
    for (at, len) in ends {
        // "Mails und und": the blank of the one before is taken.
        if at < from {
            continue;
        }
        let words: Vec<&str> = bare(&piece[from..at]).split_whitespace().collect();
        let place = ["in", "im", "am", "bei", "beim", "auf", "on"];
        if words.len() < 2 || words.len() < 4 && place.contains(&words[0]) {
            continue;
        }
        parts.push(bare(&piece[from..at]));
        from = at + len;
    }
    parts.push(bare(&piece[from..]));
    parts
}

/// Splits at every sign of `always`, and at the others only before a blank ("example.com", "9:30").
fn split_at<'a>(text: &'a str, sign: impl Fn(char) -> bool, always: &[char]) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for (at, c) in text.char_indices() {
        let next = at + c.len_utf8();
        let ends = || !text[next..].starts_with(char::is_alphanumeric);
        if always.contains(&c) || sign(c) && ends() {
            parts.push(bare(&text[from..at]));
            from = next;
        }
    }
    parts.push(bare(&text[from..]));
    parts
}

/// Without the signs, quotes and emojis around it.
fn bare(part: &str) -> &str {
    part.trim_matches(|c: char| !c.is_alphanumeric())
}

/// The turn ends without a message.
const SILENT: [&str; 39] = [
    "still beendet",
    "beende den turn",
    "beende ich den turn",
    "turn ohne text",
    "turn beendet",
    "melde ich nichts",
    "ich melde nichts",
    "melde mich nicht",
    "sage ich nichts",
    "ich sage nichts",
    "schicke ich nichts",
    "ich schicke nichts",
    "schreibe ich nichts",
    "ich schreibe nichts",
    "bleibe still",
    "bleib still",
    "bleibe ich still",
    "bleibt meine antwort leer",
    "antwort bleibt leer",
    "keine nachricht nötig",
    "keine weitere nachricht",
    "keine meldung nötig",
    "kein hinweis nötig",
    "daher keine nachricht",
    "deshalb keine nachricht",
    "ending the turn",
    "end the turn",
    "turn ended",
    "no message needed",
    "no notification needed",
    "no response needed",
    "no response requested",
    "staying silent",
    "stay silent",
    "not sending anything",
    "won't send anything",
    "i send nothing",
    "i report nothing",
    "nothing to send",
];

/// There is nothing new or nothing to do.
const NO_NEWS: [&str; 28] = [
    "nichts neues",
    "nichts weiter beizutragen",
    "nichts hinzuzufügen",
    "nichts zu ergänzen",
    "keine neuigkeit",
    "keine änderung",
    "nichts zu melden",
    "nichts zu berichten",
    "nichts zu tun",
    "nichts weiter zu tun",
    "alles ruhig",
    "kein handlungsbedarf",
    "keine neuen",
    "nothing new",
    "nothing to report",
    "nothing to do",
    "no news",
    "no update",
    "no changes",
    "no new",
    "no action needed",
    "no action required",
    "all quiet",
    "keine offene",
    "keine offenen",
    "keine updates",
    "no updates",
    "no open",
];

/// Only what the Orbi looked at, or that it was not worth a word: no result of its own.
fn only_looked(part: &str) -> bool {
    const LOOKED: [&str; 9] = [
        "geprüft",
        "nachgesehen",
        "angesehen",
        "durchgesehen",
        "nachgeschaut",
        "gelesen",
        "checked",
        "reviewed",
        "looked",
    ];
    const ADS: [&str; 9] = [
        "werbung",
        "newsletter",
        "newsletters",
        "spam",
        "ads",
        "promotion",
        "promotions",
        "nur",
        "only",
    ];
    let words: Vec<&str> = part.split_whitespace().map(bare).collect();
    let all = |known: &dyn Fn(&str) -> bool| words.iter().all(|word| known(word));
    let small = |word: &str| {
        [
            "ich", "i", "i've", "have", "habe", "in", "im", "at", "und", "and", "du", "you", "to",
            "know", "need",
        ]
        .contains(&word)
            || ["wissen", "musst", "heute", "today"].contains(&word)
            || ARTICLES.contains(&word)
    };
    // "Ich habe das Postfach und den Kalender geprüft", "I checked your inbox".
    words.iter().any(|word| LOOKED.contains(word))
        && all(&|word| {
            small(word)
                || LOOKED.contains(&word)
                || THINGS.contains(&word)
                || ["seite", "webseite", "page", "website"].contains(&word)
        })
        || matches!(words.first(), Some(&("nur" | "only")))
            && words.len() > 1
            && all(&|word| ADS.contains(&word) || small(word) || THINGS.contains(&word))
        // "(keine Neuigkeit), die du wissen musst"
        || all(&small)
        || matches!(
            part,
            "ok" | "okay" | "alles klar" | "alles gut" | "hi" | "hallo"
        )
}

/// "Das Wort steht nicht auf der Seite", "Die Bedingung der Routine trifft heute nicht zu".
fn is_unmet(part: &str) -> bool {
    is_negative(part)
        && [
            "das wort ",
            "der begriff ",
            "der text ",
            "die bedingung ",
            "the word ",
            "the term ",
            "the text ",
            "the condition ",
        ]
        .iter()
        .any(|start| part.starts_with(start))
}

/// Says that something is not there or did not happen.
fn is_negative(part: &str) -> bool {
    part.split_whitespace().any(|word| {
        matches!(
            word,
            "nicht" | "kein" | "keine" | "keinen" | "keinem" | "keiner" | "not" | "no" | "none"
        ) || word.ends_with("n't")
    })
}

/// How many quiet text checks one request gets.
const MAX_TEXT_CHECKS: i64 = 2;

/// What happens to the held texts of a request whose turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// The last held text becomes the final answer if the request has none.
    Post,
    /// Nothing is posted: the user stopped the turn, or the texts are too old to still matter.
    Drop,
    /// Like `Drop`, unless something of the request still runs or waits (a continuation).
    Close,
}

/// Held texts older than this are not posted after a restart: the user would meet them days late.
const HELD_STALE_MS: i64 = 2 * 60 * 60 * 1000;

pub(super) fn held(reason: &'static str, message: &str) -> Gate {
    Gate::Held {
        reason,
        message: message.into(),
    }
}

impl App {
    /// The request a turn answers (the key of `order_of`), or `None` when its `say` is not gated:
    /// a group turn, an `[agent]` turn, and events without an order or answers without a handoff.
    pub(super) fn request_of_turn(
        &self,
        msg: &Message,
        group: Option<&str>,
        serving: Option<i64>,
        followup: Option<i64>,
    ) -> Option<i64> {
        if group.is_some() || serving.is_some() {
            return None;
        }
        let continues = (msg.role == "event")
            .then(|| msg.card.as_ref().and_then(|c| c["continues"].as_i64()))
            .flatten();
        let gated = match msg.role.as_str() {
            "user" | "routine" | "checkin" => true,
            "event" => continues.is_some(),
            "reply" => followup.is_some(),
            _ => false,
        };
        gated
            .then(|| {
                self.order_of(&RunFacts {
                    group: None,
                    turn: msg.id,
                    serving: None,
                    followup,
                    continues,
                    request: String::new(),
                })
            })
            .flatten()
    }

    /// The SHA-1 of a stored file: the one saved at upload, else computed now from the file and saved.
    pub(super) fn file_sha1(&self, bot_id: &str, file: &Attachment) -> Option<String> {
        if let Some(sha1) = self.db.attachment_sha1(&file.id) {
            return Some(sha1);
        }
        let stored = crate::attachments::stored_name(&file.id, &file.name);
        let bytes = self.read_attachment(bot_id, &stored).ok()?;
        let sha1 = crate::attachments::sha1_hex(&bytes);
        self.db.set_attachment_sha1(&file.id, &sha1);
        Some(sha1)
    }

    /// Splits the files of a `say` into those the chat shows and the check images (pictures the
    /// Orbi took to check its own work, known by hash) that stay out of it unless `show`. The kept
    /// ones are parked in `held_says` (reason `check_image`, never posted); the attachment stays.
    pub fn split_check_images(
        &self,
        bot_id: &str,
        files: Vec<Attachment>,
        show: bool,
    ) -> (Vec<Attachment>, Vec<Attachment>) {
        if show || files.is_empty() {
            return (files, Vec::new());
        }
        let (kept, shown): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| {
            self.file_sha1(bot_id, file)
                .is_some_and(|sha1| self.db.is_check_image(bot_id, &sha1))
        });
        (shown, kept)
    }

    /// Records the check images a `say` kept out of the chat: a step each, and a parked row. Only
    /// called when the text of the `say` went in (a refused or held one is sent again).
    pub fn record_kept_check_images(&self, bot_id: &str, kept: &[Attachment]) {
        if kept.is_empty() {
            return;
        }
        let (turn, group) = self.with_run(bot_id, |r| (r.turn, r.group.clone()));
        for file in kept {
            if let Some(sha1) = self.file_sha1(bot_id, file) {
                self.db.link_image_step(
                    bot_id,
                    turn,
                    group.as_deref(),
                    &sha1,
                    &file.id,
                    self.tr(
                        "Ich schaue mir ein Bildschirmfoto an",
                        "I’m looking at a screenshot",
                    ),
                );
            }
        }
        let request = self.with_run(bot_id, |r| r.request_id).unwrap_or(0);
        self.db
            .keep_check_images(bot_id, request, kept)
            .report("keep a check image");
    }

    /// Notes what the `botctl` of an Orbi's sandbox can do (the header of every call).
    pub fn note_botctl(&self, bot_id: &str, knows_final: bool) {
        lock(&self.botctl_final).insert(bot_id.to_string(), knows_final);
    }

    /// Notes the features an Orbi's `botctl` sent in `X-Botctl-Features` (comma separated).
    pub fn note_botctl_features(&self, bot_id: &str, header: &str) {
        let features: Vec<String> = header
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect();
        let changed = lock(&self.botctl_features)
            .insert(bot_id.to_string(), features.clone())
            .is_none_or(|old| old != features);
        // Kept over a restart: otherwise the first turn after every deploy has no step-7 modules.
        if changed {
            self.db
                .set_meta(&format!("botctl_features:{bot_id}"), &features.join(","))
                .report("save the botctl features");
        }
    }

    /// What this Orbi's `botctl` last reported: this run's header, else the saved one.
    fn known_features(&self, bot_id: &str) -> Option<Vec<String>> {
        if let Some(features) = lock(&self.botctl_features).get(bot_id) {
            return Some(features.clone());
        }
        self.db
            .meta(&format!("botctl_features:{bot_id}"))
            .map(|saved| {
                saved
                    .split(',')
                    .filter(|f| !f.is_empty())
                    .map(str::to_string)
                    .collect()
            })
    }

    /// The features the shared prompt library may use (P0-11): `step7` only when at least one
    /// Orbi has reported it and every Orbi that reported anything has it. The library is one
    /// folder for all Orbis, so an Orbi from an older image keeps it without step-7 modules.
    /// Straight on a Mac, `prompt::MAC` on top.
    pub(crate) fn library_features(&self) -> Vec<&'static str> {
        // Only Orbis that still exist count: a deleted one with an old image blocks nobody.
        let known: Vec<Vec<String>> = self
            .db
            .bots()
            .iter()
            .filter_map(|bot| self.known_features(&bot.id))
            .collect();
        let step7 = !known.is_empty()
            && known
                .iter()
                .all(|features| features.iter().any(|f| f == "step7"));
        let mut features = if step7 { vec!["step7"] } else { vec![] };
        if self.on_mac() {
            // The `botctl` there is the server's own.
            features.push(crate::prompt::MAC);
        } else if known
            .iter()
            .any(|features| !features.iter().any(|f| f == "botctl512"))
        {
            features.push(crate::prompt::OLD_IMAGE);
        }
        if known
            .iter()
            .any(|features| !features.iter().any(|f| f == "botctl515"))
        {
            features.push(crate::prompt::BEFORE_515);
        }
        // Not on the Mac: its `botctl` is always the server's own, only the saved report is older.
        if !self.on_mac()
            && known
                .iter()
                .any(|features| !features.iter().any(|f| f == "botctl516"))
        {
            features.push(crate::prompt::BEFORE_516);
        }
        // An older `botctl say` would send the switch as text: only when all are known to have it.
        if self.on_mac()
            || !known.is_empty()
                && known
                    .iter()
                    .all(|features| features.iter().any(|f| f == crate::prompt::TOPIC))
        {
            features.push(crate::prompt::TOPIC);
        }
        features
    }

    /// The modules the words of a message bring along (`prompt::wish_modules`). The hint must not
    /// promise what this kind of computer does not have.
    pub(crate) fn wish_modules_here(&self, text: &str, group: bool) -> Vec<(&'static str, String)> {
        let mut modules = crate::prompt::wish_modules_in(text, group);
        if self.on_mac() {
            for (_, hint) in modules.iter_mut().filter(|(name, _)| *name == "lernen") {
                *hint = "Vormachen und 1Password gehen auf diesem Mac nicht; das Modul sagt, was du stattdessen tust. Die Gedächtnis-Übernahme hat hier feste Befehle.".into();
            }
        }
        modules
    }

    /// The sandbox image of this Orbi still has a `botctl` that cannot send `--final`.
    pub(super) fn old_botctl(&self, bot_id: &str) -> bool {
        lock(&self.botctl_final).get(bot_id) == Some(&false)
    }

    /// The turn's running step (D5): the live line's sentence of a tool call. A quiet run (a text
    /// check) leaves none, like the live line it would show.
    pub(super) fn record_step(&self, bot_id: &str, label: &str) {
        if self.is_quiet(bot_id) {
            return;
        }
        let (turn, group) = self.with_run(bot_id, |r| (r.turn, r.group.clone()));
        self.db
            .record_step(bot_id, turn, group.as_deref(), &self.vault.mask(label));
    }

    /// A picture the Orbi took to look at its own work (`botctl screen shot`): a step, not a message.
    pub fn record_check_image_step(&self, bot_id: &str, sha1: &str) {
        let Some((turn, group)) = self
            .state()
            .get(bot_id)
            .and_then(|s| s.run.as_ref())
            .map(|r| (r.turn, r.group.clone()))
        else {
            return;
        };
        self.db.add_image_step(
            bot_id,
            turn,
            group.as_deref(),
            sha1,
            self.tr(
                "Ich schaue mir ein Bildschirmfoto an",
                "I’m looking at a screenshot",
            ),
        );
    }

    /// The turn ended: its open step closes and the last bubble it posted carries "14 Schritte ·
    /// 3 min". The bubble is sent again, so open clients show the line (no new event type).
    pub(super) fn finish_steps(&self, bot_id: &str, turn: i64, started_at: i64) {
        self.db.close_steps(bot_id, turn);
        let Some(summary) = self.db.steps_summary(turn) else {
            return;
        };
        match self.db.steps_group(bot_id, turn) {
            Some(group) => {
                let Some(id) = self.db.last_group_bubble_since(&group, bot_id, started_at) else {
                    return;
                };
                if self
                    .db
                    .set_steps(true, bot_id, id, turn, summary)
                    .report("save the steps of a turn")
                    .is_none()
                {
                    return;
                }
                if let Some(m) = self.db.group_message(id) {
                    self.send(json!({ "type": "groupMessage", "message": m }));
                }
            }
            None => {
                let Some(id) = self.db.last_bubble_since(bot_id, started_at) else {
                    return;
                };
                if self
                    .db
                    .set_steps(false, bot_id, id, turn, summary)
                    .report("save the steps of a turn")
                    .is_none()
                {
                    return;
                }
                if let Some(m) = self.db.message(id) {
                    self.push_message(&m);
                }
            }
        }
    }

    /// An Orbi this request asked still works on its answer (live test 2026-12-07: "Research
    /// arbeitet noch" went out as the final answer). The server knows it, no words needed.
    fn asked_in_request(&self, bot_id: &str, request: i64) -> bool {
        let Some(since) = self.db.message(request).map(|m| m.created_at) else {
            return false;
        };
        self.db
            .open_delegations()
            .iter()
            .any(|d| d.from_bot == bot_id && d.created_at >= since)
    }

    /// The id of the Orbi's last bubble when the text says the same as it (posted within the last
    /// ten minutes). Not for `[agent]` turns (their say goes to the asker) and not in groups.
    fn repeated_bubble(&self, bot_id: &str, text: &str) -> Option<i64> {
        let (serving, group) = self.with_run(bot_id, |r| (r.serving, r.group.clone()));
        if serving.is_some() || group.is_some() {
            return None;
        }
        let last = self.db.last_message(bot_id, "bot")?;
        let new = narration::normalise(text);
        let repeat = crate::db::now() - last.created_at < 10 * 60 * 1000
            && !last.text.is_empty()
            && new.split_whitespace().count() >= 2
            && (new == narration::normalise(&last.text)
                || narration::near_duplicate(text, &last.text));
        repeat.then_some(last.id)
    }

    /// Takes `code` out of the checks that refuse once: true the first time in this run.
    fn refuse_once(&self, bot_id: &str, code: &'static str) -> bool {
        self.with_run(bot_id, |r: &mut Run| {
            if r.refused.contains(&code) {
                false
            } else {
                r.refused.push(code);
                true
            }
        })
    }

    /// The open interim that is the answer `text`, said once too early: the final takes its place.
    /// Above a handoff line only a whole answer is replaced, or the result would stand above the
    /// handoff it came after.
    fn early_answer(&self, bot_id: &str, request: i64, text: &str) -> Option<i64> {
        let open = self.db.open_interims(request);
        let twin = narration::early_twin(&open, |m| m.text.as_str(), text)?;
        let above =
            narration::says_far_less(&twin.text, text) && self.db.handoff_below(bot_id, twin.id);
        (!above).then_some(twin.id)
    }

    /// Whether a new final may take the place of this one: the running turn wrote it, or the
    /// server asked this turn to correct it. A result of an earlier turn (before another Orbi's
    /// answer, an [event], a continuation) stays: the user may not have seen it.
    pub(crate) fn may_replace_final(&self, bot_id: &str, final_id: i64) -> bool {
        let (turn, own) = self.with_run(bot_id, |r| (r.turn, r.final_id));
        own == Some(final_id)
            || self.db.message(turn).is_some_and(|m| {
                m.card
                    .is_some_and(|c| c["textCheck"] == true || !c["finishCheck"].is_null())
            })
    }

    /// The earlier final `final_id` with the text `old` stays, and `new` is its own bubble: no
    /// correction and not the same answer said again.
    pub(crate) fn keeps_earlier_final(
        &self,
        bot_id: &str,
        final_id: i64,
        old: Option<&str>,
        new: &str,
    ) -> bool {
        !self.may_replace_final(bot_id, final_id)
            && !old.is_some_and(|old| old == new || narration::is_early_final(old, new))
    }

    /// Whether the first answer of the running request stood for more than one message of the
    /// user: one that was cut off before, or one heard while the turn ran. Then a later final may
    /// answer another one, and must not take another's place. A correction the server asked for is
    /// none of this. The first answer, not the newest: behind the second one every earlier message
    /// looks answered, and the third would take its place.
    fn answered_several(&self, bot_id: &str, request: i64) -> bool {
        let turn = self.with_run(bot_id, |r| r.turn);
        let Some(msg) = self.db.message(turn) else {
            return false;
        };
        if msg
            .card
            .as_ref()
            .is_some_and(|c| c["textCheck"] == true || !c["finishCheck"].is_null())
        {
            return false;
        }
        let continued = self.continued_order(bot_id, &msg);
        let head = continued.as_ref().unwrap_or(&msg);
        let Some(first_final) = self.db.first_final_of_request(request) else {
            return false;
        };
        let (open, _) = self.unanswered(head, &self.cut_orders(head), first_final);
        !open.is_empty() || self.db.heard_words(request) > 0
    }

    pub(crate) fn note_final(&self, bot_id: &str, id: i64) {
        self.with_run(bot_id, |r| r.final_id = Some(id));
    }

    /// Runs the gate for one `botctl say` and posts the bubble when it passes.
    pub fn gate_say(
        self: &Arc<Self>,
        bot_id: &str,
        text: &str,
        files: &[Attachment],
        is_final: bool,
    ) -> Gate {
        // In a group request every member posts under its own budget (D29).
        if let Some(gate) = self.gate_group_say(bot_id, text, files, is_final) {
            return gate;
        }
        let Some(request) = self.with_run(bot_id, |r| r.request_id) else {
            // No request to count in: an in-between text that only repeats the Orbi's last bubble
            // (a few minutes old at most) is not posted again. Nothing is lost, it is in the chat.
            if !is_final
                && files.is_empty()
                && let Some(last) = self.repeated_bubble(bot_id, text)
            {
                // Stored like every other held text, closed with the bubble that says it.
                if self
                    .db
                    .hold_say(bot_id, 0, text, "narration", files)
                    .is_ok()
                {
                    self.db.release_held_says_of(0, bot_id, last);
                }
                return held("narration", NARRATION);
            }
            return Gate::Open;
        };
        // An older `botctl` cannot mark its result with `--final`: the say gate would count its
        // result as an interim and hold it. It keeps the old behaviour, every `say` is posted.
        if self.old_botctl(bot_id) {
            return Gate::Open;
        }
        let text = self.without_the_word_in_run(bot_id, text);
        let text = self.vault.mask(text.trim());
        let prior_final = self.db.final_of_request(request);
        let user_after = prior_final.is_some_and(|id| self.db.user_wrote_after(bot_id, id));
        if is_final {
            let refuse = |code: &'static str, message: &str| Gate::Refused {
                code,
                message: message.into(),
            };
            // A refused final is the Orbi's result all the same: kept, so it is not lost if no
            // better one follows (the turn then ends with it).
            // In a check-in work may stay open: it only reminds of it.
            let refused = if finish::open_work(&text).is_some()
                && !self.db.in_nudge(request)
                && self.refuse_once(bot_id, "answer_looks_unfinished")
            {
                Some(("answer_looks_unfinished", LOOKS_UNFINISHED))
            } else if self.asked_in_request(bot_id, request)
                && self.refuse_once(bot_id, "answer_waits_for_handoff")
            {
                Some(("answer_waits_for_handoff", WAITS_FOR_HANDOFF))
            } else {
                None
            };
            if let Some((code, message)) = refused {
                self.db
                    .hold_say(bot_id, request, &text, "refused", files)
                    .report("hold a refused final");
                return refuse(code, message);
            }
        }
        let interims = self.db.interim_count(request);
        if !is_final && files.is_empty() {
            let earlier = self.db.request_texts(request);
            let earlier: Vec<&str> = earlier.iter().map(String::as_str).collect();
            let first_sent = interims > 0 || prior_final.is_some();
            if narration::hold_reason(&text, &earlier, first_sent).is_some() {
                // Kept too: if the request posts nothing else, this text is what the user gets.
                self.db
                    .hold_say(bot_id, request, &text, "narration", files)
                    .report("hold a say");
                return held("narration", NARRATION);
            }
        }
        // Files and problem reports are never held by the cap: the user must hear that something
        // went wrong, also after the last allowed interim.
        let exempt = !files.is_empty() || narration::has_failure_words(&text);
        // The whole answer said first as an interim and again as the final: one bubble. The final
        // takes the interim's place (same row, kind 'final'); a short status line stays.
        if is_final
            && prior_final.is_none()
            && files.is_empty()
            && let Some(twin) = self.early_answer(bot_id, request, &text)
            && let Ok(Some(m)) = self.db.promote_interim(twin, &text)
        {
            self.db.release_held_says(request, m.id);
            self.mark_shown(bot_id);
            self.note_final(bot_id, m.id);
            self.push_message(&m);
            return Gate::Restated(Some(m.id));
        }
        if let Some(gate) = self.files_to_same_words(bot_id, request, &text, files, is_final) {
            return gate;
        }
        let earlier_turn = prior_final.is_some_and(|id| {
            let old = self.db.message(id).map(|m| m.text);
            let old = old.as_deref();
            self.keeps_earlier_final(bot_id, id, old, &text)
                || is_final
                    && !old.is_some_and(|old| old == text || narration::is_early_final(old, &text))
                    && self.answered_several(bot_id, request)
        });
        let decision = budget::decide(
            interims,
            is_final,
            exempt,
            prior_final,
            user_after,
            earlier_turn,
        );
        match decision {
            Decision::Hold(_) => {
                self.db
                    .hold_say(bot_id, request, &text, "budget", files)
                    .report("hold a say");
                held("budget", BUDGET_SPENT)
            }
            // A replace cannot take files along: they go into a bubble of their own.
            Decision::Replace(id) if files.is_empty() => {
                let old = self.db.message(id).map(|m| m.text);
                let restated =
                    old.is_some_and(|old| old == text || narration::is_early_final(&old, &text));
                match self.db.replace_final(id, &text) {
                    Ok(Some(m)) => {
                        self.db.release_held_says(request, m.id);
                        self.mark_shown(bot_id);
                        self.note_final(bot_id, m.id);
                        self.push_message(&m);
                        if restated {
                            Gate::Restated(Some(m.id))
                        } else {
                            Gate::Replaced(Some(m.id))
                        }
                    }
                    // The user wrote after the answer meanwhile: the new text is a new bubble.
                    Ok(None) => self.gate_post(bot_id, request, &text, files, "final"),
                    Err(e) => {
                        warn!("chat", "Could not replace a final answer: {e}");
                        Gate::Open
                    }
                }
            }
            Decision::Post | Decision::PostNew | Decision::Replace(_) => {
                let kind = if is_final { "final" } else { "interim" };
                self.gate_post(bot_id, request, &text, files, kind)
            }
        }
    }

    /// Files that come with the very words of the request's last bubble ("So sieht das aus", first
    /// without and then with the picture) join that bubble: the user reads the words once. With
    /// something below it already, the files alone stand at the bottom. `None`: other words, or the
    /// user wrote since.
    fn files_to_same_words(
        self: &Arc<Self>,
        bot_id: &str,
        request: i64,
        text: &str,
        files: &[Attachment],
        is_final: bool,
    ) -> Option<Gate> {
        if files.is_empty() || text.is_empty() {
            return None;
        }
        let last = self.db.last_request_bubble(request, 0)?;
        if last.text != text || last.bot_id != bot_id || self.db.user_wrote_after(bot_id, last.id) {
            return None;
        }
        if self.db.stands_below(bot_id, last.id) {
            let kind = if is_final { "final" } else { "interim" };
            return Some(self.gate_post(bot_id, request, "", files, kind));
        }
        let m = self
            .db
            .add_files_to_bubble(
                last.id,
                &self.not_yet_in(&last.attachments, files),
                is_final,
            )
            .report("add files to a bubble")
            .flatten()?;
        self.mark_shown(bot_id);
        if m.msg_kind.as_deref() == Some("final") {
            self.db.release_held_says(request, m.id);
            self.note_final(bot_id, m.id);
        }
        self.push_message(&m);
        Some(Gate::Restated(Some(m.id)))
    }

    /// The `files` whose content the bubble does not show yet: sent again with the same words, one
    /// picture stands there once.
    pub(super) fn not_yet_in(&self, shown: &[Attachment], files: &[Attachment]) -> Vec<Attachment> {
        let same = |a: &Attachment, b: &Attachment| {
            a.id == b.id || {
                let sha1 = self.db.attachment_sha1(&a.id);
                sha1.is_some() && sha1 == self.db.attachment_sha1(&b.id)
            }
        };
        let new = |file: &&Attachment| !shown.iter().any(|old| same(old, file));
        files.iter().filter(new).cloned().collect()
    }

    /// Posts the bubble the gate let through. Only a saved one counts as shown.
    fn gate_post(
        self: &Arc<Self>,
        bot_id: &str,
        request: i64,
        text: &str,
        files: &[Attachment],
        kind: &str,
    ) -> Gate {
        let Some(m) = self.post_request_bubble(bot_id, request, text, files, kind) else {
            return Gate::Failed;
        };
        self.mark_shown(bot_id);
        if kind == "final" {
            self.note_final(bot_id, m.id);
        }
        Gate::Posted(Some(m.id))
    }

    /// Runs the gate for the text of the first `botctl show` result card of a request: the text
    /// is the request's final answer, as with `botctl say --final`. Further cards of the same
    /// request do not come here: they join that bubble ([`Self::show_target`]).
    pub fn gate_show(self: &Arc<Self>, bot_id: &str, text: &str) -> Gate {
        self.gate_say(bot_id, text, &[], true)
    }

    /// The final bubble of the running request that a further `botctl show` adds its cards to
    /// (one message, any number of cards): the request has a final answer, the user has not
    /// written since, and that bubble holds no card of another kind. A turn outside the say
    /// gate adds to the card bubble it already showed, never to a cart or order card. `None` sends
    /// the show through the say gate as the request's first answer.
    pub fn show_target(&self, bot_id: &str) -> Option<i64> {
        // Not tied to `--final`: an older `botctl` (or a plain HTTP call) appends its cards too.
        if self.in_other_chat(bot_id) {
            return None;
        }
        let (request, turn) = self.with_run(bot_id, |r| (r.request_id, r.turn));
        // Without a final of the request (a turn outside the say gate, an older `botctl`): the
        // card bubble this turn already showed.
        let id = request
            .and_then(|request| self.db.final_of_request(request))
            .or_else(|| {
                self.db
                    .last_message(bot_id, "bot")
                    .filter(|m| {
                        turn > 0
                            && m.id > turn
                            && !cards::blocks_of(m.card.as_ref()).is_empty()
                            && !cards::holds_server_card(m.card.as_ref())
                    })
                    .map(|m| m.id)
            })?;
        if self.db.user_wrote_after(bot_id, id) {
            return None;
        }
        let message = self.db.message(id)?;
        cards::takes_blocks(message.card.as_ref()).then_some(id)
    }

    /// Adds `list` (validated block cards) to message `id`, in order, and pushes it. `text`
    /// joins the bubble's text as a new paragraph; with `replace` each card takes the place of
    /// the last card of its type and `text` replaces the bubble's text (a correction). A card
    /// that no longer fits ([`cards::MAX_CARDS`], [`cards::MAX_STACK_BYTES`]) starts a new final
    /// bubble with the cards after it. Returns the ids of the changed messages and how many cards
    /// found no place (a bubble could not be saved).
    pub fn add_shown_cards(
        self: &Arc<Self>,
        bot_id: &str,
        id: i64,
        list: Vec<Value>,
        text: Option<&str>,
        replace: bool,
    ) -> (Vec<i64>, usize) {
        let request = self.with_run(bot_id, |r| r.request_id);
        // Something stands under that bubble already (a question, a handoff, a status line): further
        // cards come below it instead of pushing it down. A fix stays where its card is.
        if !replace && !list.is_empty() && self.db.stands_below(bot_id, id) {
            return self.show_below(bot_id, request, list, text);
        }
        let mut ids = vec![id];
        let mut current = id;
        let Some(message) = self.db.message(id) else {
            return (Vec::new(), list.len());
        };
        let mut card = message.card.clone();
        let mut text = text.map(|t| self.vault.mask(t.trim()));
        let mut changed_text = text.clone().map(|t| {
            if replace || message.text.trim().is_empty() {
                t
            } else if message.text.contains(&t) {
                message.text.clone()
            } else {
                format!("{}\n\n{t}", message.text.trim_end())
            }
        });
        let mut lost = 0;
        for one in list {
            if let Some(next) = cards::add_to(card.as_ref(), one.clone(), replace) {
                card = Some(next);
                continue;
            }
            // Full: what is gathered so far is stored, the rest goes into a new bubble. The
            // sentence of this show goes with the first bubble that took a card of it: the old
            // one if a card fit there, else the new one. Never into both.
            let took_one = card != message.card || current != id;
            let words = if took_one {
                self.store_shown(current, card.take(), changed_text.take(), replace);
                text.take();
                None
            } else {
                changed_text.take();
                text.take()
            };
            let words = words.unwrap_or_else(|| MORE_CARDS.into());
            let posted = match request {
                Some(id) => self.post_request_bubble(bot_id, id, &words, &[], "final"),
                None => self
                    .db
                    .add_message(bot_id, "bot", &words, None, false, None)
                    .report("save a further card message")
                    .inspect(|m| self.push_message(m)),
            };
            let Some(m) = posted else {
                lost += 1;
                continue;
            };
            self.note_final(bot_id, m.id);
            current = m.id;
            ids.push(m.id);
            card = cards::add_to(None, one, false);
        }
        self.store_shown(current, card, changed_text, replace);
        if let Some(request) = request {
            self.db.release_held_says(request, current);
        }
        self.mark_shown(bot_id);
        self.answered_words(bot_id);
        (ids, lost)
    }

    /// The cards of a further show as a message of its own at the end of the chat.
    fn show_below(
        self: &Arc<Self>,
        bot_id: &str,
        request: Option<i64>,
        list: Vec<Value>,
        text: Option<&str>,
    ) -> (Vec<i64>, usize) {
        let mut rest = list.into_iter();
        let Some(card) = rest
            .next()
            .and_then(|first| cards::add_to(None, first, false))
        else {
            return (Vec::new(), 0);
        };
        let text = self.vault.mask(text.unwrap_or_default().trim());
        let Some(m) = self
            .db
            .add_card_message(bot_id, &text, &card, request, request.map(|_| "final"))
            .report("save a result card")
        else {
            return (Vec::new(), rest.len() + 1);
        };
        self.db
            .update_bot(
                bot_id,
                BotPatch {
                    unread: Some(true),
                    ..Default::default()
                },
            )
            .report("mark a chat unread");
        self.note_final(bot_id, m.id);
        // With the other cards in it, so the client draws the message once.
        self.add_shown_cards(bot_id, m.id, rest.collect(), None, false)
    }

    /// The Orbi put its pay card into the chat in this turn and now adds a text under it: refused
    /// once, because the card with its sentence is the end of the answer. Free are a file, a
    /// problem, an answer to words the user wrote after the card, and the second try (another part
    /// of the request).
    pub fn text_after_pay_card(&self, bot_id: &str, text: &str, files: &[Attachment]) -> bool {
        let turn = self.with_run(bot_id, |r| r.turn);
        turn > 0
            && files.is_empty()
            && !narration::has_failure_words(text)
            && self
                .db
                .open_pay_card_after(bot_id, turn)
                .is_some_and(|card| !self.db.user_wrote_after(bot_id, card))
            && self.refuse_once(bot_id, "pay_card_is_the_answer")
    }

    /// Whether cards the user should see complete at once may go back to the Orbi for a fix: once
    /// per run, never outside of one.
    pub fn first_without_photo(&self, bot_id: &str) -> bool {
        self.refuse_once(bot_id, "card_without_photo")
    }

    /// Stores the card and text of a shown message and pushes it to the clients.
    fn store_shown(&self, id: i64, card: Option<Value>, text: Option<String>, replace: bool) {
        if let Some(text) = text {
            let stored = if replace {
                self.db.replace_final(id, &text).map(|_| ())
            } else {
                self.db.set_text(id, &text)
            };
            stored.report("change the text of a shown card");
        }
        if let Some(card) = card {
            let card = self.vault.mask_json(&card);
            self.db.set_card(id, &card).report("store a shown card");
        }
        if let Some(message) = self.db.message(id) {
            self.push_message(&message);
        }
    }

    /// An Orbi bubble of a request in the direct chat: marked, unread, pushed, named files attached.
    fn post_request_bubble(
        self: &Arc<Self>,
        bot_id: &str,
        request: i64,
        text: &str,
        files: &[Attachment],
        kind: &str,
    ) -> Option<Message> {
        let m = self
            .db
            .add_request_message(bot_id, text, files, request, kind)
            .report("save an Orbi message")?;
        self.db
            .update_bot(
                bot_id,
                BotPatch {
                    unread: Some(true),
                    ..Default::default()
                },
            )
            .report("mark a chat unread");
        if kind == "final" {
            // Held before this result: it says it. Held after it is a result of its own.
            self.db.release_held_says(request, m.id);
        }
        self.push_message(&m);
        Some(m)
    }

    /// The text a turn ends with, when the Orbi said nothing: the final answer of its request.
    pub(super) fn post_closing(
        self: &Arc<Self>,
        bot_id: &str,
        group: Option<&str>,
        request: Option<i64>,
        text: &str,
        turn: &Message,
        files: &[Attachment],
    ) {
        let text = &self.without_the_word(turn, text);
        // "No response requested." and the like are the harness talking, never a bubble.
        if non_answer(text) {
            return;
        }
        match request.filter(|_| group.is_none()) {
            Some(request) => {
                let text = self.vault.mask(text.trim());
                // An Orbi this request asked still works: the closing text is a status, the
                // answer comes later (live test 2026-12-07, "Research arbeitet noch" was final).
                let kind = if self.request_goes_on(bot_id, request)
                    || self.goes_on_in_later_order(bot_id, request)
                {
                    "interim"
                } else {
                    "final"
                };
                if kind == "interim"
                    && self
                        .db
                        .open_interims(request)
                        .first()
                        .is_some_and(|m| narration::same_text(&m.text, &text))
                {
                    return;
                }
                // The answer said once as an interim and again as the closing text: one bubble,
                // the same rule as for `say --final` (prod 0.3.3, Coder: interim + closing text).
                if kind == "final"
                    && let Some(twin) = self.early_answer(bot_id, request, &text)
                    && let Ok(Some(m)) = self.db.promote_interim(twin, &text)
                {
                    self.db.release_held_says(request, m.id);
                    self.mark_shown(bot_id);
                    self.push_message(&m);
                    return;
                }
                self.post_request_bubble(bot_id, request, &text, files, kind);
            }
            None => {
                let text = self.vault.mask(text.trim());
                // After an announcement of the same turn it is the result: a final like any other.
                match self.request_of_group_turn(turn) {
                    Some((group, _)) if self.group_lacks_result(turn, &text) => {
                        self.post_group(bot_id, &group, &text, files, Some("final"), Some(turn));
                    }
                    _ => self.post_in_turn(bot_id, group, &text, Some(turn)),
                }
            }
        }
    }

    /// A turn the server started (a routine, an event, the answer of a delegation) ended with a
    /// text although nothing of it reached the chat. The rule is `botctl say`, but models forget it
    /// and the result was lost. True when the text is news of its request, so it is posted; false
    /// when it says that there is none, or when the user already has the answer. A check-in and an
    /// `[agent]` turn keep their closing text: there it is internal, or the answer to the asker.
    pub(super) fn closing_is_news(
        &self,
        bot_id: &str,
        msg: &Message,
        group: Option<&str>,
        request: Option<i64>,
        text: &str,
    ) -> bool {
        let card = |key: &str| msg.card.as_ref().map_or(&Value::Null, |card| &card[key]);
        if !matches!(msg.role.as_str(), "routine" | "event" | "reply")
            || card("mayBeSilent") == true
            || self.is_silence(msg, text)
            || self.only_says_it_is_handed_on(bot_id, text)
        {
            return false;
        }
        // `botctl say STILL` in a mail run was the answer already.
        if self
            .db
            .mail_event_of_message(super::mail_turn(msg))
            .is_some_and(|event| event.outcome == "silent_said")
        {
            return false;
        }
        if group.is_some() {
            return msg.role == "reply";
        }
        // The second try of a routine that gave up: a result counts, also a part of it; one more
        // refusal does not.
        if report::only_tries(msg) {
            return !only_refuses(text);
        }
        // The user's words were heard and got no bubble: this is the answer, whatever came before.
        if card("answersUser") == true {
            return !self.text_check_is_stale(msg);
        }
        let Some(request) = request else {
            // An event of its own (a late approval, a payment, a saved login). A reminder of an
            // open plan without an order has nobody to answer.
            return msg.role == "event" && card("finishCheck").is_null();
        };
        let said = match self.began_with(request).as_deref() {
            // An interim to the user is no result yet (`request_lacks_result`). A routine that said
            // something has reported: without `--final` that is an interim, too.
            Some("user" | "wake" | "event") => false,
            Some("routine") => self.db.interim_or_notice_count(request) > 0,
            _ => return false,
        };
        let answered = self.db.final_of_request(request);
        !said
            && answered.is_none_or(|id| self.is_before_older_result(bot_id, msg, request, id))
            && !self.db.request_sent_file(request)
            && self.db.held_says(request).is_empty()
            && !self.request_goes_on(bot_id, request)
            && !self.goes_on_in_later_order(bot_id, request)
    }

    /// Whether the closing text of a background turn says nothing. "Nichts Neues" is the result of
    /// a routine that always reports (ADR 39); only the word for silence is none there.
    fn is_silence(&self, msg: &Message, text: &str) -> bool {
        let always = || {
            self.routine_behind(&self.root_of(msg))
                .is_some_and(|r| report::reports(&r) == Some(report::Reports::Always))
        };
        non_answer(text)
            || crate::group::silent(text)
            || keeps_quiet(text) && !always()
            || self.only_tells_broken_look(msg, text)
    }

    /// The routine whose run began with `root` (`root_of`).
    pub fn routine_behind(&self, root: &Message) -> Option<crate::db::Routine> {
        if root.role != "routine" {
            return None;
        }
        self.db.routine(&self.db.routine_of_start(root.id)?)
    }

    /// A run of a routine that has to report ended twice without a word: the chat says so.
    pub fn say_no_result(&self, bot_id: &str, routine: &str, turn: i64) {
        self.say_error(bot_id, &self.no_result(routine), "retry", turn, "");
    }

    pub(crate) fn no_result(&self, routine: &str) -> String {
        if self.language() == "Englisch" {
            format!("The routine “{routine}” ran, but no result came out of it.")
        } else {
            format!("Die Routine „{routine}“ ist gelaufen, aber es kam kein Ergebnis heraus.")
        }
    }

    /// The role of the message a request goes back to.
    fn began_with(&self, request: i64) -> Option<String> {
        self.db.message(request).map(|m| self.root_of(&m).role)
    }

    /// The message the work of `msg` goes back to, through continuations and delegations asked in
    /// the turn that brought another answer.
    pub fn root_of(&self, msg: &Message) -> Message {
        let mut message = msg.clone();
        // A bound instead of a visited list: chains of this length do not happen.
        for _ in 0..20 {
            let continues = message.card.as_ref().and_then(|c| c["continues"].as_i64());
            let before = match message.role.as_str() {
                "reply" => self.db.delegation_for_reply(message.id).map(|d| d.turn_id),
                "event" => continues,
                _ => None,
            };
            match before.and_then(|id| self.db.message(id)) {
                Some(earlier) => message = earlier,
                None => break,
            }
        }
        message
    }

    /// A direct-chat request that got interim bubbles but no result yet, and nothing else of it
    /// still runs: the text the turn ends with is its result.
    pub(super) fn request_lacks_result(
        &self,
        bot_id: &str,
        request: Option<i64>,
        group: Option<&str>,
    ) -> bool {
        request.filter(|_| group.is_none()).is_some_and(|r| {
            self.db.final_of_request(r).is_none()
                // A file the Orbi sent is the result: a closing text would say it all twice.
                && !self.db.request_sent_file(r)
                && self.db.interim_or_notice_count(r) > 0
                && !self.request_goes_on(bot_id, r)
                && !self.goes_on_in_later_order(bot_id, r)
        })
    }

    /// Whether something else of this request still runs or waits: an open handoff of the
    /// Orbi's turn, or a queued continuation of it.
    pub fn request_goes_on(&self, bot_id: &str, request: i64) -> bool {
        self.work_is_open(bot_id, |id| id == request)
    }

    /// Whether a later message of the user that cut this order off, and so took it over, still
    /// waits for another Orbi: the result comes with that one. Without this, the note "Still
    /// missing: the jackets of Shopping" of the older order was posted as its answer (B092).
    pub(crate) fn goes_on_in_later_order(&self, bot_id: &str, request: i64) -> bool {
        self.work_is_open(bot_id, |id| {
            self.db
                .message(id)
                .is_some_and(|m| self.cut_orders(&m).iter().any(|o| o.id == request))
        })
    }

    /// An open handoff, or a queued continuation or answer, whose request `of` accepts.
    fn work_is_open(&self, bot_id: &str, of: impl Fn(i64) -> bool) -> bool {
        // A second handoff asked in the turn that brought the first answer belongs to the request,
        // too: "Schule prüft gerade …" went out as the final answer (2026-12-29).
        let of_request = |d: &crate::db::Delegation| {
            d.from_bot == bot_id
                && (of(d.turn_id)
                    || self
                        .db
                        .message(d.turn_id)
                        .is_some_and(|m| of(self.root_of(&m).id)))
        };
        let open = self.db.open_delegations().iter().any(of_request);
        open || self.state().get(bot_id).is_some_and(|s| {
            s.queue.iter().any(|m| {
                let continues = m.card.as_ref().and_then(|c| c["continues"].as_i64());
                (m.role == "event" && continues.is_some_and(&of))
                    || (m.role == "reply"
                        && self
                            .db
                            .delegation_for_reply(m.id)
                            .is_some_and(|d| of_request(&d)))
            })
        })
    }

    /// Whether the final bubble `answer` of `request` is no result for the turn of `msg`, the answer of another
    /// Orbi that came later: this request took over an order that waited for an Orbi, too, and has no answer of its
    /// own. "All right, a child's jacket" is not the result then: the closing text of the last turn still is news.
    fn is_before_older_result(
        &self,
        bot_id: &str,
        msg: &Message,
        request: i64,
        answer: i64,
    ) -> bool {
        if msg.role != "reply" || msg.id < answer {
            return false;
        }
        let orders = self
            .db
            .message(request)
            .map(|m| self.cut_orders(&m))
            .unwrap_or_default();
        orders
            .iter()
            .filter(|o| self.db.final_of_request(o.id).is_none())
            .any(|o| {
                let mut handoffs = self.db.delegations_of(bot_id, 50).into_iter();
                handoffs.any(|d| d.turn_id == o.id && d.reply_message_id.is_some())
            })
    }

    /// What the user wrote went as a correction to a job another Orbi still works on, or whose answer
    /// waits for its turn: that answer covers it (2026-12-29: the chat said "no answer" meanwhile).
    pub(crate) fn corrected_job_goes_on(&self, owed: &Message) -> bool {
        let corrected = |id: i64| {
            let mut corrections = self.db.corrections(id).into_iter();
            corrections.any(|c| c.created_at >= owed.created_at)
        };
        let waits = |m: &Message| m.role == "reply" && m.delegation_id.is_some_and(corrected);
        let mut jobs = self.db.open_delegations();
        jobs.extend(self.db.undelivered_delegations());
        jobs.iter()
            .any(|d| d.from_bot == owed.bot_id && corrected(d.id))
            || self
                .state()
                .get(&owed.bot_id)
                .is_some_and(|s| s.queue.iter().any(waits))
    }

    /// The request ended a turn. With `Release::Post`, a request without a final answer gets the
    /// last held text as it: the last one the budget held or the gate refused (held noise only
    /// when nothing else was posted). With `Release::Drop` the texts are closed without a bubble.
    /// Returns whether a bubble was posted.
    ///
    /// `before`: the newest message id when the turn started. Only a result newer than that
    /// answers what is held: an earlier one (before a handoff) must not swallow the new one.
    pub(super) fn release_held(
        self: &Arc<Self>,
        bot_id: &str,
        request: i64,
        how: Release,
        before: i64,
    ) -> bool {
        let held = self.db.held_says(request);
        if held.is_empty() {
            return false;
        }
        if how == Release::Drop || (how == Release::Close && !self.request_goes_on(bot_id, request))
        {
            self.db.release_held_says(request, 0); // 0: nothing was posted
            return false;
        }
        if self.request_goes_on(bot_id, request) {
            return false;
        }
        let old = self.db.final_of_request(request);
        if let Some(done) = old.filter(|id| *id > before) {
            self.db.release_held_says(request, done);
            return false;
        }
        // The last text the gate kept for the result. Held noise only if nothing was posted at all.
        let candidate = held
            .iter()
            .rfind(|h| matches!(h.reason.as_str(), "budget" | "refused"))
            .or_else(|| {
                (old.is_none() && self.db.interim_or_notice_count(request) == 0)
                    .then(|| held.last())
                    .flatten()
            });
        // A second copy of the earlier result stays away.
        let earlier = old.and_then(|id| self.db.message(id));
        let candidate = candidate.filter(|h| {
            earlier.as_ref().is_none_or(|m| {
                !(narration::same_text(&m.text, &h.text)
                    || narration::is_early_final(&h.text, &m.text))
            })
        });
        let Some(last) = candidate else {
            self.db.release_held_says(request, 0); // 0: nothing was posted
            return false;
        };
        let Some(m) =
            self.post_request_bubble(bot_id, request, &last.text, &last.attachments, "final")
        else {
            return false;
        };
        self.db.release_held_says(request, m.id);
        true
    }

    /// After a restart: held texts of requests that nothing continues are posted, unless they are
    /// old (a stopped or failed turn left them): those are closed without a bubble.
    pub(super) fn release_all_held(self: &Arc<Self>) {
        for (bot_id, request) in self.db.requests_with_held_says() {
            if self.db.bot(&bot_id).is_none() {
                continue;
            }
            // A group member's held texts are keyed by the group's root message: they belong to
            // the group (`release_group_held`), never to the Orbi's direct chat.
            if self.db.message(request).is_none_or(|m| m.bot_id != bot_id) {
                continue;
            }
            let newest = self
                .db
                .held_says(request)
                .iter()
                .map(|h| h.created_at)
                .max()
                .unwrap_or(0);
            let how = if crate::db::now() - newest > HELD_STALE_MS {
                Release::Close
            } else {
                Release::Post
            };
            // After a restart any result of the request counts, as before.
            self.release_held(&bot_id, request, how, 0);
        }
    }

    /// A turn of a gated request ended well: if its last bubble sounds unfinished and nothing is
    /// awaited, one quiet event asks the Orbi to finish (at most twice per request, nothing the
    /// user sees). Never after a check-in, which does no work. `before` is the newest message id when the turn started.
    pub(super) fn after_request_turn(
        self: &Arc<Self>,
        bot_id: &str,
        request: i64,
        before: i64,
        ended_well: bool,
        contract: Option<Contract>,
    ) {
        if !ended_well || self.db.in_nudge(request) {
            return;
        }
        let Some(last) = self.db.last_request_bubble(request, before) else {
            return;
        };
        let check = contract
            .and_then(|c| self.contract_check(&c, request, &last.text))
            .filter(|_| self.db.text_check_count(bot_id, request) == 0)
            .or_else(|| {
                (finish::open_work(&last.text).is_some()
                    && self.db.text_check_count(bot_id, request) < MAX_TEXT_CHECKS)
                    .then_some(TEXT_CHECK)
            });
        let Some(check) = check else {
            return;
        };
        let waits = self.request_goes_on(bot_id, request)
            || self.goes_on_in_later_order(bot_id, request)
            || self.db.asked_since(bot_id, before)
            || self.waits_for_user(bot_id)
            // The pay card ends the answer: "Ich leg die Bestellung an." above it is done.
            || self.db.open_pay_card_after(bot_id, before).is_some()
            || self
                .state()
                .get(bot_id)
                .is_some_and(|s| !s.queue.is_empty());
        if waits {
            return;
        }
        self.queue_text_check(bot_id, request, last.id, check);
    }

    /// The turn contract (U4): what the user's message expected against what the Orbi did.
    /// One reminder per request at most; the first broken promise wins.
    fn contract_check(&self, c: &Contract, request: i64, last: &str) -> Option<&'static str> {
        let did = |act: &str| c.acts.contains(&act);
        // The user asked for a file and got one: the file is the result, no card is missing
        // (`prompt::file_answers_wish`). A named product ("Schuhe unter 80 € als PDF") still
        // wants its card besides the file.
        let file_answered =
            || crate::prompt::file_answers_wish(&c.asked) && self.db.request_sent_file(request);
        // A shop that does not answer leaves nothing to show (2026-12-23).
        let cards = crate::prompt::wish_cards(&c.asked);
        if !cards.is_empty()
            && !did("show")
            && !(cards == ["calendar"] && crate::prompt::says_no_events(last))
            && !file_answered()
            && !crate::prompt::says_source_unreachable(last)
        {
            return Some(CARD_CHECK);
        }
        if (crate::prompt::mac_wish(&c.asked) || crate::prompt::says_mac_unreachable(last))
            && !did("mac")
        {
            return Some(MAC_CHECK);
        }
        None
    }

    /// Queues one quiet event that asks the Orbi to answer. It is stale (not run) once the
    /// request gets a bubble newer than message `checked`.
    fn queue_text_check(self: &Arc<Self>, bot_id: &str, request: i64, checked: i64, body: &str) {
        let mut card = json!({ "continues": request, "textCheck": true, "checked": checked });
        // What the closing text of the check is worth (`closing_is_news`).
        if body == CARD_CHECK {
            card["mayBeSilent"] = json!(true);
        } else if body == HEARD_CHECK {
            card["answersUser"] = json!(true);
        }
        if let Some(check) = self
            .db
            .add_message(bot_id, "event", body, Some(&card), false, Some("queued"))
            .report("queue a text check")
        {
            self.push_message(&check);
            self.enqueue(check);
        }
    }

    /// The turn of `request` ended well. Words of the user that the Orbi heard mid-turn but did
    /// not answer by a bubble yet (`drop_answered_words` kept them) are settled now, after the
    /// held texts were released: a bubble after the hearing is the answer, and the words get no
    /// turn of their own. Without one the words are dropped as well, and one quiet text check
    /// asks the Orbi to answer (ADR 23: no second turn for heard words). Words heard in a check-in
    /// do get their turn: there the Orbi may not do what they ask for.
    pub(super) fn settle_heard_words(self: &Arc<Self>, bot_id: &str, request: i64) {
        if self.db.in_nudge(request) {
            return;
        }
        let ids: Vec<i64> = self
            .state()
            .get(bot_id)
            .map(|s| {
                s.queue
                    .iter()
                    .filter(|m| m.role == "user" && !m.card_answer && !m.status_ask)
                    .filter(|m| m.attachments.is_empty())
                    .map(|m| m.id)
                    .collect()
            })
            .unwrap_or_default();
        let mut settled = Vec::new();
        let mut unanswered: Option<i64> = None;
        for id in ids {
            // The queue holds the message as it was enqueued; the marks live in the database.
            let Some(m) = self.db.message(id) else {
                continue;
            };
            if m.heard_at.is_none() || m.request_id != Some(request) {
                continue;
            }
            settled.push(id);
            if !self.db.request_bubble_after(request, id) {
                unanswered = unanswered.max(Some(id));
            }
        }
        if settled.is_empty() {
            return;
        }
        if let Some(s) = self.state().get_mut(bot_id) {
            s.queue.retain(|m| !settled.contains(&m.id));
        }
        for id in &settled {
            self.db
                .set_status(*id, "done")
                .report("mark a message done");
        }
        let Some(checked) = unanswered else { return };
        if self.db.text_check_count(bot_id, request) >= MAX_TEXT_CHECKS
            || self.db.asked_since(bot_id, checked)
            || self.waits_for_user(bot_id)
            || self.request_goes_on(bot_id, request)
        {
            return;
        }
        self.queue_text_check(bot_id, request, checked, HEARD_CHECK);
    }

    /// A queued text check whose request got a newer bubble meanwhile is not needed any more.
    pub(super) fn text_check_is_stale(&self, msg: &Message) -> bool {
        let Some(card) = msg.card.as_ref().filter(|c| c["textCheck"] == true) else {
            return false;
        };
        match (card["continues"].as_i64(), card["checked"].as_i64()) {
            (Some(request), Some(checked)) => self.db.request_bubble_after(request, checked),
            _ => false,
        }
    }
}

#[cfg(test)]
mod non_answer_tests {
    use super::non_answer;

    /// When no card fits, the reminder asks for a quiet end, not a bubble that says why
    /// (2026-12-17: "Hier passt keine Karte …" after the finished answer).
    #[test]
    fn the_card_reminder_ends_quietly_when_no_card_fits() {
        assert!(
            super::CARD_CHECK
                .contains("Passt keine, beende den Turn ohne Text und ohne `botctl say`")
        );
        assert!(!super::CARD_CHECK.contains("warum"));
    }

    #[test]
    fn harness_non_answers_are_no_bubbles() {
        for text in [
            "",
            "  \n",
            "(Keine Antwort.)",
            "No response requested.",
            "**No response needed**",
        ] {
            assert!(non_answer(text), "{text:?}");
        }
        for text in [
            "Fertig",
            "Keine Antwort von der Bank, ich frage nach.",
            "Ich hab es erledigt.",
        ] {
            assert!(!non_answer(text), "{text:?}");
        }
    }
}

#[cfg(test)]
mod release_tests {
    use crate::runner::test_app;

    /// Texts a group member held (keyed by the group's root message) are not the Orbi's direct
    /// chat: a restart must never post them there as a final answer.
    #[tokio::test]
    async fn a_restart_never_posts_a_group_members_held_text_in_its_direct_chat() {
        let app = test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        app.db
            .conn()
            .execute(
                "INSERT INTO groups (id, name, created_at) VALUES ('g', 'G', 0)",
                [],
            )
            .unwrap();
        let root = app
            .db
            .add_group_message("g", None, "Macht das", None)
            .unwrap();
        app.db
            .hold_say(&bot.id, root.id, "Dritter Stand der Gruppe", "budget", &[])
            .unwrap();
        app.release_all_held();
        assert!(
            app.db.last_message(&bot.id, "bot").is_none(),
            "a group text went into the direct chat"
        );
        assert_eq!(app.db.final_of_request(root.id), None);
    }

    /// A direct request's held text still becomes its final answer after a restart.
    #[tokio::test]
    async fn a_restart_posts_a_direct_requests_held_text() {
        let app = test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        let user = app
            .db
            .add_message(&bot.id, "user", "Mach das", None, false, Some("done"))
            .unwrap();
        app.db
            .hold_say(&bot.id, user.id, "Dritter Stand", "budget", &[])
            .unwrap();
        app.release_all_held();
        let posted = app.db.last_message(&bot.id, "bot").unwrap();
        assert_eq!(posted.text, "Dritter Stand");
        assert_eq!(app.db.final_of_request(user.id), Some(posted.id));
    }

    fn weather(temp: i64) -> serde_json::Value {
        crate::cards::validate(
            crate::cards::Producer::Orbi,
            &serde_json::json!({ "type": "weather", "city": "Lissabon", "icon": "sun",
            "temp": temp, "cond": "Sonnig", "hi": 20, "lo": 12, "hours": [], "days": [] }),
        )
        .unwrap()
    }

    /// A further `botctl show` on a full final bubble: its sentence goes with the cards into the
    /// new bubble, once, and the full bubble keeps its own text.
    #[tokio::test]
    async fn a_card_that_overflows_takes_its_sentence_along_once() {
        let app = test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        let user = app
            .db
            .add_message(&bot.id, "user", "Plan die Reise", None, false, Some("done"))
            .unwrap();
        app.pretend_run(&bot.id);
        app.with_run(&bot.id, |r| r.request_id = Some(user.id));
        let full = app
            .db
            .add_request_message(&bot.id, "Hier ist das Wetter.", &[], user.id, "final")
            .unwrap();
        let mut card = crate::cards::add_to(None, weather(0), false).unwrap();
        for i in 1..crate::cards::MAX_CARDS {
            card = crate::cards::add_to(Some(&card), weather(i as i64), false).unwrap();
        }
        app.db.set_card(full.id, &card).unwrap();
        let (ids, lost) = app.add_shown_cards(
            &bot.id,
            full.id,
            vec![weather(61)],
            Some("Und noch Porto."),
            false,
        );
        assert_eq!(lost, 0);
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert_eq!(
            app.db.message(full.id).unwrap().text,
            "Hier ist das Wetter."
        );
        assert_eq!(app.db.message(ids[1]).unwrap().text, "Und noch Porto.");
    }

    /// Some cards still fit: the sentence joins the first bubble, the overflow gets the plain
    /// heading, and the sentence is not said twice.
    #[tokio::test]
    async fn cards_split_over_two_bubbles_say_the_sentence_once() {
        let app = test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        let user = app
            .db
            .add_message(&bot.id, "user", "Plan die Reise", None, false, Some("done"))
            .unwrap();
        app.pretend_run(&bot.id);
        app.with_run(&bot.id, |r| r.request_id = Some(user.id));
        let first = app
            .db
            .add_request_message(&bot.id, "Hier ist das Wetter.", &[], user.id, "final")
            .unwrap();
        let mut card = crate::cards::add_to(None, weather(0), false).unwrap();
        for i in 1..crate::cards::MAX_CARDS - 1 {
            card = crate::cards::add_to(Some(&card), weather(i as i64), false).unwrap();
        }
        app.db.set_card(first.id, &card).unwrap();
        let (ids, _) = app.add_shown_cards(
            &bot.id,
            first.id,
            vec![weather(60), weather(61)],
            Some("Und noch Porto."),
            false,
        );
        assert_eq!(ids.len(), 2, "{ids:?}");
        let texts: Vec<String> = ids
            .iter()
            .map(|id| app.db.message(*id).unwrap().text)
            .collect();
        let said = texts
            .iter()
            .filter(|t| t.contains("Und noch Porto."))
            .count();
        assert_eq!(said, 1, "{texts:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_show_never_joins_a_cart_or_order_card() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let turn = app
            .db
            .add_message(&bot.id, "user", "Los", None, false, None)
            .unwrap()
            .id;
        app.test_set_run(&bot.id, "user", turn);
        let order = json!({"kind": "block", "v": 1, "rev": 1, "type": "order", "shop": "S",
            "domain": "shop.example", "color": "#000000", "status": "Bezahlt", "items": "1"});
        app.add_card(&bot.id, order).unwrap();
        assert_eq!(app.show_target(&bot.id), None);
    }

    /// An Orbi in a turn of the user's request; the message that asked.
    fn asked() -> (Arc<App>, String, i64) {
        let app = crate::runner::test_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let turn = user_says(&app, &bot, "Los");
        app.test_set_run(&bot, "user", turn);
        app.with_run(&bot, |r| r.request_id = Some(turn));
        (app, bot, turn)
    }

    fn user_says(app: &App, bot: &str, text: &str) -> i64 {
        app.db
            .add_message(bot, "user", text, None, false, None)
            .unwrap()
            .id
    }

    fn grid(cell: &str) -> serde_json::Value {
        json!({ "kind": "block", "v": 1, "type": "grid", "columns": ["a"], "rows": [[cell]] })
    }

    #[test]
    fn a_card_knows_its_request_and_a_status_line_does_not() {
        let (app, bot, turn) = asked();
        let question = app
            .add_card(&bot, json!({"kind": "question", "question": "Rot?"}))
            .unwrap();
        // Only a bubble of the say gate has a kind: the card is neither an interim nor the final.
        assert_eq!((question.request_id, question.msg_kind), (Some(turn), None));
        assert_eq!(app.db.final_of_request(turn), None);
        let line = app
            .add_card(&bot, json!({"kind": "line", "title": "Limit", "text": "x"}))
            .unwrap();
        assert_eq!(line.request_id, None);
        // A turn for another Orbi has no request of the user.
        app.with_run(&bot, |r| r.request_id = None);
        let other = app
            .add_card(&bot, json!({"kind": "question", "question": "Blau?"}))
            .unwrap();
        assert_eq!(other.request_id, None);
    }

    fn picture(bot: &str, name: &str) -> crate::db::Attachment {
        serde_json::from_value(json!({"id": name, "botId": bot, "name": name, "mediaType": "image/png", "size": 1, "createdAt": 0})).unwrap()
    }

    #[test]
    fn the_same_words_with_a_picture_are_one_bubble() {
        let (app, bot, turn) = asked();
        let words = "So sieht das aus.";
        let bubbles = || -> Vec<(String, usize)> {
            app.db
                .bot_messages_after(&bot, turn)
                .into_iter()
                .map(|m| (m.text, m.attachments.len()))
                .collect()
        };
        app.gate_say(&bot, words, &[picture(&bot, "seite.html")], true);
        let again = app.gate_say(&bot, words, &[picture(&bot, "liste.png")], true);
        assert!(matches!(again, Gate::Restated(Some(_))));
        assert_eq!(bubbles(), [(words.to_string(), 2)]);
        // Once more with the same picture: it does not stand there twice.
        app.gate_say(&bot, words, &[picture(&bot, "liste.png")], true);
        assert_eq!(bubbles(), [(words.to_string(), 2)]);
        // Other words are a bubble of their own, as before.
        app.gate_say(&bot, "Und größer.", &[picture(&bot, "gross.png")], true);
        assert_eq!(bubbles().len(), 2);
        // Something stands below: the picture comes at the bottom, without the words again.
        app.add_card(&bot, json!({"kind": "question", "question": "Passt das?"}))
            .unwrap();
        app.gate_say(&bot, "Und größer.", &[picture(&bot, "noch.png")], true);
        assert_eq!(bubbles().last().unwrap(), &(String::new(), 1));
        // Said first in between, then as the result with the picture.
        let next = user_says(&app, &bot, "Nochmal");
        app.with_run(&bot, |r| r.request_id = Some(next));
        app.gate_say(&bot, "Hier ist die neue Zeichnung.", &[], false);
        app.gate_say(
            &bot,
            "Hier ist die neue Zeichnung.",
            &[picture(&bot, "neu.png")],
            true,
        );
        let new = app.db.bot_messages_after(&bot, next);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].msg_kind.as_deref(), Some("final"));
        assert_eq!(new[0].attachments.len(), 1);
        // The user wrote since: it is an answer to that.
        user_says(&app, &bot, "Schick das nochmal");
        app.gate_say(
            &bot,
            "Hier ist die neue Zeichnung.",
            &[picture(&bot, "neu.png")],
            true,
        );
        assert_eq!(app.db.bot_messages_after(&bot, next).len(), 2);
    }

    #[test]
    fn a_late_file_of_another_request_is_none_of_the_routine() {
        let (app, bot, root) = asked();
        app.db
            .add_files_message(&bot, "", &[picture(&bot, "privat.png")], None, Some(7))
            .unwrap();
        app.db
            .add_files_message(&bot, "", &[picture(&bot, "eigen.png")], None, None)
            .unwrap();
        let rows = app.db.written_in_run(&bot, root, root);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].attachments[0].name, "eigen.png");
    }

    #[test]
    fn a_card_from_before_does_not_count_for_a_later_turn_of_the_routine() {
        let (app, bot, root) = asked();
        app.add_card(&bot, json!({"kind": "question", "question": "Rot?"}))
            .unwrap();
        let later = user_says(&app, &bot, "weiter");
        let soon = crate::db::now() + 60_000;
        assert!(!app.db.shown_after(&bot, later, root, soon));
        assert!(app.db.written_in_run(&bot, root, later).is_empty());
        // A bubble of the request still counts, as before.
        app.db
            .add_request_message(&bot, "Fertig.", &[], root, "final")
            .unwrap();
        let last = user_says(&app, &bot, "noch was");
        assert!(app.db.shown_after(&bot, last, root, soon));
        assert_eq!(app.db.written_in_run(&bot, root, last).len(), 1);
    }

    #[test]
    fn a_further_card_never_moves_what_stands_under_the_answer() {
        let (app, bot, turn) = asked();
        app.gate_show(&bot, "Drei Zelte.");
        let first = app.show_target(&bot).unwrap();
        app.add_shown_cards(&bot, first, vec![grid("1")], None, false);
        // Nothing under it: the second card joins the message.
        let (ids, lost) = app.add_shown_cards(&bot, first, vec![grid("2")], None, false);
        assert_eq!((ids, lost), (vec![first], 0));
        let question = app
            .add_card(&bot, json!({"kind": "question", "question": "Welches?"}))
            .unwrap();
        let before = app.db.message(first).unwrap();
        // Now a question stands there: both cards come under it, in one new message of the request.
        let target = app.show_target(&bot).unwrap();
        assert_eq!(target, first);
        let (ids, lost) = app.add_shown_cards(
            &bot,
            target,
            vec![grid("3"), grid("4")],
            Some("Dazu passt das."),
            false,
        );
        assert_eq!((ids.len(), lost), (1, 0));
        assert!(ids[0] > question.id);
        let after = app.db.message(first).unwrap();
        assert_eq!((&after.text, &after.card), (&before.text, &before.card));
        let below = app.db.message(ids[0]).unwrap();
        assert_eq!(below.text, "Dazu passt das.");
        assert_eq!(crate::cards::blocks_of(below.card.as_ref()).len(), 2);
        assert_eq!(below.request_id, Some(turn));
        // The next one joins that message, and a fix stays where its card is.
        assert_eq!(app.show_target(&bot), Some(ids[0]));
        let (fixed, _) = app.add_shown_cards(&bot, first, vec![grid("5")], None, true);
        assert_eq!(fixed, [first]);
    }

    #[test]
    fn a_text_under_the_pay_card_is_refused_once_unless_it_matters() {
        let (app, bot, _) = asked();
        let says = |text: &str| app.text_after_pay_card(&bot, text, &[]);
        assert!(!says("Ich leg die Bestellung an."));
        let pay = json!({"kind": "payCard", "status": "pending", "shop": "S", "total": "1 €"});
        app.add_card(&bot, pay.clone()).unwrap();
        assert!(!says(
            "Das hat nicht geklappt, der Shop meldet einen Fehler."
        ));
        assert!(says("Ich hab dir die Bestellung vorbereitet."));
        assert!(!says("Und hier noch der Wetterbericht."), "the second try");
        // Words the user wrote after the card get their answer.
        let (app, bot, _) = asked();
        app.add_card(&bot, pay).unwrap();
        user_says(&app, &bot, "Kommt das bis Samstag?");
        assert!(!app.text_after_pay_card(&bot, "Ja, am Freitag.", &[]));
    }

    #[test]
    fn a_text_about_a_page_that_is_gone_is_told_from_news() {
        for text in [
            "Ich konnte die Seite nach mehreren Versuchen nicht abrufen. Ich schaue weiter jede Minute nach.",
            "Die Testseite antwortet gerade mit Fehler 500, deshalb konnte ich den Preis nicht prüfen. Ich versuche es beim nächsten Mal wieder.",
            "Die Seite ist nicht erreichbar (HTTP 500).",
            "Das Prüf-Skript klappt nicht. Ich habe das Skript berichtigt.",
            "Der Server meldet einen Fehler, sobald er wieder da ist, melde ich mich.",
            "The page is not reachable, I'll try again.",
            // What Haiku and Sonnet wrote before they were told otherwise.
            "Den Preis der Kamera konnte ich gerade nicht prüfen, weil die Seite nicht erreichbar ist. Zuletzt lag er bei 399 €.",
            "Die Rust-Seite ist gerade nicht erreichbar (Serverfehler), deshalb kann ich nicht prüfen, ob es eine neue Version gibt. 🦀",
            "Ich konnte gerade nicht nachsehen, ob es eine neue Rust-Version gibt, weil die Seite nicht erreichbar ist. Zuletzt war 1.101.0 aktuell.",
            "Die Tisch-Seite ist gerade nicht erreichbar (Serverfehler), deshalb kann ich nicht prüfen, ob der Tisch wieder lieferbar ist. 🪑",
            "Ich konnte gerade nicht nachsehen, ob der Tisch wieder lieferbar ist, weil die Seite nicht erreichbar ist. Zuletzt war er nicht lieferbar.",
        ] {
            assert!(super::only_no_access(text), "{text}");
        }
        for text in [
            "",
            "Nichts Neues.",
            "Der Preis ist auf 349 € gefallen.",
            "Die Seite war kurz nicht erreichbar. Der Preis ist jetzt 349 €.",
            "Auf der Seite steht jetzt 73, das Skript ging nicht.",
            "Die Seite antwortete zuerst nicht. Version 1.102.0 ist da!",
            "Das Skript klappt nicht, aber der Tisch ist wieder lieferbar.",
            "Die S3 fällt heute aus, Grund ist eine Störung.",
            "Deine Anmeldung ist abgelaufen. Melde dich bitte neu an.",
            "Die Seite geht nicht. Soll ich woanders nachsehen?",
            "Der Server hat nur noch 500 Plätze frei.",
        ] {
            assert!(!super::only_no_access(text), "{text}");
        }
    }

    #[test]
    fn a_closing_text_without_news_keeps_quiet() {
        for text in [
            "",
            "(Keine Antwort.)",
            "STILL",
            "Nichts Neues.",
            "Alles ruhig, es gibt nichts zu tun.",
            "Das Wort „Sonderangebot“ steht nicht auf example.com. Deshalb schicke ich dir nichts.",
            "Keine neuen Mails seit gestern.",
            "No updates today.",
            "Es gibt keine neuen Mails und Termine.",
            "Keine neuen Mails, Termine oder Aufgaben.",
            "No new mails, events or tasks.",
            "Nichts Neues zum Paket.",
            "There is nothing new in your inbox today.",
            "Ich melde nichts.",
            "Nur Werbung, kein Hinweis nötig.",
            "Nichts Neues, deshalb schicke ich dir nichts",
            "Ich habe Postfach und Kalender geprüft, nichts Neues.",
            "Im Postfach und im Kalender gibt es nichts Neues. Turn beendet. 👍",
            "**Nichts zu tun** – alles ruhig.",
            "I checked your inbox. Nothing new, so I'm not sending you anything.",
            "Only newsletters, no notification needed.",
            "The word is not on the page. So I send you nothing.",
            "Ich habe das Postfach, den Kalender und die Aufgaben geprüft. Es gibt keine Neuigkeit, die du wissen musst, und keine offene Frist. Die Bedingung der Routine trifft heute nicht zu, deshalb beende ich den Turn ohne Text.",
        ] {
            assert!(super::keeps_quiet(text), "{text}");
        }
        for text in [
            "Der Preis ist auf 399 € gefallen. Sonst nichts Neues.",
            "Dein Paket kommt morgen zwischen 10 und 12 Uhr. Kein Handlungsbedarf.",
            "Die Telekom-Rechnung über 43 € ist heute fällig. Turn beendet.",
            "Der Preis ist gefallen und es gibt nichts Neues zum Paket.",
            "Im Postfach liegt eine Rechnung und es gibt nichts zu tun.",
            "Im Postfach und Kalender liegt eine Rechnung und es gibt nichts zu tun.",
            "Keine neuen Mails, Rechnung bezahlt.",
            "Nichts Neues, Regen.",
            "Your card was not accepted. Ending the turn.",
            "Nichts zu tun: Dein Flug geht um 9:30 ab Gate 12.",
            "Turn beendet, der Zug fährt heute nicht.",
            "Deine Bewerbung wurde nicht angenommen. Turn beendet.",
            "Ich habe drei Mails gelöscht. Nichts zu tun.",
            "Mit der Telekom ist alles geklärt. Keine weitere Nachricht nötig.",
            "Your package arrives tomorrow. No action needed.",
            "The price dropped to $399. Otherwise nothing new.",
            "The invoice for $43 is due today. Ending the turn.",
            "I checked it and the bill is due. Nothing to do.",
            "Ich konnte mich nicht im Postfach anmelden. Deshalb schicke ich dir nichts.",
            "Die Zahlung wurde nicht angenommen, deshalb beende ich den Turn.",
            "Keine neuen Mails, Stromausfall.",
            "Keine neuen Mails und Stromausfall.",
            "Keine neuen Mails, Hochwasser.",
            "Keine neuen Mails seit der Umstellung deines Kontos am Montag.",
            "Kein Handlungsbedarf trotz Kündigung deines Vertrags.",
            "Der Abgleich ist fehlgeschlagen. Nichts zu tun.",
            "Dein Antrag kam nicht an. Deshalb schicke ich dir nichts.",
            "Ich habe deine Karte gesperrt und die Mails geprüft. Nichts zu tun.",
            "I couldn't log in to your inbox, so I send you nothing.",
            "The payment failed. No action needed.",
            "Your order was not delivered. So I send you nothing.",
            "No new mails, power outage.",
            "No new mails since the server moved.",
            "Dein Paket ist da.",
            "Nichts Neues im Postfach, aber die Rechnung von gestern ist noch offen.",
            "Keine neuen Mails. Soll ich weiter danach schauen?",
            "Heute stehen drei Termine an: Zahnarzt um 9, Elternabend um 18 Uhr und danach das Essen mit Jana. Im Kalender gab es sonst keine Änderung seit gestern Abend, die Unterlagen für den Elternabend liegen in deinen Dateien.",
        ] {
            assert!(!super::keeps_quiet(text), "{text}");
        }
    }

    /// A second try that got only a part has that part to tell.
    #[test]
    fn a_second_try_is_dropped_only_when_it_brings_nothing() {
        for text in [
            "Ich konnte in diesem Lauf nichts abrufen.",
            "Ich habe es nochmal versucht, konnte den Kalender aber nicht abrufen.",
            "Mails und Kalender sind nicht abrufbar.",
        ] {
            assert!(super::only_refuses(text), "{text}");
        }
        for text in [
            "Heute 12 Grad und trocken. Den Kalender konnte ich nicht abrufen.",
            "Um 9 Uhr Zahnarzt, die Mails sind nicht abrufbar.",
            "Heute 12 Grad.",
        ] {
            assert!(!super::only_refuses(text), "{text}");
        }
    }

    #[test]
    fn only_a_background_turn_with_an_open_answer_has_news() {
        let app = crate::runner::test_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let add = |role: &str, card: Option<serde_json::Value>| {
            app.db
                .add_message(&bot, role, "x", card.as_ref(), false, None)
                .unwrap()
        };
        let news = |msg: &crate::db::Message, request: Option<i64>| {
            app.closing_is_news(&bot, msg, None, request, "Dein Paket ist da.")
        };
        let order = add("user", None);
        let go_on = |more: serde_json::Value| {
            let mut card = json!({ "continues": order.id });
            for (key, value) in more.as_object().unwrap() {
                card[key] = value.clone();
            }
            add("event", Some(card))
        };
        // Events of their own (a late approval, a payment), but not one that is only for the Orbi.
        assert!(news(&add("event", None), None));
        assert!(!news(
            &add("event", Some(json!({"mayBeSilent": true}))),
            None
        ));
        assert!(!news(
            &add("event", Some(json!({"finishCheck": "m1"}))),
            None
        ));
        // A continuation and the reminder of an open plan, as long as the request has no answer.
        let (plain, plan) = (go_on(json!({})), go_on(json!({"finishCheck": "m1"})));
        assert!(news(&plain, Some(order.id)) && news(&plan, Some(order.id)));
        let heard = go_on(json!({"textCheck": true, "answersUser": true, "checked": order.id}));
        app.db
            .add_request_message(&bot, "Erst das.", &[], order.id, "interim")
            .unwrap();
        assert!(news(&plain, Some(order.id)));
        assert!(!news(&heard, Some(order.id)), "the user got a bubble since");
        let last = app
            .db
            .add_request_message(&bot, "Fertig.", &[], order.id, "final")
            .unwrap();
        assert!(!news(&plain, Some(order.id)) && !news(&plan, Some(order.id)));
        // Words heard after that answer want one of their own.
        let heard = go_on(json!({"textCheck": true, "answersUser": true, "checked": last.id}));
        assert!(news(&heard, Some(order.id)));
        // A routine that said something has reported.
        let routine = add("routine", None);
        assert!(news(&routine, Some(routine.id)));
        app.db
            .add_request_message(&bot, "Post ist da.", &[], routine.id, "interim")
            .unwrap();
        assert!(!news(&routine, Some(routine.id)));
        // A check-in and work for another Orbi keep their text.
        let checkin = add("checkin", None);
        assert!(!news(&checkin, Some(checkin.id)));
        let later = add("event", Some(json!({"continues": checkin.id})));
        assert!(!news(&later, Some(checkin.id)));
        assert!(!news(&add("peer", None), None));
    }

    /// B092: "Zwischenstand, nur intern: …" was the final answer of an order, although the message
    /// that had cut it off still waited for two Orbis.
    #[test]
    fn an_order_goes_on_while_the_message_that_took_it_over_waits() {
        // The first Orbi may also answer while the user writes, before "Alles klar.".
        for answered_first in [false, true] {
            order_taken_over(answered_first);
        }
    }

    fn order_taken_over(answered_first: bool) {
        let (app, bot, order) = asked();
        let bea = app
            .db
            .create_bot("Bea", None, "claude", None, None, false)
            .id;
        let ask = |turn: i64, key: &str| {
            let new = crate::db::NewDelegation {
                from_bot: &bot,
                to_bot: &bea,
                origin: None,
                parent_id: None,
                root_id: None,
                depth: 1,
                brief: key,
                idempotency_key: key,
                turn_id: turn,
                deadline: None,
                say: None,
                join: false,
            };
            app.db.create_delegation(&new).unwrap().0.id
        };
        let answer = |id: i64| {
            app.db
                .move_delegation(id, &["queued"], "answered", Some("Da."))
                .unwrap();
            let reply = app
                .db
                .deliver_delegation(id, Some("Da."))
                .unwrap()
                .flatten();
            app.db.message(reply.unwrap()).unwrap()
        };
        let news = |reply: &crate::db::Message, request: i64| {
            app.closing_is_news(
                &bot,
                reply,
                None,
                Some(request),
                "Es fehlen noch die Jacken.",
            )
        };
        let sights = ask(order, "Orte");
        let later = user_says(&app, &bot, "Jacke für ein Kind");
        app.db.link_cut_order(later, order);
        let early = answered_first.then(|| answer(sights));
        let jackets = ask(later, "Jacke");
        app.db
            .add_request_message(&bot, "Alles klar.", &[], later, "final")
            .unwrap();
        // The first answer: its order has no result yet, and the jackets are still missing.
        let reply = early.unwrap_or_else(|| answer(sights));
        assert!(!news(&reply, order));
        // An order of its own in between is not kept back by them.
        let other = user_says(&app, &bot, "Etwas anderes");
        let reply = answer(ask(other, "Anderes"));
        assert!(news(&reply, other));
        // The last answer: "Alles klar." came before the result, so this text is it.
        let reply = answer(jackets);
        assert!(!app.goes_on_in_later_order(&bot, order));
        assert!(news(&reply, later));
        app.db
            .add_request_message(&bot, "Der Plan steht.", &[], later, "final")
            .unwrap();
        assert!(!news(&reply, later));
    }

    /// Live test A086: the answer took the place of "Ich schau im Fahrplan nach …" and so stood
    /// above the handoff it had waited for.
    #[test]
    fn a_result_after_a_handoff_never_stands_above_it() {
        let app = crate::runner::test_app();
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let start = "Ich nehm an, du meinst morgen nach dem Lasertag in Troisdorf. Ich schau im Fahrplan nach der letzten Fahrt nach Bonn.";
        let answer = "Der Bus 551 bringt dich morgen nach dem Lasertag bis 23:32 Uhr jede halbe Stunde direkt von Troisdorf Bahnhof nach Bonn Hbf, immer um :02 und :32. Die Fahrt dauert 48 Minuten, um 20 Uhr nach dem Special passt also der um 20:32 gut. Laut Fahrplan fährt der 551 nachts auch noch um 1:32, 2:32 und 3:32 Uhr. Ich bin davon ausgegangen, dass du den Lasertag morgen meinst.";
        let say = |text: &str, request| {
            app.db
                .add_request_message(&bot, text, &[], request, "interim")
                .unwrap()
                .id
        };
        let interim = say(start, 7);
        assert_eq!(app.early_answer(&bot, 7, answer), Some(interim));
        let add = |role: &str| {
            app.db
                .add_message(&bot, role, "Frag Mia", None, false, Some("done"))
                .unwrap()
        };
        add("sent");
        assert_eq!(app.early_answer(&bot, 7, answer), None);
        // The whole answer said too early stays one bubble.
        let whole = say(answer, 8);
        add("sent");
        assert_eq!(app.early_answer(&bot, 8, answer), Some(whole));
    }
}
