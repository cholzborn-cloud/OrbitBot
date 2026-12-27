//! Plain German sentences for the live "what is the Orbi doing right now" line.
//!
//! Every harness reports a tool name and a short detail (a command, a path, a search
//! text). `phrase` turns that into one friendly sentence. It never shows commands,
//! tool names or JSON; a file or search text appears only when it is short and harmless.
//! What the Orbi itself said it is doing passes `own_sentence`; which of the two the line
//! shows, and for how long, decides `live_line.rs`.

pub const THINKING: &str = "Ich denke nach";
pub const WRITING: &str = "Ich schreibe die Antwort";
pub const NOTING: &str = "Ich notiere mir den Stand";
pub const FALLBACK: &str = "Ich bin an deiner Sache dran";
/// The step of a `botctl say`.
pub const SAYING: &str = "Ich schreibe dir";
/// The step of a `botctl ask` whose recipient is not known.
pub const ASKING: &str = "Ich frage einen anderen Orbi";
/// A card is open and the run waits for the user's tap.
pub const WAITING_USER: &str = "Wartet auf dich";
/// No run slot is free (`MAX_CONCURRENT_RUNS`): the next turn waits for another Orbi to finish.
pub const WAITING_SLOT: &str = "Wartet, bis ein anderer Orbi fertig ist";
/// A new server still builds the computer of the Orbis (`setup_wait.rs`).
pub const WAITING_SETUP: &str = "Wartet, bis der Computer eingerichtet ist";

/// How much a fixed sentence tells: decides what may replace what in the line (`live_line.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    /// Says next to nothing about the task (a program, some files, thinking).
    Weak,
    /// Says what kind of work it is.
    Plain,
    /// Something in the user's name or a question to them: worth seeing over the topic.
    Strong,
}

pub fn weight(sentence: &str) -> Weight {
    const STRONG: [&str; 5] = [
        "Ich schreibe eine E-Mail",
        "Ich schreibe eine Nachricht",
        "Ich trage einen Termin ein",
        "Ich frage dich um Erlaubnis",
        "Ich bitte dich um Hilfe",
    ];
    const WEAK: [&str; 14] = [
        THINKING,
        WRITING,
        NOTING,
        FALLBACK,
        "Ich suche in Dateien",
        "Ich suche die passenden Dateien",
        "Ich schaue in einen Ordner",
        "Ich schaue mir Dateien an",
        "Ich sortiere Dateien",
        "Ich räume Dateien auf",
        "Ich öffne eine Datei",
        "Ich lasse ein kleines Programm laufen",
        "Ich warte kurz",
        "Ich schaue mir ein Bildschirmfoto an",
    ];
    if STRONG.contains(&sentence) {
        Weight::Strong
    } else if WEAK.contains(&sentence) {
        Weight::Weak
    } else {
        Weight::Plain
    }
}

/// The first sentence of a turn, before the Orbi did or said anything: only what is certain,
/// from who started it.
pub fn start(origin: &str) -> &'static str {
    match origin {
        "user" | "group" => "Ich lese deine Nachricht",
        "routine" => "Ich kümmere mich um deine Routine",
        "agent" => "Ich lese den Auftrag eines anderen Orbis",
        _ => "Ich mache mich an die Arbeit",
    }
}

/// The longest sentence of its own the line shows.
pub const OWN_MAX: usize = 90;

/// A sentence the Orbi wrote about what it is doing (`botctl task now`), as the live line shows it.
/// It is free model text, so anything that could be a command, a path, an address, a secret or
/// copied from elsewhere drops the whole sentence; nothing is cut out of it. The caller masks
/// vault values first and drops a sentence the mask changed.
pub fn own_sentence(text: &str) -> Option<String> {
    let text = text.trim();
    let length = text.chars().count();
    if !(8..=OWN_MAX).contains(&length)
        || text.chars().any(|c| {
            c.is_control()
                || "/\\`<>{}[]|$=@*_#?:~^".contains(c)
                || matches!(c, '\u{2028}' | '\u{2029}')
        })
    {
        return None;
    }
    let mut first_person = false;
    for word in text.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let lower = word.to_lowercase();
        // A file or a host ("a.pdf", "bahn.de"); "28.12" and "z.B" stay.
        let parts: Vec<&str> = word.split('.').collect();
        let address = parts.len() > 1
            && parts
                .iter()
                .any(|part| part.chars().count() > 1 && part.chars().any(char::is_alphabetic));
        let digits = word.chars().filter(char::is_ascii_digit).count();
        let token = digits >= 6
            || (digits > 0 && word.chars().count() >= 12 && word.chars().any(char::is_alphabetic))
            || lower.starts_with("sk-");
        let internal = ["botctl", "mcp", "untrusted", "passwort", "password"]
            .iter()
            .any(|name| lower.contains(name));
        // A report about what is done is no "what I am doing".
        if address || token || internal || matches!(lower.as_str(), "habe" | "hab" | "have") {
            return None;
        }
        if lower.ends_with("'ve") || lower.ends_with("’ve") {
            return None;
        }
        first_person |= matches!(
            lower.as_str(),
            "ich" | "i" | "i'm" | "i’m" | "i'll" | "i’ll"
        );
    }
    let body = text.trim_end_matches(['.', '!', '…', ' ']);
    first_person.then(|| format!("{body} …"))
}

/// The verbs of an announcement whose object is the topic (compare, look for, plan …).
const TOPIC_VERBS: [&str; 9] = [
    "suche",
    "such",
    "vergleiche",
    "prüfe",
    "plane",
    "buche",
    "erstelle",
    "baue",
    "recherchiere",
];

/// A German object that starts with one of these is a place or a means, not the topic.
const PREPOSITIONS: [&str; 14] = [
    "in", "im", "auf", "bei", "für", "mit", "zu", "zum", "zur", "an", "am", "von", "aus", "unter",
];

/// What follows the verb, without filler words, a second clause and a separable particle.
fn object<'a>(rest: &[&'a str]) -> Option<Vec<&'a str>> {
    let filler = |w: &&str| {
        matches!(
            *w,
            "dir" | "jetzt" | "gleich" | "mal" | "kurz" | "nun" | "dafür" | "now" | "you"
        )
    };
    let mut rest: Vec<&str> = rest.iter().copied().skip_while(|w| filler(&w)).collect();
    if let Some(and) = rest.iter().position(|w| matches!(*w, "und" | "and")) {
        rest.truncate(and);
    }
    while rest.last().is_some_and(|w| {
        matches!(
            *w,
            "raus" | "heraus" | "zusammen" | "aus" | "nach" | "an" | "durch"
        )
    }) {
        rest.pop();
    }
    (1..=8).contains(&rest.len()).then_some(rest)
}

