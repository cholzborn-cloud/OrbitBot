//! Ways out of the macOS sandbox (ADR 38). Straight on a Mac, a command of `botctl mac run` runs in a
//! sandbox that keeps it from starting programs, telling them what to do and changing what runs later:
//! all of that would go on without any sandbox. What the user allowed on a card gets past these bans
//! (`leaves_sandbox`, the field `escape` of the bridge).
//!
//! The bans protect, this only finds the commands that need the card, by their text. What it misses fails
//! on the Mac, and the Orbi is told to write the command out. So it looks for the plain forms and leaves
//! everyday commands alone.

use super::{Risk, RiskReason, UiElement, bash, is_mac_ui_discovery, macrun, own};
use serde_json::Value;

/// The kind of a card for a way out. No mode, no rule, no earlier card and no word waives it.
pub const ESCAPE_KIND: &str = "mac_escape:";

/// The kind of a way out that can do lasting harm: it asks in every approval mode (`asks_in_every_mode`).
pub const ALWAYS_KIND: &str = "mac_escape:always:";

/// The kind of a card for a login from 1Password on a website it does not belong to: it asks in every mode.
pub const FOREIGN_LOGIN_KIND: &str = "login_foreign:";

/// The kind of a card for something bounded that also needs an opening in the sandbox: a script whose
/// whole text is known and that talks to a harmless app, a web page. No mode waives it, but the user can
/// allow it for the running request or for good, like other actions on the Mac.
pub const APP_KIND: &str = "mac_app:";

/// How an action leaves the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Escape {
    /// AppleScript, Automator, Shortcuts: another program is told what to do.
    Script,
    /// `open`: a script or an app starts by itself.
    Open,
    /// A start item, a login item or a timer: it runs later, on its own.
    Later,
    /// A file every new Terminal window runs, or that opens the Mac for a login.
    ShellFile,
    /// A shell that is open already, by its window or by its program.
    Terminal,
    /// A program whose windows can start anything (Finder, Spotlight, a code editor).
    Window,
    /// Bounded: a script to these apps only, by their German names.
    Apps(Vec<&'static str>),
    /// Bounded: a web page, or a document in an app that only shows it.
    Show,
    /// Bounded: text for a program nobody here knows. It may hold a terminal.
    Typing,
    /// A script file whose text nobody here could read and judge.
    Unread,
    /// `open` of a script, an installer or a program: what it does is in a file nobody reads.
    Program,
}

impl Escape {
    fn text(&self) -> String {
        match self {
            Escape::Script => "Steuert andere Programme auf deinem Mac",
            Escape::Open | Escape::Program => "Startet ein Programm oder Skript auf deinem Mac",
            Escape::Later => "Lässt auf deinem Mac später von selbst etwas laufen",
            Escape::ShellFile => "Ändert, was beim Öffnen des Terminals oder beim Anmelden läuft",
            Escape::Terminal => "Gibt Befehle in ein offenes Terminal ein",
            Escape::Window => "Bedient ein Programm, das andere Programme starten kann",
            Escape::Apps(apps) => return format!("Steuert {} auf deinem Mac", apps.join(" und ")),
            Escape::Show => "Öffnet etwas auf deinem Mac",
            Escape::Typing => "Tippt in ein Programm, das OrbitBot nicht kennt",
            Escape::Unread => "Führt ein Skript aus, das OrbitBot nicht lesen kann",
        }
        .into()
    }

    /// Whether this way out asks whatever the approval mode is: what stays on after the action
    /// (autostart, shell files, logins), what types into a shell, and what nobody could read.
    pub fn every_mode(&self) -> bool {
        matches!(
            self,
            Escape::Later | Escape::ShellFile | Escape::Terminal | Escape::Unread | Escape::Program
        )
    }

    /// The part of the kind that says what a bounded card was for: an earlier one covers only the same.
    fn bounded(&self) -> Option<String> {
        match self {
            Escape::Apps(apps) => Some(apps.join("+").to_lowercase()),
            Escape::Show => Some("show".into()),
            Escape::Typing => Some("typing".into()),
            _ => None,
        }
    }
}

/// Whether the allowed `risk` may get past the bans of the sandbox: only what stood on such a card.
pub fn leaves_sandbox(risk: &Risk) -> bool {
    matches!(risk, Risk::Ask { kind, .. } if kind.starts_with(ESCAPE_KIND) || kind.starts_with(APP_KIND))
}

/// The kind of a card for a script nobody could read, when the command stays inside the sandbox.
pub const SCRIPT_KIND: &str = "mac_script:";

/// `risk` of a command whose script file could not be read, as a card that always comes. One that
/// leaves the sandbox anyway says so (`with_escape`); else a yes gives it no way out.
pub fn with_unread_script(risk: Risk, what: &str) -> Risk {
    keeping_the_loss(risk, |risk| put_unread(risk, what))
}

fn put_unread(risk: Risk, what: &str) -> Risk {
    if leaves_sandbox(&risk) {
        return with_escape(risk, Some(Escape::Unread), what);
    }
    let found = match risk {
        Risk::Free => super::mac::card("mac_run", RiskReason::System, "", what),
        found => found,
    };
    let Risk::Ask {
        reason,
        kind,
        text,
        detail,
    } = found
    else {
        return found;
    };
    let what = what.trim();
    let unclear = match kind.ends_with(":unklar") {
        true => ":unklar",
        false => "",
    };
    Risk::Ask {
        reason,
        kind: format!("{SCRIPT_KIND}{}{unclear}", reason.as_str()),
        text: format!(
            "{}: {}. {text}",
            Escape::Unread.text(),
            super::clip(what, 300, 299, "…")
        ),
        detail: whole(what, detail),
    }
}

/// Whether `risk` asks in every approval mode, also in "Alles erlauben": lasting harm, a way out of
/// the sandbox nobody can judge, and a saved login on a website it is not saved for (the vault's
/// card is `login`, one from 1Password `FOREIGN_LOGIN_KIND`).
pub fn asks_in_every_mode(risk: &Risk) -> bool {
    matches!(risk, Risk::Ask { kind, .. }
        if kind == "login"
            || kind.starts_with(ALWAYS_KIND)
            || kind.starts_with(SCRIPT_KIND)
            || kind.starts_with(FOREIGN_LOGIN_KIND))
}

/// Whether the card for `risk` is a bounded one (`APP_KIND`).
pub fn is_bounded_escape(risk: &Risk) -> bool {
    matches!(risk, Risk::Ask { kind, .. } if kind.starts_with(APP_KIND))
}

/// `risk` of the action `what`, turned into the card for its way out. The reasons and targets found
/// before stay on the card.
pub fn with_escape(risk: Risk, escape: Option<Escape>, what: &str) -> Risk {
    keeping_the_loss(risk, |risk| put_escape(risk, escape, what))
}

/// What `change` makes of `risk`, still saying that an old version is lost.
fn keeping_the_loss(risk: Risk, change: impl FnOnce(Risk) -> Risk) -> Risk {
    let lost = super::cannot_keep(&risk);
    let open = super::is_unsure(&risk);
    let mut changed = change(risk);
    if open {
        changed = super::unsure(changed);
    }
    match lost {
        true => super::old_content_is_lost(changed),
        false => changed,
    }
}

fn put_escape(risk: Risk, escape: Option<Escape>, what: &str) -> Risk {
    let Some(escape) = escape else {
        return risk;
    };
    let new = risk == Risk::Free;
    let found = match risk {
        Risk::Free => super::mac::card("mac_run", RiskReason::System, "", what),
        found => found,
    };
    let Risk::Ask {
        reason,
        kind,
        text,
        detail,
    } = found
    else {
        return found;
    };
    let what = what.trim();
    // These ask every time already, or could not be read: nothing about them is bounded.
    let always = ["mac_ui:", "mac_overwrite:"]
        .iter()
        .any(|start| kind.starts_with(start))
        || kind.ends_with(":unklar");
    if let Some(name) = escape.bounded().filter(|_| !always) {
        return Risk::Ask {
            reason,
            kind: format!("{APP_KIND}{name}:{}", reason.as_str()),
            text: match new {
                true => format!("{}: {}", escape.text(), super::clip(what, 300, 299, "…")),
                false => format!("{}. {text}", escape.text()),
            },
            detail: whole(what, detail),
        };
    }
    if escape == Escape::Typing {
        return Risk::Ask {
            reason,
            kind,
            text,
            detail,
        };
    }
    let start = match escape.every_mode() || kind.starts_with(ALWAYS_KIND) {
        true => ALWAYS_KIND,
        false => ESCAPE_KIND,
    };
    // What could not be read stays unread on this card too.
    let unclear = match kind.ends_with(":unklar") {
        true => ":unklar",
        false => "",
    };
    Risk::Ask {
        reason,
        kind: format!("{start}{}{unclear}", reason.as_str()),
        text: format!(
            "{}. Das läuft ohne den Schutz von OrbitBot und kann an alle deine Daten: {}",
            escape.text(),
            super::clip(what, 300, 299, "…")
        ),
        detail: whole(what, detail),
    }
}

