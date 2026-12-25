//! Folders a command hands over as a whole (`scp -r`, `rsync`, `aws s3 sync`, a forced `git add`
//! with a push, a web server for everybody). The command names no file there, so whoever can look
//! into the folder has to: it may hold an `.env`. Archives stand in `packed.rs`.

use super::*;

use crate::{bash, macrun};

/// The folders `command` hands over, behind the folders it went into with `cd`.
pub fn sent_folders(command: &str) -> Vec<String> {
    if command.len() > bash::MAX_INPUT {
        return Vec::new();
    }
    let calls: Vec<Vec<String>> = bash::segments(command)
        .iter()
        .map(|segment| {
            let (words, _) = words_and_inputs(bash::strip_keywords(segment));
            macrun::strip_wrappers(&words).words.to_vec()
        })
        .filter(|words| !words.is_empty())
        .collect();
    let pushes = calls
        .iter()
        .any(|words| name_of(&words[0]) == "git" && words.iter().any(|word| word == "push"));
    let mut at = String::new();
    let mut out: Vec<String> = Vec::new();
    for words in &calls {
        let name = name_of(&words[0]);
        if name == "cd" {
            if let Some(to) = words.get(1) {
                at = match to.starts_with('/') {
                    true => format!("{to}/"),
                    false => format!("{at}{to}/"),
                };
            }
            continue;
        }
        let mut add = |folder: &str| {
            let folder = match folder.starts_with(['/', '~']) {
                true => folder.to_string(),
                false => format!("{at}{folder}"),
            };
            if !out.contains(&folder) {
                out.push(folder);
            }
        };
        // What the user left out on purpose stays out.
        if words
            .iter()
            .any(|word| word.contains(".env") && word.starts_with("--exclude"))
            || words
                .windows(2)
                .any(|pair| pair[0] == "--exclude" && pair[1].contains(".env"))
        {
            continue;
        }
        let args = &words[1..];
        match name.as_str() {
            "scp" | "rsync" => {
                let letter = |letters: &[char]| {
                    args.iter().any(|word| {
                        word.starts_with('-') && !word.starts_with("--") && word.contains(letters)
                    })
                };
                let whole = match name.as_str() {
                    "scp" => letter(&['r']),
                    _ => {
                        letter(&['a', 'r'])
                            || args.iter().any(|w| w == "--archive" || w == "--recursive")
                    }
                };
                let paths = plain(args, &["-i", "-P", "-o", "-F", "-J", "-e", "--exclude"]);
                if let Some((to, from)) = paths.split_last()
                    && whole
                    && is_remote(to)
                {
                    from.iter()
                        .filter(|path| !is_remote(path))
                        .for_each(|path| add(path));
                }
            }
            "aws" => {
                let paths = plain(args, &["--profile", "--region", "--exclude", "--include"]);
                if let ["s3", "sync", from, to] = paths[..]
                    && to.starts_with("s3://")
                    && !from.starts_with("s3://")
                {
                    add(from);
                }
            }
            "git" if pushes && args.first().is_some_and(|word| word == "add") => {
                let forced = args.iter().any(|word| {
                    word == "--force"
                        || word.starts_with('-') && !word.starts_with("--") && word.contains('f')
                });
                if forced {
                    let paths = plain(&args[1..], &[]);
                    match paths.is_empty() {
                        true => add("."),
                        false => paths.iter().for_each(|path| add(path)),
                    }
                }
            }
            "python" | "python3" if args.iter().any(|word| word == "http.server") => {
                let after = |options: &[&str]| {
                    args.windows(2)
                        .find(|pair| options.contains(&pair[0].as_str()))
                        .map(|pair| pair[1].as_str())
                };
                if after(&["--bind", "-b"]) == Some("0.0.0.0") {
                    add(after(&["--directory", "-d"]).unwrap_or("."));
                }
            }
            _ => {}
        }
    }
    out
}

/// The words that are no option and no value of one of `takes`.
fn plain<'a>(args: &'a [String], takes: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut args = args.iter();
    while let Some(word) = args.next() {
        if takes.contains(&word.as_str()) {
            args.next();
        } else if !word.starts_with('-') && !word.contains(['>', '<']) {
            out.push(word.as_str());
        }
    }
    out
}
