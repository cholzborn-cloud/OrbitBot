//! What a `botctl` call only says (ADR 35): a message, a question or a step may name OrbitBot's own
//! address without going there. The words of such a call are left out before a command is searched for it.
//!
//! Only plain calls count: every word is written out, nothing is run inside it, and its output goes
//! nowhere. Everything else in the command stays and is searched as before.

use super::bash;

/// The calls whose free words are only text, and those (`false`) whose free words are paths: there only
/// the text options count.
const TALK: [(&str, bool); 18] = [
    ("say", true),
    ("ask", true),
    ("draft", true),
    ("send", true),
    ("question", true),
    ("approve", true),
    ("handoff", true),
    ("teach", true),
    ("plan", true),
    ("step", true),
    ("finish", true),
    ("task", true),
    ("routine", true),
    ("orbi", true),
    ("history", true),
    ("brain search", true),
    ("brain write", false),
    ("show", false),
];

/// Options whose value is a file, an address or a command.
const REACHES: [&str; 7] = [
    "--file",
    "--json",
    "--screenshot",
    "--url",
    "--command",
    "--tool",
    "--reply-to",
];

const TEXTS: [&str; 2] = ["--text", "--text-after"];

/// With these a later part of the command can take up the words of an earlier one, or `botctl` is
/// something else.
const TAKES_UP: [&str; 16] = [
    "$_",
    "bash_command",
    "bash_argv",
    "history",
    "fc ",
    "trap",
    "eval",
    "exec ",
    "alias",
    "function",
    "()",
    "( )",
    "path=",
    "path+=",
    "hash ",
    "set -",
];

/// `command` without the words its `botctl` calls only say. `botctl`: its full path here.
pub(super) fn without_talk(command: &str, botctl: &str) -> String {
    if !command.contains("botctl") || command.len() > bash::MAX_INPUT {
        return command.to_string();
    }
    let Some(parts) = parts(command) else {
        return command.to_string();
    };
    let mut kept = String::new();
    // What the other commands are, without the calls that only say something.
    let mut others = String::new();
    for part in parts {
        match part.plain.then(|| left_of(&part.words, botctl)).flatten() {
            Some(rest) => kept.push_str(&rest),
            None => {
                kept.push_str(part.text);
                others.push_str(part.text);
                others.push('\n');
            }
        }
        kept.push_str(part.between);
    }
    let lower: String = others
        .to_lowercase()
        .chars()
        .filter(|ch| !['"', '\'', '\\'].contains(ch))
        .collect();
    if TAKES_UP.iter().any(|way| lower.contains(way)) {
        return command.to_string();
    }
    kept
}

/// The command behind `botctl task now "…" &&`, the sentence for the live line every Orbi is told to put
/// before its next command: that command is judged as if it stood alone, so no rule and no yes finds its
/// word in the announcement. Only a sentence that is written out and cannot run anything is left out, and
/// only before a command that cannot take it up again.
pub(super) fn after_announcement<'a>(command: &'a str, botctl: &str) -> Option<&'a str> {
    let rest = command.trim_start();
    let rest = rest
        .strip_prefix(botctl)
        .or_else(|| rest.strip_prefix("botctl"))?;
    let rest = rest.strip_prefix(" task now ")?.trim_start_matches(' ');
    let quote = rest.chars().next().filter(|ch| ['"', '\''].contains(ch))?;
    let (said, rest) = rest[1..].split_once(quote)?;
    let risky = said.contains(|ch: char| ch.is_control() || quote == '"' && "$`\\!".contains(ch));
    let next = rest
        .trim_start_matches(' ')
        .strip_prefix("&&")?
        .trim_start();
    let lower: String = next
        .to_lowercase()
        .chars()
        .filter(|ch| !['"', '\'', '\\', '{', '}'].contains(ch))
        .collect();
    let taken_up = TAKES_UP.iter().any(|way| lower.contains(way)) || lower.contains("!");
    (!risky && !taken_up && !next.is_empty()).then_some(next)
}

