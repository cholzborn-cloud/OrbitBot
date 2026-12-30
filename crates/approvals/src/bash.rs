use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ascii_word, ask, contains_any,
    has_word, spelling, word_tails,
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
    pub(super) fn may_delete(self, path: &str) -> bool {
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
    let _session = Session::start();
    let started = started_scripts(command);
    let risk = super::merge(
        std::iter::once(classify_bash_in(command, Place::Shared))
            .chain(started.iter().map(|script| script.risk(Place::Shared))),
    );
    show_command(risk, command)
}

pub(super) fn classify_bash_in(command: &str, place: Place) -> Risk {
    classify_text(command, place, true)
}

/// A part of a command whose whole was read by `classify_bash_in`: other ways of writing need the
/// whole, which tells a list or a pattern from a command.
pub(super) fn classify_part(command: &str, place: Place) -> Risk {
    classify_text(command, place, false)
}

fn classify_text(command: &str, place: Place, whole: bool) -> Risk {
    let _session = Session::start();
    if command.len() > MAX_INPUT {
        return unclear(command);
    }
    // What a here-document writes is left out of the reading below, but not out of the card
    // (`show_command`).
    let stripped = plain_quotes(&strip_data_heredocs(command));
    let command = stripped.as_str();
    // A link made in the same command can lead anywhere: below `/tmp` is then no safe place.
    let place = if place == Place::Shared && makes_symlink(command) {
        Place::Away
    } else {
        place
    };
    let mut hits = classify_command(command, 0, place);
    hits.extend(script_hits(command, 0, place));
    if whole {
        spelled_hits(command, 0, place, &mut hits);
    }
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
    risk_of(hits, command, command.chars().count() > 100)
}

/// The most characters of a command in the details of a card.
const SHOWN: usize = 6000;

/// The command as the details of a card show it: login details stay covered, and of a very long one
/// the middle is left out. The first line says so, since the user allows what he does not see there.
pub(super) fn shown_whole(command: &str) -> String {
    let covered = super::cover::cover_secrets(command.trim());
    let count = covered.chars().count();
    if count <= SHOWN {
        return covered;
    }
    let end = SHOWN / 3;
    let start: String = covered.chars().take(SHOWN - end).collect();
    let tail: String = covered.chars().skip(count - end).collect();
    let left = count - SHOWN;
    format!("[Gekürzt: In der Mitte fehlen {left} Zeichen]\n{start}\n[…]\n{tail}")
}

/// `risk` with the whole `command` in its details when it sends, publishes or pays, or when a
/// here-document holds what it is about: the card has to show what goes out, not only where to.
/// Every route puts its answer through this last, with the command as it was given: the reading
/// itself leaves the content out.
pub(super) fn show_command(risk: Risk, command: &str) -> Risk {
    let goes_out = super::risk_reasons(&risk)
        .iter()
        .any(|reason| matches!(reason, Money | Publish | Message));
    let parts = super::parts_of(&risk);
    let Risk::Ask {
        reason, kind, text, ..
    } = &risk
    else {
        return risk;
    };
    // Only where no "Immer erlauben" exists: a rule's words must not match what a file holds.
    if reason.can_be_always_allowed()
        || kind.ends_with(":unklar")
        || command.len() > MAX_INPUT
        || !(goes_out || strip_data_heredocs(command) != command)
        || text.ends_with(&format!(": {}", command.trim()))
    {
        return risk;
    }
    ask(*reason, kind, text, Some(shown_whole(command)), parts)
}

/// The card for what was found in `command`, with its whole text in the details when `shown`.
fn risk_of(mut hits: Vec<Hit>, command: &str, shown: bool) -> Risk {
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
    let (subject, reworded) = card_subject(&hits, command);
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
    // A reworded card keeps the command readable in its details.
    let detail = (shown || reworded).then(|| command.trim().to_string());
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
fn card_subject(hits: &[Hit], command: &str) -> (String, bool) {
    let mut reworded = false;
    let mut said: Vec<String> = Vec::new();
    for hit in hits.iter().filter(|hit| hit.part.reason.asks_by_default()) {
        let subject = hit.subject.trim();
        let words = plain_subject(hit.part.reason, subject);
        reworded |= words.is_some();
        let words = words.unwrap_or_else(|| subject.into());
        if !words.is_empty() && !said.contains(&words) {
            said.push(words);
        }
    }
    let subjects: Vec<&str> = said.iter().map(String::as_str).collect();
    let whole = |reason| match plain_subject(reason, command.trim()) {
        Some(words) => (words, true),
        None => (command.into(), false),
    };
    let Some(top) = hits.first() else {
        return (command.into(), false);
    };
    if !top.part.reason.asks_by_default() || subjects.is_empty() {
        return whole(top.part.reason);
    }
    if let [only] = subjects.as_slice() {
        return ((*only).into(), reworded);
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
    (text, reworded)
}

/// A subject in plain words where the command text would only show technique: a forced push
/// names the branch it overwrites, and a variable is never shown as if it were the target.
fn plain_subject(reason: RiskReason, subject: &str) -> Option<String> {
    if reason == Delete
        && let Some(words) = overwritten_branch(subject)
    {
        return Some(words);
    }
    let mut out = String::new();
    let mut unknown = false;
    let mut chars = subject.chars().peekable();
    while let Some(ch) = chars.next() {
        let next = chars.peek().copied();
        let close = match (ch, next) {
            ('$', Some('{')) => Some('}'),
            ('$', Some('(')) => Some(')'),
            ('`', _) => Some('`'),
            ('$', Some(next)) if next.is_ascii_alphanumeric() || next == '_' || next == '@' => {
                while chars
                    .peek()
                    .is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '@')
                {
                    chars.next();
                }
                unknown = true;
                out.push('…');
                continue;
            }
            _ => None,
        };
        let Some(close) = close else {
            out.push(ch);
            continue;
        };
        if ch == '$' {
            chars.next();
        }
        let mut depth = 0;
        for inner in chars.by_ref() {
            if inner == close && depth == 0 {
                break;
            }
            depth +=
                i32::from(close == ')' && inner == '(') - i32::from(inner == ')' && close == ')');
        }
        unknown = true;
        out.push('…');
    }
    unknown.then(|| format!("Ziel steht erst beim Ausführen fest: {out}"))
}

/// What a `git push` that forces or deletes takes away.
fn overwritten_branch(subject: &str) -> Option<String> {
    let tokens = tokenize(strip_keywords(subject));
    let words: Vec<&str> = tokens
        .iter()
        .map(String::as_str)
        .skip_while(|token| assignment(token))
        .collect();
    if words.first() != Some(&"git") {
        return None;
    }
    let at = words.iter().position(|word| *word == "push")?;
    let rest = &words[at + 1..];
    let flag = |word: &str| {
        word == "--force"
            || word == "--mirror"
            || word == "--delete"
            || word.starts_with("--force-with-lease")
            || word.starts_with('-') && !word.starts_with("--") && word.contains(['f', 'd'])
    };
    let operands: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|w| !w.starts_with('-'))
        .collect();
    let refspec = operands.get(1).copied();
    if !rest.iter().any(|word| flag(word))
        && !refspec.is_some_and(|spec| spec.starts_with(['+', ':']))
    {
        return None;
    }
    let leased = rest
        .iter()
        .find_map(|word| word.strip_prefix("--force-with-lease="))
        .map(|lease| lease.split(':').next().unwrap_or(lease));
    let branch = refspec
        .map(|spec| spec.trim_start_matches('+'))
        .map(|spec| spec.rsplit(':').next().unwrap_or(spec))
        .or(leased)
        .map(|branch| branch.trim_start_matches("refs/heads/"))
        .filter(|branch| {
            !branch.is_empty()
                && branch
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || "-_./".contains(ch))
        });
    Some(match branch {
        Some(branch) if branch != "HEAD" => {
            format!("bisherigen Stand auf dem Git-Server (Zweig {branch})")
        }
        _ => "bisherigen Stand auf dem Git-Server".into(),
    })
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
pub(super) fn heredoc_bodies_of(command: &str) -> Vec<String> {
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
        "subprocess.getoutput(",
        "subprocess.getstatusoutput(",
        "execSync(",
        "execFile(",
        "execFileSync(",
        "spawnSync(",
        "spawn(",
        "exec(",
        "system(",
        "popen(",
    ];
    // The same calls under the name an import gave them.
    let (mut dotted, mut bare) = super::mac::imported_calls(
        command,
        "subprocess",
        &[
            "run",
            "call",
            "Popen",
            "check_call",
            "check_output",
            "getoutput",
            "getstatusoutput",
        ],
    );
    let (os_dotted, os_bare) = super::mac::imported_calls(command, "os", &["system", "popen"]);
    dotted.extend(os_dotted);
    bare.extend(os_bare);
    let calls = CALLS
        .iter()
        .map(|call| (*call, false))
        .chain(dotted.iter().map(|call| (call.as_str(), false)))
        .chain(bare.iter().map(|call| (call.as_str(), true)));
    let mut found = Vec::new();
    for (call, bare) in calls {
        for (at, _) in command.match_indices(call) {
            if command[..at]
                .chars()
                .next_back()
                .is_some_and(|ch| ascii_word(ch) || bare && ch == '.')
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

const AWK: &[&str] = &["awk", "gawk", "mawk", "nawk"];

/// The string that starts at the quote `text` begins with, and what follows it.
fn string_at(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    let (_, quote) = chars.next().filter(|(_, ch)| matches!(ch, '"' | '\''))?;
    let mut out = String::new();
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            out.extend(chars.next().map(|(_, ch)| ch));
        } else if ch == quote {
            return Some((out, &text[at + 1..]));
        } else {
            out.push(ch);
        }
    }
    None
}

/// The commands awk pipes to or reads from: `print | "sort"`, `"date" | getline`.
fn awk_pipes(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find('"') {
        let Some((text, tail)) = string_at(&rest[at..]) else {
            break;
        };
        let before = rest[..at].trim_end().trim_end_matches('&');
        let read = tail.trim_start().strip_prefix('|').is_some_and(|tail| {
            tail.trim_start_matches('&')
                .trim_start()
                .starts_with("getline")
        });
        if read || before.ends_with('|') && !before.ends_with("||") {
            found.push(text);
        }
        rest = tail;
    }
    found
}

/// `system "rm", "x"`, `exec qw(rm x)` and `qx(…)`, `%x(…)`: Perl and Ruby need no brackets.
fn bare_calls(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for call in ["system", "exec", "qx", "%x"] {
        for (at, _) in code.match_indices(call) {
            if !spend(1) {
                return found;
            }
            let before = code[..at].chars().next_back();
            if before.is_some_and(|ch| ascii_word(ch) || "$@%.".contains(ch)) {
                continue;
            }
            let rest = &code[at + call.len()..];
            let blank = rest.starts_with([' ', '\t']);
            let mut rest = rest.trim_start();
            let words = rest.strip_prefix("qw").or_else(|| rest.strip_prefix("%w"));
            let bracketed = matches!(call, "qx" | "%x").then_some(rest).or(words);
            if let Some(text) = bracketed {
                let mut chars = text.chars();
                let end = match chars.next() {
                    Some('(') => ')',
                    Some('{') => '}',
                    Some('[') => ']',
                    Some(ch) if ch.is_ascii_punctuation() => ch,
                    _ => continue,
                };
                found.extend(chars.as_str().split_once(end).map(|(text, _)| text.into()));
                continue;
            }
            let mut strings = Vec::new();
            while let Some((text, tail)) = string_at(rest).filter(|_| blank) {
                strings.push(text);
                rest = tail
                    .trim_start()
                    .strip_prefix(',')
                    .unwrap_or("")
                    .trim_start();
            }
            if !strings.is_empty() {
                found.push(strings.join(" "));
            }
        }
    }
    found
}

