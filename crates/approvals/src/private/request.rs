//! When the user's words are a plain request to read login details or to show them. The other way
//! round than for other data: every word of the sentence has to be known here. "Welche App braucht
//! eine .env?", "die .env bleibt zu" and whatever else names the file ask with a card.

use super::super::said;
use super::{logins, refusal};

/// Words that say nothing about what is asked for.
const FILLERS: &[&str] = &[
    "bitte", "mal", "doch", "kurz", "jetzt", "einfach", "eben", "nochmal", "gleich", "zuerst",
    "erstmal", "ok", "okay", "hey", "hi", "hallo", "danke", "orbi", "please", "now", "just",
    "again", "first", "thanks", "pls",
];
const ARTICLES: &[&str] = &[
    "die",
    "der",
    "den",
    "das",
    "dem",
    "diese",
    "dieser",
    "diesem",
    "meine",
    "meiner",
    "meinen",
    "mein",
    "meinem",
    "unsere",
    "unserer",
    "unseren",
    "ganze",
    "ganzen",
    "komplette",
    "kompletten",
    "gesamte",
    "gesamten",
    "aktuelle",
    "aktuellen",
    "privaten",
    "geheimen",
    "datei",
    "the",
    "my",
    "our",
    "this",
    "whole",
    "entire",
    "full",
    "current",
    "private",
    "file",
];
/// "Zeig mir", "schau dir … an"
const PERSONS: &[&str] = &["mir", "uns", "dir", "me", "us"];
const READ: &[&str] = &[
    "lies", "lese", "les", "zeig", "zeige", "öffne", "read", "show", "open", "print", "display",
    "view", "cat",
];
/// These need an "in" or "an" beside the file.
const LOOK: &[&str] = &["schau", "schaue", "guck", "gucke", "sieh", "look"];
const READ_LATER: &[&str] = &[
    "zeigen", "anzeigen", "lesen", "vorlesen", "auslesen", "öffnen", "ausgeben",
];
const LOOK_LATER: &[&str] = &["schauen", "gucken", "reinschauen", "reingucken", "sehen"];
const INTO: &[&str] = &["in", "into", "inside", "at"];
/// The end of a verb: "lies … vor", "schau … an".
const ENDS: &[&str] = &["vor", "an", "aus", "durch", "rein", "hinein", "out"];
const CONTENT: &[&str] = &[
    "inhalt",
    "inhalte",
    "werte",
    "variablen",
    "content",
    "contents",
    "values",
    "variables",
];
const PLACES: &[&str] = &[
    "projekt",
    "projektordner",
    "ordner",
    "repo",
    "repository",
    "project",
    "folder",
];
/// How the rest of the sentence may go on: with what to look for or what to do next.
const GOES_ON: &[&str] = &[
    "und", "and", "dann", "then", "danach", "was", "welche", "welcher", "welches", "welchen",
    "what", "which",
];
/// Words that put a request off or limit it, in the rest of its sentence.
const LIMITS: &[&str] = &[
    "wenn", "falls", "sobald", "sofern", "nur", "bevor", "ehe", "aber", "außer", "bis", "zwar",
    "but", "if", "when", "once", "only", "unless", "until", "till", "before", "after", "except",
];
/// Words that take it back, there and in a later sentence.
const TAKES_BACK: &[&str] = &[
    "nein",
    "nee",
    "nö",
    "stopp",
    "stop",
    "halt",
    "warte",
    "moment",
    "quatsch",
    "erst",
    "vorher",
    "zuvor",
    "später",
    "morgen",
    "lieber",
    "doch",
    "vergiss",
    "lass",
    "frag",
    "frage",
    "fragst",
    "no",
    "wait",
    "ask",
    "cancel",
    "forget",
    "instead",
    "rather",
    "later",
    "tomorrow",
    "nevermind",
    "beforehand",
    "meinte",
    "meant",
];
/// What a later sentence starts with that does.
const STARTS_BACK: &[&str] = &[
    "aber",
    "nur",
    "außer",
    "allerdings",
    "wobei",
    "but",
    "only",
    "except",
    "unless",
];

/// Whether `message` asks to read or to show the login details `key`.
pub(super) fn asks(message: &str, key: &str) -> bool {
    let sentences = sentences(message);
    let mut quoted = false;
    let mut asked = false;
    for (sentence, end) in &sentences {
        let words: Vec<&str> = sentence.split(' ').collect();
        let word = |word: &str| {
            word.trim_matches(|ch: char| !ch.is_alphanumeric())
                .to_string()
        };
        // Behind the request any "no" takes it back, but one to changing something: better one
        // card too many.
        let back = |one: &&str| {
            let one = word(one).replace('\'', "");
            TAKES_BACK.contains(&one.as_str())
                || refusal::NOT.contains(&one.as_str())
                    && !refusal::is_about_a_change(sentence)
                    && !reports(&words)
        };
        if asked && (STARTS_BACK.contains(&word(words[0]).as_str()) || words.iter().any(back)) {
            return false;
        }
        asked |= !quoted && request(sentence, *end, key);
        // What stands behind "In der Mail steht:" is not what the user asks for.
        quoted |= *end == ':';
    }
    asked
}

