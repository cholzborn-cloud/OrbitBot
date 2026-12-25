//! Other ways to write the same shell command: lists in braces, `$'…'`, the less common redirects,
//! and commands that stand as text in the index of a list. The readers in `bash` know the usual way;
//! what this module returns is read in addition to the command as it was given, never instead of it.

use crate::{Risk, bash, macrun, merge, own, parts_of};
use std::cell::RefCell;

/// More words than any real list in braces makes.
const MOST_WORDS: usize = 400;
const MOST_DEPTH: usize = 12;

/// A command that cannot be written out: it asks.
#[derive(Debug, PartialEq)]
pub(super) struct TooMuch;

/// `command` in the usual way of writing, when that is another text.
pub(super) fn plain(command: &str) -> Result<Option<String>, TooMuch> {
    read(command).map(|(plain, _)| plain)
}

/// `plain`, and the commands a name with a gap in it may be (`r${x}m -rf y`, `/bin/r? y`).
pub(super) fn read(command: &str) -> Result<(Option<String>, Vec<String>), TooMuch> {
    if command.len() > bash::MAX_INPUT
        || !command.contains(['{', '>', '=', '$', '`', '?', '*', '['])
    {
        return Ok((None, Vec::new()));
    }
    let text: Vec<char> = command.chars().collect();
    let named = RefCell::default();
    let out = Writer {
        text: &text,
        depth: 0,
        named: &named,
    }
    .commands()?;
    if out.len() > bash::MAX_INPUT {
        return Err(TooMuch);
    }
    Ok(((out != command).then_some(out), named.into_inner()))
}

/// The programs a card may come from. A name with a gap is judged as each of these it may stand for.
const NAMES: &[&str] = &[
    "rm",
    "rmdir",
    "shred",
    "unlink",
    "truncate",
    "find",
    "xargs",
    "eval",
    "sudo",
    "su",
    "doas",
    "bash",
    "sh",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "python",
    "python3",
    "perl",
    "ruby",
    "node",
    "php",
    "osascript",
    "awk",
    "git",
    "gh",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "rclone",
    "curl",
    "wget",
    "nc",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "cargo",
    "gem",
    "twine",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "terraform",
    "aws",
    "gcloud",
    "gsutil",
    "az",
    "heroku",
    "vercel",
    "netlify",
    "fly",
    "flyctl",
    "railway",
    "wrangler",
    "firebase",
    "supabase",
    "stripe",
    "mail",
    "mailx",
    "sendmail",
    "msmtp",
    "mutt",
    "swaks",
    "psql",
    "mysql",
    "sqlite3",
    "mongosh",
    "redis-cli",
    "dropdb",
    "dd",
    "diskutil",
    "mkfs",
    "launchctl",
    "systemctl",
    "crontab",
    "defaults",
    "security",
    "botctl",
];

/// Where the programs of the system are: there a name that is all gap can be any of them.
const SYSTEM: &[&str] = &[
    "/bin",
    "/sbin",
    "/usr/bin",
    "/usr/sbin",
    "/usr/local/bin",
    "/opt/homebrew/bin",
];

/// One word of a simple command: its text, and what it may be with `*` and `?` for the gaps.
struct Said {
    raw: String,
    pattern: String,
    gap: bool,
}