/// The commands in backticks of a Perl, Ruby or PHP text. One word alone is a word in a text.
fn in_backticks(code: &str) -> Vec<String> {
    code.split('`')
        .skip(1)
        .step_by(2)
        .filter(|text| text.trim().contains(' '))
        .map(String::from)
        .collect()
}

/// What `trap '…' EXIT` runs later. Clearing away what `mktemp` made in the same command is left
/// out: nothing else was in it.
fn trap_script(rest: &[String], command: &str) -> Option<String> {
    let script = rest.iter().find(|word| *word != "--")?;
    if script.starts_with('-') || script.is_empty() {
        return None;
    }
    let made = |word: &str| {
        let name = word.strip_prefix('$').unwrap_or("");
        let name = name
            .strip_prefix('{')
            .and_then(|name| name.strip_suffix('}'))
            .unwrap_or(name);
        !name.is_empty()
            && name.chars().all(ascii_word)
            && command.matches(&format!("{name}=")).count() == 1
            && ["$(mktemp", "\"$(mktemp"]
                .iter()
                .any(|call| command.contains(&format!("{name}={call}")))
    };
    let clears = |part: &String| {
        let words = tokenize(part);
        let mut paths = words.iter().skip(1).filter(|word| !word.starts_with('-'));
        words.first().is_some_and(|head| head == "rm")
            && paths.clone().next().is_some()
            && paths.all(|path| made(path))
    };
    let parts = segments(script);
    if !parts.iter().any(clears) {
        return Some(script.clone());
    }
    let left: Vec<String> = parts.into_iter().filter(|part| !clears(part)).collect();
    Some(left.join("; "))
}

/// Whether a database client is told to drop, delete or truncate.
pub(super) fn sql_deletes(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["drop", "truncate"]
        .iter()
        .any(|word| has_word(&lower, word))
        || word_tails(&lower, "delete").any(|tail| tail.trim_start().starts_with("from"))
}

/// The client programs of databases whose words are read.
const DB_CLIENTS: &[&str] = &[
    "psql",
    "mysql",
    "mariadb",
    "sqlite3",
    "mongosh",
    "mongo",
    "redis-cli",
];

/// A SQLite database is a file: in the Orbi's own area it is the Orbi's own, like `rm app.db` there.
/// Inside another command (`docker exec web sqlite3 …`) it may be somebody else's.
fn own_database(client: &str, depth: usize, place: Place) -> bool {
    client == "sqlite3" && depth == 0 && place == Place::Own
}

/// Whether the words of a database client delete something, each in its own language.
fn db_deletes(client: &str, words: &[String]) -> bool {
    match client {
        "redis-cli" => {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let valued = [
                "-h",
                "-p",
                "-s",
                "-a",
                "-u",
                "-n",
                "-r",
                "-i",
                "-d",
                "-D",
                "-t",
                "--user",
                "--pass",
                "--cacert",
                "--cacertdir",
                "--cert",
                "--key",
                "--sni",
            ];
            operands(&words, &valued)
                .first()
                .is_some_and(|word| redis_deletes(word))
        }
        "mongosh" | "mongo" => words.iter().any(|word| mongo_deletes(word)),
        _ => words.iter().any(|word| sql_deletes(word)),
    }
}

/// The same for a here-document: `redis-cli` reads one command a line.
fn db_text_deletes(client: &str, text: &str) -> bool {
    match client {
        "redis-cli" => text.lines().any(redis_deletes),
        "mongosh" | "mongo" => mongo_deletes(text),
        _ => sql_deletes(text),
    }
}

fn redis_deletes(command: &str) -> bool {
    command.split_whitespace().next().is_some_and(|word| {
        ["flushall", "flushdb", "del", "unlink"]
            .iter()
            .any(|name| word.eq_ignore_ascii_case(name))
    })
}

fn mongo_deletes(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "dropdatabase(",
        "deletemany(",
        "deleteone(",
        "findoneanddelete(",
        ".remove(",
        ".drop(",
    ]
    .iter()
    .any(|call| lower.contains(call))
}

/// Commands that take a here-document as plain data, not as a script.
const DATA_SINKS: &[&str] = &[
    "cat", "tee", "botctl", "gh", "git", "curl", "wget", "kubectl", "base64", "sort", "uniq", "wc",
    "head", "tail", "tr", "cut", "jq", "yq", "grep", "rg", "awk", "sed", "mail", "mailx",
    "sendmail", "msmtp", "column", "fold", "fmt", "xxd", "tac", "rev", "diff", "cmp", "patch",
];

/// Programs that run the code they are given as text.
pub(super) fn interpreter(name: &str) -> bool {
    name.starts_with("python")
        || matches!(
            name,
            "node"
                | "nodejs"
                | "deno"
                | "bun"
                | "tsx"
                | "ts-node"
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

/// Whether a line ends a here-document (`<<-` allows tabs in front of the delimiter).
fn ends_heredoc(line: &str, word: &str, dash: bool) -> bool {
    let line = if dash {
        line.trim_start_matches('\t')
    } else {
        line
    };
    line == word
}

/// The quote still open after `text`, read like the shell reads it (`\\` escapes, `#` comments), and
/// whether the text ends inside a comment or right after a backslash.
fn left_open(text: &str, mut quote: Option<char>) -> (Option<char>, bool) {
    // `$'…'` is kept as `$`: it ends at `'`, but a backslash escapes in it.
    let mut chars = text.chars();
    let mut word_start = true;
    let mut dollar = false;
    while let Some(ch) = chars.next() {
        let ansi = std::mem::replace(&mut dollar, ch == '$');
        match quote {
            Some(end) if ch == end && end != '$' || end == '$' && ch == '\'' => quote = None,
            None | Some('"' | '$') if ch == '\\' => {
                if chars.next().is_none() {
                    return (quote, true);
                }
            }
            None if ch == '#' && word_start => return (None, true),
            None if ch == '\'' && ansi => quote = Some('$'),
            None if matches!(ch, '\'' | '"') => quote = Some(ch),
            _ => {}
        }
        word_start = quote.is_none() && (ch.is_whitespace() || ";|&()".contains(ch));
    }
    (quote, false)
}

/// `$'it\'s'` as `$'it'\''s'`: only in `$'…'` a backslash escapes the closing quote. The readers
/// know plain quotes, and one read as still open would hide every command after it.
pub(super) fn plain_quotes(command: &str) -> String {
    if !command.contains("$'") || !command.contains("\\'") {
        return command.to_string();
    }
    let mut out = String::with_capacity(command.len() + 8);
    let mut quote = None;
    let mut ansi = false;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' && (quote != Some('\'') || ansi) {
            match chars.next() {
                Some('\'') if ansi => out.push_str("'\\''"),
                escaped => {
                    out.push(ch);
                    out.extend(escaped);
                }
            }
            continue;
        }
        if quote == Some(ch) {
            quote = None;
            ansi = false;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            ansi = ch == '\'' && out.ends_with('$') && !out.ends_with("\\$");
            quote = Some(ch);
        }
        out.push(ch);
    }
    out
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
    // The quote an earlier line left open: `<<` in it is plain text.
    let mut quote = None;
    while let Some(line) = lines.next() {
        let opened = quote;
        quote = left_open(line, quote).0;
        let Some(operators) = heredoc_operators(line).filter(|found| !found.is_empty()) else {
            out.push(line.to_string());
            continue;
        };
        let start = operators[0].0;
        // In a quote or a comment, or after a backslash, `<<` starts nothing.
        if left_open(&line[..start], opened) != (None, false) {
            out.push(line.to_string());
            continue;
        }
        let before = &line[..start];
        let after = &line[operators.last().map_or(start, |last| last.1)..];
        let head = piped_segments(before)
            .pop()
            .map(|(segment, _)| tokenize(strip_keywords(&segment)))
            .and_then(|tokens| {
                let (head, rest) = super::macrun::strip_wrappers(&tokens).words.split_first()?;
                let head = head.rsplit('/').next().unwrap_or(head).to_string();
                // `kubectl exec -i pod -- psql <<EOF`: the text goes to the command in there.
                let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
                container_command(&head, &rest, Place::Away)
                    .is_none()
                    .then_some(head)
            });
        let sink = head.is_some_and(|head| DATA_SINKS.contains(&head.as_str()))
            && !after.contains(['|', '`', '(', '"', '\''])
            && !before.contains(['`', '|', '('])
            && !before.contains("$(")
            // The line goes on: the next one is a command, not the text.
            && !after.contains('\\');
        if !sink {
            out.push(line.to_string());
            // Its text is no command of this shell either: a `<<` in it hides nothing after it.
            if !after.contains('\\') && quote.is_none() {
                for (_, _, word, dash, _) in &operators {
                    for text in lines.by_ref() {
                        out.push(text.to_string());
                        if ends_heredoc(text, word, *dash) {
                            break;
                        }
                    }
                }
            }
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
                if ends_heredoc(text, word, *dash) {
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
        // `#!/bin/bash` is the first line of a script, no shell that reads its input. Looked at
        // before the wrappers go: `#!/usr/bin/env bash` would be left as `bash`.
        if tokens.first().is_some_and(|head| head.starts_with("#!")) {
            continue;
        }
        let words = behind_runner(super::macrun::strip_wrappers(&tokens).words);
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
        // `ssh host <<EOF` has no command of its own: its redirects are not one.
        let args: Vec<&str> = word_list
            .iter()
            .copied()
            .filter(|token| !token.starts_with(['<', '>']))
            .collect();
        // What runs on another host or in a container, and where that is.
        let elsewhere = if name == "ssh" {
            Some((tokenize(&ssh_command(&args)), Place::Away))
        } else {
            container_command(name, &args, place)
        };
        // A database client told to drop or delete by a here-document, `<<<` or a pipe.
        let client = elsewhere.as_ref().map_or(Some(head), |(command, _)| {
            super::macrun::strip_wrappers(command).words.first()
        });
        if let Some(text) = &fed
            && let Some(client) = client
            && let client = client.rsplit('/').next().unwrap_or(client)
            && DB_CLIENTS.contains(&client)
            && !(elsewhere.is_none() && own_database(client, depth, place))
            && db_text_deletes(client, text)
        {
            hits.push(Hit::new(Delete, segment.trim()));
            continue;
        }
        if AWK.contains(&name) {
            let code = format!("{}\n{}", rest.join("\n"), fed.unwrap_or_default());
            for text in embedded_commands(&code).into_iter().chain(awk_pipes(&code)) {
                hits.extend(nested(&text, depth, place, &segment));
            }
            continue;
        }
        if matches!(name, "perl" | "ruby" | "php") {
            for text in in_backticks(&rest.join("\n")) {
                hits.extend(nested(&text, depth, place, &segment));
            }
        }
        if interpreter(name) {
            let code = match &fed {
                Some(text) => format!("{segment}\n{text}"),
                None => segment.clone(),
            };
            hits.extend(code_hits(&code, depth, place, &segment));
            continue;
        }
        // The text of the command still has what the word-by-word reading cut out (`$(…)`).
        if let Some(hit) = upload_hit(name, &word_list, segment.trim())
            .or_else(|| file_into_net(name, &word_list, segment.trim()))
        {
            hits.push(hit);
            continue;
        }
        let local_shell = SHELLS.contains(&name) || matches!(name, "source" | ".");
        // A shell that runs text from a fetch: `bash -c "$(curl …)"`, `source <(curl …)`.
        if local_shell
            && ["<(curl", "<(wget", "$(curl", "$(wget", "`curl", "`wget"]
                .iter()
                .any(|fetch| segment.contains(fetch))
        {
            hits.push(Hit::new(Delete, segment.trim()));
            continue;
        }
        // A login, `ssh host bash`, `docker exec -i web sh`: a shell over there that reads our text.
        let there = elsewhere
            .filter(|(command, _)| command.is_empty() || reading_shell(command))
            .map(|(_, there)| there);
        let shell = local_shell && shell_c_script(&word_list).is_none();
        if !shell && there.is_none() {
            continue;
        }
        let at = there.unwrap_or(place);
        match fed {
            Some(text) => hits.extend(nested(&text, depth, at, &segment)),
            None => {
                let reads = piped
                    || rest.iter().any(|token| token.starts_with(['<', '>']))
                    || shell && rest.iter().all(|token| token.starts_with('-'));
                // Text from a fetch is code nobody has seen, wherever it runs.
                if reads && (at != Place::Own || fetched) {
                    hits.push(Hit::new(Delete, segment.trim()));
                }
            }
        }
    }
    // A database client told to drop or delete in its own words.
    for (segment, _) in piped_segments(&folded) {
        if !spend(2) {
            break;
        }
        let tokens = tokenize(strip_keywords(&segment));
        let words = super::macrun::strip_wrappers(&tokens).words;
        if let Some((head, rest)) = words.split_first()
            && let head = head.rsplit('/').next().unwrap_or(head)
            && DB_CLIENTS.contains(&head)
            && !own_database(head, depth, place)
            && db_deletes(head, rest)
        {
            hits.push(Hit::new(Delete, segment.trim()));
        }
    }
    if hits.is_empty()
        && !bodies.is_empty()
        && segments(command).iter().any(|segment| {
            let tokens = tokenize(strip_keywords(segment));
            tokens.first().is_some_and(|head| {
                let head = head.rsplit('/').next().unwrap_or(head);
                DB_CLIENTS.contains(&head)
                    && !own_database(head, depth, place)
                    && bodies.iter().any(|body| db_text_deletes(head, body))
            })
        })
    {
        hits.push(Hit::new(Delete, command));
    }
    hits
}

/// Code that sends a file it reads to another computer, like `curl -F f=@x`.
fn code_upload(code: &str, segment: &str) -> Option<Hit> {
    let lower: String = code
        .to_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if !has(&[
        "post(", "put(", "patch(", "files=", "data=", "body:", "body=", "method:", "method=",
        "'post'", "\"post\"", "'put'", "\"put\"",
    ]) || !has(&[
        "requests",
        "httpx",
        "urllib",
        "aiohttp",
        "http.client",
        "fetch(",
        "axios",
        "net::http",
        "faraday",
    ]) || !super::private::opens_file(code)
    {
        return None;
    }
    let hosts = far_addresses(code);
    (!hosts.is_empty()).then(|| Hit::targeted(Message, segment, &hosts, host_target))
}

/// Services that move money, by the start of their address, and the parts of a path that do it.
/// A payment link or a price moves nothing.
const PAYING_APIS: &[&str] = &[
    "api.stripe.com/",
    "api-m.paypal.com/",
    "api.paypal.com/",
    "api.wise.com/",
    "api.transferwise.com/",
    "api.mollie.com/",
];
const PAYING_PATHS: &[&str] = &[
    "/charges",
    "/payment_intents",
    "/payouts",
    "/transfers",
    "/topups",
    "/refund",
    "/capture",
    "/payments",
];

/// Whether `text` has the address of a service that moves money, not of its test account.
pub(super) fn names_paying_api(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    !["sk_test_", "rk_test_", "test_key", "test_secret"]
        .iter()
        .any(|test| lower.contains(test))
        && PAYING_APIS.iter().any(|api| {
            lower.match_indices(api).any(|(at, _)| {
                let path = lower[at..]
                    .split(|ch: char| ch.is_whitespace() || "'\"`?".contains(ch))
                    .next()
                    .unwrap_or_default();
                PAYING_PATHS.iter().any(|part| path.contains(part))
            })
        })
}

/// The method in a group of short options of `curl` (`-sX POST`, `-sXPOST`): what stands behind the
/// `X`. In `-HX-Foo: 1` the `X` belongs to the value of `-H`.
fn grouped_method(token: &str) -> Option<&str> {
    let group = token
        .strip_prefix('-')
        .filter(|group| !group.starts_with('-'))?;
    let at = group.find(|ch| CURL_SHORT_VALUED.contains(ch))?;
    group[at..].strip_prefix('X')
}

/// Whether `http`, `https` or `xh` writes: by its method, or without one by data behind the address
/// (`charge=ch_1`, `amount:=5`, `file@a.json`). `limit==3` is a query and `Name:value` a header.
fn httpie_writes(head: &str, rest: &[&str]) -> bool {
    let words = operands(rest, valued_options(head));
    let Some((first, fields)) = words.split_first() else {
        return false;
    };
    if first.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return ["POST", "PUT", "PATCH"].contains(&first.to_ascii_uppercase().as_str());
    }
    rest.iter()
        .any(|token| *token == "--raw" || token.starts_with("--raw="))
        || fields.iter().any(|field| {
            field.find([':', '=', '@']).is_some_and(|at| {
                let sign = &field[at..];
                sign.starts_with(":=") || !sign.starts_with(':') && !sign.starts_with("==")
            })
        })
}

