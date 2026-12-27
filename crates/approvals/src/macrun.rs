//! Risk checks for the maintainer's Mac, reached through `botctl mac …`.
//!
//! The Mac is always allowed. Only four things ask first: sending in the maintainer's
//! name, buying or paying, permanent deletion and publishing. Account and security changes are
//! classified as `system` but ask only after an "Erst fragen" rule.
//! Unlike `mac.rs` there is no trash shim here: a plain `rm` really deletes.

use super::{Risk, RiskReason, RiskReason::*, bash, has_word, mac, merge, private};
use serde_json::Value;

const BACKTICK: char = '\u{60}';

/// A command that runs on the Mac (`botctl mac run`, `mac_run` kind). Every part of it is
/// judged and the findings are combined: the card reason is the worst one found anywhere, and
/// the targets are those of all parts.
pub fn classify_mac_run(command: &str) -> Risk {
    classify_mac_run_in(command, None)
}

/// The same for a command that starts in the folder `cwd` (`None`: the home folder).
pub fn classify_mac_run_in(command: &str, cwd: Option<&str>) -> Risk {
    super::spelling::with_plain(run_as_given(command, cwd), command, |text| {
        run_as_given(text, cwd)
    })
}

fn run_as_given(command: &str, cwd: Option<&str>) -> Risk {
    let _session = bash::Session::start();
    if command.len() > bash::MAX_INPUT {
        return mac::with_kind(bash::unclear(command), "mac_run");
    }
    // A script inside a script inside a script … is not read to its end: it asks.
    let Some(_hop) = bash::mac_hop() else {
        return mac::with_kind(bash::unclear(command), "mac_run");
    };
    let started = bash::started_scripts(command);
    let given = command;
    let command = &bash::resolve_names(&bash::strip_data_heredocs(command));
    // `defaults` is judged below by its domain, not by the generic "any write" rule.
    let base = critical_text(
        &rename_word(command, "defaults", "defaultz"),
        bash::Place::Away,
    );
    let mut risks = vec![mac::with_kind(base, "mac_run")];
    if let Some(text) = mac::hard_delete(command) {
        risks.push(mac::card("mac_run", Delete, text, command));
    }
    if has_word(command, "osascript") {
        // Once as written and once as the shell passes it on, so that the escaped quotes in
        // `osascript -e "do shell script \"rm x\""` are gone.
        for script in [command, &bash::tokenize(command).join("\n")] {
            risks.push(mac::with_kind(mac::classify_applescript(script), "mac_run"));
        }
    }
    special_parts(command, 0, command, &mut risks);
    risks.push(private::private_read("mac_run", command, cwd));
    risks.push(private::packed_on_mac(given));
    for script in &started {
        if !matches!(script.reader, bash::Reader::Shell) {
            risks.push(private::private_read("mac_run", &script.text, cwd));
        }
        if matches!(script.reader, bash::Reader::Code) {
            risks.push(private::code_read("mac_run", &script.text));
        }
        risks.push(match script.reader {
            bash::Reader::Shell => classify_mac_run_in(&script.text, cwd),
            bash::Reader::Code => mac::with_kind(script.risk(bash::Place::Away), "mac_run"),
            bash::Reader::AppleScript => {
                mac::with_kind(mac::classify_applescript(&script.text), "mac_run")
            }
        });
    }
    if bash::over() {
        return mac::with_kind(bash::unclear(command), "mac_run");
    }
    bash::show_command(merge(risks), given)
}

/// The account tools and shortcuts of every part of `command`, also inside a `sh -c`, `su -c`,
/// `eval` or `env -S` script.
fn special_parts(command: &str, depth: usize, whole: &str, risks: &mut Vec<Risk>) {
    for segment in bash::segments(command) {
        let tokens = bash::tokenize(bash::strip_keywords(&segment));
        let wrapped = strip_wrappers(&tokens);
        let tokens = wrapped.words;
        if let Some((reason, text, targets)) = security_change(tokens) {
            risks.push(mac::card_with_targets(
                "mac_run", reason, text, whole, targets,
            ));
        }
        risks.push(mac::with_kind(run_shortcut(tokens), "mac_run"));
        if depth >= 4 {
            continue;
        }
        if let Some(script) = wrapped.script {
            let script = format!("{script} {}", tokens.join(" "));
            special_parts(&script, depth + 1, whole, risks);
        }
        if let Some(script) = embedded_script(tokens) {
            special_parts(&script, depth + 1, whole, risks);
        }
    }
}

/// The script a shell, `su` or `eval` runs.
pub(super) fn embedded_script(tokens: &[String]) -> Option<String> {
    let (head, rest) = tokens.split_first()?;
    match head.rsplit('/').next().unwrap_or(head) {
        head if bash::SHELLS.contains(&head) => shell_script(rest).map(str::to_string),
        "su" => {
            let words: Vec<&str> = rest.iter().map(String::as_str).collect();
            bash::su_script(&words).map(str::to_string)
        }
        "eval" => Some(rest.join(" ")),
        _ => None,
    }
}

/// The script of `sh -c 'script'` (also `-lc`, `-c -- 'script'`).
fn shell_script(rest: &[String]) -> Option<&str> {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let script = bash::shell_c_script(&words)?;
    rest.iter()
        .map(String::as_str)
        .find(|word| std::ptr::eq(*word, script))
}

/// `shortcuts run NAME` and `open shortcuts://run-shortcut?name=NAME`, judged by the name.
fn run_shortcut(tokens: &[String]) -> Risk {
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let Some((head, rest)) = tokens.split_first() else {
        return Risk::Free;
    };
    let valued = ["-i", "--input-path", "-o", "--output-path", "--output-type"];
    let name = match head.rsplit('/').next() {
        Some("shortcuts") => match bash::operands(rest, &valued).as_slice() {
            ["run", name, ..] => Some(*name),
            _ => None,
        },
        Some("open") => rest
            .iter()
            .find_map(|url| url.strip_prefix("shortcuts://"))
            .and_then(|url| url.split_once("name="))
            .map(|(_, name)| name.split('&').next().unwrap_or(name)),
        _ => None,
    };
    name.map_or(Risk::Free, mac::classify_shortcut)
}

/// What a shell command on the Mac could overwrite. Overwriting counts as deleting: the old
/// content is gone. Only the Mac knows which paths exist, so a command that writes somewhere
/// is turned into a check script the server runs there first.
#[derive(Debug, PartialEq, Eq)]
pub enum MacOverwrite {
    /// The command writes nothing that could replace a file.
    Nothing,
    /// It writes somewhere that cannot be read from the text (a variable, a glob): ask.
    Unknown,
    /// A `sh` script that exits 0 when one of the targets exists already.
    Check(String),
}

/// Where relative paths of a command point: the folder the check runs in, a folder the command
/// `cd`s into (a shell word), or a place that cannot be read from the text.
#[derive(Clone)]
enum Cwd {
    Same,
    At(String),
    Unknown,
}

/// The paths a shell command writes to: `>` and `: >` onto a path, `tee` without `-a`, `cp`, `mv`
/// and `install`, `curl -o`, `wget -O`, `sed -i`, `dd of=`, `truncate`, `rsync` and `ditto` onto a
/// path. Wrappers (`nohup`, `timeout`, `env`, `sudo` …) and `sh -c 'script'` are looked through,
/// and a `cd` to a literal folder moves where relative paths point.
pub fn classify_mac_overwrite(command: &str) -> MacOverwrite {
    if command.len() > bash::MAX_INPUT {
        return MacOverwrite::Unknown;
    }
    let command = &bash::resolve_names(command);
    match overwrite_checks(&plain_redirects(command), &mut Cwd::Same, 0, false) {
        Err(()) => MacOverwrite::Unknown,
        Ok(checks) if checks.is_empty() => MacOverwrite::Nothing,
        Ok(checks) => MacOverwrite::Check(format!(
            "chk() {{ [ -e \"$1\" ] || [ -L \"$1\" ]; }}\n{}\nexit 1\n",
            checks.join("\n")
        )),
    }
}