/// The commands `words` may be when the name has a gap.
fn may_be(words: &[Said]) -> Vec<String> {
    let keywords = words
        .iter()
        .take_while(|word| bash::keyword(&word.raw))
        .count();
    let words = &words[keywords..];
    if !words.iter().any(|word| word.gap) {
        return Vec::new();
    }
    let patterns: Vec<String> = words.iter().map(|word| word.pattern.clone()).collect();
    let name = words.len() - macrun::strip_wrappers(&patterns).words.len();
    let Some((word, rest)) = words[name..].split_first() else {
        return Vec::new();
    };
    // `r*` as one word is a pattern of `case` or a part of a sum far more often than a command.
    if !word.gap || rest.is_empty() {
        return Vec::new();
    }
    let (folder, last) = word.pattern.rsplit_once('/').unwrap_or(("", &word.pattern));
    let known = last.chars().any(|c| !"*?".contains(c));
    if !last.contains(['*', '?']) || !known && !SYSTEM.contains(&folder) {
        return Vec::new();
    }
    let pattern: Vec<char> = last.chars().collect();
    let rest: Vec<&str> = rest.iter().map(|word| word.raw.as_str()).collect();
    let rest = rest.join(" ");
    NAMES
        .iter()
        .filter(|name| own::matches(&pattern, name))
        .map(|name| format!("{name} {rest}"))
        .collect()
}

/// `risk` of `command` with what `judge` finds in its usual way of writing and `risk` does not have:
/// another reason, or more of one.
pub(super) fn with_plain(risk: Risk, command: &str, judge: impl Fn(&str) -> Risk) -> Risk {
    let _session = bash::Session::start();
    let found = match plain(command) {
        Ok(None) => return risk,
        Ok(Some(text)) => judge(&text),
        // `classify_bash_in` says so on its card.
        Err(TooMuch) => return risk,
    };
    let known = parts_of(&risk);
    let more = parts_of(&found);
    let count = |parts: &[crate::ActionPart], reason| {
        parts.iter().filter(|part| part.reason == reason).count()
    };
    if more
        .iter()
        .all(|part| count(&more, part.reason) <= count(&known, part.reason))
    {
        risk
    } else {
        merge([risk, found])
    }
}

/// One piece of a word: a character that means something to the shell here, or text it leaves alone
/// (quotes and `$(…)` included).
#[derive(Clone, PartialEq)]
enum Piece {
    Char(char),
    Fixed(String),
}

type Word = Vec<Piece>;

struct Writer<'a> {
    text: &'a [char],
    depth: usize,
    /// What `may_be` found, in every part of the command.
    named: &'a RefCell<Vec<String>>,
}

