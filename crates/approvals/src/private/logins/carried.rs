//! Which files a command sends along: `curl -d @x`, `gh release upload v1 x`, `open("x").read()`.
//! The card shows what stands in them, or says openly that it does not (ADR 16). Everything here
//! only tells more on a card; it never lets a command through.
use super::leaving::{carries_away, says_carrier, statements};
use super::*;

use crate::{bash, escape, macrun};

/// A file a command sends along.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    /// As the command names it, behind the folders it went into. Empty when only running it tells.
    pub name: String,
    /// Whether it surely is one. Else a word that is a file only if there is one of that name.
    pub sure: bool,
    /// Whether what stands in it now is what goes out. Not when the command itself changes the
    /// file first, or when nobody can say in which folder it is.
    pub as_is: bool,
}

/// At most this many files of one command are named.
pub const MAX_FILES: usize = 20;

/// Programs whose words are no files: they show or change something else.
const NO_FILES: &[&str] = &[
    "echo", "printf", "ls", "find", "wc", "test", "[", "stat", "git", "cd", "mkdir", "rm", "touch",
    "sleep", "export", "set", "date", "true", "kubectl", "ssh", "docker", "podman", "npm", "make",
];
/// Programs whose first word is what they look for or do.
const PATTERN_FIRST: &[&str] = &[
    "sed", "awk", "gawk", "grep", "egrep", "rg", "jq", "yq", "tr", "perl",
];
/// Programs that change no file but the one behind `>`.
const CHANGE_NOTHING: &[&str] = &[
    "echo",
    "printf",
    "ls",
    "wc",
    "test",
    "[",
    "stat",
    "cd",
    "mkdir",
    "sleep",
    "export",
    "set",
    "date",
    "true",
    "cat",
    "jq",
    "head",
    "tail",
    "grep",
    "curl",
    "gh",
    "glab",
    "sha256sum",
    "shasum",
    "base64",
    "pwd",
    "which",
    "sort",
    "uniq",
    "cut",
    "tr",
    "diff",
    "cp",
    "mail",
];
const COPIERS: &[&str] = &["cp", "mv", "ln", "install", "ditto"];

fn sure(name: &str) -> Carried {
    let name = name.trim_matches(['"', '\'']);
    let name = name.strip_prefix("file://").unwrap_or(name);
    Carried {
        name: if name.contains(['$', '`']) { "" } else { name }.into(),
        sure: true,
        as_is: true,
    }
}

/// A word of a program that reads files: surely one when it looks like a path.
fn word_file(word: &str) -> Option<Carried> {
    if word.is_empty()
        || word.starts_with('-')
        || word.contains("://")
        || word.contains(['\n', '{', '}', '(', ')', '|', '=', '"', '\''])
    {
        return None;
    }
    let (folder, last) = word.rsplit_once('/').unwrap_or(("", word));
    let ending = last.rsplit_once('.').is_some_and(|(stem, ending)| {
        !stem.is_empty()
            && (1..=8).contains(&ending.len())
            && ending.chars().all(|ch| ch.is_ascii_alphanumeric())
            && ending.chars().any(|ch| ch.is_ascii_alphabetic())
    });
    let path = !last.is_empty() && !folder.is_empty() || word.starts_with(['/', '~']);
    Some(Carried {
        sure: (ending || path) && !word.contains(' '),
        as_is: true,
        name: word.into(),
    })
}

/// `x`, `name=@x;type=y`, `@x`: the file behind the mark of a form or data option.
fn marked(value: &str) -> Option<Carried> {
    let file = match value.strip_prefix('@') {
        Some(file) => file,
        None => {
            let (name, file) = [("=@"), ("=<"), (":=@"), ("@")]
                .iter()
                .find_map(|mark| value.split_once(mark))?;
            if name.contains(|ch: char| !(ch.is_ascii_alphanumeric() || "_-[].:".contains(ch))) {
                return None;
            }
            file
        }
    };
    let file = file.split(";type=").next().unwrap_or(file);
    let file = file.split(";filename=").next().unwrap_or(file);
    (file != "-").then(|| sure(file))
}

