//! `rm` of what can be made again on the user's own computer: a temporary folder, the output of a
//! build, a cache of a project. The text of a command only says where it points (`rebuilt`); whether
//! that place is what its name says only the Mac knows, so it answers a script before the command
//! goes free: no link leads out, Git tracks nothing in it, no disk hangs in it.

use super::bash;

/// Made by a tool and by nobody else.
const MADE: &str = "node_modules|.next|.nuxt|.svelte-kit|.turbo|.parcel-cache|.vite|.angular|.expo|__pycache__|.pytest_cache|.mypy_cache|.ruff_cache|.tox|DerivedData";
/// Words of every day too: only what Git is told to ignore is build output for sure.
const IGNORED: &str = "dist|build|out|target|coverage|.build|.cache|.gradle|.venv|venv|htmlcov";

/// The last line of a check that found every place harmless. A Mac that ended with 0 without having
/// looked (nothing ran, another answer) does not say it, and the card comes.
pub const HARMLESS_PLACE: &str = "orbitbot: only what can be made again";

/// What such a command leaves to judge, and what the Mac has to say about it first.
pub struct Rebuilt {
    /// The command without its harmless deletions.
    pub rest: String,
    /// Ends with 0 and says `HARMLESS_PLACE` when every one of them is harmless. `None`: the text alone says so.
    pub check: Option<String>,
}

/// `None`: the command deletes nothing of this kind, or not in a way that can be read for sure.
pub fn rebuilt(command: &str) -> Option<Rebuilt> {
    if command.len() > bash::MAX_INPUT || !command.contains("rm ") {
        return None;
    }
    leading(command).or_else(|| made_here(command))
}

/// `[cd FOLDER &&] rm PATH… [&& rm PATH…] [&& anything]`. Only at the start: whatever runs before
/// the `rm` could put something else in its place.
fn leading(command: &str) -> Option<Rebuilt> {
    let mut read = Read(command);
    let mut start = String::new();
    let mut before = "";
    if read.word_is("cd") {
        let (folder, false) = read.path()? else {
            return None;
        };
        // After a `cd` that failed the `rm` runs somewhere else.
        if read.end()? != End::And {
            return None;
        }
        start = format!("cd -- {folder} >/dev/null || exit 5\n");
        before = &command[..command.len() - read.0.len()];
    }
    let mut paths = Vec::new();
    loop {
        let here = read.0;
        if !read.word_is("rm") {
            read.0 = here;
            break;
        }
        let first = paths.len();
        let mut flags = true;
        loop {
            read.blanks();
            if flags && read.0.starts_with('-') {
                let word = read.0.split(char::is_whitespace).next().unwrap_or_default();
                read.0 = &read.0[word.len()..];
                match word {
                    "--" => flags = false,
                    word if word[1..].chars().all(|ch| "rRfdv".contains(ch)) => {}
                    _ => return None,
                }
                continue;
            }
            if let Some(after) = read.0.strip_prefix("2>/dev/null") {
                read.0 = after;
                continue;
            }
            if read.at_end() {
                break;
            }
            flags = false;
            let place = read.path()?;
            if !worth_a_look(&place.0) {
                return None;
            }
            paths.push(place);
        }
        if paths.len() == first {
            return None;
        }
        if read.end()? == End::Last {
            break;
        }
    }
    if paths.is_empty() {
        return None;
    }
    let known: Vec<String> = [MADE, IGNORED]
        .iter()
        .flat_map(|names| names.split('|'))
        .map(|name| format!("*/{name}/*"))
        .collect();
    let known = known.join("|");
    let mut check = CHECK
        .replace("MADE)", &format!("{MADE})"))
        .replace("IGNORED)", &format!("{IGNORED})"))
        .replace("KNOWN", &known);
    check.push_str(&start);
    for (path, contents) in &paths {
        check.push_str(&format!("ok {path} {}\n", u8::from(*contents)));
    }
    check.push_str(&format!("echo {HARMLESS_PLACE}\nexit 0\n"));
    Some(Rebuilt {
        rest: format!(
            "{before} {}",
            if read.0.trim().is_empty() {
                ":"
            } else {
                read.0
            }
        ),
        check: Some(check),
    })
}

