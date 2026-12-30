//! The words each command takes, checked in one place before it runs. A switch `botctl` does not
//! know and a word too many are errors: silently dropped, an Orbi believes it was done. The
//! switches are also moved behind the other words, so a command finds its id, name or number at
//! the same place wherever the switch was written.
//!
//! `ask`, `plan`, `step`, `finish`, `mac` check their own words; `browser` and `screen` hand them
//! to another program.

/// Command words, how many other words may follow, switches with a value, switches without.
struct Shape {
    command: usize,
    words: usize,
    values: &'static [&'static str],
    switches: &'static [&'static str],
}

/// Any number of words, or the command checks the number itself and says what is missing.
const ANY: usize = usize::MAX;

fn shape(first: &[&str]) -> Option<Shape> {
    let shape = |command, words, values, switches| {
        Some(Shape {
            command,
            words,
            values,
            switches,
        })
    };
    match first {
        ["bots" | "skills" | "delegations", ..] => shape(1, 0, &[], &[]),
        ["app", "guide"] => shape(2, ANY, &[], &[]),
        ["app", ..] => shape(1, 3, &[], &[]),
        ["orbi", "add"] => shape(2, 2, &["--harness", "--model", "--effort"], &[]),
        ["orbi", "update"] => shape(
            2,
            1,
            &[
                "--version",
                "--name",
                "--job",
                "--harness",
                "--model",
                "--effort",
            ],
            &[],
        ),
        ["orbi", "remove"] => shape(2, 1, &["--version"], &[]),
        ["skill", "draft"] => shape(2, 0, &["--json"], &[]),
        ["skill", ..] => shape(1, 1, &[], &[]),
        ["teach", ..] => shape(1, ANY, &[], &[]),
        ["memory", "prompt"] | ["onepassword", "connect"] => shape(2, 0, &[], &[]),
        ["memory", "import"] => shape(2, 1, &[], &[]),
        ["brain", "search"] => shape(2, ANY, &[], &[]),
        ["brain", "read"] => shape(2, 1, &["--heading"], &[]),
        ["brain", "write"] => shape(2, 1, &["--mode", "--text"], &[]),
        ["history", "forget"] => shape(2, ANY, &[], &[]),
        ["history", ..] => shape(
            1,
            0,
            &["--search", "--before", "--limit", "--chat", "--orbi"],
            &[],
        ),
        ["find", "show"] => shape(2, ANY, &[], &[]),
        ["find", ..] => shape(1, ANY, &["--limit"], &[]),
        ["log", ..] => shape(1, 0, &["--limit"], &[]),
        ["task", "note"] => shape(2, 0, &["--goal", "--done", "--next"], &["--clear"]),
        ["plugin", "list"] | ["secret", "list"] => shape(2, 0, &[], &[]),
        ["plugin", "search" | "tools" | "connect"] => shape(2, 1, &[], &[]),
        ["plugin", "run"] => shape(2, 1, &["--json", "--account"], &[]),
        ["secret", "run"] => shape(2, 1, &["--env"], &[]),
        ["secret", "totp"] => shape(2, 1, &[], &[]),
        ["browser", "login"] => shape(2, 1, &["--url", "--field"], &[]),
        ["routines", ..] => shape(1, 0, &[], &["--all"]),
        ["routine", "list"] => shape(2, 0, &[], &["--all"]),
        ["routine", "add"] => shape(
            2,
            ANY,
            &[
                "--at",
                "--model",
                "--program",
                "--effort",
                "--check-file",
                "--then",
            ],
            &["--no-catch-up", "--only-news", "--always", "--if-needed"],
        ),
        ["routine", "runs" | "check" | "remove"] => shape(2, 1, &[], &[]),
        ["routine", "update"] => shape(
            2,
            1,
            &[
                "--name",
                "--cron",
                "--at",
                "--instruction",
                "--model",
                "--program",
                "--effort",
                "--check-file",
                "--then",
            ],
            &[
                "--pause",
                "--resume",
                "--no-catch-up",
                "--only-news",
                "--always",
                "--if-needed",
                "--no-check",
                "--no-then",
            ],
        ),
        ["say", ..] => shape(
            1,
            ANY,
            &["--file", "--next"],
            &["--final", "--show", "--here", "--new-topic"],
        ),
        ["show", ..] => shape(
            1,
            ANY,
            &["--text", "--text-after", "--file", "--next"],
            &["--replace", "--new-topic"],
        ),
        ["weather", ..] => shape(1, ANY, &["--days", "--day"], &[]),
        ["place", "search"] => shape(2, ANY, &["--limit"], &[]),
        ["draft" | "send", ..] => shape(
            1,
            ANY,
            &[
                "--channel",
                "--subject",
                "--tool",
                "--account",
                "--reply-to",
                "--to",
                "--file",
            ],
            &[],
        ),
        ["question" | "handoff", ..] => shape(1, ANY, &[], &[]),
        // The command words of `approve --all` are `approve --all`.
        ["approve", "--all"] => shape(2, ANY, &[], &[]),
        ["approve", ..] => shape(1, ANY, &["--reason", "--said"], &["--all"]),
        ["cart", "list" | "show"] | ["order" | "watch", "list"] => shape(2, 0, &[], &[]),
        ["cart", "add"] => shape(
            2,
            0,
            &[
                "--url",
                "--name",
                "--price",
                "--qty",
                "--variant",
                "--shop",
                "--image",
                "--currency",
            ],
            &[],
        ),
        ["cart", "remove"] | ["order", "show"] => shape(2, 1, &[], &[]),
        ["cart", "qty"] => shape(2, 2, &[], &[]),
        ["order", "create"] => shape(2, 0, &["--json", "--text"], &[]),
        ["order", "status"] => shape(2, 2, &["--number", "--tracking", "--note", "--total"], &[]),
        ["parcel", "add"] => shape(2, 2, &["--order"], &[]),
        ["watch", "add"] => shape(
            2,
            0,
            &["--url", "--name", "--variant", "--instruction", "--below"],
            &["--available"],
        ),
        ["grant", "request"] => shape(
            2,
            0,
            &[
                "--routine",
                "--origin",
                "--payment",
                "--address",
                "--what",
                "--currency",
                "--per-order",
                "--per-month",
                "--days",
            ],
            &[],
        ),
        _ => None,
    }
}

