//! Whether the user's own words order an action, not only mention it. "Zeig mir die Mail von a@b"
//! has a word for mail and an address, and orders no mail. Only a sentence that tells the Orbi to
//! do it counts: an imperative, "kannst du …", "bitte … löschen". What is read, asked, drafted,
//! told or quoted does not, and in doubt nothing does: then the usual way decides (the reviewer in
//! "Auto", a card in "Nachfragen").

use super::{RiskReason, has_word, names_word, said_reason, uploads};
use std::ops::Range;

/// Verbs that are the action itself, by their stem.
const DELETES: &[&str] = &[
    "lösch",
    "loesch",
    "losch",
    "weglösch",
    "wegloesch",
    "entfern",
    "vernicht",
    "leer",
];
const DELETES_EN: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "wipe",
    "destroy",
    "drop",
    "purge",
    "prune",
    "terminate",
    "uninstall",
    "unpublish",
    "truncate",
    "force",
];
const SENDS: &[&str] = &[
    "schick",
    "verschick",
    "abschick",
    "zuschick",
    "send",
    "versend",
    "zusend",
    "absend",
    "schreib",
    "beantwort",
    "antwort",
    "benachrichtig",
    "kommentier",
    "einlad",
    "mail",
    "hochlad",
];
const SENDS_EN: &[&str] = &[
    "send",
    "email",
    "e-mail",
    "mail",
    "message",
    "write",
    "reply",
    "respond",
    "forward",
    "text",
    "dm",
    "notify",
    "comment",
    "answer",
    "upload",
    "invite",
    "nachricht",
    "antwort",
    "kommentar",
];
const PUBLISHES: &[&str] = &[
    "veröffentlich",
    "veroeffentlich",
    "post",
    "tweet",
    "deploy",
    "release",
    "hochlad",
];
const PUBLISHES_EN: &[&str] = &["publish", "post", "tweet", "deploy", "release", "upload"];

/// Verbs that say what to do only together with a word for the action: "mach einen force push",
/// "gib Anna per Mail Bescheid", "lade x hoch", "run npm unpublish x".
const LIGHT: &[&str] = &[
    "mach",
    "tu",
    "führ",
    "fuehr",
    "start",
    "gib",
    "sag",
    "frag",
    "informier",
    "kontaktier",
    "meld",
    "leit",
    "teil",
    "lad",
    "stell",
    "bring",
    "setz",
    "hau",
    "wirf",
    "schmeiß",
    "schmeiss",
    "räum",
    "nimm",
    "nutz",
    "erledig",
    "push",
    "bedank",
    "verschieb",
];
const LIGHT_EN: &[&str] = &[
    "run", "do", "make", "execute", "start", "give", "shoot", "let", "tell", "ask", "ping", "push",
    "put", "take", "use", "create", "cut", "ship", "clear", "empty", "get",
];
/// Programs whose line is an order when the user writes it out.
const PROGRAMS: &[&str] = &[
    "rm", "rmdir", "git", "gh", "npm", "npx", "pnpm", "yarn", "cargo", "docker", "kubectl", "sudo",
    "twine", "vercel", "netlify", "wrangler", "firebase", "sh", "bash",
];

/// Verbs that order something else: what they take is theirs.
const OTHER: &[&str] = &[
    "zeig",
    "lies",
    "les",
    "schau",
    "guck",
    "kuck",
    "sieh",
    "such",
    "find",
    "öffne",
    "fass",
    "fasse",
    "zusammenfass",
    "prüf",
    "check",
    "kopier",
    "verschieb",
    "zieh",
    "leg",
    "nimm",
    "hol",
    "erklär",
    "übersetz",
    "vergleich",
    "analysier",
    "liste",
    "zähl",
    "erstell",
    "entwirf",
    "verfass",
    "formulier",
    "korrigier",
    "bewert",
    "merk",
    "speicher",
    "sicher",
    "archivier",
    "benenn",
    "sortier",
    "druck",
    "ruf",
    "wart",
    "bereit",
    "schieb",
    "synchronisier",
    "bring",
    "pack",
    "behalt",
    "lass",
    "durchsuch",
    "bearbeit",
    "ändere",
    "ergänz",
    "trag",
    "show",
    "read",
    "look",
    "open",
    "check",
    "summarize",
    "summarise",
    "list",
    "copy",
    "move",
    "keep",
    "leave",
    "explain",
    "compare",
    "analyze",
    "analyse",
    "fetch",
    "search",
    "count",
    "review",
    "translate",
    "draft",
    "compose",
    "prepare",
    "archive",
    "rename",
    "sort",
    "print",
    "save",
    "view",
    "see",
    "describe",
    "find",
    "back",
    "sync",
];

/// Before these the rest of a clause is about something, no order.
const OPENERS: &[&str] = &[
    "ob", "wenn", "wen", "falls", "dass", "weil", "wie", "warum", "wieso", "weshalb", "wann",
    "was", "wer", "wem", "wo", "womit", "welche", "welcher", "welches", "welchen", "bevor",
    "nachdem", "sobald", "damit", "if", "when", "whether", "that", "how", "why", "what", "whats",
    "which", "who", "where", "before", "after", "because", "once", "until",
];
/// What makes an order wait for something and still leaves it one.
const CONDITIONS: &[&str] = &[
    "wenn", "falls", "sobald", "nachdem", "if", "when", "once", "after",
];

/// Somebody else than the Orbi who acts.
const OTHERS: &[&str] = &[
    "ich", "ihc", "cih", "man", "wir", "wer", "er", "jemand", "i", "we", "he", "she", "they",
];
/// Finite verbs that make a clause a statement or a question about somebody.
const FINITE: &[&str] = &[
    "kann",
    "wollte",
    "wollten",
    "konnte",
    "konnten",
    "musste",
    "mussten",
    "durfte",
    "durften",
    "lässt",
    "läßt",
    "wanted",
    "wants",
    "kan",
    "knan",
    "kannn",
    "können",
    "koennen",
    "könnte",
    "soll",
    "sol",
    "sollen",
    "will",
    "wollen",
    "möchte",
    "moechte",
    "möchten",
    "muss",
    "müssen",
    "darf",
    "dürfen",
    "würde",
    "wuerde",
    "sollte",
    "sollten",
    "werde",
    "wird",
    "wurde",
    "wurden",
    "ist",
    "sind",
    "war",
    "waren",
    "hat",
    "habe",
    "hab",
    "haben",
    "hatte",
    "dauert",
    "bedeutet",
    "heißt",
    "passiert",
    "pasiert",
    "geht",
    "kam",
    "kommt",
    "ging",
    "bringt",
    "lohnt",
    "darfst",
    "hast",
    "wirst",
    "bist",
    "willst",
    "vergiss",
    "vergessen",
    "is",
    "are",
    "was",
    "were",
    "has",
    "have",
    "had",
    "did",
    "does",
    "should",
    "might",
    "must",
];