impl Writer<'_> {
    fn commands(&self) -> Result<String, TooMuch> {
        if self.depth > MOST_DEPTH || !bash::spend(self.text.len() / 64 + 1) {
            return Err(TooMuch);
        }
        let text = self.text;
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        // The words of the simple command so far. Between the brackets of `a=(…)` stands none.
        let mut said: Vec<Said> = Vec::new();
        let mut list = false;
        while let Some(&ch) = text.get(at) {
            if "\n;|&()".contains(ch) && text.get(at + 1) != Some(&'>') {
                let words = std::mem::take(&mut said);
                if !list {
                    self.named.borrow_mut().extend(may_be(&words));
                }
                list = ch != ')' && (list || ch == '(' && at > 0 && text[at - 1] == '=');
            }
            match ch {
                ' ' | '\t' | '\r' => {
                    out.push(ch);
                    at += 1;
                }
                '\n' | ';' | '|' | '(' | ')' => {
                    out.push(ch);
                    at += 1;
                }
                '&' if text.get(at + 1) == Some(&'>') => at += 1,
                '&' => {
                    out.push(ch);
                    at += 1;
                }
                '#' if at == 0 || " \t\n;|&(".contains(text[at - 1]) => {
                    let end = line_end(text, at);
                    out.extend(&text[at..end]);
                    at = end;
                }
                '<' if text.get(at + 1) == Some(&'>') => at += 1,
                '<' => {
                    while text.get(at) == Some(&'<') {
                        out.push('<');
                        at += 1;
                    }
                    if text.get(at) == Some(&'&') {
                        out.push('&');
                        at += 1;
                    }
                }
                '>' => at = self.target(at + 1, &mut out)?,
                _ => {
                    let (mut word, end) = self.word(at)?;
                    // zsh: `=rm` is where `rm` is, also behind `command` and `env`.
                    if word.first() == Some(&Piece::Char('='))
                        && matches!(word.get(1), Some(Piece::Char(c)) if c.is_ascii_alphabetic())
                    {
                        word.remove(0);
                    }
                    let words = lists(word)?;
                    let texts: Vec<String> = words.iter().map(|word| raw(word)).collect();
                    // zsh ends a group without a `;`: `{ ls } always { rm x }`.
                    if texts == ["}"] && !said.is_empty() {
                        out.push_str("; ");
                        self.named.borrow_mut().extend(may_be(&said));
                        said.clear();
                    }
                    out.push_str(&texts.join(" "));
                    said.extend(words.iter().zip(texts).map(|(word, raw)| {
                        let (pattern, gap) = pattern(word);
                        Said { raw, pattern, gap }
                    }));
                    at = end;
                }
            }
        }
        if !list {
            self.named.borrow_mut().extend(may_be(&said));
        }
        Ok(out)
    }

    /// Behind a `>`: `>|`, `>&FILE`, `<>` and a name in quotes all write a file like `> FILE`.
    fn target(&self, mut at: usize, out: &mut String) -> Result<usize, TooMuch> {
        let text = self.text;
        out.push('>');
        if text.get(at) == Some(&'>') {
            out.push('>');
            at += 1;
        }
        let copies = text.get(at) == Some(&'&');
        if copies || matches!(text.get(at), Some('|' | '!')) {
            at += 1;
        }
        // `>(…)` starts a command.
        if text.get(at) == Some(&'(') {
            return Ok(at);
        }
        let mut start = at;
        while matches!(text.get(start), Some(' ' | '\t')) {
            start += 1;
        }
        let (word, end) = self.word(start)?;
        if word.is_empty() {
            if copies {
                out.push('&');
            }
            return Ok(at);
        }
        let words = lists(word)?;
        let names: Vec<String> = words
            .iter()
            .map(|word| {
                let raw = raw(word);
                match bash::tokenize(&raw).as_slice() {
                    [name]
                        if name
                            .chars()
                            .all(|c| c.is_alphanumeric() || "/._-~+,:@%".contains(c)) =>
                    {
                        name.clone()
                    }
                    _ => raw,
                }
            })
            .collect();
        if copies {
            let number = names[0].strip_suffix('-').unwrap_or(&names[0]);
            if names.len() == 1 && number.chars().all(|c| c.is_ascii_digit()) {
                out.push('&');
                out.push_str(&names[0]);
                return Ok(end);
            }
        }
        out.extend(&text[at..start]);
        out.push_str(&names.join(" >"));
        Ok(end)
    }

    /// The word that starts at `at`, and where it ends.
    fn word(&self, mut at: usize) -> Result<(Word, usize), TooMuch> {
        let text = self.text;
        let mut word = Word::new();
        while let Some(&ch) = text.get(at) {
            let start = at;
            match ch {
                ' ' | '\t' | '\r' | '\n' | ';' | '|' | '&' | '(' | ')' | '<' | '>' => break,
                '\\' => at += 2,
                '\'' => at = past(text, at + 1, '\''),
                '"' => {
                    let (piece, end) = self.double(at + 1)?;
                    word.push(Piece::Fixed(piece));
                    at = end;
                    continue;
                }
                '`' => {
                    let (piece, end) = self.backticks(at + 1)?;
                    word.push(Piece::Fixed(piece));
                    at = end;
                    continue;
                }
                '$' => match text.get(at + 1) {
                    Some('\'') => {
                        let (piece, end) = decoded(text, at + 2);
                        word.push(Piece::Fixed(quoted(&piece)));
                        at = end;
                        continue;
                    }
                    Some('"') => {
                        at += 1;
                        continue;
                    }
                    Some('(') => {
                        let (piece, end) = self.inner(at + 2)?;
                        word.push(Piece::Fixed(piece));
                        at = end;
                        continue;
                    }
                    Some('{') => at = brace_end(text, at + 2),
                    Some(c) if c.is_alphabetic() || *c == '_' => at = name_end(text, at + 1),
                    Some(c) if c.is_ascii_digit() || "@*#?!-$".contains(*c) => at += 2,
                    _ => at += 1,
                },
                ch => {
                    word.push(Piece::Char(ch));
                    at += 1;
                    continue;
                }
            }
            at = at.min(text.len());
            word.push(Piece::Fixed(text[start..at].iter().collect()));
        }
        Ok((word, at))
    }

    /// The rest of a `"…"`, with the commands in it written out.
    fn double(&self, mut at: usize) -> Result<(String, usize), TooMuch> {
        let text = self.text;
        let mut out = String::from('"');
        while let Some(&ch) = text.get(at) {
            match ch {
                '\\' => {
                    out.extend(&text[at..(at + 2).min(text.len())]);
                    at += 2;
                }
                '$' if text.get(at + 1) == Some(&'(') => {
                    let (piece, end) = self.inner(at + 2)?;
                    out.push_str(&piece);
                    at = end;
                }
                '`' => {
                    let (piece, end) = self.backticks(at + 1)?;
                    out.push_str(&piece);
                    at = end;
                }
                _ => {
                    out.push(ch);
                    at += 1;
                    if ch == '"' {
                        break;
                    }
                }
            }
        }
        Ok((out, at.min(text.len())))
    }

    /// The rest of a `` `…` ``, with the commands in it written out.
    fn backticks(&self, at: usize) -> Result<(String, usize), TooMuch> {
        let end = past(self.text, at, '`');
        let closed = end > at && self.text[end - 1] == '`';
        let commands = Writer {
            text: &self.text[at..end - usize::from(closed)],
            depth: self.depth + 1,
            named: self.named,
        }
        .commands()?;
        let close = if closed { "`" } else { "" };
        Ok((format!("`{commands}{close}"), end))
    }

    /// The `$(…)` whose text starts at `at`.
    fn inner(&self, at: usize) -> Result<(String, usize), TooMuch> {
        let end = substitution_end(self.text, at);
        let commands = Writer {
            text: &self.text[at..end],
            depth: self.depth + 1,
            named: self.named,
        }
        .commands()?;
        let closed = end < self.text.len();
        let close = if closed { ")" } else { "" };
        Ok((format!("$({commands}{close}"), end + usize::from(closed)))
    }
}