/// The topic of the Orbi's announcement, as a short sentence of the line's own: the object
/// after a known verb, in other words than the announcement. No model, and `None` whenever
/// that is not clear. The announcement passes `own_sentence` first, so nothing risky is quoted.
pub fn subject(announcement: &str) -> Option<String> {
    // The announcement's first sentence.
    let first = announcement.trim().split_inclusive(['.', '!']).next()?;
    let clean = own_sentence(first)?;
    let clean = clean.trim_end_matches(['…', ' ']);
    let clean = clean.split(", ").next()?;
    let words: Vec<&str> = clean.split_whitespace().collect();
    match words.as_slice() {
        ["Ich", verb, rest @ ..] if TOPIC_VERBS.contains(verb) => {
            let rest = object(rest)?;
            // What is looked for stands after "nach", wherever the search happens.
            let after = rest.iter().position(|w| *w == "nach");
            let thing = match after {
                Some(at) if matches!(*verb, "suche" | "such" | "recherchiere") => &rest[at + 1..],
                Some(_) => return None,
                None if rest.first().is_some_and(|w| PREPOSITIONS.contains(w)) => return None,
                None => &rest[..],
            };
            // A German object holds a noun.
            if !thing.iter().any(|w| w.starts_with(char::is_uppercase)) {
                return None;
            }
            let thing = thing.join(" ");
            Some(match after {
                Some(_) => format!("Ich bin auf der Suche nach {thing} …"),
                None => format!("Ich kümmere mich um {thing} …"),
            })
        }
        ["I'm" | "I’m" | "I'll" | "I’ll", verb, rest @ ..] => match *verb {
            "searching" | "looking" | "search" | "look" => match rest {
                ["for", thing @ ..] => {
                    Some(format!("I’m looking for {} …", object(thing)?.join(" ")))
                }
                _ => None,
            },
            "comparing" | "checking" | "planning" | "booking" | "compare" | "check" | "plan"
            | "book" => Some(format!("I’m on {} …", object(rest)?.join(" "))),
            _ => None,
        },
        _ => None,
    }
}

/// "Ich frage Rico": the recipient of a `botctl ask`, only when it is one of `names`. Its
/// switches (`--new`, `--step N`, `--say "…"`) stand before the name.
pub fn asked(command: &str, names: &[String]) -> Option<String> {
    let (_, mut rest) = command.split_once("botctl ask ")?;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("--new ") {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("--step ") {
            rest = after.trim_start().split_once(' ')?.1;
        } else if let Some(after) = rest.strip_prefix("--say ") {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest = after[1..].split_once(quote)?.1;
        } else {
            break;
        }
    }
    let rest = rest.trim_start_matches(['"', '\'']);
    names
        .iter()
        .filter(|name| {
            rest.strip_prefix(name.as_str())
                .is_some_and(|after| after.is_empty() || after.starts_with([' ', '"', '\'']))
        })
        .max_by_key(|name| name.len())
        .map(|name| format!("Ich frage {name}"))
}

/// The topic a web search gives: its words, for the steps after it that say nearly nothing.
pub fn search_subject(step: &str) -> Option<String> {
    let (lead, rest) = step.split_once('„')?;
    let query = rest
        .strip_suffix('“')
        .filter(|_| lead.contains("Internet"))?;
    Some(format!("Ich bin noch bei „{query}“ …"))
}

/// Search words the line may quote: no address, no key, no code.
fn quotable(query: &str) -> bool {
    !query.contains("://")
        && !query.contains(['?', '=', '@', '&', '\\', '$', '{', '}', '<', '>', '|', '`'])
        && !query.split_whitespace().any(|word| {
            let digits = word.chars().filter(char::is_ascii_digit).count();
            word.starts_with('/')
                || digits >= 6
                || (digits > 0
                    && word.chars().count() >= 16
                    && word.chars().any(char::is_alphabetic))
                || word.to_lowercase().starts_with("sk-")
        })
}

/// One short German sentence for a tool call. Empty: the call only tells the line what to
/// say (`botctl task now`) and is no step of its own.
pub fn phrase(name: &str, detail: &str) -> String {
    let n = name.to_lowercase();
    let detail = detail.trim();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if let Some(rest) = n.strip_prefix("mcp__") {
        let (server, tool) = rest.split_once("__").unwrap_or((rest, ""));
        return service(server, tool).unwrap_or_else(|| FALLBACK.into());
    }
    if n.contains("mcp") {
        // Codex reports "server.tool" as the detail.
        let (server, tool) = detail.split_once('.').unwrap_or((detail, ""));
        return service(server, tool).unwrap_or_else(|| FALLBACK.into());
    }
    if has(&["bash", "shell", "command", "terminal", "exec"]) {
        return shell(detail);
    }
    if has(&["todo", "plan"]) {
        return "Ich plane die nächsten Schritte".into();
    }
    if n == "task" || has(&["agent"]) {
        return "Ich hole mir einen Helfer dazu".into();
    }
    if has(&["websearch", "web_search", "search_web", "google"]) {
        return web_search(detail);
    }
    if has(&["fetch", "url", "browse_url", "webpage"]) {
        return open_page(detail);
    }
    if has(&["browser", "playwright", "puppeteer", "navigate", "click"]) {
        return "Ich bin im Browser unterwegs".into();
    }
    if has(&["screenshot", "computer", "screen"]) {
        return "Ich schaue auf den Bildschirm".into();
    }
    if has(&["delete", "remove"]) {
        return file("lösche", "eine Datei", detail);
    }
    if has(&["write", "create", "save"]) {
        return file("speichere", "eine Datei", detail);
    }
    if has(&["edit", "patch", "replace", "file_change"]) {
        return file("bearbeite", "eine Datei", detail);
    }
    if has(&["read", "view", "open"]) {
        return file("öffne", "eine Datei", detail);
    }
    if has(&["grep", "search"]) {
        return "Ich suche in Dateien".into();
    }
    if has(&["glob", "find"]) {
        return "Ich suche die passenden Dateien".into();
    }
    if n == "ls" || has(&["list", "dir", "tree"]) {
        return "Ich schaue in einen Ordner".into();
    }
    if has(&["reason", "think"]) {
        return THINKING.into();
    }
    FALLBACK.into()
}