/// Words an order may begin with.
const FILLERS: &[&str] = &[
    "bitte",
    "bite",
    "bidde",
    "büdde",
    "ja",
    "jo",
    "jep",
    "jup",
    "ok",
    "okay",
    "gut",
    "super",
    "passt",
    "genau",
    "klar",
    "prima",
    "perfekt",
    "danke",
    "hey",
    "hi",
    "hallo",
    "moin",
    "hej",
    "servus",
    "mal",
    "ma",
    "doch",
    "dann",
    "jetzt",
    "gleich",
    "sofort",
    "schnell",
    "kurz",
    "eben",
    "endgültig",
    "endlich",
    "gerne",
    "gern",
    "also",
    "so",
    "nun",
    "noch",
    "auch",
    "einfach",
    "komplett",
    "wieder",
    "danach",
    "anschließend",
    "zuerst",
    "erstmal",
    "schon",
    "ruhig",
    "halt",
    "alles",
    "please",
    "pls",
    "plz",
    "hello",
    "now",
    "just",
    "yes",
    "yeah",
    "yep",
    "sure",
    "well",
    "right",
    "great",
    "perfect",
    "cool",
    "thanks",
    "thank",
    "then",
    "next",
    "first",
    "finally",
    "quickly",
    "kindly",
    "permanently",
    "immediately",
    "alright",
    "und",
    "and",
    "still",
    "too",
];
const ARTICLES: &[&str] = &[
    "die", "der", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "ne", "nen", "mein",
    "meine", "meinen", "meinem", "meiner", "kurze", "neue", "kleine", "folgende", "the", "a", "an",
    "my", "short", "quick", "new",
];
/// Words that only hang something on to an order: "und ~/b auch", "Kopie an c@d".
const LINKS: &[&str] = &[
    "ordner",
    "datei",
    "dateien",
    "verzeichnis",
    "folder",
    "file",
    "files",
    "original",
    "inhalt",
    "kopie",
    "copy",
    "cc",
    "bcc",
    "an",
    "to",
    "in",
    "auf",
    "außerdem",
    "sowie",
    "beide",
    "both",
    "empfänger",
    "adresse",
    "adressen",
    "mail",
    "email",
    "e-mail",
    "ist",
    "is",
    "nummer",
    "from",
    "aus",
    "von",
    "also",
    "inklusive",
    "plus",
    "für",
    "for",
];
/// "Lösch es", "antworte ihm": what stands in another sentence is meant.
const REFERENCES: &[&str] = &[
    "es",
    "ihn",
    "ihm",
    "ihr",
    "ihnen",
    "sie",
    "die",
    "das",
    "den",
    "diese",
    "dieses",
    "diesen",
    "dieser",
    "beide",
    "beides",
    "beiden",
    "alle",
    "alles",
    "original",
    "originale",
    "quelle",
    "dahin",
    "dorthin",
    "darauf",
    "drauf",
    "zurück",
    "davon",
    "it",
    "them",
    "him",
    "her",
    "this",
    "that",
    "these",
    "those",
    "both",
    "all",
    "original",
    "back",
    "there",
    "rest",
];
const FOLDERS: &[&str] = &[
    "ordner",
    "datei",
    "dateien",
    "verzeichnis",
    "repo",
    "folder",
    "directory",
    "file",
    "files",
    "original",
    "quelle",
    "source",
];
const TO_ME: &[&str] = &["mir", "mich", "uns", "me", "us", "myself"];
const TO: &[&str] = &["an", "to", "nach", "zu", "in", "auf", "at", "ans"];
const FROM: &[&str] = &[
    "von",
    "vom",
    "from",
    "of",
    "by",
    "über",
    "ueber",
    "about",
    "regarding",
    "wegen",
    "bezüglich",
    "zwischen",
    "between",
];
const NOT: &[&str] = &[
    "nicht", "nich", "nciht", "nihct", "nict", "nciht", "nit", "net", "ned", "nie", "niemals",
    "kein", "keine", "keinen", "kien", "never", "dont", "dnt", "don`t", "not", "nto", "cannot",
];
const DRAFTS: &[&str] = &[
    "entwurf",
    "entwürfe",
    "entwurfs",
    "entwirf",
    "entwerfe",
    "entwerfen",
    "vorschlag",
    "vorschläge",
    "vorlage",
    "formulier",
    "formuliere",
    "formulieren",
    "aufsetzen",
    "vorbereiten",
    "bereite",
    "textvorschlag",
    "draft",
    "drafts",
    "drafting",
    "compose",
    "template",
    "prepare",
    "suggestion",
];
/// Send words that also send a draft: "schick den Entwurf an …".
const STRONG: &[&str] = &[
    "schick",
    "verschick",
    "abschick",
    "zuschick",
    "send",
    "versend",
    "absend",
    "zusend",
    "forward",
    "upload",
    "hochlad",
];
/// Somebody else's words follow.
const REPORTS: &[&str] = &[
    "schreibt",
    "schrieb",
    "schrieben",
    "geschrieben",
    "sagt",
    "sagte",
    "sagen",
    "gesagt",
    "meint",
    "meinte",
    "gemeint",
    "steht",
    "stand",
    "behauptet",
    "behauptete",
    "fordert",
    "forderte",
    "verlangt",
    "verlangte",
    "bittet",
    "bat",
    "gebeten",
    "hieß",
    "heißt",
    "lautet",
    "says",
    "said",
    "wrote",
    "written",
    "writes",
    "told",
    "tells",
    "asks",
    "asked",
    "reads",
    "claims",
    "claimed",
    "wants",
];
/// Before a colon: what follows is a text, not the user's order.
const TEXTS: &[&str] = &[
    "mail",
    "mails",
    "email",
    "e-mail",
    "nachricht",
    "nachrichten",
    "text",
    "message",
    "brief",
    "kommentar",
    "antwort",
    "entwurf",
    "zitat",
    "kommentar",
    "betreff",
    "subject",
    "von",
    "from",
    "absender",
    "sms",
    "whatsapp",
    "post",
    "draft",
    "reply",
    "letter",
    "artikel",
    "webseite",
    "seite",
    "website",
    "page",
    "folgendes",
    "inhalt",
];
const READS_TEXT: &[&str] = &[
    "zusammen",
    "zusammenfassen",
    "zusammenfassung",
    "übersetz",
    "übersetze",
    "übersetzen",
    "korrigier",
    "korrigiere",
    "korrigieren",
    "lies",
    "prüf",
    "prüfe",
    "erklär",
    "erkläre",
    "bewerte",
    "analysier",
    "analysiere",
    "bedeutet",
    "meint",
    "translate",
    "summarize",
    "summarise",
    "proofread",
    "explain",
    "check",
    "review",
    "analyze",
    "analyse",
    "read",
    "tldr",
];
/// "Kannst du eigentlich …?" asks whether it goes.
const ASKS_ONLY: &[&str] = &[
    "eigentlich",
    "überhaupt",
    "ueberhaupt",
    "theoretisch",
    "gefahrlos",
    "problemlos",
    "bedenkenlos",
    "immer",
    "automatisch",
    "normalerweise",
    "safely",
    "actually",
    "even",
    "theoretically",
    "automatically",
    "usually",
    "always",
];
const YOU_FORMS: &[&str] = &[
    "kannst",
    "kanst",
    "knnst",
    "kansnt",
    "kannts",
    "könntest",
    "koenntest",
    "konntest",
    "könnest",
    "würdest",
    "wuerdest",
    "magst",
    "könnt",
    "könntet",
    "könnten",
    "können",
    "koennen",
    "würden",
];
/// The same in one word: "kannste".
const YOU_WORDS: &[&str] = &["kannste", "könnteste", "würdeste", "kanste", "magste"];
const YOU_MAY: &[&str] = &[
    "kannst",
    "kanst",
    "sollst",
    "darfst",
    "musst",
    "solltest",
    "könntest",
    "koenntest",
    "müsstest",
    "brauchst",
];
/// What may stand before an English verb that orders, fillers and names left out.
const ENGLISH: &[&str] = &[
    "",
    "can you",
    "could you",
    "would you",
    "will you",
    "can u",
    "could u",
    "would u",
    "can ya",
    "you can",
    "you could",
    "you should",
    "you may",
    "you must",
    "u can",
    "you need to",
    "you have to",
    "i want you to",
    "i need you to",
    "i would like you to",
    "id like you to",
    "i want u to",
    "go ahead",
    "feel free to",
    "make sure to",
    "make sure you",
    "remember to",
    "be sure to",
    "do",
    "lets",
    "let us",
    "id love you to",
    "you are allowed to",
    "youre allowed to",
    "please do",
];

