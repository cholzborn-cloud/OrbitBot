use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ascii_word, ask, contains_any,
    has_word, word_tails,
};

/// `B=/usr/local/bin/botctl; $B mac run …`: puts a program name that is written out at the very
/// start of the command where `$B` stands as a command. Only when nothing else can set the
/// variable; in any doubt the text stays as it is and the old rules ask.
pub(super) fn resolve_names(command: &str) -> String {
    const SETTERS: [&str; 22] = [
        "eval",
        "source",
        "export",
        "declare",
        "typeset",
        "read",
        "local",
        "printf",
        "mapfile",
        "readarray",
        "getopts",
        "alias",
        "trap",
        "let",
        "unset",
        "function",
        "set",
        "coproc",
        "exec",
        "for",
        "select",
        "wait",
    ];
    // Whole shell words: the `local` in `/usr/local/bin` sets nothing.
    let words = || command.split(|c: char| c.is_whitespace() || ";|&(){}\"'\\".contains(c));
    if command.contains(['#', '`'])
        || ["<<", "()", "((", " . ", ";.", "\n."]
            .iter()
            .any(|s| command.contains(s))
        || words().any(|word| SETTERS.contains(&word))
    {
        return command.into();
    }
    let plain = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c))
    };
    let mut names: Vec<(&str, &str)> = Vec::new();
    let mut rest = command;
    while let Some(end) = rest.find([';', '\n']) {
        let part = rest[..end].trim();
        if let Some((name, value)) = part.split_once('=')
            && assignment(part)
            && plain(value)
        {
            names.push((name, value));
        } else if !part.is_empty() && !part.strip_prefix("cd ").is_some_and(plain) {
            break;
        }
        rest = &rest[end + 1..];
    }
    // Assigned once, and never through `${NAME:=…}`. Every other way to set it is in `SETTERS`.
    names.retain(|(name, _)| {
        let assigned = |sign: &str| {
            let text = format!("{name}{sign}");
            command
                .match_indices(&text)
                .filter(|(at, _)| !command[..*at].chars().last().is_some_and(ascii_word))
                .count()
        };
        assigned("=") == 1 && assigned("+=") == 0 && assigned(":") == 0 && assigned("[") == 0
    });
    let mut out = command.to_string();
    for (name, value) in names {
        for written in [
            format!("${name}"),
            format!("\"${name}\""),
            format!("${{{name}}}"),
        ] {
            let mut from = 0;
            while let Some(at) = out[from..].find(&written).map(|at| at + from) {
                let before = out[..at].trim_end_matches([' ', '\t']);
                let start = before.is_empty() || before.ends_with([';', '\n', '|', '&', '(']);
                let after = out[at + written.len()..].chars().next();
                let quotes = out[..at].matches(['"', '\'']).count().is_multiple_of(2);
                if start && quotes && after.is_none_or(char::is_whitespace) {
                    out.replace_range(at..at + written.len(), value);
                    from = at + value.len();
                } else {
                    from = at + written.len();
                }
            }
        }
    }
    out
}

/// Where a shell command runs, which decides what it may delete without asking.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// The Orbi's own Docker container: every file in it is the Orbi's own (maintainer, 2026-12-03:
    /// "eigene sachen darf er löschen"). Only deleting elsewhere (ssh, GitHub, a service) asks.
    Own,
    /// The computer of a local or SSH setup: below `/tmp` and discarding changes in Git are free.
    Shared,
    /// The Mac and hosts reached by `ssh`: the user's real files.
    Away,
}

impl Place {
    fn may_delete(self, path: &str) -> bool {
        self == Place::Own || self == Place::Shared && free_to_delete(path)
    }
}

/// The work one classification may do. A command that needs more (a wrapper inside a wrapper
/// inside a wrapper, a script inside a script …) is too long or too deep to be sure of, and asks.
#[derive(Clone, Copy)]
struct Work {
    steps: usize,
    depth: usize,
    nest: usize,
    mac: usize,
    over: bool,
}

const NO_WORK: Work = Work {
    steps: 0,
    depth: 0,
    nest: 0,
    mac: 0,
    over: false,
};
const MAX_STEPS: usize = 60_000;
const MAX_DEPTH: usize = 40;
const MAX_MAC_DEPTH: usize = 6;
/// A command longer than this (bytes) is not read.
pub(super) const MAX_INPUT: usize = 32 * 1024;

thread_local! {
    static WORK: std::cell::Cell<Work> = const { std::cell::Cell::new(NO_WORK) };
}

/// One classification, however many nested calls it makes: the outermost one starts the budget.
pub(super) struct Session;

impl Session {
    pub(super) fn start() -> Self {
        WORK.with(|work| {
            let mut state = work.get();
            if state.nest == 0 {
                state = NO_WORK;
            }
            state.nest += 1;
            work.set(state);
        });
        Session
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        WORK.with(|work| {
            let mut state = work.get();
            state.nest = state.nest.saturating_sub(1);
            work.set(state);
        });
    }
}

/// Counts `units` of work; false once the budget is used up (and from then on).
pub(super) fn spend(units: usize) -> bool {
    WORK.with(|work| {
        let mut state = work.get();
        state.steps = state.steps.saturating_add(units);
        if state.steps > MAX_STEPS {
            state.over = true;
        }
        work.set(state);
        !state.over
    })
}

/// Whether the budget of this classification is used up.
pub(super) fn over() -> bool {
    WORK.with(|work| work.get().over)
}

/// One level deeper (a command inside a wrapper, a script inside a script).
struct Hop;

fn hop() -> Option<Hop> {
    WORK.with(|work| {
        let mut state = work.get();
        state.depth += 1;
        if state.depth > MAX_DEPTH {
            state.over = true;
        }
        work.set(state);
        (!state.over).then_some(Hop)
    })
    .or_else(|| {
        WORK.with(|work| {
            let mut state = work.get();
            state.depth = state.depth.saturating_sub(1);
            work.set(state);
        });
        None
    })
}

impl Drop for Hop {
    fn drop(&mut self) {
        WORK.with(|work| {
            let mut state = work.get();
            state.depth = state.depth.saturating_sub(1);
            work.set(state);
        });
    }
}

/// A Mac command inside a script inside a Mac command (`osascript … do shell script`).
pub(super) struct MacHop;

pub(super) fn mac_hop() -> Option<MacHop> {
    WORK.with(|work| {
        let mut state = work.get();
        state.mac += 1;
        if state.mac > MAX_MAC_DEPTH {
            state.over = true;
        }
        work.set(state);
        (!state.over).then_some(MacHop)
    })
    .or_else(|| {
        WORK.with(|work| {
            let mut state = work.get();
            state.mac = state.mac.saturating_sub(1);
            work.set(state);
        });
        None
    })
}

impl Drop for MacHop {
    fn drop(&mut self) {
        WORK.with(|work| {
            let mut state = work.get();
            state.mac = state.mac.saturating_sub(1);
            work.set(state);
        });
    }
}

/// The kind of the card for a command that cannot be read. No earlier card, no quote and no rule
/// ever covers it.
pub(super) const UNCLEAR_KIND: &str = "bash:unklar";

/// The card for a command that is too long or too deep to be read: it asks like a deletion, and
/// only the command itself names it.
pub(super) fn unclear(command: &str) -> Risk {
    let shown = super::clip(command.trim(), 100, 99, "…");
    ask(
        Delete,
        UNCLEAR_KIND,
        format!("Zu lang oder zu verschachtelt, um sicher zu sein: {shown}"),
        None,
        vec![ActionPart::new(
            Delete,
            vec![vec![super::clip(command.trim(), 160, 159, "…")]],
        )],
    )
}

pub fn classify_bash(command: &str) -> Risk {
    classify_bash_in(command, Place::Shared)
}

pub(super) fn classify_bash_in(command: &str, place: Place) -> Risk {
    let _session = Session::start();
    if command.len() > MAX_INPUT {
        return unclear(command);
    }
    let stripped = strip_data_heredocs(command);
    let command = stripped.as_str();
    // A link made in the same command can lead anywhere: below `/tmp` is then no safe place.
    let place = if place == Place::Shared && makes_symlink(command) {
        Place::Away
    } else {
        place
    };
    let mut hits = classify_command(command, 0, place);
    hits.extend(script_hits(command, 0, place));
    if over() {
        return unclear(command);
    }
    if super::browser::buys_whole(command)
        && !hits.iter().any(|hit| hit.kind == Some("browser_buy"))
    {
        let mut hit = Hit::new(Money, command);
        hit.kind = Some("browser_buy");
        hits.push(hit);
        hits.sort_by_key(|hit| hit.part.reason != Money);
    }
    // Fail safe for quoting the reader may get wrong (an apostrophe in a heredoc body or a
    // comment, a quote spanning lines): every line of a multi-line command is judged on its own
    // as well. Heredoc bodies it could fold safely are left out; at worst this asks once more.
    if command.contains('\n') {
        let mut whole = String::new();
        // Whether the line before ended in a real `\` continuation, or in a broken one.
        let mut joins = false;
        let mut after_break = false;
        // Split by hand: `lines()` would drop the CR of `\`+CR, which is no continuation.
        for raw in fold_heredocs(command).split('\n') {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            // `ffmpeg … \⏎ -f mp4 out.mp4`: flags on the next line belong to the command before.
            if joins && line.trim_start().starts_with('-') {
                whole.pop();
                whole.push_str(line);
            } else {
                whole = line.to_string();
            }
            // The option words after a broken continuation are no command (see `segments`);
            // whatever follows them on the line (`; rm x`, `$(rm x)`) is still judged.
            if after_break && stray_options(&whole) {
                hits.extend(classify_command(&format!("true {whole}"), 0, place));
            } else {
                hits.extend(classify_command(&whole, 0, place));
            }
            joins = odd_backslashes(raw);
            after_break = broken_line(raw);
        }
    }
    // A finding that names no path still names something: the command. A sentence of the user
    // covers it only when it says that (a keyword like "lösch" in the message does not).
    for hit in &mut hits {
        if hit.part.targets.is_empty()
            && matches!(hit.part.reason, Delete | Publish | Message)
            && hit.kind.is_none()
        {
            hit.part.targets = vec![command_spellings(&hit.subject)];
        }
    }
    sort_hits(&mut hits);
    let Some(hit) = hits.first() else {
        return Risk::Free;
    };
    let reason = hit.part.reason;
    let label = match reason {
        Money => "Gibt Geld aus",
        Publish => "Veröffentlicht öffentlich im Netz",
        Message => "Schickt Daten nach außen an",
        Delete => "Löscht endgültig",
        Credentials => "Liest Zugangsdaten",
        System => "Greift ins System ein",
        Permanent => "Ändert etwas dauerhaft",
        Calendar => "Liest deinen Kalender",
        Private => "Liest private Daten",
    };
    let subject = card_subject(&hits, command);
    let own_kind = hits
        .iter()
        .find(|hit| hit.part.reason == reason && hit.kind.is_some())
        .and_then(|hit| hit.kind);
    let label = if own_kind.is_some() {
        super::browser::REFUSAL
    } else {
        label
    };
    // The line-wise pass may have used up the budget too.
    if over() {
        return unclear(command);
    }
    let private = if hit.private { PRIVATE_MARK } else { "" };
    // The card text is short: what does not fit stays readable in the details.
    let detail = (command.chars().count() > 100).then(|| command.trim().to_string());
    ask(
        reason,
        own_kind.map_or_else(
            || format!("bash:{}{private}", reason.as_str()),
            str::to_string,
        ),
        format!("{label}: {}", subject.trim()),
        detail,
        hits.into_iter().map(|hit| hit.part).collect(),
    )
}

