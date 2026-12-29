use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ask, has_word, merge, word_tails,
};

const BACKTICK: char = '\u{60}';

pub(super) fn classify_shell(command: &str) -> Risk {
    super::spelling::with_plain(shell_as_given(command), command, shell_as_given)
}

fn shell_as_given(command: &str) -> Risk {
    if command.len() > super::bash::MAX_INPUT {
        return with_kind(super::bash::unclear(command), "mac_shell");
    }
    if let Some(text) = hard_delete(command) {
        return card("mac_shell", Delete, text, command);
    }
    if has_word(command, "osascript") {
        let risk = classify_applescript(command);
        if risk != Risk::Free {
            return with_kind(risk, "mac_shell");
        }
    }

    // Orbit's Mac runner provides a trash shim for these PATH-resolved names.
    let mut rewritten = String::new();
    let aliases = ["rm", "rmdir", "unlink"];
    let segments = command.split_inclusive(|ch: char| {
        ch.is_whitespace() || ";&|('\"\\".contains(ch) || ch == BACKTICK
    });
    for segment in segments {
        let name = segment.trim_end_matches(char::is_whitespace);
        rewritten.push_str(if aliases.contains(&name) {
            "orbit_papierkorb"
        } else {
            name
        });
        rewritten.push_str(&segment[name.len()..]);
    }

    let mut risks = vec![with_kind(
        super::bash::classify_bash_in(&rewritten, super::bash::Place::Away),
        "mac_shell",
    )];
    for script in super::bash::started_scripts(command) {
        let risk = match script.reader {
            super::bash::Reader::Shell => classify_shell(&script.text),
            super::bash::Reader::Code => script.risk(super::bash::Place::Away),
            super::bash::Reader::AppleScript => classify_applescript(&script.text),
        };
        risks.push(with_kind(risk, "mac_shell"));
    }
    let mut risk = merge(risks);
    if let Risk::Ask { text, detail, .. } = &mut risk {
        *text = text.replace("orbit_papierkorb", "rm");
        if let Some(detail) = detail {
            *detail = detail.replace("orbit_papierkorb", "rm");
        }
    }
    risk
}

pub(super) fn hard_delete(command: &str) -> Option<&'static str> {
    for path in ["/bin/", "/usr/bin/"] {
        if command.match_indices(path).any(|(at, _)| {
            let before = &command[..at];
            (before.is_empty()
                || before.ends_with(|ch: char| {
                    ch.is_whitespace() || ";&|('\"".contains(ch) || ch == BACKTICK
                }))
                && ["rm", "rmdir", "unlink"].iter().any(|name| {
                    command[at + path.len()..]
                        .strip_prefix(name)
                        .is_some_and(|tail| !tail.starts_with(super::ascii_word))
                })
        }) {
            return Some("Löscht am Papierkorb vorbei");
        }
    }
    if word_tails(command, "find").any(|tail| {
        !tail.starts_with(super::ascii_word)
            && tail
                .split([';', '&', '|'])
                .next()
                .unwrap_or_default()
                .match_indices("-delete")
                .any(|(at, word)| {
                    tail[..at].ends_with(char::is_whitespace)
                        && !tail[at + word.len()..].starts_with(super::ascii_word)
                })
    }) {
        return Some("find -delete löscht endgültig");
    }
    if any_word(command, &["shred", "srm"]) {
        return Some("Überschreibt und löscht endgültig");
    }
    mac_delete(command)
}