struct Tok {
    at: usize,
    end: usize,
    text: String,
    /// The sentence ends behind it, with a question mark if `asks`.
    stops: bool,
    asks: bool,
    comma: bool,
    colon: bool,
    /// Inside quotation marks or backticks.
    quoted: bool,
    /// An empty line follows.
    gap: bool,
}

impl Tok {
    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.text.as_str())
    }

    /// A path, an address, a host.
    fn is_name(&self) -> bool {
        self.text.contains(['/', '@', '~', '\\'])
            || self.text.rsplit_once('.').is_some_and(|(before, end)| {
                !before.is_empty() && end.len() >= 2 && end.chars().all(char::is_alphanumeric)
            })
    }
}

/// How a verb of an order takes its target.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    /// "Antworte auf die Mail von a@b": who wrote it is who gets it.
    Reply,
    /// "Schick mir …": only somebody named with "an" gets it too.
    ToMe,
}

struct Order {
    /// The tokens whose names are the target.
    region: Range<usize>,
    verb: usize,
    kind: Kind,
    /// The region names no path or address, so it may mean one named elsewhere.
    open: bool,
    refers: bool,
    /// "Antworte ihm", "schick sie ab": means who was named before.
    person: bool,
    /// The last address before the verb.
    address: Option<usize>,
}

struct Seg {
    toks: Range<usize>,
    sentence: usize,
    /// Joined to the one before by "und", "then" …
    joined: bool,
    /// It has a verb or a question of its own that is no order.
    taken: bool,
    /// Only names and small words.
    bare: bool,
    content: bool,
    /// It says what is not to happen.
    negative: bool,
    /// It has a verb of its own for something else.
    other: bool,
    /// "Die Adresse ist …", "er liegt in …".
    locates: bool,
}

/// The orders for one kind of action in a message.
pub(super) struct Orders {
    toks: Vec<Tok>,
    segs: Vec<Seg>,
    seg_of: Vec<usize>,
    orders: Vec<Order>,
    /// For each token the last word before it that opens a clause.
    openers: Vec<Option<usize>>,
    reason: RiskReason,
}

impl Orders {
    /// `message`: as the user wrote it, without the lines they quote. The offsets are those of
    /// `normalize_said(message)`.
    pub(super) fn new(message: &str, reason: RiskReason) -> Self {
        let toks = tokens(message);
        let (segs, seg_of) = segments(&toks);
        let openers = toks
            .iter()
            .enumerate()
            .scan(None, |last, (index, tok)| {
                let before = *last;
                if tok.is(OPENERS) {
                    *last = Some(index);
                }
                Some(before)
            })
            .collect();
        let mut read = Self {
            toks,
            segs,
            seg_of,
            orders: vec![],
            openers,
            reason,
        };
        read.mark();
        read.collect();
        read
    }

    /// Whether anything of this kind is ordered at all.
    pub(super) fn any(&self) -> bool {
        !self.orders.is_empty()
    }

    /// Whether the name at `at` (an offset of the normalized text) is a target of an order.
    pub(super) fn covers(&self, at: usize) -> bool {
        let after = self.toks.partition_point(|tok| tok.at <= at);
        let Some(index) = after.checked_sub(1) else {
            return false;
        };
        // The orders stand in the order of the text, and their regions do not overlap.
        let next = self
            .orders
            .partition_point(|order| order.region.end <= index);
        if let Some(order) = self.orders.get(next)
            && order.region.contains(&index)
        {
            return self.takes(order, index);
        }
        self.meant_elsewhere(index)
    }

    fn takes(&self, order: &Order, index: usize) -> bool {
        if self.reason != RiskReason::Message {
            return true;
        }
        let before = self.before(order.region.start, index);
        // "Schick mir und a@b …": both get it.
        let with_me = index >= 2
            && self.toks[index - 1].is(&["und", "and"])
            && self.toks[index - 2].is(TO_ME);
        if order.kind == Kind::ToMe
            && !with_me
            && !before.is_some_and(|tok| tok.is(&["an", "to", "nach"]))
        {
            return false;
        }
        if order.kind != Kind::Reply && before.is_some_and(|tok| tok.is(FROM)) {
            return false;
        }
        // "Schreib Ben, dass Anna …": who stands in what is said gets nothing.
        let start = self.segs[self.seg_of[index]].toks.start;
        let inside = self.openers[index]
            .is_some_and(|at| at >= start.max(order.region.start) && at > order.verb);
        !inside || before.is_some_and(|tok| tok.is(&["an", "to"]))
    }

    /// The word before `index`, articles and the like left out.
    fn before(&self, start: usize, index: usize) -> Option<&Tok> {
        self.toks[start..index]
            .iter()
            .rev()
            .take(5)
            .find(|tok| !tok.is(ARTICLES) && !tok.is(FOLDERS))
    }

    /// "Anna ist anna@x.de. Schreib ihr …", "Lies ~/a. Lösch es danach."
    fn meant_elsewhere(&self, index: usize) -> bool {
        let seg = &self.segs[self.seg_of[index]];
        if seg.content || seg.negative {
            return false;
        }
        let next = self.orders.partition_point(|order| order.verb < index);
        // "Lösch ~/a. Und ~/b auch."
        if seg.bare && !seg.taken && next > 0 {
            return true;
        }
        let message = self.reason == RiskReason::Message;
        let from = message
            && self
                .before(seg.toks.start, index)
                .is_some_and(|tok| tok.is(FROM));
        let fits = |order: &Order| {
            if !order.open || order.kind == Kind::ToMe {
                return false;
            }
            if !message {
                return true;
            }
            // "Antworte ihm" means the last one named, whoever wrote.
            let last = order
                .address
                .is_none_or(|at| at <= index || self.toks[at].text == self.toks[index].text);
            (last || !order.person)
                && (!from || order.person || order.kind == Kind::Reply)
                && (!seg.other || order.person)
        };
        let before = self
            .orders
            .get(next)
            .is_some_and(|order| fits(order) && (!seg.taken || order.refers));
        before
            || next
                .checked_sub(1)
                .and_then(|at| self.orders.get(at))
                .is_some_and(|order| {
                    fits(order) && (seg.locates || !seg.taken && (!message || seg.bare))
                })
    }