/// A `curl`, `wget`, `http` or `xh` that writes to a service that moves money. Reading there (`-G`
/// too) is free.
fn pays_by_http(head: &str, rest: &[&str]) -> bool {
    if matches!(head, "http" | "https" | "xh") {
        return httpie_writes(head, rest) && names_paying_api(&rest.join(" "));
    }
    let method = rest.iter().enumerate().find_map(|(at, token)| {
        let next = || rest.get(at + 1).copied().unwrap_or_default();
        match *token {
            "-X" | "--request" | "--method" => Some(next()),
            token => ["-X", "--request=", "--method="]
                .iter()
                .find_map(|flag| token.strip_prefix(flag))
                .or_else(|| {
                    let method = grouped_method(token).filter(|_| head == "curl")?;
                    Some(if method.is_empty() { next() } else { method })
                }),
        }
    });
    let writes = match method {
        Some(method) => !["GET", "HEAD"].contains(&method.to_ascii_uppercase().as_str()),
        None => {
            !rest.contains(&"-G")
                && !rest.contains(&"--get")
                && rest.iter().any(|token| upload_flag(head, token))
        }
    };
    matches!(head, "curl" | "wget") && writes && names_paying_api(&rest.join(" "))
}

/// Code that moves money or sends a mail itself: `requests.post("https://api.stripe.com/v1/refunds")`,
/// `smtplib`, `nodemailer`.
fn code_acts(code: &str, segment: &str) -> Option<Hit> {
    let calls = |names: &[&str]| names.iter().any(|name| code.contains(name));
    if calls(&["post(", "POST", ".Post"]) && names_paying_api(code) {
        return Some(Hit::new(Money, segment));
    }
    let lower = code.to_lowercase();
    let plain: String = lower.chars().filter(|ch| !ch.is_whitespace()).collect();
    let hosts = far_addresses(code);
    let has = |words: &[&str]| words.iter().any(|word| plain.contains(word));
    let deletes = [
        "requests.delete(",
        "httpx.delete(",
        "axios.delete(",
        "method:'delete'",
        "method:\"delete\"",
        "method='delete'",
        "method=\"delete\"",
        "requests.request('delete'",
        "requests.request(\"delete\"",
    ];
    if !hosts.is_empty() && has(&deletes) {
        return Some(Hit::targeted(Delete, segment, &hosts, host_target));
    }
    if has(&["post(", "'post'", "\"post\""])
        && (MESSAGING_APIS.iter().any(|api| lower.contains(api))
            || hosts.iter().any(|url| posting_api(url)))
        && !lower.contains("/getupdates")
    {
        return Some(Hit::targeted(Message, segment, &hosts, host_target));
    }
    let mails = [
        ("slack_sdk", "chat_postMessage(", "chat_postMessage("),
        ("@slack/web-api", "chat.postMessage(", "chat.postMessage("),
        ("twilio", "messages.create(", "messages.create("),
        ("smtplib", ".sendmail(", ".send_message("),
        ("nodemailer", ".sendMail(", ".sendMail("),
        ("Net::SMTP", ".send_message", ".sendmail"),
    ];
    mails
        .iter()
        .any(|(library, one, other)| code.contains(library) && calls(&[one, other]))
        .then(|| Hit::new(Message, segment))
}

/// Code given to an interpreter: what it deletes or runs is read from the code itself.
fn code_hits(code: &str, depth: usize, place: Place, segment: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    hits.extend(code_upload(code, segment.trim()));
    hits.extend(code_acts(code, segment.trim()));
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
    for text in embedded_commands(code).into_iter().chain(bare_calls(code)) {
        hits.extend(nested(&text, depth, place, segment));
    }
    hits
}

/// Who reads a script file.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reader {
    Shell,
    Code,
    AppleScript,
}

/// A script the command writes itself and then starts (`cat > x.sh <<EOF … bash x.sh`). Writing
/// it is only text; started, it is judged like the same text on the input of its reader.
pub(super) struct StartedScript {
    pub(super) reader: Reader,
    pub(super) text: String,
    /// The command that starts it.
    start: String,
}

impl StartedScript {
    /// What a shell or an interpreter does with it. AppleScript is judged by the Mac's rules.
    pub(super) fn risk(&self, place: Place) -> Risk {
        let _session = Session::start();
        let Some(_hop) = hop() else {
            return unclear(&self.start);
        };
        match self.reader {
            Reader::Shell => super::macrun::critical_shell(&self.text, place),
            Reader::Code => {
                let whole = format!("{}\n{}", self.start.trim(), self.text);
                risk_of(code_hits(&self.text, 0, place, &self.start), &whole, true)
            }
            Reader::AppleScript => Risk::Free,
        }
    }
}

pub(super) fn started_scripts(command: &str) -> Vec<StartedScript> {
    if command.len() > MAX_INPUT || !command.contains(['>', '|']) {
        return Vec::new();
    }
    let files = written_files(command);
    if files.is_empty() {
        return Vec::new();
    }
    let mut starts = Vec::new();
    script_starts(&strip_data_heredocs(command), 0, &mut starts);
    let mut found = Vec::new();
    for (path, text) in files {
        for (reader, script, start) in &starts {
            if !same_file(&path, script) || !spend(1) {
                continue;
            }
            // Started by its own name: the first line says who reads it.
            let reader = reader.unwrap_or_else(|| {
                let first = text.lines().next().unwrap_or_default();
                let program = first
                    .strip_prefix("#!")
                    .and_then(|line| line.split_whitespace().rfind(|word| !word.starts_with('-')))
                    .and_then(|word| word.rsplit('/').next())
                    .unwrap_or_default();
                match program {
                    "osascript" => Reader::AppleScript,
                    program if interpreter(program) => Reader::Code,
                    _ => Reader::Shell,
                }
            });
            found.push(StartedScript {
                reader,
                text: text.clone(),
                start: start.clone(),
            });
        }
    }
    found
}

/// The files a command writes with a text that can be read: a here-document, `echo` or `printf`
/// (also through `tee`), with everything that goes into the same file.
pub(super) fn written_files(command: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut write = |segment: &str, text: &str| {
        for path in written_paths(segment) {
            match files.iter_mut().find(|(known, _)| same_file(known, &path)) {
                Some((_, known)) => known.push_str(text),
                None => files.push((path, text.to_string())),
            }
        }
    };
    let command = super::macrun::plain_redirects(command);
    let mut lines = command.split('\n');
    let mut quote = None;
    while let Some(line) = lines.next() {
        let opened = quote;
        quote = left_open(line, quote).0;
        let Some(operators) = heredoc_operators(line).filter(|found| !found.is_empty()) else {
            continue;
        };
        if left_open(&line[..operators[0].0], opened) != (None, false) {
            continue;
        }
        let mut writer = String::new();
        let mut from = 0;
        let mut text = String::new();
        for (start, end, word, dash, _) in &operators {
            writer.push_str(&line[from..*start]);
            from = *end;
            for body in lines.by_ref() {
                if ends_heredoc(body, word, *dash) {
                    break;
                }
                text.push_str(body);
                text.push('\n');
            }
        }
        writer.push_str(&line[from..]);
        for (segment, _) in piped_segments(&writer) {
            write(&segment, &text);
        }
    }
    let mut said: Option<String> = None;
    for (segment, piped) in piped_segments(&strip_data_heredocs(&command)) {
        if !piped {
            said = None;
        }
        let (words, _) = super::macrun::words_and_redirects(strip_keywords(&segment));
        let words = super::macrun::strip_wrappers(&words).words;
        if let Some((head, rest)) = words.split_first()
            && matches!(head.as_str(), "echo" | "printf")
        {
            let rest: Vec<&str> = rest
                .iter()
                .map(String::as_str)
                .skip_while(|word| matches!(*word, "-e" | "-n" | "-en" | "-ne" | "-E" | "--"))
                .collect();
            said = Some(format!("{}\n", rest.join(" ").replace("\\n", "\n")));
        }
        if let Some(text) = &said {
            write(&segment, text);
        }
    }
    files
}