/// A script in Python, Node, Ruby or Perl that deletes files for good (`shutil.rmtree`,
/// `fs.rmSync`, `FileUtils.rm_rf`, `unlink`): no trash and no path to read, so it asks.
pub(super) fn script_delete(command: &str) -> Option<&'static str> {
    if [
        "os.remove",
        "os.unlink",
        "os.rmdir",
        "os.removedirs",
        "shutil.rmtree",
    ]
    .iter()
    .any(|name| call(command, name))
        || word_tails(command, "Path(").any(|tail| {
            tail.split_once(')').is_some_and(|(_, rest)| {
                rest.strip_prefix(".unlink")
                    .is_some_and(|tail| tail.trim_start().starts_with('('))
            })
        })
        || command.match_indices(".unlink(").any(|(at, word)| {
            let tail = command[at + word.len()..].trim_start();
            tail.starts_with("missing_ok") || tail.starts_with(')')
        })
    {
        return Some("Skript löscht endgültig (Python)");
    }
    if python_import_deletes(command) {
        return Some("Skript löscht endgültig (Python)");
    }
    let methods = ["rm", "rmSync", "unlink", "unlinkSync", "rmdir", "rmdirSync"];
    if word_tails(command, "fs.").any(|tail| {
        let tail = tail.strip_prefix("promises.").unwrap_or(tail);
        methods.iter().any(|name| {
            tail.strip_prefix(name)
                .is_some_and(|tail| tail.trim_start().starts_with('('))
        })
    }) || ["rmSync", "unlinkSync", "rmdirSync"]
        .iter()
        .any(|name| call(command, name))
        || node_fs_deletes(command)
    {
        return Some("Skript löscht endgültig (Node)");
    }
    if any_word(
        command,
        &[
            "File.delete",
            "FileUtils.rm",
            "FileUtils.rm_rf",
            "FileUtils.rm_r",
            "FileUtils.rm_f",
            "Dir.delete",
            "Dir.rmdir",
            "Dir.unlink",
        ],
    ) || word_tails(command, "unlink").any(|tail| {
        let tail = tail.trim_start();
        tail.strip_prefix('(')
            .unwrap_or(tail)
            .trim_start()
            .starts_with(['\'', '"', '$', '@', '<'])
            || tail.trim_start_matches(['(', ' ']).starts_with("glob")
    }) || ["remove_tree", "rmtree"]
        .iter()
        .any(|name| call(command, name) && command.contains("File::Path"))
    {
        return Some("Skript löscht endgültig");
    }
    None
}

/// The names of a Python import after `import`: `name` or `name as alias`, up to its end.
fn imports(tail: &str) -> Vec<(String, String)> {
    let tail = tail.trim_start();
    let list = match tail.strip_prefix('(') {
        Some(list) => list.split(')').next(),
        None => tail.split(['\n', ';', '"', '\'']).next(),
    };
    list.unwrap_or_default()
        .split(',')
        .map(|item| {
            let mut words = item.split_whitespace();
            let name = words.next().unwrap_or_default();
            let alias = match (words.next(), words.next()) {
                (Some("as"), Some(alias)) => alias,
                _ => name,
            };
            (name.to_string(), alias.to_string())
        })
        .collect()
}

/// How the code calls the functions `names` of a Python `module` under the names its imports
/// gave them: `sp.run(` after `import subprocess as sp`, and the bare names (`run(`) of
/// `from subprocess import run`, which are no method of something else.
pub(super) fn imported_calls(
    command: &str,
    module: &str,
    names: &[&str],
) -> (Vec<String>, Vec<String>) {
    let mut dotted = Vec::new();
    let mut bare = Vec::new();
    for tail in word_tails(command, &format!("from {module} import")) {
        for (name, alias) in imports(tail) {
            if name == "*" {
                bare.extend(names.iter().map(|name| format!("{name}(")));
            } else if names.contains(&name.as_str()) {
                bare.push(format!("{alias}("));
            }
        }
    }
    for tail in word_tails(command, "import") {
        for (name, alias) in imports(tail) {
            if name == module && alias != module {
                dotted.extend(names.iter().map(|name| format!("{alias}.{name}(")));
            }
        }
    }
    for calls in [&mut dotted, &mut bare] {
        calls.sort();
        calls.dedup();
    }
    (dotted, bare)
}

/// `from shutil import rmtree`, `from os import remove as r`, `import shutil as s`: the same
/// deletions under the name the import gave them.
fn python_import_deletes(command: &str) -> bool {
    if call(command, "rmtree") {
        return true;
    }
    const OS: [&str; 4] = ["remove", "unlink", "rmdir", "removedirs"];
    // A call of the bare name: `items.remove(x)` is a method of something else.
    let free_call = |name: &str| {
        command.match_indices(name).any(|(at, _)| {
            !command[..at].ends_with(|ch: char| super::ascii_word(ch) || ch == '.')
                && command[at + name.len()..].trim_start().starts_with('(')
        })
    };
    for (module, names) in [("os", &OS[..]), ("shutil", &["rmtree"][..])] {
        for tail in word_tails(command, &format!("from {module} import")) {
            if imports(tail)
                .iter()
                .any(|(name, alias)| match name.as_str() {
                    "*" => names.iter().any(|name| free_call(name)),
                    name => names.contains(&name) && free_call(alias),
                })
            {
                return true;
            }
        }
        for tail in word_tails(command, "import") {
            if imports(tail).iter().any(|(name, alias)| {
                name == module
                    && alias != module
                    && names
                        .iter()
                        .any(|name| call(command, &format!("{alias}.{name}")))
            }) {
                return true;
            }
        }
    }
    false
}

