//! What an Orbi may do in a check-in (ADR 40): a positive list of tools and commands that only look.
//! Everything else counts as an action, also what the small shell reader below does not know. It is
//! no classifier of risks (`classify_tool` is): a harmless command may be refused, an action never
//! passes for a look.

use crate::{bash, shell_command, tool_only_reads};
use serde_json::Value;

/// Tools of the programs that read, search or only order the program's own work.
const TOOLS: &[&str] = &[
    "Read",
    "read",
    "read_file",
    "view_file",
    "view_image",
    "NotebookRead",
    "Glob",
    "glob",
    "Grep",
    "grep",
    "grep_search",
    "find_by_name",
    "LS",
    "list_dir",
    "codebase_search",
    "WebFetch",
    "web_fetch",
    "read_url_content",
    "WebSearch",
    "web_search",
    "search_web",
    "TodoWrite",
    "todo_write",
    "update_plan",
    "ToolSearch",
    "Skill",
    "Task",
    "Agent",
    "BashOutput",
    "TaskOutput",
    "KillShell",
    "TaskStop",
    "ListMcpResourcesTool",
    "ReadMcpResourceTool",
];

/// Programs that only write to their output.
const COMMANDS: &[&str] = &[
    "cat", "ls", "head", "tail", "grep", "egrep", "fgrep", "wc", "cut", "tr", "nl", "tac", "echo",
    "pwd", "true", "false", "test", "[", "jq", "stat", "du", "df", "basename", "dirname",
    "realpath", "readlink", "sleep", "uname", "whoami", "id", "which", "diff", "cmp", "cd",
];

/// The words of `botctl` that go to the server, which decides again (`nudge::may`). `mac`,
/// `screen`, `browser`, `product` and `secret` do something on a computer themselves.
const BOTCTL: &[&str] = &[
    "bots",
    "app",
    "ask",
    "delegations",
    "say",
    "show",
    "weather",
    "place",
    "question",
    "skills",
    "skill",
    "brain",
    "cart",
    "order",
    "history",
    "log",
    "task",
    "plan",
    "plugin",
    "routine",
    "help",
    "--help",
];

/// Whether this call of a program's tool only looks. `botctl`: its path on this computer.
pub fn tool_only_looks(tool: &str, input: &Value, botctl: &str) -> bool {
    match tool {
        "Bash" | "bash" | "shell" | "local_shell" | "exec_command" | "run_command"
        | "run_terminal_cmd" => shell_command(input).is_some_and(|command| {
            command.len() <= bash::MAX_INPUT && only_looks(&command, botctl)
        }),
        _ if tool.starts_with("mcp__") || tool.starts_with("connector:") => {
            tool_only_reads(tool.rsplit(':').next().unwrap_or(tool))
        }
        _ => TOOLS.contains(&tool),
    }
}

fn only_looks(command: &str, botctl: &str) -> bool {
    let mut reader = Reader {
        text: command.chars().collect(),
        at: 0,
        heredocs: Vec::new(),
        botctl,
        depth: 0,
    };
    reader.list(false).is_some()
}

/// A word of a command. `plain`: nothing in it is filled in by the shell.
#[derive(Default)]
struct Word {
    text: String,
    plain: bool,
    /// A command gives a part of it: it may be an option.
    filled: bool,
}