/// Where one part of a command writes: its `>` and `>>` targets and the files of `tee`.
pub(super) fn written_paths(segment: &str) -> Vec<String> {
    let segment = strip_keywords(segment).replace(">>", ">");
    let (words, mut paths) = super::macrun::words_and_redirects(&segment);
    if let Some((head, rest)) = super::macrun::strip_wrappers(&words).words.split_first()
        && head.rsplit('/').next() == Some("tee")
    {
        paths.extend(rest.iter().filter(|word| !word.starts_with('-')).cloned());
    }
    paths.retain(|path| !path.starts_with("/dev/"));
    paths
}

/// Every script file a command starts: `bash x.sh`, `. x.sh`, `python3 x.py`, `osascript x.scpt`,
/// `bash < x.sh`, or the file itself as the command (then its first line names the reader).
pub(super) fn script_starts(
    command: &str,
    depth: usize,
    found: &mut Vec<(Option<Reader>, String, String)>,
) {
    for segment in segments(command) {
        if !spend(segment.len() / 16 + 1) {
            return;
        }
        let tokens = tokenize(strip_keywords(&segment));
        let unwrapped = super::macrun::strip_wrappers(&tokens).words;
        let words = behind_runner(unwrapped);
        if depth < 4
            && let Some(script) = super::macrun::embedded_script(words)
        {
            script_starts(&script, depth + 1, found);
            continue;
        }
        let Some((head, rest)) = words.split_first() else {
            continue;
        };
        let name = head.rsplit('/').next().unwrap_or(head);
        // The options in front of the file that take the next word as their value.
        if let Some(notebook) = started_notebook(name, rest) {
            found.push((Some(Reader::Code), notebook, segment.clone()));
            continue;
        }
        let (reader, valued): (_, &[&str]) = match name {
            "source" | "." => (Reader::Shell, &[]),
            name if SHELLS.contains(&name) => (Reader::Shell, &["-o", "+o", "-O", "--rcfile"]),
            "osascript" => (Reader::AppleScript, &["-l", "-s"]),
            name if interpreter(name) => (Reader::Code, &["-W", "-X", "-r", "--require", "-I"]),
            // `uv run x.py`: the package runner gives the file to Python itself.
            name if words.len() < unwrapped.len() && name.ends_with(".py") => {
                found.push((Some(Reader::Code), head.clone(), segment.clone()));
                continue;
            }
            _ => {
                if head.contains('/') {
                    found.push((None, head.clone(), segment.clone()));
                }
                continue;
            }
        };
        let mut rest = rest.iter().map(String::as_str);
        while let Some(word) = rest.next() {
            let file = match word {
                "<" => rest.next(),
                // `deno run x.ts`, `bun run x.ts`
                "run" if matches!(name, "deno" | "bun") => continue,
                "watch" if name == "tsx" => continue,
                // The code is in the words, not in a file.
                "-c" => break,
                // For a shell `-e` and `-m` are switches, the file follows.
                "-e" | "-m" if reader != Reader::Shell => break,
                word if valued.contains(&word) => {
                    rest.next();
                    continue;
                }
                word if word.starts_with(['-', '+', '>']) => continue,
                word => word.strip_prefix('<').or(Some(word)),
            };
            if let Some(file) = file {
                found.push((Some(reader), file.to_string(), segment.clone()));
            }
            break;
        }
    }
}

/// The notebook a command runs: `jupyter nbconvert --execute a.ipynb`, `jupyter execute a.ipynb`,
/// `papermill a.ipynb b.ipynb`. Only converting one runs nothing.
fn started_notebook(name: &str, rest: &[String]) -> Option<String> {
    let has = |word: &str| rest.iter().any(|token| token == word);
    let module = interpreter(name) && rest.first().is_some_and(|word| word == "-m");
    let name = match rest.get(1) {
        Some(module_name) if module => module_name.as_str(),
        _ => name,
    };
    let runs = match name {
        "papermill" | "jupyter-execute" | "jupyter-run" => true,
        "jupyter-nbconvert" => has("--execute"),
        "jupyter" => has("execute") || has("run") || has("nbconvert") && has("--execute"),
        _ => false,
    };
    rest.iter()
        .find(|word| runs && !word.starts_with('-') && word.ends_with(".ipynb"))
        .cloned()
}