/// `require('fs/promises').rm(…)`, `const {rm} = require('fs')`: in code that loads the file
/// module every `rm(`, `unlink(` and `rmdir(` is a deletion.
fn node_fs_deletes(command: &str) -> bool {
    // Quotes inside a quoted script are escaped (`require(\"fs\")`).
    let code = command.replace('\\', "").replace('"', "'");
    ["require('fs", "node:fs", "from 'fs", "import('fs"]
        .iter()
        .any(|module| code.contains(module))
        && ["rm", "unlink", "rmdir"]
            .iter()
            .any(|name| call(&code, name))
}

fn call(command: &str, name: &str) -> bool {
    word_tails(command, name).any(|tail| tail.trim_start().starts_with('('))
}

fn any_word(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| has_word(text, word))
}

/// `script` with every text in double quotes shortened to `"x"`; an empty one stays `""`.
fn without_texts(script: &str) -> String {
    let mut out = String::new();
    let mut chars = script.chars();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if ch != '"' {
            continue;
        }
        let mut full = false;
        while let Some(ch) = chars.next() {
            match ch {
                '"' => break,
                '\\' => {
                    chars.next();
                    full = true;
                }
                _ => full = true,
            }
        }
        if full {
            out.push('x');
        }
        out.push('"');
    }
    out
}

/// Whether `diskutil` with these (lower case) words erases a disk or a volume for good.
pub(super) fn diskutil_erases(words: &[&str]) -> bool {
    match words {
        [
            "apfs" | "ap" | "corestorage" | "cs" | "appleraid" | "ar",
            verb,
            ..,
        ] => verb.starts_with("delete") || verb.starts_with("erase"),
        [verb, ..] => {
            verb.starts_with("erase")
                || matches!(
                    *verb,
                    "zerodisk" | "secureerase" | "partitiondisk" | "randomdisk" | "reformat"
                )
        }
        [] => false,
    }
}

fn mac_delete(command: &str) -> Option<&'static str> {
    let lower = command.to_ascii_lowercase();
    if word_tails(&lower, "empty").any(|tail| {
        if !tail.starts_with(char::is_whitespace) {
            return false;
        }
        let tail = tail.trim_start();
        let tail = tail
            .strip_prefix("the")
            .filter(|tail| tail.starts_with(char::is_whitespace))
            .unwrap_or(tail);
        tail.trim_start()
            .strip_prefix("trash")
            .is_some_and(|tail| !tail.starts_with(super::ascii_word))
    }) || lower.contains("emptytrash(")
    {
        return Some("Leert den Papierkorb");
    }
    if word_tails(&lower, "diskutil").any(|tail| {
        let words: Vec<&str> = tail
            .split(|ch: char| ch.is_whitespace() || "\"'\\;&|".contains(ch))
            .filter(|word| !word.is_empty())
            .take(2)
            .collect();
        tail.starts_with(char::is_whitespace) && diskutil_erases(&words)
    }) {
        return Some("Löscht ein Laufwerk");
    }
    None
}

/// What a script hands to a shell with `do shell script`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ShellCommands {
    pub commands: Vec<String>,
    /// One of them is not written out (a variable, text put together).
    pub unread: bool,
}

pub(crate) fn shell_commands(script: &str) -> ShellCommands {
    let mut found = ShellCommands::default();
    let tails = word_tails(script, "do shell script")
        .filter(|tail| tail.starts_with(|ch: char| ch.is_whitespace() || ch == '('))
        .chain(
            word_tails(script, "doShellScript")
                .filter_map(|tail| tail.trim_start().strip_prefix('(')),
        );
    for tail in tails {
        let tail = tail.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '(');
        let Some((command, rest)) = quoted_text(tail) else {
            found.unread = true;
            continue;
        };
        // `"sh " & name`: the rest of the command is only known when it runs.
        let rest = rest.trim_start_matches([' ', '\t', ')']);
        found.unread |= rest.starts_with(['&', '+', '¬']);
        found.commands.push(command);
    }
    found
}

/// The string `text` begins with, and what follows it.
fn quoted_text(text: &str) -> Option<(String, &str)> {
    let end = text.chars().next().filter(|ch| matches!(ch, '"' | '\''))?;
    let mut chars = text[1..].chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            ch if ch == end => return Some((out, chars.as_str())),
            '\\' => match chars.next() {
                Some(ch) if ch == end || ch == '\\' => out.push(ch),
                Some(ch) => {
                    out.push('\\');
                    out.push(ch);
                }
                None => break,
            },
            _ => out.push(ch),
        }
    }
    None
}