/// The paths a command writes, as a check like `classify_mac_overwrite`'s, for a command that
/// gives `MacOverwrite::Unknown` only because of a glob (`~/Brain/*.md`, `cp ~/Brain/*.md
/// ~/Export/`): the globs stay bare, so the check runs on the real paths the Mac expands. `None`
/// when a target is still unreadable (a variable, a substitution, an unknown `cd`, `xargs` …).
/// The brain-folder guard uses it: only what is written counts, not what is read.
pub fn mac_write_check(command: &str) -> Option<String> {
    if command.len() > bash::MAX_INPUT {
        return None;
    }
    let command = &bash::resolve_names(command);
    let checks = overwrite_checks(&plain_redirects(command), &mut Cwd::Same, 0, true).ok()?;
    // zsh (the Mac runs `zsh -lc`) stops the whole script with exit 1 at a glob that matches
    // nothing and at a bad pattern (an unbalanced `[` like `Idee [v2.md`), which would skip the
    // later checks; like `sh` it keeps such a word as it is. `cshnullglob` or `nullglob` from the
    // user's `~/.zshenv` would override `nonomatch` (2026-12-17), so both are switched off.
    (!checks.is_empty()).then(|| {
        format!(
            "chk() {{ [ -e \"$1\" ] || [ -L \"$1\" ]; }}\n\
             [ -n \"$ZSH_VERSION\" ] && unsetopt nullglob cshnullglob && setopt nonomatch nobadpattern\n{}\nexit 1\n",
            checks.join("\n")
        )
    })
}

/// `>|` and `>&file` are plain `>` for the check (`bash::segments` would cut both at `|`/`&`).
/// `>&2` and `>&-` copy or close a descriptor and stay.
pub(super) fn plain_redirects(command: &str) -> String {
    let mut out = String::new();
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if ch != '>' {
            continue;
        }
        match chars.peek() {
            Some('|') => {
                chars.next();
            }
            Some('&') => {
                let after = chars.clone().skip(1).find(|c| !c.is_whitespace());
                if after.is_some_and(|c| !c.is_ascii_digit() && c != '-') {
                    chars.next();
                }
            }
            _ => {}
        }
    }
    out
}