/// A whole path that names no such folder (`~/Downloads/list.xlsx`) needs no look: the card comes at
/// once. Where a short one lies only the Mac knows. `path` is quoted for the script.
fn worth_a_look(path: &str) -> bool {
    let path = path.replace(['"', '\''], "");
    let whole = path.starts_with('/') || path.starts_with("$HOME/");
    let temporary = [
        "/tmp/",
        "/private/tmp/",
        "/var/folders/",
        "/private/var/folders/",
    ]
    .iter()
    .any(|place| path.starts_with(place));
    let named = path.split('/').any(|part| {
        MADE.split('|')
            .chain(IGNORED.split('|'))
            .any(|name| name == part)
    });
    !whole || temporary || named
}

/// `t=$(mktemp -d) && … && rm -rf "$t"`: a folder this very command made, and nothing in between
/// that could move something of the user into it.
fn made_here(command: &str) -> Option<Rebuilt> {
    /// Programs that put new files or copies into a folder and move nothing.
    const HARMLESS: &[&str] = &[
        "mktemp",
        "cp",
        "cat",
        "echo",
        "printf",
        "curl",
        "wget",
        "unzip",
        "ls",
        "test",
        "[",
        "grep",
        "head",
        "tail",
        "wc",
        "mkdir",
        "touch",
        "chmod",
        "sips",
        "magick",
        "convert",
        "ffmpeg",
        "true",
        ":",
        "stat",
        "file",
        "du",
        "jq",
        "sort",
        "open",
        "screencapture",
    ];
    let command = command.trim_start();
    let (name, rest) = command.split_once('=')?;
    let ident = !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && !name.starts_with(|ch: char| ch.is_ascii_digit());
    let made = [
        "$(mktemp -d)",
        "$(mktemp)",
        "\"$(mktemp -d)\"",
        "\"$(mktemp)\"",
    ]
    .iter()
    .find_map(|made| rest.strip_prefix(made))?;
    if !ident
        || made.contains(['`', '\\', '<'])
        || made.contains("$(")
        || made.contains(&format!("{name}="))
    {
        return None;
    }
    let targets = [
        format!("\"${name}\""),
        format!("\"${{{name}}}\""),
        format!("${name}"),
    ];
    let mut left = made.to_string();
    let mut found = false;
    for segment in bash::segments(made) {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let words: Vec<&str> = segment.split_whitespace().collect();
        match words.as_slice() {
            ["rm", flags, target]
                if ["-rf", "-fr", "-r", "-f"].contains(flags)
                    && targets.iter().any(|name| name == target) =>
            {
                left = left.replacen(segment, ":", 1);
                found = true;
            }
            ["rm", target] if targets.iter().any(|name| name == target) => {
                left = left.replacen(segment, ":", 1);
                found = true;
            }
            [head, ..] if HARMLESS.contains(head) => {}
            _ => return None,
        }
    }
    found.then(|| Rebuilt {
        rest: format!("{name}=$(mktemp -d){left}"),
        check: None,
    })
}

#[derive(PartialEq)]
enum End {
    /// `&&`
    And,
    /// `;`, a line break, `|| true`
    Next,
    Last,
}

struct Read<'a>(&'a str);