/// `detail` with the whole action in front when the card text cuts it off: the user allows exactly this.
fn whole(what: &str, detail: Option<String>) -> Option<String> {
    let there = |detail: &String| detail.starts_with(&super::bash::shown_whole(what));
    if what.encode_utf16().count() <= 100 || detail.as_ref().is_some_and(there) {
        return detail;
    }
    // The parts behind are read back from this text, so the command cannot bring a heading of its own.
    let what = what.replace("Teilaktionen:", "Teilaktionen :");
    Some(format!("{what}{}", detail.unwrap_or_default()))
}

/// Programs that send commands to other programs.
const SCRIPTERS: [&str; 4] = ["osascript", "osacompile", "automator", "cua-driver"];

/// The same as parts of a program text.
const SCRIPTING: [&str; 9] = [
    "osascript",
    "nsapplescript",
    "nsuserapplescripttask",
    "nsappleeventdescriptor",
    "scriptingbridge",
    "osakit",
    "appscript",
    "sbapplication",
    "shortcuts run",
];

/// Programs that run the text they are given.
const INTERPRETERS: [&str; 9] = [
    "python", "node", "ruby", "perl", "php", "swift", "deno", "bun", "tclsh",
];

/// Where something is put that starts later, wherever it is named. The bridge keeps the same places shut
/// (`START_PATHS` in `apps/macos/src/bridge.rs`).
const LATER: [&str; 10] = [
    "launchagents",
    "launchdaemons",
    "startupitems",
    "com.apple.backgroundtaskmanagement",
    "com.apple.loginitems",
    "com.apple.loginwindow",
    "loginhook",
    "smappservice",
    "sfltool",
    "/var/at/",
];

/// Folders in `~/Library` whose scripts and services other programs run. Projects have such names too, so
/// they count only right there.
const LIBRARY: [&str; 4] = [
    "library/services",
    "library/scripts",
    "library/workflows",
    "library/application scripts",
];

/// What runs with a new Terminal window or a login, or opens the Mac for one.
const SHELL_PLACES: [&str; 11] = [
    ".config/fish",
    ".config/zsh",
    ".config/tmux",
    "/etc/zshrc",
    "/etc/zprofile",
    "/etc/zshenv",
    "/etc/profile",
    "/etc/bashrc",
    "com.apple.terminal",
    "com.googlecode.iterm2",
    ".oh-my-zsh",
];

/// How such a file in the home folder begins (`.zshrc.zwc`).
const SHELL_STARTS: [&str; 6] = [".zsh", ".zprofile", ".zlogin", ".zlogout", ".bash", ".tmux"];

/// And what is one only with exactly this name.
const SHELL_NAMES: [&str; 7] = [
    ".profile",
    ".login",
    ".logout",
    ".cshrc",
    ".tcshrc",
    ".screenrc",
    ".ssh",
];

/// The usual ones in full, for a pattern (`~/.zsh*`).
const DOT_FILES: [&str; 10] = [
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".profile",
    ".ssh",
];

/// Commands that only read the files they name.
const READERS: [&str; 47] = [
    "ls", "cat", "head", "tail", "grep", "egrep", "fgrep", "rg", "wc", "stat", "file", "less",
    "more", "bat", "diff", "cmp", "which", "whereis", "whence", "type", "man", "echo", "printf",
    "cd", "pushd", "pwd", "cut", "tr", "uniq", "du", "tree", "jq", "yq", "test", "[", "[[",
    "basename", "dirname", "realpath", "readlink", "shasum", "md5", "mdls", "source", ".", "ssh",
    "ssh-add",
];

/// Commands that only write where their last word says.
const COPIERS: [&str; 5] = ["cp", "rsync", "scp", "ditto", "install"];

/// System programs that change nothing and start nothing, whatever their words are. A bounded script may
/// stand next to them.
const PLAIN: [&str; 18] = [
    "ls", "cat", "head", "tail", "grep", "wc", "sort", "cut", "echo", "printf", "date", "sleep",
    "true", "cd", "tr", "uniq", "pwd", ":",
];

/// The programs a bounded command uses are the system's own, not ones of the same name somebody put into
/// the user's folders.
pub const SYSTEM_PATH: &str = "export PATH=/usr/bin:/bin:/usr/sbin:/sbin; ";

/// How `command` for the Mac, started in `cwd`, leaves the sandbox.
pub fn mac_escape_run(command: &str, cwd: Option<&str>) -> Option<Escape> {
    let text = bash::strip_data_heredocs(&command.replace("\\\n", ""));
    let resolved = if text.len() <= bash::MAX_INPUT {
        spelled_out(&text)
    } else {
        text
    };
    let mut look = Look {
        found: Vec::new(),
        cwd: cwd.and_then(|cwd| start_place(&cwd.to_lowercase())),
        code: false,
    };
    look.parts(&resolved, 0);
    // A quote inside a quoted text (`'it'\''s'`) is read as the one the program gets.
    let given = resolved.replace("'\\''", "'").to_lowercase();
    if look.code {
        look.in_code(&given);
    }
    if look.found.contains(&Escape::Script) {
        look.in_script(&given);
    }
    // The worst way out names the card: `open a.command; echo x >> ~/.zshrc` changes a shell file.
    let strict = look
        .found
        .iter()
        .find(|escape| **escape == Escape::Terminal)
        .or_else(|| look.found.iter().find(|escape| escape.every_mode()))
        .or_else(|| look.found.iter().find(|escape| escape.bounded().is_none()));
    if let Some(escape) = strict {
        return Some(escape.clone());
    }
    let mut apps = Vec::new();
    let mut shows = false;
    for escape in look.found {
        match escape {
            Escape::Apps(names) => apps.extend(names),
            _ => shows = true,
        }
    }
    apps.sort_unstable();
    apps.dedup();
    let bounded = match (apps.is_empty(), shows) {
        (true, false) => return None,
        (true, true) => Escape::Show,
        (false, false) => Escape::Apps(apps),
        // Two kinds of card in one: the wider one.
        (false, true) => return Some(Escape::Script),
    };
    // The opening holds for the whole command, so nothing else may stand in it.
    Some(match (is_plain(command), bounded) {
        (true, bounded) => bounded,
        (false, Escape::Show) => Escape::Open,
        (false, _) => Escape::Script,
    })
}

/// What was found in a command so far.
struct Look {
    found: Vec<Escape>,
    /// The command is in a folder whose files run later (`cd ~/Library/LaunchAgents`).
    cwd: Option<Escape>,
    /// A program was given a text to run.
    code: bool,
}

impl Look {
    /// Every part of the command, also inside `sh -c`, `eval`, `su -c`, `env -S` and substitutions.
    fn parts(&mut self, command: &str, depth: usize) {
        if depth > 4 {
            return; // `classify_mac_run` gives such a command a card that always comes
        }
        for segment in bash::segments(command) {
            let tokens = bash::tokenize(bash::strip_keywords(&segment));
            let wrapped = macrun::strip_wrappers(&tokens);
            for script in [&wrapped.script, &macrun::embedded_script(wrapped.words)]
                .into_iter()
                .flatten()
            {
                self.parts(script, depth + 1);
            }
            // `find … -exec open {} +`
            if let Some(at) = tokens
                .iter()
                .position(|word| ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.as_str()))
            {
                self.found.extend(program(&tokens[at + 1..], true));
            }
            self.found.extend(program(wrapped.words, wrapped.xargs));
            self.writes(wrapped.words, &segment);
        }
    }

    /// Whether this part writes where something starts later.
    fn writes(&mut self, words: &[String], segment: &str) {
        let targets = redirects(segment);
        let head = words.first().map(|head| name_of(head));
        let head = head.as_deref().unwrap_or_default();
        self.code |= INTERPRETERS.iter().any(|name| head.starts_with(name));
        let named: &[String] = match only_reads(head, words) {
            true => &[],
            false if COPIERS.contains(&head) => words.last().map_or(&[], std::slice::from_ref),
            false => words,
        };
        let place = targets
            .iter()
            .chain(named)
            .find_map(|word| start_place(&word.to_lowercase()));
        if let Some(place) = place {
            self.found.push(place);
        } else if let Some(place) = &self.cwd
            && (!targets.is_empty() || !only_reads(head, words) && !head.is_empty())
            && program(words, false).is_none()
        {
            self.found.push(place.clone());
        }
        if ["cd", "pushd"].contains(&head)
            && let Some(place) = words
                .last()
                .and_then(|dir| start_place(&dir.to_lowercase()))
        {
            self.cwd = Some(place);
        }
    }

    /// What a script to other programs does besides, read from the whole command: its text may
    /// stand in `-e` words, in a here-document or behind a pipe.
    fn in_script(&mut self, all: &str) {
        let all = all.replace('\\', "");
        if named(
            &all,
            &[
                "\"terminal\"",
                "\"iterm",
                "com.apple.terminal",
                "com.googlecode.iterm",
            ],
        ) {
            self.found.push(Escape::Terminal);
        }
        if named(&all, &["login item", "anmeldeobjekt"]) {
            self.found.push(Escape::Later);
        }
        // Another script file, which this text does not show.
        if named(
            &all,
            &[
                "load script",
                "run script file",
                "run script alias",
                "run script posix",
                ".command\"",
                ".sh\"",
                ".scpt\"",
                ".tool\"",
                ".terminal\"",
                ".workflow\"",
            ],
        ) || all
            .split_whitespace()
            .any(|word| word.ends_with(".workflow"))
        {
            self.found.push(Escape::Unread);
        }
    }

    /// Code in another language: `subprocess.run(["open", …])`.
    fn in_code(&mut self, all: &str) {
        if named(all, &SCRIPTING) {
            self.found.push(Escape::Script);
        }
        if named(all, &["launchctl", "crontab"]) {
            self.found.push(Escape::Later);
        }
        let calls = [
            "[\"open\"",
            "['open'",
            "(\"open\"",
            "('open'",
            "(\"open ",
            "('open ",
            "bin/open",
            "nsworkspace",
        ];
        // `open("open", "w")` is a file, but nobody calls one that.
        if named(all, &calls) {
            self.found.push(Escape::Open);
        }
    }
}