/// What the card says it does: every asking part, each shortened so that none is cut off by
/// the ones before it.
fn card_subject(hits: &[Hit], command: &str) -> String {
    let mut subjects: Vec<&str> = Vec::new();
    for hit in hits.iter().filter(|hit| hit.part.reason.asks_by_default()) {
        let subject = hit.subject.trim();
        if !subject.is_empty() && !subjects.contains(&subject) {
            subjects.push(subject);
        }
    }
    let Some(top) = hits.first() else {
        return command.into();
    };
    if !top.part.reason.asks_by_default() || subjects.is_empty() {
        return command.into();
    }
    if let [only] = subjects.as_slice() {
        return (*only).into();
    }
    let shown = subjects.len().min(5);
    let each = (100 / shown).max(14);
    let mut text = subjects[..shown]
        .iter()
        .map(|subject| super::clip(subject, each, each - 1, "…"))
        .collect::<Vec<_>>()
        .join(" · ");
    if subjects.len() > shown {
        text.push_str(&format!(" · … und {} weitere", subjects.len() - shown));
    }
    text
}

/// What a sentence must say to name a command that names no path: the command itself, or its
/// first words (`npm unpublish`, `git push --force`).
pub(super) fn command_spellings(segment: &str) -> Vec<String> {
    let segment = strip_keywords(segment);
    let tokens = tokenize(segment);
    let words: Vec<&str> = tokens
        .iter()
        .map(String::as_str)
        .skip_while(|token| assignment(token))
        .collect();
    let mut spellings = vec![segment.trim().to_string()];
    // The tool words together with what they act on (`npm unpublish left-pad`, `gh release
    // delete v1.2`): the tool words alone never name a target.
    let operands: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !word.starts_with('-'))
        .collect();
    if operands.len() >= 3 {
        spellings.push(
            operands
                .iter()
                .take(4)
                .copied()
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    if operands.len() >= 4
        && operands[1] == "push"
        && words
            .iter()
            .any(|word| ["--force", "-f", "--force-with-lease", "--mirror"].contains(word))
    {
        let target = operands[2..].join(" ");
        spellings.push(format!("force push {target}"));
        spellings.push(format!("force-push {target}"));
    }
    spellings.dedup();
    spellings
}

/// Whether the command makes a symbolic link (`ln -s`, `os.symlink`, `fs.symlinkSync`).
fn makes_symlink(command: &str) -> bool {
    command.contains("symlink")
        || segments(command).iter().any(|segment| {
            let tokens = tokenize(strip_keywords(segment));
            tokens
                .iter()
                .position(|token| token.rsplit('/').next() == Some("ln"))
                .is_some_and(|at| {
                    tokens[at + 1..].iter().any(|flag| {
                        flag == "--symbolic"
                            || flag
                                .strip_prefix('-')
                                .is_some_and(|group| !group.starts_with('-') && group.contains('s'))
                    })
                })
        })
}

/// The command split at `;`, `&`, `|` and line breaks outside quotes, each part with whether a
/// pipe feeds it.
pub(super) fn piped_segments(command: &str) -> Vec<(String, bool)> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut piped = false;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('"') if ch == '\\' => {
                current.push(ch);
                current.extend(chars.next());
                continue;
            }
            Some(_) => {}
            None if ch == '\\' => {
                current.push(ch);
                current.extend(chars.next());
                continue;
            }
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            None if matches!(ch, ';' | '&' | '|' | '\n') => {
                segments.push((std::mem::take(&mut current), piped));
                piped = ch == '|';
                continue;
            }
            None => {}
        }
        current.push(ch);
    }
    segments.push((current, piped));
    segments
}