/// Whether two words name the same file, as far as the text tells: `x.sh` and `./x.sh`, and
/// `x.sh` after a `cd /tmp` and `/tmp/x.sh`.
pub(super) fn same_file(one: &str, other: &str) -> bool {
    let plain = |path: &str| {
        let path = path.strip_prefix("./").unwrap_or(path);
        path.replace("${HOME}/", "~/").replace("$HOME/", "~/")
    };
    let (one, other) = (plain(one), plain(other));
    let relative = |path: &str| !path.starts_with(['/', '~', '$']);
    one == other
        || relative(&other) && one.ends_with(&format!("/{other}"))
        || relative(&one) && other.ends_with(&format!("/{one}"))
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
    if uses_secrets(command) && !only_measures(command) {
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
    "sshpass",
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
/// Shells that run the script of `-c`: the one list for every reader of such a script.
pub(super) const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh", "csh", "tcsh", "fish"];
const REMOVE: &[&str] = &["rm", "rmdir", "shred", "unlink"];

/// Shell words that may stand in front of the command of a segment: `do rm x`, `if ! rm x`.
const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "{", "}", "!", "coproc", "always",
];

/// Whether another command follows `word`: `if`, `then`, `do`, `{` …
pub(super) fn keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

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
        } else if word == "repeat"
            && let Some((_, command)) = tail.split_once(char::is_whitespace)
        {
            // zsh: `repeat 3 rm x`
            segment = command.trim_start();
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
    let mut hits = Vec::new();
    while let Some(token) = raw.next() {
        let redirect = token.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if let Some(tail) = redirect
            .strip_prefix(">>")
            .or_else(|| redirect.strip_prefix(['<', '>']))
        {
            let target = if tail.is_empty() || tail == "&" {
                raw.next()
            } else {
                Some(tail)
            };
            // `cat image > /dev/sda`
            if place != Place::Own && redirect.starts_with('>') && target.is_some_and(disk_device) {
                hits.push(Hit::new(Delete, segment));
            }
        } else {
            tokens.push(token);
        }
    }
    let start = tokens
        .iter()
        .position(|token| !assignment(token))
        .unwrap_or(tokens.len());
    hits.extend(classify_tokens(
        &tokens[start..],
        segment,
        depth,
        scan_prefix,
        place,
    ));
    hits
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
            let mut hits = wrapper_script(head, rest)
                .map(|script| nested(script, depth, place, segment))
                .unwrap_or_default();
            hits.extend(wrapped_hits(rest, depth, place));
            return hits;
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
    if head == "botctl"
        && let Some(at) = secret_run_command(rest)
    {
        return nested(&shell_line(&rest[at..]), depth, place, segment);
    }
    if let Some(at) = starter_command(head, rest) {
        return nested(&shell_line(&rest[at..]), depth, place, segment);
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
        // `-exec rm -rf ~/x ;` deletes that path, wherever `find` looks.
        let mut fixed: Vec<&str> = Vec::new();
        for command in find_commands(rest) {
            let name = command[0].rsplit('/').next().unwrap_or(command[0]);
            if REMOVE.contains(&name) {
                removes = true;
                fixed.extend(command[1..].iter().filter(|word| {
                    !word.starts_with('-')
                        && (!word.starts_with("{}") || word.contains(".."))
                        && !place.may_delete(word)
                }));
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
            if !fixed.is_empty()
                || !build_output
                    && (roots.is_empty() && place != Place::Own
                        || !roots.iter().all(|path| place.may_delete(path)))
            {
                let targets: Vec<&str> = roots.iter().copied().chain(fixed).collect();
                hits.push(Hit::targeted(Delete, segment, &targets, path_target));
            }
        }
        if !hits.is_empty() {
            return hits;
        }
    }
    if head == "git" && git_discards(rest, place) {
        return vec![Hit::new(Delete, segment)];
    }
    if let Some(at) = package_command(head, rest) {
        let mut command = rest[at..].to_vec();
        command[0] = package_program(command[0]);
        return classify_tokens(&command, segment, depth, false, place);
    }
    if head == "ssh" {
        let remote = ssh_command(rest);
        // A shell over there that reads our text: `script_hits` reads what is fed to it.
        if bare_shell(&tokenize(&remote)) {
            return vec![];
        }
        // The remote host has neither a Trash nor the Orbi's own `/tmp`.
        return nested(&remote, depth, Place::Away, segment);
    }
    if let Some((command, inside)) = container_command(head, rest, place) {
        if bare_shell(&command) {
            return vec![];
        }
        return nested(&shell_line(&command), depth, inside, segment);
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
    if deletes_elsewhere(head, rest, place) || place != Place::Own && wipes_disk(head, rest) {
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
    if pays_by_http(head, rest) {
        return vec![Hit::new(Money, segment)];
    }
    if matches!(head, "curl" | "wget") && deletes_by_http(rest) {
        let hosts: Vec<_> = rest
            .iter()
            .copied()
            .filter(|token| looks_like_host(token) || token.starts_with("localhost"))
            .collect();
        if hosts.is_empty()
            || !hosts.iter().all(|host| local_host(host))
            || http_targets(head, rest)
                .iter()
                .any(|target| target.contains('@') && !local_host(target))
            || rerouted(head, rest)
            || proxied(segment)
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

/// Where the program starts that a package manager runs: `npx vercel`, `pnpm dlx vercel`, `yarn
/// vercel`, `npm exec -- vercel`, `uvx twine`, `uv run twine`, `poetry run twine`.
fn package_command(head: &str, rest: &[&str]) -> Option<usize> {
    // Options with a value that may stand in front of the program.
    let valued = |word: &str| {
        matches!(
            word,
            "-p" | "--package"
                | "--with"
                | "--with-editable"
                | "--with-requirements"
                | "--from"
                | "--python"
                | "--extra"
                | "--group"
                | "--only-group"
                | "--env-file"
                | "--index"
                | "--index-url"
                | "--extra-index-url"
                | "--directory"
                | "--project"
                | "--filter"
                | "-F"
                | "-C"
                | "--dir"
                | "--cwd"
                | "--prefix"
                | "--workspace"
                | "--registry"
                | "--spec"
        ) || word == "-w" && head == "npm"
    };
    let next = |mut at: usize| {
        while let Some(word) = rest.get(at).filter(|word| word.starts_with('-')) {
            at += 1;
            if *word == "--" {
                break;
            }
            at += usize::from(valued(word));
        }
        rest.get(at).map(|word| (at, *word))
    };
    let (at, first) = next(0)?;
    let runs = match head {
        "npx" | "bunx" | "pnpx" | "uvx" => return Some(at),
        "npm" => matches!(first, "exec" | "x"),
        "bun" => first == "x",
        "pnpm" | "yarn" => {
            // `yarn vercel` runs the program; `yarn add vercel` only installs it.
            if PUBLISHERS.contains(&first) {
                return Some(at);
            }
            matches!(first, "dlx" | "exec")
        }
        "uv" | "poetry" | "pipx" | "pipenv" | "pdm" => first == "run",
        _ => return None,
    };
    if head == "uv" && first == "tool" {
        let (at, second) = next(at + 1)?;
        return (second == "run")
            .then(|| next(at + 1))
            .flatten()
            .map(|found| found.0);
    }
    runs.then(|| next(at + 1)).flatten().map(|found| found.0)
}

/// The words from the program on that a package manager runs (`uv run python -c …`).
pub(super) fn behind_runner(words: &[String]) -> &[String] {
    let Some((head, rest)) = words.split_first() else {
        return words;
    };
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    package_command(head.rsplit('/').next().unwrap_or(head), &rest)
        .map_or(words, |at| &words[at + 1..])
}

/// Command-line tools of hosting services, which `yarn` and `pnpm` start by their bare name.
const PUBLISHERS: &[&str] = &[
    "vercel",
    "netlify",
    "wrangler",
    "firebase",
    "railway",
    "gh-pages",
    "lerna",
    "semantic-release",
    "changeset",
];

/// The program of a package: `vercel@latest` is `vercel`, `netlify-cli` starts `netlify`.
pub(super) fn package_program(package: &str) -> &str {
    let name = match package.char_indices().skip(1).find(|(_, ch)| *ch == '@') {
        Some((at, _)) => &package[..at],
        None => package,
    };
    match name {
        "netlify-cli" => "netlify",
        "firebase-tools" => "firebase",
        "@railway/cli" => "railway",
        "@cloudflare/wrangler" => "wrangler",
        "@changesets/cli" => "changeset",
        name => name,
    }
}

/// A disk or a partition itself (`/dev/disk4`, `/dev/rdisk4s1`, `/dev/sda1`), not a file on it
/// and not `/dev/null`.
fn disk_device(path: &str) -> bool {
    path.strip_prefix("/dev/").is_some_and(|name| {
        [
            "disk", "rdisk", "sd", "hd", "vd", "xvd", "nvme", "mmcblk", "md", "dm-", "mapper/",
        ]
        .iter()
        .any(|kind| name.starts_with(kind))
    })
}

/// Tools that write over a whole disk: everything on it is gone.
fn wipes_disk(head: &str, rest: &[&str]) -> bool {
    let on_disk = || rest.iter().any(|word| disk_device(word));
    match head {
        "diskutil" => {
            let words: Vec<String> = rest.iter().map(|word| word.to_lowercase()).collect();
            super::mac::diskutil_erases(&words.iter().map(String::as_str).collect::<Vec<_>>())
        }
        "dd" => rest
            .iter()
            .any(|word| word.strip_prefix("of=").is_some_and(disk_device)),
        "wipefs" => {
            on_disk()
                && rest.iter().any(|word| {
                    *word == "--all"
                        || word
                            .strip_prefix('-')
                            .is_some_and(|flags| !flags.starts_with('-') && flags.contains('a'))
                })
        }
        "tee" | "cp" => rest
            .iter()
            .next_back()
            .is_some_and(|word| disk_device(word)),
        "blkdiscard" | "mke2fs" | "mkswap" => on_disk(),
        _ => (head.starts_with("mkfs") || head.starts_with("newfs_")) && on_disk(),
    }
}

/// Commands that only print, test or look up: what stands after them is their argument, not a
/// command (`xargs echo rm`, `timeout 5 echo rm`).
const INERT: &[&str] = &[
    "echo", "printf", "true", "false", ":", "test", "[", "which", "type", "whereis", "man",
];

/// Commands that only search: what stands after them is a pattern or a file (`xargs grep unlink`).
const SEARCHES: &[&str] = &["grep", "egrep", "fgrep", "rg", "ag"];

/// Whether `word` is an option of a wrapper that takes the next word as its value: in `xargs -I rg
/// rm rg` the first `rg` is no command.
fn takes_next(word: &str) -> bool {
    matches!(
        word,
        "-I" | "-J"
            | "-n"
            | "-P"
            | "-L"
            | "-s"
            | "-d"
            | "-E"
            | "-a"
            | "-u"
            | "-k"
            | "-g"
            | "-o"
            | "-f"
    )
}

/// The hits of the command a wrapper (`timeout 5 …`, `xargs -I{} …`, `sudo -u root …`) runs. The
/// option values in front of it are not known for every wrapper, so each word is tried as the
/// start of the command, until one is a command that only prints or searches.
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
        // `rg --pre rm` runs a program on each file.
        let runs = name == "rg"
            && candidate
                .iter()
                .any(|word| *word == "--pre" || word.starts_with("--pre="));
        let value = index > 0 && takes_next(rest[index - 1]);
        if SEARCHES.contains(&name) && !runs && !value {
            return extra;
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
            if let Some(script) = wrapper_script(name, &candidate[1..]) {
                extra.extend(nested(script, depth, place, token));
            }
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

/// The script a wrapper runs itself: `flock file -c 'rm x'`, `parallel 'rm {}' ::: a b`.
fn wrapper_script<'a>(name: &str, rest: &[&'a str]) -> Option<&'a str> {
    match name {
        "flock" => rest.iter().enumerate().find_map(|(index, token)| {
            token.strip_prefix("--command=").or_else(|| {
                matches!(*token, "-c" | "--command")
                    .then(|| rest.get(index + 1).copied())
                    .flatten()
            })
        }),
        "parallel" => {
            let valued = [
                "-j",
                "--jobs",
                "-P",
                "--max-procs",
                "-a",
                "--arg-file",
                "-I",
                "-C",
                "--colsep",
                "-d",
                "--delimiter",
                "-n",
                "-N",
                "-L",
                "-s",
                "-S",
                "--sshlogin",
                "--delay",
                "--timeout",
                "--retries",
                "--joblog",
                "--results",
                "--tmpdir",
                "--workdir",
                "--halt",
                "--load",
                "--tagstring",
            ];
            operands(rest, &valued)
                .first()
                .copied()
                .filter(|word| word.trim().contains(char::is_whitespace))
        }
        _ => None,
    }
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
    spelled_hits(script, depth + 1, place, &mut hits);
    hits
}

/// Adds what `command` does in another way of writing (`spelling`): what only that shows.
fn spelled_hits(command: &str, depth: usize, place: Place, hits: &mut Vec<Hit>) {
    let named = match spelling::read(command) {
        Ok((plain, named)) => {
            more_hits(plain.as_deref(), depth, place, hits);
            named
        }
        Err(spelling::TooMuch) => {
            hits.push(Hit::new(Delete, command));
            Vec::new()
        }
    };
    let inner = spelling::in_an_index(command);
    let traps = piped_segments(command)
        .into_iter()
        .filter_map(|(segment, _)| {
            let words = tokenize(strip_keywords(&segment));
            let (head, rest) = words.split_first()?;
            (head == "trap")
                .then(|| trap_script(rest, command))
                .flatten()
        });
    let traps: Vec<String> = if command.contains("trap") {
        traps.collect()
    } else {
        Vec::new()
    };
    for text in named.iter().chain(&inner).chain(&traps) {
        if over() {
            break;
        }
        hits.extend(nested(text, depth, place, command));
    }
}

/// Adds the hits of `plain`, the usual way to write a command, that `hits` do not have yet.
fn more_hits(plain: Option<&str>, depth: usize, place: Place, hits: &mut Vec<Hit>) {
    let Some(plain) = plain else { return };
    let mut more = classify_command(plain, depth, place);
    more.extend(script_hits(plain, depth, place));
    let count = |hits: &[Hit], reason: RiskReason| {
        hits.iter().filter(|hit| hit.part.reason == reason).count()
    };
    // The same finding in other words is no second one.
    let known: Vec<_> = more
        .iter()
        .map(|hit| hit.part.reason)
        .filter(|reason| count(&more, *reason) <= count(hits, *reason))
        .collect();
    more.retain(|hit| !known.contains(&hit.part.reason));
    hits.extend(more);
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

/// Where the command of `botctl secret run NAME --env VAR -- command` starts in the words after
/// `botctl`: the server runs it as it stands, so it is judged like the command alone.
pub(super) fn secret_run_command<S: AsRef<str>>(rest: &[S]) -> Option<usize> {
    let end = rest.iter().position(|word| word.as_ref() == "--")?;
    let mut words = rest[..end]
        .iter()
        .map(AsRef::as_ref)
        .filter(|word| !word.starts_with('-'));
    (words.next() == Some("secret") && words.next() == Some("run")).then_some(end + 1)
}

/// Where the command starts that a tool runs with the keys or variables it sets (`doppler run --
/// npm publish`, `aws-vault exec prod -- terraform destroy`, `cross-env CI=1 npm publish`).
fn starter_command(head: &str, rest: &[&str]) -> Option<usize> {
    if head == "cross-env" {
        return rest
            .iter()
            .position(|word| !word.starts_with('-') && !assignment(word));
    }
    let runs: &[&str] = match head {
        "doppler" | "op" | "infisical" | "dotenvx" => &["run"],
        "aws-vault" | "chamber" => &["exec"],
        "mise" => &["exec", "x"],
        "dotenv" | "dotenv-cli" => &[],
        _ => return None,
    };
    let end = rest.iter().position(|word| *word == "--")?;
    let found = runs.is_empty() || rest[..end].iter().any(|word| runs.contains(word));
    (found && end + 1 < rest.len()).then_some(end + 1)
}

/// The command a container tool runs inside a container (`docker exec db psql …`, `docker compose
/// run web …`, `kubectl exec pod -- …`), and whose files it can reach there. A container that is
/// thrown away and gets no folder holds nothing of the user's.
fn container_command(head: &str, rest: &[&str], place: Place) -> Option<(Vec<String>, Place)> {
    let owned = |words: &[&str]| words.iter().map(|word| word.to_string()).collect();
    if matches!(head, "kubectl" | "oc") {
        let at = rest.iter().position(|word| *word == "--")?;
        let exec = operands(&rest[..at], valued_options(head)).first() == Some(&"exec");
        return (exec && at + 1 < rest.len()).then(|| (owned(&rest[at + 1..]), Place::Away));
    }
    if !matches!(
        head,
        "docker" | "podman" | "docker-compose" | "podman-compose"
    ) {
        return None;
    }
    // The subcommand, behind the options of the tool and of `compose`.
    let mut at = 0;
    let run = loop {
        let word = *rest.get(at)?;
        at += if word.starts_with('-') && valued_options(head).contains(&word) {
            2
        } else {
            1
        };
        match word {
            "compose" | "container" => {}
            "exec" => break false,
            "run" => break true,
            word if word.starts_with('-') => {}
            _ => return None,
        }
    };
    let mut mounted = false;
    let mut entrypoint = None;
    // The options that take no value; every other one takes the next word unless it has a `=`.
    const PLAIN: &[&str] = &[
        "--detach",
        "--interactive",
        "--tty",
        "--rm",
        "--init",
        "--privileged",
        "--publish-all",
        "--read-only",
        "--no-healthcheck",
        "--oom-kill-disable",
        "--sig-proxy",
        "--disable-content-trust",
        "--quiet",
        "--no-deps",
        "--service-ports",
        "--use-aliases",
        "--build",
        "--no-TTY",
        "--no-tty",
        "--remove-orphans",
        "--quiet-pull",
        "--quiet-build",
        "--latest",
        "--replace",
    ];
    while let Some(word) = rest.get(at).filter(|word| word.starts_with('-')) {
        at += 1;
        if *word == "--" {
            break;
        }
        if word.starts_with("--") {
            let (name, value) = word
                .split_once('=')
                .map_or((*word, None), |(name, value)| (name, Some(value)));
            mounted |= matches!(name, "--volume" | "--volumes-from" | "--mount");
            if name == "--entrypoint" {
                entrypoint = value.or_else(|| rest.get(at).copied());
            }
            at += usize::from(value.is_none() && !PLAIN.contains(&name));
        } else if let Some(option) = word[1..].find(|ch| "acehlmpuvw".contains(ch)) {
            mounted |= word.as_bytes()[option + 1] == b'v';
            at += usize::from(option + 2 == word.len());
        }
    }
    // The container, the image or the service.
    at += 1;
    let mut command: Vec<&str> = entrypoint.into_iter().collect();
    command.extend(rest.get(at..).unwrap_or_default());
    let inside = if place == Place::Own || run && !mounted {
        Place::Own
    } else {
        Place::Away
    };
    (!command.is_empty()).then(|| (owned(&command), inside))
}

/// Whether the words are a shell that reads its script from its input (`bash`, `sh -s`).
fn reading_shell(words: &[String]) -> bool {
    let words = super::macrun::strip_wrappers(words).words;
    words.first().is_some_and(|head| {
        SHELLS.contains(&head.rsplit('/').next().unwrap_or(head))
            && shell_c_script(&words[1..].iter().map(String::as_str).collect::<Vec<_>>()).is_none()
    })
}

/// A `reading_shell` with nothing but options: no command of its own to judge.
fn bare_shell(words: &[String]) -> bool {
    reading_shell(words)
        && super::macrun::strip_wrappers(words).words[1..]
            .iter()
            .all(|word| word.starts_with('-'))
}

/// Words as one shell line that reads back as exactly these words.
fn shell_line<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| format!("'{}'", word.as_ref().replace('\'', "'\\''")))
        .collect::<Vec<_>>()
        .join(" ")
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

/// The words that are no value of a flag in `valued`: a `--dry-run` that is only the text of another
/// option stops nothing.
fn without_values<'a>(tokens: &[&'a str], valued: &[&str]) -> Vec<&'a str> {
    let mut skip = false;
    tokens
        .iter()
        .copied()
        .filter(|token| {
            let value = std::mem::take(&mut skip);
            skip = !value && valued.contains(token);
            !value
        })
        .collect()
}