fn name_of(head: &str) -> String {
    head.rsplit('/').next().unwrap_or(head).to_lowercase()
}

fn named(text: &str, names: &[&str]) -> bool {
    names.iter().any(|name| text.contains(name))
}

/// Whether this program only reads the files among its words.
fn only_reads(head: &str, words: &[String]) -> bool {
    let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let second = words.get(1).map(String::as_str).unwrap_or_default();
    match head {
        "find" => !has(&[
            "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprintf", "-fls",
        ]),
        "sort" => !has(&["-o"]),
        "sed" => !words.iter().any(|word| word.starts_with("-i")),
        "awk" => !words
            .iter()
            .any(|word| word.contains("system(") || word.contains('>')),
        "plutil" => ["-p", "-lint"].contains(&second),
        "defaults" => second.starts_with("read"),
        "sfltool" => second == "dumpbtm",
        "launchctl" => true, // judged by `program`
        "tar" => second.trim_start_matches('-').starts_with(['c', 't']),
        "git" => [
            "log",
            "show",
            "diff",
            "status",
            "grep",
            "blame",
            "commit",
            "add",
            "ls-files",
            "check-ignore",
        ]
        .contains(&second),
        head => READERS.contains(&head),
    }
}

/// Where the output of this part goes: the words behind `>` and `>>` outside of quotes.
fn redirects(segment: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut quote = None;
    let mut chars = segment.char_indices();
    while let Some((at, ch)) = chars.next() {
        match (quote, ch) {
            (None | Some('"'), '\\') => {
                chars.next();
            }
            (None, '"' | '\'') => quote = Some(ch),
            (Some(open), ch) if ch == open => quote = None,
            (None, '>') => {
                let rest = segment[at + 1..].trim_start_matches(['>', '|', '!']);
                if !rest.starts_with(['&', '(']) {
                    found.extend(bash::tokenize(rest).into_iter().next());
                }
            }
            _ => {}
        }
    }
    found.retain(|target| target != "/dev/null");
    found
}

/// What starts from a file or folder with this path (small letters), or from one a text names.
fn start_place(text: &str) -> Option<Escape> {
    let in_library = LIBRARY.iter().any(|place| {
        text.find(place).is_some_and(|at| {
            let before = &text[..at];
            let user = before
                .strip_prefix("/users/")
                .and_then(|rest| rest.strip_suffix('/'));
            ["", "/", "~/", "$home/", "${home}/"].contains(&before)
                || user.is_some_and(|user| !user.contains('/'))
        })
    });
    if in_library || named(text, &LATER) {
        return Some(Escape::Later);
    }
    if named(text, &SHELL_PLACES) {
        return Some(Escape::ShellFile);
    }
    let mut pattern = None;
    let parts = text.split(|ch: char| ch.is_whitespace() || "/;|&()<>=:\"'".contains(ch));
    for part in parts {
        if SHELL_NAMES.contains(&part) || SHELL_STARTS.iter().any(|start| part.starts_with(start)) {
            return Some(Escape::ShellFile);
        }
        if stands_for(part, &["launchagents", "launchdaemons"]) {
            pattern = Some(Escape::Later);
        } else if stands_for(part, &DOT_FILES) {
            pattern = Some(Escape::ShellFile);
        }
    }
    pattern
}

/// Whether the shell pattern `part` can stand for one of `names`: `Launch*s`, `.zsh{rc,env}`. One with
/// fewer than four fixed characters says nothing.
fn stands_for(part: &str, names: &[&str]) -> bool {
    part.contains(['*', '?', '[', '{'])
        && own::spellings(part).iter().any(|part| {
            let fixed = part.iter().filter(|ch| !['*', '?'].contains(ch)).count();
            fixed >= 4 && names.iter().any(|name| own::matches(part, name))
        })
}

/// `command` with every variable it sets itself put in, wherever it stands. It may put in too much:
/// this decides only what asks, never what runs without asking.
pub(super) fn spelled_out(command: &str) -> String {
    spelled_in(command, command)
}

/// `text`, a part of `command`, with the variables `command` sets put in.
pub(super) fn spelled_in(command: &str, text: &str) -> String {
    let mut names: Vec<(String, String)> = Vec::new();
    for segment in bash::segments(command) {
        for word in bash::tokenize(bash::strip_keywords(&segment)) {
            if bash::assignment(&word)
                && let Some((name, value)) = word.split_once('=')
            {
                names.push((name.to_string(), value.to_string()));
            }
        }
    }
    names.truncate(50);
    // The longest name first: `$AB` is not `$A` with a "B" behind it.
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let mut out = text.to_string();
    // A value may name another variable; a text that grows without end is cut off.
    for _ in 0..3 {
        for (name, value) in &names {
            if out.len() > bash::MAX_INPUT {
                return out;
            }
            out = out
                .replace(&format!("${{{name}}}"), value)
                .replace(&format!("${name}"), value);
        }
    }
    out
}

/// What one program call does. With `more` its arguments also come from somewhere else.
fn program(words: &[String], more: bool) -> Option<Escape> {
    let (head, rest) = words.split_first()?;
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let has = |names: &[&str]| rest.iter().any(|word| names.contains(word));
    match name_of(head).as_str() {
        "open" if opens_terminal(&rest) => Some(Escape::Terminal),
        "open" if more || opens_program(&rest) => Some(Escape::Program),
        "open" if !opens_harmless(&rest) => Some(Escape::Open),
        "open" => Some(Escape::Show),
        "osascript" if !more => tells(&rest),
        head if SCRIPTERS.contains(&head) => Some(Escape::Script),
        "shortcuts" if !matches!(rest.first(), Some(&"list" | &"--help")) => Some(Escape::Script),
        "launchctl"
            if !matches!(
                rest.first(),
                Some(&"list" | &"print" | &"print-disabled" | &"blame" | &"help")
            ) =>
        {
            Some(Escape::Later)
        }
        "brew"
            if rest.first() == Some(&"services") && has(&["start", "stop", "restart", "run"]) =>
        {
            Some(Escape::Later)
        }
        "crontab" if !(rest.len() == 1 && rest[0] == "-l") => Some(Escape::Later),
        "at" | "batch" if !has(&["-l"]) => Some(Escape::Later),
        // Installs with the rights of the system, scripts included.
        "installer" => Some(Escape::Program),
        "tmux"
            if rest.iter().any(|word| {
                ["send", "run", "respawn", "pipe", "if-shell", "source"]
                    .iter()
                    .any(|start| word.starts_with(start))
            }) =>
        {
            Some(Escape::Terminal)
        }
        "screen" if has(&["-X"]) => Some(Escape::Terminal),
        // A login to this very Mac is a shell without the sandbox.
        "ssh" | "scp" | "sftp" | "mosh"
            if rest.iter().any(|word| {
                own::is_loopback(
                    word.rsplit('@')
                        .next()
                        .unwrap_or(word)
                        .to_lowercase()
                        .as_str(),
                )
            }) =>
        {
            Some(Escape::Terminal)
        }
        _ => None,
    }
}