/// The bodies of the here-documents in a command, in order of their operators.
fn heredoc_bodies_of(command: &str) -> Vec<String> {
    let mut bodies = Vec::new();
    let mut lines = command.lines();
    while let Some(line) = lines.next() {
        let mut pending: Vec<(String, bool)> = Vec::new();
        let mut rest = line;
        while let Some(at) = rest.find("<<") {
            rest = &rest[at + 2..];
            if rest.starts_with('<') {
                rest = &rest[1..];
                continue;
            }
            let dash = rest.starts_with('-');
            let word: String = rest
                .trim_start_matches('-')
                .trim_start()
                .trim_start_matches(['\'', '"'])
                .chars()
                .take_while(|ch| ascii_word(*ch) || *ch == '.')
                .collect();
            if !word.is_empty() {
                pending.push((word, dash));
            }
        }
        for (word, dash) in pending {
            let mut body = String::new();
            for line in lines.by_ref() {
                let compared = if dash {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if compared == word {
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
            bodies.push(body);
        }
    }
    bodies
}

/// The shell strings of a script language call: `os.system("rm -rf x")`,
/// `subprocess.run(["rm", "-rf", x])`, `child_process.execSync("…")`, `system("…")`.
fn embedded_commands(command: &str) -> Vec<String> {
    const CALLS: &[&str] = &[
        "os.system(",
        "os.popen(",
        "subprocess.run(",
        "subprocess.call(",
        "subprocess.Popen(",
        "subprocess.check_call(",
        "subprocess.check_output(",
        "execSync(",
        "execFileSync(",
        "spawnSync(",
        "spawn(",
        "exec(",
        "system(",
        "popen(",
    ];
    let mut found = Vec::new();
    for call in CALLS {
        for (at, _) in command.match_indices(call) {
            if command[..at]
                .chars()
                .next_back()
                .is_some_and(|ch| ascii_word(ch) && ch != '.')
            {
                continue;
            }
            if !spend(command.len() / 64 + 1) {
                return found;
            }
            let mut strings = Vec::new();
            let mut chars = command[at + call.len()..].chars();
            let mut depth = 1;
            while let Some(ch) = chars.next() {
                match ch {
                    '"' | '\'' => {
                        let mut text = String::new();
                        while let Some(inner) = chars.next() {
                            if inner == '\\' {
                                text.extend(chars.next());
                            } else if inner == ch {
                                break;
                            } else {
                                text.push(inner);
                            }
                        }
                        strings.push(text);
                    }
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if !strings.is_empty() {
                found.push(strings.join(" "));
            }
        }
    }
    found
}

/// Whether a database client is told to drop, delete or truncate.
fn sql_deletes(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["drop", "truncate"]
        .iter()
        .any(|word| has_word(&lower, word))
        || word_tails(&lower, "delete").any(|tail| tail.trim_start().starts_with("from"))
}

/// Commands that take a here-document as plain data, not as a script.
const DATA_SINKS: &[&str] = &[
    "cat", "tee", "botctl", "gh", "git", "curl", "wget", "kubectl", "base64", "sort", "uniq", "wc",
    "head", "tail", "tr", "cut", "jq", "yq", "grep", "rg", "awk", "sed", "mail", "mailx",
    "sendmail", "msmtp", "column", "fold", "fmt", "xxd", "tac", "rev", "diff", "cmp", "patch",
];

/// Programs that run the code they are given as text.
fn interpreter(name: &str) -> bool {
    name.starts_with("python")
        || matches!(
            name,
            "node"
                | "nodejs"
                | "deno"
                | "bun"
                | "ruby"
                | "perl"
                | "php"
                | "lua"
                | "Rscript"
                | "julia"
        )
}

/// Programs that fetch from the network and print it: piped into a shell they run unknown code.
fn fetcher(name: &str) -> bool {
    matches!(
        name,
        "curl" | "wget" | "fetch" | "http" | "https" | "xh" | "nc" | "ncat"
    )
}

/// The here-document operators of a line: where each starts and ends, its delimiter, and whether
/// the delimiter is quoted (then the body expands nothing). `None` when one is written in a way
/// that is not plain (`<<"E"F"`, `<<$x`).
/// Start, end, delimiter, `<<-` and quoted delimiter of a here-document operator.
type HeredocOperator = (usize, usize, String, bool, bool);

fn heredoc_operators(line: &str) -> Option<Vec<HeredocOperator>> {
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = line[at..].find("<<").map(|offset| offset + at) {
        let mut end = start + 2;
        if bytes.get(end) == Some(&b'<') {
            at = end + 1;
            continue;
        }
        let dash = bytes.get(end) == Some(&b'-');
        end += usize::from(dash);
        while matches!(bytes.get(end), Some(b' ' | b'\t')) {
            end += 1;
        }
        let quote = bytes
            .get(end)
            .copied()
            .filter(|byte| matches!(byte, b'\'' | b'"'));
        end += usize::from(quote.is_some());
        let word_start = end;
        while bytes
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
        {
            end += 1;
        }
        let word = line[word_start..end].to_string();
        if let Some(quote) = quote {
            if bytes.get(end) != Some(&quote) {
                return None;
            }
            end += 1;
        }
        if word.is_empty()
            || bytes
                .get(end)
                .is_some_and(|byte| !b" \t;|&<>()".contains(byte))
        {
            return None;
        }
        found.push((start, end, word, dash, quote.is_some()));
        at = end;
    }
    Some(found)
}

/// The command without the here-documents that are only data: text for `cat`, `tee`, `botctl`,
/// `gh`, `git` … is no script, whatever backticks or `${` it holds. A here-document that is piped
/// on, or fed to a shell, `ssh` or an interpreter, stays where it is; so does one whose text an
/// unquoted delimiter would let the shell expand (`$(…)`, backticks), and one without its end.
pub(super) fn strip_data_heredocs(command: &str) -> String {
    if !command.contains("<<") || command.len() > MAX_INPUT {
        return command.to_string();
    }
    let mut out: Vec<String> = Vec::new();
    let mut lines = command.split('\n');
    while let Some(line) = lines.next() {
        let Some(operators) = heredoc_operators(line).filter(|found| !found.is_empty()) else {
            out.push(line.to_string());
            continue;
        };
        let start = operators[0].0;
        let before = &line[..start];
        let after = &line[operators.last().map_or(start, |last| last.1)..];
        let head = piped_segments(before)
            .pop()
            .map(|(segment, _)| tokenize(strip_keywords(&segment)))
            .and_then(|tokens| {
                super::macrun::strip_wrappers(&tokens)
                    .words
                    .first()
                    .map(|head| head.rsplit('/').next().unwrap_or(head).to_string())
            });
        let sink = head.is_some_and(|head| DATA_SINKS.contains(&head.as_str()))
            && !after.contains(['|', '`', '(', '"', '\''])
            && !before.contains(['`', '|', '('])
            && !before.contains("$(");
        if !sink {
            out.push(line.to_string());
            continue;
        }
        // Read each body up to its delimiter line; one that has none stays as it is.
        let mut bodies: Vec<Vec<&str>> = Vec::new();
        let mut complete = true;
        for (_, _, word, dash, quoted) in &operators {
            let mut body = Vec::new();
            let mut ended = false;
            for text in lines.by_ref() {
                body.push(text);
                let compared = if *dash {
                    text.trim_start_matches('\t')
                } else {
                    text
                };
                if compared == word {
                    ended = true;
                    break;
                }
            }
            // An unquoted delimiter lets the shell run `$(…)` and backticks in the text.
            let expands = !*quoted
                && body
                    .iter()
                    .take(body.len().saturating_sub(1))
                    .any(|text| text.contains("$(") || text.contains('`'));
            complete &= ended && !expands;
            bodies.push(body);
        }
        if complete {
            let mut kept = String::new();
            let mut from = 0;
            for (start, end, ..) in &operators {
                kept.push_str(&line[from..*start]);
                from = *end;
            }
            kept.push_str(&line[from..]);
            out.push(kept);
        } else {
            out.push(line.to_string());
            out.extend(bodies.into_iter().flatten().map(str::to_string));
        }
    }
    out.join("\n")
}

/// What the text of a command hides from the word-by-word reading: scripts fed to a shell or
/// `ssh` through a here-document, `<<<` or a pipe, `os.system` and `subprocess` strings and
/// deletions in the code an interpreter is given, `curl | sh`, and a command that is only known
/// when it runs.
fn script_hits(command: &str, depth: usize, place: Place) -> Vec<Hit> {
    let mut hits = Vec::new();
    if !spend(command.len() / 32 + 1) {
        return hits;
    }
    let stripped = strip_data_heredocs(command);
    let command = stripped.as_str();
    if place != Place::Own && super::macrun::unknown_command(command) {
        hits.push(Hit::new(Delete, command));
    }
    let bodies = heredoc_bodies_of(command);
    let folded = fold_heredocs(command);
    let mut operators = 0;
    let mut previous: Option<(Vec<String>, Option<String>)> = None;
    for (segment, piped) in piped_segments(&folded) {
        if !spend(segment.len() / 16 + 2) {
            break;
        }
        let tokens = tokenize(strip_keywords(&segment));
        let words = super::macrun::strip_wrappers(&tokens).words;
        let Some((head, rest)) = words.split_first() else {
            previous = Some((tokens, None));
            continue;
        };
        let name = head.rsplit('/').next().unwrap_or(head);
        let body = rest
            .iter()
            .any(|token| token.starts_with("<<") && !token.starts_with("<<<"))
            .then(|| {
                operators += 1;
                bodies.get(operators - 1).cloned()
            })
            .flatten();
        let herestring = rest.iter().enumerate().find_map(|(index, token)| {
            let text = token.strip_prefix("<<<")?;
            Some(if text.is_empty() {
                rest.get(index + 1).cloned().unwrap_or_default()
            } else {
                text.to_string()
            })
        });
        let before = previous.replace((tokens.clone(), body.clone()));
        // What the pipe in front of this segment carries, when it can be read.
        let literal_pipe = before
            .as_ref()
            .filter(|_| piped)
            .and_then(|(before, before_body)| {
                let words = super::macrun::strip_wrappers(before).words;
                let (head, args) = words.split_first()?;
                match head.as_str() {
                    "echo" | "printf" if args.iter().all(|arg| !arg.contains(['$', '`'])) => Some(
                        args.iter()
                            .filter(|arg| !arg.starts_with('-'))
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .replace("\\n", "\n"),
                    ),
                    "cat" if args.iter().all(|arg| arg.starts_with(['<', '-'])) => {
                        before_body.clone()
                    }
                    _ => None,
                }
            });
        let fed = body.or(herestring).or(literal_pipe);
        let fetched = before
            .as_ref()
            .filter(|_| piped)
            .is_some_and(|(before, _)| {
                super::macrun::strip_wrappers(before)
                    .words
                    .first()
                    .is_some_and(|head| fetcher(head.rsplit('/').next().unwrap_or(head)))
            });
        let word_list: Vec<&str> = rest.iter().map(String::as_str).collect();
        // Code given to an interpreter: what it deletes or runs is read from the code itself.
        if interpreter(name) {
            let code = match &fed {
                Some(text) => format!("{segment}\n{text}"),
                None => segment.clone(),
            };
            if place != Place::Own {
                let code_only: String = code
                    .lines()
                    .filter(|line| !line.trim_start().starts_with('#'))
                    .collect::<Vec<_>>()
                    .join("\n");
                if super::mac::script_delete(&code_only).is_some() {
                    hits.push(Hit::new(Delete, segment.trim()));
                }
            }
            for text in embedded_commands(&code) {
                hits.extend(nested(&text, depth, place, &segment));
            }
            continue;
        }
        // The text of the command still has what the word-by-word reading cut out (`$(…)`).
        if let Some(hit) = upload_hit(name, &word_list, segment.trim()) {
            hits.push(hit);
            continue;
        }
        let local_shell = SHELLS.contains(&name) || name == "ksh" || matches!(name, "source" | ".");
        // A shell that runs text from a fetch: `bash -c "$(curl …)"`, `source <(curl …)`.
        if local_shell
            && ["<(curl", "<(wget", "$(curl", "$(wget", "`curl", "`wget"]
                .iter()
                .any(|fetch| segment.contains(fetch))
        {
            hits.push(Hit::new(Delete, segment.trim()));
            continue;
        }
        // `ssh host <<EOF` has no command of its own: its redirects are not one.
        let remote = (name == "ssh").then(|| {
            let args: Vec<&str> = word_list
                .iter()
                .copied()
                .filter(|token| !token.starts_with(['<', '>']))
                .collect();
            ssh_command(&args)
        });
        let remote_tokens = remote.as_deref().map(tokenize);
        let remote_words = remote_tokens
            .as_ref()
            .map(|tokens| super::macrun::strip_wrappers(tokens).words);
        let login = remote
            .as_ref()
            .is_some_and(|command| command.trim().is_empty());
        // `ssh host bash` / `ssh host sh -s`: a shell over there that reads our text.
        let remote_shell = remote_words.as_ref().is_some_and(|words| {
            words.first().is_some_and(|head| {
                let head = head.rsplit('/').next().unwrap_or(head);
                (SHELLS.contains(&head) || head == "ksh")
                    && shell_c_script(&words[1..].iter().map(String::as_str).collect::<Vec<_>>())
                        .is_none()
            })
        });
        let shell = local_shell && shell_c_script(&word_list).is_none();
        if !(shell || login || remote_shell) {
            continue;
        }
        let away = login || remote_shell;
        let at = if away { Place::Away } else { place };
        match fed {
            Some(text) => hits.extend(nested(&text, depth, at, &segment)),
            None => {
                let reads = piped
                    || rest.iter().any(|token| token.starts_with(['<', '>']))
                    || shell && rest.iter().all(|token| token.starts_with('-'));
                // Text from a fetch is code nobody has seen, wherever it runs.
                if reads && (away || place != Place::Own || fetched) {
                    hits.push(Hit::new(Delete, segment.trim()));
                }
            }
        }
    }
    // A database client told to drop or delete (also through a here-document or a pipe).
    for (segment, _) in piped_segments(&folded) {
        if !spend(2) {
            break;
        }
        let tokens = tokenize(strip_keywords(&segment));
        let words = super::macrun::strip_wrappers(&tokens).words;
        if words.first().is_some_and(|head| {
            matches!(
                head.rsplit('/').next().unwrap_or(head),
                "psql" | "mysql" | "mariadb" | "sqlite3" | "mongosh" | "redis-cli"
            )
        }) && words.iter().any(|word| sql_deletes(word))
        {
            hits.push(Hit::new(Delete, segment.trim()));
        }
    }
    if bodies.iter().any(|body| sql_deletes(body))
        && segments(command).iter().any(|segment| {
            let tokens = tokenize(strip_keywords(segment));
            tokens.first().is_some_and(|head| {
                matches!(
                    head.rsplit('/').next().unwrap_or(head),
                    "psql" | "mysql" | "mariadb" | "sqlite3"
                )
            })
        })
    {
        hits.push(Hit::new(Delete, command));
    }
    hits
}

/// The script of `sh -c [options] 'script'`: the first word after the option group with `c` that
/// is no option (`--` ends the options), so `bash -c -- 'x'` and `bash -c -e 'x'` are read right.
pub(super) fn shell_c_script<'a>(rest: &[&'a str]) -> Option<&'a str> {
    let at = rest.iter().position(|token| {
        token
            .strip_prefix('-')
            .is_some_and(|flag| flag.contains('c') && flag.chars().all(ascii_word))
    })?;
    let mut after = rest[at + 1..].iter();
    while let Some(token) = after.next() {
        if *token == "--" {
            return after.next().copied();
        }
        if !token.starts_with('-') || *token == "-" {
            return Some(token);
        }
    }
    None
}

/// Whether `text` ends in an odd number of backslashes (the last one escapes what follows).
fn odd_backslashes(text: &str) -> bool {
    (text.len() - text.trim_end_matches('\\').len()) % 2 == 1
}

/// A line that was meant to go on but does not: a blank or a CR after the last backslash
/// (`ffmpeg … \ ⏎`), or a comment at its end. Read as plain text: this is for the line-wise
/// fail safe, which does not trust the quote reading.
fn broken_line(raw: &str) -> bool {
    let kept = raw.trim_end_matches([' ', '\t', '\r']);
    kept.len() < raw.len() && odd_backslashes(kept)
        || raw.trim_start_matches([' ', '\t']).starts_with('#')
        || raw.contains(" #")
        || raw.contains("\t#")
}

/// An option word like `-map`, `-c:v`, `--movflags=x`. Never a lone `-`, nothing the shell
/// could turn into one (zsh runs `- rm x`, `-'' rm x`, `-$empty rm x` and `-{,} rm x` as
/// `rm x`), and no `/`: `-x/../../bin/rm` is a path to a program.
fn plain_option(word: &str) -> bool {
    word.strip_prefix('-').is_some_and(|tail| {
        tail.trim_start_matches('-')
            .starts_with(|ch: char| ch.is_ascii_alphanumeric())
            && tail
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "_:.,+=-".contains(ch))
    })
}

/// Text that starts with an option word: the rest of a command after a broken continuation.
/// The shell splits words only at blanks and tabs (a no-break space is part of the word).
fn stray_options(text: &str) -> bool {
    text.trim_start_matches([' ', '\t'])
        .split([' ', '\t'])
        .next()
        .is_some_and(plain_option)
}

struct Hit {
    part: ActionPart,
    subject: String,
    /// A card kind of its own (`browser_buy`); None is `bash:<reason>`.
    kind: Option<&'static str>,
    /// A publication that stays private (a draft release): no card by default.
    private: bool,
}

impl Hit {
    fn new(reason: RiskReason, subject: impl Into<String>) -> Self {
        Self {
            part: ActionPart::new(reason, vec![]),
            subject: subject.into(),
            kind: None,
            private: false,
        }
    }

    fn targeted(
        reason: RiskReason,
        segment: &str,
        targets: &[&str],
        spellings: fn(&str) -> Vec<String>,
    ) -> Self {
        let subject = if targets.is_empty() {
            segment.into()
        } else {
            targets.join(" ")
        };
        Self {
            part: ActionPart::new(
                reason,
                targets.iter().map(|target| spellings(target)).collect(),
            ),
            subject,
            kind: None,
            private: false,
        }
    }
}

/// The worst reason first (geld > loeschen > nachricht > veroeffentlichen > the rest); a private
/// publication after a public one, so the card is private only when every publication is.
fn sort_hits(hits: &mut [Hit]) {
    hits.sort_by_key(|hit| (hit.part.reason.rank(), hit.private));
}

fn classify_command(command: &str, depth: usize, place: Place) -> Vec<Hit> {
    let mut hits = Vec::new();
    if command.split('>').skip(1).any(|tail| {
        tail.trim_start()
            .trim_start_matches(['"', '\''])
            .starts_with("/etc/")
    }) {
        hits.push(Hit::new(System, command));
    }
    if uses_secrets(command) {
        hits.push(Hit::new(Credentials, command));
    }
    for segment in segments(command) {
        hits.extend(classify_segment(segment.trim(), depth, true, place));
    }
    sort_hits(&mut hits);
    hits
}

pub(super) fn tokenize(segment: &str) -> Vec<String> {
    let mut chars = segment.chars();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut started = false;
    while let Some(ch) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('"') if ch == '\\' => current.push(chars.next().unwrap_or(ch)),
            Some(_) => current.push(ch),
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                '\\' => {
                    current.push(chars.next().unwrap_or(ch));
                    started = true;
                }
                ch if ch.is_whitespace() => {
                    if started {
                        tokens.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                _ => {
                    current.push(ch);
                    started = true;
                }
            },
        }
    }
    if started {
        tokens.push(current);
    }
    tokens
}