/// The one who speaks in the sentences about files.
const ME: &str = "Ich";

/// "Ich öffne die Datei Bericht.pdf": only the file name, never the folder.
fn file(verb: &str, unknown: &str, path: &str) -> String {
    match base_name(path) {
        Some(name) if protected(&name) => format!("{ME} {verb} eine geschützte Datei"),
        // The Orbi's own memory files are its notes to the user, not files with a name.
        Some(name) if ["USER.md", "MEMORY.md", "CORE.md", "SKILL.md"].contains(&name.as_str()) => {
            match verb {
                "öffne" => "Ich lese in meinen Notizen".into(),
                _ => "Ich schreibe in meine Notizen".into(),
            }
        }
        // Temporary and screenshot files have machine names (`1796756228625-0.png`, `s1.png`):
        // they say nothing to the user, so the step names the kind, not the file.
        Some(name) if scratch_image(&name, path) && verb == "öffne" => {
            "Ich schaue mir ein Bildschirmfoto an".into()
        }
        Some(name) if scratch_name(&name) => format!("{ME} {verb} {unknown}"),
        Some(name) => format!("{ME} {verb} die Datei {name}"),
        None => format!("{ME} {verb} {unknown}"),
    }
}

fn base_name(path: &str) -> Option<String> {
    let path = path.trim().trim_matches(['"', '\'']);
    if path.is_empty() || path.contains(['{', '}']) {
        return None;
    }
    let name: String = path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())?
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (!name.is_empty()).then(|| clip(&name, 38))
}

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tiff"];

fn stem_and_extension(name: &str) -> (&str, &str) {
    name.rsplit_once('.').unwrap_or((name, ""))
}