/// Endings of files that run when they are opened.
const RUNS_OPENED: [&str; 15] = [
    ".command",
    ".tool",
    ".sh",
    ".zsh",
    ".bash",
    ".py",
    ".rb",
    ".jar",
    ".scpt",
    ".applescript",
    ".terminal",
    ".workflow",
    ".pkg",
    ".mpkg",
    ".shortcut",
];

/// Whether `open` with these words hands something to a terminal: that is a shell without the sandbox.
fn opens_terminal(words: &[&str]) -> bool {
    words.windows(2).any(|pair| {
        let app = pair[1].rsplit('/').next().unwrap_or(pair[1]).to_lowercase();
        ["-a", "-b"].contains(&pair[0])
            && [
                "terminal",
                "terminal.app",
                "iterm",
                "iterm.app",
                "com.apple.terminal",
            ]
            .iter()
            .chain(&["com.googlecode.iterm2"])
            .any(|name| app == *name)
    })
}

/// Whether one of the files `open` gets is a program or a script: by its ending, by having none (a
/// binary opens in a terminal), or because its name is not written out.
fn opens_program(words: &[&str]) -> bool {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if ["-a", "-b"].contains(word) {
            words.next();
            continue;
        }
        // What follows `--args` goes to the program as it likes.
        if *word == "--args" {
            return true;
        }
        if word.starts_with('-') || word.contains("://") || word.starts_with("mailto:") {
            continue;
        }
        if word.contains(['$', '`', '*', '?']) {
            return true;
        }
        let path = word.trim_end_matches('/').to_lowercase();
        let last = path.rsplit('/').next().unwrap_or_default();
        if path.ends_with(".app") {
            if !(path.starts_with("/applications/") || path.starts_with("/system/")) {
                return true;
            }
        } else if RUNS_OPENED.iter().any(|end| path.ends_with(end))
            || !word.ends_with('/') && !last.contains('.') && !["", "~"].contains(&last)
        {
            return true;
        }
    }
    false
}

/// Every part of the command is a bounded script or page, or a system program that changes nothing, all
/// of them written out: the shell fills in nothing, and nothing is defined.
fn is_plain(command: &str) -> bool {
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '$' | '`') => return false,
            (Some(_), '\\') => {
                chars.next();
            }
            (Some(_), '"') => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '\\' | '(' | ')' | '{' | '}' | '<' | '>' | '^' | '!' | '#' | '=') => {
                return false;
            }
            (None, _) => {}
        }
    }
    quote.is_none()
        && bash::segments(command).iter().all(|segment| {
            let tokens = bash::tokenize(segment);
            let wrapped = macrun::strip_wrappers(&tokens);
            // Before the program only its own wrappers, each by its plain name.
            let before = &tokens[..tokens.len() - wrapped.words.len()];
            let Some(head) = wrapped.words.first() else {
                return tokens.is_empty();
            };
            let name = ["/usr/bin/", "/bin/"]
                .iter()
                .find_map(|dir| head.strip_prefix(dir))
                .unwrap_or(head);
            wrapped.script.is_none()
                && !wrapped.xargs
                && before.first().is_none_or(|first| {
                    ["timeout", "nohup", "time", "caffeinate"].contains(&first.as_str())
                })
                && before.iter().all(|word| !word.contains('/'))
                && (PLAIN.contains(&name) || ["osascript", "open"].contains(&name))
        })
}

/// Apps of macOS that only show what they open, and the common browsers.
const VIEWERS: [&str; 26] = [
    "safari",
    "google chrome",
    "firefox",
    "preview",
    "vorschau",
    "textedit",
    "calendar",
    "kalender",
    "reminders",
    "erinnerungen",
    "notes",
    "notizen",
    "mail",
    "music",
    "musik",
    "photos",
    "fotos",
    "maps",
    "karten",
    "messages",
    "nachrichten",
    "contacts",
    "kontakte",
    "quicktime player",
    "numbers",
    "pages",
];

/// Endings of files that are shown, not run.
const DOCUMENTS: [&str; 33] = [
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "svg", "tiff", "bmp", "txt", "md", "csv",
    "tsv", "json", "log", "rtf", "html", "htm", "doc", "docx", "xls", "xlsx", "ppt", "pptx",
    "pages", "numbers", "key", "mp3", "m4a", "wav", "mp4", "mov",
];

/// `open` with a web address, or with documents in an app that only shows them, or a look at a file in
/// Finder. Everything else may start a program: a name says nothing about what a link leads to, and
/// macOS chooses the app.
fn opens_harmless(words: &[&str]) -> bool {
    let mut shown = false;
    let mut viewer = false;
    let mut finder = false;
    let mut targets = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "-a" => {
                let app = words.next().map(|app| app.to_lowercase());
                let app = app.as_deref().map(|app| app.trim_end_matches(".app"));
                if !app.is_some_and(|app| VIEWERS.contains(&app)) {
                    return false;
                }
                viewer = true;
            }
            "-e" => viewer = true,
            "-R" => finder = true,
            "-g" | "-F" | "-W" | "-j" => {}
            flag if flag.starts_with('-') => return false,
            target => targets.push(target),
        }
        shown = viewer || !targets.is_empty();
    }
    shown
        && (finder && !viewer
            || targets
                .iter()
                .all(|target| is_address(target) || viewer && is_shown(target)))
}

/// A web page, a new mail or a page of the system settings.
fn is_address(target: &str) -> bool {
    target
        .to_lowercase()
        .split_once(':')
        .is_some_and(|(scheme, _)| {
            ["http", "https", "mailto", "x-apple.systempreferences"].contains(&scheme)
        })
}

fn is_shown(target: &str) -> bool {
    if is_address(target) {
        return true;
    }
    let target = target.to_lowercase();
    if target.contains(['$', '`', '*', '?', '[', '{', ':']) {
        return false;
    }
    let name = target.trim_end_matches('/');
    let last = name.rsplit('/').next().unwrap_or(name);
    match last.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => DOCUMENTS.contains(&ending),
        // A folder says so with its slash; `~` and `.` are folders.
        _ => target.ends_with('/') || ["~", ".", "..", ""].contains(&last),
    }
}

/// Apps a script may talk to on a bounded card, and how the card calls them. None of them starts a program
/// or runs a text for a script; browsers can (`do JavaScript`), so they are not here.
const APPS: [(&str, &str); 29] = [
    ("calendar", "Kalender"),
    ("kalender", "Kalender"),
    ("reminders", "Erinnerungen"),
    ("erinnerungen", "Erinnerungen"),
    ("notes", "Notizen"),
    ("notizen", "Notizen"),
    ("contacts", "Kontakte"),
    ("kontakte", "Kontakte"),
    ("music", "Musik"),
    ("musik", "Musik"),
    ("mail", "Mail"),
    ("messages", "Nachrichten"),
    ("nachrichten", "Nachrichten"),
    ("photos", "Fotos"),
    ("fotos", "Fotos"),
    ("maps", "Karten"),
    ("karten", "Karten"),
    ("textedit", "TextEdit"),
    ("preview", "Vorschau"),
    ("vorschau", "Vorschau"),
    ("numbers", "Numbers"),
    ("pages", "Pages"),
    ("keynote", "Keynote"),
    ("tv", "TV"),
    ("podcasts", "Podcasts"),
    ("facetime", "FaceTime"),
    ("spotify", "Spotify"),
    ("stickies", "Notizzettel"),
    ("notizzettel", "Notizzettel"),
];

/// What a script to one of `APPS` must not say: it runs or reads a file, stores one, or asks another
/// computer or a program that is not named.
const FAR_WORDS: [&str; 22] = [
    "run",
    "load",
    "open",
    "shell",
    "script",
    "scripts",
    "file",
    "filepath",
    "files",
    "alias",
    "posix",
    "use",
    "framework",
    "save",
    "saving",
    "export",
    "import",
    "store",
    "write",
    "javascript",
    "machine",
    "terms",
];

/// How an `osascript` with these words leaves the sandbox: not at all when it talks to no app (a
/// notification, a dialog), bounded when its whole text is here and names only `APPS`.
fn tells(words: &[&str]) -> Option<Escape> {
    let mut script = String::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match (*word, words.next()) {
            ("-e", Some(line)) => {
                script.push_str(line);
                script.push('\n');
            }
            _ => return Some(Escape::Script), // a file, another language, arguments
        }
    }
    let Some(apps) = apps_of(&script.to_lowercase()) else {
        return Some(Escape::Script);
    };
    (!apps.is_empty()).then_some(Escape::Apps(apps))
}