/// Checks the words of `args` and puts them in order: command words, other words, switches, and
/// whatever follows `--`. `unknown` is the message for a command with a word too many.
pub fn arrange(
    args: &mut Vec<String>,
    unknown: impl Fn(&[String]) -> String,
) -> Result<(), String> {
    let first: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    let Some(shape) = shape(&first) else {
        return Ok(());
    };
    let head = shape.command.min(args.len());
    let mut words = Vec::new();
    let mut flags = Vec::new();
    let mut rest = Vec::new();
    let mut iter = args[head..].iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(iter.by_ref().cloned());
        } else if shape.values.contains(&arg.as_str()) {
            let value = iter.next().ok_or(format!("{arg} needs a value"))?;
            flags.extend([arg.clone(), value.clone()]);
        } else if shape.switches.contains(&arg.as_str()) {
            flags.push(arg.clone());
        } else if arg.starts_with("--") && !arg.contains(char::is_whitespace) {
            // A text may begin with dashes, a switch is one word.
            return Err(format!(
                "Unknown option {arg}: botctl {} does not know it, nothing was done. See `botctl help`.",
                args[..head].join(" ")
            ));
        } else {
            words.push(arg.clone());
        }
    }
    if words.len() > shape.words {
        return Err(unknown(args));
    }
    args.truncate(head);
    args.extend(words);
    args.extend(flags);
    args.extend(rest);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arranged(line: &[&str]) -> Result<Vec<String>, String> {
        let mut args = line.iter().map(|w| w.to_string()).collect();
        arrange(&mut args, |_| "too many".into())?;
        Ok(args)
    }

    #[test]
    fn switches_move_behind_the_words() {
        assert_eq!(
            arranged(&["orbi", "update", "--version", "3", "o1"]).unwrap(),
            ["orbi", "update", "o1", "--version", "3"]
        );
        assert_eq!(
            arranged(&["secret", "run", "--env", "V", "n", "--", "x", "--y"]).unwrap(),
            ["secret", "run", "n", "--env", "V", "--", "x", "--y"]
        );
    }

    #[test]
    fn a_text_may_start_with_dashes() {
        assert_eq!(
            arranged(&["say", "-- und das war's"]).unwrap(),
            ["say", "-- und das war's"]
        );
        assert!(arranged(&["say", "--finall"]).is_err());
    }

    #[test]
    fn commands_with_their_own_check_stay() {
        for line in [
            &["ask", "--new", "B", "t"][..],
            &["browser", "open", "--headed", "u"],
            &["mac", "run", "ls", "--why", "w"],
        ] {
            assert_eq!(arranged(line).unwrap(), line);
        }
    }
}