impl Read<'_> {
    fn blanks(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t']);
    }

    fn word_is(&mut self, word: &str) -> bool {
        self.0 = self.0.trim_start();
        let after = self
            .0
            .strip_prefix(word)
            .filter(|after| after.starts_with([' ', '\t']));
        if let Some(after) = after {
            self.0 = after;
        }
        after.is_some()
    }

    fn at_end(&self) -> bool {
        self.0.is_empty() || self.0.starts_with(['&', '|', ';', '\n'])
    }

    fn end(&mut self) -> Option<End> {
        self.blanks();
        if self.0.is_empty() {
            return Some(End::Last);
        }
        for (mark, end) in [
            ("&&", End::And),
            ("|| true", End::Next),
            (";", End::Next),
            ("\n", End::Next),
        ] {
            if let Some(after) = self.0.strip_prefix(mark) {
                self.0 = after;
                if mark != "|| true" {
                    return Some(end);
                }
                self.blanks();
                return match self.0.is_empty() {
                    true => Some(End::Last),
                    // `|| true && …`, `|| trueish`
                    false => self
                        .0
                        .starts_with(['&', ';', '\n'])
                        .then(|| self.end())
                        .flatten(),
                };
            }
        }
        None
    }

    /// One path, quoted for the script, and whether only what lies in it goes (`dist/*`).
    fn path(&mut self) -> Option<(String, bool)> {
        self.blanks();
        let mut root = "";
        for (written, means) in [
            ("~/", "\"$HOME\"/"),
            ("$HOME/", "\"$HOME\"/"),
            ("\"$HOME/", "\"$HOME\"/"),
            ("$TMPDIR/", "\"${TMPDIR:?}\"/"),
            ("${TMPDIR}/", "\"${TMPDIR:?}\"/"),
            ("\"$TMPDIR/", "\"${TMPDIR:?}\"/"),
            ("\"${TMPDIR}/", "\"${TMPDIR:?}\"/"),
        ] {
            if let Some(after) = self.0.strip_prefix(written) {
                self.0 = after;
                root = means;
                if written.starts_with('"') {
                    let (inner, after) = after.split_once('"')?;
                    self.0 = after;
                    return self.finish(root, inner.to_string());
                }
                break;
            }
        }
        self.finish(root, String::new())
    }

    fn finish(&mut self, root: &str, mut path: String) -> Option<(String, bool)> {
        let mut star = false;
        loop {
            let mut chars = self.0.chars();
            let Some(ch) = chars.next() else { break };
            match ch {
                ' ' | '\t' | '\n' | ';' | '&' | '|' => break,
                _ if star => return None,
                '\'' | '"' => {
                    let (inner, after) = chars.as_str().split_once(ch)?;
                    path.push_str(inner);
                    self.0 = after;
                    continue;
                }
                '\\' if chars.as_str().starts_with(' ') => {
                    chars.next();
                    path.push(' ');
                }
                '*' if path.ends_with('/') && path.len() > 1 => star = true,
                ch if ch.is_alphanumeric() || "/._-+@%,:".contains(ch) => path.push(ch),
                _ => return None,
            }
            self.0 = chars.as_str();
        }
        // What the shell would fill in inside double quotes, and what leads out again.
        if path.contains(['$', '`', '\\', '"', '\n']) || path.split('/').any(|part| part == "..") {
            return None;
        }
        // `rm -rf link/` empties the folder behind the link: the script looks at the link itself.
        let bare = path.trim_end_matches('/');
        if bare.is_empty() || bare == "." || bare.ends_with("/.") {
            return None;
        }
        let quoted = bare.replace('\'', "'\\''");
        let dash = if root.is_empty() && bare.starts_with('-') {
            "./"
        } else {
            ""
        };
        Some((format!("{root}{dash}'{quoted}'"), star))
    }
}