/// The files the words of one program name.
fn in_words(name: &str, rest: &[String]) -> Vec<Carried> {
    let mut out = Vec::new();
    let mut plain: Vec<&str> = Vec::new();
    let mut words = rest.iter().map(String::as_str).peekable();
    let curl = name == "curl";
    let hub = ["gh", "glab"].contains(&name);
    let api = hub && rest.first().is_some_and(|word| word == "api");
    while let Some(word) = words.next() {
        let (option, glued) = match word.split_once('=') {
            Some((option, value)) if word.starts_with("--") => (option, Some(value)),
            // `-d@x`, `-Fa=@x`, `-Tx`
            _ if curl && word.len() > 2 && !word.starts_with("--") && word.is_ascii() => {
                match word.split_at(2) {
                    (option @ ("-d" | "-F" | "-T"), value) => (option, Some(value)),
                    _ => (word, None),
                }
            }
            _ => (word, None),
        };
        let marks = match option {
            "-d" | "--data" | "--data-ascii" | "--data-binary" | "--data-urlencode" | "--json"
            | "-F" | "--form" => curl || api,
            "--field" | "-f" | "--raw-field" => api,
            _ => false,
        };
        let whole = match option {
            "-T" | "--upload-file" => curl,
            "-K" | "--config" => curl,
            "--post-file" | "--body-file" | "--notes-file" | "--input" => true,
            "-F" => hub && !api,
            "--rawfile" | "--slurpfile" | "--argfile" => name == "jq",
            "-a" | "-A" | "--attach" => ["mail", "mailx", "mutt", "s-nail"].contains(&name),
            _ => false,
        };
        if marks || whole {
            if name == "jq" {
                words.next();
            }
            let value = glued.or_else(|| words.next()).unwrap_or_default();
            if marks {
                out.extend(marked(value));
            } else if !matches!(value, "-" | ".") {
                out.push(sure(value));
            }
        } else if word.starts_with('-') {
            // The value of an option of these programs is no file.
            if (curl || hub) && word.len() > 1 && !word.contains('=') {
                words.next_if(|next| !next.starts_with('-') && !next.contains('@') && !curl);
            }
        } else {
            plain.push(word);
        }
    }
    match name {
        _ if curl || name == "wget" => {}
        "http" | "https" | "xh" => out.extend(plain.iter().filter_map(|word| marked(word))),
        _ if hub => match plain.as_slice() {
            ["release", "create" | "upload", _, files @ ..] => {
                out.extend(
                    files
                        .iter()
                        .map(|file| sure(file.split('#').next().unwrap_or(file))),
                );
            }
            ["gist", "create", files @ ..] => {
                out.extend(
                    files
                        .iter()
                        .filter(|file| **file != "-")
                        .map(|file| sure(file)),
                );
            }
            _ => {}
        },
        "aws" | "gsutil" | "gcloud" | "rclone" | "s3cmd" | "az" => {
            out.extend(
                plain
                    .iter()
                    .filter_map(|word| word_file(word))
                    .filter(|file| file.sure),
            );
        }
        "scp" | "rsync" => out.extend(
            plain
                .iter()
                .take(plain.len().saturating_sub(1))
                .filter(|word| !is_remote(word))
                .map(|word| sure(word)),
        ),
        _ if NO_FILES.contains(&name) => {}
        _ => {
            let skip = usize::from(
                PATTERN_FIRST.contains(&name)
                    && !rest.iter().any(|word| word == "-e" || word == "-f"),
            );
            out.extend(plain.iter().skip(skip).filter_map(|word| word_file(word)));
        }
    }
    out
}

