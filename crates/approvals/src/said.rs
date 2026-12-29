//! What the user's own words name: the target of a deletion, a message or a publication, but not
//! what they want to keep, and not the folder something is in.

use super::order::Orders;
use super::{DELETE_WORDS, RiskReason, home_paths, names_word, negated, normalize_said};
use std::{cell::Cell, ops::Range};

/// The message without the lines it quotes from somebody else (`> …`).
pub(super) fn own_lines(message: &str) -> String {
    message
        .lines()
        .filter(|line| !line.trim_start().starts_with('>'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The user's message with the part the Orbi quotes, read once for all targets of an action.
pub(super) struct Said<'a> {
    text: &'a str,
    quote: Range<usize>,
    sentences: Vec<Vec<Vec<Word<'a>>>>,
    /// How many words may still be read to look closely at the places a target is named. After that
    /// nothing counts as named, so a card comes: a text that needs more is no order of a person.
    left: Cell<usize>,
    /// The words of the whole text: so many are read for each place.
    words: usize,
}

impl<'a> Said<'a> {
    pub(super) fn new(text: &'a str, quote: Range<usize>) -> Self {
        let sentences = sentences(text);
        Self {
            text,
            quote,
            words: sentences.iter().flatten().map(Vec::len).sum(),
            sentences,
            left: Cell::new(200_000),
        }
    }

    /// Whether the quoted part names what `spellings` stand for as a target of the action, and
    /// one of the `orders` is for it.
    pub(super) fn names(
        &self,
        spellings: &[String],
        reason: RiskReason,
        orders: Option<&Orders>,
    ) -> bool {
        let text = self.text;
        let full = spellings
            .first()
            .filter(|full| full.contains('/') && !full.contains("://"))
            .map(|full| full.trim_end_matches('/'));
        spellings.iter().any(|spelling| {
            if self.left.get() == 0 {
                return false;
            }
            let target = normalize_said(spelling);
            // `Fotos` stands for `~/Fotos`: after a written path it has to be that path.
            let last = full.filter(|full| {
                full.rsplit_once('/')
                    .is_some_and(|(_, name)| name == spelling)
            });
            whole_names(text, &target).any(|at| {
                let end = at + target.len();
                if !self.quote.contains(&at) || end > self.quote.end {
                    return false;
                }
                // The path of a name may be written any number of times.
                let left = self.left.get();
                self.left.set(left.saturating_sub(self.words + 1_000));
                if left == 0 {
                    return false;
                }
                if target.starts_with('/') && text[..at].ends_with('~') {
                    return false;
                }
                if orders.is_some_and(|orders| !orders.covers(at)) {
                    return false;
                }
                // Where the name starts, or the path with blanks in it that ends in the name.
                let at = match last.filter(|_| text[..at].ends_with('/')) {
                    Some(full) if same_path(written_path(text, at, end), full) => at,
                    Some(full) => match self.path_with_blanks(at, end, full) {
                        Some(start) => start,
                        None => return false,
                    },
                    None => at,
                };
                !self.excepted(at)
                    && !(reason == RiskReason::Delete
                        && (self.only_the_place(at) || self.destination(at)))
            })
        })
    }

    /// Whether `at` is where something goes to ("kopiere a auf b und lösche das Original"): a
    /// deletion asked for in that sentence means the source, unless it names the destination once
    /// more. The way there says it, not the verb: there are too many of them.
    fn destination(&self, at: usize) -> bool {
        let here = |word: &Word| (word.at..word.end).contains(&at);
        let Some(words) = self
            .sentences
            .iter()
            .map(|clauses| clauses.iter().flatten().collect::<Vec<_>>())
            .find(|words| words.iter().any(|word| here(word)))
        else {
            return false;
        };
        let index = words.iter().position(|word| here(word)).unwrap_or_default();
        let joins = |word: &Word| word.is(&["und", "and", "dann", "then", "aber", "but"]);
        // The part of the sentence with its own verb: "… nach ~/b und lösche alles auf ~/c".
        let from = words[..index]
            .iter()
            .rposition(|word| joins(word))
            .map_or(0, |at| at + 1);
        let to = words[index..]
            .iter()
            .position(|word| joins(word))
            .map_or(words.len(), |at| index + at);
        let deletes = words[from..to].iter().any(|word| {
            !word.is_name() && DELETE_WORDS.iter().any(|verb| names_word(word.text, verb))
        });
        let mut place = index;
        let way = loop {
            let Some(before) = words[..place]
                .iter()
                .rposition(|word| !word.is(ARTICLES) && !word.is(FOLDERS))
            else {
                return false;
            };
            let word = words[before];
            // "nach ~/b und ~/c": the way stands before the first of them.
            if !deletes && word.is_name() && !word.text.starts_with(['-', '=']) {
                place = before;
            } else if !deletes
                && word.is(&["und", "and", "oder", "or", "sowie"])
                && before > 0
                && words[before - 1].is_name()
            {
                place = before - 1;
            } else {
                break before;
            }
        };
        let moves = || {
            words
                .iter()
                .any(|word| !word.is_name() && MOVES.iter().any(|verb| word.text.starts_with(verb)))
        };
        let all = || {
            let near = [way.checked_sub(1), way.checked_sub(2), Some(index + 1)];
            near.into_iter()
                .flatten()
                .filter_map(|at| words.get(at))
                .any(|word| word.is(ALL))
        };
        let word = words[way];
        if word.is(&["nach", "to", "into", "onto"])
            || ["->", "-->", "=>", "→"].contains(&&self.text[word.at..word.end])
        {
            return true;
        }
        if word.is(&["auf", "on", "über", "over"]) {
            // "Lösch alles auf ~/b" means the folder.
            return !(deletes && all());
        }
        if word.is(&["zu", "zum", "zur", "unter", "under"]) {
            return !deletes && moves();
        }
        // "Kopiere alles in ~/b und lösche das Original". One name alone after `in` is a place
        // already (`only_the_place`).
        word.is(&["in", "ins", "im", "inside"]) && !deletes && moves()
    }

    /// Where a written path with blanks (`~/Library/Application Support/Foo`) starts, when it is
    /// the path of the command. Nothing in the text says where it starts: one word more for each
    /// blank in the path of the command.
    fn path_with_blanks(&self, at: usize, end: usize, full: &str) -> Option<usize> {
        let mut start = end - written_path(self.text, at, end).len();
        for _ in full.matches(' ').take(20) {
            let before = self.text[..start].strip_suffix(' ')?;
            start = before.len() - written_path(before, before.len(), before.len()).len();
            if start < self.quote.start {
                return None;
            }
            if same_path(&self.text[start..end].replace("\\ ", " "), full) {
                return Some(start);
            }
        }
        None
    }

    /// Whether the words around `at` take this target out of the action: "alles außer X", "nur nicht
    /// X", "behalte X", also further down a list ("alles außer X, Y und Z").
    fn excepted(&self, at: usize) -> bool {
        let Some(sentence) = self.sentences.iter().find(|clauses| {
            clauses
                .iter()
                .flatten()
                .any(|word| (word.at..word.end).contains(&at))
        }) else {
            return false;
        };
        // "~/a, ~/b und ~/c sollen bleiben": the end of the list says it for all of it.
        let later = |from: usize| {
            sentence[from..]
                .iter()
                .take_while(|clause| !clause.iter().any(|word| word.verb))
                .any(|clause| {
                    stays(clause) || denies(clause) && clause.iter().any(Word::names_something)
                })
        };
        let mut kept = false;
        for (number, clause) in sentence.iter().enumerate() {
            let here = |word: &Word| (word.at..word.end).contains(&at);
            let keep = |index| keeps(clause, index, Some(at));
            if !clause.iter().any(|word| word.verb) {
                kept |= denies(clause) || stays(clause) || (0..clause.len()).any(keep);
                if clause.iter().any(here) {
                    return kept || later(number + 1);
                }
                continue;
            }
            kept = false;
            // "~/b behalten und ~/a löschen": each half has its own verb.
            let halves = clause
                .iter()
                .enumerate()
                .filter(|(index, word)| {
                    word.is(&["und", "and", "aber", "but", "sondern", "dann", "then"])
                        && !keep(*index)
                })
                .map(|(index, _)| index)
                .chain([clause.len()]);
            let mut from = 0;
            for to in halves {
                let own_verb = clause[from..to].iter().any(|word| word.verb);
                if own_verb {
                    // "~/b brauche ich noch lösch ~/a"
                    let verb = clause[from..to].iter().position(|word| word.verb);
                    kept = stays(&clause[from..from + verb.unwrap_or_default()]);
                } else {
                    let half = &clause[from..to];
                    kept |= (from..to).any(keep) || denies(half) || stays(half);
                    if !kept && half.iter().any(here) {
                        // "lösch alles aber ~/a und ~/b sollen bleiben": up to the next verb.
                        let rest = &clause[from..];
                        let verb = rest.iter().position(|word| word.verb);
                        kept = stays(&rest[..verb.unwrap_or(rest.len())])
                            || verb.is_none() && rest[0].is(&["aber", "but"]) && later(number + 1);
                    }
                }
                for (index, word) in clause.iter().enumerate().take(to).skip(from) {
                    if own_verb && keep(index) {
                        kept = true;
                    } else if own_verb && word.verb {
                        kept = false;
                    }
                    if here(word) {
                        return kept;
                    }
                }
                from = to;
            }
        }
        false
    }

    /// Whether a list in the Orbi's reply may stand for what the user means ("lösch alles aus 1").
    /// Not when the message takes something out of it: which one is then for the user to say.
    pub(super) fn takes_the_whole_list(&self) -> bool {
        !self.sentences.iter().flatten().any(|clause| {
            stays(clause)
                || (0..clause.len()).any(|index| keeps(clause, index, None))
                || denies(clause)
                    && (clause.iter().any(Word::names_something)
                        || !clause.iter().any(|word| word.verb)
                            && clause.windows(2).any(|pair| {
                                pair[0].is(&["aber", "nur", "bloß", "bloss", "but", "und", "and"])
                                    && pair[1].is(&["nicht", "not", "kein", "keine", "keinen"])
                                    || pair[0].is(&["nicht", "not"]) && pair[1].is(ARTICLES)
                            }))
        })
    }

    /// Whether the target is only where something is deleted: "den Ordner alt in ~/Documents",
    /// "Zeile 3 aus ~/notes.md". "Alles in ~/x" and "den Inhalt von ~/x" do mean the folder.
    fn only_the_place(&self, at: usize) -> bool {
        let Some(words) = self
            .sentences
            .iter()
            .map(|clauses| clauses.iter().flatten().collect::<Vec<_>>())
            .find(|words| words.iter().any(|word| (word.at..word.end).contains(&at)))
        else {
            return false;
        };
        let index = words
            .iter()
            .position(|word| (word.at..word.end).contains(&at))
            .unwrap_or_default();
        let Some(place) = words[..index]
            .iter()
            .rposition(|word| !word.is(ARTICLES) && !word.is(FOLDERS))
            .filter(|place| {
                words[*place].is(&[
                    "in", "im", "aus", "von", "vom", "from", "of", "inside", "within",
                ])
            })
        else {
            return false;
        };
        let all = |word: &Word| word.is(ALL);
        let before = &words[..place];
        let whole = match before {
            [.., one, two] => {
                all(two)
                    || all(one) && two.is(&["was", "that", "that's", "thats"])
                    || one.is(&["alle", "all"]) && two.is(&["dateien", "files"])
            }
            [one] => all(one),
            [] => false,
        } || words.get(index + 1).is_some_and(|word| all(word));
        !whole
    }
}

/// Where `target` stands in `said` as a whole name: `~/Documents` is not in `~/Documents2`,
/// `Docs` is not in `MyDocs`, and who names `~/Documents/old` has not named `~/Documents` or `~`.
fn whole_names<'a>(said: &'a str, target: &'a str) -> impl Iterator<Item = usize> + 'a {
    let found = (!target.is_empty()).then(|| said.match_indices(target));
    found
        .into_iter()
        .flatten()
        .map(|(at, _)| at)
        .filter(move |&at| {
            let before = said[..at].chars().next_back();
            let tail = &said[at + target.len()..];
            // A path that goes on names what is inside, not this folder. A slash at the end is fine.
            let inside = if target.ends_with('/') {
                Some(tail)
            } else {
                tail.strip_prefix('/')
            };
            if inside.is_some_and(|rest| {
                let rest = rest.trim_start_matches([
                    ',', '.', ';', ':', '!', '?', ')', ']', '}', '>', '|', '`',
                ]);
                rest.chars().next().is_some_and(|ch| !ch.is_whitespace())
            }) {
                return false;
            }
            // `*` alone is no name: `~/old/*` does not name `~/*`.
            if before == Some('/') && target.chars().all(|ch| "*?.".contains(ch)) {
                return false;
            }
            let after = tail.chars().next();
            let mut following = tail.chars().skip(1);
            before.is_none_or(|ch| !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')))
                && after.is_none_or(|ch| {
                    !(ch.is_alphanumeric() || matches!(ch, '_' | '-'))
                    // A dot ends a sentence, but `Documents.bak` is another name.
                    && !(ch == '.' && following.next().is_some_and(char::is_alphanumeric))
                })
        })
}

/// The path around a name in the text, up to the end of the name.
fn written_path(text: &str, at: usize, end: usize) -> &str {
    let start = text[..at]
        .rfind(|ch: char| ch.is_whitespace() || "`([{<>|:=,;".contains(ch))
        .map_or(0, |index| {
            index + text[index..].chars().next().map_or(1, char::len_utf8)
        });
    &text[start..end]
}

/// Whether a written path and the path of the command are the same place, as far as both tell.
/// A command may name its path from a folder (`cd ~/a && rm -rf b`), and so may the user.
fn same_path(written: &str, full: &str) -> bool {
    let plain = |path: &str| home_paths(path.strip_prefix("./").unwrap_or(path));
    let (written, full) = (plain(written), plain(full));
    let from_root = |path: &str| path.starts_with(['/', '~', '$']);
    written == full
        || !from_root(&written) && full.ends_with(&format!("/{written}"))
        || !from_root(&full) && written.ends_with(&format!("/{full}"))
}

const VERBS: &[&str] = &[
    "lösch",
    "loesch",
    "losch",
    "gelösch",
    "geloesch",
    "weglösch",
    "wegloesch",
    "entfern",
    "vernicht",
    "delet",
    "remov",
    "wip",
    "eras",
    "purge",
    "destroy",
    "schick",
    "send",
    "schreib",
    "benachrichtig",
    "veröffentlich",
    "veroeffentlich",
    "publish",
    "deploy",
];

/// One word of the text: where it starts, and the word without the punctuation around it.
struct Word<'a> {
    at: usize,
    end: usize,
    text: &'a str,
    /// A verb that says what to do ("lösch", "schick", "delete"), never a part of a path.
    verb: bool,
}

impl<'a> Word<'a> {
    fn new(at: usize, end: usize, text: &'a str) -> Self {
        let mut word = Self {
            at,
            end,
            text,
            verb: false,
        };
        word.verb = !word.is_name() && VERBS.iter().any(|verb| names_word(text, verb));
        word
    }

    /// A path, an address or a number of a list.
    fn names_something(&self) -> bool {
        self.is_name() || self.text.chars().any(|ch| ch.is_ascii_digit())
    }

    fn is_name(&self) -> bool {
        self.text.contains(['/', '@', '~', '\\'])
    }

    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.text)
    }
}