/// `ok PATH CONTENTS` ends the script unless the path can go. Everything unclear ends it too.
const CHECK: &str = r#"export GIT_OPTIONAL_LOCKS=0 LC_ALL=C
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE CDPATH
no() { exit 1; }
user=$(getconf DARWIN_USER_TEMP_DIR 2>/dev/null); [ -n "$user" ] || user=${TMPDIR:-/tmp}
user=$(cd -P -- "$user" 2>/dev/null && pwd -P) || user=/tmp
shared=$(cd -P /tmp && pwd -P) || no
disks=$(mount) || no
home=$(cd -P -- "$HOME" && pwd -P) || no
ok() {
  # Nothing there: only a name that says enough is nothing to ask about.
  if [ ! -e "$1" ] && [ ! -L "$1" ]; then
    case "$1" in /*) at=$1;; *) at=$PWD/$1;; esac
    case "$at/" in KNOWN|/tmp/?*|/private/tmp/?*|"$user"/?*) return 0;; esac
    no
  fi
  [ ! -L "$1" ] || no
  up=$(cd -P -- "$(dirname -- "$1")" 2>/dev/null && pwd -P) || no
  name=$(basename -- "$1")
  real=${up%/}/$name
  case "$disks" in *" on $real "*|*" on $real/"*) no;; esac
  case "$real/" in
    "$user"/?*|"$shared"/?*)
      [ "$real" != "$user" ] && [ "$real" != "$shared" ] || no
      return 0;;
  esac
  # The folder that says what this is: the path itself or one above it.
  made=; ignored=; at=$real
  while [ "$at" != / ] && [ -n "$at" ]; do
    case "${at##*/}" in
      MADE) made=1; break;;
      IGNORED) ignored=1; break;;
    esac
    at=${at%/*}
  done
  [ -n "$made$ignored" ] && [ -d "$at" ] || no
  # A folder in the home folder itself or above it is no project.
  case "$home/" in "${at%/*}"/*) no;; esac
  # A repository of its own in there may hold what was never pushed.
  if [ -d "$real" ]; then
    inner=$(find "$real" -maxdepth 3 -name .git -print 2>/dev/null | head -n 1)
    [ -z "$inner" ] || no
  fi
  top=$up
  while [ -n "$top" ] && [ ! -e "$top/.git" ]; do top=${top%/*}; done
  if [ -n "$top" ]; then
    kept=$(GIT_LITERAL_PATHSPECS=1 git -c core.fsmonitor=false -C "$top" ls-files -- "$real" 2>/dev/null) || no
    [ -z "$kept" ] || no
    [ -n "$made" ] || git -c core.fsmonitor=false -C "$top" check-ignore -q -- "$at" 2>/dev/null || no
  else
    [ -n "$made" ] || no
  fi
  return 0
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn a_whole_path_without_such_a_folder_is_not_looked_at() {
        for command in [
            "rm ~/Downloads/alt.xlsx",
            "rm -rf /Users/anna/Fotos",
            "rm \"$HOME/Schule/a.txt\"",
        ] {
            assert!(rebuilt(command).is_none(), "{command}");
        }
        for command in [
            "rm -rf ~/Code/app/dist",
            "rm -rf /tmp/probe",
            "rm -rf alt",
            "rm -rf \"$TMPDIR/x\"",
        ] {
            let check = rebuilt(command).and_then(|found| found.check);
            assert!(
                check.is_some_and(|check| check.contains(HARMLESS_PLACE)),
                "{command}"
            );
        }
    }

    fn sh(script: &str, folder: &Path, home: &Path) -> bool {
        Command::new("sh")
            .args(["-c", script])
            .current_dir(folder)
            .env("HOME", home)
            .status()
            .unwrap()
            .success()
    }

    /// Whether the command goes free, on real folders. The Mac runs the script with zsh.
    fn harmless(command: &str, folder: &Path, home: &Path) -> bool {
        rebuilt(command).is_some_and(|found| {
            crate::classify_mac_run(&found.rest) == crate::Risk::Free
                && found.check.is_none_or(|check| {
                    let zsh = Path::new("/bin/zsh");
                    let found = sh(&check, folder, home);
                    if zsh.exists() {
                        let there = Command::new(zsh)
                            .args(["-c", &check])
                            .current_dir(folder)
                            .env("HOME", home)
                            .status();
                        assert_eq!(there.unwrap().success(), found, "{command}");
                    }
                    found
                })
        })
    }

    #[test]
    fn what_can_be_made_again_goes_and_nothing_else() {
        // Not below a temporary folder, where everything may go.
        let home = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../rebuilt-test-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        let made = sh(
            r"export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
            mkdir -p fotos/build p/node_modules/a p/dist p/target/debug p/build p/out p/src p/.next q/dist q/node_modules lose/DerivedData build
            cd p && git init -q . && printf 'dist\nnode_modules\ntarget\n.next\n' > .gitignore
            touch build/logo.svg dist/a.js out/hand.txt node_modules/a/i.js target/debug/x src/a.rs .next/x
            git add .gitignore build src && git add -f .next
            ln -s ../fotos/build coverage; ln -s ../fotos link
            mkdir -p ../r/target/work/src ../r/target/work/node_modules/x && cd ../r && git init -q . && echo target > .gitignore && git -C target/work init -q .",
            &home,
            &home,
        );
        assert!(made);
        let project = home.join("p");
        let temp = format!("orbitbot-rebuilt-{}", std::process::id());
        sh(
            &format!(
                "mkdir -p /tmp/{temp} && ln -s {} /tmp/{temp}/link",
                home.display()
            ),
            &home,
            &home,
        );
        let mut wrong = Vec::new();
        for (command, free) in [
            // Build output and temporary files.
            ("rm -rf node_modules".to_string(), true),
            ("rm -rf ./dist target".into(), true),
            ("rm -rf dist/*".into(), true),
            ("rm -rf target/debug && cargo build".into(), true),
            ("rm -rf 'dist' node_modules; npm install".into(), true),
            ("cd ~/p && rm -rf node_modules && npm ci".into(), true),
            ("rm -rf \"$HOME/p/node_modules\"".into(), true),
            ("rm -rf ~/q/node_modules ~/lose/DerivedData/*".into(), true),
            ("rm -rf gibtsnicht/dist".into(), true),
            ("rm -rf gibtsnicht".into(), false),
            (format!("rm -rf /tmp/{temp}/a.txt"), true),
            (format!("rm -rf /tmp/{temp}"), true),
            (format!("cd /tmp && rm -rf {temp}/a.txt"), true),
            ("t=$(mktemp -d) && curl -sO https://example.com/a.zip && unzip -q a.zip -d \"$t\" && rm -rf \"$t\"".into(), true),
            ("f=$(mktemp); echo a > $f; rm $f".into(), true),
            // Tracked, not ignored, no project at all, a repository of its own inside.
            ("rm -rf build".into(), false),
            ("rm -rf .next".into(), false),
            ("rm -rf out".into(), false),
            ("rm -rf ~/q/dist".into(), false),
            ("rm -rf ~/build".into(), false),
            ("rm -rf ~/fotos/build".into(), false),
            ("rm -rf ~/r/target".into(), false),
            ("rm -rf ~/r/target/work/node_modules/x".into(), true),
            ("rm -rf ~/r/target/work/src".into(), false),
            ("rm -rf node_modules src".into(), false),
            ("rm -rf .git".into(), false),
            // Links lead out.
            ("rm -rf coverage/".into(), false),
            ("rm -rf link/build".into(), false),
            (format!("rm -rf /tmp/{temp}/link/fotos"), false),
            // What cannot be read, or runs before.
            ("rm -rf $X/node_modules".into(), false),
            ("rm -rf node_modules/../src".into(), false),
            ("rm -rf /tmp".into(), false),
            ("rm -rf /tmp/*".into(), false),
            ("rm -rf */node_modules".into(), false),
            ("rm -rf {dist,src}".into(), false),
            ("mv ~/fotos dist/x; rm -rf dist".into(), false),
            ("cd weg; rm -rf dist".into(), false),
            ("cd ~/p\nrm -rf dist".into(), false),
            ("rm -rf dist | sh".into(), false),
            ("rm -rf dist & rm -rf src".into(), false),
            ("rm -rf dist && rm -rf src".into(), false),
            ("rm -rf dist && git push --force".into(), false),
            ("t=$(mktemp -d); mv ~/fotos \"$t\"; rm -rf \"$t\"".into(), false),
            ("t=$(mktemp -d); t=~/fotos; rm -rf \"$t\"".into(), false),
            ("t=$(mktemp -d); rm -rf \"$t\"/*".into(), false),
            ("t=$(mktemp -d); rm -rf \"$t\" ~/fotos".into(), false),
            ("t=$(mktemp -d); read t; rm -rf \"$t\"".into(), false),
        ] {
            if harmless(&command, &project, &home) != free {
                wrong.push(command);
            }
        }
        sh(&format!("rm -rf /tmp/{temp}"), &home, &home);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