/// Heredoc bodies are text, not commands: `cat <<'EOF'` … `EOF` must not turn a line like
/// `- count: a/b` into a command, so a body is dropped. This is a security classifier, so it
/// folds only the plain, unambiguous shape and leaves everything else to be read line by line
/// (at worst an extra approval):
/// - nothing is folded in a command with a backtick, `$[`, `${`, `((`, a carriage return or a
///   non-ASCII blank;
/// - the operator follows a blank or the line start, outside quotes and comments, with no `[`
///   or `#` before it on its line;
/// - the delimiter is plain `[A-Za-z0-9_.-]`, maybe wrapped in quotes as a whole;
/// - an unquoted body contains no `$`, backtick or backslash (so it expands to nothing);
/// - the newline that starts the body is at the operator's own `$(…)` depth, and the exact
///   terminator line exists (a terminator followed by `)` is refused).
fn fold_heredocs(command: &str) -> String {
    let risky = [
        '`', '\r', '\u{a0}', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    if command.contains(risky) || ["$[", "${", "(("].iter().any(|s| command.contains(s)) {
        return command.to_string();
    }
    let c: Vec<char> = command.chars().collect();
    let n = c.len();
    let mut out = String::with_capacity(command.len());
    // (delimiter, quoted, `<<-`, `$(` depth)
    let mut pending: Vec<(Vec<char>, bool, bool, usize)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut subs: Vec<Option<char>> = Vec::new();
    let mut line_start = 0;
    let mut i = 0;
    while i < n {
        let ch = c[i];
        if quote == Some('\'') {
            if ch == '\'' {
                quote = None;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\\' {
            out.extend(&c[i..(i + 2).min(n)]);
            i += 2;
            continue;
        }
        if ch == '$' && c.get(i + 1) == Some(&'(') {
            subs.push(quote.take());
            out.push_str("$(");
            i += 2;
            continue;
        }
        if quote.is_none()
            && ch == '<'
            && c.get(i + 1) == Some(&'<')
            && c.get(i + 2) != Some(&'<')
            && (i == 0 || matches!(c[i - 1], ' ' | '\t' | '\n'))
            && !c[line_start..i].iter().any(|x| matches!(x, '[' | '#'))
            && let Some((delimiter, quoted, dash, end)) = heredoc_operator(&c, i + 2)
        {
            out.extend(&c[i..end]);
            pending.push((delimiter, quoted, dash, subs.len()));
            i = end;
            continue;
        }
        if ch == '\n' {
            line_start = i + 1;
            if quote.is_none() && !pending.is_empty() {
                let depth = subs.len();
                let same_depth = pending.iter().all(|p| p.3 == depth);
                match same_depth
                    .then(|| heredoc_bodies(&c, i + 1, &pending))
                    .flatten()
                {
                    Some(next) => {
                        out.push('\n');
                        i = next;
                        line_start = next;
                    }
                    None => {
                        out.push('\n');
                        i += 1;
                    }
                }
                pending.clear();
                continue;
            }
        }
        match ch {
            ')' if quote.is_none() && !subs.is_empty() => quote = subs.pop().flatten(),
            '"' if quote == Some('"') => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(ch),
            _ => {}
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// After `<<` at `start`: `-`, blanks, then the delimiter: plain `[A-Za-z0-9_.-]`, maybe wrapped
/// as a whole in `'…'` or `"…"`, ended by a blank, a newline or `;|&<>()`. Anything else
/// (`$'…'`, escapes, a quote in the middle) is None: not folded.
fn heredoc_operator(c: &[char], start: usize) -> Option<(Vec<char>, bool, bool, usize)> {
    let plain = |x: &char| x.is_ascii_alphanumeric() || matches!(x, '_' | '.' | '-');
    let mut j = start;
    let dash = c.get(j) == Some(&'-');
    j += usize::from(dash);
    while matches!(c.get(j), Some(' ' | '\t')) {
        j += 1;
    }
    let wrap = c.get(j).copied().filter(|x| matches!(x, '\'' | '"'));
    j += usize::from(wrap.is_some());
    let begin = j;
    while c.get(j).is_some_and(plain) {
        j += 1;
    }
    let word = c[begin..j].to_vec();
    if let Some(q) = wrap {
        if c.get(j) != Some(&q) {
            return None;
        }
        j += 1;
    }
    let ends = c.get(j).is_none_or(|x| {
        matches!(
            x,
            ' ' | '\t' | '\n' | ';' | '|' | '&' | '<' | '>' | '(' | ')'
        )
    });
    (!word.is_empty() && ends).then_some((word, wrap.is_some(), dash, j))
}

/// Where the text after the last terminator line of the `pending` heredocs starts, or None when
/// a terminator line is missing, is followed by `)`, or an unquoted body could expand something.
fn heredoc_bodies(
    c: &[char],
    start: usize,
    pending: &[(Vec<char>, bool, bool, usize)],
) -> Option<usize> {
    let mut pos = start;
    for (delimiter, quoted, dash, _) in pending {
        loop {
            if pos >= c.len() {
                return None;
            }
            let end = c[pos..]
                .iter()
                .position(|x| *x == '\n')
                .map_or(c.len(), |k| pos + k);
            let line = &c[pos..end];
            let compared = if *dash {
                &line[line.iter().take_while(|x| **x == '\t').count()..]
            } else {
                line
            };
            pos = (end + 1).min(c.len());
            if compared == delimiter.as_slice() {
                break;
            }
            if compared.starts_with(delimiter) && compared.get(delimiter.len()) == Some(&')') {
                return None;
            }
            if !quoted && line.iter().any(|x| matches!(x, '$' | '\\')) {
                return None;
            }
        }
    }
    Some(pos)
}

pub(super) fn segments(command: &str) -> Vec<String> {
    const BACKTICK: char = '\u{60}';
    let command = fold_heredocs(command);
    let mut chars = command.chars().peekable();
    let mut fragments = Vec::new();
    // Whether the fragment at the same index starts the line after a broken continuation
    // (see `broken_line`), and whether the current line ends in one.
    let mut after_break = Vec::new();
    let mut starts_after_break = false;
    let mut broken = false;
    let mut line_broken = false;
    let mut current = String::new();
    let mut quote = None;
    let mut substitutions = Vec::new();
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            line_broken = std::mem::take(&mut broken);
        }
        // A backslash-newline joins two lines (bash drops both, also inside double quotes).
        if ch == '\\' && quote != Some('\'') && chars.peek() == Some(&'\n') {
            chars.next();
            continue;
        }
        // A `#` that starts a word outside quotes is a comment up to the end of the line. Only a
        // blank or a tab ends a word (`echo\u{a0}#; rm x` and `echo a\ #; rm x` run the `rm`).
        let word_start = match current.strip_suffix([' ', '\t']) {
            Some(before) => !odd_backslashes(before),
            None => current.is_empty(),
        };
        if ch == '#' && quote.is_none() && word_start {
            while chars.next_if(|next| *next != '\n').is_some() {}
            broken = true;
            continue;
        }
        if quote == Some(ch) {
            quote = None;
        } else if ch == '\\' && quote != Some('\'') {
            current.push(ch);
            let escaped = chars.next();
            // `\` + a blank or CR at the end of the line looks like a continuation, but the
            // newline still ends the command.
            let blank = |c: &char| matches!(c, ' ' | '\t' | '\r');
            if quote.is_none()
                && escaped.as_ref().is_some_and(blank)
                && chars.clone().take_while(|c| *c != '\n').all(|c| blank(&c))
            {
                broken = true;
            }
            current.extend(escaped);
            continue;
        } else if quote != Some('\'')
            && (ch == BACKTICK
                || ch == '$' && chars.next_if_eq(&'(').is_some()
                || ch == '(' && quote.is_none() && !substitutions.is_empty())
        {
            fragments.push(std::mem::take(&mut current));
            after_break.push(std::mem::take(&mut starts_after_break));
            if ch == BACKTICK
                && substitutions
                    .last()
                    .is_some_and(|(end, _)| *end == BACKTICK)
            {
                quote = substitutions.pop().and_then(|(_, quote)| quote);
            } else {
                let end = if ch == BACKTICK { BACKTICK } else { ')' };
                substitutions.push((end, quote.take()));
            }
            continue;
        } else if quote.is_none() {
            if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if ch == '&' && current.ends_with(['>', '<']) {
                // `2>&1`, `>&2`, `<&3` copy a descriptor: a redirect, no command separator.
                // Cutting there left the card with "sudo -n true 2>".
                current.push(ch);
                continue;
            } else if ";|&\n()".contains(ch) {
                fragments.push(std::mem::take(&mut current));
                after_break.push(std::mem::take(&mut starts_after_break));
                starts_after_break = ch == '\n' && line_broken;
                if substitutions.last().is_some_and(|(end, _)| *end == ch) {
                    quote = substitutions.pop().and_then(|(_, quote)| quote);
                }
                continue;
            }
        }
        current.push(ch);
    }
    fragments.push(current);
    after_break.push(starts_after_break);
    // `ffmpeg … \ ⏎ -map '[out]' -crf 18 …` (a blank or CR after the backslash, or a comment):
    // the option words on the next line are the rest of a command whose line break was no
    // continuation. They are no command and no hidden `rm -rf`, so they are judged behind an
    // inert `true` (their redirects and `-C dir` stay visible). Only exactly this shape: a lone
    // `-` is zsh's precommand modifier (`- rm -rf x` deletes) and is never neutralized, and the
    // flags glued to a removed substitution (`"$(printf rm)" -rf x`) are still judged.
    for (fragment, after_break) in fragments.iter_mut().zip(after_break) {
        if after_break && stray_options(fragment) {
            fragment.insert_str(0, "true ");
        }
    }
    fragments
}

pub(super) fn assignment(token: &str) -> bool {
    token.split_once('=').is_some_and(|(name, _)| {
        !name.starts_with(|ch: char| ch.is_ascii_digit())
            && !name.is_empty()
            && name.chars().all(ascii_word)
    })
}

/// Words that run the command after them (and their flags). `noglob` and `nocorrect` are zsh
/// precommand modifiers (`botctl mac run` uses zsh; its `-` is read in `classify_tokens`);
/// `caffeinate` and `arch` are macOS tools.
const PREFIXES: &[&str] = &[
    "parallel",
    "busybox",
    "setsid",
    "flock",
    "unbuffer",
    "chronic",
    "ionice",
    "chrt",
    "taskset",
    "nohup",
    "time",
    "command",
    "exec",
    "builtin",
    "nice",
    "stdbuf",
    "timeout",
    "xargs",
    "noglob",
    "nocorrect",
    "caffeinate",
    "arch",
];
const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash"];
const REMOVE: &[&str] = &["rm", "rmdir", "shred", "unlink"];

/// Shell words that may stand in front of the command of a segment: `do rm x`, `if ! rm x`.
const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "{", "!", "coproc",
];

/// The segment from its command on, without the shell keywords in front of it.
pub(super) fn strip_keywords(segment: &str) -> &str {
    let mut segment = segment.trim();
    while let Some((word, tail)) = segment.split_once(char::is_whitespace) {
        let tail = tail.trim_start();
        if KEYWORDS.contains(&word) {
            segment = tail;
        } else if word == "function"
            && let Some((_, body)) = tail.split_once('{')
        {
            segment = body.trim_start();
        } else {
            break;
        }
    }
    segment
}

fn classify_segment(segment: &str, depth: usize, scan_prefix: bool, place: Place) -> Vec<Hit> {
    let segment = strip_keywords(segment);
    let raw = tokenize(segment);
    let mut raw = raw.iter().map(String::as_str);
    let mut tokens = Vec::new();
    while let Some(token) = raw.next() {
        let redirect = token.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if let Some(tail) = redirect
            .strip_prefix(">>")
            .or_else(|| redirect.strip_prefix(['<', '>']))
        {
            if tail.is_empty() || tail == "&" {
                raw.next();
            }
        } else {
            tokens.push(token);
        }
    }
    let start = tokens
        .iter()
        .position(|token| !assignment(token))
        .unwrap_or(tokens.len());
    classify_tokens(&tokens[start..], segment, depth, scan_prefix, place)
}

fn classify_tokens(
    tokens: &[&str],
    segment: &str,
    depth: usize,
    scan_prefix: bool,
    place: Place,
) -> Vec<Hit> {
    let Some((head, rest)) = tokens.split_first() else {
        return vec![];
    };
    // Bounded work and depth: a command that needs more is reported by the caller as unclear.
    let Some(_hop) = hop() else {
        return vec![];
    };
    if !spend(tokens.len() + 1) {
        return vec![];
    }
    // zsh runs `- rm x` as `rm x`, and `-$empty rm x` or `-{,} rm x` the same way: judge the
    // command after it, exactly as if it stood alone. All of them at once (`- - - rm x`), so a
    // long row of them cannot recurse deeply.
    let modifier = |token: &&str| *token == "-" || token.starts_with('-') && !plain_option(token);
    let modifiers = tokens.iter().copied().take_while(modifier).count();
    if modifiers > 0 {
        let hits = classify_tokens(&tokens[modifiers..], segment, depth, scan_prefix, place);
        if !hits.is_empty() || *head == "-" {
            return hits;
        }
    }
    if let Some(hit) = unresolved_remove(head, rest, segment)
        // In its own container it matters only if it could reach out: `$x host rm -rf …`.
        && (place != Place::Own
            || rest.iter().any(|token| token.split_whitespace().any(|word| REMOVE.contains(&word))))
    {
        return vec![hit];
    }
    let head = head.rsplit('/').next().unwrap_or(head);
    if matches!(head, "sudo" | "su" | "doas") {
        // The command behind it is judged too (`sudo rm -rf x`, `sudo npm publish`).
        let mut hits = vec![Hit::new(System, segment)];
        // `su root -c 'rm …'` runs the script of `-c`.
        if head == "su"
            && let Some(script) = su_script(rest)
        {
            hits.extend(nested(script, depth, place, segment));
        }
        hits.extend(wrapped_hits(rest, depth, place));
        return hits;
    }
    if PREFIXES.contains(&head) {
        // `command -v rm` looks a command up; it runs nothing.
        if matches!(head, "command" | "builtin")
            && rest
                .iter()
                .any(|token| matches!(*token, "-v" | "-V" | "-pv" | "-pV"))
        {
            return vec![];
        }
        if scan_prefix {
            return wrapped_hits(rest, depth, place);
        }
        return vec![];
    }
    if head == "env" {
        // `env env env … cmd`: the options of each, one after the other (no recursion).
        let mut rest = rest;
        loop {
            let call = env_call(rest);
            let command = &rest[call.start..];
            // `env -S 'rm -rf x'` splits its string into a command: judge it as a script.
            if let Some(script) = call.script {
                return nested(
                    &format!("{script} {}", command.join(" ")),
                    depth,
                    place,
                    segment,
                );
            }
            match command.split_first() {
                None => return vec![Hit::new(Credentials, segment)],
                Some((next, tail)) if next.rsplit('/').next() == Some("env") => rest = tail,
                Some(_) => {
                    return classify_tokens(command, &command.join(" "), depth, scan_prefix, place);
                }
            }
        }
    }
    if head == "printenv" {
        return vec![Hit::new(Credentials, segment)];
    }
    if head == "eval"
        && let inner = nested(&rest.join(" "), depth, place, segment)
        && !inner.is_empty()
    {
        return inner;
    }
    if SHELLS.contains(&head)
        && let Some(command) = shell_c_script(rest)
    {
        let inner = nested(command, depth, place, segment);
        if !inner.is_empty() {
            return inner;
        }
    }
    if matches!(
        head,
        "systemctl" | "service" | "launchctl" | "crontab" | "update-rc.d" | "chkconfig"
    ) || head == "defaults" && rest.first() == Some(&"write")
    {
        return vec![Hit::new(System, segment)];
    }
    if REMOVE.contains(&head) || head == "truncate" {
        let paths: Vec<_> = rest
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(index, path)| {
                let size =
                    head == "truncate" && index > 0 && matches!(rest[index - 1], "-s" | "--size");
                (!size && !path.starts_with('-')).then_some(path)
            })
            .collect();
        if paths.is_empty() && place != Place::Own
            || !paths.iter().all(|path| place.may_delete(path))
        {
            return vec![Hit::targeted(Delete, segment, &paths, path_target)];
        }
    }
    if head == "find" {
        let mut hits = Vec::new();
        let mut removes = rest.contains(&"-delete");
        for command in find_commands(rest) {
            let name = command[0].rsplit('/').next().unwrap_or(command[0]);
            if REMOVE.contains(&name) {
                removes = true;
                continue;
            }
            // `-exec sh -c 'rm {}'` and the like: what the command does with each file.
            for hit in classify_tokens(&command, &command.join(" "), depth + 1, true, place) {
                let placeholder = !hit.part.targets.is_empty()
                    && hit
                        .part
                        .targets
                        .iter()
                        .all(|group| group.iter().any(|target| target.contains("{}")));
                if hit.part.reason == Delete && placeholder {
                    removes = true;
                } else {
                    hits.push(hit);
                }
            }
        }
        if removes {
            let end = rest
                .iter()
                .position(|token| token.starts_with('-') || matches!(*token, "(" | "!"))
                .unwrap_or(rest.len());
            let roots = &rest[..end];
            // `find . -name node_modules -prune -exec rm -rf {} +`: only this plain form is build
            // output; anything with `-not`, `!`, `-o` or more tests is judged like any deletion.
            let build_output = place == Place::Shared && simple_build_find(rest, end);
            if !build_output
                && (roots.is_empty() && place != Place::Own
                    || !roots.iter().all(|path| place.may_delete(path)))
            {
                hits.push(Hit::targeted(Delete, segment, roots, path_target));
            }
        }
        if !hits.is_empty() {
            return hits;
        }
    }
    if head == "git" && git_discards(rest, place) {
        return vec![Hit::new(Delete, segment)];
    }
    if matches!(head, "npx" | "bunx")
        && let Some(at) = rest.iter().position(|token| !token.starts_with('-'))
    {
        // `npx vercel@latest --prod` runs `vercel`.
        let mut command = rest[at..].to_vec();
        command[0] = command[0].split('@').next().unwrap_or_default();
        return classify_tokens(&command, segment, depth, false, place);
    }
    if head == "ssh" {
        let remote = ssh_command(rest);
        // A shell over there that reads our text: `script_hits` reads what is fed to it.
        let tokens = tokenize(&remote);
        let words = super::macrun::strip_wrappers(&tokens).words;
        let bare_shell = words.first().is_some_and(|head| {
            let head = head.rsplit('/').next().unwrap_or(head);
            (SHELLS.contains(&head) || head == "ksh")
                && words[1..].iter().all(|word| word.starts_with('-'))
                && shell_c_script(&words[1..].iter().map(String::as_str).collect::<Vec<_>>())
                    .is_none()
        });
        if bare_shell {
            return vec![];
        }
        // The remote host has neither a Trash nor the Orbi's own `/tmp`.
        return nested(&remote, depth, Place::Away, segment);
    }
    if head == "gh"
        && let ["repo", "delete", repo @ ..] = operands(rest, &[]).as_slice()
    {
        // The user's words waive the card only when they name the repository.
        return vec![Hit::targeted(Delete, segment, repo, path_target)];
    }
    if head == "agent-browser" && super::browser::buys(rest)
        || head == "botctl" && rest.first() == Some(&"browser") && super::browser::buys(&rest[1..])
    {
        let mut hit = Hit::new(Money, segment);
        hit.kind = Some("browser_buy");
        return vec![hit];
    }
    if deletes_elsewhere(head, rest, place) {
        return vec![Hit::new(Delete, segment)];
    }
    // `python -m twine upload`: the tool behind the module.
    let module = (head.starts_with("python") && rest.first() == Some(&"-m"))
        .then(|| rest.get(1).copied())
        .flatten();
    let (head, rest) = match module {
        Some("twine") => ("twine", &rest[2..]),
        _ => (head, rest),
    };
    if let Some((reason, private)) = outward(head, rest) {
        let mut hit = Hit::new(reason, segment);
        hit.private = private;
        return vec![hit];
    }
    if matches!(head, "curl" | "wget") && deletes_by_http(rest) {
        let hosts: Vec<_> = rest
            .iter()
            .copied()
            .filter(|token| looks_like_host(token) || token.starts_with("localhost"))
            .collect();
        if hosts.is_empty()
            || !hosts.iter().all(|host| local_host(host))
            || rest.iter().any(|token| token.starts_with('$'))
        {
            return vec![Hit::targeted(Delete, segment, &hosts, host_target)];
        }
    }
    if let Some(hit) = upload_hit(head, rest, segment) {
        return vec![hit];
    }
    let writes_etc = matches!(head, "tee" | "cp" | "mv" | "install" | "ln")
        || head == "sed" && rest.iter().any(|token| token.starts_with("-i"));
    if writes_etc && rest.iter().any(|token| token.starts_with("/etc/")) {
        return vec![Hit::new(System, segment)];
    }
    vec![]
}

/// Commands that only print, test or look up: what stands after them is their argument, not a
/// command (`xargs echo rm`, `timeout 5 echo rm`).
const INERT: &[&str] = &[
    "echo", "printf", "true", "false", ":", "test", "[", "which", "type", "whereis", "man",
];

/// The hits of the command a wrapper (`timeout 5 …`, `xargs -I{} …`, `sudo -u root …`) runs. The
/// option values in front of it are not known for every wrapper, so each word is tried as the
/// start of the command, until one is a command that only prints.
fn wrapped_hits(rest: &[&str], depth: usize, place: Place) -> Vec<Hit> {
    let mut extra = Vec::new();
    let mut elevated = false;
    for (index, token) in rest.iter().enumerate() {
        if token.starts_with('-') {
            continue;
        }
        if !spend(1) {
            return vec![];
        }
        let candidate = &rest[index..];
        let name = token.rsplit('/').next().unwrap_or(token);
        if INERT.contains(&name) {
            return vec![];
        }
        // Another wrapper: every word after it is a candidate of this loop too, so it is not
        // judged again from here (that would be exponential). What it adds on its own is kept.
        if matches!(name, "sudo" | "su" | "doas") {
            if !std::mem::replace(&mut elevated, true) {
                extra.push(Hit::new(System, token.to_string()));
            }
            if name == "su"
                && let Some(script) = su_script(&candidate[1..])
            {
                extra.extend(nested(script, depth, place, token));
            }
            continue;
        }
        if name == "env" {
            let call = env_call(&candidate[1..]);
            if let Some(script) = call.script {
                let command = candidate[1..][call.start..].join(" ");
                extra.extend(nested(&format!("{script} {command}"), depth, place, token));
            }
            continue;
        }
        if PREFIXES.contains(&name) {
            continue;
        }
        let mut hits = classify_tokens(candidate, &candidate.join(" "), depth, false, place);
        if !hits.is_empty() {
            hits.append(&mut extra);
            return hits;
        }
    }
    extra
}

/// A script inside a command (`bash -c`, `eval`, `ssh host …`, `env -S`, `su -c`). Nested only
/// so deep: a script that nests further than that is not read, so it asks.
fn nested(script: &str, depth: usize, place: Place, segment: &str) -> Vec<Hit> {
    if depth >= 4 || script.len() > MAX_INPUT || !spend(script.len() / 16 + 1) {
        return vec![Hit::new(Delete, segment)];
    }
    // The same reading as at the top: the words, and what the text hides (scripts fed to a shell,
    // a command only known when it runs, `curl | sh`).
    let mut hits = classify_command(script, depth + 1, place);
    hits.extend(script_hits(script, depth + 1, place));
    hits
}

/// The script `su` runs: the value of `-c` (also in a group such as `-lc`, or glued as `-c'…'`)
/// or of `--command`.
pub(super) fn su_script<'a>(rest: &[&'a str]) -> Option<&'a str> {
    rest.iter().enumerate().find_map(|(index, token)| {
        if *token == "--command" {
            return rest.get(index + 1).copied();
        }
        if let Some(script) = token.strip_prefix("--command=") {
            return Some(script);
        }
        let flags = token
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'))?;
        let at = flags.find('c')?;
        flags[..at]
            .chars()
            .all(|ch| ch.is_ascii_alphabetic())
            .then(|| match &flags[at + 1..] {
                "" => rest.get(index + 1).copied(),
                glued => Some(glued),
            })
            .flatten()
    })
}

