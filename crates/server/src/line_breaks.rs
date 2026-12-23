//! A `\n` a model wrote inside plain shell quotes (`botctl say "Fertig.\nMehr"`) stays a backslash and
//! an "n": the shell leaves it alone in '…' and "…", and the user reads it in the chat. This is the one
//! rule that turns it into a line break, for the server and for `botctl` (which includes this file by path).
//!
//! Careful on purpose: only a break in plain text counts, one behind the end of a sentence, before a
//! list, a new paragraph (`\n\n`) or a word with a capital letter. All else stays, like code in backticks or
//! quotes, JSON, commands, paths (`C:\neu`, `src\neu`), patterns, LaTeX, a `\n` that is itself the subject
//! ("getrennt mit \n") and any text that already has a real line break.

/// `text` with its literal `\n` as line breaks, where they can only be meant as such.
pub fn real_breaks(text: &str) -> String {
    if !text.contains("\\n") || text.contains('\n') {
        return text.into();
    }
    if is_json(text) || is_command(text) {
        return text.into();
    }
    let chars: Vec<char> = text.chars().collect();
    let quoted = quoted(&chars);
    let other_backslash = has_other_backslash(&chars);
    let table = text.contains("|-") || text.contains("| -") || text.contains("|:-");
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == '`' {
            let end = code_end(&chars, at);
            code(&chars[at..end], &mut out);
            at = end;
        } else if let Some((len, breaks)) = run(&chars, at) {
            let place = Place {
                chars: &chars,
                start: at,
                end: at + len,
                breaks: breaks.matches('\n').count(),
                other_backslash,
                table,
            };
            if !quoted.iter().any(|q| q.contains(&at)) && place.is_break() {
                out.push_str(&breaks);
            } else {
                out.extend(&chars[at..at + len]);
            }
            at += len;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

fn is_json(text: &str) -> bool {
    text.trim_start().starts_with(['{', '[', '"'])
        && serde_json::from_str::<serde_json::Value>(text).is_ok()
}

/// A shell command as the whole text.
fn is_command(text: &str) -> bool {
    const NAMES: [&str; 14] = [
        "awk", "bash", "cat", "echo", "find", "grep", "node", "perl", "printf", "python",
        "python3", "rg", "sed", "tr",
    ];
    let mut words = text.trim_start_matches(['$', ' ']).split_whitespace();
    words.next().is_some_and(|word| NAMES.contains(&word))
}

/// What stands between plain quotes ("…" or '…'): a piece of code or somebody's exact words.
fn quoted(chars: &[char]) -> Vec<std::ops::Range<usize>> {
    let (mut found, mut at) = (Vec::new(), 0);
    while at < chars.len() {
        if chars[at] == '`' {
            at = code_end(chars, at);
            continue;
        }
        let quote = chars[at];
        // The one in "Anna's" or 5" is none. Right behind a line break ("\n") the quote begins.
        let begins = matches!(quote, '"' | '\'')
            && (at == 0 || !chars[at - 1].is_alphanumeric() || chars[..at].ends_with(&['\\', 'n']));
        let end = begins
            .then(|| {
                (at + 1..chars.len()).find(|&i| {
                    chars[i] == quote
                        && chars[i - 1] != '\\'
                        && !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric())
                })
            })
            .flatten();
        match end {
            Some(end) => {
                found.push(at..end);
                at = end + 1;
            }
            None => at += 1,
        }
    }
    found
}

/// One or more `\n` (also `\r\n`, and `\t` right behind them) at `at`: their length and the real characters.
fn run(chars: &[char], at: usize) -> Option<(usize, String)> {
    let is =
        |i: usize, letter: char| chars.get(i) == Some(&'\\') && chars.get(i + 1) == Some(&letter);
    let (mut i, mut breaks) = (at, String::new());
    loop {
        if is(i, 'n') {
            i += 2;
        } else if is(i, 'r') && is(i + 2, 'n') {
            i += 4;
        } else {
            break;
        }
        breaks.push('\n');
    }
    if breaks.is_empty() {
        return None;
    }
    while is(i, 't') {
        breaks.push('\t');
        i += 2;
    }
    Some((i - at, breaks))
}

/// The end of the code span or block that starts with the backticks at `at`. Without an end the
/// rest is code.
fn code_end(chars: &[char], at: usize) -> usize {
    let ticks = |from: usize| chars[from..].iter().take_while(|c| **c == '`').count();
    let open = ticks(at);
    let mut i = at + open;
    while i < chars.len() {
        match ticks(i) {
            0 => i += 1,
            n if n == open => return i + n,
            n => i += n,
        }
    }
    chars.len()
}

/// Copies code as it is. Only a block (```` ```sh\nls\n``` ````) gets its lines: without them it is
/// no block. A `\n` in quotes inside it belongs to the code.
fn code(chars: &[char], out: &mut String) {
    let block = chars.starts_with(&['`'; 3]) && {
        let word = chars[3..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || "+-_#`".contains(**c))
            .count();
        run(chars, 3 + word).is_some()
    };
    let (mut i, mut quote) = (0, None);
    while i < chars.len() {
        if block
            && quote.is_none()
            && (i == 0 || chars[i - 1] != '\\')
            && let Some((len, breaks)) = run(chars, i)
        {
            out.push_str(&breaks);
            i += len;
            continue;
        }
        match (quote, chars[i]) {
            (None, open @ ('"' | '\'')) => quote = Some(open),
            (Some(open), c) if open == c => quote = None,
            _ => {}
        }
        out.push(chars[i]);
        i += 1;
    }
}

/// A backslash outside of code that is no line break: the text is about paths, patterns or LaTeX.
fn has_other_backslash(chars: &[char]) -> bool {
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '`' {
            i = code_end(chars, i);
        } else if let Some((len, _)) = run(chars, i) {
            i += len;
        } else if chars[i] == '\\'
            && !matches!(chars.get(i + 1), Some('"' | '\'' | '!' | '$' | '`'))
        {
            return true;
        } else {
            i += 1;
        }
    }
    false
}

