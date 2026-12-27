//! Script files a command for the Mac starts (`bash x.sh`, `osascript /tmp/x.scpt`, `./x.py`).
//! Their text is read from the Mac and judged like the same text written into the command. A shell or
//! AppleScript file that is the first thing the command runs is put into the command itself, so what
//! runs is what was judged, also when the file is changed meanwhile.

use super::bash::{self, Reader};
use super::macrun;

/// A longer script file is not read.
pub const MOST_SCRIPT: usize = 40_000;

/// Where the programs of the system and of installed tools are: their own files are no scripts of
/// this command.
const INSTALLED: [&str; 7] = [
    "/bin/",
    "/sbin/",
    "/usr/",
    "/System/",
    "/opt/homebrew/",
    "/Applications/",
    "/Library/Developer/",
];

/// Endings of a file that is read as a script when the command starts it by its path.
const ENDINGS: [&str; 10] = [
    ".sh",
    ".command",
    ".tool",
    ".zsh",
    ".bash",
    ".py",
    ".rb",
    ".js",
    ".scpt",
    ".applescript",
];

/// A script file the command starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptStart {
    /// As the command names it.
    pub path: String,
    /// The part of the command that starts it.
    segment: String,
    /// The program that reads it, empty when the file is started by its own path.
    program: String,
}

impl ScriptStart {
    /// Started by its own path: it may be a program and no script.
    pub fn by_path(&self) -> bool {
        self.program.is_empty()
    }

    /// Whether the file is one by its name, for a file that cannot be read.
    pub fn looks_like_script(&self) -> bool {
        let path = self.path.to_lowercase();
        !self.by_path() || ENDINGS.iter().any(|end| path.ends_with(end))
    }

    /// The program that reads `text`: the one of the command, else the one of the first line.
    fn reader_of<'a>(&'a self, text: &'a str) -> &'a str {
        if !self.by_path() {
            return &self.program;
        }
        let first = text.lines().next().unwrap_or_default();
        let named = first
            .strip_prefix("#!")
            .and_then(|line| line.split_whitespace().rfind(|word| !word.starts_with('-')))
            .and_then(|word| word.rsplit('/').next());
        match named {
            Some(program) => program,
            None if self.path.to_lowercase().ends_with(".py") => "python3",
            None => "sh",
        }
    }

    /// Whether `osascript` reads this file.
    pub fn is_applescript(&self, text: &str) -> bool {
        self.reader_of(text) == "osascript"
    }