/// What an `env [options] [NAME=value…] [command…]` call runs: where its command starts in the
/// words after `env`, and the string of `-S` / `--split-string`, which is a command line itself.
pub(super) struct EnvCall {
    pub(super) start: usize,
    pub(super) script: Option<String>,
}

/// Reads the options of `env`, skipping the values of `-u NAME`, `-C DIR`, `-S STRING`, `-P PATH`
/// and their long forms (`--unset=NAME`, `--chdir DIR`, `--split-string=STRING`), so that a
/// value is never taken for the command.
pub(super) fn env_call<S: AsRef<str>>(rest: &[S]) -> EnvCall {
    let mut at = 0;
    let mut script = None;
    let mut assigned = false;
    while let Some(word) = rest.get(at).map(AsRef::as_ref) {
        if word == "--" {
            at += 1;
            break;
        }
        if assignment(word) {
            assigned = true;
            at += 1;
            continue;
        }
        let Some(flags) = word.strip_prefix('-').filter(|flags| !flags.is_empty()) else {
            break;
        };
        // Options end at the first assignment.
        if assigned {
            break;
        }
        at += 1;
        let value = |glued: Option<&str>, at: &mut usize| match glued {
            Some(glued) => Some(glued.to_string()),
            None => {
                let next = rest.get(*at).map(|word| word.as_ref().to_string());
                *at += usize::from(next.is_some());
                next
            }
        };
        if let Some(long) = flags.strip_prefix('-') {
            let (name, glued) = long
                .split_once('=')
                .map_or((long, None), |(name, glued)| (name, Some(glued)));
            if matches!(name, "unset" | "chdir" | "split-string") {
                let text = value(glued, &mut at);
                if name == "split-string" {
                    script = text;
                }
            }
            continue;
        }
        for (index, flag) in flags.char_indices() {
            if "uCSP".contains(flag) {
                let tail = &flags[index + flag.len_utf8()..];
                let text = value((!tail.is_empty()).then_some(tail), &mut at);
                if flag == 'S' {
                    script = text;
                }
                break;
            }
        }
    }
    EnvCall {
        start: at.min(rest.len()),
        script,
    }
}