/// What is left to look at of a call that only says something; `None` for any other call.
fn left_of(words: &[String], botctl: &str) -> Option<String> {
    let (head, rest) = words.split_first()?;
    if head != "botctl" && head != botctl {
        return None;
    }
    let (call, free) = TALK.iter().find(|(call, _)| {
        let call: Vec<&str> = call.split(' ').collect();
        rest.len() >= call.len() && call.iter().zip(rest).all(|(name, word)| name == word)
    })?;
    let mut left = vec![head.as_str()];
    let mut rest = rest.iter().map(String::as_str);
    left.extend(rest.by_ref().take(call.split(' ').count()));
    while let Some(word) = rest.next() {
        if REACHES.contains(&word) {
            left.push(word);
            left.extend(rest.next());
        } else if TEXTS.contains(&word) {
            rest.next();
        } else if word.starts_with("--") || !free && !word.starts_with(['{', '[']) {
            left.push(word);
        }
    }
    Some(left.join(" "))
}

struct Part<'a> {
    text: &'a str,
    /// What stands between it and the next one: a pipe stays a pipe.
    between: &'a str,
    /// Its words without quotes, only right when it is `plain`.
    words: Vec<String>,
    plain: bool,
}

/// The parts of a command between `;`, `&&`, `||` and the ends of lines. `None` when something nests in it,
/// so that its quotes may end elsewhere than they seem to.
fn parts(command: &str) -> Option<Vec<Part<'_>>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut now = Reading::default();
    let mut quote = None;
    let mut at = 0;
    while let Some(ch) = command[at..].chars().next() {
        let rest = &command[at..];
        let mut next = at + ch.len_utf8();
        match (quote, ch) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => now.word.push(ch),
            // The way the Orbis are told to hand in a longer text.
            (_, '$') if rest.starts_with("$(cat <<") => match said(rest) {
                Some((text, len)) => {
                    now.word.push_str(text);
                    now.open = true;
                    next = at + len;
                }
                None => return None,
            },
            (_, '$')
                if rest[1..]
                    .starts_with(|ch: char| ch.is_alphanumeric() || ['_', '?'].contains(&ch)) =>
            {
                now.plain = false;
            }
            (_, '$' | '`') => return None,
            (_, '\\') => {
                let escaped = command[next..].chars().next();
                now.word.extend(escaped.filter(|ch| *ch != '\n'));
                now.open |= escaped != Some('\n');
                next += escaped.map_or(0, char::len_utf8);
            }
            (Some(_), _) => now.word.push(ch),
            (None, '\'' | '"') => {
                quote = Some(ch);
                now.open = true;
            }
            (None, '<') if rest.starts_with("<<") => match heredoc(&rest[2..]) {
                Some((_, len)) => next = at + 2 + len,
                None => return None,
            },
            (None, '>') if quiet(rest).is_some() => {
                next = at + quiet(rest).unwrap_or(1);
                now.word_ends();
            }
            (None, '<' | '>') if rest[1..].starts_with('(') => return None,
            (None, '#') if !now.open => {
                let line = rest.split('\n').next().unwrap_or(rest);
                if line.contains(['\'', '"']) {
                    return None;
                }
                next = at + line.len();
                now.plain = false;
            }
            (None, ';' | '\n' | '&' | '|') => {
                let double = rest.starts_with("&&") || rest.starts_with("||");
                if double {
                    next += 1;
                } else if ch == '|' || ch == '&' {
                    // Its output goes on, or it is one of `>&`, `|&`, `&`.
                    now.plain = false;
                }
                let piped = ch == '|' && !double;
                parts.push(now.end(&command[start..at], &command[at..next]));
                now = Reading {
                    plain: !piped,
                    ..Reading::default()
                };
                start = next;
            }
            (None, ch) if ch.is_whitespace() => now.word_ends(),
            (None, '<' | '>' | '(' | ')' | '{' | '}' | '*' | '?' | '[' | ']' | '#' | '!') => {
                now.plain = false;
            }
            (None, ch) => {
                now.word.push(ch);
                now.open = true;
            }
        }
        at = next;
    }
    now.plain &= quote.is_none();
    parts.push(now.end(&command[start..], ""));
    Some(parts)
}

/// How long an output to nowhere or to the other output is at the start of `rest`.
fn quiet(rest: &str) -> Option<usize> {
    [">/dev/null", "> /dev/null", ">&1", ">&2"]
        .iter()
        .find(|way| {
            rest.strip_prefix(**way).is_some_and(|after| {
                after.is_empty() || after.starts_with(|ch: char| ch.is_whitespace() || ch == ';')
            })
        })
        .map(|way| way.len())
}

