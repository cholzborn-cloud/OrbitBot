//! When the user wants to be asked before anything happens: "frag mich vorher", "erst nach meiner
//! Freigabe", "zeig mir vorher", "nicht ohne zu fragen", "wait for my ok". Such an order names what
//! to do, but it is no yes to it. Not meant: "du musst nicht fragen", "frag mich nach dem Datum",
//! "frag Mira vorher".

use super::{RiskReason, normalize_said, said, said_reason};

const NOT: &[&str] = &[
    "nicht",
    "nich",
    "nie",
    "niemals",
    "kein",
    "keine",
    "keinen",
    "keiner",
    "keinerlei",
    "nichts",
    "nix",
    "ohne",
    "unnötig",
    "überflüssig",
    "not",
    "no",
    "never",
    "dont",
    "cannot",
    "neednt",
    "nothing",
    "without",
    "stop",
    "stopp",
    "nobody",
    "wont",
    "doesnt",
    "unnecessary",
];

const NOTHING: &[&str] = &[
    "nicht", "nie", "niemals", "kein", "keine", "keinen", "nichts", "nix", "not", "never", "dont",
    "nothing", "no",
];

/// A yes the user still has to give.
const YES: &[&str] = &[
    "freigabe",
    "freigaben",
    "genehmigung",
    "erlaubnis",
    "ok",
    "okay",
    "okey",
    "zustimmung",
    "einverständnis",
    "bestätigung",
    "go",
    "ja",
    "segen",
    "zeichen",
    "signal",
    "rückmeldung",
    "antwort",
    "kommando",
    "rückfrage",
    "rücksprache",
    "nachfrage",
    "approval",
    "permission",
    "confirmation",
    "consent",
    "go-ahead",
    "goahead",
    "sign-off",
    "signoff",
    "yes",
    "reply",
    "answer",
    "licht",
    "light",
    "absprache",
];

/// The same, clear also without "mein".
const CLEAR_YES: &[&str] = &[
    "freigabe",
    "freigaben",
    "genehmigung",
    "erlaubnis",
    "zustimmung",
    "einverständnis",
    "bestätigung",
    "rückfrage",
    "rücksprache",
    "nachfrage",
    "approval",
    "permission",
    "confirmation",
    "consent",
    "go-ahead",
    "sign-off",
    "ok",
    "okay",
    "absprache",
];

const MINE: &[&str] = &[
    "mein", "meine", "meiner", "meinem", "meinen", "my", "unser", "unsere", "unserer", "unserem",
    "our",
];

const ME: &[&str] = &["mich", "mir", "uns", "me", "us"];

const ASK: &[&str] = &[
    "frag",
    "frage",
    "fragst",
    "fragen",
    "fragt",
    "nachfragen",
    "nachzufragen",
    "rückfragen",
    "rückzufragen",
    "ask",
    "asking",
    "asks",
    "check",
    "checking",
    "confirm",
    "consult",
    "double-check",
];

const BEFORE: &[&str] = &[
    "vorher",
    "zuvor",
    "erst",
    "zuerst",
    "vorab",
    "davor",
    "first",
    "beforehand",
];

/// Around "frag" when nobody else is asked and nothing else is asked for.
const FILLERS: &[&str] = &[
    "bitte",
    "aber",
    "immer",
    "nochmal",
    "nochmals",
    "noch",
    "einmal",
    "mal",
    "kurz",
    "lieber",
    "unbedingt",
    "jedes",
    "jedesmal",
    "auf",
    "jeden",
    "fall",
    "doch",
    "da",
    "dafür",
    "dazu",
    "dort",
    "trotzdem",
    "nach",
    "um",
    "stets",
    "also",
    "und",
    "du",
    "sollst",
    "musst",
    "möchtest",
    "zur",
    "sicherheit",
    "vor",
    "dem",
    "senden",
    "schicken",
    "löschen",
    "abschicken",
    "please",
    "but",
    "always",
    "again",
    "just",
    "to",
    "and",
    "every",
    "time",
    "each",
    "do",
    "you",
    "must",
    "should",
    "have",
    "need",
    "make",
    "sure",
    "then",
    "wichtig",
    "dann",
    "hier",
    "diesmal",
    "jetzt",
    "for",
    "sag",
    "sage",
    "sagen",
    "gib",
    "geben",
    "bescheid",
];