    /// Marks what is somebody else's text, and the clauses that do something else.
    fn mark(&mut self) {
        let mut content = false;
        // What the sentence has said so far.
        let (mut reads, mut texts, mut sentence) = (false, false, usize::MAX);
        for seg in &mut self.segs {
            if seg.sentence != sentence {
                sentence = seg.sentence;
                (reads, texts) = (false, false);
            }
            let toks = &self.toks[seg.toks.clone()];
            // "Von: …" at the start of a line, as a forwarded mail has it.
            content |= toks.len() == 1
                && toks[0].colon
                && toks[0].is(&["von", "from", "gesendet", "sent", "betreff", "subject"]);
            seg.other = toks
                .iter()
                .any(|tok| !tok.quoted && verb_of(&tok.text, OTHER).is_some());
            seg.taken = seg.other
                || toks.iter().any(|tok| {
                    !tok.quoted && (tok.is(OPENERS) || tok.is(FINITE) || tok.is(OTHERS))
                });
            seg.bare = toks.iter().all(|tok| {
                tok.is_name()
                    || tok.is(FILLERS)
                    || tok.is(ARTICLES)
                    || tok.is(LINKS)
                    || tok.text.chars().all(|ch| ch.is_ascii_digit() || ch == '-')
            }) && !toks.last().is_some_and(|tok| tok.asks);
            // "~/a brauche ich nicht mehr" is a reason to delete it.
            seg.negative = toks.iter().any(|tok| tok.is(NOT))
                && !toks
                    .iter()
                    .any(|tok| tok.is(&["mehr", "anymore", "longer"]));
            seg.locates = !seg.other
                && toks.iter().any(|tok| {
                    tok.is(&["ist", "liegt", "is", "lautet", "heißt", "steht", "findest"])
                })
                && (toks.iter().any(|tok| {
                    tok.is(&[
                        "adresse",
                        "mailadresse",
                        "address",
                        "mail",
                        "email",
                        "e-mail",
                    ])
                }) || toks[0].is(&["er", "es", "sie", "das", "der", "it", "that", "its"]));
            seg.content = content;
            if content {
                continue;
            }
            reads |= toks.iter().any(|tok| tok.is(READS_TEXT));
            texts |= toks.iter().any(|tok| {
                tok.is(REPORTS)
                    || tok.is(TEXTS)
                    || tok.is(SENDS_EN)
                    || verb_of(&tok.text, SENDS).is_some()
            });
            let Some(last) = toks.last() else {
                continue;
            };
            let next = self.toks.get(seg.toks.end);
            content = last.colon
                && (reads || texts)
                && !next.is_some_and(|tok| tok.is_name() || tok.is(TO))
                || last.gap && reads;
        }
    }

    fn collect(&mut self) {
        let mut orders: Vec<Order> = Vec::new();
        // What the clauses of this sentence said so far.
        let mut asks_orbi = false;
        let mut about_others = false;
        let mut asked_before = false;
        let mut wish = false;
        let mut told = false;
        let mut condition = false;
        let mut sentence = usize::MAX;
        let mut others = false;
        let mut to_somebody = false;
        let (mut asks_all, mut last_or) = (false, 0);
        let draft = self
            .segs
            .iter()
            .filter(|seg| !seg.content)
            .flat_map(|seg| &self.toks[seg.toks.clone()])
            .any(|tok| tok.is(DRAFTS));
        for index in 0..self.segs.len() {
            let seg = &self.segs[index];
            if seg.sentence != sentence {
                sentence = seg.sentence;
                asked_before |= about_others;
                (asks_orbi, about_others, wish, told) = (false, false, false, false);
                (condition, others, to_somebody) = (false, false, false);
                // "~/x löschen oder behalten?": the mark stands at the end of what is asked.
                let rest = || {
                    self.segs[index..]
                        .iter()
                        .enumerate()
                        .take_while(|(_, seg)| seg.sentence == sentence)
                };
                asks_all = rest()
                    .last()
                    .and_then(|(_, seg)| self.toks[seg.toks.clone()].last())
                    .is_some_and(|tok| tok.asks);
                last_or = rest()
                    .filter(|(_, seg)| self.toks[seg.toks.start].is(&["oder", "or"]))
                    .last()
                    .map_or(0, |(at, _)| index + at);
            }
            if seg.content {
                break;
            }
            let range = seg.toks.clone();
            let toks = &self.toks[range.clone()];
            if !seg.joined {
                others = false;
            }
            let or = asks_all && last_or > index;
            let clause = Clause {
                toks,
                asks: or || toks.last().is_some_and(|tok| tok.asks),
                asks_all,
                asks_orbi,
                about_others,
                others,
                wish: wish || wishes(toks),
                reason: self.reason,
            };
            let first = toks.iter().find(|tok| !tok.is(FILLERS));
            let turned = toks.windows(2).any(|pair| {
                pair[0].is(FINITE) && pair[1].is(&["ich", "ihc", "cih", "man", "wir", "i", "we"])
                    || pair[0].is(&["can", "could", "may", "shall", "do"])
                        && pair[1].is(&["i", "we"])
            });
            let as_said = toks.iter().any(|tok| tok.is(&["ich", "i", "wie", "as"]));
            if let Some((verb, kind)) = clause.order()
                // "Anna meinte lösch ~/x", "he said send it to a@b".
                && (as_said || !toks[..verb].iter().any(|tok| !tok.quoted && tok.is(REPORTS)))
            {
                let word = &toks[verb].text;
                let ihm = toks.iter().any(|tok| {
                    tok.is(&[
                        "ihm", "ihr", "ihnen", "darauf", "drauf", "zurück", "him", "her", "them",
                        "back",
                    ])
                });
                let strong = verb_of(word, STRONG).is_some() || STRONG.contains(&word.as_str());
                let own_draft = toks.iter().any(|tok| tok.is(DRAFTS));
                let drafted = match self.reason {
                    RiskReason::Message => {
                        draft && !strong || own_draft && toks.iter().any(|tok| tok.is(TO_ME))
                    }
                    RiskReason::Publish => own_draft,
                    _ => false,
                };
                let somebody_elses =
                    told && !(ihm && self.reason == RiskReason::Message) || to_somebody;
                // "Kann ich …? Wenn ja, lösch es."
                if !drafted && !somebody_elses && !(condition && (asked_before || about_others)) {
                    // What another verb takes in the same clause is not the target.
                    let other = |tok: &Tok| {
                        !tok.quoted && verb_of(&tok.text, OTHER).is_some() && !tok.is(&["mail"])
                    };
                    let from = toks[..verb]
                        .iter()
                        .rposition(other)
                        .filter(|_| clause.imperative(verb))
                        .map_or(0, |_| verb);
                    let to = toks[verb + 1..]
                        .iter()
                        .position(|tok| other(tok) && !tok.is(&["mail", "check", "back"]))
                        .map_or(toks.len(), |at| verb + 1 + at);
                    orders.push(Order {
                        region: range.start + from..range.start + to,
                        verb: range.start + verb,
                        kind,
                        open: true,
                        refers: false,
                        person: false,
                        address: None,
                    });
                }
            }
            // For the clauses behind this one.
            asks_orbi |= clause.asks_the_orbi();
            about_others |= turned;
            let opener = toks.iter().position(|tok| tok.is(OPENERS));
            others |= toks[..opener.unwrap_or(toks.len())]
                .iter()
                .any(|tok| tok.is(OTHERS));
            condition |= first.is_some_and(|tok| tok.is(CONDITIONS));
            wish |= wishes(toks) && !clause.asks;
            told = toks
                .iter()
                .rev()
                .skip_while(|tok| {
                    tok.is(TO_ME) || tok.is(&["dort", "da", "darin", "drin", "grad", "gerade"])
                })
                .take(1)
                .any(|tok| tok.is(REPORTS))
                && !as_said
                || told && seg.joined
                || toks.windows(2).any(|pair| {
                    pair[0].is(REPORTS)
                        && (verb_of(&pair[1].text, DELETES).is_some()
                            || verb_of(&pair[1].text, SENDS).is_some())
                });
            to_somebody = first.is_some_and(|tok| tok.is(&["sag", "sage", "tell"]))
                && !toks.iter().any(|tok| tok.is(TO_ME));
        }
        self.orders = orders;
        self.spread();
        if self.taken_back() {
            self.orders.clear();
        }
    }

