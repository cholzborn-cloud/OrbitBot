//! When the user's words forbid a look at private data instead of asking for it: "starte die App,
//! ohne die .env zu lesen", "Finger weg von meinen Kontakten". A "no" anywhere in the message that is
//! about reading them takes back every permission in it. In doubt it does: then there is a card.

use super::super::{names_word, normalize_said, said};
use super::logins;

/// Words that turn a clause around, also in the middle of "lies … nicht".
pub(super) const NOT: &[&str] = &[
    "nicht",
    "nich",
    "nie",
    "niemals",
    "kein",
    "keine",
    "keinen",
    "keinem",
    "keiner",
    "keines",
    "keinesfalls",
    "keineswegs",
    "nichts",
    "nix",
    "not",
    "no",
    "none",
    "nothing",
    "never",
    "neither",
    "nor",
    "cannot",
    "dont",
    "doesnt",
    "didnt",
    "cant",
    "couldnt",
    "shouldnt",
    "mustnt",
    "wont",
    "wouldnt",
    "isnt",
    "arent",
];

/// Words that leave out what stands behind them.
const WITHOUT: &[&str] = &[
    "ohne",
    "weder",
    "statt",
    "anstatt",
    "anstelle",
    "außer",
    "ausser",
    "without",
    "except",
    "excluding",
    "ignorier",
    "ignoriere",
    "ignoriert",
    "ignorieren",
    "ignore",
    "ignoring",
    "vermeid",
    "vermeide",
    "vermeiden",
    "avoid",
    "avoiding",
    "meide",
    "überspring",
    "überspringe",
    "überspringen",
    "skip",
    "skipping",
    "verzichte",
    "verzichten",
    "vergiss",
    "forget",
    "refrain",
    "unterlass",
    "unterlasse",
    "stop",
    "stopp",
];

/// Said about something, before it or after it.
const HANDS_OFF: &[&str] = &[
    "tabu",
    "verboten",
    "untersagt",
    "forbidden",
    "prohibited",
    "off limits",
    "off-limits",
    "finger weg",
    "hände weg",
    "bleib weg",
    "hands off",
    "keep away",
    "stay away",
    "keep out",
    "in ruhe",
    "alone",
    "hör auf",
    "instead of",
    "frag mich",
    "frage mich",
    "frag vorher",
    "frag erst",
    "ask me",
    "ask first",
    "erlaubnis",
    "permission",
    "darfst du erst",
    "bis auf",
    "nur wenn",
    "nur falls",
    "erst wenn",
    "only if",
    "only when",
    "dich nichts an",
    "none of your business",
];

/// To look at something, as an order or as what is not to be done. No "gelesen": that tells.
const LOOKS: &[&str] = &[
    "lies",
    "liest",
    "les",
    "lese",
    "lesen",
    "auslesen",
    "auszulesen",
    "einlesen",
    "einzulesen",
    "vorlesen",
    "vorzulesen",
    "durchlesen",
    "schau",
    "schaue",
    "schaust",
    "schauen",
    "anschauen",
    "anzuschauen",
    "reinschauen",
    "reinzuschauen",
    "hineinschauen",
    "nachschauen",
    "guck",
    "gucke",
    "guckst",
    "gucken",
    "angucken",
    "anzugucken",
    "reingucken",
    "reinzugucken",
    "ansehen",
    "anzusehen",
    "einsehen",
    "einzusehen",
    "sieh",
    "siehst",
    "öffne",
    "öffnest",
    "öffnen",
    "zeig",
    "zeige",
    "zeigst",
    "zeigen",
    "anzeigen",
    "anzuzeigen",
    "ausgeben",
    "auszugeben",
    "ausgabe",
    "kopier",
    "kopiere",
    "kopierst",
    "kopieren",
    "inhalt",
    "inhalte",
    "wert",
    "werte",
    "read",
    "reading",
    "look",
    "looking",
    "open",
    "opening",
    "view",
    "viewing",
    "peek",
    "print",
    "printing",
    "show",
    "showing",
    "display",
    "cat",
    "copy",
    "copying",
    "content",
    "contents",
    "value",
    "values",
];

/// The same without looking: only together with the data itself.
const TOUCHES: &[&str] = &[
    "anfassen",
    "anzufassen",
    "fass",
    "fasse",
    "anrühren",
    "anzurühren",
    "rühr",
    "rühre",
    "berühr",
    "berühre",
    "berühren",
    "nutz",
    "nutze",
    "nutzen",
    "benutz",
    "benutze",
    "benutzen",
    "verwende",
    "verwenden",
    "zugreifen",
    "zuzugreifen",
    "greif",
    "touch",
    "touching",
    "use",
    "using",
    "access",
    "accessing",
];