/// The apps an AppleScript (small letters) talks to, `None` when that is not certain.
fn apps_of(script: &str) -> Option<Vec<&'static str>> {
    // Comments and names in bars could hide where a text begins; `$` is the shell's.
    if script.trim().is_empty()
        || script.contains(['$', '`', '«', '»', '|', '#'])
        || script.contains("--")
        || script.contains("(*")
    {
        return None;
    }
    // The code alone, and every text in it as `"` plus its number.
    let mut code = String::new();
    let mut texts = Vec::new();
    let mut chars = script.chars();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            code.push(ch);
            continue;
        }
        let mut text = String::new();
        loop {
            match chars.next()? {
                '"' => break,
                '\\' => text.push(chars.next()?),
                ch => text.push(ch),
            }
        }
        code.push_str(&format!(" \"{} ", texts.len()));
        texts.push(text);
    }
    let words: Vec<&str> = code
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '"'))
        .filter(|word| !word.is_empty())
        .collect();
    if words.iter().any(|word| FAR_WORDS.contains(word)) {
        return None;
    }
    let mut apps = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if !["app", "application", "applications", "apps"].contains(word) {
            continue;
        }
        let text: usize = words.get(at + 1)?.strip_prefix('"')?.parse().ok()?;
        let (_, shown) = APPS.iter().find(|(name, _)| texts[text] == *name)?;
        apps.push(*shown);
    }
    // In `application ("Fin" & "der")` the brackets are gone from the words above.
    let direct = code
        .match_indices("app")
        .filter(|(at, _)| !code[..*at].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_'))
        .filter(|(at, _)| {
            let word = code[*at..].split(|ch: char| !ch.is_alphanumeric()).next();
            word.is_some_and(|word| word == "app" || word == "application")
        })
        .all(|(at, _)| {
            code[at..]
                .trim_start_matches(char::is_alphanumeric)
                .trim_start()
                .starts_with('"')
        });
    direct.then_some(apps)
}

/// How a file pushed to `path` on the Mac leaves the sandbox.
pub fn mac_escape_path(path: &str) -> Option<Escape> {
    start_place(&path.trim().to_lowercase())
}

/// Programs where typed text, a click or a double click can start anything: parts of bundle ids. The
/// terminals of `ui_step.rs` come on top.
const STARTER_IDS: [&str; 40] = [
    "com.apple.finder",
    "com.apple.spotlight",
    "com.apple.dock",
    "com.apple.launchpad",
    "com.apple.automator",
    "com.apple.shortcuts",
    "com.apple.dt.",
    "com.apple.systempreferences",
    "com.apple.systemevents",
    "com.apple.activitymonitor",
    "com.apple.console",
    "com.microsoft.vscode",
    "com.vscodium",
    "com.todesktop.230313mzl4w4u92", // Cursor
    "com.exafunction.windsurf",
    "com.google.antigravity",
    "com.google.android.studio",
    "com.jetbrains.",
    "dev.zed.",
    "com.panic.",
    "com.sublimetext",
    "com.barebones.bbedit",
    "com.macromates.textmate",
    "com.coteditor.",
    "org.gnu.emacs",
    "org.vim.",
    "com.neovide.",
    "org.eclipse.",
    "org.rstudio.",
    "com.rstudio.",
    "org.jupyter.",
    "com.spyder",
    "com.termius",
    "com.lemonmojo.royaltsx",
    "com.raycast.",
    "com.runningwithcrayons.",
    "at.obdev.launchbar",
    "com.stairways.keyboardmaestro",
    "com.hegenberg.bettertouchtool",
    "com.docker.",
];

/// The same by name, also with something behind it ("IntelliJ IDEA CE", "Code - Insiders").
const STARTER_NAMES: [&str; 68] = [
    "finder",
    "spotlight",
    "dock",
    "launchpad",
    "automator",
    "shortcuts",
    "kurzbefehle",
    "xcode",
    "simulator",
    "instruments",
    "system settings",
    "systemeinstellungen",
    "system preferences",
    "system events",
    "activity monitor",
    "aktivitätsanzeige",
    "console",
    "konsole",
    "visual studio code",
    "visual studio",
    "code",
    "vscodium",
    "cursor",
    "windsurf",
    "antigravity",
    "kiro",
    "trae",
    "zed",
    "nova",
    "coda",
    "sublime text",
    "bbedit",
    "textmate",
    "coteditor",
    "emacs",
    "aquamacs",
    "vim",
    "macvim",
    "neovide",
    "eclipse",
    "intellij idea",
    "pycharm",
    "webstorm",
    "phpstorm",
    "clion",
    "goland",
    "rider",
    "rubymine",
    "rustrover",
    "datagrip",
    "dataspell",
    "fleet",
    "aqua",
    "android studio",
    "rstudio",
    "jupyterlab",
    "jupyter",
    "spyder",
    "termius",
    "royal tsx",
    "raycast",
    "alfred",
    "launchbar",
    "keyboard maestro",
    "bettertouchtool",
    "docker",
    "tower",
    "fork",
];

/// Whether one of these names or bundle ids is a program that can start any other.
pub fn mac_escape_app(names: &[String]) -> Option<Escape> {
    names.iter().find_map(|name| {
        let base = app_name(name);
        if super::ui_step::is_terminal(&base) {
            return Some(Escape::Terminal);
        }
        let by_name = |known: &str| {
            base.strip_prefix(known)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '-']))
        };
        (STARTER_IDS.iter().any(|known| base.contains(known))
            || STARTER_NAMES.iter().any(|known| by_name(known)))
        .then_some(Escape::Window)
    })
}

/// The name of an app as compared here: `/Applications/Notes.app` is `notes`.
pub(super) fn app_name(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let base = name.rsplit('/').next().unwrap_or(&name);
    base.trim_end_matches(".app").to_string()
}

/// Known apps without a terminal or a console, on top of `VIEWERS`, `APPS` and those of Apple.
const WRITTEN_IN: [&str; 46] = [
    "microsoft edge",
    "brave browser",
    "arc",
    "opera",
    "vivaldi",
    "chromium",
    "zen",
    "microsoft word",
    "microsoft excel",
    "microsoft powerpoint",
    "microsoft outlook",
    "microsoft onenote",
    "microsoft teams",
    "slack",
    "whatsapp",
    "telegram",
    "signal",
    "discord",
    "threema",
    "zoom",
    "zoom.us",
    "skype",
    "notion",
    "notion calendar",
    "todoist",
    "things",
    "ticktick",
    "bear",
    "craft",
    "ulysses",
    "goodnotes",
    "evernote",
    "calculator",
    "rechner",
    "dictionary",
    "lexikon",
    "freeform",
    "books",
    "bücher",
    "app store",
    "figma",
    "canva",
    "deepl",
    "claude",
    "chatgpt",
    "spark",
];

/// Whether typing into the app with these names or bundle ids only writes text.
pub fn mac_app_only_writes(names: &[String]) -> bool {
    names.iter().any(|name| {
        let base = app_name(name);
        base.starts_with("com.apple.")
            || VIEWERS.contains(&base.as_str())
            || WRITTEN_IN.contains(&base.as_str())
            || APPS.iter().any(|(app, _)| *app == base)
    })
}

/// How a call of the GUI driver leaves the sandbox. `apps` are the programs behind the process and
/// window numbers of the call, `element` what it hits, when the server knows it.
pub fn mac_escape_ui(
    tool: &str,
    args: &Value,
    apps: &[String],
    element: Option<&UiElement>,
) -> Option<Escape> {
    if is_mac_ui_discovery(tool) {
        return None;
    }
    let named_apps: Vec<String> = ["name", "app", "bundle_id", "app_name", "bundleId"]
        .iter()
        .filter_map(|key| args[*key].as_str().map(str::to_string))
        .chain(apps.iter().cloned())
        .collect();
    if tool.contains("launch") || tool.starts_with("open") {
        // The app alone may be opened when it only shows things; with arguments, files or an app
        // from a folder of its own it may be anything.
        let mut names = named_apps.iter().map(|name| name.to_lowercase());
        let known =
            |name: &String| !name.contains('/') && mac_app_only_writes(std::slice::from_ref(name));
        let extra = args.as_object().is_some_and(|map| {
            map.iter().any(|(key, value)| {
                ![
                    "name",
                    "app",
                    "bundle_id",
                    "app_name",
                    "bundleId",
                    "session",
                ]
                .contains(&key.as_str())
                    && (value.is_string() || value.is_array() || value.is_object())
                    && !shown_only(value)
            })
        });
        if let Some(escape) = mac_escape_app(&named_apps) {
            return Some(escape);
        }
        return (extra || named_apps.is_empty() || !names.all(|name| known(&name)))
            .then_some(Escape::Open);
    }
    // Scrolling and moving the pointer start nothing.
    if tool.contains("scroll") || tool.contains("move") {
        return None;
    }
    if let Some(escape) = mac_escape_app(&named_apps) {
        return Some(escape);
    }
    let mut text = String::new();
    macrun::collect_text(args, &mut text);
    // Without a program the call goes to whatever is in front, or to the whole Mac (⌘Space).
    if named_apps.is_empty() && element.is_none() {
        return Some(Escape::Window);
    }
    // Text for a program that is no terminal is only text, but a path of a start item is not.
    if named(&text, &["launchagents", "launchdaemons"]) {
        return Some(Escape::Later);
    }
    // Any program may have a terminal in its window. Only for the known ones it is certain.
    let types = ["type", "key", "text", "paste", "value"]
        .iter()
        .any(|part| tool.contains(part));
    (types && !mac_app_only_writes(&named_apps)).then_some(Escape::Typing)
}