/// The words without the redirects among them (`> out.json`, `2>&1`).
fn without_redirects<'a>(tokens: &[&'a str]) -> Vec<&'a str> {
    let mut skip = false;
    tokens
        .iter()
        .copied()
        .filter(|token| {
            if std::mem::take(&mut skip) {
                return false;
            }
            let redirect = token.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == '&');
            if !redirect.starts_with(['<', '>']) {
                return true;
            }
            skip = redirect.trim_start_matches(['<', '>', '&', '|']).is_empty();
            false
        })
        .collect()
}

/// Whether a group of short flags (`-avn`) holds one of `wanted`. From one of `valued` on, the rest
/// of the group is its value.
fn in_group(token: &str, wanted: &str, valued: &str) -> bool {
    token.strip_prefix('-').is_some_and(|group| {
        !group.starts_with('-')
            && group
                .chars()
                .take_while(|ch| !valued.contains(*ch))
                .any(|ch| wanted.contains(ch))
    })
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
    let flags = without_values(rest, &valued);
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
        Some("checkout") => {
            // `git checkout HEAD~1 bericht.md` writes over the file. A new branch also has two
            // names behind it (`-b neu origin/main`) and writes over nothing.
            let branches = flags.iter().any(|token| {
                in_group(token, "bBt", "")
                    || token.starts_with("--track")
                    || token.starts_with("--orphan")
            });
            has(&["--", ".", "-f", "--force"])
                || flags
                    .iter()
                    .any(|token| token.starts_with("--pathspec-from-file"))
                || !branches && operands(&without_redirects(rest), &valued).len() > 2
        }
        Some("switch") => has(&["-f", "--force", "--discard-changes"]),
        Some("restore") => !has(&["--staged", "-S"]) || has(&["--worktree", "-W", "-SW", "-WS"]),
        Some("stash") => matches!(words.get(1), Some(&"drop" | &"clear")),
        _ => false,
    }
}

/// The options of a tool that take the next word as their value and may stand in front of its
/// subcommand (`kubectl -n prod delete …`). A list per tool: `-p`, `-e` or `-f` mean something
/// else for each.
fn valued_options(head: &str) -> &'static [&'static str] {
    match head {
        "kubectl" | "oc" => &[
            "-n",
            "--namespace",
            "--context",
            "--cluster",
            "--kubeconfig",
            "-s",
            "--server",
            "--user",
            "--token",
            "--as",
            "--as-group",
            "--cache-dir",
            "--request-timeout",
            "--certificate-authority",
            "--client-certificate",
            "--client-key",
            "-v",
        ],
        "helm" => &[
            "-n",
            "--namespace",
            "--kube-context",
            "--kubeconfig",
            "--kube-apiserver",
            "--kube-token",
            "--kube-as-user",
            "--registry-config",
            "--repository-config",
            "--repository-cache",
        ],
        "docker" | "podman" | "docker-compose" | "podman-compose" => &[
            "-f",
            "--file",
            "-p",
            "--project-name",
            "--project-directory",
            "--profile",
            "--env-file",
            "--parallel",
            "--progress",
            "--ansi",
            "-c",
            "--context",
            "-H",
            "--host",
            "--config",
            "-l",
            "--log-level",
            "--tlscacert",
            "--tlscert",
            "--tlskey",
        ],
        "firebase" => &[
            "-P",
            "--project",
            "--account",
            "--only",
            "--except",
            "-m",
            "--message",
        ],
        "wrangler" => &["-e", "--env", "-c", "--name", "--env-file"],
        "fly" | "flyctl" => &[
            "-a", "--app", "-c", "-o", "--org", "-r", "--region", "-i", "--image",
        ],
        "railway" => &["-s", "--service", "-e", "--environment", "-p", "--project"],
        "vercel" => &["-S", "-A", "--local-config", "-Q", "--global-config"],
        "netlify" => &[
            "-s",
            "--site",
            "-a",
            "--auth",
            "-d",
            "--dir",
            "-m",
            "--message",
        ],
        "gh" => &["-R", "--repo"],
        "git" => &["-c", "--git-dir", "--work-tree", "--namespace"],
        "npm" | "pnpm" | "yarn" | "bun" => &[
            "--tag",
            "--access",
            "--otp",
            "--userconfig",
            "--loglevel",
            "--dir",
        ],
        "uv" | "poetry" => &["--directory", "--project", "-P"],
        "aws" => &[
            "--profile",
            "--region",
            "--endpoint-url",
            "--output",
            "--query",
            "--ca-bundle",
            "--exclude",
            "--include",
            "--acl",
            "--storage-class",
            "--cache-control",
            "--content-type",
            "--metadata",
        ],
        "http" | "https" | "xh" => &[
            "-a",
            "--auth",
            "-A",
            "--auth-type",
            "-o",
            "--output",
            "-p",
            "--print",
            "-P",
            "--history-print",
            "-s",
            "--style",
            "--pretty",
            "--format-options",
            "--response-charset",
            "--response-mime",
            "--session",
            "--session-read-only",
            "--timeout",
            "--proxy",
            "--verify",
            "--ssl",
            "--ciphers",
            "--cert",
            "--cert-key",
            "--cert-key-pass",
            "--max-redirects",
            "--max-headers",
            "--default-scheme",
            "--boundary",
            "--raw",
        ],
        "rsync" => &[
            "-e",
            "--rsh",
            "-f",
            "--filter",
            "--exclude",
            "--include",
            "--exclude-from",
            "--include-from",
            "--files-from",
            "--password-file",
            "--log-file",
            "--log-file-format",
            "--out-format",
            "--bwlimit",
            "--timeout",
            "--contimeout",
            "--port",
            "--rsync-path",
            "-T",
            "--temp-dir",
            "--partial-dir",
            "--backup-dir",
            "--suffix",
            "--compare-dest",
            "--copy-dest",
            "--link-dest",
            "--max-delete",
            "--max-size",
            "--min-size",
            "-B",
            "--block-size",
            "--chmod",
            "--chown",
            "--usermap",
            "--groupmap",
            "--modify-window",
            "-M",
            "--remote-option",
            "--info",
            "--debug",
            "--address",
            "--iconv",
            "--compress-level",
            "--compress-choice",
            "--checksum-choice",
            "--skip-compress",
            "--stop-after",
            "--stop-at",
        ],
        "gsutil" => &["-o", "-h", "-x", "-u", "-i"],
        "s3cmd" => &[
            "-c",
            "--config",
            "--access_key",
            "--secret_key",
            "--exclude",
            "--include",
            "--region",
            "--host",
            "--host-bucket",
        ],
        "mc" => &[
            "--exclude",
            "--older-than",
            "--newer-than",
            "--config-dir",
            "-C",
        ],
        "signal-cli" => &[
            "-a",
            "--account",
            "-u",
            "--username",
            "--config",
            "-o",
            "--output",
            "--log-file",
            "--service-environment",
            "--trust-new-identities",
        ],
        "rclone" => &[
            "--config",
            "--log-level",
            "--log-file",
            "--transfers",
            "--bwlimit",
        ],
        _ => &[],
    }
}

/// A copy that also deletes on the other side what is not on this one: `rsync --delete` to another
/// computer, `aws s3 sync … --delete` to a bucket. A dry run only lists it.
fn mirrors_away(head: &str, rest: &[&str]) -> bool {
    let valued = valued_options(head);
    let rest = without_redirects(rest);
    let words = operands(&rest, valued);
    let flags = without_values(&rest, valued);
    let has = |wanted: &[&str]| flags.iter().any(|token| wanted.contains(token));
    let starts = |start: &str| flags.iter().any(|token| token.starts_with(start));
    // The target is the last word; an option nobody knows may leave its value behind it.
    let goes_to = |paths: &[&str], far: &dyn Fn(&str) -> bool| {
        paths.len() > 1
            && (paths.last().is_some_and(|to| far(to))
                || !far(paths[0]) && paths[1..].iter().any(|to| far(to)))
    };
    let bucket = |word: &str| word.starts_with("s3://") || word.starts_with("gs://");
    match (head, words.as_slice()) {
        ("rsync", paths) => {
            let far = |word: &str| {
                !word.starts_with(['/', '.', '~'])
                    && word
                        .split_once(':')
                        .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
                    && !local_host(word)
            };
            let dry =
                has(&["--dry-run"]) || flags.iter().any(|token| in_group(token, "n", "efBTM"));
            !dry && (starts("--del") && goes_to(paths, &far)
                // Fetched and then removed over there.
                || has(&["--remove-source-files"]) && paths.first().is_some_and(|from| far(from)))
        }
        ("aws", ["s3", "sync", paths @ ..]) => {
            has(&["--delete"]) && !has(&["--dryrun"]) && goes_to(paths, &bucket)
        }
        ("gsutil", ["rsync", paths @ ..]) => {
            flags.iter().any(|token| in_group(token, "d", ""))
                && !flags.iter().any(|token| in_group(token, "n", ""))
                && goes_to(paths, &bucket)
        }
        ("gcloud", ["storage", "rsync", paths @ ..]) => {
            starts("--delete-unmatched-destination-objects")
                && !has(&["--dry-run"])
                && goes_to(paths, &bucket)
        }
        ("s3cmd", ["sync", paths @ ..]) => {
            starts("--delete-removed") && !has(&["-n", "--dry-run"]) && goes_to(paths, &bucket)
        }
        // A bucket stands behind a short name: `mc mirror --remove fotos sicherung/fotos`.
        ("mc", ["mirror", paths @ ..]) => {
            has(&["--remove"])
                && !has(&["--dry-run", "--fake"])
                && paths.len() > 1
                && paths
                    .last()
                    .is_some_and(|to| to.contains('/') && !to.starts_with(['/', '.', '~']))
        }
        _ => false,
    }
}