/// What the user does with something before saying yes to it.
const LOOKS: &[&str] = &[
    "sehen",
    "ansehen",
    "anschauen",
    "schauen",
    "drüberschauen",
    "draufschauen",
    "lesen",
    "durchlesen",
    "drüberlesen",
    "gegenlesen",
    "prüfen",
    "gegenprüfen",
    "kontrollieren",
    "see",
    "review",
    "check",
    "read",
    "look",
    "approve",
];

const AGREES: &[&str] = &[
    "freigeben",
    "freigebe",
    "freigegeben",
    "zustimme",
    "zustimmen",
    "zugestimmt",
    "bestätige",
    "bestätigen",
    "bestätigt",
    "genehmige",
    "genehmigen",
    "genehmigt",
    "absegnen",
    "abgesegnet",
    "abnicken",
    "abgenickt",
    "erlaube",
    "erlaubt",
    "approve",
    "approved",
    "confirm",
    "confirmed",
    "agree",
    "agreed",
    "signed",
    "genickt",
    "nicke",
    "abnicke",
    "okay",
];

const LOOKED: &[&str] = &[
    "gesehen",
    "angesehen",
    "angeschaut",
    "gelesen",
    "durchgelesen",
    "geprüft",
    "reviewed",
    "read",
    "checked",
    "seen",
    "angeguckt",
    "drübergeschaut",
    "draufgeschaut",
    "drübergelesen",
    "gegengelesen",
    "kontrolliert",
    "looked",
];

struct Clause<'a> {
    words: Vec<&'a str>,
}

impl Clause<'_> {
    fn at(&self, list: &[&str]) -> Option<usize> {
        self.words.iter().position(|word| list.contains(word))
    }

    fn has(&self, list: &[&str]) -> bool {
        self.at(list).is_some()
    }

    fn starts(&self, list: &[&str]) -> bool {
        self.words.first().is_some_and(|word| list.contains(word))
    }

    /// Words in a row.
    fn says(&self, row: &str) -> bool {
        let row: Vec<&str> = row.split(' ').collect();
        self.words.windows(row.len()).any(|words| words == row)
    }

    fn says_one(&self, rows: &[&str]) -> bool {
        rows.iter().any(|row| self.says(row))
    }

    /// "bevor du …", "before you …", "before sending": not "Mails from before Christmas".
    fn before_you_act(&self) -> bool {
        self.words.windows(2).any(|pair| {
            ["bevor", "ehe", "before"].contains(&pair[0])
                && ([
                    "du",
                    "es",
                    "sie",
                    "das",
                    "die",
                    "der",
                    "er",
                    "etwas",
                    "was",
                    "irgendwas",
                    "irgendetwas",
                    "ihr",
                    "alles",
                    "you",
                    "it",
                    "they",
                    "that",
                    "anything",
                    "each",
                    "any",
                    "every",
                ]
                .contains(&pair[1])
                    || pair[1].ends_with("ing"))
        }) || self.says_one(&[
            "vor dem senden",
            "vor dem schicken",
            "vor dem abschicken",
            "vor dem absenden",
            "vor dem versenden",
            "vor dem verschicken",
            "vor dem löschen",
            "vor dem hochladen",
            "vor dem veröffentlichen",
            "vor jedem",
            "vor jeder",
        ]) || self.words.last() == Some(&"before")
    }
}