/// The files code opens, and every other text in it that may name one.
fn in_code(code: &str) -> Vec<Carried> {
    const READERS: &[&str] = &[
        "open(",
        "Path(",
        "readFileSync(",
        "readFile(",
        "createReadStream(",
        "File.read(",
        "file_get_contents(",
    ];
    let code = code.replace("\\\"", "\"").replace("'\\''", "'");
    let literal = |text: &str| -> Option<(String, usize)> {
        let lead = text.len() - text.trim_start_matches(['r', 'b', 'f', 'u']).len();
        let quote = text[lead..]
            .chars()
            .next()
            .filter(|ch| "'\"`".contains(*ch))?;
        let inside = &text[lead + 1..];
        let end = inside.find(quote)?;
        Some((inside[..end].to_string(), lead + end + 2))
    };
    let mut out: Vec<Carried> = Vec::new();
    for reader in READERS {
        for (at, _) in code.match_indices(reader) {
            // `urlopen(`, `popen(`
            if reader.starts_with('o') && code[..at].ends_with(|ch: char| ch.is_alphanumeric()) {
                continue;
            }
            let given = code[at + reader.len()..].trim_start();
            let found = literal(given);
            let after = found.as_ref().map_or(given, |(_, end)| &given[*end..]);
            let mode = after.split([')', '\n']).next().unwrap_or_default();
            // Opened to write.
            if *reader == "open("
                && ["'w", "\"w", "'a", "\"a", "'x", "\"x"]
                    .iter()
                    .any(|mark| mode.contains(mark))
            {
                continue;
            }
            let name = found.map(|(name, _)| name).or_else(|| {
                // `p = "x.md"; open(p)`
                let word: String = given
                    .chars()
                    .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                    .collect();
                let set = (!word.is_empty()).then(|| {
                    [format!("{word} = "), format!("{word}=")]
                        .iter()
                        .find_map(|start| code.split_once(start.as_str()))
                })??;
                literal(set.1.trim_start()).map(|(name, _)| name)
            });
            out.push(sure(
                &name
                    .filter(|name| !name.contains(['{', '%']))
                    .unwrap_or_default(),
            ));
        }
    }
    // `os.path.join("a", "b.md")`, a list of names: shown when there is a file of that name.
    for part in code.split(['"', '\'']) {
        if let Some(file) = word_file(part).filter(|file| file.sure && part.len() < 200) {
            out.push(Carried {
                sure: false,
                ..file
            });
        }
    }
    out
}

/// What one statement names, and whether its own words make up all of the content it hands on.
fn named(statement: &str) -> (Vec<Carried>, bool) {
    let (mut out, mut plain, mut code) = (Vec::new(), true, false);
    for segment in bash::segments(statement) {
        let (words, inputs) = words_and_inputs(bash::strip_keywords(&segment));
        out.extend(inputs.iter().map(|file| sure(file)));
        let words = macrun::strip_wrappers(&words).words;
        let Some((head, rest)) = words.split_first() else {
            continue;
        };
        let name = name_of(head);
        if is_interpreter(&name) {
            // The whole statement holds the code, so once is enough.
            if !std::mem::replace(&mut code, true) {
                out.extend(in_code(statement));
            }
            plain = false;
        } else {
            plain &= ["echo", "printf", "cat", "tee"].contains(&name.as_str());
            out.extend(in_words(&name, rest));
        }
    }
    (out, plain)
}

/// Whether a statement hands something to somebody: another computer, a repository.
pub(super) fn hands_on(statement: &str) -> bool {
    carries_away(statement)
        || bash::segments(statement).iter().any(|segment| {
            let (words, _) = words_and_inputs(bash::strip_keywords(segment));
            let words = macrun::strip_wrappers(&words).words;
            words
                .split_first()
                .is_some_and(|(head, rest)| match name_of(head).as_str() {
                    "gh" | "glab" => true,
                    "curl" | "wget" | "http" | "https" | "xh" => {
                        in_words(&name_of(head), rest).iter().any(|file| file.sure)
                    }
                    "mail" | "mailx" | "mutt" | "sendmail" | "msmtp" => true,
                    name => is_interpreter(name) && says_carrier(&statement.to_lowercase()),
                })
        })
}

/// Whether a statement runs something that may change any file: a script, `sed -i`, a build.
fn may_change(statement: &str) -> bool {
    bash::segments(statement).iter().any(|segment| {
        let (words, _) = words_and_inputs(bash::strip_keywords(segment));
        macrun::strip_wrappers(&words)
            .words
            .first()
            .is_some_and(|head| !CHANGE_NOTHING.contains(&name_of(head).as_str()))
    })
}