/// Reads the plain part of the shell language. `None` anywhere: more than a look, or not understood.
struct Reader<'a> {
    text: Vec<char>,
    at: usize,
    /// The end words of here-documents whose text starts on the next line.
    heredocs: Vec<String>,
    botctl: &'a str,
    depth: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn take(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        self.at += usize::from(found);
        found
    }

    fn takes(&mut self, wanted: &str) -> bool {
        let wanted: Vec<char> = wanted.chars().collect();
        let found = self.text[self.at..].starts_with(&wanted);
        self.at += if found { wanted.len() } else { 0 };
        found
    }

    fn blanks(&mut self) {
        while self.take(' ') || self.take('\t') || self.takes("\\\n") {}
    }

    /// Commands up to the end of the text, or with `inner` up to the `)` of a `$(…)`.
    fn list(&mut self, inner: bool) -> Option<()> {
        self.depth += 1;
        if self.depth > 8 {
            return None;
        }
        loop {
            self.command()?;
            match self.peek() {
                None if !inner && self.heredocs.is_empty() => break,
                Some(')') if inner && self.heredocs.is_empty() => {
                    self.at += 1;
                    break;
                }
                Some('\n') => {
                    self.at += 1;
                    self.skip_heredocs()?;
                }
                Some(';') => self.at += 1,
                Some('|') => {
                    self.at += 1;
                    self.take('|');
                }
                // One `&` sends a command to the background.
                Some('&') if self.takes("&&") => {}
                _ => return None,
            }
        }
        self.depth -= 1;
        Some(())
    }

    fn command(&mut self) -> Option<()> {
        let mut words = Vec::new();
        loop {
            self.blanks();
            match self.peek() {
                None | Some('\n' | ';' | '|' | ')') => break,
                Some('&') if !self.takes("&>/dev/null") => break,
                Some('&') => self.ends()?,
                Some('#') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                Some('<' | '>') => self.redirect()?,
                Some('0'..='9') if matches!(self.text.get(self.at + 1), Some('<' | '>')) => {
                    self.at += 1;
                    self.redirect()?;
                }
                _ => words.push(self.word()?),
            }
        }
        words
            .split_first()
            .is_none_or(|(name, rest)| self.allowed(name, rest))
            .then_some(())
    }

    /// Reading a file, a here-document, `2>&1` and writing to nowhere.
    fn redirect(&mut self) -> Option<()> {
        if self.takes("<<") {
            if !matches!(self.peek(), Some('\'' | '"')) {
                return None; // the shell fills in what stands in it
            }
            let word = self.word()?;
            let fits = word.plain && !word.text.is_empty() && !word.text.contains('\n');
            self.heredocs.push(word.text);
            return fits.then_some(());
        }
        if self.take('<') {
            self.blanks();
            return self.word().filter(|word| !word.text.is_empty()).map(|_| ());
        }
        self.at += 1;
        if self.take('&') {
            // `>&2` copies, `>&2foo` writes the file "2foo".
            let digit = self.peek().is_some_and(|c| c.is_ascii_digit());
            self.at += 1;
            return digit.then(|| self.ends()).flatten();
        }
        self.take('>');
        self.blanks();
        let word = self.word()?;
        (word.plain && word.text == "/dev/null").then_some(())
    }

    /// Whether a word ends here.
    fn ends(&self) -> Option<()> {
        self.peek()
            .is_none_or(|c| " \t\n;|)".contains(c))
            .then_some(())
    }

    /// The text of the here-documents, which only its exact end word ends.
    fn skip_heredocs(&mut self) -> Option<()> {
        for end in std::mem::take(&mut self.heredocs) {
            loop {
                let line: String = self.text[self.at..]
                    .iter()
                    .take_while(|c| **c != '\n')
                    .collect();
                self.at += line.chars().count();
                if line == end {
                    // The line break after it ends the command, as `list` reads it.
                    break;
                }
                // `EOF)` ends it for some shells and not for others.
                if line.trim_start().starts_with(&end) || !self.take('\n') {
                    return None;
                }
            }
        }
        Some(())
    }

    fn word(&mut self) -> Option<Word> {
        let mut word = Word {
            plain: true,
            ..Default::default()
        };
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' | ';' | '|' | '&' | ')' | '<' | '>' => break,
                // Braces make several words of one, also options.
                '(' | '`' | '{' | '\r' | '\0' => return None,
                '\'' => {
                    self.at += 1;
                    while !self.take('\'') {
                        word.text.push(self.peek()?);
                        self.at += 1;
                    }
                }
                '"' => {
                    self.at += 1;
                    while !self.take('"') {
                        match self.peek()? {
                            '`' => return None,
                            '$' => self.dollar(&mut word)?,
                            '\\' => {
                                self.at += 1;
                                word.text.push(self.peek()?);
                                self.at += 1;
                            }
                            c => {
                                word.text.push(c);
                                self.at += 1;
                            }
                        }
                    }
                }
                '\\' => {
                    self.at += 1;
                    let next = self.peek()?;
                    self.at += 1;
                    if next != '\n' {
                        word.text.push(next);
                    }
                }
                '$' if matches!(self.text.get(self.at + 1), Some('\'' | '"')) => return None,
                '$' => self.dollar(&mut word)?,
                c => {
                    word.text.push(c);
                    self.at += 1;
                }
            }
        }
        Some(word)
    }

    /// `$NAME`, `$?` and `$(…)`; a lone `$` is itself.
    fn dollar(&mut self, word: &mut Word) -> Option<()> {
        self.at += 1;
        match self.peek() {
            Some('(') => {
                self.at += 1;
                word.plain = false;
                word.filled = true;
                self.list(true)
            }
            // Also `$~NAME`, `$=NAME`, `$^NAME` and `$+NAME` of zsh.
            Some('{' | '[' | '~' | '=' | '^' | '+' | '\\') => None,
            Some(c) if c.is_alphanumeric() || "_?$!#@*-".contains(c) => {
                word.plain = false;
                word.text.push('$');
                self.at += 1;
                while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    self.at += 1;
                }
                while self.takes("\\\n") {}
                // The shell works out an index and runs the commands in it, in quotes or not.
                (self.peek() != Some('[')).then_some(())
            }
            _ => {
                word.text.push('$');
                Some(())
            }
        }
    }

    fn allowed(&self, name: &Word, rest: &[Word]) -> bool {
        let first = rest.first().filter(|word| word.plain);
        let options = |letter: char, long: &str| {
            rest.iter().any(|word| {
                !word.plain && !word.text.starts_with(['+', '/', '.'])
                    || word.text.starts_with(long)
                    || word.text.starts_with('-')
                        && !word.text.starts_with("--")
                        && word.text.contains(letter)
            })
        };
        if !name.plain {
            return false;
        }
        match name.text.as_str() {
            text if text == "botctl" || text == self.botctl => {
                first.is_some_and(|word| BOTCTL.contains(&word.text.as_str()))
            }
            // `date 0101000030` sets the clock too.
            "date" => {
                !options('s', "--set")
                    && !rest
                        .iter()
                        .any(|word| word.text.len() > 7 && word.text.chars().all(clock))
            }
            // `-v NAME`, and zsh a number, work out an index: `test -v 'a[$(…)]'`.
            "test" | "[" => {
                let numbers = ["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];
                let counts = rest
                    .iter()
                    .any(|word| numbers.contains(&word.text.as_str()));
                !rest.iter().any(|word| {
                    word.filled
                        || ["-v", "-R"].contains(&word.text.as_str())
                        || counts && (!word.plain || word.text.contains('['))
                })
            }
            "sort" => {
                !options('o', "--o") && !rest.iter().any(|word| word.text.starts_with("--co"))
            }
            // `printf -v NAME` sets a variable, which may be `PATH`.
            // zsh works out a number for `%d`, `%c` or a width of `*` like an index.
            "printf" => first.is_some_and(|format| {
                let simple = format
                    .text
                    .replace("%%", "")
                    .split('%')
                    .skip(1)
                    .all(|part| {
                        part.trim_start_matches(['-', '.', '0'])
                            .starts_with(['s', 'b'])
                    });
                !format.text.starts_with('-')
                    && (simple
                        || rest[1..].iter().all(|word| {
                            word.plain
                                && word
                                    .text
                                    .chars()
                                    .all(|c| c.is_ascii_digit() || "-.,".contains(c))
                        }))
            }),
            // `sed -n 2,5p FILE` and nothing else: `w` and `e` write and run.
            "sed" => {
                first.is_some_and(|word| word.text == "-n")
                    && rest.get(1).is_some_and(|word| {
                        word.plain
                            && word.text.strip_suffix('p').is_some_and(|lines| {
                                lines
                                    .chars()
                                    .all(|c| c.is_ascii_digit() || ",$".contains(c))
                            })
                    })
                    && !rest[2..]
                        .iter()
                        .any(|word| word.filled || word.text.starts_with('-'))
            }
            text => COMMANDS.contains(&text),
        }
    }
}

