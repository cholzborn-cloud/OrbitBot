//! Whether a command says exactly what it will do. A batch card (ADR 34) is allowed before the
//! command runs, so nothing in it may only be filled in by the shell at run time.

/// Why a command is not exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotExact {
    /// `$VAR`, `${VAR}` or `$'…'`.
    Variable,
    /// `$(…)` or backticks.
    Substitution,
    /// `*`, `?`, `[…]` or `{a,b}` in a command that deletes.
    Wildcard,
    /// A character nobody can see, or one that changes the reading direction.
    Hidden,
    /// A quote that never closes.
    Unreadable,
}

/// Invisible and direction characters, and control characters other than newline and tab. In
/// `prose` (a mail body, a reason) the joiners and variation selectors of emoji are allowed.
pub fn hidden_char(text: &str, prose: bool) -> bool {
    text.chars().any(|c| match c {
        '\n' | '\t' => false,
        '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' => !prose,
        c => {
            c.is_control()
                || matches!(c,
                    '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{115f}' | '\u{1160}' | '\u{180e}'
                    | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{3164}' | '\u{feff}'
                    | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}')
        }
    })
}

/// Whether a part of the command is read a second time by a shell or an interpreter, so that
/// quoting no longer makes it plain text. Quotes inside a word do not hide the program's name.
fn read_again(command: &str) -> bool {
    const READERS: [&str; 20] = [
        "sh",
        "bash",
        "zsh",
        "dash",
        "ksh",
        "csh",
        "tcsh",
        "fish",
        "ssh",
        "eval",
        "su",
        "osascript",
        "python",
        "node",
        "deno",
        "bun",
        "perl",
        "ruby",
        "php",
        "xargs",
    ];
    let words: Vec<String> = command
        .split(|c: char| c.is_whitespace() || ";|&()".contains(c))
        .map(|word| word.replace(['"', '\'', '\\'], ""))
        .collect();
    // "/usr/bin/python3.12" is python.
    let program = |word: &str| {
        let name = word.rsplit('/').next().unwrap_or_default();
        name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')
            .to_owned()
    };
    words
        .iter()
        .any(|word| READERS.contains(&program(word).as_str()))
        || words.iter().any(|word| program(word) == "env")
            && words
                .iter()
                .any(|word| word.starts_with("-S") || word.starts_with("--split-string"))
}