/// Tools that delete for good something that is not a path: a release, a gist, a volume, an
/// object store, a cloud resource, a cluster object, infrastructure, a remote file tree, rows.
fn deletes_elsewhere(head: &str, rest: &[&str], place: Place) -> bool {
    let words = operands(rest, valued_options(head));
    let has_flag = |prefixes: &[&str]| {
        rest.iter()
            .any(|token| prefixes.iter().any(|prefix| token.starts_with(prefix)))
    };
    let pair = |first: &[&str], second: &[&str]| {
        words
            .windows(2)
            .any(|pair| first.contains(&pair[0]) && second.contains(&pair[1]))
    };
    if mirrors_away(head, rest) {
        return true;
    }
    match head {
        // A service of the outside world: also for an Orbi in its own container.
        "gh" => pair(
            &[
                "release",
                "gist",
                "secret",
                "variable",
                "ssh-key",
                "gpg-key",
                "label",
                "ruleset",
                "issue",
                "project",
                "codespace",
                "cs",
            ],
            &["delete", "remove", "delete-asset"],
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
            // Without one of these flags it is the database on this computer.
            if head == "supabase" && pair(&["db"], &["reset"]) {
                return has_flag(&["--linked", "--db-url"]);
            }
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
        "rclone" => {
            words.first().is_some_and(|word| {
                matches!(
                    *word,
                    "purge" | "delete" | "deletefile" | "rmdirs" | "cleanup"
                )
            }) || words.first() == Some(&"sync")
                // What the other side has and this one has not is deleted there.
                && words.last().is_some_and(|to| to.contains(':'))
                && !rest.contains(&"--dry-run")
                && !rest.contains(&"-n")
        }
        "prisma" => {
            pair(&["migrate"], &["reset"])
                || pair(&["db"], &["push"]) && has_flag(&["--force-reset"])
        }
        "http" | "https" | "xh" => {
            words
                .first()
                .is_some_and(|word| word.eq_ignore_ascii_case("delete"))
                && words.get(1).is_some_and(|url| !local_host(url))
                // Behind the value of an option nobody knows.
                || words.windows(2).any(|pair| {
                    pair[0] == "DELETE" && looks_like_host(pair[1]) && !local_host(pair[1])
                })
        }
        "tmutil" => matches!(words.first(), Some(&"delete" | &"deletelocalsnapshots")),
        "mc" | "gsutil" | "s3cmd" | "az-storage" => words
            .iter()
            .any(|word| matches!(*word, "rm" | "rb" | "del")),
        // A database, on this computer or on a server.
        "dropdb" => !has_flag(&["--help"]),
        // Local to the computer: the Orbi's own container may do this to itself.
        "docker-compose" | "podman-compose" if place != Place::Own => {
            words.first() == Some(&"down") && has_flag(&["-v", "--volumes"])
        }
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
    let valued = [&valued[..], valued_options(head)].concat();
    let words = operands(rest, &valued);
    let words: Vec<&str> = words
        .into_iter()
        .filter(|word| !(head == "cargo" && word.starts_with('+')))
        .collect();
    let has = |flags: &[&str]| rest.iter().any(|token| flags.contains(token));
    // Also with its value in the same word (`--comment=done`).
    let option = |names: &[&str]| {
        rest.iter()
            .any(|token| names.contains(&token.split_once('=').map_or(*token, |(name, _)| name)))
    };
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
        "semantic-release" => flag("--dry-run") || flag("-d") || flag("--noop"),
        "gh-pages" => flag("--no-push"),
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
        ("cargo" | "lerna" | "changeset", ["publish", ..]) => Some(Publish),
        // `gh-pages -d dist` puts the folder on the project's public page.
        ("gh-pages", _)
            if option(&["-d", "--dist"]) || rest.iter().any(|token| in_group(token, "d", "")) =>
        {
            Some(Publish)
        }
        ("semantic-release", words)
            if !matches!(
                words.first(),
                Some(&("changelog" | "generate-config" | "print-version"))
            ) =>
        {
            Some(Publish)
        }
        ("signal-cli", ["send" | "sendReaction", ..]) => Some(Message),
        ("surge", words)
            if !matches!(
                words.first(),
                Some(&("login" | "logout" | "list" | "whoami" | "token" | "teardown"))
            ) =>
        {
            Some(Publish)
        }
        ("twilio", words)
            if words.iter().any(|word| {
                word.ends_with("messages:create") || word.ends_with("calls:create")
            }) =>
        {
            Some(Message)
        }
        ("aws", ["ses" | "sesv2", what, ..]) if what.starts_with("send-") => Some(Message),
        ("aws", ["sns", "publish", ..]) => Some(Message),
        ("slack", ["chat", "send", ..]) => Some(Message),
        ("himalaya", ["message" | "template", "send" | "reply" | "forward", ..] | ["send", ..]) => {
            Some(Message)
        }
        ("gh", ["repo", "create", ..]) if has(&["--public"]) => Some(Publish),
        ("gh", ["gist", "create", ..]) if has(&["--public", "-p"]) => Some(Publish),
        ("gh", ["repo", "edit", ..]) if value("--visibility", "public") => Some(Publish),
        ("npm" | "pnpm", ["unpublish", ..]) => Some(Delete),
        ("gh", ["api", ..]) if deletes_by_http(rest) => Some(Delete),
        ("gh", ["api", ..]) => gh_api(rest),
        // A review with words in it; a bare `--approve` writes nothing.
        ("gh", ["pr", "review", ..])
            if option(&["-c", "--comment", "-r", "--request-changes", "-b", "--body"])
                || option(&["-F", "--body-file"]) =>
        {
            Some(Message)
        }
        ("gh", ["pr" | "issue", "close" | "reopen", ..]) if option(&["-c", "--comment"]) => {
            Some(Message)
        }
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

/// What a writing `gh api` call does: the same as `gh repo edit --visibility public`, `gh release
/// create`, `gh issue create` and `gh pr comment`, which ask. Everything else stays free.
fn gh_api(rest: &[&str]) -> Option<RiskReason> {
    let mut method: Option<&str> = None;
    let mut fields: Vec<&str> = Vec::new();
    let mut input = false;
    let mut paths: Vec<&str> = Vec::new();
    let mut words = rest.iter().copied();
    while let Some(word) = words.next() {
        let (name, glued) = if word.starts_with("--") {
            word.split_once('=')
                .map_or((word, None), |(name, value)| (name, Some(value)))
        } else if word.starts_with('-') && word.is_char_boundary(2) && word.len() > 2 {
            let value = &word[2..];
            (&word[..2], Some(value.strip_prefix('=').unwrap_or(value)))
        } else {
            (word, None)
        };
        match name {
            "-X" | "--method" => method = glued.or_else(|| words.next()),
            "-f" | "-F" | "--field" | "--raw-field" => {
                fields.extend(glued.or_else(|| words.next()));
            }
            "--input" => {
                input = true;
                if glued.is_none() {
                    words.next();
                }
            }
            "-H" | "--header" | "-q" | "--jq" | "-t" | "--template" | "--cache" | "--hostname"
            | "-p" | "--preview" => {
                if glued.is_none() {
                    words.next();
                }
            }
            name if name.starts_with('-') => {}
            path => paths.push(path),
        }
    }
    let writes = match method {
        Some(method) => ["POST", "PATCH", "PUT"]
            .iter()
            .any(|write| method.eq_ignore_ascii_case(write)),
        None => input || !fields.is_empty(),
    };
    if !writes {
        return None;
    }
    let field = |name: &str, wanted: &str| {
        fields.iter().any(|field| {
            field
                .split_once('=')
                .is_some_and(|(key, value)| key == name && value.eq_ignore_ascii_case(wanted))
        })
    };
    if field("private", "false") || field("visibility", "public") || field("public", "true") {
        return Some(Publish);
    }
    // The first operand is `api` itself.
    let path = paths.get(1)?.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = strip_http(path)
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.last() == Some(&"graphql") {
        let query = fields.join(" ").to_lowercase();
        return (query.contains("mutation")
            && [
                "addcomment",
                "addpullrequestreview",
                "adddiscussioncomment",
                "createissue",
                "creatediscussion",
                "submitpullrequestreview",
            ]
            .iter()
            .any(|call| query.contains(call)))
        .then_some(Message);
    }
    match parts.as_slice() {
        [.., "releases"] if !field("draft", "true") => Some(Publish),
        [.., "releases", _] if field("draft", "false") => Some(Publish),
        [
            ..,
            "comments" | "replies" | "reviews" | "issues" | "discussions",
        ]
        | [.., "comments", _]
        | [.., "reviews", _, "events"]
        // An invitation to somebody else.
        | [.., "collaborators", _] => Some(Message),
        _ => None,
    }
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
    vec![host.into(), authority(host).into()]
}

/// An address without its `scheme://`.
fn strip_scheme(address: &str) -> &str {
    match address.split_once("://") {
        Some((scheme, rest))
            if !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "+.-".contains(ch)) =>
        {
            rest
        }
        _ => address,
    }
}

/// The computer an address leads to, with its port. What stands in front of the `@` is only the
/// name to sign in with: `http://localhost:8080@fremd.example/x` goes to `fremd.example`.
/// Every check of an address reads it here or in [`authority_at`].
pub(super) fn authority(address: &str) -> &str {
    let whole = strip_scheme(address)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    whole.rsplit_once('@').map_or(whole, |(_, host)| host)
}

/// The name in an [`authority`], without port and brackets.
pub(super) fn host_name(authority: &str) -> &str {
    match authority.strip_prefix('[') {
        Some(address) => address.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    }
}

/// Like [`authority`], for an address in the middle of a text: `rest` starts behind its `://`.
pub(super) fn authority_at(rest: &str) -> &str {
    let whole = rest
        .split(|ch: char| ch.is_whitespace() || "/?#\"'`<>".contains(ch))
        .next()
        .unwrap_or_default();
    let from = whole.rfind('@').map_or(0, |at| at + 1);
    // Programs disagree about who is meant here: `local_host` says no to it.
    if whole[..from].contains('\\') {
        return whole;
    }
    whole[from..]
        .split(|ch: char| "\\,;|&()$".contains(ch))
        .next()
        .unwrap_or_default()
}

/// The web addresses in code that lead to another computer.
fn far_addresses(code: &str) -> Vec<&str> {
    let ends = |ch: char| ch.is_whitespace() || "'\"`\\,;<>)}".contains(ch);
    let mut found: Vec<&str> = code
        .to_ascii_lowercase()
        .match_indices("http")
        .filter_map(|(at, _)| {
            let text = &code[at..];
            let mut end = text.find(ends).unwrap_or(text.len());
            let host = text[..end].find("://")? + 3;
            // One of these characters may stand in the name in front of the `@`.
            let whole = text[host..]
                .find(|ch: char| ch.is_whitespace() || "/?#\"'`<>".contains(ch))
                .map_or(text.len(), |len| host + len);
            if let Some(user) = text[host..whole].rfind('@') {
                let from = host + user + 1;
                end = end.max(from + text[from..].find(ends).unwrap_or(text.len() - from));
            }
            Some(&text[..end])
        })
        .filter(|url| !local_host(url))
        .collect();
    found.dedup();
    found
}

/// Whether a text names this computer, as a whole name: `localhost.fremd.example` is another one.
pub(super) fn names_this_computer(text: &str) -> bool {
    text.split(|ch: char| !(ch.is_alphanumeric() || ".:-@[]".contains(ch)))
        .any(|word| {
            ["localhost", "127.0.0.1", "[::1]"]
                .iter()
                .any(|here| word.contains(here))
                && local_host(word)
        })
}

fn looks_like_host(value: &str) -> bool {
    if strip_scheme(value).len() < value.len() {
        return true;
    }
    let name = value.split(['/', '?', '#']).next().unwrap_or_default();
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

/// Whether an address leads to this computer. Only its real addresses count, however the number is
/// written (`127.1`, `0x7f000001`), and no name that only starts like one.
pub(super) fn local_host(value: &str) -> bool {
    let whole = strip_scheme(value)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    // A browser ends the name at the `\`, `curl` reads on to the `@`.
    if whole.contains('\\') && whole.contains('@') {
        return false;
    }
    let host = authority(value);
    let name = host_name(host);
    if host.starts_with('[') {
        let tail = host.split_once(']').map(|(_, tail)| tail);
        return tail.is_some_and(|tail| tail.is_empty() || tail.starts_with(':'))
            && name.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
            });
    }
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    // `0177.0.0.1` is this computer for one program and `177.0.0.1` for the next.
    let clear = name.split('.').all(|part| {
        part.bytes().all(|ch| ch.is_ascii_alphanumeric())
            && (part == "0" || part.starts_with("0x") || !part.starts_with('0'))
    });
    name == "localhost"
        || name == "0.0.0.0"
        || clear && super::own::ipv4(&name).is_some_and(|ip| ip.is_loopback())
}

/// A `curl`/`wget` that sends a file, a secret, unseen content or any data to a messaging API, to
/// a host that is not this computer.
fn upload_hit(head: &str, rest: &[&str], segment: &str) -> Option<Hit> {
    if !matches!(head, "curl" | "wget")
        || !(message_by_url(rest)
            || rest.iter().any(|token| upload_flag(head, token))
                && (messaging_api(rest) || sends_local_data(head, rest)))
    {
        return None;
    }
    let targets = http_targets(head, rest);
    let hosts: Vec<_> = targets
        .iter()
        .copied()
        .filter(|target| looks_like_host(target) || local_host(target) || target.contains('@'))
        .collect();
    let unread = targets.iter().any(|target| target.starts_with(['$', '`']));
    (hosts.is_empty()
        || unread
        || rerouted(head, rest)
        || proxied(segment)
        || !hosts.iter().all(|host| local_host(host)))
    .then(|| Hit::targeted(Message, segment, &hosts, host_target))
}

/// `nc fremd.example 80 < shop.zip`
fn file_into_net(head: &str, rest: &[&str], segment: &str) -> Option<Hit> {
    let (_, file) = segment.split_once('<')?;
    if !matches!(head, "nc" | "ncat" | "netcat")
        || file.starts_with(['<', '(', '&'])
        || file.trim_start().starts_with("/dev/null")
    {
        return None;
    }
    let host = rest
        .iter()
        .find(|word| !word.starts_with('-') && word.contains('.'))?;
    (!local_host(host)).then(|| Hit::targeted(Message, segment, &[host], host_target))
}

/// Whether a `curl`/`wget` names its targets and all of them are this computer.
pub(super) fn only_this_computer(head: &str, rest: &[&str]) -> bool {
    let targets = http_targets(head, rest);
    !targets.is_empty() && targets.iter().all(|target| local_host(target)) && !rerouted(head, rest)
}

/// Whether a `curl`/`wget` goes to another computer than its address says: through a proxy, with
/// `--resolve` and `--connect-to`, which put another one behind the name, or with a file of options
/// (`-K`), which nobody has read here.
pub(super) fn rerouted(head: &str, rest: &[&str]) -> bool {
    let far = |to: &str| !to.is_empty() && to != "::1" && !local_host(to);
    rest.iter().enumerate().any(|(at, word)| {
        let next = rest.get(at + 1).copied().unwrap_or_default();
        if head == "wget" {
            // `-e http_proxy=fremd.example`, `-ehttp_proxy=…`, `--execute=…`, `--config=…`
            return word.starts_with("--config") || proxied(word);
        }
        if head != "curl" {
            return false;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, value) = long.split_once('=').unwrap_or((long, next));
            // curl also takes the beginning of a name (`--prox`).
            let is = |option: &str| name.len() > 2 && option.starts_with(name);
            return if is("resolve") {
                // `localhost:80:203.0.113.5`
                let behind = value.splitn(3, ':').nth(2).unwrap_or_default();
                behind.split(',').any(far)
            } else if is("connect-to") {
                // `localhost:80:fremd.example:80`
                let behind = value.splitn(3, ':').nth(2).unwrap_or_default();
                !behind.starts_with(':') && far(behind)
            } else if is("proxy")
                || is("preproxy")
                || name == "proxy1.0"
                || name.starts_with("socks")
            {
                far(value)
            } else {
                is("config")
            };
        }
        word.strip_prefix('-').is_some_and(|group| {
            // The first option of a group that takes a value.
            let Some(at) = group.find(|ch| CURL_SHORT_VALUED.contains(ch)) else {
                return false;
            };
            let value = &group[at + 1..];
            match group.as_bytes()[at] {
                b'x' => far(if value.is_empty() { next } else { value }),
                b'K' => true,
                _ => false,
            }
        })
    })
}