/// The checks of every segment, or `Err` when a target cannot be read from the text.
fn overwrite_checks(
    command: &str,
    cwd: &mut Cwd,
    depth: usize,
    globs: bool,
) -> Result<Vec<String>, ()> {
    if depth > 3 {
        return Err(());
    }
    let nested = command.contains(['(', ')', '{']);
    let mut checks = Vec::new();
    for segment in bash::segments(command) {
        let (words, targets) = words_and_redirects(bash::strip_keywords(&segment));
        for target in targets.iter().filter(|t| {
            !t.starts_with("/dev/") && !t.starts_with("$TMPDIR/") && !t.starts_with("${TMPDIR}/")
        }) {
            checks.push(target_check(target, cwd, globs).ok_or(())?);
        }
        let start = words
            .iter()
            .position(|word| !bash::assignment(word))
            .unwrap_or(words.len());
        let wrapped = strip_wrappers(&words[start..]);
        // `env -S 'cp a ~/x'`: a command line in a string.
        if wrapped.script.is_some() {
            return Err(());
        }
        let (words, piped_args) = (wrapped.words, wrapped.xargs);
        let Some(head) = words.first().map(|t| t.rsplit('/').next().unwrap_or(t)) else {
            continue;
        };
        let rest = &words[1..];
        if piped_args && ARGS_WRITERS.contains(&head) && (head != "sed" || sed_in_place(rest)) {
            return Err(()); // the targets come from the input
        }
        let operands: Vec<&str> = rest
            .iter()
            .map(String::as_str)
            .filter(|t| !t.starts_with('-'))
            .collect();
        let flags: Vec<&str> = rest
            .iter()
            .map(String::as_str)
            .filter(|t| t.starts_with('-'))
            .collect();
        match head {
            "cd" | "pushd" | "popd" => {
                *cwd = match (head, operands.first()) {
                    ("popd", _) => Cwd::Unknown,
                    _ if rest.iter().any(|token| token == "-") => Cwd::Unknown,
                    (_, None) => Cwd::At("\"$HOME\"".to_string()),
                    // A subshell or group may end before the next command.
                    (_, Some(dir)) if !nested => {
                        path_word(dir, cwd, false).map_or(Cwd::Unknown, Cwd::At)
                    }
                    _ => Cwd::Unknown,
                };
            }
            head if head == "su" || bash::SHELLS.contains(&head) => {
                let script = if head == "su" {
                    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
                    bash::su_script(&words)
                } else {
                    shell_script(rest)
                };
                let Some(script) = script else {
                    continue;
                };
                if script.contains(['$', BACKTICK]) {
                    return Err(());
                }
                checks.extend(overwrite_checks(
                    script,
                    &mut cwd.clone(),
                    depth + 1,
                    globs,
                )?);
            }
            "cp" | "mv" | "install" => {
                if flags
                    .iter()
                    .any(|f| *f == "-t" || f.starts_with("--target"))
                {
                    return Err(());
                }
                if flags.iter().any(|f| *f == "-n" || *f == "--no-clobber") {
                    continue;
                }
                let [sources @ .., dest] = operands.as_slice() else {
                    continue;
                };
                if sources.is_empty() {
                    continue;
                }
                checks.push(copy_check(sources, dest, cwd, globs).ok_or(())?);
            }
            "tee" => {
                if flags.iter().any(|f| *f == "-a" || *f == "--append") {
                    continue;
                }
                for target in operands {
                    checks.push(target_check(target, cwd, globs).ok_or(())?);
                }
            }
            // What AppleScript hands to a shell replaces files like a command of its own.
            "osascript" => {
                let inner = crate::mac::shell_commands(&rest.join("\n"));
                if inner.unread {
                    return Err(());
                }
                for command in inner.commands {
                    checks.extend(overwrite_checks(
                        &plain_redirects(&command),
                        &mut cwd.clone(),
                        depth + 1,
                        globs,
                    )?);
                }
            }
            name if bash::interpreter(name) => {
                for file in edited_in_place(name, rest) {
                    checks.push(target_check(file, cwd, globs).ok_or(())?);
                }
                if let Some(code) = given_code(rest) {
                    for target in code_writes(code)? {
                        checks.push(target_check(&target, cwd, false).ok_or(())?);
                    }
                }
            }
            "curl" => {
                // `-O` names the file after the URL. With `-J` the server names it, and curl
                // then refuses to replace one.
                let remote = rest.iter().any(|t| {
                    t.starts_with("--remote-name")
                        || short_flags(t).is_some_and(|group| group.contains('O'))
                });
                let served = rest.iter().any(|t| {
                    t == "--remote-header-name"
                        || short_flags(t).is_some_and(|group| group.contains('J'))
                });
                // `--output-dir` also moves a `-o` file: not worked out here.
                if !remote && rest.iter().any(|t| t.starts_with("--output-dir")) {
                    return Err(());
                }
                if remote && !served {
                    let dir = rest
                        .iter()
                        .position(|t| t == "--output-dir")
                        .and_then(|at| rest.get(at + 1).map(String::as_str))
                        .or_else(|| rest.iter().find_map(|t| t.strip_prefix("--output-dir=")));
                    let urls: Vec<&str> = rest
                        .iter()
                        .map(String::as_str)
                        .filter(|t| t.contains("://"))
                        .collect();
                    if urls.is_empty() {
                        return Err(());
                    }
                    for url in urls {
                        let path = url.split(['?', '#']).next().unwrap_or(url);
                        let name = path.rsplit('/').next().unwrap_or_default();
                        if name.is_empty() {
                            continue; // curl stops at an address without a file name
                        }
                        let target = match dir {
                            Some(dir) => format!("{}/{name}", dir.trim_end_matches('/')),
                            None => name.to_string(),
                        };
                        checks.push(target_check(&target, cwd, globs).ok_or(())?);
                    }
                }
                for (index, token) in rest.iter().enumerate() {
                    let target = if token == "--output" {
                        rest.get(index + 1).map(String::as_str)
                    } else if let Some(file) = token.strip_prefix("--output=") {
                        Some(file)
                    } else if token.starts_with('-') && !token.starts_with("--") {
                        // `-o FILE`, `-sSLo FILE` or `-oFILE`.
                        match token.find('o') {
                            Some(at) if at == token.len() - 1 => {
                                rest.get(index + 1).map(String::as_str)
                            }
                            Some(1) => Some(&token[2..]),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(file) = target.filter(|f| !f.is_empty() && *f != "-")
                        && !file.starts_with("/dev/")
                    {
                        checks.push(target_check(file, cwd, globs).ok_or(())?);
                    }
                }
            }
            "wget" => {
                for (index, token) in rest.iter().enumerate() {
                    let file = if token == "-O" || token == "--output-document" {
                        rest.get(index + 1).map(String::as_str)
                    } else if let Some(file) = token.strip_prefix("--output-document=") {
                        Some(file)
                    } else {
                        token.strip_prefix("-O").filter(|file| !file.is_empty())
                    };
                    if let Some(file) = file.filter(|f| *f != "-" && !f.starts_with("/dev/")) {
                        checks.push(target_check(file, cwd, globs).ok_or(())?);
                    }
                }
            }
            "ln" if flags
                .iter()
                .any(|f| *f == "--force" || short_flags(f).is_some_and(|g| g.contains('f'))) =>
            {
                match operands.as_slice() {
                    [] => {}
                    [only] => {
                        let name = only
                            .trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .unwrap_or(only);
                        checks.push(target_check(name, cwd, globs).ok_or(())?);
                    }
                    [sources @ .., dest] => {
                        checks.push(copy_check(sources, dest, cwd, globs).ok_or(())?);
                    }
                }
            }
            "unzip"
                if flags
                    .iter()
                    .any(|f| short_flags(f).is_some_and(|g| g.contains('o'))) =>
            {
                checks.push(unzip_check(rest, cwd).ok_or(())?);
            }
            "tar" | "bsdtar" | "gtar" if extracts(rest) => {
                checks.push(tar_check(rest, cwd).ok_or(())?);
            }
            "find" if finds_a_writer(rest) => return Err(()),
            "dd" => {
                for file in rest.iter().filter_map(|t| t.strip_prefix("of=")) {
                    if !file.is_empty() && !file.starts_with("/dev/") {
                        checks.push(target_check(file, cwd, globs).ok_or(())?);
                    }
                }
            }
            "sed" if sed_in_place(rest) => {
                let mut files = Vec::new();
                let mut has_script = false;
                let mut skip = false;
                for token in rest {
                    if std::mem::take(&mut skip) {
                        continue;
                    }
                    if let Some(long) = token.strip_prefix("--") {
                        has_script |= long.starts_with("expression=") || long.starts_with("file=");
                        skip = long == "expression" || long == "file";
                    } else if let Some(group) = token.strip_prefix('-').filter(|g| !g.is_empty()) {
                        if !group.contains('i') && (group.ends_with('e') || group.ends_with('f')) {
                            has_script = true;
                            skip = true;
                        }
                    } else if !token.is_empty() {
                        files.push(token.as_str());
                    }
                }
                if !has_script && !files.is_empty() {
                    files.remove(0);
                }
                for file in files {
                    checks.push(target_check(file, cwd, globs).ok_or(())?);
                }
            }
            "truncate" => {
                // `-s +N` only grows the file; any other size can cut off content.
                let mut skip = false;
                let mut grows = false;
                let mut files = Vec::new();
                for (index, token) in rest.iter().enumerate() {
                    if std::mem::take(&mut skip) {
                        continue;
                    }
                    if matches!(token.as_str(), "-s" | "--size" | "-r" | "--reference") {
                        grows |= matches!(token.as_str(), "-s" | "--size")
                            && rest
                                .get(index + 1)
                                .is_some_and(|size| size.starts_with('+'));
                        skip = true;
                    } else if let Some(size) = token.strip_prefix("--size=") {
                        grows |= size.starts_with('+');
                    } else if !token.starts_with('-') {
                        files.push(token.as_str());
                    }
                }
                for file in files.into_iter().filter(|_| !grows) {
                    checks.push(target_check(file, cwd, globs).ok_or(())?);
                }
            }
            "rsync" | "ditto" => {
                if flags
                    .iter()
                    .any(|f| *f == "-n" || *f == "--dry-run" || *f == "--ignore-existing")
                {
                    continue;
                }
                // Skip what flags take as a separate value (`-e ssh`, `--exclude x`).
                let mut dests = Vec::new();
                let mut skip = false;
                for token in rest {
                    if std::mem::take(&mut skip) {
                        continue;
                    }
                    if token.starts_with('-') {
                        skip = head == "rsync"
                            && [
                                "-e",
                                "-f",
                                "-T",
                                "--rsh",
                                "--exclude",
                                "--include",
                                "--filter",
                            ]
                            .iter()
                            .chain(&["--exclude-from", "--include-from", "--files-from"])
                            .any(|long| token == long);
                    } else {
                        dests.push(token.as_str());
                    }
                }
                if let [_, .., dest] = dests.as_slice() {
                    // Only a destination on this Mac can be checked; a host is not this Mac.
                    if !dest.contains(':') {
                        checks.push(target_check(dest, cwd, globs).ok_or(())?);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(checks)
}

/// The letters of a short flag group (`-sSLO` gives `sSLO`); `None` for words and `--long`.
fn short_flags(token: &str) -> Option<&str> {
    token
        .strip_prefix('-')
        .filter(|group| !group.is_empty() && !group.starts_with('-'))
}

/// `tar -x`, `-xzf`, `--extract`, `--get`, or the old style `tar xzf a.tgz`.
fn extracts(rest: &[String]) -> bool {
    rest.iter().enumerate().any(|(index, token)| {
        token == "--extract"
            || token == "--get"
            || short_flags(token).is_some_and(|group| group.contains('x'))
            || index == 0
                && !token.starts_with('-')
                && token.contains('x')
                && token.chars().all(|c| c.is_ascii_alphabetic())
    })
}

/// `find … -exec cp {} dest \;` (also `-execdir`, `-ok`, `-okdir`) with a command that writes
/// files, or a shell that could run anything.
fn finds_a_writer(rest: &[String]) -> bool {
    rest.iter().enumerate().any(|(index, token)| {
        if !["-exec", "-execdir", "-ok", "-okdir"].contains(&token.as_str()) {
            return false;
        }
        let command: Vec<&str> = rest[index + 1..]
            .iter()
            .map(String::as_str)
            .take_while(|word| !matches!(*word, ";" | "+" | "\\;"))
            .collect();
        let name = command
            .first()
            .map(|word| word.rsplit('/').next().unwrap_or(word));
        match name {
            Some("cp" | "mv" | "tee" | "dd" | "install" | "rsync" | "ditto" | "truncate")
            | Some("eval") => true,
            Some(shell) if bash::SHELLS.contains(&shell) => true,
            Some("sed") => command[1..].iter().any(|word| {
                word.starts_with("--in-place") || short_flags(word).is_some_and(|g| g.contains('i'))
            }),
            _ => false,
        }
    })
}

/// Commands that write to the places named in their arguments.
const ARGS_WRITERS: &[&str] = &[
    "cp", "mv", "install", "tee", "truncate", "rsync", "ditto", "sed",
];

/// `sed -i`, `-i.bak`, `-ni`, `--in-place`: edits the named files in place.
fn sed_in_place(rest: &[String]) -> bool {
    rest.iter().any(|token| {
        token.starts_with("--in-place")
            || token.starts_with('-') && !token.starts_with("--") && token.contains('i')
    })
}

/// The words of a segment (quotes removed) and the targets of its `>` redirects. An unquoted
/// `>` splits a word: `x>~/a`, `2>f`, `&>f`, `>|f`. `>>` appends and `>&2` copies a
/// descriptor, so neither is a target.
pub(super) fn words_and_redirects(segment: &str) -> (Vec<String>, Vec<String>) {
    #[derive(PartialEq)]
    enum Next {
        Word,
        Target,
        Skip,
        Descriptor,
    }
    let mut words = Vec::new();
    let mut targets = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut next = Next::Word;
    let mut chars = segment.chars().peekable();
    let mut finish = |current: &mut String, started: &mut bool, next: &mut Next| {
        if !std::mem::take(started) {
            return;
        }
        let word = std::mem::take(current);
        match std::mem::replace(next, Next::Word) {
            Next::Word => words.push(word),
            Next::Target => targets.push(word),
            Next::Skip => {}
            Next::Descriptor => {
                if !(word == "-" || word.chars().all(|c| c.is_ascii_digit())) {
                    targets.push(word);
                }
            }
        }
    };
    while let Some(ch) = chars.next() {
        match quote {
            Some(end) if ch == end => quote = None,
            Some('"') if ch == '\\' => current.extend(chars.next()),
            Some(_) => current.push(ch),
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                '\\' => {
                    current.extend(chars.next());
                    started = true;
                }
                '>' => {
                    // A file descriptor or `&` in front belongs to the operator.
                    if started && (current == "&" || current.chars().all(|c| c.is_ascii_digit())) {
                        current.clear();
                        started = false;
                    } else {
                        finish(&mut current, &mut started, &mut next);
                    }
                    next = if chars.next_if_eq(&'>').is_some() {
                        Next::Skip
                    } else if chars.next_if_eq(&'&').is_some() {
                        Next::Descriptor
                    } else {
                        chars.next_if_eq(&'|');
                        Next::Target
                    };
                }
                ch if ch.is_whitespace() => finish(&mut current, &mut started, &mut next),
                _ => {
                    current.push(ch);
                    started = true;
                }
            },
        }
    }
    finish(&mut current, &mut started, &mut next);
    (words, targets)
}

/// What is left of a command after its wrappers.
pub(super) struct Wrapped<'a> {
    pub(super) words: &'a [String],
    /// `xargs` was one of the wrappers: the arguments come from the input.
    pub(super) xargs: bool,
    /// The string of `env -S`: a command line of its own.
    pub(super) script: Option<String>,
}

/// The command after wrappers like `nohup`, `timeout 5`, `nice -n 5`, `env A=b`, `command`,
/// `exec`, `time`, `sudo`, `caffeinate -i`, zsh's `noglob` and `-`, with the values of their
/// options skipped (`env -u HOME`, `sudo -u root`, `timeout -s KILL 5`).
pub(super) fn strip_wrappers(words: &[String]) -> Wrapped<'_> {
    let mut at = 0;
    let mut xargs = false;
    let mut script = None;
    while let Some(word) = words.get(at) {
        if bash::assignment(word) {
            at += 1;
            continue;
        }
        let name = word.rsplit('/').next().unwrap_or(word);
        if name == "env" {
            let call = bash::env_call(&words[at + 1..]);
            at += 1 + call.start;
            script = script.or(call.script);
            continue;
        }
        if name == "botctl"
            && let Some(start) = bash::secret_run_command(&words[at + 1..])
        {
            at += 1 + start;
            continue;
        }
        // Flags that take the next word as their value.
        let (valued, positional): (&[&str], usize) = match name {
            // `-`, `noglob` and `nocorrect`: zsh precommand modifiers (`- rm x` runs `rm x`).
            "nohup" | "builtin" | "command" | "-" | "noglob" | "nocorrect" => (&[], 0),
            "exec" => (&["-a"], 0),
            "time" => (&["-f", "-o"], 0),
            "stdbuf" => (&["-i", "-o", "-e"], 0),
            "nice" => (&["-n"], 0),
            "caffeinate" => (&["-t", "-w"], 0),
            "arch" => (&["-arch", "-d", "-e"], 0),
            "doas" => (&["-u", "-C", "-a"], 0),
            "timeout" => (&["-s", "-k"], 1),
            "sshpass" => (&["-p", "-f", "-d", "-P"], 0),
            "sudo" => (
                &[
                    "-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U", "-r", "-t", "--user",
                    "--group", "--host", "--prompt", "--chdir", "--role", "--type",
                ],
                0,
            ),
            "xargs" => {
                xargs = true;
                (&["-I", "-n", "-P", "-L", "-s", "-d", "-E", "-a"], 0)
            }
            _ => break,
        };
        at += 1;
        while let Some(flag) = words.get(at).filter(|w| w.starts_with('-') && w.len() > 1) {
            at += if valued.contains(&flag.as_str()) {
                2
            } else {
                1
            };
        }
        at += positional.min(words.len().saturating_sub(at));
    }
    Wrapped {
        words: &words[at.min(words.len())..],
        xargs,
        script,
    }
}

/// The exit code of a check that cannot look into the archive yet (another part of the command
/// makes it first): what it replaces is not known.
pub const UNKNOWN_TARGETS: i64 = 9;

/// A check for every entry `list` names, below the folder `dir`. `None` when a word cannot be read.
fn archive_check(archive: &str, list: &str, dir: Option<&str>, cwd: &Cwd) -> Option<String> {
    let archive = path_word(archive, cwd, false)?;
    let dir = match dir {
        Some(dir) => path_word(dir, cwd, false)?,
        None => path_word(".", cwd, false)?,
    };
    Some(format!(
        "[ -f {archive} ] || exit {UNKNOWN_TARGETS}\n\
         while IFS= read -r _e; do case \"$_e\" in */|'') ;; *) chk {dir}/\"${{_e#./}}\" && exit 0;; esac; done <<ORBITBOT_LIST\n\
         $({list} {archive} 2>/dev/null)\n\
         ORBITBOT_LIST"
    ))
}

fn unzip_check(rest: &[String], cwd: &Cwd) -> Option<String> {
    let dir = rest
        .iter()
        .position(|t| t == "-d")
        .and_then(|at| rest.get(at + 1));
    let archive = rest
        .iter()
        .find(|t| !t.starts_with('-') && Some(*t) != dir)?;
    archive_check(archive, "unzip -Z1", dir.map(String::as_str), cwd)
}

/// `tar -xf a.tgz`, `tar xzf a.tgz -C dir`. `None` for input from a pipe and for options that
/// rename what comes out.
fn tar_check(rest: &[String], cwd: &Cwd) -> Option<String> {
    if rest
        .iter()
        .any(|t| t.starts_with("--strip-components") || t.starts_with("--transform") || t == "-s")
    {
        return None;
    }
    let mut archive = None;
    let mut dir = None;
    let mut at = 0;
    while let Some(word) = rest.get(at) {
        let next = rest.get(at + 1).map(String::as_str);
        if let Some(file) = word.strip_prefix("--file=") {
            archive = Some(file);
        } else if let Some(to) = word.strip_prefix("--directory=") {
            dir = Some(to);
        } else if word == "--file" {
            archive = next;
        } else if word == "-C" || word == "--directory" {
            dir = next;
        } else if !word.starts_with("--")
            && (word.starts_with('-') || at == 0)
            && word.ends_with('f')
        {
            archive = next;
        }
        at += 1;
    }
    let archive = archive.filter(|file| *file != "-")?;
    archive_check(archive, "tar -tf", dir, cwd)
}

/// What Python, Ruby, JavaScript or Perl code hands to a shell or starts.
#[derive(Debug, Default)]
pub(crate) struct CodeCommands {
    pub commands: Vec<String>,
    /// One of them is only known when the code runs.
    pub unsure: bool,
}

pub(crate) fn code_commands(name: &str, code: &str) -> CodeCommands {
    let mut calls = vec![
        "system(",
        "system \"",
        "system '",
        "popen(",
        "subprocess.run(",
        "subprocess.call(",
        "subprocess.Popen(",
        "check_output(",
        "check_call(",
        "execSync(",
        "execFileSync(",
        "spawnSync(",
        "spawn(",
    ];
    // `exec(` runs a program in JavaScript; elsewhere it is something else.
    if code.contains("child_process") {
        calls.extend(["exec(", "execFile("]);
    }
    let mut found = CodeCommands::default();
    for call in calls {
        for (at, _) in code.match_indices(call) {
            // A longer name ends in the same letters (`filesystem(`, `execSync(`).
            let inside_a_name = code[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            if inside_a_name {
                continue;
            }
            if let Some(text) = call.strip_suffix(['"', '\'']) {
                let from = at + text.len();
                let rest = &code[from..];
                let quote = rest.chars().next().unwrap_or('"');
                match rest[1..].split_once(quote) {
                    Some((command, _)) if !command.contains(['\\', '$', '#']) => {
                        found.commands.push(command.to_string());
                    }
                    _ => found.unsure = true,
                }
                continue;
            }
            match started(&arguments(&code[at + call.len()..])) {
                Some(command) => found.commands.push(command),
                None => found.unsure = true,
            }
        }
    }
    if name == "ruby" || name == "perl" {
        for (index, part) in code.split('`').enumerate() {
            if index % 2 == 1 {
                match part.contains(['$', '#']) {
                    false => found.commands.push(part.to_string()),
                    true => found.unsure = true,
                }
            }
        }
    }
    found
}

/// The command of a call with these arguments: one text, a list of words, or a program and the
/// list of its arguments.
fn started(args: &[&str]) -> Option<String> {
    let words = |text: &str| -> Option<Vec<String>> {
        let inner = text.trim().strip_prefix('[')?.strip_suffix(']')?;
        arguments(&format!("{inner})"))
            .iter()
            .filter(|word| !word.trim().is_empty())
            .map(|word| literal(word.trim()))
            .collect()
    };
    let quoted = |word: &String| {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./~=:".contains(c);
        match !word.is_empty() && word.chars().all(plain) {
            true => word.clone(),
            false => format!("'{}'", word.replace('\'', "'\\''")),
        }
    };
    let join = |words: &[String]| words.iter().map(quoted).collect::<Vec<_>>().join(" ");
    let first = args.first()?.trim();
    if let Some(list) = words(first) {
        return Some(join(&list));
    }
    let program = literal(first)?;
    match args.get(1).map(|second| second.trim()) {
        Some(second) if second.starts_with('[') => {
            let mut all = vec![program];
            all.extend(words(second)?);
            Some(join(&all))
        }
        _ => Some(program),
    }
}

/// The code an interpreter is given on the command line (`-c`, `-e`, `-pe` …).
pub(crate) fn given_code(rest: &[String]) -> Option<&String> {
    let at = rest.iter().position(|t| {
        t == "-r" || short_flags(t).is_some_and(|group| group.ends_with(['c', 'e']))
    })?;
    rest.get(at + 1)
}

/// The files `perl -i` and `ruby -i` change where they are.
fn edited_in_place<'a>(name: &str, rest: &'a [String]) -> Vec<&'a str> {
    let in_place = |t: &String| {
        t.strip_prefix('-').is_some_and(|group| {
            group
                .trim_start_matches(['p', 'n', 'l', 'a', 'w', '0'])
                .starts_with('i')
        })
    };
    if !(name == "perl" || name == "ruby") || !rest.iter().any(in_place) {
        return Vec::new();
    }
    let code = given_code(rest);
    rest.iter()
        .filter(|t| !t.starts_with('-') && Some(*t) != code)
        .map(String::as_str)
        .collect()
}

/// The files Python, Ruby, JavaScript or Perl code writes or replaces, as far as it names them.
/// `Err` when it writes to a name the text does not hold.
fn code_writes(code: &str) -> Result<Vec<String>, ()> {
    // (call, which argument is the target, the mode argument must ask for writing)
    const CALLS: [(&str, usize, bool); 20] = [
        ("open(", 0, true),
        ("File.open(", 0, true),
        ("File.write(", 0, false),
        ("writeFileSync(", 0, false),
        ("writeFile(", 0, false),
        ("createWriteStream(", 0, false),
        ("shutil.copy(", 1, false),
        ("shutil.copy2(", 1, false),
        ("shutil.copyfile(", 1, false),
        ("shutil.move(", 1, false),
        ("os.replace(", 1, false),
        ("os.rename(", 1, false),
        ("copyFileSync(", 1, false),
        ("renameSync(", 1, false),
        ("FileUtils.cp(", 1, false),
        ("FileUtils.mv(", 1, false),
        ("os.truncate(", 0, false),
        ("truncateSync(", 0, false),
        (".write_text(", usize::MAX, false),
        (".write_bytes(", usize::MAX, false),
    ];
    let mut found = Vec::new();
    for (call, target, by_mode) in CALLS {
        for (at, _) in code.match_indices(call) {
            // `os.open(`, `urlopen(`: another function.
            if call == "open("
                && code[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_')
            {
                continue;
            }
            if target == usize::MAX {
                // `Path("x").write_text(…)`.
                let before = code[..at].trim_end_matches(')');
                let name = before
                    .rsplit_once("Path(")
                    .and_then(|(_, name)| literal(name.trim()))
                    .ok_or(())?;
                found.push(name);
                continue;
            }
            let args = arguments(&code[at + call.len()..]);
            if by_mode {
                let mode = args.get(1).map_or("", |mode| mode.trim());
                // Perl: `open(my $f, ">", "x")`, `open(F, ">x")`.
                if let Some(to) = literal(mode).filter(|mode| mode.starts_with('>')) {
                    match to.strip_prefix('>') {
                        Some("") => {
                            found.push(args.get(2).and_then(|a| literal(a.trim())).ok_or(())?);
                        }
                        Some(name) if !name.starts_with('>') => found.push(name.trim().to_string()),
                        _ => {}
                    }
                    continue;
                }
                // Reading, and appending, lose nothing; `x` only makes new files.
                let mode = mode.strip_prefix("mode=").unwrap_or(mode);
                if !mode.trim_matches(['"', '\'']).contains('w') {
                    continue;
                }
            }
            let name = args.get(target).and_then(|a| literal(a.trim())).ok_or(())?;
            found.push(name);
        }
    }
    Ok(found)
}

/// The text of a quoted string that is nothing but that.
fn literal(word: &str) -> Option<String> {
    let quote = word.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = word.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains([quote, '\\', '$', '{', '#'])).then(|| inner.to_string())
}

/// The arguments of a call, from behind its `(` to the matching `)`.
fn arguments(rest: &str) -> Vec<&str> {
    let (mut found, mut depth, mut from, mut quote) = (Vec::new(), 0usize, 0, None);
    let mut escaped = false;
    for (at, ch) in rest.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match quote {
            Some(end) => match ch {
                '\\' => escaped = true,
                ch if ch == end => quote = None,
                _ => {}
            },
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                ')' => {
                    found.push(&rest[from..at]);
                    return found;
                }
                ',' if depth == 0 => {
                    found.push(&rest[from..at]);
                    from = at + 1;
                }
                _ => {}
            },
        }
    }
    found
}

/// The shell word for the file of a script (`scripts`): `None` when its name is not written out.
pub(super) fn script_word(path: &str) -> Option<String> {
    path_word(path, &Cwd::Same, false)
}

/// A script that tells whether one path exists on the Mac (for `botctl mac push --overwrite`).
pub fn mac_path_exists_script(path: &str) -> Option<String> {
    target_check(path, &Cwd::Same, false)
        .map(|check| format!("chk() {{ [ -e \"$1\" ] || [ -L \"$1\" ]; }}\n{check}\nexit 1\n"))
}

/// Bigger than this, a file is not copied aside before it is replaced.
const MOST_SAVED: u64 = 100 * 1024 * 1024;

/// Where the copies go, below the home folder of the Mac. The Mac app lets no command write there
/// but the one that makes a copy (`"backup": true`).
pub const BACKUP_FOLDER: &str = "Library/Application Support/OrbitBot/Sicherungen";

/// What is replaced here needs no copy and no card.
pub const FREE_FOLDERS: [&str; 3] = ["/private/tmp/", "/private/var/folders/", DOWNLOADS];
const DOWNLOADS: &str = "~/Downloads/";

/// `check` (`classify_mac_overwrite`, `mac_write_check`, `mac_path_exists_script`) turned into the
/// script that keeps what would be lost in `BACKUP_FOLDER`. With `save` it copies each existing
/// target there and exits 0 when all are kept, 7 when one is not; it also clears old copies out (at
/// most 5 of one file, 30 days and 2 GB in all). Without it it only tries the folder: it exits 1
/// when nothing would be replaced, 0 when everything can be kept, 8 when something cannot (a
/// folder, too big, not readable, no room). Targets in the folders `free` are left out.
pub fn mac_backup_script(check: &str, free: &[String], save: bool) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let place = |dir: &str| match dir.strip_prefix("~/") {
        Some(below) => format!("\"$(cd && pwd -P)\"/{}", quote(below)),
        None => quote(dir),
    };
    // Downloads need no card, but what can be copied is: a failure there says nothing.
    let soft_folder = free.iter().find(|dir| save && *dir == DOWNLOADS);
    let skip: String = free
        .iter()
        .filter(|dir| Some(*dir) != soft_folder)
        .map(|dir| format!("case \"$d/\" in {}*) return 1;; esac\n", place(dir)))
        .collect();
    let (soft, miss) = match soft_folder {
        Some(dir) => (
            format!(
                "case \"$d/\" in {}*) soft=1;; *) soft=;; esac\n",
                place(dir)
            ),
            "[ -n \"$soft\" ] || bad=1",
        ),
        None => (String::new(), "bad=1"),
    };
    let keep = if save {
        "n=$((n+1))\n\
         h=$(printf %s \"$d/${1##*/}\" | cksum | cut -d' ' -f1)\n\
         (umask 077 && mkdir -p \"$root/$day\" && cp -- \"$1\" \"$root/$day/$(date +%s)-$(printf %07d $$)-$(printf %04d $n)~$h~$(printf %.80s \"${1##*/}\")\") 2>/dev/null || MISS\n\
         kept=\"$kept $h\""
    } else {
        "need=$((need + $(wc -c < \"$1\") / 1024 + 1))"
    };
    let keep = keep.replace("MISS", &format!("{{ {miss}; }}"));
    let chk = format!(
        "root=\"$HOME/{BACKUP_FOLDER}\"\n\
         bad=; found=; later=; n=0; need=0; kept=; day=$(date +%Y-%m-%d)\n\
         chk() {{\n\
         [ -e \"$1\" ] || return 1\n\
         d=$(cd -- \"$(dirname -- \"$1\")\" 2>/dev/null && pwd -P)\n\
         {skip}\
         {soft}\
         if [ -f \"$1\" ] && [ ! -s \"$1\" ]; then return 1; fi\n\
         found=1\n\
         if [ -f \"$1\" ] && [ -r \"$1\" ] && [ \"$(wc -c < \"$1\")\" -le {MOST_SAVED} ]; then\n\
         {keep}\n\
         else {miss}; fi\n\
         return 1\n\
         }}"
    );
    let end = if save {
        // Old copies go: more than 5 of one file, older than 30 days, then the oldest over 2 GB.
        "if [ -d \"$root\" ]; then\n\
         for h in $(echo $kept); do find \"$root\" -type f -name \"*~$h~*\" | sort -r | tail -n +6 | while IFS= read -r f; do rm -f -- \"$f\"; done; done\n\
         cut=$(date -v-30d +%Y-%m-%d 2>/dev/null || date -d '30 days ago' +%Y-%m-%d)\n\
         find \"$root\" -mindepth 1 -maxdepth 1 -type d | while IFS= read -r f; do expr \"${f##*/}\" \\< \"$cut\" >/dev/null && rm -rf -- \"$f\"; done\n\
         total=$(du -sk \"$root\" | cut -f1)\n\
         find \"$root\" -type f | sort | while IFS= read -r f; do [ \"$total\" -le 2097152 ] && break; total=$((total - $(du -k \"$f\" | cut -f1))); rm -f -- \"$f\"; done\n\
         fi\n\
         [ -n \"$bad\" ] && exit 7\nexit 0\n"
    } else {
        // The folder is really written to, and there is room for the copies and 500 MB beside.
        "if [ -n \"$found\" ] && [ -z \"$bad\" ]; then\n\
         (umask 077 && mkdir -p \"$root\" && echo x > \"$root/.probe.$$\" && rm \"$root/.probe.$$\") 2>/dev/null || bad=1\n\
         room=$(df -Pk \"$root\" 2>/dev/null | awk 'NR==2 {print $4}')\n\
         [ \"${room:-0}\" -gt $((need + 512000)) ] || bad=1\n\
         [ \"$need\" -le 2097152 ] || bad=1\n\
         fi\n\
         [ -n \"$bad\" ] && exit 8\n[ -n \"$later\" ] && exit 9\n[ -n \"$found\" ] && exit 0\nexit 1\n"
    };
    // An archive that is not there yet: the other targets are still looked at.
    let check = check.replace(&format!("|| exit {UNKNOWN_TARGETS}"), "|| later=1");
    let body = check.replacen("chk() { [ -e \"$1\" ] || [ -L \"$1\" ]; }", &chk, 1);
    match body.strip_suffix("exit 1\n") {
        Some(body) => format!("{body}{end}"),
        None => body,
    }
}