/// One run of literal line breaks in its text.
struct Place<'a> {
    chars: &'a [char],
    start: usize,
    end: usize,
    breaks: usize,
    other_backslash: bool,
    table: bool,
}

impl Place<'_> {
    fn is_break(&self) -> bool {
        let before = self.start.checked_sub(1).map(|i| self.chars[i]);
        let after = self.chars.get(self.end).copied();
        let second = self.chars.get(self.end + 1).copied();
        // The word around it, with its own backslashes.
        let from = self.chars[..self.start]
            .iter()
            .rposition(|c| c.is_whitespace())
            .map_or(0, |i| i + 1);
        let word = &self.chars[from..self.start];
        let rest: Vec<char> = self.chars[self.end..]
            .iter()
            .take_while(|c| !c.is_whitespace())
            .copied()
            .collect();
        if word.contains(&'\\') && has_other_backslash(word)
            || starts_as_path(&self.chars[from..])
            || is_regex(word)
            || is_regex(&rest)
            || before == Some('\\')
            || self.is_pattern(before, after, second)
        {
            return false;
        }
        let name: String = rest
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if self.breaks == 1 && is_latex(&name) {
            return false;
        }
        let sentence_ends = |c: char| {
            matches!(c, '.' | '!' | '?' | ':' | '…' | '“' | '”' | '«' | '»')
                || !c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace() && !"€£„".contains(c)
        };
        // On its own between blanks it is a break only behind a finished sentence.
        if before.is_none_or(char::is_whitespace)
            && after.is_none_or(|c| c.is_whitespace() || ".,;:!?)".contains(c))
        {
            let said = self.chars[..self.start]
                .iter()
                .rfind(|c| !c.is_whitespace());
            return said.is_some_and(|c| sentence_ends(*c)) && after != Some('.');
        }
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        // `def f():\n  return` is code.
        if before.is_some_and(sentence_ends) && !word.ends_with(&[')', ':']) {
            return true;
        }
        let list = match after {
            Some('-' | '#' | '>' | '+') => blank(second) || second == Some('#'),
            Some('*') => blank(second) || second == Some('*'),
            Some('•' | '–' | '`' | '„') => true,
            Some('|') => self.table,
            Some(c) if c.is_ascii_digit() => {
                let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
                matches!(rest.get(digits), Some('.' | ')')) && rest.len() == digits + 1
            }
            Some(c) => !c.is_ascii() && !c.is_alphanumeric(),
            None => false,
        };
        if list || self.breaks > 1 {
            return true;
        }
        // "Einkauf\nMilch": words on both sides, not `a\nB`.
        let words = match before {
            Some(c) if c.is_alphabetic() => {
                !self.other_backslash && word.iter().filter(|c| c.is_alphabetic()).count() > 1
            }
            Some(c) => !"{([<=&;".contains(c),
            None => true,
        };
        after.is_some_and(char::is_uppercase) && words
    }

    /// Signs of a pattern around it: `[^\n]`, `(\n|x)`, `\n+`, `\n{2}`, `s/\n/ /`.
    fn is_pattern(&self, before: Option<char>, after: Option<char>, second: Option<char>) -> bool {
        match (before, after) {
            (Some('|'), _) | (_, Some('|')) if !self.table => true,
            (Some('[' | '(' | '^'), _) | (_, Some(']' | ')' | '?' | '{')) => true,
            (Some('/'), Some('/')) => true,
            // A list or bold text begins the same way: `\n* Punkt`, `\n**Fett**`.
            (_, Some('+')) => second.is_none_or(|c| !c.is_whitespace() && !c.is_ascii_digit()),
            (_, Some('$')) => !second.is_some_and(|c| c.is_ascii_digit()),
            (_, Some('*')) => {
                second.is_none_or(|c| !c.is_whitespace() && !c.is_alphanumeric() && c != '*')
            }
            _ => false,
        }
    }
}