/// `do shell script` starts its own `/bin/sh` with the system's default PATH, so a trash shim
/// never applies inside it: its text is judged by the rules for `mac run`. Every finding of the
/// script counts (several `do shell script`, a click next to a shortcut) and they are combined.
pub(super) fn classify_applescript(script: &str) -> Risk {
    let mut risks = Vec::new();
    if let Some(text) = mac_delete(script) {
        risks.push(card("mac_applescript", Delete, text, script));
    }
    // `do script` and `write text` type a command into Terminal and iTerm.
    let commands = ["do shell script", "do script", "write text"]
        .iter()
        .flat_map(|word| word_tails(script, word))
        .filter(|tail| tail.starts_with(|ch: char| ch.is_whitespace() || ch == '('))
        .chain(
            ["doShellScript", "doScript"]
                .iter()
                .flat_map(|word| word_tails(script, word))
                .filter_map(|tail| tail.trim_start().strip_prefix('(')),
        );
    for tail in commands {
        // `do script ("…")` is the same as `do script "…"`.
        let tail = tail.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '(');
        let Some(end) = tail.chars().next().filter(|ch| matches!(ch, '"' | '\'')) else {
            continue;
        };
        let tail = &tail[1..];
        let mut chars = tail.chars();
        let mut command = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                ch if ch == end => {
                    risks.push(with_kind(
                        super::classify_mac_run(&command),
                        "mac_applescript",
                    ));
                    break;
                }
                '\\' => match chars.next() {
                    Some(ch) if ch == end => command.push(ch),
                    Some(ch) => {
                        command.push('\\');
                        command.push(ch);
                    }
                    None => break,
                },
                _ => command.push(ch),
            }
        }
    }
    let lower = script.to_lowercase();
    let apps = [
        "mail",
        "messages",
        "nachrichten",
        "whatsapp",
        "telegram",
        "signal",
        "slack",
        "discord",
        "microsoft outlook",
        "outlook",
        "teams",
        "mastodon",
        "threads",
    ];
    let tells_app = any_word(&lower, &["tell", "application("])
        || word_tails(&lower, "application").any(|tail| {
            tail.starts_with(char::is_whitespace)
                && tail
                    .trim_start()
                    .strip_prefix("id")
                    .is_some_and(|tail| !tail.starts_with(super::ascii_word))
        });
    let messaging = any_word(&lower, &apps) && tells_app;
    risks.extend(gui_script(script, &lower, messaging));
    // `tell application "Shortcuts Events" to run shortcut "Name"`
    if has_word(&lower, "run") {
        for tail in word_tails(script, "shortcut") {
            let line = tail.lines().next().unwrap_or_default();
            risks.push(classify_shortcut(
                line.split('"').nth(1).unwrap_or_default(),
            ));
        }
    }
    if messaging && any_word(&lower, &["send", "post", "reply", "forward"]) {
        risks.push(card(
            "mac_applescript",
            Message,
            "Sendet in deinem Namen",
            script,
        ));
    }
    if any_word(script, &["Calendar", "Kalender"])
        && any_word(&lower, &["attendee", "teilnehmer"])
        && any_word(&lower, &["make", "add", "create"])
    {
        risks.push(card(
            "mac_applescript",
            Message,
            "Lädt Teilnehmer ein",
            script,
        ));
    }
    // `delete` in whatever app, and a text set to nothing: the old one is gone. What Finder
    // deletes goes into the Trash.
    let code = without_texts(&lower);
    let finder_alone = lower.contains("\"finder\"") && code.matches("tell").count() == 1;
    let deletes = tells_app && !finder_alone && any_word(&code, &["delete", "remove"])
        || code.contains(".delete(");
    let empties = code.lines().any(|line| {
        has_word(line, "set")
            && any_word(line, &["body", "content", "plaintext", "text"])
            && (line.contains("to \"\"") || line.contains("to missing value"))
    }) || [".body", ".content", ".plaintext"].iter().any(|field| {
        word_tails(&code, field).any(|tail| {
            let tail = tail.trim_start();
            tail.strip_prefix('=').is_some_and(|value| {
                let value = value.trim_start();
                value.starts_with("\"\"") || value.starts_with("''")
            })
        })
    });
    if deletes || empties {
        risks.push(card(
            "mac_applescript",
            Delete,
            "Löscht endgültig (kein Papierkorb)",
            script,
        ));
    }
    merge(risks)
}