/// "Overwrites a file": the card for a command or `mac push --overwrite` that replaces one.
/// The card for code that starts commands which are only known when it runs.
pub fn mac_unsure_card(what: &str) -> Risk {
    crate::mac::card(
        "mac_run",
        crate::RiskReason::System,
        "Startet Befehle, die erst beim Ausführen feststehen",
        what,
    )
}

pub fn mac_overwrite_card(what: &str, sure: bool) -> Risk {
    mac::ask_overwrite(what, sure)
}

/// The shell word for a path: `~` and `$HOME` become `"$HOME"`, other variables, command
/// substitutions and globs cannot be resolved from here. A relative path is put behind the
/// folder the command `cd`s into. With `globs` a glob (`*`, `?`, `[…]`) stays bare between the
/// quoted parts, so the shell on the Mac expands it to the real paths.
fn path_word(path: &str, cwd: &Cwd, globs: bool) -> Option<String> {
    let path = path
        .strip_prefix("$HOME")
        .or_else(|| path.strip_prefix("${HOME}"))
        .map(|rest| format!("~{rest}"))
        .unwrap_or_else(|| path.to_string());
    let unreadable = if globs { "$`{}\n" } else { "$*?[]{}`\n" };
    if path.chars().any(|c| unreadable.contains(c)) {
        return None;
    }
    let quote = |text: &str| {
        let mut out = String::new();
        for (glob, run) in glob_runs(text) {
            if glob {
                out.push_str(run);
            } else {
                out.push_str(&format!("'{}'", run.replace('\'', "'\\''")));
            }
        }
        if out.is_empty() {
            out.push_str("''");
        }
        out
    };
    match path.strip_prefix('~') {
        Some("") => Some("\"$HOME\"".to_string()),
        Some(rest) if rest.starts_with('/') => Some(format!("\"$HOME\"{}", quote(rest))),
        Some(_) => None, // ~user
        None if path.starts_with('/') => Some(quote(&path)),
        None => match cwd {
            Cwd::Same => Some(quote(&path)),
            Cwd::At(dir) => Some(format!("{dir}/{}", quote(&path))),
            Cwd::Unknown => None,
        },
    }
}