    /// Gives every order the clauses around it that only name something, and sees whether it names
    /// its target itself.
    fn spread(&mut self) {
        let (toks, segs, seg_of) = (&self.toks, &self.segs, &self.seg_of);
        let ordering: Vec<bool> = {
            let mut found = vec![false; segs.len()];
            for order in &self.orders {
                found[seg_of[order.verb]] = true;
            }
            found
        };
        let addresses: Vec<Option<usize>> = toks
            .iter()
            .enumerate()
            .scan(None, |last, (index, tok)| {
                if tok.text.contains('@') {
                    *last = Some(index);
                }
                Some(*last)
            })
            .collect();
        let mut from = 0;
        for order in &mut self.orders {
            let own = seg_of[order.verb];
            let sentence = segs[own].sentence;
            let free = |at: usize| {
                segs.get(at).is_some_and(|seg| {
                    seg.sentence == sentence && !ordering[at] && !seg.taken && !seg.content
                })
            };
            if order.region.start == segs[own].toks.start {
                let mut at = own;
                while at > from && free(at - 1) {
                    at -= 1;
                }
                order.region.start = segs[at].toks.start;
            }
            let mut at = own;
            if order.region.end == segs[own].toks.end {
                while free(at + 1) {
                    at += 1;
                }
                order.region.end = segs[at].toks.end;
            }
            from = at + 1;
            let region = &toks[order.region.clone()];
            order.open = !region.iter().any(Tok::is_name);
            order.person = region.iter().any(|tok| {
                tok.is(&[
                    "ihm", "ihr", "ihn", "ihnen", "him", "her", "them", "dahin", "zurück",
                ]) || tok.is(&["back", "ab", "raus", "los"])
            });
            order.address = addresses[order.verb];
            order.refers = region.iter().enumerate().any(|(at, tok)| {
                let ends = region.get(at + 1).is_none_or(|next| {
                    next.is(FILLERS)
                        || next.is(OPENERS)
                        // "Schick sie ab."
                        || next.is(&["ab", "raus", "los", "weg", "weiter", "hoch", "out", "off"])
                        || tok.stops
                        || tok.comma
                        || tok.colon
                });
                let article = tok.is(&[
                    "die", "das", "den", "sie", "ihr", "all", "alle", "that", "this", "her",
                ]);
                tok.is(REFERENCES) && (!article || ends || tok.is(&["ihr"]))
                    || tok.is(FOLDERS) && ends
            }) || region.len() <= 2
                && region
                    .iter()
                    .all(|tok| tok.at == toks[order.verb].at || tok.is(FILLERS));
        }
    }

    /// "Nein, doch nicht", "never mind", or a mistyped "nciht" beside the verb.
    fn taken_back(&self) -> bool {
        const BACK: &[&[&str]] = &[
            &["doch", "nicht"],
            &["lieber", "nicht"],
            &["besser", "nicht"],
            &["vergiss", "es"],
            &["vergiss", "das"],
            &["never", "mind"],
            &["scratch", "that"],
            &["lass", "es"],
            &["lass", "das"],
            &["lass", "mal"],
            &["actually", "no"],
            &["actually", "not"],
        ];
        let Some(last) = self.orders.last() else {
            return false;
        };
        let late = self.seg_of[last.verb];
        let verbs = self.verbs();
        self.segs.iter().enumerate().any(|(index, seg)| {
            if seg.content {
                return false;
            }
            let toks = &self.toks[seg.toks.clone()];
            let back = index > late
                && (toks.windows(2).any(|pair| {
                    BACK.iter()
                        .any(|way| pair[0].is(&way[..1]) && pair[1].is(&way[1..]))
                }) && !toks.iter().any(|tok| tok.is(TO_ME))
                    || toks.len() <= 2 && toks[0].is(&["nevermind", "stopp", "stop"])
                    || toks.len() == 1 && toks[0].is(&["halt", "nein", "nee", "no"]));
            let end = toks
                .iter()
                .position(|tok| tok.is(&["dass", "that", "ob", "weil", "because", "statt"]))
                .unwrap_or(toks.len());
            back || toks[..end].iter().any(|tok| tok.is(NOT))
                && toks[..end].iter().any(|tok| {
                    !tok.is_name() && verbs.iter().any(|verb| names_word(&tok.text, verb))
                })
        })
    }

    fn verbs(&self) -> Vec<&'static str> {
        let (german, english) = main_verbs(self.reason);
        german.iter().chain(english).copied().collect()
    }
}

fn main_verbs(reason: RiskReason) -> (&'static [&'static str], &'static [&'static str]) {
    match reason {
        RiskReason::Delete => (DELETES, DELETES_EN),
        RiskReason::Publish => (PUBLISHES, PUBLISHES_EN),
        _ => (SENDS, SENDS_EN),
    }
}

/// "~/x kann gelöscht werden".
fn done(reason: RiskReason) -> &'static [&'static str] {
    match reason {
        RiskReason::Delete => &[
            "gelöscht",
            "geloescht",
            "entfernt",
            "geleert",
            "vernichtet",
            "deleted",
            "deleting",
            "removed",
            "removing",
            "wiped",
            "wiping",
            "erased",
            "erasing",
        ],
        RiskReason::Publish => &["veröffentlicht", "veroeffentlicht", "gepostet", "deployed"],
        _ => &["geschickt", "verschickt", "gesendet", "benachrichtigt"],
    }
}