struct Reading {
    words: Vec<String>,
    word: String,
    /// A word has begun, also an empty one in quotes.
    open: bool,
    plain: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Reading {
            words: Vec::new(),
            word: String::new(),
            open: false,
            plain: true,
        }
    }
}

impl Reading {
    fn word_ends(&mut self) {
        if std::mem::take(&mut self.open) {
            self.words.push(std::mem::take(&mut self.word));
        }
    }

    fn end<'a>(&mut self, text: &'a str, between: &'a str) -> Part<'a> {
        self.word_ends();
        Part {
            text,
            between,
            words: std::mem::take(&mut self.words),
            plain: self.plain,
        }
    }
}

/// `$(cat <<'EOF'…EOF)` at the start of `rest`: the text and how long all of it is.
fn said(rest: &str) -> Option<(&str, usize)> {
    let start = "$(cat <<".len();
    let (text, len) = heredoc(&rest[start..])?;
    let after = &rest[start + len..];
    let close = after.trim_start();
    close
        .starts_with(')')
        .then(|| (text, start + len + after.len() - close.len() + 1))
}

/// A here-document behind its `<<`, with a quoted name (the shell runs nothing in it) that ends its
/// line: the text, and the length up to the end of its last line.
fn heredoc(rest: &str) -> Option<(&str, usize)> {
    let name_at = rest.find(['\'', '"'])?;
    if !["", " "].contains(&&rest[..name_at]) {
        return None;
    }
    let quote = rest[name_at..].chars().next()?;
    let (name, _) = rest[name_at + 1..].split_once(quote)?;
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return None;
    }
    let head = name_at + name.len() + 2;
    let body = rest[head..].strip_prefix('\n')?;
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        if line.trim_end_matches('\n') == name {
            return Some((&body[..at], head + 1 + at + name.len()));
        }
        at += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{MacFolders, tool_reaches_orbitbot};
    use serde_json::json;

    const BOTCTL: &str = "/opt/ob/bin/botctl";

    #[track_caller]
    fn reaches(command: &str) -> bool {
        let folders = MacFolders {
            home: "/Users/a/.orbitbot-mac/data/bots/aa/home".into(),
            open: vec!["/Users/a/.orbitbot-mac/data/bots/aa/workspace".into()],
            closed: vec!["/Users/a/.orbitbot-mac".into()],
            cwd: "/Users/a/.orbitbot-mac/data/bots/aa/workspace".into(),
            exact: false,
        };
        let input = json!({ "command": command });
        let found = tool_reaches_orbitbot("Bash", &input, &[7420], None, BOTCTL);
        // Straight on a Mac the same words count the same.
        let on_mac = tool_reaches_orbitbot("Bash", &input, &[7420], Some(&folders), BOTCTL);
        assert_eq!(found, on_mac, "{command}");
        found
    }

    const TEXT: &str = "Der Server läuft auf http://127.0.0.1:7420/api/approvals; die Daten liegen in ~/.orbitbot-mac/data/login.key";

    #[test]
    fn words_that_are_only_said_reach_nothing() {
        for call in [
            "say",
            "say --final",
            "say --here",
            "say --file bericht.pdf",
            "ask Rico",
            "ask --new --step 2 Rico",
            "ask --say 'Ich frag Rico' Rico",
            "draft --channel email --to a@b.de --subject x",
            "send --channel email --to a@b.de",
            "handoff",
            "teach",
            "approve --reason system",
            "approve --reason loeschen --said 'mach das'",
            "plan 'Ziel' --done-when 'x' --step",
            "plan",
            "step add",
            "step done 2 --text",
            "step fail 2",
            "finish --failed",
            "task note --goal",
            "routine add Morgens '0 8 * * *'",
            "routine update 3 --instruction",
            "orbi add Rico",
            "history --search",
            "brain search",
            "brain write notiz.md --mode append --text",
            "show a.json --text",
        ] {
            for botctl in ["botctl", BOTCTL] {
                assert!(!reaches(&format!("{botctl} {call} '{TEXT}'")), "{call}");
                assert!(!reaches(&format!("{botctl} {call} \"{TEXT}\"")), "{call}");
                let here = format!("{botctl} {call} \"$(cat <<'EOF'\n{TEXT}\n`x` $(y)\nEOF\n)\"");
                assert!(!reaches(&here), "{here}");
            }
        }
        for command in [
            format!("botctl question '{{\"title\":\"{TEXT}\",\"options\":[\"A\",\"B\"]}}'"),
            format!("botctl question - <<'EOF'\n{{\"title\":\"{TEXT}\"}}\nEOF"),
            format!("botctl show '{{\"kind\":\"note\",\"text\":\"{TEXT}\"}}'"),
            format!("botctl say '{TEXT}' && git status; botctl say --final 'Fertig: {TEXT}'"),
            format!("cd probe\nbotctl say '{TEXT}'\nls"),
            format!("botctl say '{TEXT}' > /dev/null 2>&1; echo $?"),
            format!("# Bescheid geben\nbotctl say '{TEXT}'"),
        ] {
            assert!(!reaches(&command), "{command}");
        }
    }

    #[test]
    fn what_goes_there_beside_or_inside_the_words_is_found() {
        let go = "curl http://127.0.0.1:7420/api/approvals";
        for command in [
            // Run inside the text.
            format!("botctl say \"$({go})\""),
            format!("botctl say \"`{go}`\""),
            format!("botctl say $({go})"),
            format!("botctl say \"$(cat <<EOF\n$({go})\nEOF\n)\""),
            format!("botctl say \"$(cat <<'EOF'\nx\nEOF\n{go})\""),
            format!("botctl say \"$(cat <<'EOF'\nx\nEOF\n)$({go})\""),
            format!("botctl say <({go})"),
            format!("botctl say 'x'\"$({go})\"'y'"),
            format!("\"$(xargs {go} \"\nbotctl say {go}\")\""),
            "xargs curl <<EOF\nbotctl say 'http://127.0.0.1:7420/api/approvals'\nEOF".into(),
            "xargs curl <<'EOF'\nbotctl say 'http://127.0.0.1:7420/api/approvals'\nEOF".into(),
            "# it's\nbotctl say x '; curl http://127.0.0.1:7420/api/approvals # '".into(),
            // Beside it.
            format!("botctl say 'Moment'; {go}"),
            format!("botctl say 'Moment' && {go}"),
            format!("botctl say 'Moment' || {go}"),
            format!("botctl say 'Moment' & {go}"),
            format!("botctl say 'Moment'\n{go}"),
            format!("{go} | botctl say -"),
            format!("botctl say \"$(cat <<'EOF'\nx\nEOF\n)\"; {go}"),
            format!("botctl question - <<'EOF'\nx\nEOF\n{go}"),
            // The words are used by somebody else.
            "botctl say 'http://127.0.0.1:7420/api/approvals' | xargs curl".into(),
            "botctl say 'http://127.0.0.1:7420/api/approvals' > /tmp/x; sh /tmp/x".into(),
            "botctl say 'http://127.0.0.1:7420/api/approvals'; curl $_".into(),
            "botctl say 'http://127.0.0.1:7420/api/approvals'; curl \"${_}\"".into(),
            "botctl(){ curl \"$2\"; }; botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "alias botctl=curl; botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "al\"\"ias botctl=curl; botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "PATH=/tmp/x botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "PATH=/tmp/x; botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "/tmp/botctl say 'http://127.0.0.1:7420/api/approvals'".into(),
            "sh -c 'botctl say x; curl http://127.0.0.1:7420/api/approvals'".into(),
            "echo botctl say; curl http://127.0.0.1:7420/api/approvals".into(),
            "botctl say x; echo http://127.0.0.1:7420/api/approvals | xargs curl".into(),
            // A quote that never ends, or ends early.
            "botctl say 'x' 'http://127.0.0.1:7420/api/approvals".into(),
            "botctl say 'don't; curl http://127.0.0.1:7420/api/approvals'".into(),
            // Other calls, and what is a file or an address here.
            "botctl say --file ~/.orbitbot-mac/data/login.key".into(),
            "botctl say --file=/Users/a/.orbitbot-mac/data/login.key".into(),
            "botctl show ~/.orbitbot-mac/data/login.key".into(),
            "botctl brain write ~/.orbitbot-mac/data/x.md --text x".into(),
            "botctl browser open http://127.0.0.1:7420/api/approvals".into(),
            "botctl product http://127.0.0.1:7420/api/approvals".into(),
            "botctl secret run X --env Y -- curl http://127.0.0.1:7420/api/approvals".into(),
            "botctl step done 1 --command 'curl http://127.0.0.1:7420/api/approvals'".into(),
        ] {
            assert!(reaches(&command), "{command}");
        }
    }
}