/// `text` in runs of glob signs (`true`) and plain text (`false`).
fn glob_runs(text: &str) -> Vec<(bool, &str)> {
    let mut runs = Vec::new();
    let mut from = 0;
    let mut kind = None;
    for (at, ch) in text.char_indices() {
        let glob = "*?[]".contains(ch);
        if let Some(last) = kind
            && last != glob
        {
            runs.push((last, &text[from..at]));
            from = at;
        }
        kind = Some(glob);
    }
    if let Some(last) = kind {
        runs.push((last, &text[from..]));
    }
    runs
}

fn target_check(path: &str, cwd: &Cwd, globs: bool) -> Option<String> {
    let word = path_word(path, cwd, globs)?;
    Some(if globs {
        format!("for _t in {word}; do chk \"$_t\" && exit 0; done")
    } else {
        format!("chk {word} && exit 0")
    })
}

/// `cp`/`mv`: into a folder the new name is the source's name, else the destination itself.
/// With `globs` the destination and the sources are expanded on the Mac (a source glob in the
/// command's folder, since its names are the new names).
fn copy_check(sources: &[&str], dest: &str, cwd: &Cwd, globs: bool) -> Option<String> {
    if globs {
        let dest = path_word(dest, cwd, true)?;
        let mut script = format!("for d in {dest}; do if [ -d \"$d\" ]; then\n");
        // The name by parameter expansion, not `basename`: a glob over a folder of thousands
        // of notes would start a process per note (2026-12-17: the brain guard timed out).
        for source in sources {
            script.push_str(&format!(
                "for _s in {}; do _s=${{_s%/}}; chk \"$d/${{_s##*/}}\" && exit 0; done\n",
                path_word(source, cwd, true)?
            ));
        }
        script.push_str("else chk \"$d\" && exit 0; fi; done");
        return Some(script);
    }
    let dest = path_word(dest, cwd, false)?;
    let mut script = format!("d={dest}; if [ -d \"$d\" ]; then\n");
    for source in sources {
        // Only the name counts, so the folder the source is read from does not matter.
        script.push_str(&format!(
            "chk \"$d/$(basename -- {})\" && exit 0\n",
            path_word(source, &Cwd::Same, false)?
        ));
    }
    script.push_str("else chk \"$d\" && exit 0; fi");
    Some(script)
}