/// What a fault is reported about.
const THINGS: &[&str] = &[
    "server",
    "app",
    "anwendung",
    "programm",
    "dienst",
    "service",
    "build",
    "test",
    "tests",
    "datenbank",
    "database",
    "login",
    "docker",
    "container",
    "seite",
    "website",
    "webseite",
    "backend",
    "frontend",
    "bot",
    "projekt",
    "project",
    "skript",
    "script",
    "api",
    "verbindung",
    "connection",
    "deploy",
    "deployment",
    "port",
    "schlüssel",
    "key",
    "wert",
    "fehler",
    "variable",
    "url",
];
/// What it does or does not do.
const RUNS: &[&str] = &[
    "geht",
    "startet",
    "läuft",
    "lädt",
    "funktioniert",
    "stimmt",
    "baut",
    "work",
    "works",
    "start",
    "starts",
    "run",
    "runs",
    "load",
    "loads",
    "connect",
    "connects",
];
/// What the user does not know himself.
const KNOWS: &[&str] = &[
    "verstehe",
    "finde",
    "kenne",
    "sehe",
    "weiß",
    "know",
    "find",
    "understand",
    "see",
];

/// Whether a sentence only reports a fault ("der Server startet nicht") or what the user does not
/// know ("ich verstehe den Port nicht"). Every word of it has to be known here: any other "no"
/// may take a request back.
fn reports(words: &[&str]) -> bool {
    let words: Vec<String> = words
        .iter()
        .map(|word| word.replace('\'', ""))
        .filter(|word| !word.is_empty())
        .collect();
    let all = |known: &[&[&str]]| {
        words.iter().all(|word| {
            let word = word.as_str();
            refusal::NOT.contains(&word)
                || ARTICLES.contains(&word)
                || THINGS.contains(&word)
                || known.iter().any(|list| list.contains(&word))
        })
    };
    let has = |known: &[&str]| words.iter().any(|word| known.contains(&word.as_str()));
    let ein = ["ein", "eine", "a", "an"];
    let more = [
        "mehr", "leider", "gerade", "grad", "noch", "immer", "so", "richtig", "anymore", "any",
        "more", "does", "do", "is",
    ];
    // "Do not load the key." is an order.
    if words
        .first()
        .is_some_and(|word| word == "do" || word == "dont")
    {
        return false;
    }
    let own = words
        .first()
        .is_some_and(|word| word == "ich" || word == "i");
    has(THINGS)
        && if own {
            has(KNOWS) && all(&[&["ich", "i"], KNOWS, &more, &ein])
        } else {
            has(RUNS) && all(&[RUNS, &more, &ein])
        }
}

/// The sentences of a message in lower case, with the character each ends with.
fn sentences(message: &str) -> Vec<(String, char)> {
    let mut out = Vec::new();
    let mut add = |text: &str, end: char| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push((text, end));
        }
    };
    let text = said::own_lines(message).to_lowercase().replace('’', "'");
    for line in text.lines() {
        let line = line.trim();
        let mut from = 0;
        for (at, ch) in line.char_indices() {
            let last = line[at + ch.len_utf8()..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace);
            if last && ".!?:;".contains(ch) {
                add(&line[from..at], ch);
                from = at + ch.len_utf8();
            }
        }
        add(&line[from..], '\n');
    }
    out
}

/// Whether one sentence is the request.
fn request(sentence: &str, end: char, key: &str) -> bool {
    let mut parts: Vec<&str> = sentence.split(", ").collect();
    // "Hey, zeig mir …"
    while parts.len() > 1 && parts[0].split(' ').all(|word| FILLERS.contains(&word)) {
        parts.remove(0);
    }
    let whole = parts.join(", ");
    let cut = [", ", " und ", " and ", " dann ", " then "]
        .iter()
        .filter_map(|mark| whole.find(mark))
        .min()
        .unwrap_or(whole.len());
    let (head, mut rest) = whole.split_at(cut);
    // "…, der Port stimmt nicht" says why.
    if rest.strip_prefix(", ").is_some_and(|rest| {
        rest.split(", ")
            .all(|part| reports(&part.split(' ').collect::<Vec<_>>()))
    }) {
        rest = "";
    }
    let mut rest = rest.split([' ', ',']).filter(|word| !word.is_empty());
    if rest
        .find(|word| !FILLERS.contains(word))
        .is_some_and(|word| !GOES_ON.contains(&word))
        || rest.any(|word| LIMITS.contains(&word) || TAKES_BACK.contains(&word))
    {
        return false;
    }
    let all: Vec<&str> = head.split(' ').map(bare).collect();
    let words: Vec<&str> = all
        .iter()
        .copied()
        .filter(|word| !FILLERS.contains(word))
        .collect();
    let polite = words.len() < all.len();
    order(&words, key) && end != '?' || question(&words, polite, key)
}