/// The message without what it quotes: `Schreib Mira „frag mich vorher“` is her text.
fn without_quotes(line: &str) -> String {
    let mut text = String::new();
    let mut end: Option<&[char]> = None;
    let mut held = String::new();
    for ch in line.chars() {
        match end {
            Some(ends) if ends.contains(&ch) => {
                // One word in quotes is said by the user: `warte auf mein „Ok“`.
                if !held.trim().contains(' ') {
                    text.push_str(&held);
                }
                held.clear();
                end = None;
            }
            Some(_) => held.push(ch),
            None => match ch {
                '„' => end = Some(&['“', '”', '"']),
                '“' => end = Some(&['”', '“']),
                '"' => end = Some(&['"']),
                '«' => end = Some(&['»']),
                '»' => end = Some(&['«']),
                _ => text.push(ch),
            },
        }
    }
    // A quote that never ends is none.
    text.push_str(&held);
    text
}

fn sentences(message: &str) -> Vec<Vec<String>> {
    said::own_lines(message)
        .lines()
        .flat_map(|line| {
            let line = normalize_said(&without_quotes(line)).replace(". ", "\n");
            line.split(['\n', '!', '?'])
                .map(|sentence| {
                    let mut sentence = format!(" {} ", sentence.trim().trim_end_matches('.'));
                    for (from, to) in [
                        (" vergiss nicht ", " "),
                        (" vergiss nicht, ", " "),
                        (" nicht vergessen ", " "),
                        (" dont forget to ", " "),
                        (" do not forget to ", " "),
                        (" kein problem ", " "),
                        (" no problem ", " "),
                        (" und ", ", "),
                        (" aber ", " "),
                        (" sondern ", ", "),
                        (" and ", ", "),
                        (" but ", " "),
                        (" then ", ", "),
                    ] {
                        sentence = sentence.replace(from, to);
                    }
                    sentence
                        .split([',', ';', ':', '(', ')', '–', '—'])
                        .map(|clause| clause.trim().to_owned())
                        .filter(|clause| !clause.is_empty())
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .filter(|sentence| !sentence.is_empty())
        .collect()
}

/// Whether the user's message says that they want to be asked before it is done.
pub fn wants_to_be_asked(message: &str) -> bool {
    sentences(message).iter().any(|sentence| {
        let clauses: Vec<Clause> = sentence
            .iter()
            .map(|clause| Clause {
                words: clause
                    .split(' ')
                    .map(|word| word.trim_matches(['.', '*', '_', '`', '-', '…']))
                    .filter(|word| !word.is_empty())
                    .collect(),
            })
            .collect();
        let before = clauses
            .iter()
            .any(|clause| clause.has(BEFORE) || clause.before_you_act());
        clauses.iter().enumerate().any(|(index, clause)| {
            asks(clause, before, clauses.get(index + 1))
                || not_without(clause, index.checked_sub(1).map(|at| &clauses[at]))
                || waits_for_a_yes(clause, before)
                || only_when_i(clause)
                || shows(clause, &clauses)
                || i_look_first(clause, before)
        })
    })
}

/// "Frag mich vorher", "bitte erst fragen", "check with me first".
fn asks(clause: &Clause, before: bool, next: Option<&Clause>) -> bool {
    // "… erst, wenn du mich gefragt hast", "nicht, bevor du mich fragst".
    let after = clause.at(&[
        "wenn", "nachdem", "bevor", "ehe", "after", "once", "until", "unless", "before",
    ]);
    let asked = clause.at(&["gefragt", "asked", "asking"]).or_else(|| {
        clause
            .at(&["checking", "checked"])
            .filter(|_| clause.has(&["with"]))
    });
    if after.zip(asked).is_some_and(|(after, asked)| after < asked) && clause.has(ME) {
        return true;
    }
    if clause.has(NOT) {
        return false;
    }
    // "Run it by me", "sag mir vorher Bescheid".
    let tells = clause.has(&["bescheid"])
        && (clause.has(ME) || clause.words.iter().all(|word| filler(word)))
        || clause.says_one(&["let me know", "tell me"])
            && (clause.words.len() <= 4 || !clause.has(BEFORE));
    // "Klär das mit mir, bevor …", "clear it with me before …".
    let clears = clause.says_one(&["mit mir", "bei mir", "with me"])
        && clause.has(&[
            "klär",
            "absprechen",
            "abstimmen",
            "abklären",
            "besprechen",
            "klären",
            "melde",
            "melden",
            "kläre",
            "sprich",
            "besprich",
            "stimm",
            "stimme",
            "clear",
            "discuss",
            "okay",
            "agree",
            "coordinate",
        ]);
    if clause.says("by me") && clause.has(&["run", "running"]) || (tells || clears) && before {
        return true;
    }
    // "Ich will vorher gefragt werden", "I want to be asked first".
    if clause.has(&["ich", "wir", "i", "we"])
        && clause.has(&["gefragt", "asked"])
        && clause.has(&["werden", "be"])
        && clause.has(&[
            "will", "möchte", "wollen", "möchten", "want", "like", "muss",
        ])
    {
        return true;
    }
    let Some(at) = clause.at(ASK) else {
        return false;
    };
    // "Ich frage mich, ob …", "Mira soll mich vorher fragen", "she should ask me first".
    let near = &clause.words[..clause.words.len().min(at + 2)];
    let subject = |list: &[&str]| near.iter().any(|word| list.contains(word));
    let other = subject(&["ich", "i", "er", "sie", "he", "she", "they", "wer", "who"])
        || clause.words[at] == "fragt" && !subject(&["ihr"])
        || subject(&["soll", "should", "asks"]) && !subject(&["du", "you"]);
    if other {
        return false;
    }
    let english =
        ["check", "checking", "confirm", "consult", "double-check"].contains(&clause.words[at]);
    let me = clause.words.iter().enumerate().any(|(index, word)| {
        ME.contains(word)
            && !index.checked_sub(1).is_some_and(|at| {
                ["für", "for", "about", "über", "von"].contains(&clause.words[at])
            })
    });
    if english && !(me && (clause.has(&["with"]) || clause.words[at] == "consult")) {
        return false;
    }
    if clause.has(YES) && (me || clause.words.iter().all(|word| filler(word))) {
        return true;
    }
    if !me {
        // "Ask before you send it to Mira", "frag nochmal nach bevor du ~/alt löschst".
        let rest = &clause.words[at + 1..];
        let until = rest
            .iter()
            .position(|word| ["bevor", "ehe", "before"].contains(word));
        // "Ask for my permission".
        let for_mine = clause
            .words
            .windows(2)
            .any(|pair| MINE.contains(&pair[0]) && YES.contains(&pair[1]));
        if for_mine || until.is_some_and(|until| rest[..until].iter().all(|word| filler(word))) {
            return true;
        }
        let every = clause.has(&[
            "jedes", "jedesmal", "immer", "stets", "always", "each", "every",
        ]);
        return (before || every) && clause.words.iter().all(|word| filler(word));
    }
    // "Frag mich bei jeder Datei".
    if clause.says_one(&[
        "bei jeder",
        "bei jedem",
        "bei jeden",
        "vor jeder",
        "vor jedem",
        "for each",
        "for every",
        "every time",
        "each time",
    ]) {
        return true;
    }
    // "Frag mich nach dem Datum", "frag mich, wann es passt": another question.
    let object = clause.words.windows(2).any(|pair| {
        ["nach", "for", "about", "zu", "über"].contains(&pair[0]) && !filler(pair[1])
            || pair[0] == "nach" && ["dem", "der", "den"].contains(&pair[1])
    });
    const WHICH: &[&str] = &[
        "wann", "wo", "wer", "wen", "wem", "wie", "wieviel", "welche", "welcher", "welches",
        "welchen", "what", "when", "where", "who", "which", "how",
    ];
    let which = clause.has(WHICH) && !clause.says_one(&["was auch", "what ever"])
        || next.is_some_and(|next| next.starts(WHICH) || next.starts(&["was"]));
    if object || which {
        return false;
    }
    before || clause.words.iter().all(|word| filler(word))
}

fn filler(word: &str) -> bool {
    [FILLERS, ASK, ME, BEFORE, YES, MINE]
        .iter()
        .any(|list| list.contains(&word))
}

/// "Schick nichts, ohne zu fragen", "nicht ohne meine Freigabe", "never without asking me".
fn not_without(clause: &Clause, earlier: Option<&Clause>) -> bool {
    let Some(at) = clause.at(&["ohne", "without"]) else {
        return false;
    };
    let rest = &clause.words[at + 1..];
    let nothing = clause.words[..at].iter().any(|word| NOTHING.contains(word))
        || at == 0 && earlier.is_some_and(|earlier| earlier.has(NOTHING))
        // "Ohne meine Zustimmung geht nichts raus".
        || at == 0 && clause.has(&["nichts", "nix", "nothing"]) && clause.has(MINE);
    nothing
        && !clause.has(&["brauchst", "nötig", "problem", "necessary"])
        && rest.iter().any(|word| {
            ASK.contains(word) || CLEAR_YES.contains(word) || ["ja", "yes", "go"].contains(word)
        })
}

/// "Warte auf mein Ok", "erst nach meiner Freigabe", "nur mit Freigabe", "auf einer Sammelkarte".
fn waits_for_a_yes(clause: &Clause, before: bool) -> bool {
    if clause.has(NOT) {
        return false;
    }
    // What somebody else is to do: "tell Tim to wait for my reply", "er soll auf mein Ok warten".
    if clause.starts(&["tell", "remind", "er", "sie", "he", "she", "they"]) && !clause.has(ME) {
        return false;
    }
    // Cards for collectors are none: "schreib dem Verkäufer der Sammelkarten".
    let card = clause.at(&["sammelkarte"]).is_some_and(|at| {
        clause.words[at.saturating_sub(3)..at]
            .iter()
            .any(|word| ["auf", "als", "per", "mit", "in"].contains(word))
    });
    if card
        || clause.says_one(&[
            "approval card",
            "approval cards",
            "batch card",
            "on one card",
        ])
        || clause.has(&["freigabekarte", "freigabekarten"])
        || clause.says_one(&["mach eine karte", "leg eine karte", "zeig mir eine karte"]) && before
    {
        return true;
    }
    // "Warte auf mich", "wait for me before …".
    let waits = clause.has(&["warte", "warten", "wartest", "abwarten", "wait", "hold"]);
    if waits && (clause.says("auf mich") || clause.words.ends_with(&["for", "me"])) {
        return true;
    }
    let Some(at) = clause.at(YES) else {
        return false;
    };
    // Somebody else's yes: "die Freigabe von Tim", "Tims Ok", "frag Tim um Erlaubnis".
    let theirs =
        clause.words[at + 1..].windows(2).any(|pair| {
            ["von", "vom", "from", "des", "of", "aus"].contains(&pair[0]) && !ME.contains(&pair[1])
        }) || at.checked_sub(1).is_some_and(|before| {
            let word = clause.words[before];
            word.ends_with('s') && !["das", "als", "bis", "es"].contains(&word)
        }) || clause.has(ASK) && !clause.has(ME) && !clause.words.iter().all(|word| filler(word));
    let given = clause.has(&[
        "hast", "habt", "gebe", "geb", "erteile", "have", "give", "got", "da",
    ]) && !clause.has(&["wenn", "sobald", "erst", "once", "until", "you"]);
    if theirs || given {
        return false;
    }
    let mine = at
        .checked_sub(1)
        .is_some_and(|before| MINE.contains(&clause.words[before]))
        || at
            .checked_sub(2)
            .is_some_and(|before| MINE.contains(&clause.words[before]));
    // "Get a yes from me".
    let mine = mine
        || clause.words[at + 1..].starts_with(&["from", "me"])
        || clause.words[at + 1..].starts_with(&["von", "mir"]);
    let clear = CLEAR_YES.contains(&clause.words[at]);
    if !mine && !clear {
        return waits && clause.has(&["auf", "for"]) && clause.words.len() <= 4;
    }
    let near = |list: &[&str]| {
        clause.words[..at]
            .iter()
            .rev()
            .take(3)
            .any(|word| list.contains(word))
    };
    let only = clause.has(BEFORE) || clause.has(&["nur", "only", "stets", "always", "immer"]);
    let after = near(&["nach", "after", "until", "bis", "pending"])
        && !clause.has(&["such", "suche", "schau", "guck", "google", "search", "look"]);
    let with = near(&["mit", "with", "auf", "on"]);
    // "Sobald du mein Ja hast", "once you have my ok".
    let when = clause.has(&["wenn", "sobald", "once", "if", "when", "until", "bis"]);
    let gets = clause.has(&[
        "hol",
        "hole",
        "holen",
        "einholen",
        "einzuholen",
        "leg",
        "lege",
        "vorlegen",
        "brauchst",
        "braucht",
        "get",
        "request",
        "halte",
        "halten",
        "halt",
    ]) || clause.has(&["need", "needs"]) && !clause.has(&["i"])
        || clause.starts(&["bitte"]) && near(&["um"]);
    // "Ok, schick …" starts with a yes and asks for none.
    let answer = at == 0 && ["ok", "okay", "ja", "yes"].contains(&clause.words[0]);
    // "Send it to Tim for approval", "ok" in the middle of something else.
    let sure = mine || clause.words[at].len() > 4;
    !answer
        && (waits
            || only && (mine || with || after || clause.words.len() <= 3)
            || (after || gets) && sure
            || when && mine
            || clause.has(&["beide", "both"]) && ["freigaben", "approvals"].contains(&clause.words[at])
            // "Mail an Mira, bitte mit Freigabe".
            || with && clause.words[at].len() > 4 && clause.words.len() <= 3)
}

/// "Bis ich ja sage", "erst wenn ich zustimme", "until I approve", "nur wenn ich es gelesen habe".
fn only_when_i(clause: &Clause) -> bool {
    let i = clause.words.windows(2).any(|pair| {
        [
            "bis", "wenn", "sobald", "sofern", "falls", "nachdem", "bevor", "until", "till",
            "when", "once", "after", "if", "unless", "before",
        ]
        .contains(&pair[0])
            && ["ich", "wir", "i", "ive", "we"].contains(&pair[1])
    });
    let i = i || clause.says_one(&["as soon as i", "as long as i"]);
    i && !clause.says("wenn ich nicht")
        && (clause.has(AGREES)
            || clause.has(LOOKED)
            || clause.has(&[
                "sage", "sag", "gesagt", "gebe", "gegeben", "say", "said", "give",
            ]) && (clause.has(YES) || clause.has(&["frei", "so"])))
}

/// "Zeig mir vorher den Text", "lass mich erst drüberschauen", "let me see it first".
fn shows(clause: &Clause, sentence: &[Clause]) -> bool {
    if clause.has(NOT) {
        return false;
    }
    // "Ich will das selbst freigeben", "let me approve it".
    let let_me = clause.says_one(&[
        "lass mich",
        "lasst mich",
        "lass uns",
        "let me",
        "ich will",
        "ich möchte",
        "ich muss",
        "will ich",
        "möchte ich",
        "muss ich",
        "i want to",
        "id like to",
        "i would like to",
        "i need to",
        "i have to",
        "ill have to",
        "ill need to",
        "i must",
        "id rather",
        "i would rather",
        "ich würde",
    ]) || clause.has(&["lass", "lasst", "let"]) && clause.has(ME);
    // "Ich will den Termin bestätigen" is no wish of that kind.
    let own = clause.has(&[
        "lass", "lasst", "let", "selbst", "jede", "jedes", "jeden", "every", "each",
    ]) || clause.has(BEFORE);
    // "Jeden Upload von mir freigeben lassen", "to be approved by me".
    if clause.says_one(&["von mir", "by me"]) && clause.has(AGREES) {
        return true;
    }
    // "Vorher hätte ich gern noch einen Blick drauf geworfen".
    let glance = clause.has(&["blick"]) && clause.has(&["ich", "mich"]) && clause.has(BEFORE);
    if glance || let_me && clause.says("sign off") {
        return true;
    }
    if let_me
        && (clause.has(&["freigeben", "absegnen", "abnicken", "approve"])
            || own && clause.has(&["okay", "bestätigen", "genehmigen", "zustimmen", "confirm"]))
    {
        return true;
    }
    let show = clause.has(&["zeig", "zeige", "zeigst", "zeigen", "show"]) && clause.has(ME);
    let look = let_me && clause.has(LOOKS);
    if !(show || look) {
        return false;
    }
    let sure = clause.has(&["vorher", "zuvor", "vorab", "beforehand"])
        && !clause.says_one(&["von vorher", "von zuvor", "wie vorher", "als vorher"])
        || sentence.iter().any(Clause::before_you_act);
    // "Zeig mir erst das Wetter, dann …" is only the order of two things.
    let first = clause.has(&["erst", "zuerst", "first"])
        && (clause.words.len() <= 4
            || clause.words.last() == Some(&"das")
            || clause.has(&[
                "es",
                "sie",
                "ihn",
                "entwurf",
                "text",
                "mail",
                "nachricht",
                "datei",
                "liste",
                "it",
                "them",
                "draft",
                "message",
                "email",
                "file",
                "list",
                "ergebnis",
                "result",
            ]));
    sure || first
}

/// "Ich schau vorher noch drüber", "give me a chance to review it before you send it", "make sure I
/// approve it before it goes out".
fn i_look_first(clause: &Clause, before: bool) -> bool {
    const SELF: &[&str] = &[
        "ich", "mich", "mir", "wir", "uns", "i", "me", "ill", "id", "we", "us", "myself",
    ];
    const OWN_LOOKS: &[&str] = &[
        "schau",
        "schaue",
        "schauen",
        "drüber",
        "drüberschau",
        "drüberschaue",
        "seh",
        "sehe",
        "lese",
        "les",
        "prüf",
        "prüfe",
        "kontrolliere",
        "gegenlese",
        "freigebe",
        "review",
        "approve",
        "confirm",
        "check",
        "see",
        "look",
    ];
    before
        && !clause.has(NOT)
        && clause.has(SELF)
        && !clause.has(&["dass", "that", "ob", "whether", "should", "soll", "hab", "habe"])
        && (clause.has(OWN_LOOKS) || clause.has(LOOKS))
        // "Check the file and tell me" is work for the Orbi.
        && !clause.starts(LOOKS)
        && !clause.starts(OWN_LOOKS)
        && !clause.starts(&["zeig", "zeige", "show", "sag", "sage", "tell", "lies"])
}

/// Whether a wish to be asked in the message before (`earlier`) still holds for `message`, which
/// does not say it again: "Frag mich vorher, wenn du etwas verschickst", then "Schick a.txt an …".
/// Not when the new message is the yes ("Passt, schick ab"), and not for something else.
pub fn still_wants_to_be_asked(earlier: &str, message: &str, reasons: &[RiskReason]) -> bool {
    if !wants_to_be_asked(earlier) || says_yes(message) {
        return false;
    }
    let earlier = normalize_said(&said::own_lines(earlier));
    let about = |reason: &RiskReason| said_reason(&earlier, *reason);
    reasons.iter().any(about)
        || ![RiskReason::Message, RiskReason::Publish, RiskReason::Delete]
            .iter()
            .any(about)
}

/// The user's go, or that no question is needed.
fn says_yes(message: &str) -> bool {
    const GO: &[&str] = &[
        "ja",
        "jo",
        "jep",
        "jup",
        "ok",
        "okay",
        "passt",
        "gut",
        "perfekt",
        "super",
        "genau",
        "klar",
        "gerne",
        "freigegeben",
        "erlaubt",
        "genehmigt",
        "einverstanden",
        "los",
        "jetzt",
        "yes",
        "yep",
        "yeah",
        "sure",
        "fine",
        "good",
        "great",
        "perfect",
        "approved",
        "ahead",
        "now",
        "nein",
        "no",
        "doch",
        "stimmt",
        "trotzdem",
        "fragen",
        "frag",
        "ask",
        "asking",
    ];
    sentences(message).iter().flatten().any(|clause| {
        clause
            .split(' ')
            .any(|word| GO.contains(&word.trim_matches(['.', '*'])))
    })
}