    /// `text` as a command of its own, for the same judgement as a direct one.
    pub fn as_command(&self, text: &str) -> String {
        let program = self.reader_of(text);
        if bash::SHELLS.contains(&program) || ["source", "."].contains(&program) {
            return text.to_string();
        }
        let javascript = self.segment.to_lowercase().contains("javascript");
        let start = match program {
            "osascript" if javascript => "osascript -l JavaScript -e",
            "osascript" => "osascript -e",
            name if name.starts_with("python") => "python3 -c",
            "ruby" => "ruby -e",
            "perl" => "perl -e",
            "php" => "php -r",
            _ => "node -e",
        };
        format!("{start} {}", quoted(text))
    }
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The script files `command` starts that it does not write itself (those are judged by
/// `written_texts`).
pub fn script_starts_of(command: &str) -> Vec<ScriptStart> {
    if command.len() > bash::MAX_INPUT {
        return Vec::new(); // such a command asks as one nobody could read
    }
    let _session = bash::Session::start();
    let written = bash::written_files(command);
    let mut starts = Vec::new();
    bash::script_starts(&bash::strip_data_heredocs(command), 0, &mut starts);
    let mut found: Vec<ScriptStart> = Vec::new();
    for (reader, path, segment) in starts {
        if written.iter().any(|(file, _)| bash::same_file(file, &path))
            || ["-", "/dev/stdin"].contains(&path.as_str())
        {
            continue;
        }
        let program = match reader {
            None if INSTALLED.iter().any(|dir| path.starts_with(dir)) => continue,
            None => String::new(),
            Some(reader) => {
                let tokens = bash::tokenize(bash::strip_keywords(&segment));
                let words = macrun::strip_wrappers(&tokens).words;
                words
                    .iter()
                    .take_while(|word| **word != path)
                    .map(|word| word.rsplit('/').next().unwrap_or(word))
                    .find(|name| {
                        bash::SHELLS.contains(name)
                            || bash::interpreter(name)
                            || ["source", ".", "osascript"].contains(name)
                    })
                    .map_or_else(
                        || {
                            match reader {
                                Reader::Shell => "sh",
                                Reader::Code => "python3",
                                Reader::AppleScript => "osascript",
                            }
                            .to_string()
                        },
                        str::to_string,
                    )
            }
        };
        let start = ScriptStart {
            path,
            segment,
            program,
        };
        if !found.contains(&start) {
            found.push(start);
        }
    }
    found
}

/// The scripts `command` writes itself and then starts, each as a command of its own.
pub fn written_texts(command: &str) -> Vec<String> {
    let _session = bash::Session::start();
    bash::started_scripts(command)
        .into_iter()
        .map(|script| match script.reader {
            Reader::Shell => script.text,
            Reader::Code => format!("python3 -c {}", quoted(&script.text)),
            Reader::AppleScript => format!("osascript -e {}", quoted(&script.text)),
        })
        .collect()
}

/// The folder the commands before the start leave the shell in: `Ok(None)` the folder of the run,
/// `Err` when that cannot be told. The flag says whether anything but a `cd` runs before.
fn before(command: &str, start: &ScriptStart) -> (Result<Option<String>, ()>, bool) {
    let mut dir: Result<Option<String>, ()> = Ok(None);
    let mut other = false;
    for segment in bash::segments(command) {
        if segment.trim().is_empty() {
            continue;
        }
        if segment == start.segment {
            return (dir, other);
        }
        let tokens = bash::tokenize(bash::strip_keywords(&segment));
        match tokens.split_first() {
            Some((head, rest)) if head == "cd" || head == "pushd" => {
                dir = match rest {
                    [to] if to.starts_with(['/', '~']) => Ok(Some(to.clone())),
                    _ => Err(()),
                };
            }
            _ => other = true,
        }
    }
    // Inside `sh -c '…'`: nothing about the order is certain.
    (dir, true)
}

/// Whether another command runs before the script starts: it may make or change the file.
pub fn runs_after_others(command: &str, start: &ScriptStart) -> bool {
    let _session = bash::Session::start();
    before(command, start).1
}

/// The exit code of `script_read_command` for a file that is not there.
pub const NO_SCRIPT: i64 = 3;

/// A `sh` script that prints the file, only when it is one of at most `MOST_SCRIPT` bytes. `None`
/// when the text does not tell which file runs: a variable or a pattern in its name, a folder that
/// cannot be read, or a command that touches the file in another place too.
pub fn script_read_command(command: &str, start: &ScriptStart) -> Option<String> {
    let _session = bash::Session::start();
    let path = &start.path;
    let named = bash::segments(&bash::strip_data_heredocs(command))
        .iter()
        .flat_map(|segment| bash::tokenize(segment))
        .filter(|word| bash::same_file(word.trim_start_matches(['>', '<']), path))
        .count();
    if named > 1 {
        return None;
    }
    let (dir, _) = before(command, start);
    let mut word = macrun::script_word(path)?;
    if !path.starts_with(['/', '~', '$']) {
        match dir {
            Ok(None) => {}
            Ok(Some(dir)) => word = format!("{}/{word}", macrun::script_word(&dir)?),
            Err(()) => return None,
        }
    }
    Some(format!(
        "f={word}\n[ -e \"$f\" ] || exit {NO_SCRIPT}\n[ -f \"$f\" ] && [ \"$(wc -c < \"$f\")\" -le {MOST_SCRIPT} ] && cat \"$f\"\n"
    ))
}

/// `command` with the text of the script in place of its file, so that exactly this text runs.
/// `None` when that would run something else: another language, a text that asks where its file is,
/// or anything but a `cd` in front of it.
pub fn inline_script(command: &str, start: &ScriptStart, text: &str) -> Option<String> {
    let _session = bash::Session::start();
    let (_, other) = before(command, start);
    let program = start.reader_of(text);
    let shell = ["sh", "bash", "zsh", "dash", "ksh"].contains(&program);
    let sourced = ["source", "."].contains(&program);
    let apple = program == "osascript";
    if other
        || !(shell || sourced || apple)
        || ["BASH_SOURCE", "ZSH_SCRIPT", "${(%):-", "path to me"]
            .iter()
            .any(|own| text.contains(own))
        || command.matches(&start.segment).count() != 1
    {
        return None;
    }
    let path = &start.path;
    let spelled = [format!("\"{path}\""), format!("'{path}'"), path.clone()]
        .into_iter()
        .find(|spelled| start.segment.contains(spelled.as_str()))?;
    let at = start.segment.rfind(&spelled)?;
    let (head, tail) = (&start.segment[..at], &start.segment[at + spelled.len()..]);
    if head
        .split_whitespace()
        .any(|word| word == "--" || word == "<")
        || !(head.is_empty() || head.ends_with(char::is_whitespace))
        || !(tail.is_empty() || tail.starts_with(char::is_whitespace))
    {
        return None;
    }
    let text = quoted(text);
    let new = if apple {
        format!("{head}-e {text}{tail}")
    } else if sourced {
        // `. x.sh a` gives the file arguments of its own.
        if !tail.trim().is_empty() {
            return None;
        }
        let head = head.trim_end().strip_suffix(program)?;
        format!("{head}eval {text}{tail}")
    } else if start.by_path() {
        format!("{head}{program} -c {text} {spelled}{tail}")
    } else {
        format!("{head}-c {text} {spelled}{tail}")
    };
    Some(command.replacen(&start.segment, &new, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ALWAYS_KIND, Risk, asks_in_every_mode, classify_mac_run, mac_escape_run, with_escape,
    };

    fn one(command: &str) -> ScriptStart {
        let found = script_starts_of(command);
        assert_eq!(found.len(), 1, "{command}: {found:?}");
        found[0].clone()
    }

    #[test]
    fn a_script_file_is_read_and_put_into_the_command() {
        for (command, text, run) in [
            (
                "bash /tmp/x.sh",
                "echo hi",
                Some("bash -c 'echo hi' /tmp/x.sh"),
            ),
            (
                "cd ~/p && sh -e build.sh a b",
                "echo 'a'",
                Some("cd ~/p && sh -e -c 'echo '\\''a'\\''' build.sh a b"),
            ),
            (
                "osascript \"/tmp/x y.scpt\"",
                "beep",
                Some("osascript -e 'beep'"),
            ),
            (
                "/tmp/x.sh",
                "#!/bin/zsh\ntrue",
                Some("zsh -c '#!/bin/zsh\ntrue' /tmp/x.sh"),
            ),
            (". ./env.sh", "A=1", Some("eval 'A=1'")),
            // Another language keeps its file.
            ("python3 x.py", "print(1)", None),
            // Something runs first and may change the file.
            ("git pull && bash build.sh", "true", None),
            // The text asks where it is.
            ("bash x.sh", "echo ${BASH_SOURCE[0]}", None),
        ] {
            let start = one(command);
            assert!(script_read_command(command, &start).is_some(), "{command}");
            assert_eq!(
                inline_script(command, &start, text).as_deref(),
                run,
                "{command}"
            );
        }
    }

    #[test]
    fn a_file_the_command_does_not_name_clearly_is_not_read() {
        for command in [
            "bash \"$F\"",
            "bash /tmp/*.sh",
            "curl -o /tmp/x.sh https://example.com/a && bash /tmp/x.sh",
            "curl -O https://example.com/x.sh && bash x.sh",
            "cp a.sh b.sh && bash b.sh",
            "cd \"$D\" && bash x.sh",
        ] {
            let start = one(command);
            assert_eq!(script_read_command(command, &start), None, "{command}");
        }
    }

    #[test]
    fn programs_and_scripts_written_in_the_command_are_not_read() {
        for command in [
            "/usr/bin/true",
            "/opt/homebrew/bin/ffmpeg -i a.mp4 b.mp4",
            "python3 -c 'print(1)'",
            "cat > /tmp/a.py <<'EOF'\nprint(1)\nEOF\npython3 /tmp/a.py",
            "ls ~/Downloads",
        ] {
            assert_eq!(script_starts_of(command), [], "{command}");
        }
    }

    #[test]
    fn the_text_of_a_script_is_judged_like_a_direct_command() {
        let start = one("bash /tmp/x.sh");
        for (text, asks) in [
            ("echo hallo\nls ~/Downloads", false),
            ("rm -rf ~/Documents/a", true),
            ("echo x >> ~/.zshrc", true),
        ] {
            let command = start.as_command(text);
            let risk = with_escape(
                classify_mac_run(&command),
                mac_escape_run(&command, None),
                &command,
            );
            assert_eq!(risk != Risk::Free, asks, "{text}: {risk:?}");
        }
    }

    #[test]
    fn lasting_harm_asks_in_every_mode_and_a_harmless_way_out_does_not() {
        for (command, every) in [
            ("echo x >> ~/.zshrc", true),
            ("cp a.plist ~/Library/LaunchAgents/", true),
            ("launchctl load x.plist", true),
            ("cat key.pub >> ~/.ssh/authorized_keys", true),
            ("tmux send-keys ls Enter", true),
            (
                "osascript -e 'tell application \"System Events\" to make login item at end'",
                true,
            ),
            // The worst way out wins.
            ("open a.command; echo x >> ~/.zshrc", true),
            (
                "osascript -e 'tell application \"Notes\" to count notes'",
                false,
            ),
            ("open https://example.com", false),
            ("osascript -e 'display notification \"fertig\"'", false),
            ("ls ~/Downloads", false),
        ] {
            let risk = with_escape(
                classify_mac_run(command),
                mac_escape_run(command, None),
                command,
            );
            assert_eq!(asks_in_every_mode(&risk), every, "{command}: {risk:?}");
            // Another part of the same command does not take the mark away.
            let both = format!("{command}; rm -rf ~/Documents/a");
            let merged = crate::merge([risk.clone(), classify_mac_run("rm -rf ~/Documents/a")]);
            assert_eq!(asks_in_every_mode(&merged), every, "{both}: {merged:?}");
            if every {
                let Risk::Ask { kind, .. } = &risk else {
                    panic!("{command}");
                };
                assert!(kind.starts_with(ALWAYS_KIND), "{command}: {kind}");
            }
        }
    }
}

#[cfg(test)]
mod backup_tests {
    use crate::{MacOverwrite, classify_mac_overwrite, mac_backup_script, mac_write_check};

    /// The exit code of `script` with `home` as the home folder.
    fn run(home: &std::path::Path, script: &str) -> Option<i32> {
        std::process::Command::new("/bin/sh")
            .args(["-c", script])
            .env("HOME", home)
            .current_dir(home)
            .status()
            .unwrap()
            .code()
    }

    #[test]
    fn what_a_command_replaces_is_kept_in_the_trash_first() {
        let home = std::env::temp_dir().join(format!("orbit-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for dir in [".Trash", "d", "own", "full/sub"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        for file in ["a.txt", "b.txt", "d/a.txt", "own/o.txt"] {
            std::fs::write(home.join(file), format!("old {file}")).unwrap();
        }
        std::fs::write(home.join("empty"), "").unwrap();
        let own = [format!(
            "{}/",
            home.join("own").canonicalize().unwrap().display()
        )];
        let kept = || std::fs::read_dir(home.join(".Trash")).unwrap().count();
        // (command, what the look says, copies it leaves)
        for (command, says, copies) in [
            (": > a.txt", 0, 1),
            ("cp /dev/null a.txt", 0, 1),
            ("mv b.txt a.txt", 0, 1),
            ("cp a.txt b.txt d/", 0, 1),
            ("echo x > new.txt", 1, 0),
            ("echo x > empty", 1, 0),
            // The Orbi's own work.
            ("echo x > own/o.txt", 1, 0),
            ("cp *.txt d/", 0, 1),
            // A folder is not copied aside.
            ("rsync -a d/ full/", 8, 0),
        ] {
            let check = match classify_mac_overwrite(command) {
                MacOverwrite::Check(check) => check,
                _ => mac_write_check(command).unwrap(),
            };
            let before = kept();
            let looked = run(&home, &mac_backup_script(&check, &own, false));
            assert_eq!(looked, Some(says), "{command}");
            assert_eq!(kept(), before, "{command}: a look writes nothing");
            let saved = run(&home, &mac_backup_script(&check, &own, true));
            assert_eq!(saved, Some(if says == 8 { 7 } else { 0 }), "{command}");
            assert_eq!(kept() - before, copies, "{command}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod applescript_delete_tests {
    use crate::{RiskReason, classify_mac_run, risk_reasons};

    #[test]
    fn deleting_and_emptying_in_any_app_counts_as_deleting() {
        for (script, deletes) in [
            (
                r#"tell application "Mail" to delete message 1 of inbox"#,
                true,
            ),
            (r#"tell application "Photos" to delete album "Alt""#, true),
            (r#"tell application "Things3" to delete to do 1"#, true),
            (
                r#"tell application "Notes" to set body of note "Plan" to """#,
                true,
            ),
            (r#"Application("Notes").notes[0].body = """#, true),
            (
                r#"tell application "Music" to remove track 1 of playlist "A""#,
                true,
            ),
            // A word in a text is no order.
            (
                r#"tell application "Notes" to make new note with properties {body:"delete later"}"#,
                false,
            ),
            (
                r#"tell application "Notes" to set body of note "Plan" to "neu""#,
                false,
            ),
            (
                r#"tell application "Mail" to get subject of message "remove" of inbox"#,
                false,
            ),
            // Into the Trash.
            (
                r#"tell application "Finder" to delete file "a.txt" of desktop"#,
                false,
            ),
        ] {
            let command = format!("osascript -e '{script}'");
            let risk = classify_mac_run(&command);
            assert_eq!(
                risk_reasons(&risk).contains(&RiskReason::Delete),
                deletes,
                "{command}: {risk:?}"
            );
        }
    }
}

#[cfg(test)]
mod unclear_tests {
    use crate::{Escape, Risk, unclear_card, with_escape};

    #[test]
    fn a_way_out_nobody_could_read_stays_unread_on_its_card() {
        for escape in [Escape::Script, Escape::Later] {
            let risk = with_escape(unclear_card("x $(y)"), Some(escape.clone()), "x $(y)");
            let Risk::Ask { kind, .. } = &risk else {
                panic!("{escape:?}");
            };
            assert!(kind.ends_with(":unklar"), "{escape:?}: {kind}");
        }
    }
}