/// The sentences of the text, each in its clauses (cut at commas and dashes).
fn sentences(text: &str) -> Vec<Vec<Vec<Word<'_>>>> {
    let mut sentences = vec![vec![vec![]]];
    let mut at = 0;
    for raw in text.split(' ') {
        let start = at;
        at += raw.len() + 1;
        let word = raw.trim_matches(|ch: char| ",;!?()[]{}<>`\"".contains(ch) || ch == ':');
        let word = word.trim_end_matches(['.', ',', ';', '!', '?']);
        let clauses: &mut Vec<Vec<Word>> = match sentences.last_mut() {
            Some(clauses) => clauses,
            None => continue,
        };
        if let (false, Some(clause)) = (word.is_empty(), clauses.last_mut()) {
            clause.push(Word::new(start, start + raw.len(), word));
        }
        if raw.ends_with(['.', ';', '!', '?']) {
            sentences.push(vec![vec![]]);
        } else if raw.ends_with(',') || matches!(raw, "-" | "–" | "—") {
            clauses.push(vec![]);
        }
    }
    sentences
}

/// Whether what follows (or, in a clause of its own, what stands next to) this word stays.
fn keeps(clause: &[Word], index: usize, target: Option<usize>) -> bool {
    let word = &clause[index];
    let previous = |words: &[&str]| index > 0 && clause[index - 1].is(words);
    word.is(&[
        "außer",
        "ausser",
        "ausgenommen",
        "ausnahme",
        "ausnahmen",
        "except",
        "excluding",
        "exception",
        "behalt",
        "behalte",
        "behalten",
        "behältst",
        "keep",
        "keeping",
        "statt",
        "anstatt",
        "verschon",
        "verschone",
        "verschonen",
        "besides",
    ]) || word.is(&["auf"]) && previous(&["bis"])
        || word.is(&["von"]) && previous(&["weg", "finger"])
        || word.is(&["of"]) && previous(&["instead"])
        || word.is(&["than"]) && previous(&["other"])
        || word.is(&["from"]) && previous(&["apart"])
        || word.is(&["but"]) && previous(&["everything", "all", "anything"])
        // "ohne Rückfrage" and "lass uns" keep nothing: only a target or a number right after it.
        || word.is(&["ohne", "without", "lass", "lasse", "leave"])
            && clause[index + 1..]
                .iter()
                .find(|word| !word.is(ARTICLES))
                .is_some_and(|word| {
                    word.names_something()
                        || target.is_some_and(|at| (word.at..word.end).contains(&at))
                })
}