/// A command whose real content is only known when it runs: a command name from a substitution
/// or a variable, `eval` of something that expands, or `sh -c "$script"`. It could be anything,
/// so away from the Orbi's own container it always asks. (Text fed to a shell on stdin is read
/// by `bash::script_hits`.)
pub(super) fn unknown_command(command: &str) -> bool {
    for (segment, _) in bash::piped_segments(command) {
        let segment = bash::strip_keywords(&segment);
        let tokens = bash::tokenize(segment);
        let raw = segment.trim_start_matches(['"', '\'']);
        // The same wrappers as everywhere else (`nohup`, `env A=b`, `timeout 5`, zsh's `-` …).
        let words = strip_wrappers(&tokens).words;
        let Some((head, rest)) = words.split_first() else {
            continue;
        };
        let head = head.as_str();
        let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        let name = head.rsplit('/').next().unwrap_or(head);
        // `$HOME/bin/tool` names a path (the last part is read as usual); a bare variable,
        // `$(…)` or backticks as the command name do not.
        let variable_path = head.strip_prefix('$').is_some_and(|tail| {
            let tail = tail.strip_prefix('{').map_or(tail, |braced| {
                braced.split_once('}').map_or(braced, |(_, after)| after)
            });
            tail.trim_start_matches(|ch: char| ch.is_alphanumeric() || ch == '_')
                .starts_with('/')
                && !tail.starts_with('(')
        });
        // Also behind a wrapper: `nohup $cmd x`, `- $cmd x`. Not behind an assignment alone:
        // this split does not know `$(…)`, so `n=$(cat $f | wc -l)` would read `$f` as one.
        let wrapped = tokens.iter().find(|token| !bash::assignment(token)) != words.first();
        let unknown_name = (raw.starts_with('$')
            || raw.starts_with(BACKTICK)
            || wrapped && head.starts_with(['$', BACKTICK]))
            && !variable_path;
        if unknown_name || name == "eval" {
            return true;
        }
        if bash::SHELLS.contains(&name) {
            let variable =
                bash::shell_c_script(&rest).is_some_and(|text| text.contains(['$', BACKTICK]));
            if variable {
                return true;
            }
        }
    }
    false
}