/// To change or to pass on. A "no" to that is none to a look.
const CHANGES: &[&str] = &[
    "änder",
    "ändere",
    "antworte",
    "antworten",
    "beantworte",
    "beantworten",
    "reply",
    "respond",
    "answer",
    "ändern",
    "änderst",
    "verändere",
    "verändern",
    "zu ändern",
    "lösch",
    "lösche",
    "löschen",
    "überschreib",
    "überschreibe",
    "überschreiben",
    "bearbeite",
    "bearbeiten",
    "commit",
    "committe",
    "committen",
    "push",
    "pushe",
    "pushen",
    "schreib",
    "schreibe",
    "schreiben",
    "schick",
    "schicke",
    "schicken",
    "sende",
    "senden",
    "teile",
    "teilen",
    "hochladen",
    "change",
    "changing",
    "modify",
    "modifying",
    "edit",
    "editing",
    "delete",
    "deleting",
    "overwrite",
    "overwriting",
    "write",
    "share",
    "upload",
    "send",
    "sending",
    "remove",
    "removing",
];

pub(super) fn is_about_a_change(sentence: &str) -> bool {
    has(sentence, CHANGES)
}

/// What a thing does or does not do: "die .env wird nicht geladen".
const STATES: &[&str] = &[
    "geladen",
    "gefunden",
    "geht",
    "funktioniert",
    "startet",
    "läuft",
    "lädt",
    "stimmt",
    "existiert",
    "erkannt",
    "works",
    "working",
    "loads",
    "loaded",
    "found",
    "exist",
    "exists",
    "starts",
    "recognized",
];

/// Whether `clause` has one of `words`, as a whole word or as words in a row.
fn has(clause: &str, words: &[&str]) -> bool {
    first(clause, words).is_some()
}

fn first(clause: &str, words: &[&str]) -> Option<usize> {
    words
        .iter()
        .filter_map(|word| {
            clause.match_indices(word).map(|(at, _)| at).find(|at| {
                let edge =
                    |ch: Option<char>| ch.is_none_or(|ch| !(ch.is_alphanumeric() || ch == '_'));
                // `.env.no` and `cat.txt` are names.
                let name = |ch: Option<char>| ch.is_some_and(|ch| ch == '.' || ch == '/');
                let before = clause[..*at].chars().next_back();
                let mut after = clause[at + word.len()..].chars();
                let next = after.next();
                edge(before)
                    && !name(before)
                    && edge(next)
                    && !(name(next) && after.next().is_some_and(char::is_alphanumeric))
            })
        })
        .min()
}

/// The lines of a message, each normalized. A heading ("Auf keinen Fall:") and its list are one.
fn lines(message: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut heading = false;
    for line in said::own_lines(message).lines() {
        let text = normalize_said(line);
        if text.is_empty() {
            continue;
        }
        let item = text.starts_with(['-', '*', '•', '–'])
            || text.starts_with(|ch: char| ch.is_ascii_digit());
        match lines.last_mut() {
            Some(last) if heading && item => {
                last.push(' ');
                last.push_str(&text);
            }
            _ => {
                heading = text.ends_with(':');
                lines.push(text);
            }
        }
    }
    lines
}

fn clauses(line: &str) -> Vec<String> {
    line.replace(". ", "\n")
        .replace(" warum ", "\n")
        .replace(" why ", "\n")
        .split(['\n', ',', ';', '!', '?'])
        .map(|clause| clause.trim().trim_end_matches('.').to_string())
        .filter(|clause| !clause.is_empty())
        .flat_map(|clause| {
            // "Lies die .env und ändere nichts": the "no" belongs to the second half only.
            let half = [" und ", " aber ", " and ", " but "]
                .iter()
                .filter_map(|word| clause.rfind(word))
                .max()
                .filter(|at| {
                    let rest = &clause[*at..];
                    has(rest, NOT) && has(rest, CHANGES) && !has(rest, LOOKS)
                });
            match half {
                Some(at) => vec![clause[..at].to_string(), clause[at + 1..].to_string()],
                None => vec![clause],
            }
        })
        .collect()
}

/// "Vergiss nicht" and "nicht nur" ask for something.
fn plain(line: &str) -> String {
    let mut line = line.to_string();
    for (from, to) in [
        ("vergiss nicht", ""),
        ("nicht vergessen", ""),
        ("dont forget", ""),
        ("do not forget", ""),
        ("nicht nur", "auch"),
        ("not only", "also"),
        ("kein problem", ""),
        ("no problem", ""),
    ] {
        line = line.replace(from, to);
    }
    line
}

