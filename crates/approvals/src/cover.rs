//! What an approval card may show: a text with its login details covered and with every character
//! nobody sees written out. The rest of the text stays as it is, so the user still reads what runs.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::{connector::looks_like_secret, hidden_char, word_tails};

/// What stands on a card in the place of a secret.
pub const COVERED: &str = "•••";

/// `text` without its login details: the user part of an address, the values of secret parameters,
/// options, headers and variables, and keys known by their form. A variable (`$TOKEN`) and the path
/// of a file stay, they are no secret.
///
/// Covering never hides another action: one `•••` stands for one word at most. Every blank, every
/// end of a line and every mark behind which a command may start stays, and so does what follows.
pub fn cover_secrets(text: &str) -> String {
    let mut found = Vec::new();
    addresses(text, &mut found);
    accounts(text, &mut found);
    named_values(text, &mut found);
    options(text, &mut found);
    known_forms(text, &mut found);
    netrc(text, &mut found);
    pgpass(text, &mut found);
    table(text, &mut found);
    elements(text, &mut found);
    put_covers(text, found)
}

/// Like `cover_secrets`, and every word that looks like a key by itself (a long number of hex
/// digits) is covered too: for the arguments of a call, where such a word is seldom a commit.
pub fn cover_words(text: &str) -> String {
    let text = cover_secrets(text);
    let mut found = Vec::new();
    let mut at = 0;
    for word in text.split(ends_command_word) {
        if looks_like_secret(word) && !word.contains(COVERED) {
            found.push(at..at + word.len());
        }
        at += word.len();
        at += text[at..].chars().next().map_or(0, char::len_utf8);
    }
    put_covers(&text, found)
}

fn put_covers(text: &str, found: Vec<Range<usize>>) -> String {
    let mut found: Vec<_> = found
        .into_iter()
        .map(|range| one_word(text, range))
        .filter(|range| !range.is_empty() && !text[range.clone()].starts_with(COVERED))
        .collect();
    found.sort_by_key(|range| (range.start, range.end));
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for range in found {
        if range.start >= done {
            out.push_str(&text[done..range.start]);
            out.push_str(COVERED);
        }
        done = done.max(range.end);
    }
    out.push_str(&text[done..]);
    out
}

/// What ends a word of a command, inside of quotes too: they may be those of `sh -c '…'`.
fn ends_command_word(ch: char) -> bool {
    ch.is_whitespace() || ";&|()<>`".contains(ch)
}

/// `range` up to the first place where a word of a command ends.
fn one_word(text: &str, range: Range<usize>) -> Range<usize> {
    let word = &text[range.clone()];
    let mut end = word.find(ends_command_word).unwrap_or(word.len());
    // `$(…)` starts at its `$`.
    if text[range.start + end..].starts_with('(') && word[..end].ends_with('$') {
        end -= 1;
    }
    // The end of a line, written out in a text inside of a text.
    for line_end in ["\\n", "\\r"] {
        end = word[..end].find(line_end).unwrap_or(end);
    }
    range.start..range.start + end
}