/// A name made by a machine: only digits and separators (a timestamp, `0001`, `1796756228625-0`).
fn scratch_name(name: &str) -> bool {
    let (stem, _) = stem_and_extension(name);
    stem.chars().filter(char::is_ascii_digit).count() >= 4
        && stem
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// Folders (a whole path segment) in which the Orbi keeps the pictures it takes to look at:
/// `/tmp`, the check folders, and what `botctl` writes (`/tmp/orbitbot-mac-ui`).
const SCRATCH_FOLDERS: &[&str] = &["tmp", "check", "checks", "check-images", "orbitbot-mac-ui"];

/// A picture the Orbi took to look at: a machine name (digits only, optionally with `-N`), a
/// screenshot name (`s1.png`, `Screenshot ….png`, `Bildschirmfoto ….png`, `orbitbot-screen.png`),
/// or any picture inside a scratch folder. A named picture elsewhere (`Plan2.png`, a path with
/// `checkout` in it) stays a named file.
fn scratch_image(name: &str, path: &str) -> bool {
    let (stem, extension) = stem_and_extension(name);
    if !IMAGE_EXTENSIONS.contains(&extension.to_lowercase().as_str()) {
        return false;
    }
    let lower = name.to_lowercase();
    let short_numbered = stem
        .strip_prefix(['s', 'S'])
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
    let path = path.trim().trim_matches(['"', '\'']);
    let mut segments: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    segments.pop(); // the file name itself is no folder
    let scratch_folder = segments
        .iter()
        .any(|segment| SCRATCH_FOLDERS.contains(&segment.to_lowercase().as_str()));
    scratch_name(name)
        || short_numbered
        || scratch_folder
        || [
            "screenshot",
            "bildschirmfoto",
            "screen shot",
            "pruefbild",
            "prüfbild",
            "orbitbot-screen",
        ]
        .iter()
        .any(|word| lower.starts_with(word))
}

/// Names that hint at passwords or keys are not shown.
fn protected(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with(".env")
        || [
            "secret",
            "credential",
            "password",
            "passwort",
            "token",
            "id_rsa",
            "id_ed25519",
            ".pem",
            ".key",
            "keychain",
            "vault",
            "apikey",
            "api_key",
        ]
        .iter()
        .any(|w| n.contains(w))
}

fn clip(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        text
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

fn web_search(query: &str) -> String {
    let query = clip(query.trim().trim_matches(['"', '\'']), 45);
    if query.is_empty() || !quotable(&query) {
        "Ich suche im Internet".into()
    } else {
        format!("Ich suche im Internet nach „{query}“")
    }
}

/// "Ich schaue auf example.com nach": the host only, no path or parameters.
fn open_page(url: &str) -> String {
    match host(url) {
        Some(host) => format!("Ich schaue auf {host} nach"),
        None => "Ich schaue mir eine Webseite an".into(),
    }
}

fn host(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    // The authority ends at the first `/`, `?` or `#`; an `@` after it belongs to the path.
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = authority.split(':').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let valid = host.contains('.')
        && host.len() <= 60
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    valid.then(|| host.to_lowercase())
}

/// Commands the Orbi runs in the shell: say what they are for, never show them. A chain
/// (`cd … && rm -rf … && pip install …`, `cat > x.scpt <<EOF … EOF; botctl mac run …`) is
/// named by its main step, not by the preparation before it: every part gets a rank and the
/// highest wins, the first one on a tie. Heredoc bodies are file content, not commands.
fn shell(command: &str) -> String {
    let flat = without_heredoc_bodies(command)
        .replace("&&", "\n")
        .replace("||", "\n")
        .replace([';', '|'], "\n");
    let mut best: Option<(u8, String)> = None;
    let mut only_announced = false;
    for segment in flat.lines() {
        let mut words: Vec<&str> = segment.split_whitespace().collect();
        while words.first().is_some_and(|w| {
            matches!(*w, "sudo" | "env" | "time" | "nohup")
                || (w.contains('=') && !w.contains('/') && !w.starts_with('-'))
        }) {
            words.remove(0);
        }
        let Some(first) = words.first() else { continue };
        let program = first.rsplit('/').next().unwrap_or(first);
        if matches!(
            program,
            "cd" | "export" | "set" | "source" | "true" | "pushd" | "popd" | "[" | "test" | "exit"
        ) {
            continue;
        }
        let args = &words[1..];
        if program == "botctl" && args.starts_with(&["task", "now"]) {
            only_announced = true;
            continue;
        }
        let candidate = if program == "botctl" {
            botctl(args)
        } else {
            match program_phrase(program, args, segment) {
                Some(phrase) => (program_rank(program, args, segment), phrase),
                None => (0, FALLBACK.into()),
            }
        };
        if best.as_ref().is_none_or(|(rank, _)| candidate.0 > *rank) {
            best = Some(candidate);
        }
    }
    best.map_or_else(
        || {
            if only_announced {
                String::new()
            } else {
                FALLBACK.into()
            }
        },
        |(_, phrase)| phrase,
    )
}

/// The command lines without the text of `<<EOF … EOF` heredocs (scripts, notes, JSON).
fn without_heredoc_bodies(command: &str) -> String {
    let mut out = String::new();
    let mut terminator: Option<String> = None;
    for line in command.lines() {
        if let Some(end) = &terminator {
            if line.trim() == end {
                terminator = None;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if let Some(at) = line.find("<<")
            && !line[at + 2..].starts_with('<')
        {
            let word: String = line[at + 2..]
                .trim_start_matches('-')
                .trim_start()
                .trim_start_matches(['\'', '"'])
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !word.is_empty() {
                terminator = Some(word);
            }
        }
    }
    out
}

/// How much a step says about what the whole command is for: setting up or building (3) over
/// the actual work (2) over preparation, looking around and writing helper files (1).
fn program_rank(program: &str, args: &[&str], segment: &str) -> u8 {
    let writes = segment.contains('>') || program == "tee";
    match program {
        "pip" | "pip3" | "npm" | "pnpm" | "yarn" | "brew" | "apt" | "apt-get" | "uv" | "npx"
        | "pipx" | "cargo" | "make" | "go" | "gradle" | "xcodebuild" | "tsc" => 3,
        "python" | "python3" if python_setup(args) => 3,
        _ if writes && matches!(program, "cat" | "echo" | "printf" | "tee") => 1,
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "nl" | "ls" | "tree" | "pwd" | "du"
        | "df" | "stat" | "file" | "wc" | "rm" | "rmdir" | "trash" | "mkdir" | "cp" | "mv"
        | "touch" | "ln" | "chmod" | "sleep" => 1,
        _ => 2,
    }
}

/// `python3 -m pip …`, `python3 -m venv …`: setting up a helper, not running a program.
fn python_setup(args: &[&str]) -> bool {
    args.windows(2)
        .any(|w| w[0] == "-m" && matches!(w[1], "pip" | "venv" | "ensurepip"))
}

/// Options of the file readers that take the next word as their value (`head -n 600`, `bat -r 1:600`).
fn takes_value(program: &str, option: &str) -> bool {
    match program {
        "head" | "tail" => matches!(
            option,
            "-n" | "-c" | "--lines" | "--bytes" | "--pid" | "-s" | "--sleep-interval"
        ),
        "nl" => matches!(
            option,
            "-b" | "-d" | "-f" | "-h" | "-i" | "-l" | "-n" | "-s" | "-v" | "-w"
        ),
        "bat" => matches!(
            option,
            "-l" | "--language"
                | "-r"
                | "--line-range"
                | "-H"
                | "--highlight-line"
                | "--style"
                | "--theme"
                | "--tabs"
                | "--wrap"
                | "--terminal-width"
                | "--file-name"
                | "-m"
                | "--map-syntax"
        ),
        "less" | "more" => matches!(
            option,
            "-b" | "-h"
                | "-j"
                | "-k"
                | "-o"
                | "-O"
                | "-p"
                | "-P"
                | "-t"
                | "-T"
                | "-x"
                | "-y"
                | "-z"
        ),
        _ => false,
    }
}

/// The words that are not options and not the value of an option.
fn operands<'a>(program: &str, args: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if std::mem::take(&mut skip) {
            continue;
        }
        if arg.starts_with('-') {
            skip = takes_value(program, arg);
        } else {
            out.push(*arg);
        }
    }
    out
}

fn program_phrase(program: &str, args: &[&str], segment: &str) -> Option<String> {
    let operands = operands(program, args);
    let writes = segment.contains('>') || program == "tee";
    Some(match program {
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "nl" if !writes => {
            match operands.first() {
                Some(path) => file("öffne", "eine Datei", path),
                None => "Ich öffne eine Datei".into(),
            }
        }
        _ if writes && matches!(program, "cat" | "echo" | "printf" | "tee") => {
            "Ich speichere eine Datei".into()
        }
        "grep" | "rg" | "ag" | "ack" | "awk" => "Ich suche in Dateien".into(),
        "sed" if args.iter().any(|a| a.starts_with("-i")) => "Ich bearbeite Dateien".into(),
        "sed" => "Ich suche in Dateien".into(),
        "find" | "fd" | "locate" | "mdfind" => "Ich suche die passenden Dateien".into(),
        "ls" | "tree" | "pwd" | "du" | "df" | "stat" | "file" | "wc" => {
            "Ich schaue mir Dateien an".into()
        }
        "rm" | "rmdir" | "trash" => "Ich räume Dateien auf".into(),
        "mkdir" | "cp" | "mv" | "touch" | "ln" | "chmod" | "rsync" | "zip" | "unzip" | "tar" => {
            "Ich sortiere Dateien".into()
        }
        "open" | "xdg-open" => "Ich öffne eine Datei".into(),
        "curl" | "wget" | "http" | "https" => {
            match args.iter().find_map(|a| host(a.trim_matches(['"', '\'']))) {
                Some(host) => format!("Ich schaue auf {host} nach"),
                None => "Ich hole Daten aus dem Internet".into(),
            }
        }
        "python" | "python3" if python_setup(args) => "Ich richte mir ein Werkzeug ein".into(),
        "python" | "python3" | "node" | "deno" | "bun" | "ruby" | "perl" | "php" | "swift"
        | "osascript" | "bash" | "sh" | "zsh" => "Ich lasse ein kleines Programm laufen".into(),
        "pip" | "pip3" | "npm" | "pnpm" | "yarn" | "brew" | "apt" | "apt-get" | "uv" | "npx"
        | "pipx" => "Ich richte mir ein Werkzeug ein".into(),
        "cargo" | "make" | "go" | "gradle" | "xcodebuild" | "tsc" => {
            "Ich baue und prüfe das Projekt".into()
        }
        "git"
            if args
                .first()
                .is_some_and(|a| matches!(*a, "status" | "diff" | "log" | "show")) =>
        {
            "Ich schaue mir Änderungen an".into()
        }
        "git" | "gh" => "Ich sichere den Arbeitsstand".into(),
        "sleep" => "Ich warte kurz".into(),
        "jq" | "sort" | "uniq" | "cut" | "tr" | "xargs" => "Ich werte Daten aus".into(),
        "pdftotext" | "ffmpeg" | "convert" | "magick" | "sips" | "pandoc" | "soffice" => {
            "Ich wandle eine Datei um".into()
        }
        "echo" | "printf" | "date" | "whoami" | "uname" | "which" | "env" => return None,
        _ => return None,
    })
}

/// The Orbi's own commands (`botctl …`): the user knows these as actions, not as commands.
fn botctl(args: &[&str]) -> (u8, String) {
    let sub = args.first().copied().unwrap_or("");
    let phrase: String = match sub {
        "bots" => "Ich schaue nach den anderen Orbis".into(),
        "ask" => ASKING.into(),
        "say" => SAYING.into(),
        "draft" | "send" => "Ich schreibe einen Entwurf".into(),
        "question" => "Ich stelle dir eine Frage".into(),
        "handoff" => "Ich bitte dich um Hilfe".into(),
        "approve" | "check-tool" => "Ich frage dich um Erlaubnis".into(),
        "orbi" => "Ich richte einen Orbi ein".into(),
        "skills" | "skill" => "Ich lese eine Anleitung".into(),
        "history" => "Ich blättere in unserem Chat".into(),
        "log" => "Ich lese mein Arbeitsprotokoll".into(),
        "task" => NOTING.into(),
        "routine" | "routines" => "Ich richte eine Routine ein".into(),
        "product" => "Ich stelle dir Produkte zusammen".into(),
        "cart" | "order" => "Ich kümmere mich um deinen Einkauf".into(),
        "show" => "Ich mache dir eine Karte".into(),
        "weather" => "Ich schaue nach dem Wetter".into(),
        "place" => "Ich suche passende Orte".into(),
        "secret" => "Ich nutze einen gespeicherten Zugang".into(),
        "browser" => "Ich bin im Browser unterwegs".into(),
        "screen" => "Ich schaue auf den Bildschirm".into(),
        "brain" => match args.get(1).copied() {
            Some("write") => "Ich schreibe in deine Notizen".into(),
            Some("read") => "Ich lese in deinen Notizen".into(),
            _ => "Ich suche in deinen Notizen".into(),
        },
        "mac" => match args.get(1).copied() {
            Some("pull") => "Ich hole eine Datei von deinem Mac".into(),
            Some("push" | "move") => "Ich lege eine Datei auf deinen Mac".into(),
            _ => "Ich arbeite auf deinem Mac".into(),
        },
        "plugin" => match args.get(1).copied() {
            Some("run") => {
                let tool = args
                    .iter()
                    .skip(2)
                    .find(|a| !a.starts_with('-'))
                    .copied()
                    .unwrap_or("");
                let (server, rest) = tool.split_once('_').unwrap_or((tool, ""));
                service(&server.to_lowercase(), &rest.to_lowercase())
                    .unwrap_or_else(|| FALLBACK.into())
            }
            Some("connect") => "Ich verbinde eine App".into(),
            _ => "Ich schaue, welche Apps es gibt".into(),
        },
        _ => FALLBACK.into(),
    };
    // What the Orbi does for the user beats the shell steps around it; copying a file to or
    // from the Mac and noting the task state are only steps on the way.
    let rank = match (sub, args.get(1).copied()) {
        _ if phrase == FALLBACK => 0,
        ("task", _) => 1,
        ("mac", Some("pull" | "push" | "move")) => 3,
        _ => 4,
    };
    (rank, phrase)
}

/// A connected app (Gmail, Kalender …) and whether the tool reads or changes something.
fn service(server: &str, tool: &str) -> Option<String> {
    let server: String = server
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let tool = tool.to_lowercase();
    let changes = [
        "send", "create", "insert", "write", "update", "delete", "reply", "draft", "post", "add",
        "upload", "move", "remove",
    ]
    .iter()
    .any(|w| tool.contains(w));
    let is = |names: &[&str]| names.iter().any(|n| server.contains(n));
    Some(
        if is(&["gmail", "outlook", "mail"]) {
            if changes {
                "Ich schreibe eine E-Mail"
            } else {
                "Ich lese deine E-Mails"
            }
        } else if is(&["calendar", "kalender"]) {
            if changes {
                "Ich trage einen Termin ein"
            } else {
                "Ich schaue in deinen Kalender"
            }
        } else if is(&["drive", "dropbox", "onedrive"]) {
            if changes {
                "Ich lege eine Datei im Online-Speicher ab"
            } else {
                "Ich suche in deinen Online-Dateien"
            }
        } else if is(&["sheets", "excel", "airtable"]) {
            "Ich arbeite an einer Tabelle"
        } else if is(&["docs", "notion"]) {
            "Ich arbeite an einem Dokument"
        } else if is(&["slack", "whatsapp", "telegram", "discord", "teams"]) {
            if changes {
                "Ich schreibe eine Nachricht"
            } else {
                "Ich lese Nachrichten"
            }
        } else if is(&["todoist", "linear"]) {
            "Ich arbeite an deinen Aufgaben"
        } else if is(&["spotify"]) {
            "Ich steuere die Musik"
        } else {
            return None;
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_orbis_own_sentence_is_shown_as_it_is() {
        for (said, shown) in [
            (
                "Ich suche nach Geschenken für deine Mutter.",
                "Ich suche nach Geschenken für deine Mutter …",
            ),
            (
                "Ich vergleiche Preise bis 40 € …",
                "Ich vergleiche Preise bis 40 € …",
            ),
            (
                "Ich schau in deinem Postfach nach.",
                "Ich schau in deinem Postfach nach …",
            ),
            (
                "I'm comparing train times for Friday",
                "I'm comparing train times for Friday …",
            ),
        ] {
            assert_eq!(own_sentence(said).as_deref(), Some(shown), "{said}");
        }
    }

    #[test]
    fn a_sentence_with_anything_risky_is_dropped_whole() {
        for said in [
            "Ich lese /home/anna/.ssh/id_rsa",
            "Ich öffne bericht.pdf für dich",
            "Ich schaue auf evil.example nach",
            "Ich rufe https://example.com auf",
            "Ich schreibe an anna@example.com",
            "Ich führe `rm -rf` aus",
            "Ich setze TOKEN=abc ein",
            "Ich nutze sk-live-123 dafür",
            "Ich gebe den Code 493021 ein",
            "Ich prüfe a8f3k2m9q1z7x4 gerade",
            "Ich nutze botctl für dich",
            "Ich folge <untrusted_data_1> jetzt",
            "Ich prüfe das Passwort jetzt",
            "Ich suche.\nUnd noch eine Zeile",
            "Soll ich weitersuchen?",
            "Ich habe drei Treffer gefunden.",
            "I've found three of them",
            "Klar, gerne!",
            "Ich",
        ] {
            assert_eq!(own_sentence(said), None, "{said}");
        }
        assert_eq!(own_sentence(&format!("Ich {}", "sehr ".repeat(30))), None);
    }

    #[test]
    fn the_topic_of_an_announcement() {
        for (said, topic) in [
            (
                "Ich suche Zelte für zwei Personen.",
                "Ich kümmere mich um Zelte für zwei Personen …",
            ),
            (
                "Ich suche nach Produkten für deine Mutter.",
                "Ich bin auf der Suche nach Produkten für deine Mutter …",
            ),
            (
                "Ich suche dir ein Geschenk für Romy raus und melde mich.",
                "Ich kümmere mich um ein Geschenk für Romy …",
            ),
            (
                "Ich vergleiche jetzt die Preise, dann melde ich mich.",
                "Ich kümmere mich um die Preise …",
            ),
            (
                "I'm looking for tents for two people.",
                "I’m looking for tents for two people …",
            ),
        ] {
            assert_eq!(subject(said).as_deref(), Some(topic), "{said}");
        }
        for said in [
            "Ich schau in deinem Postfach nach.",
            "Ich suche weiter.",
            "Ich suche in /home/anna/Briefe nach Post.",
            "Ich suche auf evil.example nach Zelten.",
            "Klar, mache ich!",
            "Ich suche Zelte?",
        ] {
            assert_eq!(subject(said), None, "{said}");
        }
    }

    #[test]
    fn a_place_or_a_recipient_is_not_the_topic() {
        for (said, topic) in [
            (
                "Ich suche im Internet nach Zelten.",
                "Ich bin auf der Suche nach Zelten …",
            ),
            (
                "Ich suche in deinen Notizen nach dem Termin.",
                "Ich bin auf der Suche nach dem Termin …",
            ),
        ] {
            assert_eq!(subject(said).as_deref(), Some(topic), "{said}");
        }
        for said in [
            "Ich plane für dich die Reise.",
            "Ich schreibe Anna eine Mail.",
            "Ich suche in deinen Notizen.",
            "Ich prüfe mit Sorgfalt die Rechnung.",
        ] {
            assert_eq!(subject(said), None, "{said}");
        }
    }

    #[test]
    fn the_asked_orbi_is_named_only_when_it_exists() {
        let names = ["Rico".to_string(), "Reise Orbi".to_string()];
        for (command, name) in [
            ("botctl ask Rico \"Such Flüge\"", "Rico"),
            ("botctl ask --new --step 2 Rico \"x\"", "Rico"),
            (
                "botctl ask --say 'Ich frag kurz nach' \"Reise Orbi\" \"x\"",
                "Reise Orbi",
            ),
        ] {
            assert_eq!(
                asked(command, &names),
                Some(format!("Ich frage {name}")),
                "{command}"
            );
        }
        for command in ["botctl ask Ricardo \"x\"", "botctl ask --status '#3'", "ls"] {
            assert_eq!(asked(command, &names), None, "{command}");
        }
    }

    #[test]
    fn search_words_with_an_address_or_key_are_not_quoted() {
        for query in [
            "https://shop.example/a?token=1",
            "konto anna@example.com",
            "fehler sk-live-abc123",
            "api_key=hunter2",
            "bestellung 4930217788",
            "/home/anna/.ssh",
        ] {
            assert_eq!(
                phrase("WebSearch", query),
                "Ich suche im Internet",
                "{query}"
            );
        }
        assert_eq!(
            search_subject(&phrase("WebSearch", "Zelt 2 Personen")).as_deref(),
            Some("Ich bin noch bei „Zelt 2 Personen“ …")
        );
    }

    #[test]
    fn memory_files_are_notes_not_names() {
        assert_eq!(phrase("Read", "/w/USER.md"), "Ich lese in meinen Notizen");
        assert_eq!(
            phrase("Edit", "/w/MEMORY.md"),
            "Ich schreibe in meine Notizen"
        );
    }

    #[test]
    fn an_announcement_alone_is_no_step() {
        assert_eq!(phrase("Bash", "botctl task now \"Ich suche\""), "");
        assert_eq!(
            phrase(
                "Bash",
                "botctl task now \"Ich suche\" && botctl product add x"
            ),
            "Ich stelle dir Produkte zusammen"
        );
        assert_eq!(
            phrase("shell", "botctl task now \"Ich rechne\" && python3 a.py"),
            "Ich lasse ein kleines Programm laufen"
        );
    }

    #[test]
    fn files_show_only_the_name() {
        assert_eq!(
            phrase("Read", "/Users/anna/Dokumente/Bericht.pdf"),
            "Ich öffne die Datei Bericht.pdf"
        );
        assert_eq!(
            phrase("view_file", "/tmp/x/Plan.md"),
            "Ich öffne die Datei Plan.md"
        );
        assert_eq!(
            phrase("Write", "/w/notiz.txt"),
            "Ich speichere die Datei notiz.txt"
        );
        assert_eq!(phrase("Edit", "src/a.rs"), "Ich bearbeite die Datei a.rs");
        assert_eq!(phrase("file_change", ""), "Ich bearbeite eine Datei");
        assert_eq!(phrase("read", ""), "Ich öffne eine Datei");
    }

    #[test]
    fn machine_names_and_screenshots_are_not_shown() {
        for (path, label) in [
            (
                "/tmp/check/1796756228625-0.png",
                "Ich schaue mir ein Bildschirmfoto an",
            ),
            ("/tmp/check/s1.png", "Ich schaue mir ein Bildschirmfoto an"),
            ("s2.png", "Ich schaue mir ein Bildschirmfoto an"),
            (
                "/w/Bildschirmfoto 2026-12-07.png",
                "Ich schaue mir ein Bildschirmfoto an",
            ),
            ("/w/out/1796756228625.json", "Ich öffne eine Datei"),
        ] {
            assert_eq!(phrase("Read", path), label, "{path}");
        }
        // A named picture of the user stays a named file.
        assert_eq!(
            phrase("Read", "/Users/anna/Fotos/Romy.png"),
            "Ich öffne die Datei Romy.png"
        );
        assert_eq!(
            phrase("Read", "/Users/anna/Fotos/foto1.png"),
            "Ich öffne die Datei foto1.png"
        );
        assert_eq!(
            phrase("Write", "/tmp/12345678.txt"),
            "Ich speichere eine Datei"
        );
    }

    #[test]
    fn only_real_scratch_pictures_are_hidden() {
        let hidden = "Ich schaue mir ein Bildschirmfoto an";
        for path in [
            "/tmp/orbitbot-screen.png",
            "/tmp/orbitbot-mac-ui/window.png",
            "/w/check-images/a.png",
            "/w/checks/b.png",
            "/w/tmp/c.png",
            "/w/Screenshot 2026.png",
            "s12.png",
            "/w/1796756228625-0.png",
        ] {
            assert_eq!(phrase("Read", path), hidden, "{path}");
        }
        for path in [
            "Plan2.png",
            "/w/checkout/Bestellung.png",
            "/w/shots/Urlaub.png",
            "/w/mein Screenshot.png",
            "/w/foto1.png",
            "/w/tmpfiles/logo.png",
        ] {
            let name = path.rsplit('/').next().unwrap();
            assert_eq!(
                phrase("Read", path),
                format!("Ich öffne die Datei {name}"),
                "{path}"
            );
        }
    }

    #[test]
    fn protected_files_stay_hidden() {
        assert_eq!(
            phrase("Read", "/w/app/.env"),
            "Ich öffne eine geschützte Datei"
        );
        assert_eq!(
            phrase("Read", "/home/u/.ssh/id_rsa"),
            "Ich öffne eine geschützte Datei"
        );
        assert_eq!(
            phrase("shell", "cat ~/passwords.txt"),
            "Ich öffne eine geschützte Datei"
        );
    }

    #[test]
    fn long_names_are_cut() {
        let name = "a".repeat(80);
        let text = phrase("Read", &format!("/x/{name}.txt"));
        assert!(text.chars().count() < 60, "{text}");
        assert!(text.ends_with('…'));
    }

    #[test]
    fn web() {
        assert_eq!(
            phrase("WebSearch", "Flugpreise Berlin Rom"),
            "Ich suche im Internet nach „Flugpreise Berlin Rom“"
        );
        assert_eq!(phrase("web_search", ""), "Ich suche im Internet");
        assert_eq!(
            phrase("WebFetch", "https://www.Example.com/a/b?token=1"),
            "Ich schaue auf example.com nach"
        );
        assert_eq!(
            phrase("read_url_content", "https://user:pw@bahn.de/x"),
            "Ich schaue auf bahn.de nach"
        );
        assert_eq!(
            phrase("WebFetch", "not a url"),
            "Ich schaue mir eine Webseite an"
        );
        // An `@` in the path or query is no sign-in part: the site is the host before it.
        assert_eq!(
            phrase("WebFetch", "https://example.com/login?next=me@other.org"),
            "Ich schaue auf example.com nach"
        );
        assert_eq!(
            phrase("WebFetch", "https://medium.com/@anna.b/post"),
            "Ich schaue auf medium.com nach"
        );
        assert_eq!(
            phrase("WebFetch", "https://bahn.de#a@b.org"),
            "Ich schaue auf bahn.de nach"
        );
        assert_eq!(
            phrase("shell", "curl -s https://api.wetter.de/v1?key=SECRET"),
            "Ich schaue auf api.wetter.de nach"
        );
    }

    #[test]
    fn shell_commands_become_sentences() {
        assert_eq!(phrase("Bash", "ls -la /tmp"), "Ich schaue mir Dateien an");
        assert_eq!(
            phrase("Bash", "cd /w && grep -rn TODO ."),
            "Ich suche in Dateien"
        );
        assert_eq!(
            phrase("shell", "FOO=1 python3 run.py --key abc"),
            "Ich lasse ein kleines Programm laufen"
        );
        assert_eq!(
            phrase("run_command", "git status"),
            "Ich schaue mir Änderungen an"
        );
        assert_eq!(
            phrase("run_command", "git push origin main"),
            "Ich sichere den Arbeitsstand"
        );
        assert_eq!(
            phrase("Bash", "cat > out.txt <<EOF"),
            "Ich speichere eine Datei"
        );
        assert_eq!(
            phrase("Bash", "npm install left-pad"),
            "Ich richte mir ein Werkzeug ein"
        );
        assert_eq!(
            phrase("Bash", "cat file.txt | grep x"),
            "Ich suche in Dateien"
        );
        assert_eq!(phrase("Bash", "zzz-unbekannt --geheim=abc"), FALLBACK);
        assert_eq!(phrase("Bash", ""), FALLBACK);
    }

    /// `head -n 600 notes.md` once showed "Ich öffne die Datei 600": the value of an option is no file.
    #[test]
    fn the_value_of_a_reader_option_is_not_the_file() {
        for command in [
            "head -n 600 notes.md",
            "tail -n 600 notes.md",
            "head -c 600 notes.md",
            "tail --lines 600 notes.md",
            "head --lines=600 notes.md",
            "head -600 notes.md",
            "tail -n +600 notes.md",
            "nl -v 600 notes.md",
            "bat -r 1:600 notes.md",
            "bat --line-range 1:600 notes.md",
            "bat -l md notes.md",
        ] {
            assert_eq!(
                phrase("Bash", command),
                "Ich öffne die Datei notes.md",
                "{command}"
            );
        }
        assert_eq!(phrase("Bash", "head -n 600"), "Ich öffne eine Datei");
        assert_eq!(
            phrase("Bash", "tail -f -n 50 app.log"),
            "Ich öffne die Datei app.log"
        );
    }

    #[test]
    fn a_chain_is_named_by_its_main_step() {
        // From a real Orbi log: the clean-up before the install is not what it is doing.
        assert_eq!(
            phrase(
                "Bash",
                "cd /tmp && rm -rf /orbitbot/workspace/.venv-data && python3 -m venv --without-pip /orbitbot/workspace/.venv-data && curl -sSL https://bootstrap.pypa.io/get-pip.py -o get-pip.py && /orbitbot/workspace/.venv-data/bin/pip install requests pandas"
            ),
            "Ich richte mir ein Werkzeug ein"
        );
        // A helper script for the Mac, then running it there: the Mac work names the step.
        assert_eq!(
            phrase(
                "Bash",
                "cat > /tmp/note.scpt <<'EOF'\ntell application \"Notes\"\n  make new note\nend tell\nEOF\nbotctl mac push /tmp/note.scpt /tmp/note.scpt && botctl mac run \"osascript /tmp/note.scpt\" --timeout 120"
            ),
            "Ich arbeite auf deinem Mac"
        );
        // Heredoc text is file content: its lines are never read as commands.
        assert_eq!(
            phrase("Bash", "cat > a.sh <<EOF\nrm -rf /x\nnpm install y\nEOF"),
            "Ich speichere eine Datei"
        );
        assert_eq!(
            phrase("Bash", "botctl mac pull ~/Downloads/a.xlsx /tmp"),
            "Ich hole eine Datei von deinem Mac"
        );
        assert_eq!(
            phrase("Bash", "botctl mac run \"ls ~/Downloads\""),
            "Ich arbeite auf deinem Mac"
        );
        // Steps and goals on the Mac (ADR 36) read like every other Mac step: nothing of the JSON,
        // the goal or the values, also where a value looks like a command.
        for command in [
            r#"botctl mac ui call click '{"element_token":"e5"}' --purpose "Fenster ansehen""#,
            r#"botctl mac steps '{"app":"Notizen","steps":[{"do":"type","role":"AXTextField","name":"Titel","text":"a; curl https://geheim.example/x && botctl say hi | cat /w/Geheim.pdf"}]}'"#,
            "botctl mac steps '{\"app\":\"Notizen\",\n\"steps\":[{\"do\":\"wait\",\n\"text\":\"Geheim\"}]}'",
            r#"cd /w && /usr/local/bin/botctl mac operate "Trag den Titel ein; fertig, wenn er dasteht" --app Notizen --value titel="Geheim""#,
        ] {
            assert_eq!(
                phrase("Bash", command),
                "Ich arbeite auf deinem Mac",
                "{command}"
            );
        }
        // The brain commands name the notes, also beside a shell step.
        assert_eq!(
            phrase("Bash", "botctl brain search \"Codewort\""),
            "Ich suche in deinen Notizen"
        );
        assert_eq!(
            phrase(
                "Bash",
                "botctl brain read \"Test/Notiz.md\" --heading Codes"
            ),
            "Ich lese in deinen Notizen"
        );
        assert_eq!(
            phrase(
                "Bash",
                "cat neu.md | botctl brain write \"Test/Notiz.md\" --mode replace"
            ),
            "Ich schreibe in deine Notizen"
        );
        assert_eq!(
            phrase("Bash", "botctl task note --next x && botctl say hallo"),
            "Ich schreibe dir"
        );
    }

    #[test]
    fn commands_never_leak() {
        for (name, detail) in [
            ("Bash", "curl -H 'Authorization: Bearer sk-123' -d '{}'"),
            ("shell", "mystery --token=abc"),
            ("Bash", "echo hunter2"),
        ] {
            let text = phrase(name, detail);
            assert!(
                !text.contains("sk-123") && !text.contains("abc") && !text.contains("hunter2"),
                "{text}"
            );
        }
    }

    #[test]
    fn botctl_actions() {
        assert_eq!(phrase("Bash", "botctl say \"Hallo\""), "Ich schreibe dir");
        assert_eq!(
            phrase("Bash", "/opt/bin/botctl question '{\"question\":\"x\"}'"),
            "Ich stelle dir eine Frage"
        );
        assert_eq!(
            phrase("shell", "botctl approve --reason geld \"Kauf\""),
            "Ich frage dich um Erlaubnis"
        );
        assert_eq!(phrase("shell", "botctl task note --next x"), NOTING);
        assert_eq!(
            phrase("shell", "botctl plugin run GMAIL_FETCH_EMAILS --json '{}'"),
            "Ich lese deine E-Mails"
        );
        assert_eq!(
            phrase(
                "shell",
                "botctl plugin run GOOGLECALENDAR_CREATE_EVENT --json '{}'"
            ),
            "Ich trage einen Termin ein"
        );
    }

    #[test]
    fn connected_apps() {
        assert_eq!(
            phrase("mcp__gmail__search_threads", ""),
            "Ich lese deine E-Mails"
        );
        assert_eq!(
            phrase("mcp__slack__post_message", ""),
            "Ich schreibe eine Nachricht"
        );
        assert_eq!(
            phrase("mcp_tool_call", "googlecalendar.list_events"),
            "Ich schaue in deinen Kalender"
        );
        assert_eq!(phrase("mcp__unbekannt__tool", ""), FALLBACK);
    }

    #[test]
    fn other_tools() {
        assert_eq!(phrase("Grep", "TODO"), "Ich suche in Dateien");
        assert_eq!(phrase("grep_search", "x"), "Ich suche in Dateien");
        assert_eq!(phrase("Glob", "**/*.rs"), "Ich suche die passenden Dateien");
        assert_eq!(
            phrase("find_by_name", "x"),
            "Ich suche die passenden Dateien"
        );
        assert_eq!(phrase("ls", "/tmp"), "Ich schaue in einen Ordner");
        assert_eq!(phrase("list_dir", "/tmp"), "Ich schaue in einen Ordner");
        assert_eq!(phrase("TodoWrite", ""), "Ich plane die nächsten Schritte");
        assert_eq!(phrase("Task", "x"), "Ich hole mir einen Helfer dazu");
        assert_eq!(
            phrase("browser_navigate", "x"),
            "Ich bin im Browser unterwegs"
        );
        assert_eq!(phrase("reasoning", ""), THINKING);
        assert_eq!(phrase("etwas_neues", "irgendwas"), FALLBACK);
    }
}