/// Keys and clicks through System Events are GUI actions like `botctl mac ui`: the same words
/// ask. Key names are spelled differently here, so sending with Return in a messaging app and
/// Finder's key chords for deleting are recognised by their key codes.
fn gui_script(script: &str, lower: &str, messaging: bool) -> Vec<Risk> {
    let keys = ["keystroke", "key code", "keycode"];
    if !lower.contains("system events")
        || !(any_word(lower, &keys) || any_word(lower, &["click", "axpress"]))
    {
        return vec![];
    }
    let mut risks = vec![super::classify_mac_ui(
        "applescript",
        &serde_json::json!(script),
        script,
    )];
    for tail in keys.iter().flat_map(|key| word_tails(lower, key)) {
        let line = tail.lines().next().unwrap_or_default();
        let held = |key: &str| line.contains(key);
        let code = |codes: &[&str]| any_word(line, codes);
        if held("command") && (held("option") || held("shift")) && code(&["51", "117"]) {
            risks.push(card("mac_ui", Delete, "Löscht endgültig", script));
        }
        let sends = code(&["return", "enter", "linefeed", "36", "76"])
            // ⇧⌘D sends in Mail.
            || held("command") && held("shift") && code(&["d", "2"]);
        if messaging && sends {
            risks.push(card("mac_ui", Message, "Sendet in deinem Namen", script));
        }
    }
    risks
}

pub(super) fn classify_shortcut(name: &str) -> Risk {
    let lower = name.to_lowercase();
    for (reason, words, text) in [
        (
            Money,
            &[
                "kauf",
                "bezahl",
                "bestell",
                "pay",
                "buy",
                "order",
                "überweis",
            ][..],
            "kann Geld ausgeben",
        ),
        (
            Publish,
            &[
                "post",
                "tweet",
                "veröffentlich",
                "publish",
                "teilen",
                "share",
            ],
            "veröffentlicht",
        ),
        (
            Message,
            &[
                "send",
                "nachricht",
                "message",
                "mail",
                "imessage",
                "sms",
                "antwort",
            ],
            "sendet in deinem Namen",
        ),
        (Delete, &["lösch", "delete", "leeren", "empty"], "löscht"),
    ] {
        if super::contains_any(&lower, words) {
            return ask(
                reason,
                format!("mac_shortcut:{}", reason.as_str()),
                format!("Kurzbefehl „{name}“ {text}"),
                None,
                // The shortcut's own name is what the user must have named.
                vec![ActionPart::new(reason, vec![vec![name.to_string()]])],
            );
        }
    }
    Risk::Free
}

/// Overwriting counts as deleting. `sure` is false when the text could not be read far enough
/// to know which path (a variable): then it asks whether anything is overwritten.
pub(super) fn ask_overwrite(what: &str, sure: bool) -> Risk {
    let text = if sure {
        format!("Überschreibt eine vorhandene Datei: {}", what.trim())
    } else {
        format!(
            "Überschreibt womöglich eine vorhandene Datei: {}",
            what.trim()
        )
    };
    ask(
        Delete,
        "mac_overwrite:loeschen",
        text,
        None,
        vec![ActionPart::new(Delete, vec![vec![what.trim().to_string()]])],
    )
}

pub(super) fn card(tool: &str, reason: RiskReason, text: &str, command: &str) -> Risk {
    // Nothing names a path here: the user's words must name the command (or, for the Trash,
    // the Trash). A keyword like "lösch" somewhere in their message is not enough.
    let targets = if text == "Leert den Papierkorb" {
        vec![vec!["papierkorb".to_string(), "trash".to_string()]]
    } else if matches!(reason, Delete | Publish | Message) {
        vec![vec![command.trim().to_string()]]
    } else {
        vec![]
    };
    card_with_targets(tool, reason, text, command, targets)
}

/// A card whose action names what it hits (`targets`, one list of spellings each): the user's
/// words waive it only when they name every one.
pub(super) fn card_with_targets(
    tool: &str,
    reason: RiskReason,
    text: &str,
    command: &str,
    targets: Vec<Vec<String>>,
) -> Risk {
    ask(
        reason,
        format!("{tool}:{}", reason.as_str()),
        format!("{text}: {}", command.trim()),
        None,
        vec![ActionPart::new(reason, targets)],
    )
}

/// A GUI action keeps its `mac_ui:` kind, so it always asks (ADR 16); a private publication keeps
/// its mark.
pub(super) fn with_kind(mut risk: Risk, tool: &str) -> Risk {
    if let Risk::Ask { reason, kind, .. } = &mut risk
        && !kind.starts_with("mac_ui:")
    {
        // A command that could not be read keeps its own kind: nothing ever covers it.
        if kind.ends_with(":unklar") {
            *kind = format!("{tool}:unklar");
            return risk;
        }
        let private = if kind.ends_with(PRIVATE_MARK) {
            PRIVATE_MARK
        } else {
            ""
        };
        *kind = format!("{tool}:{}{private}", reason.as_str());
    }
    risk
}