/// What a place is called before its name.
const FOLDERS: &[&str] = &[
    "ordner",
    "verzeichnis",
    "datei",
    "repo",
    "repository",
    "projekt",
    "folder",
    "directory",
    "file",
    "project",
    "stick",
    "usb-stick",
    "platte",
    "festplatte",
    "laufwerk",
    "drive",
    "disk",
];

const ALL: &[&str] = &[
    "alles",
    "inhalt",
    "inhalte",
    "everything",
    "all",
    "content",
    "contents",
];

/// Verbs that bring something somewhere.
const MOVES: &[&str] = &[
    "kopier",
    "verschieb",
    "schieb",
    "sicher",
    "spiegel",
    "synchron",
    "übertrag",
    "zieh",
    "leg",
    "pack",
    "beweg",
    "speicher",
    "archivier",
    "exportier",
    "duplizier",
    "klon",
    "stell",
    "nimm",
    "bring",
    "copy",
    "move",
    "moving",
    "back",
    "sync",
    "mirror",
    "transfer",
    "archive",
    "export",
    "duplicate",
    "clone",
    "save",
    "put",
    "mv",
    "cp",
    "rsync",
];

const ARTICLES: &[&str] = &[
    "die", "der", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "mein", "meine",
    "meinen", "meinem", "meiner", "the", "a", "an", "my", "nr", "nummer", "punkt", "number",
    "item",
];