/// Characters nobody sees, and those that turn the reading direction, as `⟨U+202E⟩`: a name with
/// one of them reads as another name.
pub fn show_hidden(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut one = [0; 4];
    for ch in text.chars() {
        if hidden_char(ch.encode_utf8(&mut one), true) {
            out.push_str(&format!("⟨U+{:04X}⟩", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Whether a field, an option or a variable of this name holds a secret (`api_key`, `X-Auth-Token`,
/// `session_id`), not something about one (`token_url`, `--password-stdin`, `max_tokens`).
pub fn names_secret(name: &str) -> bool {
    let raw = name.to_ascii_lowercase();
    let name: String = name
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    const ABOUT: &[&str] = &[
        "stdin",
        "file",
        "path",
        "name",
        "env",
        "hint",
        "policy",
        "length",
        "type",
        "count",
        "limit",
        "expires",
        "expiry",
        "expiresin",
        "url",
        "uri",
    ];
    const COUNTED: &[&str] = &[
        "max",
        "min",
        "num",
        "total",
        "prompt",
        "input",
        "output",
        "completion",
    ];
    if ABOUT.iter().any(|end| name.ends_with(end))
        || name.ends_with("tokens") && COUNTED.iter().any(|start| name.starts_with(start))
    {
        return false;
    }
    [
        "password",
        "passwort",
        "passwd",
        "passphrase",
        "passcode",
        "kennwort",
        "secret",
        "token",
        "apikey",
        "accesskey",
        "privatekey",
        "credential",
        "authorization",
        "cookie",
        "sessionid",
        "sessionkey",
        "sessid",
        "jwt",
    ]
    .iter()
    .any(|part| name.contains(part))
        || ["pwd", "auth", "otp", "totp", "pin", "cvc", "cvv"].contains(&name.as_str())
        || name.ends_with("pwd")
        || ["_pass", "-pass", ".pass"]
            .iter()
            .any(|end| raw.ends_with(end))
}

/// Only in an address is this name one of a secret; elsewhere it is a key of a map or a signature
/// under a letter.
fn names_secret_in_address(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    names_secret(&name)
        || name.contains("signature")
        || ["key", "sig", "code", "pw", "pass", "sid", "session"].contains(&name.as_str())
}

/// At most `most` bytes of `text`, cut where a character ends.
fn start_of(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn ends_word(ch: char) -> bool {
    ch.is_whitespace() || "\"'`<>".contains(ch)
}

/// `https://anna:pw@host/x?token=…`, and the secret part of a webhook's address.
fn addresses(text: &str, found: &mut Vec<Range<usize>>) {
    let mut next = 0;
    let marks = text.split(ends_word).flat_map(|word| {
        let from = next;
        next += word.len();
        next += text[next..].chars().next().map_or(0, char::len_utf8);
        // An address may hold another one (`?next=https://…`), but not many.
        word.match_indices("://")
            .take(8)
            .map(move |(at, _)| (from + at, from + word.len()))
    });
    for (mark, end) in marks {
        let start = mark + 3;
        let word = &text[start..end];
        let authority = word.find(['/', '?', '#']).unwrap_or(word.len());
        // A password with a slash in it ends the host too early: a port is a number.
        let cut_off = word[..authority]
            .split_once(':')
            .is_some_and(|(_, port)| !port.bytes().all(|ch| ch.is_ascii_digit()));
        let user = match word[..authority].rfind('@') {
            Some(at) => Some(at),
            None if cut_off => word.find('@'),
            None => None,
        };
        let scheme = text[..mark]
            .rsplit(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '+'))
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if let Some(at) = user {
            // `ssh://git@host` names an account, no password.
            let account =
                !word[..at].contains(':') && !["http", "https"].contains(&scheme.as_str());
            if !account {
                found.push(start..start + at);
            }
        }
        let from = user.map_or(0, |at| at + 1);
        let path_end = word[from..]
            .find(['?', '#'])
            .map_or(word.len(), |at| from + at);
        let mut hook = false;
        let mut at = start + from;
        for part in word[from..path_end].split('/') {
            let mixed = part.len() >= 16
                && part.contains(|ch: char| ch.is_ascii_digit())
                && part.contains(|ch: char| ch.is_ascii_alphabetic());
            if hook && mixed {
                found.push(at..at + part.len());
            }
            hook |= ["services", "webhooks", "webhook", "hooks", "hook"].contains(&part);
            at += part.len() + 1;
        }
        let mut at = start + path_end;
        for part in word[path_end..].split(['?', '&', ';', '#']) {
            if let Some((name, value)) = part.split_once('=')
                && names_secret_in_address(name)
                && !value.starts_with('$')
            {
                let from = at + name.len() + 1;
                found.push(from..from + value.len());
            }
            at += part.len() + 1;
        }
    }
}

/// `anna:pw@db.example` without `://` in front.
fn accounts(text: &str, found: &mut Vec<Range<usize>>) {
    const NO_USER: &[&str] = &[
        "npm",
        "jsr",
        "workspace",
        "file",
        "mailto",
        "sip",
        "sips",
        "tel",
        "xmpp",
        "acct",
        "an",
        "von",
        "to",
        "from",
        "cc",
        "bcc",
        "mail",
        "email",
        "e-mail",
    ];
    let cuts = |ch: char| ends_word(ch) || ",;()[]{}=|".contains(ch);
    let mut start = 0;
    for word in text.split(cuts) {
        let from = start;
        // Every cutting character of `cuts` that is no blank is one byte long.
        start += word.len();
        start += text[start..].chars().next().map_or(0, char::len_utf8);
        let Some(at) = word.rfind('@') else { continue };
        let Some(colon) = word[..at].find(':') else {
            continue;
        };
        let user = &word[..colon];
        let host = word[at + 1..]
            .split(['/', ':', '?', '#'])
            .next()
            .unwrap_or_default();
        let named = host == "localhost"
            || host.rsplit_once('.').is_some_and(|(before, last)| {
                !before.is_empty()
                    && last.len() >= 2
                    && last.bytes().all(|ch| ch.is_ascii_alphabetic())
            })
            || host.split('.').count() == 4
                && host.split('.').all(|part| part.parse::<u8>().is_ok());
        if named
            && !user.is_empty()
            && !user.contains(['@', '/'])
            && !word[colon..].starts_with("://")
            && !NO_USER.contains(&user.to_lowercase().as_str())
        {
            found.push(from + colon + 1..from + at);
        }
    }
}

/// The strings of `text`: where the quote stands that opens one, and the one that ends it. A quote
/// inside of the other kind counts for itself (`"… PASSWORD 'x'"`), and so does an escaped one.
#[derive(Default)]
struct Strings {
    ends: HashMap<usize, usize>,
}

fn strings(text: &str) -> Strings {
    let mut found = Strings::default();
    let mut pair = |open: usize, close: usize| {
        found.ends.insert(open, close);
    };
    let mut outer: Option<(usize, char)> = None;
    let (mut inner, mut written) = (None, None);
    let mut escaped = false;
    for (at, ch) in text.char_indices() {
        let is_escaped = escaped;
        escaped = ch == '\\' && !escaped;
        if !matches!(ch, '"' | '\'') {
            continue;
        }
        if is_escaped && !(ch == '\'' && outer.is_some_and(|(_, quote)| quote == ch)) {
            if ch == '"' {
                match written.take() {
                    Some(open) => pair(open, at - 1),
                    None => written = Some(at - 1),
                }
            }
            continue;
        }
        match outer {
            None => (outer, inner) = (Some((at, ch)), None),
            Some((open, quote)) if quote == ch => {
                pair(open, at);
                outer = None;
            }
            Some(_) => match inner.take() {
                Some(open) => pair(open, at),
                None => inner = Some(at),
            },
        }
    }
    found
}

/// How a value is written.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    /// A part of a path: it ends with the folder.
    InPath,
    /// `Authorization: Bearer …`, `Cookie: a=b; c=d`: more than one word.
    Header,
}

/// The words of the value that starts at `from`, and where it ends.
fn value_at(
    text: &str,
    from: usize,
    kind: Kind,
    strings: &Strings,
    found: &mut Vec<Range<usize>>,
) -> usize {
    let rest = &text[from..];
    // The server's own note in the place of a secret.
    if rest.starts_with("[Inhalt") {
        return from;
    }
    if let Some(list) = rest.strip_prefix('[') {
        let end = from + 1 + list.find(']').unwrap_or(0);
        return words_of(text, from + 1..end, found);
    }
    let quote = ["\\\"", "\"", "'"]
        .into_iter()
        .find(|quote| rest.starts_with(quote));
    let Some(quote) = quote else {
        let end = from
            + rest
                .find(|ch: char| {
                    ends_command_word(ch)
                        || "\"'".contains(ch)
                        || kind != Kind::Header && ",}".contains(ch)
                        || kind == Kind::InPath && ch == '/'
                })
                .unwrap_or(rest.len());
        let end = end - usize::from(text[from..end].ends_with('\\'));
        return match kind {
            Kind::Header => header(text, from, found),
            _ => one(text, from..end, found),
        };
    };
    let inside = from + quote.len();
    match strings.ends.get(&from) {
        Some(_) if kind == Kind::Header => header(text, inside, found),
        Some(end) => words_of(text, inside..*end, found),
        // `grep "token=" x`: this quote ends the pattern. What is glued to it is still the value.
        None => {
            let glued = &text[inside..];
            let long = glued
                .find(|ch: char| ends_command_word(ch) || "\"',\\".contains(ch))
                .unwrap_or(glued.len());
            one(text, inside..inside + long, found)
        }
    }
}

fn one(text: &str, value: Range<usize>, found: &mut Vec<Range<usize>>) -> usize {
    let value = one_word(text, value);
    let end = value.end;
    if !harmless(&text[value.clone()]) {
        found.push(value);
    }
    end
}

/// The words of a quoted value or a list, up to the first mark behind which a command may stand. In
/// a value of several words a path and an option stay: a command is told by them.
fn words_of(text: &str, value: Range<usize>, found: &mut Vec<Range<usize>>) -> usize {
    let mut at = value.start;
    let single = !text[value.clone()].contains(char::is_whitespace);
    while at < value.end {
        let rest = &text[at..value.end];
        let gap = rest.len()
            - rest
                .trim_start_matches(|ch: char| ch.is_whitespace() || "\"',".contains(ch))
                .len();
        // Behind the end of a line another command may start.
        if rest[..gap].contains(['\n', '\r']) {
            break;
        }
        at += gap;
        let word = &text[at..value.end];
        let list = text[..value.start].ends_with('[');
        let long = word
            .find(|ch: char| ends_command_word(ch) || list && "\"',".contains(ch))
            .unwrap_or(word.len());
        if long == 0 {
            break;
        }
        let word = &word[..long];
        if single || !(word.starts_with('-') || word.contains('/')) {
            one(text, at..at + long, found);
        }
        at += long;
        if one_word(text, at - long..at).end < at {
            break;
        }
    }
    at
}

/// The words of a header: behind the name of its scheme, and behind `;` or `,` those of more
/// cookies or parts (`a=b; c=d`), as far as they are written like that.
fn header(text: &str, from: usize, found: &mut Vec<Range<usize>>) -> usize {
    const SCHEMES: &[&str] = &[
        "bearer",
        "basic",
        "token",
        "digest",
        "negotiate",
        "apikey",
        "api-key",
        "key",
        "bot",
        "aws4-hmac-sha256",
    ];
    let word = |from: usize| {
        let rest = &text[from..];
        let long = rest
            .find(|ch: char| ends_command_word(ch) || "\"',\\".contains(ch))
            .unwrap_or(rest.len());
        from..from + long
    };
    let blanks = |from: usize| {
        let rest = &text[from..];
        from + rest.len() - rest.trim_start_matches([' ', '\t']).len()
    };
    let mut value = word(from);
    if SCHEMES.contains(&text[value.clone()].to_lowercase().as_str()) {
        value = word(blanks(value.end));
    }
    let mut end = one(text, value, found);
    while text[end..].starts_with([';', ',']) {
        let start = blanks(end + 1);
        let next = word(start);
        let Some((name, value)) = text[next.clone()].split_once('=') else {
            break;
        };
        let named = |ch: char| ch.is_ascii_alphanumeric() || "_-.".contains(ch);
        if name.is_empty() || !name.chars().all(named) || value.is_empty() {
            break;
        }
        end = one(text, start + name.len() + 1..next.end, found);
    }
    end
}

/// Whether a value says nothing secret: a variable, the path of a file, a word of JSON, or the
/// server's own note in its place.
fn harmless(value: &str) -> bool {
    value.is_empty()
        || value.starts_with('$')
        || value.starts_with("~/")
        || value.starts_with("./")
        || value.starts_with('/') && value[1..].contains('/')
        || ["true", "false", "null", "none", "undefined"].contains(&value.to_lowercase().as_str())
}

/// `Tagebuch.txt`
fn file_name(word: &str) -> bool {
    word.rsplit_once('.').is_some_and(|(name, end)| {
        !name.is_empty()
            && (2..=5).contains(&end.len())
            && end.bytes().all(|ch| ch.is_ascii_lowercase())
    })
}

/// The variables a command runs (`X=…; eval $X`, `sudo $X`, `os.system(x)`): what they hold is an
/// action and stays on the card.
fn run_variables(text: &str) -> HashSet<&str> {
    const RUNNERS: &[&str] = &[
        "sudo", "env", "nohup", "exec", "command", "time", "eval", "bash", "sh", "zsh", "dash",
        "ksh", "fish", "source", ".", "xargs", "nice", "builtin", "then", "do", "else", "if",
        "while", "until", "!",
    ];
    const CALLS: &[&str] = &[
        "system",
        "exec",
        "eval",
        "popen",
        "run",
        "call",
        "check_output",
        "check_call",
        "spawn",
        "execsync",
        "spawnsync",
        "getoutput",
    ];
    const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];
    let mut found = HashSet::new();
    let mut all = Vec::new();
    // Whether only programs that run another one stand before this word.
    let (mut head, mut called, mut mark, mut piped) = (true, false, ' ', false);
    let mut at = 0;
    for word in text.split(ends_command_word) {
        let bare = word.trim_matches(['"', '\'', '\\', ',', ']', '[']);
        let name = bare
            .strip_prefix('$')
            .map(|name| name.trim_start_matches('{'))
            .or(called.then_some(bare));
        let shell = SHELLS.contains(&bare.rsplit('/').next().unwrap_or(bare));
        piped |= mark == '|' && shell;
        if let Some(name) = name {
            let long = name
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(name.len());
            if head || called {
                found.insert(&name[..long]);
            }
            all.push(&name[..long]);
        } else if !bare.is_empty() {
            head &= RUNNERS.contains(&bare) || shell || bare.starts_with('-') || bare.contains('=');
        }
        at += word.len();
        let next = text[at..].chars().next().unwrap_or(' ');
        at += next.len_utf8();
        if next == '\n' || !next.is_whitespace() {
            let call = bare.rsplit('.').next().unwrap_or(bare).to_ascii_lowercase();
            (head, called) = (true, next == '(' && CALLS.contains(&call.as_str()));
            mark = next;
        } else if !bare.is_empty() {
            mark = ' ';
        }
    }
    if piped {
        found.extend(all);
    }
    found
}

/// `password=…`, `"api_key": "…"`, `Authorization: Bearer …`, `TOKEN = '…'`.
fn named_values(text: &str, found: &mut Vec<Range<usize>>) {
    let part = |ch: char| ch.is_alphanumeric() || "_-.".contains(ch);
    let strings = strings(text);
    let runs = run_variables(text);
    let mut done = 0;
    for (at, mark) in text.match_indices(['=', ':']) {
        if at < done {
            continue;
        }
        let after = &text[at + 1..];
        if after.starts_with(['=', '~']) || text[..at].ends_with(['=', '!', '<', '>']) {
            continue;
        }
        let before = text[..at].trim_end_matches([' ', '\t']);
        let spaced = before.len() < at;
        let before = before
            .strip_suffix("\\\"")
            .or_else(|| before.strip_suffix(['"', '\'', '`']))
            .unwrap_or(before);
        let from = before
            .char_indices()
            .rev()
            .take_while(|(_, ch)| part(*ch))
            .last()
            .map_or(before.len(), |(at, _)| at);
        let name = &before[from..];
        let secret = names_secret(name)
            || mark == "=" && ["pass", "pw"].contains(&name.to_lowercase().as_str());
        if !secret || runs.contains(name) {
            continue;
        }
        // `TOKEN= rm x` runs `rm`: only `TOKEN = x` has its value behind a blank.
        let gap = if mark == ":" || spaced {
            after.len() - after.trim_start_matches([' ', '\t', '=']).len()
        } else {
            0
        };
        // `grep token: Tagebuch.txt`
        let next = after[gap..].split(ends_command_word).next().unwrap_or("");
        if gap > 0 && file_name(next) {
            continue;
        }
        let lower = name.to_lowercase();
        let header = mark == ":" && (lower.ends_with("authorization") || lower.ends_with("cookie"));
        let kind = if header {
            Kind::Header
        } else if before[..from].ends_with('/') {
            Kind::InPath
        } else {
            Kind::Plain
        };
        done = value_at(text, at + 1 + gap, kind, &strings, found);
    }
}

/// Whether the word behind this option is a secret: `--token x`, not `--show-token x`.
fn takes_secret(option: &str) -> bool {
    option.strip_prefix("--").is_some_and(|name| {
        let start = name.split(['-', '_']).next().unwrap_or_default();
        !name.contains('=')
            && names_secret(name)
            && ![
                "no", "show", "with", "without", "skip", "use", "allow", "insecure", "reset",
                "rotate", "enable", "disable", "require", "print", "reveal", "ask", "prompt",
                "delete", "revoke", "list",
            ]
            .contains(&start)
    })
}

/// `--token …`, `PASSWORD '…'`, `curl -u anna:…`, `sshpass -p …`, `mysql -p…`, `docker login -p …`,
/// "das Passwort ist …".
fn options(text: &str, found: &mut Vec<Range<usize>>) {
    let strings = strings(text);
    let (mut fetches, mut asks, mut tool) = (false, "", "");
    let (mut previous, mut earlier) = ("", "");
    let mut at = 0;
    for word in text.split(char::is_whitespace) {
        let from = at;
        at += word.len();
        let next = text[at..].chars().next();
        at += next.map_or(0, char::len_utf8);
        let ends_line = next.is_some_and(|ch| ch == '\n' || ch == '\r');
        if word.is_empty() || word == "\\" {
            // A line that goes on behind a backslash.
            if word.is_empty() && ends_line {
                (fetches, asks, tool, previous, earlier) = (false, "", "", "", "");
            }
            continue;
        }
        let said = |word: &str| word.trim_matches(['"', '\'']).to_lowercase();
        let sql = ["password", "passwort", "by"].contains(&previous.to_lowercase().as_str())
            && word.starts_with(['\'', '"']);
        let prose = ["ist", "is", "lautet"].contains(&previous)
            && ["passwort", "password", "kennwort", "pin", "token", "secret"]
                .contains(&said(earlier).as_str());
        let named = takes_secret(previous) || prose;
        let flagged = ["sshpass", "login"].contains(&asks) && previous == "-p";
        if (named || flagged) && !word.starts_with('-') || sql {
            value_at(text, from, Kind::Plain, &strings, found);
            if flagged {
                asks = "";
            }
        } else if !asks.is_empty() && word.starts_with("-p") && word.len() > 2 {
            let glued = 2 + usize::from(word[2..].starts_with('='));
            value_at(text, from + glued, Kind::Plain, &strings, found);
        }
        let account = if fetches
            && ["-u", "--user", "-U", "--proxy-user", "-a", "--auth"].contains(&previous)
        {
            Some(from)
        } else {
            (fetches && word.starts_with("-u") && word.contains(':')).then_some(from + 2)
        };
        if let Some(from) = account
            && let Some(colon) = text[from..at].find(':')
        {
            let value = from + colon + 1;
            let end = text[value..at]
                .find(['"', '\''])
                .map_or(from.max(value + text[value..at].trim_end().len()), |end| {
                    value + end
                });
            one(text, value..end, found);
        }
        // Only what stands behind the last mark of the word is still the same command.
        let last = word.rsplit(ends_command_word).next().unwrap_or(word);
        if last.len() < word.len() {
            (fetches, asks, tool, previous, earlier) = (false, "", "", "", "");
        }
        let bare = last.trim_matches(['"', '\'']);
        match bare.rsplit('/').next().unwrap_or(bare) {
            "curl" | "wget" | "http" | "https" | "xh" => fetches = true,
            "sshpass" => asks = "sshpass",
            "mysql" | "mysqldump" | "mysqladmin" | "mariadb" | "mariadb-dump" => asks = "mysql",
            "docker" | "podman" | "nerdctl" | "buildah" | "skopeo" | "helm" | "oras" | "az" => {
                tool = "registry";
            }
            "login" if tool == "registry" => asks = "login",
            _ => {}
        }
        if !last.is_empty() {
            (earlier, previous) = (previous, last);
        }
        if ends_line {
            (fetches, asks, tool, previous, earlier) = (false, "", "", "", "");
        }
    }
}

/// Keys that are known by how they look, wherever they stand.
fn known_forms(text: &str, found: &mut Vec<Range<usize>>) {
    const STARTS: &[(&str, usize)] = &[
        ("sk-", 16),
        ("sk_live_", 10),
        ("sk_test_", 10),
        ("rk_live_", 10),
        ("ghp_", 16),
        ("gho_", 16),
        ("ghs_", 16),
        ("ghu_", 16),
        ("ghr_", 16),
        ("github_pat_", 16),
        ("glpat-", 16),
        ("xoxa-", 10),
        ("xoxb-", 10),
        ("xoxp-", 10),
        ("xoxr-", 10),
        ("xoxs-", 10),
        ("AKIA", 16),
        ("ASIA", 16),
        ("AIza", 30),
        ("AQ.", 30),
        ("ya29.", 16),
        ("eyJ", 30),
        ("npm_", 30),
        ("hf_", 30),
        ("shpat_", 16),
        ("SG.", 30),
    ];
    let inside = |ch: char| ch.is_ascii_alphanumeric() || "_-.".contains(ch);
    let mut at = 0;
    for word in text.split(|ch| !inside(ch)) {
        let from = at;
        at += word.len();
        let next = text[at..].chars().next();
        at += next.map_or(0, char::len_utf8);
        let known = STARTS.iter().any(|(start, long)| {
            word.strip_prefix(start)
                .is_some_and(|rest| rest.trim_end_matches('.').len() >= *long)
        });
        if known {
            found.push(from..from + word.trim_end_matches('.').len());
        }
        // The key of a Telegram bot: `123456789:AA…`.
        let digits = word.len() - word.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
        if next == Some(':') && digits >= 6 {
            let key = &text[at..];
            let key = &key[..key.find(|ch| !inside(ch)).unwrap_or(key.len())];
            if key.len() >= 30 && key.contains(|ch: char| ch.is_ascii_alphabetic()) {
                found.push(at..at + key.len());
            }
        }
    }
    for (at, _) in text.match_indices("-----BEGIN ") {
        const END: &str = "PRIVATE KEY-----";
        if let Some(label) = start_of(&text[at..], 60).find(END) {
            key_lines(text, at + label + END.len(), found);
        }
    }
    for scheme in ["Bearer", "bearer", "Basic", "basic"] {
        for tail in word_tails(text, scheme) {
            let value = tail.trim_start_matches(' ');
            let long = value
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || "._~+/=-".contains(ch)))
                .unwrap_or(value.len());
            if value.len() < tail.len() && long >= 16 && !harmless(&value[..long]) {
                let from = text.len() - value.len();
                found.push(from..from + long);
            }
        }
    }
}

/// The lines of `text` with where each starts, without the end of the line.
fn lines_at(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive('\n').scan(0, |next, line| {
        let at = *next;
        *next += line.len();
        Some((at, line.trim_end_matches(['\n', '\r'])))
    })
}

/// `machine x login anna password …` of a `.netrc`, on one line or over several. The password
/// stands on the line of its word: what follows on the next one stays.
fn netrc(text: &str, found: &mut Vec<Range<usize>>) {
    let (mut machine, mut login) = (false, false);
    for (from, line) in lines_at(text) {
        let mut words = line.split_ascii_whitespace();
        while let Some(word) = words.next() {
            machine |= word == "machine" || word == "default";
            login |= machine && word == "login";
            if login && word == "password" {
                let Some(value) = words.next() else { break };
                let at = from + (value.as_ptr() as usize - line.as_ptr() as usize);
                one(text, at..at + value.len(), found);
            }
        }
    }
}

/// `host:5432:database:user:password` of a `.pgpass`: a whole line without a blank.
fn pgpass(text: &str, found: &mut Vec<Range<usize>>) {
    for (from, line) in lines_at(text) {
        if line.contains(char::is_whitespace) || line.starts_with('#') {
            continue;
        }
        // A colon in a field is written `\:`.
        let mut escaped = false;
        let colons: Vec<usize> = line
            .char_indices()
            .filter(|&(_, ch)| {
                let colon = ch == ':' && !escaped;
                escaped = ch == '\\' && !escaped;
                colon
            })
            .map(|(at, _)| at)
            .take(5)
            .collect();
        let [first, second, _, last] = colons[..] else {
            continue;
        };
        let port = &line[first + 1..second];
        let port = port == "*" || port.parse::<u16>().is_ok();
        if port && first > 0 {
            one(text, from + last + 1..from + line.len(), found);
        }
    }
}

/// The column of passwords of a table (CSV): its names stand in the first line of the text.
fn table(text: &str, found: &mut Vec<Range<usize>>) {
    let mut lines = lines_at(text);
    let Some((_, head)) = lines.next() else {
        return;
    };
    let Some(mark) = [';', ',', '\t']
        .into_iter()
        .find(|mark| head.contains(*mark))
    else {
        return;
    };
    let name = |ch: char| ch.is_alphanumeric() || "_-.\"".contains(ch) || ch == mark;
    if !head.chars().all(name) {
        return;
    }
    let names: Vec<&str> = head
        .split(mark)
        .map(|name| name.trim_matches('"'))
        .collect();
    let secret: Vec<bool> = names.iter().map(|name| names_secret(name)).collect();
    if !secret.contains(&true) {
        return;
    }
    for (from, line) in lines {
        // The cells: a mark inside of quotes is part of one.
        let mut quoted = false;
        let mut start = 0;
        let mut cells = Vec::with_capacity(names.len());
        for (at, ch) in line.char_indices() {
            quoted ^= ch == '"';
            if ch == mark && !quoted {
                cells.push(start..at);
                start = at + 1;
            }
        }
        cells.push(start..line.len());
        if cells.len() != names.len() {
            return;
        }
        for (cell, _) in cells.iter().zip(&secret).filter(|(_, secret)| **secret) {
            let value = line[cell.clone()].trim_matches('"');
            // A cell of several words may be a command: it stays.
            if !value.contains(char::is_whitespace) && !harmless(value) {
                let at = from + (value.as_ptr() as usize - line.as_ptr() as usize);
                found.push(at..at + value.len());
            }
        }
    }
}

/// `<password>…</password>`: a tag whose name is one of a secret, closed on the same line.
fn elements(text: &str, found: &mut Vec<Range<usize>>) {
    for (at, _) in text.match_indices('<') {
        let rest = &text[at + 1..];
        let long = rest
            .find(|ch: char| !(ch.is_alphanumeric() || "_-.:".contains(ch)))
            .unwrap_or(rest.len());
        let name = &rest[..long];
        if name.is_empty() || !names_secret(name) {
            continue;
        }
        let Some(open) = rest[long..]
            .find(['<', '>', '\n'])
            .filter(|end| rest[long + end..].starts_with('>'))
        else {
            continue;
        };
        let value = at + 1 + long + open + 1;
        let Some(end) = text[value..]
            .find(['<', '\n'])
            .map(|end| value + end)
            .filter(|end| {
                text[*end..]
                    .strip_prefix("</")
                    .is_some_and(|close| close.starts_with(name))
            })
        else {
            continue;
        };
        words_of(text, value..end, found);
    }
}

/// The lines of a private key, as far as they look like some: what stands behind it stays.
fn key_lines(text: &str, mut at: usize, found: &mut Vec<Range<usize>>) {
    let behind = |mut at: usize| loop {
        let rest = &text[at..];
        let next = rest
            .strip_prefix("\\n")
            .or_else(|| rest.strip_prefix("\\r"))
            .unwrap_or_else(|| rest.trim_start());
        if next.len() == rest.len() {
            return at;
        }
        at += rest.len() - next.len();
    };
    loop {
        at = behind(at);
        let rest = &text[at..];
        if rest.starts_with("Proc-Type:") || rest.starts_with("DEK-Info:") {
            let line = start_of(rest, 100);
            at += line
                .find('\n')
                .or_else(|| line.find("\\n"))
                .unwrap_or(line.len());
            continue;
        }
        let long = rest
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || "+/=".contains(ch)))
            .unwrap_or(rest.len());
        let word = &rest[..long];
        let path = word.starts_with('/') && word.split('/').all(|part| part.len() < 20);
        let last = long > 0
            && long <= 76
            && start_of(&text[behind(at + long)..], 9).starts_with("-----END ");
        if !(long >= 40 && !path || last) {
            return;
        }
        found.push(at..at + long);
        at += long;
    }
}