/// The files one statement writes by itself, and whether it only adds to one.
pub(super) fn writes(statement: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for segment in bash::segments(statement) {
        let adds = segment.contains(">>") || segment.contains("tee -a");
        let (words, _) = words_and_inputs(bash::strip_keywords(&segment));
        let words = macrun::strip_wrappers(&words).words;
        let mut paths = bash::written_paths(&segment);
        paths.extend(
            words
                .windows(2)
                .filter(|pair| ["-o", "-out", "--output", "-O"].contains(&pair[0].as_str()))
                .map(|pair| pair[1].clone()),
        );
        if let [head, .., last] = words
            && COPIERS.contains(&name_of(head).as_str())
        {
            paths.push(last.clone());
        }
        out.extend(paths.into_iter().map(|path| (path, adds)));
    }
    out
}

/// The files whose content `command` sends, publishes or hands to somebody.
pub fn carried_files(command: &str) -> Vec<Carried> {
    if command.len() > bash::MAX_INPUT {
        return Vec::new();
    }
    let statements = statements(command);
    if statements.len() > super::leaving::MAX_STATEMENTS {
        return vec![sure("")];
    }
    // The folder `cd` went into; `None` when nobody can say.
    let mut folder = Some(String::new());
    let mut changed = false;
    let mut written: Vec<(String, Vec<Carried>)> = Vec::new();
    let mut out: Vec<Carried> = Vec::new();
    for statement in &statements {
        let statement = escape::spelled_in(command, statement);
        let words = bash::tokenize(statement.trim());
        if let [cd, to] = words.as_slice()
            && cd == "cd"
        {
            folder = match (&folder, to.as_str()) {
                (_, to) if to.starts_with('/') && !to.contains(['$', '`', '*']) => {
                    Some(format!("{to}/"))
                }
                (Some(at), to)
                    if !to.is_empty()
                        && !to.starts_with(['~', '-'])
                        && !to.contains(['$', '`', '*']) =>
                {
                    Some(format!("{at}{to}/"))
                }
                _ => None,
            };
            continue;
        }
        let lost = folder.is_none()
            || bash::segments(&statement).iter().any(|segment| {
                segment
                    .trim_start_matches(['(', ' ', '{'])
                    .starts_with("cd ")
            });
        let (files, plain) = named(&statement);
        // Behind the folder; what the command wrote itself stands for what it was made of.
        let mut placed: Vec<Carried> = Vec::new();
        for file in files {
            if let Some((_, made_of)) = written.iter().rev().find(|(name, _)| *name == file.name) {
                placed.extend(made_of.iter().cloned());
                continue;
            }
            let at_home = file.name.starts_with(['/', '~']) || file.name.is_empty();
            let name = match &folder {
                Some(folder) if !at_home => format!("{folder}{}", file.name),
                _ => file.name,
            };
            placed.push(Carried {
                name,
                sure: file.sure,
                as_is: !changed && (at_home || !lost),
            });
        }
        if hands_on(&statement) {
            for file in &placed {
                match out.iter_mut().find(|known| known.name == file.name) {
                    Some(known) => {
                        known.sure |= file.sure;
                        known.as_is &= file.as_is;
                    }
                    None => out.push(file.clone()),
                }
            }
        }
        for (path, adds) in writes(&statement) {
            let mut made_of: Vec<Carried> = placed
                .iter()
                .filter(|file| file.name != path)
                .cloned()
                .collect();
            // A program made it, or it held something before.
            if adds || !plain && made_of.iter().all(|file| !file.sure) {
                made_of.push(Carried {
                    as_is: false,
                    ..sure(&path)
                });
            }
            written.push((path, made_of));
        }
        changed |= may_change(&statement);
    }
    out.truncate(MAX_FILES + 1);
    out
}

/// Whether code reads a file it names or is told.
pub(crate) fn opens_file(code: &str) -> bool {
    in_code(code).iter().any(|file| file.sure)
}