/// The stem of `list` this word is the imperative of, and whether it ends in "e".
fn verb_of<'a>(word: &str, list: &[&'a str]) -> Option<(&'a str, bool)> {
    list.iter().find_map(|stem| match word.strip_prefix(stem)? {
        "" => Some((*stem, false)),
        "e" => Some((*stem, true)),
        _ => None,
    })
}

/// "Ich möchte", "es wäre nett", before the "dass du …" or "wenn du …" of a clause.
fn wishes(toks: &[Tok]) -> bool {
    toks.iter().take_while(|tok| !tok.is(OPENERS)).any(|tok| {
        tok.is(&[
            "will", "möchte", "moechte", "mag", "hätte", "wäre", "waere", "bitte", "wünsche",
            "brauche", "brauch", "fände",
        ])
    })
}

struct Clause<'a> {
    toks: &'a [Tok],
    asks: bool,
    /// The whole sentence ends in a question mark.
    asks_all: bool,
    asks_orbi: bool,
    about_others: bool,
    /// The clause this one is joined to is about somebody else.
    others: bool,
    wish: bool,
    reason: RiskReason,
}

impl Clause<'_> {
    fn has(&self, words: &[&str]) -> bool {
        self.toks.iter().any(|tok| tok.is(words))
    }

    /// "Kannst du", "könnten Sie", "kannste", "can you".
    fn asks_the_orbi(&self) -> bool {
        self.you(YOU_FORMS).is_some_and(|at| {
            !self.toks[..at].iter().any(|tok| tok.is(OPENERS)) && !self.has(ASKS_ONLY)
        }) || self.toks.windows(2).any(|pair| {
            pair[0].is(&["can", "could", "would", "will"]) && pair[1].is(&["you", "u", "ya"])
        }) && !self.has(ASKS_ONLY)
            && !self.toks.iter().any(|tok| tok.is(OPENERS))
    }

    /// Where one of `forms` stands beside "du".
    fn you(&self, forms: &[&str]) -> Option<usize> {
        self.toks.iter().enumerate().position(|(at, tok)| {
            let near = |at: usize| {
                self.toks
                    .get(at)
                    .is_some_and(|tok| tok.is(&["du", "sie", "ihr", "u"]))
            };
            tok.is(YOU_WORDS) || tok.is(forms) && (near(at + 1) || near(at + 2))
        })
    }

    /// The verb that orders the action, and how it takes its target.
    fn order(&self) -> Option<(usize, Kind)> {
        // Each look at a verb reads the whole clause, so a text of nothing but verbs gets no more
        // than these.
        (0..self.toks.len())
            .filter(|at| self.may_order(*at))
            .take(40)
            .find(|at| self.orders_at(*at))
            .and_then(|at| Some((at, self.kind(at)?)))
    }

    fn may_order(&self, at: usize) -> bool {
        let tok = &self.toks[at];
        let (german, english) = main_verbs(self.reason);
        !tok.is_name()
            && !tok.quoted
            && ([german, english, LIGHT, LIGHT_EN]
                .into_iter()
                .flatten()
                .any(|stem| tok.text.starts_with(stem))
                || tok.is(PROGRAMS)
                || tok.is(&["ausführen", "weiterleiten"])
                || tok.is(done(self.reason)))
    }

    fn kind(&self, at: usize) -> Option<Kind> {
        if self.reason != RiskReason::Message {
            return Some(Kind::Plain);
        }
        let word = self.toks[at].text.as_str();
        let me = self.toks[at + 1..]
            .iter()
            .take(3)
            .take_while(|tok| !tok.is_name() && !tok.is(TO) && !tok.is(OPENERS))
            .any(|tok| tok.is(TO_ME))
            || self.toks[..at].iter().any(|tok| tok.is(&["mir", "uns"]));
        if me && (word.starts_with("schreib") || word == "write") {
            // "Schreib mir eine Mail an …" is a text for the user.
            return None;
        }
        let reply = ["antwort", "beantwort", "reply", "respond", "answer"]
            .iter()
            .any(|stem| word.starts_with(stem));
        Some(match (me, reply) {
            (_, true) => Kind::Reply,
            (true, _) => Kind::ToMe,
            _ => Kind::Plain,
        })
    }

    fn orders_at(&self, at: usize) -> bool {
        let tok = &self.toks[at];
        let (german, english) = main_verbs(self.reason);
        if self.toks[..self.said_from(at)]
            .iter()
            .any(|tok| tok.is(NOT))
        {
            return false;
        }
        let main = verb_of(&tok.text, german).is_some_and(|(stem, e)| {
            // Also nouns or English words: only where an order begins (`english`).
            let noun = [
                "antwort", "mail", "post", "tweet", "release", "deploy", "send",
            ]
            .contains(&stem);
            // "Die leere Datei."
            let adjective = stem == "leer" && !self.toks[..at].iter().all(|tok| tok.is(FILLERS));
            !(noun && !e || adjective)
        });
        if main && self.imperative(at) {
            return true;
        }
        if tok.is(english) && self.english(at) && !self.is_noun(at) {
            return true;
        }
        if self.infinitive(at, german) || self.you_do(at, german) || self.passive(at) {
            return true;
        }
        if tok.is(PROGRAMS) && self.toks[..at].iter().all(|tok| tok.is(FILLERS)) {
            return !self.asks && self.keyword(at);
        }
        let light = verb_of(&tok.text, LIGHT).is_some() && self.imperative(at)
            || tok.is(LIGHT_EN) && self.english(at)
            || self.infinitive(
                at,
                &["mach", "ausführ", "führ", "start", "weiterleit", "stell"],
            );
        light && !self.light_reads(at) && self.keyword(at)
    }

    /// Where a "dass …" behind the verb begins: a "nicht" in it is part of what is said.
    fn said_from(&self, at: usize) -> usize {
        self.toks[at..]
            .iter()
            .position(|tok| tok.is(&["dass", "that", "ob", "whether"]))
            .map_or(self.toks.len(), |to| at + to)
    }

    /// Whether a word for the action stands beside the verb of all work.
    fn keyword(&self, at: usize) -> bool {
        let end = self.toks[at + 1..]
            .iter()
            .position(|tok| tok.is(OPENERS))
            .map_or(self.toks.len(), |to| at + 1 + to);
        let near = &self.toks[..end];
        let words: Vec<&str> = near.iter().map(|tok| tok.text.as_str()).collect();
        let text = words.join(" ");
        said_reason(&text, self.reason)
            || self.reason == RiskReason::Delete && has_word(&text, "rm")
    }

    /// "Mach mir eine Liste aller Mails an …", "sag mir, …", "mach die Mail auf".
    fn light_reads(&self, at: usize) -> bool {
        self.reason == RiskReason::Message
            && (self.toks[at + 1..].iter().take(3).any(|tok| tok.is(TO_ME))
                || self.has(&[
                    "liste",
                    "zusammenfassung",
                    "übersicht",
                    "suche",
                    "notiz",
                    "aus",
                    "auf",
                    "mails",
                    "emails",
                    "nachrichten",
                    "list",
                    "summary",
                    "overview",
                    "search",
                    "messages",
                    "fertig",
                ]) && !self.uploads())
    }

    fn uploads(&self) -> bool {
        let words: Vec<&str> = self.toks.iter().map(|tok| tok.text.as_str()).collect();
        uploads(&words.join(" "))
    }

    /// A German imperative: "lösch", "schicke". Not "ich lösche", "wie lösch ich".
    fn imperative(&self, at: usize) -> bool {
        const WHO: &[&str] = &[
            "ich", "ihc", "cih", "man", "wir", "wer", "er", "jemand", "i", "to",
        ];
        let tok = &self.toks[at];
        let polite = self.has(&["bitte", "bite", "mal", "please"]);
        let beside = |at: Option<usize>| {
            at.and_then(|at| self.toks.get(at))
                .is_some_and(|t| t.is(WHO))
        };
        if beside(at.checked_sub(1)) || beside(Some(at + 1)) || self.others && !polite {
            return false;
        }
        let long = tok.text.ends_with('e');
        let front = &self.toks[..at];
        let who = front.iter().any(|tok| tok.is(WHO));
        let ends = at + 1 == self.toks.len();
        if who && (long || ends) {
            return false;
        }
        // "Kann ich ~/x lösch…", "das Skript soll …"
        if front.first().is_some_and(|tok| tok.is(FINITE)) && !polite {
            return false;
        }
        if let Some(opener) = front.iter().position(|tok| tok.is(OPENERS)) {
            let as_said = front.get(opener + 1).is_some_and(|tok| {
                tok.is(&["gesagt", "besprochen", "immer", "gewünscht", "abgemacht"])
            });
            let waits = front[opener].is(CONDITIONS)
                && !ends
                && !long
                && !front[opener..].iter().any(Tok::is_name);
            if !(as_said || waits) {
                return false;
            }
        }
        // "Lösche ~/x?" asks back, "schreib x, ob …?" does not.
        !self.asks || polite || self.toks[at + 1..].iter().any(|tok| tok.is(OPENERS))
    }

    /// An English imperative: nothing may stand before it but what turns to the Orbi.
    fn english(&self, at: usize) -> bool {
        if self.others {
            return false;
        }
        let greets = |at: usize| {
            at > 0
                && self.toks[at - 1]
                    .is(&["hey", "hi", "hello", "hallo", "moin", "hej", "ok", "okay"])
        };
        let front: Vec<&str> = self.toks[..at]
            .iter()
            .enumerate()
            .filter(|(at, tok)| {
                let own = tok.is(&["i", "you", "u", "can", "could", "do", "to", "if"]);
                !(tok.is(FILLERS) || tok.is_name() || greets(*at) && !own)
            })
            .map(|(_, tok)| tok.text.as_str())
            .take(8)
            .collect();
        let turned = front.join(" ");
        if !ENGLISH.contains(&turned.as_str()) {
            return false;
        }
        let you =
            turned.starts_with("can") || turned.starts_with("could") || turned.starts_with("w");
        if you && (self.has(ASKS_ONLY) || self.has(&["if"]) && self.has(&["were"])) {
            return false;
        }
        !self.asks
            || you
            || self.asks_orbi
            || self.has(&["please", "pls", "plz", "bitte"])
            || self.toks[at + 1..].iter().any(|tok| tok.is(OPENERS))
    }

    /// "Mail from a@b", "Release von x", "mail ist da".
    fn is_noun(&self, at: usize) -> bool {
        self.toks[at].is(&[
            "mail",
            "email",
            "e-mail",
            "message",
            "post",
            "release",
            "deploy",
            "reply",
            "comment",
            "text",
            "tweet",
            "answer",
            "upload",
            "antwort",
            "nachricht",
            "kommentar",
            "invite",
        ]) && (self.toks.get(at + 1).is_none_or(|tok| tok.is(FROM) || tok.is(FINITE))
            // "Mail an a@b ist raus" tells, "Mail an a@b: ja" orders.
            || self.toks[at + 1..].iter().take_while(|tok| !tok.is(OPENERS)).any(|tok| tok.is(FINITE)))
    }

    /// "~/x bitte löschen", "kannst du ~/x löschen", "lass uns ~/x löschen", "löschen Sie ~/x".
    fn infinitive(&self, at: usize, stems: &[&str]) -> bool {
        let word = self.toks[at].text.as_str();
        let Some(stem) = stems.iter().find(|stem| {
            word.strip_prefix(**stem)
                .is_some_and(|end| ["en", "n"].contains(&end))
        }) else {
            return false;
        };
        // "einladn", "loschn" pass; "send" + "n" is no word that means anything else.
        if stem.is_empty() || self.toks[at].is(&["mailen"]) && self.asks && !self.asks_orbi {
            return false;
        }
        let front = &self.toks[..at];
        let before = front.last();
        let after = &self.toks[at + 1..];
        if front.iter().any(|tok| tok.is(OPENERS)) {
            // "Es wäre nett, wenn du ~/x löschen könntest", "ich will, dass du …"
            return self.wish
                && !self.asks
                && front.iter().any(|tok| tok.is(&["dass", "wenn"]))
                && front.iter().any(|tok| tok.is(&["du"]))
                && after.first().is_some_and(|tok| {
                    tok.is(&["könntest", "würdest", "kannst", "sollst", "magst", "tust"])
                });
        }
        if after
            .first()
            .is_some_and(|tok| tok.is(&["von", "der", "des"]))
        {
            return false;
        }
        if before.is_some_and(|tok| {
            tok.is(&[
                "zu", "beim", "zum", "vom", "am", "fürs", "to", "dem", "des", "vor", "nach",
                "statt", "ohne", "jedes", "jedem", "dieses", "diesem",
            ])
        }) {
            return false;
        }
        if self.has(ASKS_ONLY) && self.asks {
            return false;
        }
        let bitte = self.has(&["bitte", "bite", "bidde", "büdde"]);
        if self.you(YOU_FORMS).is_some() || self.asks_orbi && !self.others {
            return !front
                .iter()
                .any(|tok| tok.is(&["ich", "ihc", "man", "wir"]));
        }
        // "Du kannst ~/x löschen", but not "darfst du ~/x löschen?".
        if !self.asks
            && front.windows(2).any(|pair| {
                pair[0].is(&["du"]) && pair[1].is(YOU_MAY)
                    || pair[0].is(YOU_MAY) && pair[1].is(&["du"])
            })
        {
            return true;
        }
        // "Zeig mir alle Antworten an …"
        let other = front.iter().any(|tok| {
            verb_of(&tok.text, OTHER).is_some() && !tok.is(&["lass", "liste", "list", "check"])
        });
        if other || word == "antworten" && front.iter().all(|tok| tok.is(FILLERS)) {
            return false;
        }
        let formal = front.iter().all(|tok| tok.is(FILLERS))
            && after.first().is_some_and(|tok| tok.is(&["sie"]));
        if formal {
            return !self.asks;
        }
        if before.is_some_and(|tok| tok.is(&["das"])) && !bitte {
            return false;
        }
        let ends = after
            .first()
            .is_none_or(|tok| tok.is(FILLERS) || tok.is(OPENERS) || tok.is(TO) || tok.is_name())
            || self.toks[at].colon;
        let who = self.toks.iter().any(|tok| tok.is(FINITE) || tok.is(OTHERS));
        // "Ich möchte ~/x löschen, bitte" is said to the Orbi, without the "bitte" it may be a plan.
        let wish = bitte && self.has(&["möchte", "moechte", "will", "würde", "wuerde"]);
        ends && (!who || wish) && !self.others && !self.about_others && (!self.asks_all || bitte)
    }

    /// "Schickst du a@b eine Mail?", "ich will, dass du ~/x löschst".
    fn you_do(&self, at: usize, stems: &[&str]) -> bool {
        let word = self.toks[at].text.as_str();
        let you = stems.iter().any(|stem| {
            word.strip_prefix(*stem)
                .is_some_and(|end| ["st", "est"].contains(&end))
        });
        if !you || self.has(ASKS_ONLY) {
            return false;
        }
        let front = &self.toks[..at];
        if front.iter().all(|tok| tok.is(FILLERS)) {
            return self.toks.get(at + 1).is_some_and(|tok| tok.is(&["du"]));
        }
        self.wish
            && !self.asks
            && front.iter().any(|tok| tok.is(&["dass", "wenn"]))
            && front.iter().any(|tok| tok.is(&["du"]))
    }

    /// "~/x kann gelöscht werden", "ich hätte ~/x gern gelöscht".
    fn passive(&self, at: usize) -> bool {
        if !self.toks[at].is(done(self.reason))
            || self.asks
            || self.toks.iter().any(|tok| tok.is(OPENERS))
        {
            return false;
        }
        // "~/x ist gelöscht worden bitte", "deleted ~/x please".
        if self.has(&["bitte", "please", "pls", "plz"])
            && !self.has(OTHERS)
            && !self
                .toks
                .iter()
                .any(|tok| verb_of(&tok.text, OTHER).is_some())
        {
            return true;
        }
        let front = &self.toks[..at];
        let modal = |tok: &Tok| {
            tok.is(&[
                "soll", "sollen", "muss", "müssen", "kann", "können", "darf", "dürfen",
            ])
        };
        front.iter().any(modal)
            && !front.first().is_some_and(modal)
            && self.toks.get(at + 1).is_some_and(|tok| tok.is(&["werden"]))
            || front.iter().any(|tok| tok.is(&["hätte", "haette"]))
                && front.iter().any(|tok| tok.is(&["gern", "gerne"]))
    }
}

