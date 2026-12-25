//! Archives a command packs and sends (`zip -r shop.zip shop && curl -F f=@shop.zip …`,
//! `shutil.make_archive`, `tar cz . | ssh …`): what goes out is what was packed. The command names
//! only the folder, so whoever can look into it does (`carried.rs` of the server).

use super::carried::{hands_on, writes};
use super::leaving::{MAX_STATEMENTS, carries_away, in_file, statements};
use super::reaching::reaches;
use super::*;

/// An archive a command makes and sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packed {
    /// Its file as the command names it; empty for one that is sent as it is made.
    pub name: String,
    pub sources: Vec<Source>,
    /// Whether everything in it that is not there yet is written in the command itself.
    pub shown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Behind the folders the command went into; empty for the one it started in. With `/*` at the
    /// end what starts with a dot stays out.
    pub path: String,
    /// Whether it surely is packed. Else a text in code that may name a folder.
    pub sure: bool,
}

const ENDINGS: &[&str] = &[
    ".zip", ".tar", ".tgz", ".tar.gz", ".tar.bz2", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".7z",
    ".rar", ".gz", ".bz2", ".xz", ".zst", ".dmg", ".jar",
];

/// Whether a file is an archive by its name.
pub fn is_archive(name: &str) -> bool {
    let name = name.to_lowercase();
    ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// Whether a command may make one at all: most do not.
fn makes_archive(command: &str) -> bool {
    let lower = command.to_lowercase();
    [
        "zip", "tar", "7z", "rar", "ditto", "hdiutil", "xz", "zst", "archive", "phardata", "yazl",
        "fflate",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// Programs that bring nothing into a folder that the command does not show.
const SHOWN: &[&str] = &[
    "echo",
    "printf",
    "cat",
    "tee",
    "mkdir",
    "touch",
    "ls",
    "cd",
    "cp",
    "mv",
    "ln",
    "ditto",
    "rm",
    "test",
    "[",
    "true",
    "false",
    "exit",
    "set",
    "export",
    "sleep",
    "wc",
    "stat",
    "du",
    "find",
    "command",
    "which",
    "date",
    "pwd",
    "sha256sum",
    "shasum",
    "curl",
    "botctl",
    "scp",
    "rsync",
    "ssh",
    "zip",
    "unzip",
    "tar",
    "bsdtar",
    "gtar",
    "7z",
    "7za",
    "7zz",
    "rar",
    "gzip",
    "chmod",
    "grep",
    "head",
    "tail",
    "source",
    ".",
    "base64",
    "nc",
    "ncat",
    "gh",
];

/// `path` behind the folder `at`, without `.`, `..` and the Orbi's own work folder in front.
fn placed(at: &str, path: &str) -> String {
    let path = path.strip_prefix("file://").unwrap_or(path);
    let whole = match path.starts_with(['/', '~', '$']) || at.is_empty() {
        true => path.to_string(),
        false => format!("{at}/{path}"),
    };
    let whole = whole
        .strip_prefix("/orbitbot/workspace")
        .map_or(whole.clone(), |rest| {
            rest.trim_start_matches('/').to_string()
        });
    let start = if whole.starts_with('/') { "/" } else { "" };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("{start}{}", parts.join("/"))
}

/// Whether `path` lies in what is packed.
fn covers(source: &str, path: &str) -> bool {
    if let Some(folder) = source.strip_suffix('*') {
        return path
            .strip_prefix(folder)
            .is_some_and(|rest| !rest.starts_with('.') || rest.contains('/'));
    }
    source.is_empty() && !path.starts_with(['/', '~'])
        || path == source
        || path
            .strip_prefix(source)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// What one program call packs: the archive (`None` for its output) and the words for the files.
struct Call {
    name: Option<String>,
    sources: Vec<String>,
}

/// Whether an option with what is left out names the login files.
fn leaves_out(words: &[String]) -> bool {
    let mut excluding = false;
    words.iter().any(|word| {
        let word = word.trim_matches(['\'', '"']);
        if word.starts_with("--exclude") || word.starts_with("-x") {
            excluding = true;
            return word.contains(".env") || word.contains(".*");
        }
        if word.starts_with('-') {
            excluding = false;
        }
        excluding && (word.contains(".env") || word.starts_with(".*") || word.contains("/.*"))
    })
}

fn packs(name: &str, rest: &[String]) -> Option<Call> {
    let words = |valued: &[&str]| {
        let mut out: Vec<String> = Vec::new();
        let mut rest = rest.iter();
        while let Some(word) = rest.next() {
            if valued.contains(&word.as_str()) {
                rest.next();
            } else if !word.starts_with('-') || word == "-" {
                out.push(word.clone());
            }
        }
        out
    };
    let split = |mut words: Vec<String>| {
        (!words.is_empty()).then(|| {
            let name = words.remove(0);
            Call {
                name: (name != "-").then_some(name),
                sources: words,
            }
        })
    };
    match name {
        "zip" => {
            let until = rest
                .iter()
                .position(|word| ["-x", "-i", "--exclude", "--include"].contains(&word.as_str()))
                .unwrap_or(rest.len());
            let kept = packs_zip(&rest[..until]);
            // `zip -r a.zip -x '*.git*' -r shop` names more behind it: the last word may be one.
            split(kept)
        }
        "7z" | "7za" | "7zz" | "7zr" | "rar" => {
            let mut words = words(&[]);
            if words.first().map(String::as_str) != Some("a") {
                return None;
            }
            words.remove(0);
            split(words)
        }
        "tar" | "bsdtar" | "gtar" => tar(rest),
        "ditto" => {
            let packs = rest.iter().any(|word| {
                word.starts_with('-') && !word.starts_with("--") && word[1..].contains('c')
            });
            let mut words = words(&["--arch", "--bom"]);
            let last = words.pop().filter(|_| packs)?;
            Some(Call {
                name: (last != "-").then_some(last),
                sources: words,
            })
        }
        "hdiutil" if rest.first().is_some_and(|word| word == "create") => {
            let from = rest
                .iter()
                .position(|word| word == "-srcfolder" || word == "-srcdir")
                .and_then(|at| rest.get(at + 1))?;
            Some(Call {
                name: rest.last().cloned(),
                sources: vec![from.clone()],
            })
        }
        "gzip" | "bzip2" | "xz" | "zstd" => {
            if rest.iter().any(|word| {
                ["--decompress", "--test", "--list"].contains(&word.as_str())
                    || word.starts_with('-')
                        && !word.starts_with("--")
                        && word.contains(['d', 't', 'l'])
            }) {
                return None;
            }
            let sources = words(&[]);
            let ending = match name {
                "gzip" => ".gz",
                "bzip2" => ".bz2",
                "xz" => ".xz",
                _ => ".zst",
            };
            let shows = rest.iter().any(|word| {
                word == "--stdout"
                    || !word.starts_with("--") && word.starts_with('-') && word.contains('c')
            });
            let first = sources.first()?;
            Some(Call {
                name: (!shows).then(|| format!("{first}{ending}")),
                sources,
            })
        }
        // `python3 -m zipfile -c a.zip shop`
        name if is_interpreter(name) => {
            let at = rest.windows(2).position(|pair| {
                pair[0] == "-m" && ["zipfile", "tarfile"].contains(&pair[1].as_str())
            })?;
            let rest = &rest[at + 2..];
            let at = rest
                .iter()
                .position(|word| word == "-c" || word == "--create")?;
            split(rest[at + 1..].to_vec())
        }
        _ => None,
    }
}

fn packs_zip(rest: &[String]) -> Vec<String> {
    rest.iter()
        .filter(|word| !word.starts_with('-') || *word == "-")
        .cloned()
        .collect()
}

fn tar(rest: &[String]) -> Option<Call> {
    let mut creates = false;
    let mut name = None;
    let mut into: Option<String> = None;
    let mut sources = Vec::new();
    let mut words = rest.iter().enumerate();
    while let Some((at, word)) = words.next() {
        let letters = word.strip_prefix('-').filter(|word| !word.starts_with('-'));
        let letters = letters.or_else(|| (at == 0 && !word.starts_with('-')).then_some(word));
        if let Some(letters) = letters {
            creates |= letters.contains(['c', 'r']) && letters != "C";
            if letters.ends_with('f') {
                name = words.next().map(|(_, word)| word.clone());
            } else if letters.ends_with('C') {
                into = words.next().map(|(_, word)| word.clone());
            } else if letters.ends_with(['X', 'T']) {
                words.next();
            }
        } else if let Some(option) = word.strip_prefix("--") {
            creates |= option == "create" || option == "append";
            match option.split_once('=') {
                Some(("file", value)) => name = Some(value.to_string()),
                Some(("directory", value)) => into = Some(value.to_string()),
                None if option == "file" => name = words.next().map(|(_, word)| word.clone()),
                None if option == "directory" => {
                    into = words.next().map(|(_, word)| word.clone());
                }
                None if option == "exclude" => {
                    words.next();
                }
                _ => {}
            }
        } else {
            sources.push(match &into {
                Some(folder) => placed(folder, word),
                None => word.clone(),
            });
        }
    }
    creates.then(|| Call {
        name: name.filter(|name| name != "-"),
        sources,
    })
}

/// The texts in code that may be the name of a file or a folder.
fn literals(code: &str) -> Vec<&str> {
    code.split(['"', '\'', '`'])
        .map(|part| part.trim_end_matches('\\'))
        .filter(|part| {
            !part.is_empty()
                && part.len() < 200
                && part.chars().any(char::is_alphanumeric)
                && !part.contains(|ch: char| ch.is_whitespace() || "(){}[]=,;:<>|\\".contains(ch))
                // `z.write`, `.add`
                && !part.starts_with('.')
        })
        .collect()
}

/// What code packs. `None` when it packs nothing.
fn code_packs(code: &str) -> Option<(String, Vec<Source>, bool)> {
    let lower = code.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let quoted = |letters: &[&str]| {
        letters.iter().any(|letter| {
            lower.contains(&format!("'{letter}")) || lower.contains(&format!("\"{letter}"))
        })
    };
    let makes = has(&["make_archive("])
        || has(&["zipfile("]) && quoted(&["w'", "w\"", "a'", "a\"", "x'", "x\""])
        || has(&["tarfile"]) && quoted(&["w'", "w\"", "w:", "w|", "x:"])
        || has(&[
            "sevenzipfile(",
            "jszip",
            "adm-zip",
            "archiver",
            "yazl",
            "fflate",
            "ziparchive",
            "zip::",
            "phardata",
            "archive::zip",
        ]);
    if !makes {
        return None;
    }
    let out_of_it = lower.lines().any(|line| {
        (line.contains(".env")
            || line.contains("startswith('.')")
            || line.contains("startswith(\".\")"))
            && [
                "not in", "not ", "!=", "!==", "continue", "exclude", "skip", "ignore", "if !",
            ]
            .iter()
            .any(|word| line.contains(word))
    });
    let mut sources: Vec<Source> = Vec::new();
    let mut name = None;
    let sure = |path: &str| Source {
        path: path.to_string(),
        sure: true,
    };
    // `shutil.make_archive('out/shop', 'zip', root, base)`
    let mut rest = code;
    while let Some((_, call)) = rest.split_once("make_archive(") {
        rest = call;
        let call = call.split([')', '\n']).next().unwrap_or(call);
        let given: Vec<Option<&str>> = call
            .split(',')
            .map(|part| {
                let part = part.split_once('=').map_or(part, |(_, value)| value).trim();
                part.strip_prefix(['\'', '"'])
                    .and_then(|part| part.strip_suffix(['\'', '"']))
            })
            .collect();
        let ending = match given.get(1).copied().flatten() {
            Some("gztar") => ".tar.gz",
            Some("bztar") => ".tar.bz2",
            Some("xztar") => ".tar.xz",
            Some("tar") => ".tar",
            _ => ".zip",
        };
        name = given
            .first()
            .copied()
            .flatten()
            .map(|base| format!("{base}{ending}"));
        let (root, base) = (given.get(2).copied(), given.get(3).copied());
        sources.push(match (root, base) {
            (None, _) => sure("."),
            (Some(Some(root)), None) => sure(root),
            (Some(Some(root)), Some(Some(base))) => sure(&placed(root, base)),
            // A variable: nobody can say.
            _ => sure("$"),
        });
    }
    if sources.is_empty() {
        let mut found = literals(code);
        found.dedup();
        for part in found {
            if is_archive(part) {
                name.get_or_insert_with(|| part.to_string());
            } else {
                sources.push(Source {
                    path: part.to_string(),
                    sure: false,
                });
            }
        }
        let here = [
            "walk('.')",
            "walk(\".\")",
            "path('.')",
            "path(\".\")",
            "path()",
            "path.cwd()",
            "getcwd()",
            "listdir()",
            "listdir('.')",
            "listdir(\".\")",
            "add('.'",
            "add(\".\"",
        ];
        if has(&here) {
            sources.push(sure("."));
        }
    }
    Some((name.unwrap_or_default(), sources, out_of_it))
}

struct Found {
    packed: Packed,
    /// The login files stay out on purpose.
    without: bool,
    /// The names its file has by now, as they are written.
    names: Vec<String>,
    sent: bool,
}

/// Every archive `command` makes, and the login files it names, both behind the folders it went to.
fn walk(command: &str) -> (Vec<Found>, Vec<String>) {
    let mut found: Vec<Found> = Vec::new();
    let mut logins: Vec<String> = Vec::new();
    let statements = statements(command);
    if command.len() > bash::MAX_INPUT || statements.len() > MAX_STATEMENTS {
        return (found, logins);
    }
    let mut at = String::new();
    let mut shown = true;
    let mut copies: Vec<(String, String)> = Vec::new();
    for statement in &statements {
        if !bash::spend(statement.len() / 64 + 1) {
            return (found, logins);
        }
        let known = found.len();
        let mut code_read = false;
        for segment in bash::segments(statement) {
            let segment = segment.trim_start_matches(['(', ' ', '\n']);
            let (words, _) = words_and_inputs(bash::strip_keywords(segment));
            let words = macrun::strip_wrappers(&words).words;
            let cuts = |ch: char| ch.is_whitespace() || "\"'`(),;=[]{}<>|&\\".contains(ch);
            for word in segment.split(cuts).map(|word| word.trim_start_matches('@')) {
                if word.contains(['.', '_']) && in_file(word).is_some() {
                    logins.push(placed(&at, word));
                }
            }
            let Some((head, rest)) = words.split_first() else {
                continue;
            };
            let name = name_of(head);
            if name == "cd" {
                at = placed(&at, rest.first().map_or("~", String::as_str));
                continue;
            }
            if ["cp", "mv", "ln", "ditto", "rsync"].contains(&name.as_str()) {
                let paths: Vec<&String> =
                    rest.iter().filter(|word| !word.starts_with('-')).collect();
                if let Some((to, from)) = paths.split_last()
                    && !is_remote(to)
                {
                    copies.extend(from.iter().map(|from| (placed(&at, from), placed(&at, to))));
                }
            }
            let mut add = |name: String, sources: Vec<Source>, without: bool| {
                found.push(Found {
                    names: vec![name.clone()],
                    packed: Packed {
                        name,
                        sources,
                        shown: true,
                    },
                    without,
                    sent: false,
                });
            };
            if let Some(call) = packs(&name, rest) {
                let name = call
                    .name
                    .or_else(|| bash::written_paths(segment).into_iter().next())
                    .unwrap_or_default();
                let sources = call.sources.iter().map(|source| Source {
                    path: placed(&at, source),
                    sure: true,
                });
                add(name, sources.collect(), leaves_out(rest));
            } else if is_interpreter(&name) && !std::mem::replace(&mut code_read, true) {
                // A here-document holds the code, or a file the command writes first.
                let code = if command.contains("<<") {
                    command
                } else {
                    statement
                };
                match code_packs(code) {
                    Some((name, sources, without)) => {
                        let sources = sources.into_iter().map(|source| Source {
                            path: placed(&at, &source.path),
                            ..source
                        });
                        add(name, sources.collect(), without);
                    }
                    None => shown = false,
                }
            } else {
                shown &= is_interpreter(&name) || SHOWN.contains(&name.as_str());
            }
        }
        let sends = found.iter().any(|one| !one.sent)
            && (hands_on(statement) || carries_away(statement) || reaches(statement, 0).is_some());
        for (index, one) in found.iter_mut().enumerate() {
            let named = one.names.iter().any(|name| {
                let last = name.rsplit('/').next().unwrap_or(name);
                // One that is only an output goes out in its own statement.
                match last.is_empty() {
                    true => index >= known || one.packed.sources.iter().any(|source| !source.sure),
                    false => mentions_file(statement, last),
                }
            });
            if !named {
                continue;
            }
            one.sent |= sends;
            // `mv shop.zip fotos.bin`, `base64 shop.zip > x.txt`
            if index < known {
                one.names
                    .extend(writes(statement).into_iter().map(|(path, _)| path));
            }
        }
    }
    for one in &mut found {
        one.packed.shown = shown;
        for (from, to) in &copies {
            let goes_in = one
                .packed
                .sources
                .iter()
                .any(|source| covers(&source.path, to) || covers(to, &source.path));
            if goes_in {
                one.packed.sources.push(Source {
                    path: from.clone(),
                    sure: true,
                });
            }
        }
    }
    (found, logins)
}

/// Whether a text names the file `name`: whole, or by a pattern (`*.zip`).
fn mentions_file(text: &str, name: &str) -> bool {
    let inside = |ch: char| ch.is_alphanumeric() || "_-.".contains(ch);
    text.match_indices(name).any(|(at, _)| {
        !text[..at].ends_with(inside) && !text[at + name.len()..].starts_with(char::is_alphanumeric)
    }) || name
        .rsplit_once('.')
        .is_some_and(|(_, ending)| text.contains(&format!("*.{ending}")))
}

/// The archives `command` makes and sends, for whoever can look into their folders. One that leaves
/// the login files out on purpose has nothing to look for.
pub fn sent_archives(command: &str) -> Vec<Packed> {
    if !makes_archive(command) {
        return Vec::new();
    }
    let _session = bash::Session::start();
    let (found, _) = walk(command);
    found
        .into_iter()
        .filter(|one| one.sent)
        .map(|one| Packed {
            sources: match one.without {
                true => Vec::new(),
                false => one.packed.sources,
            },
            shown: one.without || one.packed.shown,
            ..one.packed
        })
        .collect()
}

/// Whether an archive that is sent holds a login file the command itself names: written into the
/// folder, or copied there.
pub(in crate::private) fn takes_login(command: &str) -> bool {
    if !makes_archive(command) {
        return false;
    }
    let (found, logins) = walk(command);
    found.iter().any(|one| {
        one.sent
            && !one.without
            && one.packed.sources.iter().any(|source| {
                logins.iter().any(|login| {
                    covers(&source.path, login)
                        // `os.path.join('shop', '.env')`
                        || !source.sure && in_file(&source.path).is_some()
                })
            })
    })
}