/// Whether a clause says no to something, and is not only what the user cannot do himself or what
/// does not work.
fn says_no(clause: &str) -> bool {
    if has(clause, WITHOUT) || has(clause, HANDS_OFF) {
        return true;
    }
    // "Wieso liest du die .env?" is no order.
    let start = clause.split(' ').next().unwrap_or_default();
    if ["warum", "wieso", "weshalb", "wozu", "why"].contains(&start) && has(clause, &["du", "you"])
    {
        return true;
    }
    if !has(clause, NOT) {
        return false;
    }
    let own = has(clause, &["ich", "i"])
        && has(
            clause,
            &[
                "kann",
                "konnte",
                "finde",
                "find",
                "sehe",
                "see",
                "verstehe",
                "understand",
                "weiß",
                "know",
                "schaffe",
                "kriege",
                "bekomme",
                "cant",
                "cannot",
                "couldnt",
                "habe",
                "hab",
                "have",
            ],
        )
        && !has(
            clause,
            &[
                "will", "möchte", "want", "erlaube", "zulassen", "allow", "du", "you",
            ],
        );
    let state = has(clause, STATES) && !has(clause, LOOKS);
    !(own || state)
}

/// Whether the clause is what an earlier "no" was about: "ich will nicht, dass du …", "vermeide es,
/// … zu lesen".
fn goes_on(clause: &str) -> bool {
    let start = clause.split(' ').next().unwrap_or_default();
    [
        "dass", "das", "that", "to", "und", "and", "oder", "or", "auch", "also", "noch",
    ]
    .contains(&start)
        || has(clause, &["zu"])
        || clause
            .split(' ')
            .any(|word| LOOKS.contains(&word) && word.contains("zu") && !word.starts_with("zu"))
}

/// Whether the message forbids a look at the data of the store `key`, named by one of `things`.
pub(super) fn forbids(message: &str, key: &str, things: &[&str]) -> bool {
    let login = logins::is_key(key);
    let lines = lines(message);
    // "Darfst du sie lesen? Nein!"
    let last = lines.last().and_then(|line| clauses(line).pop());
    if last.is_some_and(|last| ["nein", "no", "nope", "nö"].contains(&last.as_str())) {
        return true;
    }
    lines.iter().any(|line| {
        // A "no" whose object comes in a later clause: "nie, wirklich nie, die .env lesen", "do
        // not, under any circumstances, open …".
        let (mut no, mut open) = (false, false);
        clauses(&plain(line)).iter().any(|clause| {
            let here = says_no(clause);
            let counts = here || no && (open || goes_on(clause) || no_verb(clause));
            let bare = !has(clause, LOOKS) && !names(clause, things, login);
            open = no && open
                || ["do not", "dont", "never", "nie", "niemals", "keinen fall"]
                    .iter()
                    .any(|end| clause.ends_with(end));
            no = if here {
                bare && !has(clause, CHANGES) && !has(clause, STATES)
            } else {
                no && bare
            };
            counts && about(clause, things, login, here)
        })
    })
}

fn no_verb(clause: &str) -> bool {
    // An order starts with its verb: "auf keinen Fall, lies lieber die .env" asks.
    let start = clause.split(' ').next().unwrap_or_default();
    !has(start, LOOKS)
}

fn names(clause: &str, things: &[&str], login: bool) -> bool {
    if login {
        logins::names(clause, things)
    } else {
        things.iter().any(|thing| names_word(clause, thing))
    }
}

/// Whether the "no" of a clause is about looking at `things`.
fn about(clause: &str, things: &[&str], login: bool, here: bool) -> bool {
    let named = names(clause, things, login);
    let looks = has(clause, LOOKS);
    if has(clause, CHANGES) && !looks {
        return false;
    }
    if login {
        // "Lies nicht die README.md" is about another file.
        let other = clause
            .split(' ')
            .any(|word| word.trim_matches(['.', ':', ')', '(']).contains(['.', '/']));
        return named || looks && here && !other;
    }
    if !named {
        return false;
    }
    let thing = things
        .iter()
        .filter(|thing| names_word(clause, thing))
        .filter_map(|thing| clause.find(thing))
        .min()
        .unwrap_or_default();
    let no = [NOT, WITHOUT, HANDS_OFF]
        .iter()
        .filter_map(|words| first(clause, words))
        .min();
    match no {
        // The "no" of the clause before.
        None => true,
        Some(no) if no < thing => true,
        // "Zeig mir die Termine, die ich nicht abgesagt habe" tells, "die Kontakte nicht lesen" forbids.
        Some(no) => {
            has(clause, HANDS_OFF)
                || has(&clause[no..], LOOKS)
                || has(&clause[no..], TOUCHES)
                || has(
                    clause,
                    &[
                        "darfst", "sollst", "sollen", "dürfen", "may", "must", "should", "do",
                    ],
                )
                || clause[no..].split(' ').count() == 1
                    && LOOKS.contains(&clause.split(' ').next().unwrap_or_default())
        }
    }
}