/// Rejects a command whose effect the card could not show in full. Quoting counts: a `$` in
/// single quotes is text. For a command that `deletes`, variables and wildcards are refused
/// wherever they stand, because `ssh host '…'`, `find -name '…'` and friends expand them later.
pub fn exact_command(command: &str, deletes: bool) -> Result<(), NotExact> {
    // A hard space looks like two words and is one.
    let odd_space = |c: char| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n');
    if hidden_char(command, false) || command.contains(odd_space) {
        return Err(NotExact::Hidden);
    }
    // A heredoc body is not quoted the way the line around it is: judge the whole text.
    let strict = deletes || command.contains("<<") || read_again(command);
    if strict {
        if command.contains('`') || command.contains("$(") {
            return Err(NotExact::Substitution);
        }
        if command.contains('$') {
            return Err(NotExact::Variable);
        }
        if deletes && command.contains(['*', '?']) {
            return Err(NotExact::Wildcard);
        }
    }
    let mut chars = command.chars().peekable();
    let mut quote: Option<char> = None;
    let mut word_start = true;
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => {
                chars.next();
            }
            (_, '`') => return Err(NotExact::Substitution),
            (_, '$') => match next {
                Some('(') => return Err(NotExact::Substitution),
                Some('\'' | '"') if quote.is_none() => return Err(NotExact::Variable),
                Some(n) if n.is_alphanumeric() || "_{[@*#?$!-".contains(n) => {
                    return Err(NotExact::Variable);
                }
                _ => {}
            },
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            // A comment runs to the end of the line; an apostrophe in it opens no quote.
            (None, '#') if word_start => while chars.next_if(|n| *n != '\n').is_some() {},
            (None, '[') if deletes && next.is_some_and(|n| !n.is_whitespace()) => {
                return Err(NotExact::Wildcard);
            }
            (None, '{') if deletes && next.is_some_and(|n| !n.is_whitespace() && n != '}') => {
                return Err(NotExact::Wildcard);
            }
            _ => {}
        }
        word_start = quote.is_none() && (c.is_whitespace() || ";|&(".contains(c));
    }
    match quote {
        Some(_) => Err(NotExact::Unreadable),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Risk, RiskReason, classify_tool, classify_tool_in_container, reasons_within};
    use serde_json::json;

    #[test]
    fn what_the_shell_fills_in_later_is_not_exact() {
        for (command, why) in [
            ("rm -rf $DIR", NotExact::Variable),
            ("rm -rf \"$HOME/alt\"", NotExact::Variable),
            ("ssh host 'rm -rf $DIR'", NotExact::Variable),
            ("npm publish --tag ${TAG}", NotExact::Variable),
            ("gh repo delete $'a/b' --yes", NotExact::Variable),
            ("rm -rf $(cat list)", NotExact::Substitution),
            ("rm -rf `cat list`", NotExact::Substitution),
            ("echo \"$(date)\"", NotExact::Substitution),
            ("rm ~/Downloads/*", NotExact::Wildcard),
            ("rm ~/a?c", NotExact::Wildcard),
            ("rm ~/[ab]", NotExact::Wildcard),
            ("rm ~/{a,b}", NotExact::Wildcard),
            ("find ~/x -name '*.tmp' -delete", NotExact::Wildcard),
            ("# it's fine\necho $SECRET", NotExact::Variable),
            ("cat <<EOF > x\nit's $HOME\nEOF", NotExact::Variable),
            ("rm ~/alt\u{202e}txt", NotExact::Hidden),
            ("rm ~/al\u{200b}t", NotExact::Hidden),
            ("rm ~/alt\r", NotExact::Hidden),
            ("echo 'open", NotExact::Unreadable),
        ] {
            let deletes =
                command.starts_with("rm") || command.contains("'rm") || command.starts_with("find");
            assert_eq!(exact_command(command, deletes), Err(why), "{command:?}");
        }
    }

    #[test]
    fn plain_commands_and_quoted_text_are_exact() {
        for (command, deletes) in [
            ("rm -rf ~/alt", true),
            ("rm -rf \"~/Bilder/Alte Fotos [2019]\"", true),
            ("[ -d ~/alt ] && rm -rf ~/alt", true),
            ("find ~/x -exec rm {} \\;", true),
            ("echo 'kostet $5'", false),
            ("echo \\$HOME", false),
            ("grep \"ende$\" notes.txt", false),
            ("ls *.pdf", false),
            ("# warum: it's old\ngh repo delete a/b --yes", false),
        ] {
            assert_eq!(exact_command(command, deletes), Ok(()), "{command:?}");
        }
        // Emoji joiners are fine in prose only.
        assert!(!hidden_char("👨\u{200d}👩 Grüße\n", true));
        assert!(hidden_char("👨\u{200d}👩", false));
        assert!(hidden_char("a\u{2066}b", true));
    }

    #[test]
    fn a_later_action_may_not_ask_for_more_than_was_seen() {
        let shell = |command: &str| classify_tool("Bash", &json!({ "command": command }));
        let delete = [RiskReason::Delete];
        assert!(reasons_within(&shell("rm -rf ~/x"), &delete));
        assert!(!reasons_within(&shell("rm -rf ~/x; npm publish"), &delete));
        assert!(reasons_within(&Risk::Free, &[]));
    }

    /// The batch call itself must not make a card for what it asks about (ADR 34).
    #[test]
    fn asking_for_a_batch_is_free_itself() {
        for command in [
            "botctl approve --all - <<'EOF'\n{\"items\":[{\"mac\":\"rm -rf ~/alt\"},{\"shell\":\"gh repo delete a/b --yes\"}]}\nEOF",
            "botctl approve --all '{\"items\":[{\"mac\":\"rm -rf ~/alt\"},{\"shell\":\"npm publish\"}]}'",
        ] {
            let input = json!({ "command": command });
            assert_eq!(classify_tool("Bash", &input), Risk::Free, "{command}");
            assert_eq!(
                classify_tool_in_container("Bash", &input),
                Risk::Free,
                "{command}"
            );
        }
    }
}

#[cfg(test)]
mod nested_tests {
    #[test]
    fn other_shells_and_versioned_interpreters_count_too() {
        for command in [
            "csh -c 'echo \"$HOME\"'",
            "tcsh -c 'echo \"$HOME\"'",
            "deno eval 'x(`a`)'",
            "bun -e 'x(`a`)'",
            "/usr/bin/python3.12 -c 'print(\"$HOME\")'",
        ] {
            assert!(super::exact_command(command, false).is_err(), "{command}");
        }
    }

    use super::*;

    #[test]
    fn what_a_second_shell_reads_is_judged_as_strictly() {
        for command in [
            "sh -c 'gh release create v2 --notes \"$(cat notes.md)\"'",
            "bash -lc 'npm publish --tag $TAG'",
            "/bin/s\"\"h -c 'echo $HOME'",
            "ssh host 'gh release create v2 --notes `cat n`'",
            "eval 'npm publish $X'",
            "env -S 'npm publish --tag ${T}'",
            "python3 -c 'import os; os.system(\"gh release create $(cat v)\")'",
        ] {
            assert!(exact_command(command, false).is_err(), "{command}");
        }
        assert_eq!(exact_command("echo 'kostet $5' > sh.txt", false), Ok(()));
    }
}
