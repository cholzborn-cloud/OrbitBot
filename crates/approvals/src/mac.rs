use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ask, has_word, merge, word_tails,
};

const BACKTICK: char = '\u{60}';

pub(super) fn classify_shell(command: &str) -> Risk {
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

    let mut risk = with_kind(
        super::bash::classify_bash_in(&rewritten, super::bash::Place::Away),
        "mac_shell",
    );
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
            .starts_with(['\'', '"', '$'])
    }) {
        return Some("Skript löscht endgültig");
    }
    None
}

fn call(command: &str, name: &str) -> bool {
    word_tails(command, name).any(|tail| tail.trim_start().starts_with('('))
}

fn any_word(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| has_word(text, word))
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
        tail.starts_with(char::is_whitespace)
            && ["erase", "zerodisk", "secureerase"]
                .iter()
                .any(|op| tail.trim_start().starts_with(op))
    }) {
        return Some("Löscht ein Laufwerk");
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
    for tail in word_tails(script, "do shell script") {
        let Some(tail) = tail.strip_prefix(char::is_whitespace).map(str::trim_start) else {
            continue;
        };
        let Some(tail) = tail.strip_prefix('"') else {
            continue;
        };
        let mut chars = tail.chars();
        let mut command = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => {
                    risks.push(with_kind(
                        super::classify_mac_run(&command),
                        "mac_applescript",
                    ));
                    break;
                }
                '\\' => match chars.next() {
                    Some('"') => command.push('"'),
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
    let apps = &[
        "Calendar",
        "Kalender",
        "Reminders",
        "Erinnerungen",
        "Contacts",
        "Kontakte",
        "Notes",
        "Notizen",
    ];
    if any_word(&lower, &["delete", "remove"]) && any_word(script, apps) {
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