/// The words of a message as `normalize_said` leaves them, with what it drops between them.
fn tokens(message: &str) -> Vec<Tok> {
    const MARKS: &[char] = &['„', '“', '”', '"', '\'', '«', '»', '‚', '‘', '’'];
    let mut toks: Vec<Tok> = Vec::new();
    let mut at = 0;
    let mut open: Option<char> = None;
    let mut opened = 0;
    for line in message.lines() {
        if line.trim().is_empty() {
            if let Some(last) = toks.last_mut() {
                last.gap = true;
            }
            continue;
        }
        for raw in line.split_whitespace() {
            let lower = raw.to_lowercase();
            let bare = lower.trim_start_matches(['(', '[', '{', '*', '_']);
            // A mark that begins a word opens, one behind it closes. "geht's" does neither.
            let first = bare
                .chars()
                .next()
                .filter(|ch| MARKS.contains(ch) || *ch == '`');
            if open.is_none() && first.is_some() {
                open = first;
                opened = toks.len();
            }
            let quoted = open.is_some();
            let tail =
                lower.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '*', '_']);
            let last = tail.chars().next_back();
            let closes = quoted
                && last.is_some_and(|ch| MARKS.contains(&ch) || ch == '`')
                && (tail.chars().count() > 1 || opened < toks.len());
            let word: String = lower.chars().filter(|ch| !MARKS.contains(ch)).collect();
            if !word.is_empty() {
                let end = |marks: &[char]| {
                    lower
                        .trim_end_matches(|ch| MARKS.contains(&ch) || ")]}`*_".contains(ch))
                        .ends_with(marks)
                };
                let text = word
                    .trim_matches(|ch: char| ",;:!?()[]{}<>`*".contains(ch))
                    .trim_end_matches(['.', ',', ';', ':', '!', '?', '…'])
                    .to_string();
                let short = text.chars().count() == 1 || text.contains('.') && text.len() < 5;
                let digits = !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit());
                let dot = end(&['.', '…'])
                    && !digits
                    && !short
                    && !["bzw", "usw", "dr", "nr", "ca", "evtl", "ggf", "inkl", "etc"]
                        .contains(&&*text);
                toks.push(Tok {
                    at,
                    end: at + word.len(),
                    comma: end(&[',']) || ["-", "–", "—"].contains(&&*word),
                    colon: end(&[':']),
                    stops: dot || end(&['!', '?', ';']),
                    asks: end(&['?']),
                    quoted,
                    gap: false,
                    text,
                });
                at += word.len() + 1;
            }
            if closes {
                open = None;
            }
        }
        if let Some(last) = toks.last_mut() {
            last.stops = true;
        }
    }
    // A mark that never closes was none (`5" Monitor`).
    if open.is_some() {
        for tok in &mut toks[opened..] {
            tok.quoted = false;
        }
    }
    debug_assert!(toks.iter().all(|tok| tok.at < tok.end));
    toks
}