/// Whether a clause says what is not meant ("nur nicht X"). "Brauche ich nicht mehr" is a reason
/// to delete, no exception.
fn denies(clause: &[Word]) -> bool {
    let said: Vec<&str> = clause.iter().map(|word| word.text).collect();
    negated(&said.join(" "))
        && !clause.iter().any(|word| {
            word.is(&["mehr", "anymore", "longer"])
                || word.text.starts_with("brauch")
                || word.text.starts_with("need")
        })
}

/// Whether a clause says that what it names stays: "~/x soll bleiben", "2 brauche ich noch".
/// "Ich brauche noch Platz" and "nichts soll bleiben" keep nothing.
fn stays(clause: &[Word]) -> bool {
    let any = |words: &[&str]| clause.iter().any(|word| word.is(words));
    let stay = any(&["stay", "stays", "remain", "remains"])
        || clause.iter().any(|word| {
            !word.is_name() && (word.text.ends_with("bleibt") || word.text.ends_with("bleiben"))
        });
    let need = any(&[
        "brauch",
        "brauche",
        "brauchen",
        "braucht",
        "gebraucht",
        "benötige",
        "benötigen",
        "benötigt",
        "need",
        "needs",
        "needed",
    ]) && any(&["noch", "weiterhin", "still"]);
    let said: Vec<&str> = clause.iter().map(|word| word.text).collect();
    (stay || need)
        && !negated(&said.join(" "))
        && !any(&[
            "nothing",
            "platz",
            "speicher",
            "speicherplatz",
            "space",
            "room",
        ])
}