/// A character of a point in time for `date`: `MMDDhhmm[[CC]YY][.ss]`.
fn clock(c: char) -> bool {
    c.is_ascii_digit() || c == '.'
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn looks(command: &str) -> bool {
        tool_only_looks("Bash", &json!({ "command": command }), "/opt/bin/botctl")
    }

    #[test]
    fn commands_that_only_look_pass() {
        for command in [
            "ls -la ~/Documents && cat notes.md | head -20",
            "# warum: nur nachsehen\ngrep -rn \"Termin\" . 2>/dev/null; echo $?",
            "botctl routine list",
            "/opt/bin/botctl plugin run GMAIL_FETCH_EMAILS --json '{\"q\":\"$x; rm\"}' 2>&1 | jq -r '.[] | .subject'",
            "botctl say --final \"$(cat <<'EOF'\nMorgen 9 Uhr: Zahnarzt (50 €).\nSoll ich `Taxi` buchen? rm -rf x; ((\nEOF\n)\"",
            "botctl say --final 'Kostet 5 $ > 3 €; ok?'",
            "botctl say \\\n  --final \"Kurz: 100 $\"",
            "date \"+%Y-%m-%d\"; date -d tomorrow +%F",
            "sort -u a.txt | wc -l",
            "sed -n 2,5p notes.md",
            "cat < notes.md",
            "[ -f notes.md ] && echo da; test \"$HOME\" = /root && echo drei; [ $? = 0 ]",
            "[ 3 -gt 2 ]; printf '%s: %s\n' a \"$HOME\"; printf '%03d' 7",
            "grep -E 'a[0-9]{2,3}' notes.md >/dev/null 2>&1; ls &>/dev/null",
            "jq '.[0] | {a, b}' x.json; echo \"{a,b} $HOME $? [1]\"",
        ] {
            assert!(looks(command), "{command}");
        }
        assert!(tool_only_looks(
            "exec_command",
            &json!({ "cmd": ["bash", "-lc", "ls"] }),
            "botctl"
        ));
    }

    #[test]
    fn everything_else_is_an_action() {
        let mut passed = Vec::new();
        for command in [
            "rm x",
            "ls; rm x",
            "ls | xargs rm",
            "ls && (rm x)",
            "ls & rm x",
            "echo hi > notes.md",
            "echo hi >> notes.md",
            "cat a 2> b",
            "echo $(rm x)",
            "echo \"$(rm x)\"",
            "echo `rm x`",
            "echo \"`rm x`\"",
            "cat <(rm x)",
            "echo ${x:-$(rm x)}",
            "echo $((1+1))",
            "\"r\"m x",
            "r\\m x",
            "$CMD x",
            "PATH=/tmp ls",
            "env rm x",
            "bash -c 'rm x'",
            "sh run.sh",
            "./ls",
            "/tmp/ls",
            "if true; then rm x; fi",
            "f() { rm x; }",
            "{ rm x; }",
            "ls\nrm x",
            "cat <<'EOF'\nhi\nEOF\nrm x",
            "cat <<EOF\n$(rm x)\nEOF",
            "echo \"<<'EOF'\"\nrm x\nEOF",
            "echo '<<'EOF'\nrm x\nEOF",
            "botctl say \"$(cat <<'EOF'\nhi\nEOF)\nrm x\nEOF\n)\"",
            "cat <<'EOF'\nhi",
            "date -s 2030-01-01",
            "date $X",
            "sort -uo a a",
            "sort --compress-program=./x a",
            "printf -v PATH /tmp",
            "sed -i s/a/b/ x",
            "sed -n 'w x' a",
            "sed -n 1p -i a",
            "find . -delete",
            "awk 'BEGIN{system(\"rm x\")}'",
            "python3 -c 1",
            "curl -X POST https://x.example",
            "osascript -e 1",
            "open -a Music",
            "shutdown -h now",
            "git push",
            "tee x",
            "botctl",
            "botctl $X",
            "botctl mac run 'ls'",
            "botctl screen click 1 2",
            "botctl browser open x",
            "botctl secret run A --env B -- rm x",
            "botctl send --channel mail x",
            // Braces make options and names.
            "sort {-o,/Users/x/.zshrc} /dev/null",
            "sort {--output=/Users/x/.zshrc,/dev/null}",
            "sort a{,-o}",
            "{rm,-rf,x}",
            // A file that only looks like a descriptor, and the other ways to write one.
            "echo hi >&2foo",
            "echo hi >& 2",
            "echo hi >&foo",
            "echo hi >&\"1\"x",
            "echo hi &>/dev/nullx",
            "echo hi &>/dev/null/../x",
            "echo hi &>>x",
            "echo hi >|x",
            "echo hi >!x",
            "echo hi <>x",
            "echo hi 1<>x",
            "echo hi {fd}>x",
            "cat =(rm x)",
            "cat >(rm x)",
            // The index of a list is worked out, with the commands in it.
            "test -v 'a[$(rm x)]'",
            "[ -v 'a[$(rm x)]' ]",
            "[ -R 'a[$(rm x)]' ]",
            "[ 'a[$(rm x)]' -eq 1 ]",
            "[ $X -eq 1 ]",
            "test \"$(echo 'a[$(rm x)]')\" -gt 0",
            "echo $a['$(rm x)']",
            "echo \"$a['$(rm x)']\"",
            "echo $~a['$(rm x)']",
            "echo \"$+a['$(rm x)']\"",
            "echo $1[1]",
            "echo $a\\\n['$(rm x)']",
            "echo $\\\na['$(rm x)']",
            "echo $ä['$(rm x)']",
            // Words the shell fills in may be options.
            "test $(echo -v) 'a[$(rm x)]'",
            "[ $(echo -v) 'a[1]' ]",
            "sed -n 1p $(echo -i) x",
            "sed -n $(echo 1p) x",
            "sort $(echo -o) x",
            "date $(echo -s) 1",
            "printf $(echo -v) PATH /tmp",
            "sort $a[1]-o x y",
            "printf %d 'a[$(rm x)]'",
            "printf %d \"$(cat x)\"",
            "printf \"$X\" 1",
            "echo $[1+1]",
            "date 0101000030",
            "$'rm' x",
            "echo $'\\x41'",
            "",
            "echo \"open",
        ] {
            if !command.is_empty() && looks(command) {
                passed.push(command);
            }
        }
        assert!(passed.is_empty(), "{passed:#?}");
        let long = format!("echo {}", "x".repeat(bash::MAX_INPUT));
        assert!(!looks(&long));
        assert!(!looks(&"$(".repeat(5000)));
    }

    #[test]
    fn tools_need_a_name_that_reads() {
        let looks = |tool: &str| tool_only_looks(tool, &json!({ "file_path": "/x" }), "botctl");
        for tool in [
            "Read",
            "WebSearch",
            "Task",
            "mcp__kalender__list_events",
            "mcp__gmail__search_mails",
        ] {
            assert!(looks(tool), "{tool}");
        }
        for tool in [
            "Write",
            "Edit",
            "apply_patch",
            "Bash",
            "mac_shell",
            "NewTool",
            "",
            "mcp__kalender__create_event",
            "mcp__todoist__complete_task",
            "mcp__shell__run",
        ] {
            assert!(!looks(tool), "{tool}");
        }
    }
}