/// A shell command (Mac or the Orbi's own sandbox): every part judged on its own and combined
/// with the whole, so that no part hides another (`sudo -n true && rm -rf ~/Documents`) and the
/// targets of all parts are on the card. The reasons without a default card are returned too when
/// nothing worse is there: an "Erst fragen" rule must find them.
pub(super) fn critical_shell(command: &str, place: bash::Place) -> Risk {
    let _session = bash::Session::start();
    let started = bash::started_scripts(command);
    let risk = merge(
        std::iter::once(critical_text(command, place))
            .chain(started.iter().map(|script| script.risk(place))),
    );
    if bash::over() {
        return bash::unclear(command);
    }
    risk
}

/// `critical_shell` without the scripts the command writes and starts itself.
fn critical_text(command: &str, place: bash::Place) -> Risk {
    let _session = bash::Session::start();
    if command.len() > bash::MAX_INPUT {
        return bash::unclear(command);
    }
    let stripped = bash::plain_quotes(&bash::strip_data_heredocs(command));
    let command = stripped.as_str();
    // A money part is never hidden behind an earlier critical part (`rm -rf x && … click "Jetzt
    // kaufen"`): the whole command is judged first, and it puts Money on top.
    let whole = bash::classify_bash_in(command, place);
    if super::has_money_part(&whole) && whole != Risk::Free {
        return whole;
    }
    let parts = bash::segments(command);
    let risk = merge(std::iter::once(whole).chain(parts.iter().map(|part| {
        if bash::over() {
            Risk::Free
        } else {
            bash::classify_part(part, place)
        }
    })));
    if bash::over() {
        return bash::unclear(command);
    }
    risk
}

fn rename_word(command: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let segments = command.split_inclusive(|ch: char| {
        ch.is_whitespace() || ";&|('\"\\".contains(ch) || ch == BACKTICK
    });
    for segment in segments {
        let name = segment.trim_end_matches(char::is_whitespace);
        out.push_str(if name == from { to } else { name });
        out.push_str(&segment[name.len()..]);
    }
    out
}

/// Account and security tools, security-related `defaults` and System Settings panes. A deletion
/// names what it deletes (a user, a keychain item): the user's words must name it too.
fn security_change(tokens: &[String]) -> Option<(RiskReason, &'static str, Vec<Vec<String>>)> {
    let (head, rest) = tokens.split_first()?;
    let head = head.rsplit('/').next().unwrap_or(head);
    let args = |wanted: &[&str]| rest.iter().any(|token| wanted.contains(&token.as_str()));
    // Removing an account, keychain item or directory record is a permanent deletion.
    let removes = rest.iter().any(|token| {
        let token = token.to_lowercase();
        token.starts_with("delete")
            || token.starts_with("-delete")
            || token.starts_with("remove")
            || token == "-d" && head == "dscl"
    });
    let system = |text| Some((System, text, vec![]));
    let deletes = |text| {
        Some((
            Delete,
            text,
            deletion_targets(head, tokens)
                .iter()
                .map(|target| bash::path_target(target))
                .collect(),
        ))
    };
    match head {
        "security" if removes => deletes("Löscht Einträge im Schlüsselbund"),
        "security" => system("Ändert den Schlüsselbund"),
        "sysadminctl" if removes => deletes("Löscht ein Benutzerkonto"),
        "dscl" if removes => deletes("Löscht einen Eintrag im Benutzerverzeichnis"),
        "spctl" | "csrutil" | "tccutil" | "fdesetup" | "systemsetup" | "pwpolicy" | "passwd"
        | "socketfilterfw" | "sharing" | "profiles" | "sysadminctl" | "dsenableroot" => {
            system("Ändert Sicherheits- oder Kontoeinstellungen")
        }
        "dscl" if args(&["passwd", "-passwd", "change", "-change"]) => {
            system("Ändert ein Passwort")
        }
        "defaults" if args(&["write", "delete", "import", "rename"]) => {
            let domain = rest
                .iter()
                .skip(1)
                .filter(|token| !token.starts_with('-'))
                .map(|token| token.to_lowercase())
                .next()?;
            let everything = rest.join(" ").to_lowercase();
            let secure = domain.starts_with("com.apple.security")
                || domain == "com.apple.alf"
                || domain == "com.apple.loginwindow"
                || domain.starts_with("/library/preferences/com.apple.")
                || domain == "com.apple.screensaver" && everything.contains("askforpassword");
            secure.then_some((System, "Ändert Sicherheitseinstellungen", vec![]))
        }
        "open" => rest
            .iter()
            .map(|token| token.to_lowercase())
            .any(|token| settings_pane(&token))
            .then_some((
                System,
                "Öffnet Datenschutz, Sicherheit oder Passwörter in den Systemeinstellungen",
                vec![],
            )),
        _ => None,
    }
}

/// What an account or keychain deletion removes: the user of `sysadminctl -deleteUser anna`, the
/// record of `dscl . -delete /Users/anna`, the service, account or label of `security
/// delete-generic-password -s x`, a keychain file. When nothing readable is named, the whole
/// command is the target, which no user message can name: the card always comes.
fn deletion_targets(head: &str, tokens: &[String]) -> Vec<String> {
    let rest = &tokens[1..];
    let mut targets: Vec<String> = Vec::new();
    for (index, token) in rest.iter().enumerate() {
        let lower = token.to_lowercase();
        let next = rest.get(index + 1).filter(|next| !next.starts_with('-'));
        let named = match head {
            "sysadminctl" if lower.starts_with("-delete") => next,
            "dscl" if ["-delete", "delete", "-d"].contains(&lower.as_str()) => next,
            "security" if ["-s", "-a", "-l", "-d", "-j", "-c"].contains(&lower.as_str()) => {
                rest.get(index + 1)
            }
            _ => None,
        };
        targets.extend(named.cloned());
    }
    if head == "security" {
        // A keychain file (`delete-keychain x`) or an item named without a flag.
        let mut skip = false;
        for token in rest.iter().skip(1) {
            if std::mem::take(&mut skip) {
                continue;
            }
            if token.starts_with('-') {
                skip = ["-s", "-a", "-l", "-d", "-j", "-c", "-t", "-y", "-g", "-r"]
                    .contains(&token.to_lowercase().as_str());
            } else {
                targets.push(token.clone());
            }
        }
    }
    targets.sort();
    targets.dedup();
    if targets.is_empty() {
        targets.push(tokens.join(" "));
    }
    targets
}

fn settings_pane(token: &str) -> bool {
    let url = token.starts_with("x-apple.systempreferences:")
        || token.starts_with("x-apple.systemsettings:");
    let pane = token.ends_with(".prefpane");
    (url || pane)
        && [
            "privacy",
            "security",
            "password",
            "firewall",
            "filevault",
            "sharing",
            "users",
        ]
        .iter()
        .any(|word| token.contains(word))
}