/// The commands of a `find`'s `-exec`, `-execdir`, `-ok` and `-okdir`, each up to its `;` or `+`.
fn find_commands<'a>(rest: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut commands = Vec::new();
    let mut at = 0;
    while at < rest.len() {
        if ["-exec", "-execdir", "-ok", "-okdir"].contains(&rest[at]) {
            let command: Vec<&str> = rest[at + 1..]
                .iter()
                .copied()
                .take_while(|word| !matches!(*word, ";" | "+" | "\\;"))
                .collect();
            at += command.len() + 1;
            if !command.is_empty() {
                commands.push(command);
            }
        }
        at += 1;
    }
    commands
}

/// The words that are neither a flag nor the value of a flag in `valued`.
pub(super) fn operands<'a>(tokens: &[&'a str], valued: &[&str]) -> Vec<&'a str> {
    let mut skip = false;
    tokens
        .iter()
        .copied()
        .filter(|token| {
            if std::mem::take(&mut skip) {
                return false;
            }
            skip = valued.contains(token);
            !token.starts_with('-')
        })
        .collect()
}

/// Git commands that lose work for good: `clean`, a forced push (the old commits on the server
/// are gone) and, away from the Orbi's computer, throwing away changes that were never committed.
fn git_discards(rest: &[&str], place: Place) -> bool {
    let valued = [
        "-C",
        "-c",
        "--git-dir",
        "--work-tree",
        "-o",
        "--push-option",
    ];
    let words = operands(rest, &valued);
    // The words that are flags themselves, not the value of `-o`, `-C`, `-c` …: a `--dry-run`
    // that is only the text of a push option stops nothing.
    let mut skip = false;
    let flags: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|token| {
            let value = std::mem::take(&mut skip);
            skip = !value && valued.contains(token);
            !value
        })
        .collect();
    let has = |wanted: &[&str]| flags.iter().any(|token| wanted.contains(token));
    match words.first().copied() {
        // `git clean -n` and `--dry-run` only list what it would remove.
        Some("clean") => {
            place != Place::Own
                && !flags.iter().any(|token| {
                    *token == "--dry-run"
                        || token
                            .strip_prefix('-')
                            .is_some_and(|group| !group.starts_with('-') && group.contains('n'))
                })
        }
        Some("push") => {
            !has(&["-n", "--dry-run"])
                && (flags.iter().any(|token| {
                    token.starts_with("--force-with-lease")
                        || token.strip_prefix('-').is_some_and(|flags| {
                            !flags.starts_with('-')
                                && flags
                                    .chars()
                                    .take_while(|ch| *ch != 'o')
                                    .any(|ch| ch == 'f')
                        })
                }) || has(&["--force", "--mirror", "--delete", "-d", "--prune"])
                    // `+branch` forces, `:branch` deletes the branch on the server.
                    || words[1..].iter().any(|word| word.starts_with(['+', ':'])))
        }
        _ if place != Place::Away => false,
        Some("reset") => has(&["--hard"]),
        Some("checkout") => has(&["--", ".", "-f", "--force"]),
        Some("switch") => has(&["-f", "--force", "--discard-changes"]),
        Some("restore") => !has(&["--staged", "-S"]) || has(&["--worktree", "-W", "-SW", "-WS"]),
        Some("stash") => matches!(words.get(1), Some(&"drop" | &"clear")),
        _ => false,
    }
}

/// Tools that delete for good something that is not a path: a release, a gist, a volume, an
/// object store, a cloud resource, a cluster object, infrastructure, a remote file tree, rows.
fn deletes_elsewhere(head: &str, rest: &[&str], place: Place) -> bool {
    let words = operands(rest, &[]);
    let has_flag = |prefixes: &[&str]| {
        rest.iter()
            .any(|token| prefixes.iter().any(|prefix| token.starts_with(prefix)))
    };
    let pair = |first: &[&str], second: &[&str]| {
        words
            .windows(2)
            .any(|pair| first.contains(&pair[0]) && second.contains(&pair[1]))
    };
    match head {
        // A service of the outside world: also for an Orbi in its own container.
        "gh" => pair(
            &[
                "release", "gist", "secret", "variable", "ssh-key", "gpg-key", "label", "ruleset",
            ],
            &["delete", "remove"],
        ),
        "aws" => {
            pair(&["s3"], &["rm", "rb"])
                || words.iter().any(|word| {
                    ["delete-", "terminate-", "remove-", "deregister-"]
                        .iter()
                        .any(|prefix| word.starts_with(prefix))
                })
        }
        "gcloud" | "az" | "doctl" | "heroku" | "fly" | "flyctl" | "vercel" | "netlify"
        | "railway" | "supabase" => {
            words.iter().any(|word| {
                matches!(*word, "delete" | "destroy" | "remove" | "rm")
                    || word.ends_with(":destroy")
                    || word.ends_with(":delete")
            }) && !(head == "vercel" && words.first() == Some(&"env"))
        }
        "kubectl" | "helm" | "oc" => words
            .first()
            .is_some_and(|word| matches!(*word, "delete" | "uninstall")),
        "terraform" | "tofu" | "pulumi" | "cdk" => {
            words.contains(&"destroy") || has_flag(&["-destroy", "--destroy"])
        }
        "rclone" => words.first().is_some_and(|word| {
            matches!(
                *word,
                "purge" | "delete" | "deletefile" | "rmdirs" | "cleanup"
            )
        }),
        "mc" | "gsutil" | "s3cmd" | "az-storage" => words
            .iter()
            .any(|word| matches!(*word, "rm" | "rb" | "del")),
        // Local to the computer: the Orbi's own container may do this to itself.
        "docker" | "podman" if place != Place::Own => {
            pair(&["volume"], &["rm", "remove", "prune"])
                || pair(&["compose"], &["down"]) && has_flag(&["-v", "--volumes"])
                || pair(&["system", "volume"], &["prune"]) && has_flag(&["--volumes"])
        }
        "rsync" if place != Place::Own => has_flag(&["--delete", "--remove-source-files", "--del"]),
        _ => false,
    }
}