fn line_end(text: &[char], at: usize) -> usize {
    (at..text.len())
        .find(|i| text[*i] == '\n')
        .unwrap_or(text.len())
}

/// Where a name of a variable that starts at `at` ends.
fn name_end(text: &[char], at: usize) -> usize {
    (at..text.len())
        .find(|i| !text[*i].is_alphanumeric() && text[*i] != '_')
        .unwrap_or(text.len())
}

fn past(text: &[char], mut at: usize, end: char) -> usize {
    while let Some(&ch) = text.get(at) {
        at += 1;
        if ch == end {
            break;
        }
        if ch == '\\' && end != '\'' {
            at += 1;
        }
    }
    at.min(text.len())
}

/// Where the `)` of a `$(` stands (or the end of the text).
fn substitution_end(text: &[char], mut at: usize) -> usize {
    let mut open = 0;
    while let Some(&ch) = text.get(at) {
        match ch {
            '\\' => at += 1,
            '\'' | '"' | '`' => {
                at = past_nested(text, at + 1, ch);
                continue;
            }
            '(' => open += 1,
            ')' if open == 0 => return at,
            ')' => open -= 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// Like `past`, but a `"…"` may hold a `$(…)` with quotes of its own.
fn past_nested(text: &[char], mut at: usize, end: char) -> usize {
    if end != '"' {
        return past(text, at, end);
    }
    let mut open: usize = 0;
    let mut quote = None;
    while let Some(&ch) = text.get(at) {
        at += 1;
        match ch {
            '\\' if quote != Some('\'') => at += 1,
            _ if quote == Some(ch) => quote = None,
            _ if quote.is_some() => {}
            '\'' | '"' if open > 0 => quote = Some(ch),
            '"' => return at.min(text.len()),
            '(' if open > 0 || text.get(at.wrapping_sub(2)) == Some(&'$') => open += 1,
            ')' => open = open.saturating_sub(1),
            _ => {}
        }
    }
    at.min(text.len())
}

fn brace_end(text: &[char], mut at: usize) -> usize {
    let mut open = 0;
    while let Some(&ch) = text.get(at) {
        at += 1;
        match ch {
            '\\' => at += 1,
            '\'' | '"' => at = past_nested(text, at, ch),
            '{' => open += 1,
            '}' if open == 0 => break,
            '}' => open -= 1,
            _ => {}
        }
    }
    at.min(text.len())
}

/// The text of a `$'…'` and where it ends.
fn decoded(text: &[char], mut at: usize) -> (String, usize) {
    let mut out = String::new();
    while let Some(&ch) = text.get(at) {
        at += 1;
        if ch == '\'' {
            break;
        }
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(&escape) = text.get(at) else { break };
        at += 1;
        let (radix, most) = match escape {
            'x' => (16, 2),
            'u' => (16, 4),
            'U' => (16, 8),
            '0'..='7' => (8, 3),
            _ => (0, 0),
        };
        if radix > 0 {
            at -= usize::from(radix == 8);
            // `\x{72}`
            let braced = escape == 'x' && text.get(at) == Some(&'{');
            at += usize::from(braced);
            let digits: String = text[at..]
                .iter()
                .take(most)
                .take_while(|c| c.is_digit(radix))
                .collect();
            at += digits.len();
            at += usize::from(braced && text.get(at) == Some(&'}'));
            let code = u32::from_str_radix(&digits, radix).unwrap_or(0);
            // An end of text cuts the rest off; it stays readable here.
            out.extend(char::from_u32(code).filter(|c| *c != '\0'));
            continue;
        }
        out.push(match escape {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'a' => '\u{7}',
            'b' => '\u{8}',
            'e' | 'E' => '\u{1b}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'c' => {
                let control = text.get(at).map_or(0, |c| *c as u32 & 0x1f);
                at += 1;
                char::from_u32(control).unwrap_or(' ')
            }
            other => other,
        });
    }
    (out, at.min(text.len()))
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn raw(word: &[Piece]) -> String {
    let mut out = String::new();
    for piece in word {
        match piece {
            Piece::Char(ch) => out.push(*ch),
            Piece::Fixed(text) => out.push_str(text),
        }
    }
    out
}

/// What `word` may be: `*` for what a variable or a command fills in, `?` for `[…]`, and whether
/// it has such a gap.
fn pattern(word: &[Piece]) -> (String, bool) {
    let mut out = String::new();
    let mut gap = false;
    let mut at = 0;
    let last_close = word
        .iter()
        .rposition(|p| *p == Piece::Char(']'))
        .unwrap_or(0);
    while let Some(piece) = word.get(at) {
        at += 1;
        match piece {
            Piece::Char('[') if at <= last_close => {
                let close = word[at..].iter().position(|p| *p == Piece::Char(']'));
                out.push(if close.is_some() { '?' } else { '[' });
                gap |= close.is_some();
                at += close.map_or(0, |close| close + 1);
            }
            Piece::Char(ch) => {
                gap |= matches!(ch, '*' | '?');
                out.push(*ch);
            }
            Piece::Fixed(text) => {
                let text: Vec<char> = text.chars().collect();
                let quoted = matches!(text.first(), Some('\'' | '"'));
                let end = text.len() - usize::from(quoted && text.len() > 1);
                let mut i = usize::from(quoted);
                while i < end {
                    let filled = text[0] != '\'' && "$`".contains(text[i]);
                    if text[i] == '\\' && text[0] != '\'' {
                        i += 1;
                        out.extend(text.get(i).filter(|c| **c != '\n'));
                        i += 1;
                    } else if filled && i + 1 < text.len() {
                        gap = true;
                        out.push('*');
                        i = match text[i + 1] {
                            _ if text[i] == '`' => past(&text, i + 1, '`'),
                            '(' => substitution_end(&text, i + 2) + 1,
                            '{' => brace_end(&text, i + 2),
                            c if c.is_alphabetic() || c == '_' => name_end(&text, i + 1),
                            _ => i + 2,
                        };
                    } else {
                        out.push(text[i]);
                        i += 1;
                    }
                }
            }
        }
    }
    (out, gap)
}

/// The words a word with lists in braces stands for: `a{b,c}` is `ab ac`, `{r..t}` is `r s t`.
/// A range of numbers stays as it is: it names nothing.
fn lists(word: Word) -> Result<Vec<Word>, TooMuch> {
    let mut done: Vec<Word> = Vec::new();
    let mut open = vec![word];
    let mut changed = false;
    while let Some(word) = open.pop() {
        if done.len() + open.len() > MOST_WORDS || !bash::spend(word.len() / 64 + 1) {
            return Err(TooMuch);
        }
        let Some((start, end, choices)) = first_list(&word) else {
            done.push(word);
            continue;
        };
        changed = true;
        for choice in choices.into_iter().rev() {
            open.push([&word[..start], &choice, &word[end + 1..]].concat());
        }
    }
    if changed {
        // `{,rm}` makes one word, not an empty one in front.
        done.retain(|word| !word.is_empty());
    }
    Ok(done)
}

fn first_list(word: &[Piece]) -> Option<(usize, usize, Vec<Word>)> {
    // Every `{` that is still open, with the commas that belong to it.
    let mut open: Vec<Vec<usize>> = Vec::new();
    let mut first: Option<(Vec<usize>, Option<Vec<Word>>)> = None;
    for (at, piece) in word.iter().enumerate() {
        match piece {
            Piece::Char('{') => open.push(vec![at]),
            Piece::Char(',') => {
                if let Some(marks) = open.last_mut() {
                    marks.push(at);
                }
            }
            Piece::Char('}') => {
                let Some(mut marks) = open.pop() else {
                    continue;
                };
                let range = (marks.len() == 1)
                    .then(|| letters(&word[marks[0] + 1..at]))
                    .flatten();
                let list = marks.len() > 1 || range.is_some();
                if list && first.as_ref().is_none_or(|(found, _)| marks[0] < found[0]) {
                    marks.push(at);
                    first = Some((marks, range));
                }
            }
            _ => {}
        }
    }
    let (marks, range) = first?;
    let choices = range.unwrap_or_else(|| {
        marks
            .windows(2)
            .map(|pair| word[pair[0] + 1..pair[1]].to_vec())
            .collect()
    });
    Some((marks[0], *marks.last()?, choices))
}

/// `a..e`, also with a step.
fn letters(range: &[Piece]) -> Option<Vec<Word>> {
    if range.len() > 12 {
        return None;
    }
    let text = raw(range);
    let mut parts = text.split("..");
    let (from, to) = (parts.next()?, parts.next()?);
    let letter = |part: &str| {
        let mut chars = part.chars();
        chars
            .next()
            .filter(|c| c.is_ascii_alphabetic() && chars.next().is_none())
    };
    let (from, to) = (letter(from)?, letter(to)?);
    let all = from.min(to)..=from.max(to);
    Some(all.map(|c| vec![Piece::Char(c)]).collect())
}

/// The commands that stand as text in the index of a list (`test -v 'a[$(rm x)]'`): the shell works
/// the index out and runs them, wherever it reads the text as a name or a number. With a variable
/// whose text is read once more every command in quotes counts, and with an index that a variable
/// fills in those in the value of a variable: `x='$(rm y)'; test -v "a[$x]"`.
pub(super) fn in_an_index(command: &str) -> Vec<String> {
    if command.len() > bash::MAX_INPUT
        || !command.contains(['\'', '\\'])
        || !command.contains(['`', '('])
    {
        return Vec::new();
    }
    // Every character with whether the shell leaves it as text, the quotes taken away.
    let mut text: Vec<(char, bool)> = Vec::new();
    let mut quote = None;
    // Where each word starts, and whether it is what `<<<` gives.
    let mut values = vec![(0, false)];
    let (mut word_start, mut value) = (0, false);
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('\'') => text.push((ch, true)),
            _ if ch == '\\' => {
                text.extend(chars.next().filter(|ch| *ch != '\n').map(|ch| (ch, true)));
            }
            Some(_) => text.push((ch, false)),
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            None => {
                if ch.is_whitespace() || ";|&".contains(ch) {
                    // `x='…'` and `read x <<< '…'`
                    let word: String = text[word_start..].iter().map(|(ch, _)| *ch).collect();
                    value = word.ends_with("<<<") || value && word.is_empty();
                    word_start = text.len() + 1;
                    values.push((word_start, value));
                }
                text.push((ch, false));
            }
        }
    }
    let live: String = text.iter().map(|(ch, _)| *ch).collect();
    // An index in quotes is a text (`awk '{c[$1]++}'`).
    let open: String = text
        .iter()
        .map(|(ch, fixed)| if *fixed { ' ' } else { *ch })
        .collect();
    let by_variable = variable_index(&open);
    let in_a_value = |at: usize| {
        let (start, here) = values[values.partition_point(|(start, _)| *start <= at) - 1];
        let word = &text[start..at];
        here || word.starts_with(&[('<', false); 3])
            || word
                .iter()
                .position(|ch| *ch == ('=', false))
                .is_some_and(|end| {
                    end > 0
                        && word[..end]
                            .iter()
                            .all(|(ch, fixed)| !fixed && (ch.is_alphanumeric() || *ch == '_'))
                })
    };
    let everywhere = ["@P}", "PS4", "PROMPT4", "print -P"]
        .iter()
        .any(|s| live.contains(s))
        || live.match_indices("${(").any(|(at, _)| {
            live[at + 3..]
                .split(')')
                .next()
                .is_some_and(|flags| flags.contains('e'))
        });
    let mut found = Vec::new();
    let mut last_name = None;
    let mut behind = 0;
    for at in 0..text.len() {
        // What stands inside a command that was found is read with it.
        if at < behind {
            continue;
        }
        let (ch, fixed) = text[at];
        match ch {
            '[' if at > 0
                && (text[at - 1].0.is_alphanumeric() || "_]}".contains(text[at - 1].0)) =>
            {
                last_name = Some(at);
            }
            // The index ends with its bracket or its line, not with a blank: `a[ $(rm x) ]`.
            '\n' | ']' => last_name = None,
            _ => {}
        }
        let dollar = ch == '$' && text.get(at + 1).is_some_and(|next| next.0 == '(');
        if !fixed
            || !(dollar || ch == '`')
            || last_name.is_none() && !everywhere && !(by_variable && in_a_value(at))
        {
            continue;
        }
        let rest: Vec<char> = text[at + 1 + usize::from(dollar)..]
            .iter()
            .map(|(ch, _)| *ch)
            .collect();
        let end = if dollar {
            substitution_end(&rest, 0)
        } else {
            rest.iter().position(|ch| *ch == '`').unwrap_or(rest.len())
        };
        if !bash::spend(rest.len() / 64 + 1) {
            break;
        }
        found.push(rest[..end].iter().collect());
        behind = at + 1 + usize::from(dollar) + end;
    }
    found
}

/// `a[$x]`: an index whose text a variable holds.
fn variable_index(text: &str) -> bool {
    text.match_indices('[').any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && text[at + 1..]
                .split([']', '\n'])
                .next()
                .is_some_and(|index| index.contains('$') && !index.contains("$("))
    })
}