/// `true` for exactly one `botctl mac …` call without shell operators, command
/// substitution, backticks or variables outside single quotes. The server judges such a
/// call itself, so the pre-tool hook must not ask a second time.
pub(super) fn single_botctl_mac(command: &str) -> bool {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for ch in command.trim().chars() {
        match quote {
            Some('\'') if ch == '\'' => quote = None,
            Some('\'') => current.push(ch),
            Some(_) if ch == '"' => quote = None,
            Some(_) if matches!(ch, '$' | '\\') || ch == BACKTICK => return false,
            Some(_) => current.push(ch),
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                ch if ch.is_whitespace() && ch != '\n' => {
                    if started {
                        tokens.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '{' | '}' | '$' | '\\' | '!'
                | '*' | '?' | '[' | ']' | '~' | '#' => return false,
                ch if ch == BACKTICK => return false,
                _ => {
                    current.push(ch);
                    started = true;
                }
            },
        }
    }
    if quote.is_some() {
        return false;
    }
    if started {
        tokens.push(current);
    }
    matches!(tokens.as_slice(), [botctl, mac, _, ..] if botctl == "botctl" && mac == "mac")
}

/// `botctl screen key|type …` drives the screen of the sandbox or of the SSH Mac, a way
/// around `botctl mac ui`. The server judges it before `botctl` acts, for every harness (a hook
/// would only reach the harnesses that have one): the same GUI action as `press_key` or
/// `type_text`. A click by coordinates names nothing, so it is judged like `mac ui call click`
/// with no text: free, like a screenshot.
pub fn classify_screen(action: &str, arg: &str) -> Risk {
    let (tool, args) = match action {
        "key" => ("press_key", serde_json::json!({ "key": arg })),
        "type" => ("type_text", serde_json::json!({ "text": arg })),
        _ => return Risk::Free,
    };
    classify_mac_ui(tool, &args, "")
}

const DISCOVERY: [&str; 14] = [
    "list_apps",
    "list_windows",
    "get_window_state",
    "get_desktop_state",
    "get_screen_size",
    "check_permissions",
    "get_cursor_position",
    "get_guide",
    "get_browser_state",
    "page",
    "health_report",
    "get_config",
    "list_sessions",
    "get_session",
];

/// Whether this driver tool only looks (lists apps and windows, reads a window), never operates.
pub fn is_mac_ui_discovery(tool: &str) -> bool {
    DISCOVERY.contains(&tool)
}

/// Words of a button, a purpose or an argument that spend money. Whole words, lower case.
pub(super) const UI_MONEY: &[&str] = &[
    "kaufen",
    "kaufe",
    "kauf",
    "jetzt kaufen",
    "bestellen",
    "bestelle",
    "bestellung",
    "bezahlen",
    "bezahle",
    "zahlungspflichtig",
    "kostenpflichtig",
    "jetzt zahlen",
    "buy",
    "buy now",
    "purchase",
    "place order",
    "place your order",
    "order now",
    "pay",
    "pay now",
    "checkout",
    "überweisen",
    "überweise",
    "überweisung",
    "ueberweisen",
    "ueberweise",
    "ueberweisung",
    "transfer",
    "abonnieren",
    "abonniere",
    "subscribe",
];
/// … that send or post in the user's name.
pub(super) const UI_SEND: &[&str] = &[
    "senden",
    "sende",
    "sendet",
    "send",
    "sending",
    "absenden",
    "abschicken",
    "verschicken",
    "schicke",
    "antworten",
    "antworte",
    "reply",
    "posten",
    "poste",
    "postet",
    "post",
    "posting",
    "tweet",
    "weiterleiten",
    "forward",
];
/// … that publish for everyone.
pub(super) const UI_PUBLISH: &[&str] = &[
    "veröffentlichen",
    "veröffentliche",
    "veroeffentlichen",
    "veroeffentliche",
    "publish",
];
/// … that delete for good, past the Trash.
pub(super) const UI_DELETE: &[&str] = &[
    "papierkorb leeren",
    "papierkorb entleeren",
    "papierkorb jetzt leeren",
    "empty trash",
    "sofort löschen",
    "sofort loeschen",
    "delete immediately",
    "endgültig löschen",
    "endgueltig loeschen",
    "permanently delete",
    "delete permanently",
    "konto löschen",
    "konto schließen",
    "account löschen",
    "delete account",
    "close account",
    "delete my account",
];

/// A GUI action through the Mac driver. Looking is always free; a click or typed text asks
/// only when its purpose or arguments name a send, a purchase or a security setting.
pub fn classify_mac_ui(tool: &str, args: &Value, purpose: &str) -> Risk {
    if DISCOVERY.contains(&tool) {
        return Risk::Free;
    }
    // The purpose is free text the driver never sees: a short one is enough for the card and
    // a long one must not push the real action out of what is checked.
    let purpose: String = purpose.chars().take(500).collect();
    let purpose = purpose.as_str();
    let mut text = purpose.to_lowercase();
    collect_text(args, &mut text);
    let words = format!(
        " {} ",
        text.split(|ch: char| !(ch.is_alphanumeric()))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let has = |phrases: &[&str]| {
        phrases
            .iter()
            .any(|phrase| words.contains(&format!(" {phrase} ")))
    };
    let (reason, label): (RiskReason, &str) = if has(UI_MONEY) {
        (Money, "Kauft oder bezahlt")
    } else if has(UI_SEND) {
        (Message, "Sendet oder postet in deinem Namen")
    } else if has(UI_PUBLISH) {
        (Publish, "Veröffentlicht öffentlich im Netz")
    } else if has(UI_DELETE) || delete_shortcut(&text) {
        (Delete, "Löscht endgültig")
    } else if tool.starts_with("browser_") && !super::ui_step::browser_only_looks(tool, args) {
        // The page element is a number (`ref`) the server never saw: the purpose alone is not
        // believed. Before the settings, which make no card on their own.
        (
            Message,
            "Bedient im Browser etwas, das OrbitBot nicht lesen kann",
        )
    } else if system_settings(&words, &has) {
        (System, "Ändert Konto- oder Sicherheitseinstellungen")
    } else {
        return Risk::Free;
    };
    // The card speaks the user's words: the driver's own tool name (`launch_app`, `click`) is
    // never shown, and details would only repeat the purpose.
    let what = if purpose.trim().is_empty() {
        "eine Aktion auf dem Mac"
    } else {
        purpose.trim()
    };
    super::ask(
        reason,
        format!("mac_ui:{}", reason.as_str()),
        format!("{label}: {what}"),
        None,
        vec![],
    )
}

/// Finder's "delete immediately" (⌥⌘⌫) and "empty the Trash" (⇧⌘⌫) key chords, however the
/// driver spells them.
fn delete_shortcut(text: &str) -> bool {
    let any = |names: &[&str]| names.iter().any(|name| text.contains(name));
    any(&["cmd", "command", "⌘"])
        && any(&["option", "opt", "alt", "⌥", "shift", "⇧"])
        && any(&["delete", "backspace", "⌫", "⌦"])
}

fn system_settings(words: &str, has: &dyn Fn(&[&str]) -> bool) -> bool {
    if has(&[
        "datenschutz sicherheit",
        "datenschutz und sicherheit",
        "privacy security",
        "privacy and security",
        "filevault",
    ]) {
        return true;
    }
    let in_settings = has(&[
        "systemeinstellungen",
        "systemeinstellung",
        "system settings",
        "system preferences",
        "systempreferences",
        "systemsettings",
    ]) || words.contains(" com apple systempreferences ");
    in_settings
        && has(&[
            "datenschutz",
            "sicherheit",
            "privacy",
            "security",
            "passwörter",
            "passwort",
            "passwords",
            "password",
            "firewall",
            "freigaben",
            "sharing",
            "konto",
            "konten",
            "account",
            "accounts",
            "apple id",
            "benutzer",
            "users",
            "touch id",
        ])
}

/// Every string in the arguments, however large or deep (the JSON parser already bounds
/// the depth). A cap here would let filler hide the real action.
pub(super) fn collect_text(value: &Value, out: &mut String) {
    match value {
        Value::String(text) => {
            out.push(' ');
            out.push_str(&text.to_lowercase());
        }
        Value::Array(items) => items.iter().for_each(|v| collect_text(v, out)),
        Value::Object(map) => map.values().for_each(|v| collect_text(v, out)),
        _ => {}
    }
}