/// Command-line tools that publish, pay, write to people or delete on a service. A normal
/// `git push`, `gh pr create`, `scp` and `rsync` are everyday work and stay free.
fn outward(head: &str, rest: &[&str]) -> Option<(RiskReason, bool)> {
    let valued = [
        "-R",
        "--repo",
        "-C",
        "--prefix",
        "-w",
        "--workspace",
        "--filter",
        "-F",
        "--registry",
        "--manifest-path",
        "--config",
        "--cwd",
        "--scope",
        "-t",
        "--token",
    ];
    let words = operands(rest, &valued);
    let words: Vec<&str> = words
        .into_iter()
        .filter(|word| !(head == "cargo" && word.starts_with('+')))
        .collect();
    let has = |flags: &[&str]| rest.iter().any(|token| flags.contains(token));
    // `--visibility public`, `--target=production`
    let value = |flag: &str, wanted: &str| {
        rest.windows(2).any(|pair| pair == [flag, wanted])
            || rest.contains(&format!("{flag}={wanted}").as_str())
    };
    // A flag counts only as a standalone flag: not as the value of another option
    // (`--notes --draft`, `--tag --dry-run`). When in doubt, it does not count.
    const BOOLEAN: &[&str] = &[
        "--draft",
        "--dry-run",
        "--help",
        "--yes",
        "-y",
        "--verbose",
        "-v",
        "--quiet",
        "-q",
    ];
    let standalone = |index: usize| {
        index == 0
            || !rest[index - 1].starts_with('-')
            || rest[index - 1].contains('=')
            || BOOLEAN.contains(&rest[index - 1])
    };
    let flag = |wanted: &str| {
        rest.iter()
            .enumerate()
            .any(|(index, token)| *token == wanted && standalone(index))
    };
    if flag("--help") {
        return None;
    }
    // Only the tools that really have a dry run: it publishes nothing.
    let dry_run = match head {
        "npm" | "pnpm" | "yarn" | "bun" | "wrangler" | "uv" | "poetry" => flag("--dry-run"),
        "git" => flag("--dry-run") || flag("-n"),
        "cargo" => flag("--dry-run") || flag("-n"),
        _ => false,
    };
    if dry_run {
        return None;
    }
    // `-p` is a prerelease for `gh release create`, public only for the others.
    let release = head == "gh" && matches!(words.as_slice(), ["release", "create", ..]);
    let publicly = has(&["--prod", "--public", "--production"])
        || has(&["-p"]) && !release
        || value("--visibility", "public")
        || value("--target", "production");
    // The private publications with a flag of their own: a draft GitHub release, and a preview
    // deployment of Cloudflare Pages (any branch but the production one).
    let branch = rest
        .windows(2)
        .find_map(|pair| (pair[0] == "--branch").then_some(pair[1]))
        .or_else(|| {
            rest.iter()
                .find_map(|token| token.strip_prefix("--branch="))
        });
    let preview = head == "wrangler"
        && matches!(words.as_slice(), ["pages", "deploy", ..])
        && branch.is_some_and(|branch| !["main", "master", "production", "prod"].contains(&branch));
    let draft = release && flag("--draft") && !publicly || preview;
    let found = match (head, words.as_slice()) {
        ("uv" | "poetry", ["publish", ..]) => Some(Publish),
        ("git", ["send-email", ..]) => Some(Message),
        ("docker" | "podman", ["push", ..] | ["image", "push", ..]) => Some(Publish),
        ("docker", ["buildx", "build" | "bake", ..]) if has(&["--push"]) => Some(Publish),
        ("gh", ["issue", "create", ..] | ["pr" | "issue", "comment", ..]) => Some(Message),
        // A pull request from the Orbi's own branch is everyday coding work; one into another
        // repository (`--repo`) writes to other people in the user's name.
        ("gh", ["pr", "create", ..]) if has(&["--repo", "-R"]) => Some(Message),
        ("npm" | "pnpm" | "bun", ["publish", ..])
        | ("yarn", ["publish", ..] | ["npm", "publish", ..])
        | ("gem", ["push", ..])
        | ("twine", ["upload", ..])
        | ("firebase" | "fly" | "flyctl", ["deploy", ..])
        | ("wrangler", ["deploy" | "publish", ..] | ["pages", "deploy", ..])
        | ("railway", ["up", ..])
        | ("vercel", ["promote", ..])
        | ("gh", ["release", "create" | "upload", ..]) => Some(Publish),
        // `--draft=false` and `--draft false` publish a draft release.
        ("gh", ["release", "edit", ..])
            if has(&["--draft=false"])
                || rest.windows(2).any(|pair| pair == ["--draft", "false"]) =>
        {
            Some(Publish)
        }
        ("cargo", ["publish", ..]) => Some(Publish),
        ("gh", ["repo", "create", ..]) if has(&["--public"]) => Some(Publish),
        ("gh", ["gist", "create", ..]) if has(&["--public", "-p"]) => Some(Publish),
        ("gh", ["repo", "edit", ..]) if value("--visibility", "public") => Some(Publish),
        ("npm" | "pnpm", ["unpublish", ..]) => Some(Delete),
        ("gh", ["api", ..]) if deletes_by_http(rest) => Some(Delete),
        ("netlify", ["deploy", ..]) if has(&["--prod", "-p"]) => Some(Publish),
        ("vercel", words)
            if !matches!(
                words.first(),
                Some(&("build" | "pull" | "env" | "ls" | "list" | "logs" | "inspect"))
            ) && (has(&["--prod"]) || value("--target", "production")) =>
        {
            Some(Publish)
        }
        ("stripe", words)
            if has(&["--live"])
                && words.iter().any(|word| {
                    matches!(*word, "create" | "confirm" | "capture" | "pay" | "post")
                }) =>
        {
            Some(Money)
        }
        ("mail" | "mailx" | "mutt" | "sendmail" | "msmtp" | "swaks", words)
            if words.iter().any(|word| word.contains(['@', '$']))
                || has(&["-s"])
                || matches!(head, "sendmail" | "msmtp") && has(&["-t"]) =>
        {
            Some(Message)
        }
        _ => None,
    };
    // A push to a registry that is clearly this computer or a private network is private.
    let local_registry = matches!(head, "docker" | "podman")
        && words
            .iter()
            .skip(1)
            .find(|word| !word.starts_with('-') && !matches!(**word, "push" | "image" | "buildx"))
            .is_some_and(|image| private_registry(image));
    found.map(|reason| (reason, reason == Publish && (draft || local_registry)))
}

/// Whether an image name starts with a registry on this computer or in a private network
/// (`localhost:5000/app`, `registry.local/app`, `10.0.0.5:5000/app`). Anything else (a name
/// without a host is Docker Hub) is public.
fn private_registry(image: &str) -> bool {
    let Some((host, _)) = image.split_once('/') else {
        return false;
    };
    let name = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    if name == "localhost"
        || name.ends_with(".local")
        || name.ends_with(".internal")
        || name.ends_with(".lan")
    {
        return true;
    }
    name.parse::<std::net::Ipv4Addr>()
        .is_ok_and(|ip| ip.is_loopback() || ip.is_private())
}

/// `-X DELETE`, `-sXDELETE`, `--request=DELETE`, `--method DELETE`.
fn deletes_by_http(rest: &[&str]) -> bool {
    let flag = |token: &str| {
        matches!(token, "--request" | "--method")
            || token.starts_with('-') && !token.starts_with("--") && token.ends_with('X')
    };
    rest.windows(2)
        .any(|pair| flag(pair[0]) && pair[1].eq_ignore_ascii_case("DELETE"))
        || rest.iter().any(|token| {
            let lower = token.to_ascii_lowercase();
            matches!(lower.as_str(), "--request=delete" | "--method=delete")
                || !token.starts_with("--") && token.starts_with('-') && token.ends_with("XDELETE")
        })
}

/// The command `ssh [flags] host [flags] command…` runs on the host; empty for a login.
fn ssh_command(rest: &[&str]) -> String {
    let mut host = false;
    let mut at = 0;
    while let Some(token) = rest.get(at) {
        if let Some(flags) = token.strip_prefix('-') {
            // A flag that takes a value takes the rest of its group or the next word.
            let value = flags.find(|ch| "BbcDEeFIiJLlmOoPpQRSWw".contains(ch));
            at += usize::from(value.is_some_and(|value| value + 1 == flags.len()));
        } else if std::mem::replace(&mut host, true) {
            break;
        }
        at += 1;
    }
    rest.get(at..).unwrap_or_default().join(" ")
}

/// A command name the classifier cannot read (`$x -rf ~/Docs`, or the leftover
/// ` -rf ~/Docs` after `$(printf rm)`) could be an `rm`. Ask when it has recursive or
/// force flags and a target, or a target that looks like a path.
fn unresolved_remove(head: &str, rest: &[&str], segment: &str) -> Option<Hit> {
    // A quoted `"$(printf rm)" -rf x` leaves the flags glued to a leading space.
    let head = head.trim_start();
    let unresolved = head.starts_with('$') && !head.contains('/') || head.starts_with('-');
    if !unresolved {
        return None;
    }
    let args: Vec<&str> = head
        .split_whitespace()
        .filter(|_| head.starts_with('-'))
        .chain(rest.iter().copied())
        .collect();
    let forceful = args.iter().any(|arg| {
        matches!(*arg, "--recursive" | "--force")
            || arg
                .strip_prefix('-')
                .is_some_and(|flags| !flags.starts_with('-') && flags.contains(['r', 'R', 'f']))
    });
    let targets: Vec<&str> = args
        .iter()
        .copied()
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    let path_like = targets
        .iter()
        .any(|arg| arg.contains('/') || arg.starts_with(['~', '.']));
    ((forceful || path_like) && !targets.is_empty())
        .then(|| Hit::targeted(Delete, segment, &targets, path_target))
}

/// `find <relative dirs> -name <build folder> [-type d] [-prune] -delete` or `… -exec rm … {} +`
/// and nothing else.
fn simple_build_find(rest: &[&str], end: usize) -> bool {
    let (roots, tail) = rest.split_at(end.min(rest.len()));
    if roots.is_empty()
        || !roots.iter().all(|root| {
            !root.starts_with(['/', '~', '$', '-'])
                && !root.contains("..")
                && !root.contains(['$', '`'])
        })
    {
        return false;
    }
    let mut at = 0;
    let mut named = false;
    let mut typed = false;
    let mut pruned = false;
    loop {
        match tail.get(at) {
            Some(&"-name")
                if !named
                    && tail
                        .get(at + 1)
                        .is_some_and(|name| BUILD_DIRS.contains(name)) =>
            {
                named = true;
                at += 2;
            }
            Some(&"-type") if !typed && tail.get(at + 1) == Some(&"d") => {
                typed = true;
                at += 2;
            }
            Some(&"-prune") if !pruned => {
                pruned = true;
                at += 1;
            }
            _ => break,
        }
    }
    if !named {
        return false;
    }
    match tail.get(at..) {
        Some(["-delete"]) => true,
        Some([exec, command, args @ .., end])
            if matches!(*exec, "-exec" | "-execdir")
                && REMOVE.contains(&command.rsplit('/').next().unwrap_or(command))
                && matches!(*end, ";" | "+")
                && args.iter().all(|arg| arg.starts_with('-') || *arg == "{}") =>
        {
            true
        }
        _ => false,
    }
}

/// Folders whose contents are build output: removing them loses nothing that cannot be built.
const BUILD_DIRS: &[&str] = &[
    "dist",
    "build",
    "node_modules",
    "target",
    ".next",
    "__pycache__",
    ".cache",
    ".turbo",
    ".parcel-cache",
    ".venv",
    "venv",
    "coverage",
    "out",
    ".pytest_cache",
];

/// Below `/tmp`, below the temporary folder of the user (`$TMPDIR`, `/var/folders/…/T`), in the
/// Orbi's own workspace and state folders, and a relative build output folder of the project.
fn free_to_delete(path: &str) -> bool {
    // A variable, a substitution or a `..` after a free prefix can lead anywhere (`/tmp/$x`,
    // `/tmp/../home`): the text no longer tells where it points, so it is not free.
    if path.contains(['$', '`', '(', ')', '\n', '\\']) || path.contains("..") {
        return false;
    }
    if under_tmp(path) {
        return true;
    }
    let mut components: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                if components.pop().is_none() {
                    return false;
                }
            }
            _ => components.push(part),
        }
    }
    let literal = |path: &str| !path.contains(['$', '*', '?', '`', '~']);
    match components.as_slice() {
        // `/var/folders/xx/yyyy/T/x` (also below `/private`)
        ["var", "folders", _, _, "T", _, ..] | ["private", "var", "folders", _, _, "T", _, ..]
            if path.starts_with('/') =>
        {
            true
        }
        ["private", "tmp", _, ..] if path.starts_with('/') => true,
        // The Orbi's own workspace and state.
        ["orbitbot", _, _, ..] if path.starts_with('/') && literal(path) => true,
        _ if !path.starts_with(['/', '~', '$']) && !path.contains("..") => {
            components.iter().any(|part| BUILD_DIRS.contains(part))
        }
        _ => false,
    }
}