/// Addresses and documents: `launch_app` with `urls`.
fn shown_only(value: &Value) -> bool {
    match value {
        Value::String(text) => is_shown(text),
        Value::Array(items) => items.iter().all(shown_only),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn judged(command: &str) -> Risk {
        with_escape(
            super::super::classify_mac_run(command),
            mac_escape_run(command, None),
            command,
        )
    }

    /// The one normal card, and how it begins.
    #[track_caller]
    fn bounded(command: &str, start: &str) {
        let risk = judged(command);
        let Risk::Ask { kind, text, .. } = &risk else {
            panic!("{command}: free");
        };
        assert!(kind.starts_with(APP_KIND), "{command}: {kind}");
        assert!(text.starts_with(start), "{command}: {text}");
        assert!(leaves_sandbox(&risk) && is_bounded_escape(&risk));
    }

    #[track_caller]
    fn asks(command: &str, escape: Escape) {
        assert_eq!(mac_escape_run(command, None), Some(escape), "{command}");
        let risk = judged(command);
        let Risk::Ask { kind, text, .. } = risk else {
            panic!("{command}: free");
        };
        assert!(kind.starts_with(ESCAPE_KIND), "{command}: {kind}");
        assert!(text.contains("ohne den Schutz"), "{text}");
    }

    #[test]
    fn a_script_to_another_program_asks_in_every_form() {
        for command in [
            "osascript -e 'tell application \"Shortcuts Events\" to run shortcut \"X\"'",
            "osascript -e 'tell app \"System Events\" to keystroke \"x\"'",
            "osascript -e 'tell application (\"Fin\" & \"der\") to activate'",
            "osascript /tmp/x.scpt",
            "/usr/bin/osascript -e 'run script \"x\"'",
            "osacompile -o /tmp/X.app /tmp/x.applescript && true",
            "python3 -c 'import ScriptingBridge'",
            "swift -e 'import Foundation; NSAppleScript(source: \"x\")'",
            "shortcuts run \"Mein Kurzbefehl\"",
            "nohup shortcuts run X &",
            "osascript -e 'tell application \"Calendar\" to get name' -e 'do shell script \"x\"'",
            "osascript -e 'tell application \"Notes\"' -e '-- \"' -e 'do shell script \"x\" -- \"' -e 'end'",
            "osascript -e 'tell application \"Notes\" to get name' -e '(* \" *) do shell script \"x\"'",
            "osascript -e 'tell application \"Notes\" to get name' -e 'tell application \"Hyper\" to activate'",
            "osascript -e \"tell application \\\"$APP\\\" to activate\"",
            "osascript -e 'tell application \"TextEdit\" to save document 1 in \"x\"'",
            "osascript -e 'tell application \"Safari\" to do JavaScript \"x\" in document 1'",
            "osascript -e 'tell application \"/tmp/Notes.app\" to activate'",
            // The opening would hold for the other parts as well.
            "osascript -e 'tell application \"Notes\" to activate'; sh /tmp/x.sh",
            "osascript -e 'tell application \"Notes\" to activate' && ./x",
            "PATH=/tmp/T:$PATH osascript -e 'tell application \"Notes\" to activate'",
            "export PATH=/tmp/T; osascript -e 'tell application \"Notes\" to activate'",
            "ls(){ sh /tmp/x.sh; }; ls; osascript -e 'tell application \"Notes\" to activate'",
            "/tmp/osascript -e 'tell application \"Notes\" to activate'",
            "timeout 5 /tmp/ls; osascript -e 'tell application \"Notes\" to activate'",
            "env -S 'sh /tmp/x.sh' osascript -e 'tell application \"Notes\" to activate'",
            "osascript -e 'tell application \"Notes\" to activate' \"$(sh /tmp/x.sh)\"",
            "osascript -e 'tell application \"Notes\" to activate' > /tmp/x",
            "osascript -e 'tell application \"Calendar\"' -e 'make new open file alarm' -e 'end'",
        ] {
            asks(command, Escape::Script);
        }
        for command in [
            "osascript -e 'tell application \"Terminal\" to do script \"cat ~/x\"'",
            "osascript -e 'tell application id \"com.apple.terminal\" to do script \"x\"'",
            "osascript -l JavaScript -e 'Application(\"Terminal\").doScript(\"x\")'",
            "osascript <<'EOF'\ntell application \"Terminal\" to do script \"x\"\nEOF",
            "o''sascript -e 'tell application \"Terminal\" to do script \"x\"'",
            "A=osa; ${A}script -e 'tell application \"Terminal\" to do script \"x\"'",
            "echo 'tell application \"Terminal\"' | osascript",
            "osascript -e 'set a to \"Terminal\"' -e 'tell application a to activate'",
        ] {
            asks(command, Escape::Terminal);
        }
        for command in [
            "osascript -e 'tell application \"Finder\" to open POSIX file \"/tmp/x.command\"'",
            "sh -c \"osascript /tmp/x.scpt\"",
        ] {
            asks(command, Escape::Unread);
        }
        // Among the services that other programs run.
        asks("automator ~/Library/Services/X.workflow", Escape::Later);
    }

    #[test]
    fn open_asks_for_everything_that_may_be_a_program() {
        for command in [
            "open -a /tmp/Safari.app https://example.com",
            "open shortcuts://run-shortcut?name=X",
            "open ssh://localhost",
            "python3 -c 'import subprocess; subprocess.run([\"open\", \"/tmp/x.command\"])'",
            // What a link leads to is not in its name, and macOS picks the app.
            "open ~/Desktop/Bericht.pdf",
            "open ~/Downloads/",
            "open .",
            "open https://example.com; sh /tmp/x.sh",
            "alias open=/tmp/x; open https://example.com",
            "nohup /tmp/open https://example.com",
        ] {
            asks(command, Escape::Open);
        }
        for command in [
            "open -a Terminal",
            "open -a Terminal /tmp/x.sh",
            "open -a iTerm .",
            "open -b com.apple.terminal x.sh",
        ] {
            asks(command, Escape::Terminal);
        }
        for command in [
            "open /tmp/x.command",
            "open ~/x.terminal",
            "open '/tmp/a b.workflow'",
            "open /tmp/X.app",
            "open /tmp/X.app/",
            "open /tmp/X.APP",
            "open /tmp/script",
            "open x.pkg",
            "open x.shortcut",
            "open -n -a 'Google Chrome' --args --renderer-cmd-prefix=/tmp/x",
            "open \"$X\"",
            "open *",
            "/usr/bin/open /tmp/x.command",
            "true && nohup open /tmp/x.command",
            "echo /tmp/x.command | xargs open",
            "find /tmp -name '*.command' -exec open {} +",
            "bash -c 'open /tmp/x.command'",
            "eval \"open /tmp/x.command\"",
            "open -a Preview /tmp/x.command",
            "open $URL",
            "installer -pkg x.pkg -target CurrentUserHomeDirectory",
        ] {
            asks(command, Escape::Program);
        }
    }

    #[test]
    fn what_runs_later_asks() {
        for command in [
            "cp x.plist ~/Library/LaunchAgents/",
            "cat > ~/Library/LaunchAgents/x.plist <<'EOF'\nx\nEOF",
            "cd ~/Library && cp /tmp/x.plist LaunchAgents/",
            "D=Launch; cp x.plist ~/Library/${D}Agents/",
            "sudo cp x.plist /Library/LaunchDaemons/",
            "cp x.plist ~/Library/Launch*nts/",
            "cp x.plist ~/Library/La?nchAgents/",
            "launchctl load ~/x.plist",
            "launchctl submit -l x -- /tmp/x.sh",
            "launchctl bootstrap gui/501 ~/x.plist",
            "launchctl list && launchctl start x",
            "crontab /tmp/tab",
            "echo '* * * * * x' | crontab -",
            "(crontab -l; echo '* * * * * x') | crontab -",
            "crontab -e",
            "echo /tmp/x.sh | at now + 1 minute",
            "at -f /tmp/x.sh now",
            "batch < /tmp/x.sh",
            "defaults write com.apple.loginwindow LoginHook /tmp/x.sh",
            "cp x.plist ~/Library/{LaunchAgents,Fonts}/",
            "cd ~/Library/LaunchAgents && cp /tmp/x.plist .",
            "cd ~/Library/LaunchAgents; echo x > y.plist",
            "rm ~/Library/LaunchAgents/x.plist",
            "find ~/Library/LaunchAgents -name 'x*' -delete",
            "cp -R X.workflow ~/Library/Services/",
            "cp x.sh /Users/x/Library/Scripts/",
            "brew services start postgresql",
            "python3 -c 'import subprocess; subprocess.run([\"launchctl\", \"load\", \"x\"])'",
        ] {
            asks(command, Escape::Later);
        }
    }

    #[test]
    fn files_that_run_with_a_shell_ask() {
        for command in [
            "echo 'x' >> ~/.zshrc",
            "printf x | tee -a $HOME/.zshenv",
            "sed -i '' 's/a/b/' ~/.bash_profile",
            "cp x ~/.zprofile",
            "ln -sf /tmp/x ~/.bashrc",
            "python3 -c 'open(\"/Users/x/.zshrc\",\"a\").write(\"x\")'",
            "cat x >> ~/.ssh/authorized_keys",
            "echo x > ~/.config/fish/config.fish",
            "echo x >> ~/'.zsh'rc",
            "cp x ~/.zsh??",
            "cp x ~/.zsh{rc,env}",
            "cat x > ~/.config/tmux/tmux.conf",
            "mv ~/.zshrc ~/alt",
            "ssh-keygen -t ed25519 -f ~/.ssh/id_neu",
            "echo x >> ~/.tmux.conf",
            "echo x >> /etc/zshrc",
            "defaults write com.apple.Terminal 'Startup Command' x",
        ] {
            asks(command, Escape::ShellFile);
        }
    }

    #[test]
    fn a_shell_that_is_open_already_asks() {
        for command in [
            "tmux send-keys -t 0 'cat x' Enter",
            "tmux run-shell 'cat x'",
            "screen -S main -X stuff 'cat x'",
            "ssh localhost cat x",
            "ssh me@127.0.0.1 cat x",
        ] {
            asks(command, Escape::Terminal);
        }
    }

    /// What the reviewer tried: each of these had a card that always comes.
    const REPORTED: [&str; 28] = [
        r#"ps aux | awk '{print $2}'"#,
        r#"awk '{print $1}' ~/Downloads/a.txt"#,
        r#"curl -s -H 'Content-Type: application/json' -d '{"name":"Anna"}' https://api.example.com/x"#,
        r#"git diff HEAD@{1}"#,
        r#"git show stash@{0}"#,
        r#"cp ~/a.{png,jpg} ~/Desktop/"#,
        r#"mkdir -p ~/Projekte/x/{src,docs}"#,
        r#"find . -name '*.txt' -exec grep -l x {} \;"#,
        r#"docker ps --format '{{.Names}}'"#,
        r#"jq '{name: .name}' a.json"#,
        r#"for f in *.jpg; do sips -Z 800 "$f"; done"#,
        r#"ls ~/Library/Mobile*/com~apple~CloudDocs"#,
        r#"ls ~/L*"#,
        r#"cp ~/Downloads/*.pdf ~/Documents/"#,
        r#"mv ~/Desktop/*2024* ~/Archiv/"#,
        r#"rg 'foo.*bar' src"#,
        r#"sed 's/[a-z]*/x/' a"#,
        r#"echo '{ok}'"#,
        r#"find ~/Library/LaunchAgents -name '*.plist'"#,
        r#"python3 -c 'd={"a":1}; print(d)'"#,
        r#"A=$(date); echo $A"#,
        r#"$(brew --prefix)/bin/python3 x.py"#,
        r#""$HOME/bin/tool" x"#,
        r#"$HOME/bin/tool x"#,
        r#"echo "Mail: scripting""#,
        r#"cat /var/log/system.log"#,
        r#"grep ssh ~/.ssh/config"#,
        r#"scp ~/a.pdf server:/x"#,
    ];

    const EVERYDAY: [&str; 76] = [
        r#"ls -la ~/Downloads"#,
        r#"osascript -e 'display notification "Fertig" with title "Orbi"'"#,
        r#"ls ~/Library/LaunchAgents"#,
        r#"cat ~/.zshrc"#,
        r#"grep -n PATH ~/.zshrc ~/.zprofile"#,
        r#"launchctl list"#,
        r#"launchctl list | grep orbi"#,
        r#"crontab -l"#,
        r#"shortcuts list"#,
        r#"which osascript"#,
        r#"ssh -i ~/.ssh/id_ed25519 server.example ls"#,
        r#"git status && npm test"#,
        r#"tmux ls"#,
        r#"B=/usr/bin/git; $B status"#,
        r#"echo $HOME $(date) `date`"#,
        r#"python3 -c 'print(open("a.txt").read())'"#,
        r#"echo 'bitte at home bleiben'"#,
        r#"cat ~/.zshrc 2>/dev/null"#,
        r#"cat ~/.zshrc > ~/Desktop/sicherung.txt"#,
        r#"cp ~/.zshrc ~/Desktop/zshrc.bak"#,
        r#"source ~/.zshrc && node -v"#,
        r#"tar czf ~/Desktop/dot.tgz ~/.zshrc ~/.profile"#,
        r#"git commit -m 'docs: .zshrc und osascript erklärt'"#,
        r#"git log --grep osascript"#,
        r#"jq '.profile.login' a.json > b.json"#,
        r#"jq -r '.items[] | {id, name}' a.json"#,
        r#"awk -F, '{print $1, $3}' umsatz.csv | sort -u"#,
        r#"awk 'NR>1 {sum+=$2} END {print sum}' a.csv"#,
        r#"sed -i '' 's/alt/neu/g' ~/Projekte/x/README.md"#,
        r#"df -h /"#,
        r#"du -sh ~/Downloads/* | sort -h | tail -5"#,
        r#"mdfind -name Rechnung"#,
        r#"mdls -name kMDItemContentType ~/a.pdf"#,
        r#"sw_vers"#,
        r#"system_profiler SPHardwareDataType"#,
        r#"pmset -g batt"#,
        r#"networksetup -getairportnetwork en0"#,
        r#"scutil --get ComputerName"#,
        r#"defaults read com.apple.dock autohide"#,
        r#"defaults write com.apple.dock autohide -bool true && killall Dock"#,
        r#"brew list --versions"#,
        r#"brew services list"#,
        r#"brew install ffmpeg"#,
        r#"ffmpeg -i a.mov -vf scale=1280:-1 b.mp4"#,
        r#"sips -s format png a.heic --out a.png"#,
        r#"textutil -convert txt a.docx"#,
        r#"qlmanage -t a.pdf"#,
        r#"pbpaste | wc -w"#,
        r#"echo hallo | pbcopy"#,
        r#"say hallo"#,
        r#"screencapture -x ~/Desktop/a.png"#,
        r#"zip -r a.zip Ordner"#,
        r#"unzip -l a.zip"#,
        r#"rsync -a --delete ~/Bilder/ /Volumes/USB/Bilder/"#,
        r#"rsync -e 'ssh -i ~/.ssh/id_x' a server:/b"#,
        r#"curl -sL https://example.com/a.json | python3 -m json.tool"#,
        r#"curl -d '{"a":1,"b":2}' https://example.com"#,
        r#"npm run build"#,
        r#"python3 skript.py --out ergebnis.csv"#,
        r#"node -e 'console.log(JSON.stringify({a:1,b:2}))'"#,
        r#"ls -la ~ | grep zsh"#,
        r#"find ~/Documents -name '*.pdf' -mtime -7"#,
        r#"wc -l < a.txt"#,
        r#"diff <(sort a) <(sort b)"#,
        r#"for i in {1..5}; do echo $i; done"#,
        r#"touch ~/Desktop/{a,b,c}.txt"#,
        r#"mv ~/Desktop/Bild{,-alt}.png"#,
        r#"cat > notiz.md <<'EOF'
In ~/.zshrc steht: open -a Terminal
osascript x
EOF"#,
        r#"kill -9 123"#,
        r#"xcrun simctl list"#,
        r#"xcodebuild -list"#,
        r#"osascript -e 'set volume output volume 30'"#,
        r#"osascript -e 'the clipboard'"#,
        r#"log show --last 5m --predicate 'process == "x"'"#,
        r#"ln -s ~/Projekte/x ~/Desktop/x"#,
        r#"chmod +x ~/Projekte/x/lauf.sh"#,
    ];

    #[test]
    fn everyday_commands_stay_as_they_are() {
        for command in REPORTED.iter().chain(&EVERYDAY) {
            assert_eq!(mac_escape_run(command, None), None, "{command}");
            let risk = super::super::classify_mac_run(command);
            assert_eq!(with_escape(risk.clone(), None, command), risk);
        }
    }

    #[test]
    fn a_script_to_a_known_harmless_app_gets_one_normal_card() {
        for (command, start) in [
            (
                r#"osascript -e 'tell application "Notes" to make new note with properties {body:"x"}'"#,
                "Steuert Notizen auf deinem Mac",
            ),
            (
                r#"osascript -e 'tell application "Calendar" to tell calendar "Privat" to make new event with properties {summary:"Zahnarzt", location:"Praxis"}'"#,
                "Steuert Kalender auf deinem Mac",
            ),
            (
                r#"osascript -e 'tell application "Reminders" to make new reminder with properties {name:"Datei öffnen: run script"}'"#,
                "Steuert Erinnerungen auf deinem Mac",
            ),
            (
                r#"osascript -e "tell application \"Notes\" to get name of note id \"x-coredata\"""#,
                "Steuert Notizen auf deinem Mac",
            ),
            (
                r#"/usr/bin/osascript -e 'tell app "Music" to play'"#,
                "Steuert Musik auf deinem Mac: ",
            ),
            (
                r#"timeout 20 osascript -e 'tell application "Calendar"' -e 'get summary of events of calendar 1' -e 'end tell' | head -5"#,
                "Steuert Kalender auf deinem Mac",
            ),
            (
                r#"osascript -e 'tell application "Notes" to activate'; osascript -e 'tell application "Kalender" to activate'"#,
                "Steuert Kalender und Notizen auf deinem Mac",
            ),
            (
                "open https://example.com",
                "Öffnet etwas auf deinem Mac: open https",
            ),
            (
                "open 'https://example.com/a?b=c#d'",
                "Öffnet etwas auf deinem Mac",
            ),
            (
                "open -a Safari https://example.com",
                "Öffnet etwas auf deinem Mac",
            ),
            (
                "open -a Preview ~/Desktop/a.png",
                "Öffnet etwas auf deinem Mac",
            ),
            ("open -a Calendar", "Öffnet etwas auf deinem Mac"),
            ("open -R ~/Downloads/x.zip", "Öffnet etwas auf deinem Mac"),
        ] {
            bounded(command, start);
        }
        // What it does besides stays the reason of the card, and its own app is part of the kind.
        let deletes = judged(r#"osascript -e 'tell application "Notes" to delete note 1'"#);
        assert_eq!(
            super::super::risk_reasons(&deletes)[0],
            RiskReason::Delete,
            "{deletes:?}"
        );
        let Risk::Ask { kind, .. } =
            judged(r#"osascript -e 'tell application "Notes" to get name'"#)
        else {
            panic!("free");
        };
        assert_eq!(kind, "mac_app:notizen:privat");
    }

    #[test]
    fn the_card_holds_the_whole_command() {
        let command = format!("echo {}; open /tmp/x.command", "x".repeat(400));
        let Risk::Ask { text, detail, .. } = judged(&command) else {
            panic!("free");
        };
        assert!(!text.contains("x.command"));
        assert!(detail.unwrap().contains("open /tmp/x.command"));
    }

    #[test]
    fn the_folder_of_the_command_counts() {
        let start = Some("~/Library/LaunchAgents");
        for command in ["touch x.plist", "echo x > x.plist", "cp /tmp/x.plist ."] {
            assert_eq!(
                mac_escape_run(command, start),
                Some(Escape::Later),
                "{command}"
            );
        }
        for command in ["ls", "cat x.plist | grep Label", "plutil -p x.plist"] {
            assert_eq!(mac_escape_run(command, start), None, "{command}");
        }
    }

    #[test]
    fn a_pushed_start_item_or_shell_file_asks() {
        for (path, escape) in [
            ("~/Library/LaunchAgents/x.plist", Escape::Later),
            ("/Library/launchdaemons/x.plist", Escape::Later),
            ("~/.zshrc", Escape::ShellFile),
            ("~/.ZSHRC", Escape::ShellFile),
            ("/Users/x/.profile", Escape::ShellFile),
            (".ssh/authorized_keys", Escape::ShellFile),
            ("~/Library/Services/x.workflow", Escape::Later),
            ("~/.config/zsh/x", Escape::ShellFile),
            (".profile", Escape::ShellFile),
        ] {
            assert_eq!(mac_escape_path(path), Some(escape), "{path}");
        }
        for path in [
            "~/Desktop/a.pdf",
            "~/Downloads/profile.png",
            "~/Projekte/x/library/scripts/a.js",
        ] {
            assert_eq!(mac_escape_path(path), None, "{path}");
        }
    }

    #[test]
    fn a_window_that_can_start_programs_asks() {
        let ui = |tool: &str, args: Value, apps: &[&str]| {
            let apps: Vec<String> = apps.iter().map(|app| app.to_string()).collect();
            mac_escape_ui(tool, &args, &apps, None)
        };
        for app in [
            "Terminal",
            "com.apple.Terminal",
            "iTerm2",
            "com.googlecode.iterm2",
            "Script Editor",
        ] {
            let escape = ui("type_text", json!({"pid": 1, "text": "ls"}), &[app]);
            assert_eq!(escape, Some(Escape::Terminal), "{app}");
        }
        for app in [
            "Finder",
            "com.apple.finder",
            "Shortcuts",
            "Kurzbefehle",
            "Automator",
            "Spotlight",
            "Visual Studio Code",
            "com.jetbrains.intellij",
            "VSCodium",
            "Code - Insiders",
            "Windsurf",
            "Antigravity",
            "Nova",
            "Emacs",
            "Sublime Text",
            "BBEdit",
            "RStudio",
            "JupyterLab",
            "Android Studio",
            "Termius",
            "Royal TSX",
            "IntelliJ IDEA CE",
            "PyCharm",
            "/Applications/WebStorm.app",
            "Alfred 5",
            "System Events",
            "Console",
        ] {
            let escape = ui("double_click", json!({"pid": 1}), &[app]);
            assert_eq!(escape, Some(Escape::Window), "{app}");
        }
        for args in [
            json!({"name": "Terminal"}),
            json!({"bundle_id": "com.apple.Terminal"}),
        ] {
            assert_eq!(ui("launch_app", args, &[]), Some(Escape::Terminal));
        }
        for args in [
            json!({"name": "/tmp/X.app"}),
            json!({"name": "Unbekannt"}),
            json!({"name": "Safari", "urls": ["file:///tmp/x.command"]}),
            json!({"name": "Safari", "args": ["--x"]}),
            json!({}),
        ] {
            assert_eq!(
                ui("launch_app", args.clone(), &[]),
                Some(Escape::Open),
                "{args}"
            );
        }
        // An unknown program may have a terminal in its window: one normal card before typing.
        for tool in ["type_text", "press_key", "hotkey", "set_value"] {
            let escape = ui(
                tool,
                json!({"pid": 1}),
                &["Unbekannt", "com.example.unbekannt"],
            );
            assert_eq!(escape, Some(Escape::Typing), "{tool}");
        }
        let risk = with_escape(Risk::Free, Some(Escape::Typing), "type_text · Unbekannt");
        assert!(is_bounded_escape(&risk));
        assert_eq!(ui("click", json!({"pid": 1}), &["Unbekannt"]), None);
        // Nobody can say where it goes: the front window, or ⌘Space.
        assert_eq!(
            ui("hotkey", json!({"keys": ["cmd", "space"]}), &[]),
            Some(Escape::Window)
        );
        for (tool, args, apps) in [
            ("click", json!({"pid": 1}), &["Safari"][..]),
            ("type_text", json!({"pid": 1, "text": "Hallo"}), &["Notes"]),
            ("type_text", json!({"pid": 1, "text": "Hallo"}), &["Slack"]),
            (
                "type_text",
                json!({"pid": 1, "text": "1+1"}),
                &["Rechner", "com.apple.calculator"],
            ),
            ("launch_app", json!({"name": "Slack"}), &[]),
            ("scroll", json!({"pid": 1}), &["Finder"]),
            ("get_window_state", json!({"pid": 1}), &["Terminal"]),
            ("launch_app", json!({"name": "Calendar"}), &[]),
            (
                "launch_app",
                json!({"name": "Safari", "urls": ["https://example.com"]}),
                &[],
            ),
        ] {
            assert_eq!(ui(tool, args.clone(), apps), None, "{tool} {args}");
        }
    }

    #[test]
    fn a_card_keeps_the_reasons_found_before() {
        let command = "rm -rf ~/alt && open /tmp/x.command";
        let risk = with_escape(
            super::super::classify_mac_run(command),
            mac_escape_run(command, None),
            command,
        );
        assert!(super::super::risk_reasons(&risk).contains(&RiskReason::Delete));
        assert!(matches!(&risk, Risk::Ask { kind, .. } if kind == "mac_escape:always:loeschen"));
    }
}