/// A word that begins like a Windows path: `C:\`, `\\server`, `%APPDATA%\`, `~\`, `.\`, `$HOME\`. All of it
/// is the path.
fn starts_as_path(word: &[char]) -> bool {
    let word: String = word.iter().take_while(|c| !c.is_whitespace()).collect();
    let word = word.trim_start_matches(['(', '"', '\'', '„', '“', '<', '[', '*', '_']);
    if word.starts_with("\\\\") {
        return true;
    }
    // Also behind a break in front of it: `Ordner:\nC:\neu`.
    let Some((start, _)) = word.split_once('\\') else {
        return false;
    };
    let mut letters = start.chars();
    matches!((letters.next(), letters.next(), letters.next()), (Some(c), Some(':'), None) if c.is_ascii_alphabetic())
        || start.len() > 2 && start.starts_with('%') && start.ends_with('%')
        || matches!(start, "~" | "." | "..")
        || start.len() > 1 && start.starts_with('$')
}

/// Signs that only a pattern has: `^foo`, `bar$`, `.*`, `(?:`, `[a-z]+`.
fn is_regex(word: &[char]) -> bool {
    let word: String = word.iter().collect();
    let any = word
        .match_indices(".*")
        .any(|(at, _)| !word[at + 2..].starts_with('*'));
    any || word.starts_with('^')
        || word.len() > 1 && word.ends_with('$')
        || [".+", "(?", "[^", "]+", "]*", ")+", "$/"]
            .iter()
            .any(|sign| word.contains(sign))
}