fn under_tmp(path: &str) -> bool {
    if !path.starts_with('/') {
        return false;
    }
    let mut components = Vec::new();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                components.pop();
            }
            _ => components.push(part),
        }
    }
    components.len() > 1 && components[0] == "tmp"
}

pub(super) fn path_target(path: &str) -> Vec<String> {
    let trimmed = path.trim_end_matches('/');
    let last = trimmed.rsplit('/').next().unwrap_or(trimmed);
    let mut spellings = Vec::new();
    for spelling in [path, trimmed, last] {
        if !spelling.is_empty() && !spellings.contains(&spelling) {
            spellings.push(spelling);
        }
    }
    spellings.into_iter().map(str::to_owned).collect()
}

fn strip_http(text: &str) -> &str {
    for prefix in ["https://", "http://"] {
        if text
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        {
            return &text[prefix.len()..];
        }
    }
    text
}

fn host_target(host: &str) -> Vec<String> {
    let name = strip_http(host)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    vec![host.into(), name.into()]
}

fn looks_like_host(value: &str) -> bool {
    if value.starts_with("http://") || value.starts_with("https://") {
        return true;
    }
    let name = value.split('/').next().unwrap_or_default();
    let host = if let Some((host, port)) = name.split_once(':') {
        if port.is_empty() || !port.bytes().all(|ch| ch.is_ascii_digit()) {
            return false;
        }
        host
    } else {
        name
    };
    host.split_once('.').is_some_and(|(first, rest)| {
        !first.is_empty()
            && !rest.is_empty()
            && first.chars().all(|ch| ascii_word(ch) || ch == '-')
            && rest
                .chars()
                .all(|ch| ascii_word(ch) || ch == '-' || ch == '.')
    })
}

fn local_host(value: &str) -> bool {
    let value = strip_http(value);
    if let Some((address, tail)) = value
        .strip_prefix('[')
        .and_then(|value| value.split_once(']'))
    {
        return address.len() == 3
            && address
                .parse::<std::net::Ipv6Addr>()
                .is_ok_and(|ip| ip.is_loopback())
            && (tail.is_empty() || tail.starts_with([':', '/']));
    }
    let host = value.split([':', '/']).next().unwrap_or_default();
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_unspecified() || ip.octets() == [127, 0, 0, 1])
}

/// A `curl`/`wget` that sends a file, a secret, unseen content or any data to a messaging API, to
/// a host that is not this computer.
fn upload_hit(head: &str, rest: &[&str], segment: &str) -> Option<Hit> {
    if !matches!(head, "curl" | "wget")
        || !rest.iter().any(|token| upload_flag(head, token))
        || !(messaging_api(rest) || sends_local_data(head, rest))
    {
        return None;
    }
    // The URL is the host (`a.zip` looks like one too, but names a file).
    let mut hosts: Vec<_> = rest
        .iter()
        .copied()
        .filter(|token| token.starts_with("http://") || token.starts_with("https://"))
        .collect();
    if hosts.is_empty() {
        hosts = rest
            .iter()
            .copied()
            .filter(|token| looks_like_host(token))
            .collect();
    }
    (hosts.is_empty() || !hosts.iter().all(|host| local_host(host)))
        .then(|| Hit::targeted(Message, segment, &hosts, host_target))
}

/// Known APIs and webhooks that send a message (mail, chat): any data sent to them is a message.
const MESSAGING_APIS: &[&str] = &[
    "hooks.slack.com",
    "slack.com/api/chat",
    "api.telegram.org",
    "discord.com/api/webhooks",
    "discordapp.com/api/webhooks",
    "api.mailgun.net",
    "api.sendgrid.com",
    "api.postmarkapp.com",
    "api.resend.com",
    "api.brevo.com",
    "api.sendinblue.com",
    "api.mailjet.com",
    "api.sparkpost.com",
    "api.twilio.com",
    "api.pushover.net",
    "ntfy.sh",
    "graph.microsoft.com",
    "gmail.googleapis.com",
    "outlook.office.com/webhook",
    "webhook.office.com",
    "chat.googleapis.com",
    "graph.facebook.com",
    "api.line.me",
];

fn messaging_api(rest: &[&str]) -> bool {
    rest.iter().any(|token| {
        let lower = token.to_ascii_lowercase();
        MESSAGING_APIS.iter().any(|api| lower.contains(api))
    })
}

/// A `$VARIABLE` whose name says it holds a secret.
fn secret_variable(text: &str) -> bool {
    text.split('$').skip(1).any(|tail| {
        let tail = tail.strip_prefix('{').unwrap_or(tail);
        let name = tail
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"]
            .iter()
            .any(|word| name.contains(word))
    })
}

/// Whether `curl`/`wget` sends a local file or a secret: `-T file`, `-d @file`, `-F x=@file`,
/// `--data-binary @-`, `--post-file`, or a `$TOKEN`-like variable in the data. Plain inline data
/// to an API is an ordinary request.
fn sends_local_data(head: &str, rest: &[&str]) -> bool {
    // Content nobody has seen: a file, a secret, the output of a command.
    let unseen = |value: &str, urlencode: bool| {
        value.starts_with('@')
            || value.contains("=@")
            || value.contains("=<")
            || urlencode && value.contains('@')
            || secret_variable(value)
            || value.contains("$(")
            || value.contains('`')
    };
    // The short options of curl that take a value (the rest of the group, or the next word).
    const CURL_VALUED: &str = "AbcCDeEHKmoQruUwxXyYz";
    let mut index = 0;
    while index < rest.len() {
        let token = rest[index];
        index += 1;
        let next = rest.get(index).copied().unwrap_or_default();
        if head == "wget" {
            let lower = token.to_ascii_lowercase();
            if lower.starts_with("--post-file") || lower.starts_with("--body-file") {
                return true;
            }
            if (lower.starts_with("--post-data") || lower.starts_with("--body-data"))
                && unseen(
                    token.split_once('=').map_or(next, |(_, value)| value),
                    false,
                )
            {
                return true;
            }
            continue;
        }
        if token == "-T" || token.starts_with("--upload-file") {
            return true;
        }
        if let Some(long) = token.strip_prefix("--") {
            let (name, glued) = long
                .split_once('=')
                .map_or((long, None), |(name, glued)| (name, Some(glued)));
            let data = name.starts_with("data") || name == "json" || name.starts_with("form");
            let valued = data
                || matches!(
                    name,
                    "header"
                        | "output"
                        | "user"
                        | "request"
                        | "url"
                        | "cookie"
                        | "referer"
                        | "user-agent"
                        | "proxy"
                        | "max-time"
                        | "write-out"
                        | "cacert"
                        | "cert"
                        | "key"
                        | "resolve"
                        | "retry"
                        | "connect-timeout"
                );
            if data && unseen(glued.unwrap_or(next), name == "data-urlencode") {
                return true;
            }
            if valued && glued.is_none() {
                index += 1;
            }
            continue;
        }
        // A group of short options: `-sd @f`, `-sT f`, `-sSLF f=@x`, `-fsSLd@f`.
        let Some(group) = token.strip_prefix('-').filter(|group| !group.is_empty()) else {
            continue;
        };
        for (at, ch) in group.char_indices() {
            let value_in_group = &group[at + ch.len_utf8()..];
            if "dF".contains(ch) {
                let value = if value_in_group.is_empty() {
                    index += 1;
                    next
                } else {
                    value_in_group
                };
                if unseen(value, false) {
                    return true;
                }
                break;
            }
            if ch == 'T' {
                return true;
            }
            if CURL_VALUED.contains(ch) {
                if value_in_group.is_empty() {
                    index += 1;
                }
                break;
            }
        }
    }
    false
}

fn upload_flag(head: &str, token: &str) -> bool {
    if head == "wget" {
        return [
            "--post",
            "--body",
            "--method=post",
            "--method=put",
            "--method=patch",
        ]
        .iter()
        .any(|prefix| token.to_ascii_lowercase().starts_with(prefix));
    }
    matches!(token, "-d" | "-F" | "-T" | "--upload-file" | "--json")
        || token.starts_with("--data")
        || token.starts_with("--form")
        // A group of short options (`-sd`, `-sSLT`): the value is read by `sends_local_data`.
        || token.strip_prefix('-').is_some_and(|flags| {
            flags
                .chars()
                .take_while(|ch| ch.is_ascii_alphabetic())
                .any(|ch| "dFT".contains(ch))
        })
}

pub(crate) fn uses_secrets(command: &str) -> bool {
    let env_prefix = |at| {
        at == 0 || command[..at].ends_with(|ch: char| ch.is_whitespace() || "/'\"=:<>".contains(ch))
    };
    let env_suffix = |ch: char| ch.is_whitespace() || "'\"<>;|&)".contains(ch);
    let private_dirs = ["/.ssh", "/.aws"].iter().any(|dir| {
        command.match_indices(dir).any(|(at, _)| {
            let before = &command[..at];
            let home = ["/home/", concat!("/", "Users", "/")].iter().any(|prefix| {
                before.rsplit_once(prefix).is_some_and(|(_, user)| {
                    !user.is_empty() && user.chars().all(|ch| ascii_word(ch) || ".-".contains(ch))
                })
            });
            (home
                || ["~", "$HOME", "/root"]
                    .iter()
                    .any(|root| before.ends_with(root)))
                && !command[at + dir.len()..].starts_with(ascii_word)
        })
    });
    command
        .match_indices("secrets.env")
        .any(|(at, term)| env_prefix(at) && !command[at + term.len()..].starts_with(ascii_word))
        || command.match_indices(".env").any(|(at, term)| {
            if !env_prefix(at) {
                return false;
            }
            let tail = &command[at + term.len()..];
            tail.is_empty()
                || tail.starts_with(env_suffix)
                || tail.strip_prefix('.').is_some_and(|ext| {
                    let after = ext.trim_start_matches(|ch| ascii_word(ch) || ".-".contains(ch));
                    after.len() < ext.len() && (after.is_empty() || after.starts_with(env_suffix))
                })
        })
        || command
            .match_indices(".pem")
            .any(|(at, term)| !command[at + term.len()..].starts_with(ascii_word))
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"]
            .iter()
            .any(|term| has_word(command, term))
        || private_dirs
        || word_tails(command, "security").any(|tail| {
            tail.starts_with(char::is_whitespace)
                && ["find-", "dump-"]
                    .iter()
                    .any(|prefix| tail.trim_start().starts_with(prefix))
        })
        || command.split('$').skip(1).any(|tail| {
            let tail = tail.strip_prefix('{').unwrap_or(tail);
            let variable = tail;
            let end = variable
                .find(|ch: char| !ch.is_ascii_alphabetic() && ch != '_')
                .unwrap_or(variable.len());
            contains_any(
                &variable[..end],
                &["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD"],
            )
        })
}