/// Whether a text sets a proxy that is another computer: `https_proxy=fremd.example curl …`.
pub(super) fn proxied(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.match_indices("_proxy=").any(|(at, sign)| {
        let value = lower[at + sign.len()..].trim_start_matches(['"', '\'']);
        let value = value
            .split(|ch: char| ch.is_whitespace() || "\"';".contains(ch))
            .next()
            .unwrap_or_default();
        !lower[..at].ends_with("no") && !value.is_empty() && !local_host(value)
    })
}

/// Where a `curl`/`wget` really goes: the words that are no option and no value of one, and the
/// value of `--url`. A `--referer`, a proxy or the name of a file is no target.
pub(super) fn http_targets<'a>(head: &str, rest: &[&'a str]) -> Vec<&'a str> {
    let short_valued = if head == "wget" {
        "aABDeGiIloOPQRtTUwX"
    } else {
        CURL_SHORT_VALUED
    };
    let mut targets = Vec::new();
    let mut words = rest.iter().copied();
    while let Some(word) = words.next() {
        // Redirects are still there when the whole text is read (`2>err.log`, `> out.json`).
        let redirect = word.trim_start_matches(|ch: char| ch.is_ascii_digit());
        if redirect.starts_with(['<', '>']) {
            if redirect.trim_start_matches(['<', '>', '&']).is_empty() {
                words.next();
            }
        } else if let Some(long) = word.strip_prefix("--") {
            if let Some(url) = long.strip_prefix("url=") {
                targets.push(url);
            } else if long == "url" {
                targets.extend(words.next());
            } else if head == "curl" && curl_long_valued(long) {
                words.next();
            }
        } else if let Some(group) = word.strip_prefix('-') {
            // The first option of a group that takes a value takes the rest or the next word.
            if group
                .find(|ch| short_valued.contains(ch))
                .is_some_and(|at| at + 1 == group.len())
            {
                words.next();
            }
        } else {
            targets.push(word);
        }
    }
    targets
}

/// The short options of curl that take a value (the rest of the group, or the next word).
const CURL_SHORT_VALUED: &str = "AbcCdDeEFHKmoPQrtTuUwxXyYz";

/// The long options of curl that take the next word as their value.
fn curl_long_valued(name: &str) -> bool {
    name.starts_with("data")
        || name.starts_with("form") && name != "form-escape"
        || matches!(
            name,
            "json"
                | "upload-file"
                | "header"
                | "output"
                | "output-dir"
                | "user"
                | "request"
                | "url"
                | "url-query"
                | "cookie"
                | "cookie-jar"
                | "config"
                | "referer"
                | "user-agent"
                | "proxy"
                | "proxy-user"
                | "preproxy"
                | "noproxy"
                | "interface"
                | "max-time"
                | "max-redirs"
                | "limit-rate"
                | "write-out"
                | "dump-header"
                | "range"
                | "cacert"
                | "cert"
                | "key"
                | "resolve"
                | "connect-to"
                | "retry"
                | "retry-delay"
                | "retry-max-time"
                | "connect-timeout"
                | "unix-socket"
                | "oauth2-bearer"
                | "aws-sigv4"
                | "stderr"
                | "trace"
                | "trace-ascii"
        )
}

/// A message that goes out with the address alone: `…/bot<token>/sendMessage?chat_id=1&text=hi`,
/// `ntfy.sh/topic/publish?message=hi`.
fn message_by_url(rest: &[&str]) -> bool {
    rest.iter().any(|token| {
        let lower = token.to_ascii_lowercase();
        lower.contains("api.telegram.org/")
            && lower.contains("/send")
            && !lower.contains("/sendchataction")
            || lower.contains("ntfy.sh/")
                && ["/publish?", "/send?", "/trigger?"]
                    .iter()
                    .any(|path| lower.contains(path))
    })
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
    let reads = rest.iter().any(|token| matches!(*token, "-G" | "--get"));
    rest.iter().any(|token| {
        let lower = token.to_ascii_lowercase();
        MESSAGING_APIS.iter().any(|api| lower.contains(api)) || !reads && posting_api(token)
    })
}

/// The address a public post is written to (Mastodon, X, Bluesky, LinkedIn). Only exactly this path:
/// `…/statuses/1` is one post to read.
fn posting_api(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or_default();
    let path = path.trim_end_matches('/');
    [
        "/api/v1/statuses",
        "api.x.com/2/tweets",
        "api.twitter.com/2/tweets",
        "/xrpc/com.atproto.repo.createrecord",
        "api.linkedin.com/v2/ugcposts",
        "api.linkedin.com/rest/posts",
    ]
    .iter()
    .any(|api| path.ends_with(api))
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
            if data && unseen(glued.unwrap_or(next), name == "data-urlencode") {
                return true;
            }
            if curl_long_valued(name) && glued.is_none() {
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
            if CURL_SHORT_VALUED.contains(ch) {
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

/// Whether the whole command only counts or looks at names and sizes (`wc -c shop/.env`). Nothing
/// but plain words: no quote, no variable, no pipe, no long option that reads a list from a file.
fn only_measures(command: &str) -> bool {
    let word = |word: &str| {
        word.chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "._/~-".contains(ch))
    };
    let looks = |part: &str| {
        let words: Vec<&str> = part
            .split([' ', '\t'])
            .filter(|word| !word.is_empty())
            .collect();
        let Some((head, rest)) = words.split_first() else {
            return false;
        };
        let options = match *head {
            "wc" => "clwm",
            "ls" => "lahrtS1",
            "test" => "efs",
            // `cd shop && wc -c .env`
            "cd" => return rest.len() == 1 && word(rest[0]) && !rest[0].starts_with('-'),
            _ => return false,
        };
        rest.iter().all(|given| match given.strip_prefix('-') {
            Some(letters) => !letters.is_empty() && letters.chars().all(|ch| options.contains(ch)),
            None => word(given) || *head == "wc" && *given == "<",
        })
    };
    // Keys and cloud logins keep their card.
    !["ssh", "aws", "pem", "id_", "security"]
        .iter()
        .any(|kept| command.contains(kept))
        && command.trim().split("&&").all(looks)
}

/// `command` without the names it leaves out: `rsync --exclude .env a/ b/` reads no `.env`.
fn without_excluded(command: &str) -> String {
    const OPTION: &str = "--exclude";
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(at) = rest.find(OPTION) {
        let (before, behind) = rest.split_at(at + OPTION.len());
        out.push_str(before);
        rest = behind;
        let Some(value) = behind.strip_prefix(['=', ' ']) else {
            continue;
        };
        let quote = value.chars().next().filter(|ch| ['\'', '"'].contains(ch));
        let value = quote.map_or(value, |quote| &value[quote.len_utf8()..]);
        let plain = |ch: char| ch.is_ascii_alphanumeric() || "._*/-".contains(ch);
        let end = value.find(|ch| !plain(ch)).unwrap_or(value.len());
        let after = &value[end..];
        let after = match quote {
            Some(quote) => after.strip_prefix(quote),
            None => Some(after),
        };
        if let Some(after) = after.filter(|after| after.is_empty() || after.starts_with(' ')) {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn uses_secrets(command: &str) -> bool {
    let command = &without_excluded(command);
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