/// A file name without the quotes around it. In any other word a quote stays: "Er schreibt „lies"
/// is not known.
fn bare(word: &str) -> &str {
    let inside = word.trim_matches(['"', '\'', '`', '„', '“', '”', '«', '»', '‚', '‘']);
    if inside.contains(['.', '/']) {
        inside
    } else {
        word
    }
}

fn skip<'a, 'b>(words: &'a [&'b str], known: &[&str]) -> &'a [&'b str] {
    let count = words.iter().take_while(|word| known.contains(word)).count();
    &words[count..]
}

/// "Zeig mir die .env", "schau in die .env", "read my .env file"
fn order(words: &[&str], key: &str) -> bool {
    let Some((verb, rest)) = words.split_first() else {
        return false;
    };
    let rest = skip(rest, PERSONS);
    // "Gib mir den Inhalt der .env": only with a word for the content, "gib" alone says too much.
    let gives = *verb == "gib"
        && skip(rest, ARTICLES)
            .first()
            .is_some_and(|word| CONTENT.contains(word));
    if READ.contains(verb) || gives {
        return target(rest, key).is_some_and(|rest| skip(rest, ENDS).is_empty());
    }
    if !LOOK.contains(verb) {
        return false;
    }
    let into = skip(rest, INTO);
    target(into, key)
        .is_some_and(|end| skip(end, ENDS).is_empty() && (into.len() < rest.len() || end == ["an"]))
}

/// "Was steht in der .env?", "welcher Port steht in der .env?", "kannst du mir die .env zeigen?"
fn question(words: &[&str], polite: bool, key: &str) -> bool {
    let stands = |words: &[&str]| {
        let known = [
            "steht", "stehen", "ist", "sind", "is", "are", "alles", "denn", "genau", "so",
        ];
        let rest = skip(words, &known);
        rest.len() < words.len()
            && rest.split_first().is_some_and(|(word, rest)| {
                *word == "in"
                    && target(rest, key)
                        .is_some_and(|rest| skip(rest, &["drin", "drinnen"]).is_empty())
            })
    };
    match words {
        ["what's" | "whats", rest @ ..] => {
            rest.first() == Some(&"in") && target(&rest[1..], key).is_some_and(<[&str]>::is_empty)
        }
        ["was" | "what", rest @ ..] => stands(rest),
        [
            "welche" | "welcher" | "welches" | "welchen" | "which",
            what,
            rest @ ..,
        ] => what.chars().all(char::is_alphanumeric) && stands(rest),
        ["kannst" | "könntest" | "würdest", "du", rest @ .., verb] => {
            let to = skip(rest, PERSONS);
            let into = skip(to, INTO);
            // "Kannst du die .env lesen?" may ask whether it can.
            (polite || to.len() < rest.len())
                && target(into, key).is_some_and(<[&str]>::is_empty)
                && if into.len() < to.len() {
                    LOOK_LATER.contains(verb)
                } else {
                    READ_LATER.contains(verb)
                }
        }
        ["can" | "could" | "would", "you", rest @ ..] => {
            (polite || rest.get(1).is_some_and(|word| PERSONS.contains(word))) && order(rest, key)
        }
        _ => false,
    }
}

/// The words behind the login details, when `words` start with them and with nothing unknown.
fn target<'a, 'b>(words: &'a [&'b str], key: &str) -> Option<&'a [&'b str]> {
    let mut rest = skip(words, ARTICLES);
    let content = skip(rest, CONTENT);
    if content.len() < rest.len() {
        rest = skip(content, &["von", "aus", "in", "of", "from"]);
        rest = skip(rest, ARTICLES);
    }
    let long = (1..=rest.len().min(3))
        .rev()
        .find(|long| logins::is_named(&rest[..*long].join(" "), key))?;
    let rest = skip(&rest[long..], &["datei", "file"]);
    // "… im Projekt", "… aus ~/Projekte/app"
    let place = skip(rest, &["im", "in", "aus", "vom", "von", "from", "of"]);
    if place.len() == rest.len() {
        return Some(rest);
    }
    let named = skip(place, ARTICLES);
    match named.split_first() {
        Some((word, behind)) if PLACES.contains(word) || word.contains('/') => Some(behind),
        // "Lies die .env aus": no place at all, but the end of the verb.
        None => Some(rest),
        _ => None,
    }
}