/// The LaTeX commands with an "n" in front; `name` is what follows the `\n`.
fn is_latex(name: &str) -> bool {
    const NAMES: [&str; 13] = [
        "abla",
        "e",
        "eq",
        "eg",
        "i",
        "u",
        "ot",
        "otin",
        "mid",
        "olimits",
        "ewline",
        "ewcommand",
        "ewpage",
    ];
    NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_out_line_break_becomes_one() {
        for (written, meant) in [
            (r"Fertig.\nMehr dazu", "Fertig.\nMehr dazu"),
            (
                r"Fertig!\n\nDrei Punkte:\n- eins\n- zwei",
                "Fertig!\n\nDrei Punkte:\n- eins\n- zwei",
            ),
            (
                r"Liste\n* Eins\n* Zwei\n**Fett**",
                "Liste\n* Eins\n* Zwei\n**Fett**",
            ),
            (r"Einkauf\nMilch\nBrot", "Einkauf\nMilch\nBrot"),
            (r"Fertig.\nmehr folgt", "Fertig.\nmehr folgt"),
            (r"eins\n\nzwei", "eins\n\nzwei"),
            (r"Punkte\n1. eins\n2. zwei", "Punkte\n1. eins\n2. zwei"),
            (
                r#"Er sagte "ja".\nDann "nein"."#,
                "Er sagte \"ja\".\nDann \"nein\".",
            ),
            (r"Anna's Rad.\nPeter's Rad.", "Anna's Rad.\nPeter's Rad."),
            (r"Eins\r\nZwei", "Eins\nZwei"),
            (r"Eins:\n\tzwei", "Eins:\n\tzwei"),
            (r"Fertig. \n Weiter", "Fertig. \n Weiter"),
            (r"Fertig.\n", "Fertig.\n"),
            (
                r"Siehe\nREADME.md und\n1. x.pdf",
                "Siehe\nREADME.md und\n1. x.pdf",
            ),
            (
                r"| a | b |\n|---|---|\n| 1 | 2 |",
                "| a | b |\n|---|---|\n| 1 | 2 |",
            ),
            (
                r"Er sagte „ja“.\nDann \n\nEnde 👋\nTschüss",
                "Er sagte „ja“.\nDann \n\nEnde 👋\nTschüss",
            ),
            (r"https://a.example/\nMehr", "https://a.example/\nMehr"),
            (r"Preis:\n$50", "Preis:\n$50"),
            (r"Ruf an:\n+49 30 1234", "Ruf an:\n+49 30 1234"),
        ] {
            assert_eq!(real_breaks(written), meant, "{written}");
        }
    }

    #[test]
    fn paths_patterns_and_code_stay() {
        for text in [
            r"a\nb",
            r"Milch\nbrot",
            r"src\neu",
            r"C:\neu\notizen",
            r"C:\neu\Neu.\nX",
            r"D:\nextcloud\noten liegt (C:\neu\notizen)",
            r"Schau in \\server\neu\notizen nach",
            r"%APPDATA%\npm",
            r"Es liegt unter ~\neu\notizen und .\neu",
            r#"{"text":"a\nb"}"#,
            r#"{"text":"Eins.\nZwei"}"#,
            r#"["Eins.\n\nZwei"]"#,
            r#"printf "a\nb""#,
            r#"Nimm printf "Eins.\nZwei""#,
            r#"Nimm 'Eins.\n\nZwei' dafür"#,
            r"printf Eins.\nZwei",
            r"grep -P 'a\nb'",
            r"^foo\nbar$",
            r"^Foo\nBar$",
            r"Suche .*\nFoo",
            r"foo();\nbar();",
            r"C:\neu",
            r"Es liegt in C:\neu, schau nach",
            r"C:\Users\neu\notizen.txt",
            r"Liegt in C:\Programme Files\neu",
            r"\\server\neu",
            r"docs\notes.md",
            r"Nimm `a\nb` dafür",
            r"Ordner `src\neu`",
            r"Muster [^\n]+ und \s*\n",
            r"\n+",
            r"a(\n|x)b",
            r"\n{2,}",
            r"s/\n/ /g",
            r"Trenne mit \n",
            r"Trenne mit \n.",
            r"Das Zeichen \n trennt Zeilen",
            r"tr '\n' ','",
            r#"print("a\nb")"#,
            r#"echo "a\n""#,
            r"x \neq y",
            r"\nabla f",
            r"Doppelt \\n",
            r"\n",
            "",
        ] {
            assert_eq!(real_breaks(text), text);
        }
        // Real line breaks are there, so the writer knows how: the other one is meant.
        let mixed = "Zeile\nTrenner a\\nb";
        assert_eq!(real_breaks(mixed), mixed);
    }

    #[test]
    fn text_around_code_gets_its_lines_and_the_code_stays() {
        assert_eq!(
            real_breaks(r"Nutze\n`printf 'a\nb'`\nFertig"),
            "Nutze\n`printf 'a\\nb'`\nFertig"
        );
        assert_eq!(
            real_breaks(r#"So:\n```sh\nls\nprintf "a\nb"\n```\nFertig"#),
            "So:\n```sh\nls\nprintf \"a\\nb\"\n```\nFertig"
        );
        assert_eq!(real_breaks(r"Offen `a\nb"), r"Offen `a\nb");
    }
}