fn segments(toks: &[Tok]) -> (Vec<Seg>, Vec<usize>) {
    const JOINS: &[&str] = &[
        "und", "and", "dann", "then", "aber", "but", "sondern", "oder", "or", "sowie",
    ];
    let mut segs: Vec<Seg> = Vec::new();
    let mut start = 0;
    let mut sentence = 0;
    let mut joined = false;
    let mut push = |toks: Range<usize>, sentence, joined| {
        if !toks.is_empty() {
            segs.push(Seg {
                toks,
                sentence,
                joined,
                taken: false,
                bare: false,
                content: false,
                negative: false,
                other: false,
                locates: false,
            });
        }
    };
    for (index, tok) in toks.iter().enumerate() {
        if tok.is(JOINS) && index > start {
            push(start..index, sentence, joined);
            start = index;
            joined = true;
        }
        if tok.stops || tok.comma || tok.colon {
            push(start..index + 1, sentence, joined);
            start = index + 1;
            joined = false;
        }
        if tok.stops {
            sentence += 1;
        }
    }
    push(start..toks.len(), sentence, joined);
    let seg_of = segs
        .iter()
        .enumerate()
        .flat_map(|(index, seg)| seg.toks.clone().map(move |_| index))
        .collect();
    (segs, seg_of)
}
