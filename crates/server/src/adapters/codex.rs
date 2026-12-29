//! Codex CLI: `codex exec --json`. Resumes with `codex exec resume <thread id>`.
//! Limitation: Codex fixes its instructions when a session starts, so CORE.md and memory
//! changes reach a resumed session through the files and the turn, not the system prompt. The turn
//! names what changed, the user's own instructions too (`keeps_first_system_prompt`). After Codex
//! compacts, the next request carries the instructions of the current run (*measured* with 0.177.4
//! when it compacts at the start of a turn), so a summarized note is no loss. `exec --json` says
//! nothing about a compaction.
//! Approvals: Codex has Claude-compatible hooks (feature `hooks`); the PreToolUse hook is
//! passed as a session config flag.

use super::{Adapter, AgentEvent, ModelOption, Name, Place, RunInput, quote, short, str_of};
use crate::computer::{Computer, limited_output};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;

#[derive(Default)]
pub struct Codex {
    /// The last failure sent: Codex repeats a final `error` as `turn.failed`.
    failed: Option<String>,
    acted: bool,
    /// This program can run without terminals (`without_terminals`).
    no_terminals: bool,
}

const NO_TERMINALS: &str = "features.unified_exec_tty=false";
/// The programs that were seen to do as `NO_TERMINALS` says, with their file and version.
static ASKED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Whether the Codex this Orbi runs knows `NO_TERMINALS`: with a name it does not know, Codex would
/// not start at all (*measured* with 0.180.0). Its own list says so, without a sign-in. Asked where
/// the run will be, and again only when the file there is another one; "no" and no answer are never
/// kept.
fn without_terminals(pc: &Computer, bot_id: &str) -> bool {
    let known: Vec<String> = {
        let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        asked.iter().map(|id| quote(id)).collect()
    };
    // npm gives every version the same date: its `package.json` tells them apart.
    let script = format!(
        "p=$(command -v codex) || exit 1; p=$(readlink -f \"$p\") || exit 1; \
         id=\"$(ls -lLi \"$p\") $(cat \"${{p%/*}}/../package.json\" 2>/dev/null | cksum)\"; printf '%s\\n' \"$id\"; \
         for k in {}; do [ \"$k\" = \"$id\" ] && exit 0; done; exec \"$p\" -c {NO_TERMINALS} features list",
        known.join(" ")
    );
    let command = pc.command("sh", &["-c".into(), script], &[], Some(bot_id));
    let said = match limited_output(command) {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => return false,
    };
    let Some((id, list)) = said.split_once('\n') else {
        return false;
    };
    if known.contains(&quote(id)) {
        return true;
    }
    // `name  stage  value`: a removed one is only still taken and changes nothing.
    let works = list.lines().any(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.first() == Some(&"unified_exec_tty")
            && words.last() == Some(&"false")
            && !words.contains(&"removed")
    });
    if works {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        asked.insert(id.into());
    }
    works
}

/// `rollout-<time>-<thread id>.jsonl` in a folder per day; older ones are packed.
const SESSIONS: &[Place] = &[
    Place {
        folder: &[".codex", "sessions", "*", "*", "*"],
        name: Name::Between("rollout-", ".jsonl"),
    },
    Place {
        folder: &[".codex", "sessions", "*", "*", "*"],
        name: Name::Between("rollout-", ".jsonl.zst"),
    },
    Place {
        folder: &[".codex", "archived_sessions"],
        name: Name::Between("rollout-", ".jsonl"),
    },
    Place {
        folder: &[".codex", "archived_sessions"],
        name: Name::Between("rollout-", ".jsonl.zst"),
    },
];

impl Adapter for Codex {
    fn bin(&self) -> &'static str {
        "codex"
    }

    fn sessions(&self) -> &'static [Place] {
        SESSIONS
    }

    fn keeps_first_system_prompt(&self) -> bool {
        true
    }

    /// The usage of `turn.completed` counts the whole thread (0.177.4).
    fn running_totals(&self) -> super::RunningTotals {
        super::RunningTotals {
            tokens: true,
            cost: false,
        }
    }

    fn prepare(&mut self, _input: &RunInput, pc: &Computer, bot_id: &str) -> Result<(), String> {
        self.no_terminals = without_terminals(pc, bot_id);
        Ok(())
    }

    fn args(&mut self, input: &RunInput, out: &mut Vec<AgentEvent>) -> Vec<String> {
        let mut a: Vec<String> = vec!["exec".into()];
        if input.session_id.is_some() {
            a.push("resume".into());
        }
        a.extend(
            [
                "--json",
                "--skip-git-repo-check",
                "--dangerously-bypass-approvals-and-sandbox",
                "-c",
            ]
            .map(String::from),
        );
        a.push(format!(
            "developer_instructions={}",
            Value::String(input.system.clone())
        ));
        // *Measured* with the real 0.180.0 and an invented model: the hook is asked before every command
        // and patch, also inside code mode, and its "no" holds. If a version ignores it, the user is
        // told so (`acted`, `WARNS_ONLY`).
        let (hook, timeout) = (super::closed(&input.hook.0), input.hook.1);
        a.extend([
            "-c".into(),
            format!(
                "hooks.PreToolUse=[{{hooks=[{{type=\"command\",command={},timeout={timeout}}}]}}]",
                Value::String(hook)
            ),
            "--dangerously-bypass-hook-trust".into(),
        ]);
        // Into a terminal Codex types with `write_stdin`, and no hook hears of that: the check saw
        // only `/bin/sh`. Without a terminal nothing can be typed. Where that cannot be had, the user
        // hears that approvals have a hole, as in `WARNS_ONLY`.
        if self.no_terminals {
            a.extend(["-c".into(), NO_TERMINALS.into()]);
        } else {
            out.push(AgentEvent::Unchecked);
        }
        if let Some(m) = &input.model {
            a.extend(["-m".into(), m.clone()]);
        }
        if let Some(e) = &input.effort {
            a.extend([
                "-c".into(),
                format!("model_reasoning_effort={}", Value::String(e.clone())),
            ]);
        }
        if input.on_mac {
            // A login shell of macOS puts the system's folders first in `PATH`. There git and python3
            // are stand-ins that ask Xcode, which cannot work in the sandbox and takes many seconds.
            a.extend(["-c".into(), "allow_login_shell=false".into()]);
        }
        if input.fast {
            // Codex's `/fast` sets this service tier.
            a.extend(["-c".into(), "service_tier=\"fast\"".into()]);
        }
        a.push("--".into());
        if let Some(id) = &input.session_id {
            a.push(id.clone());
        }
        a.push(input.prompt.clone());
        a
    }

    fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
        let item = &e["item"];
        let kind = str_of(item, "type");
        self.acted |= str_of(e, "type") == "item.completed"
            && kind == "command_execution"
            && str_of(item, "status") == "completed";
        match str_of(e, "type") {
            "thread.started" => out.push(AgentEvent::Session(str_of(e, "thread_id").into())),
            "item.completed"
                if kind == "agent_message" && !str_of(item, "text").trim().is_empty() =>
            {
                out.push(AgentEvent::Text(str_of(item, "text").into()))
            }
            "item.started" if kind == "command_execution" => out.push(AgentEvent::Tool {
                name: "shell".into(),
                detail: unwrap(str_of(item, "command")),
            }),
            // Only the wrapper of Codex's code mode: what it runs comes as an item of its own.
            "item.started"
                if kind == "tool_call" && matches!(str_of(item, "tool"), "exec" | "wait") => {}
            "item.started" if !kind.is_empty() && kind != "reasoning" => {
                let detail = match (item["server"].as_str(), item["tool"].as_str()) {
                    (Some(s), Some(t)) => format!("{s}.{t}"),
                    _ => str_of(item, "query").into(),
                };
                out.push(AgentEvent::Tool {
                    name: kind.into(),
                    detail,
                })
            }
            "turn.completed" => out.push(AgentEvent::Usage {
                input: e["usage"]["input_tokens"].as_i64(),
                output: e["usage"]["output_tokens"].as_i64(),
                cost: None,
            }),
            "turn.failed" | "error" => {
                let msg = e["error"]["message"]
                    .as_str()
                    .or(e["message"].as_str())
                    .unwrap_or("Codex failed");
                // A stream error Codex retries itself ("Reconnecting... 2/5 (…429…)") is no
                // failure of the run; when the retries run out a real `error` follows.
                if str_of(e, "type") == "error" && msg.starts_with("Reconnecting...") {
                    return;
                }
                if self.failed.as_deref() != Some(msg) {
                    self.failed = Some(msg.into());
                    out.push(super::failure(msg))
                }
            }
            _ => {}
        }
    }

    fn acted(&self) -> bool {
        self.acted
    }

    /// From `codex debug models`: the models this login can use, and their efforts.
    fn fast(&self) -> bool {
        true
    }

    /// A read-only sandbox, the shell, apps, plugins, browser and web search off, no user config
    /// or rules, nothing saved. Flags checked against `codex exec` 0.177 in a live run.
    fn oneshot_args(&self, model: &str, effort: Option<&str>, prompt: &str) -> Option<Vec<String>> {
        let mut a: Vec<String> = [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            // Without it `apply_patch`, which no setting takes away, writes files (*measured* with 0.180.0).
            // It also works in OrbitBot's own sandbox on a Mac: no command runs, so Codex starts none inside.
            "--sandbox",
            "read-only",
        ]
        .map(String::from)
        .into();
        for off in [
            "features.shell_tool=false",
            "features.unified_exec=false",
            "features.apps=false",
            "features.plugins=false",
            "features.browser_use=false",
            "web_search=\"disabled\"",
            "approval_policy=\"never\"",
        ] {
            a.extend(["-c".into(), off.into()]);
        }
        if let Some(effort) = effort {
            a.extend([
                "-c".into(),
                format!("model_reasoning_effort={}", Value::String(effort.into())),
            ]);
        }
        a.extend(["-m".into(), model.into(), "--".into(), prompt.into()]);
        Some(a)
    }

    fn models(
        &self,
        pc: &Computer,
        home: Option<&std::path::Path>,
    ) -> Result<Vec<ModelOption>, String> {
        let v: Value = serde_json::from_str(&pc.output("codex", &["debug", "models"], home)?)
            .map_err(|e| format!("Couldn't read the Codex model list: {e}"))?;
        Ok(v["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| str_of(m, "visibility") == "list")
            .map(|m| ModelOption {
                id: str_of(m, "slug").into(),
                label: m["display_name"]
                    .as_str()
                    .unwrap_or(str_of(m, "slug"))
                    .into(),
                efforts: m["supported_reasoning_levels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l["effort"].as_str().map(String::from))
                    .collect(),
                aliases: vec![],
            })
            .collect())
    }
}

/// "/bin/bash -lc 'echo hi'" -> "echo hi"
fn unwrap(cmd: &str) -> String {
    let inner = cmd
        .split_once(" -lc '")
        .or_else(|| cmd.split_once(" -c '"))
        .and_then(|(_, rest)| rest.strip_suffix('\''))
        .unwrap_or(cmd);
    short(inner)
}

#[cfg(test)]
mod tests {
    use super::super::{feed, input};
    use super::*;

    #[test]
    fn resume_puts_thread_id_before_prompt() {
        let mut i = input();
        i.session_id = Some("t9".into());
        let a = Codex::default().args(&i, &mut vec![]);
        assert_eq!(a[..2], ["exec".to_string(), "resume".into()]);
        assert_eq!(
            a[a.len() - 3..],
            ["--".to_string(), "t9".into(), "@hi".into()]
        );
        assert!(a.iter().any(|x| x.starts_with("hooks.PreToolUse=")
            && x.contains(r#"command="/bin/botctl check-tool || exit 2""#)));
    }

    /// Each kind of Codex by its answer to `-c features.unified_exec_tty=false features list`.
    #[test]
    fn terminals_are_off_where_codex_knows_how_else_the_user_is_told() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::runner::test_dir();
        let bin = dir.join("codex");
        let root = dir.display().to_string();
        let pc = Computer::parse("local", root, dir.clone(), 0).unwrap();
        let calls = dir.join("calls");
        let put = |answer: &str| {
            let text = format!(
                "#!/bin/sh\n[ \"$*\" = '-c {NO_TERMINALS} features list' ] || exit 9\necho x >> {}\n{answer}\n",
                quote(&calls.display().to_string())
            );
            std::fs::write(&bin, text).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let run = || {
            let (mut codex, mut out) = (Codex::default(), vec![]);
            codex.prepare(&input(), &pc, "b1").unwrap();
            let args = codex.args(&input(), &mut out);
            let off = args.windows(2).any(|w| w == ["-c", NO_TERMINALS]);
            (off, out == [AgentEvent::Unchecked])
        };
        let count = || std::fs::read_to_string(&calls).unwrap().lines().count();
        let (safe, told) = ((true, false), (false, true));

        // An old one, word for word as 0.180.0 speaks of a name it does not know.
        put(
            "echo 'Error: unknown configuration field `features.unified_exec_tty` for -c/--config.' >&2; exit 1",
        );
        assert_eq!(run(), told, "not known");
        put("echo 'shell_tool  stable  true'");
        assert_eq!(run(), told, "not in the list");
        put("echo 'unified_exec_tty  removed  false'");
        assert_eq!(run(), told, "taken, but without effect");
        put("exec sleep 60");
        assert_eq!(run(), told, "no answer");
        // Updated: asked again, once.
        put("echo 'shell_tool  stable  true'; echo 'unified_exec_tty   stable   false'");
        let before = count();
        assert_eq!(run(), safe, "known");
        assert_eq!(run(), safe);
        assert_eq!(count(), before + 1, "the answer is kept");
        // Another file is another program.
        put("exit 1");
        assert_eq!(run(), told, "no more");
        std::fs::remove_file(&bin).unwrap();
    }

    #[test]
    fn a_oneshot_writes_nothing_also_on_a_mac() {
        let mut a = Codex::default()
            .oneshot_args("gpt-x", None, "--sandbox")
            .unwrap();
        Codex::default().oneshot_on_mac(&mut a, &[]);
        assert!(a.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        assert!(!a.iter().any(|x| x.starts_with("--dangerously-bypass")));
        // The tools stay off, and a prompt that looks like the option stays a prompt.
        assert!(a.contains(&"features.shell_tool=false".to_string()));
        assert_eq!(a[a.len() - 2..], ["--", "--sandbox"]);
    }

    #[test]
    fn on_a_mac_no_login_shell_changes_the_path() {
        let off = "allow_login_shell=false".to_string();
        let mut i = input();
        assert!(!Codex::default().args(&i, &mut vec![]).contains(&off));
        i.on_mac = true;
        assert!(Codex::default().args(&i, &mut vec![]).contains(&off));
    }

    #[test]
    fn fast_mode_sets_the_service_tier() {
        let mut i = input();
        assert!(
            !Codex::default()
                .args(&i, &mut vec![])
                .contains(&"service_tier=\"fast\"".to_string())
        );
        i.fast = true;
        let a = Codex::default().args(&i, &mut vec![]);
        assert!(a.windows(2).any(|w| w == ["-c", "service_tier=\"fast\""]));
    }

    #[test]
    fn parses_json_lines() {
        let events = feed(
            &mut Codex::default(),
            r#"
{"type":"thread.started","thread_id":"t1"}
{"type":"item.started","item":{"type":"reasoning"}}
{"type":"item.started","item":{"type":"tool_call","tool":"exec"}}
{"type":"item.started","item":{"type":"command_execution","command":"/bin/bash -lc 'ls -la'"}}
{"type":"item.completed","item":{"type":"agent_message","text":"Fertig."}}
{"type":"turn.completed","usage":{"input_tokens":7,"cached_input_tokens":0,"output_tokens":2}}
{"type":"turn.failed","error":{"message":"quota"}}
"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("t1".into()),
                AgentEvent::Tool {
                    name: "shell".into(),
                    detail: "ls -la".into()
                },
                AgentEvent::Text("Fertig.".into()),
                AgentEvent::Usage {
                    input: Some(7),
                    output: Some(2),
                    cost: None
                },
                AgentEvent::Limit { retry_at: None },
            ]
        );
    }

    #[test]
    fn a_reconnect_codex_retries_is_no_failure_and_a_failure_counts_once() {
        // `codex exec --json` reports every retried stream error as an `error` line (0.180:
        // `StreamError` -> `ErrorNotification { will_retry: true }` -> `ThreadEvent::Error`).
        let events = feed(
            &mut Codex::default(),
            r#"
{"type":"thread.started","thread_id":"t1"}
{"type":"turn.started"}
{"type":"error","message":"Reconnecting... 1/5 (stream disconnected before completion: 429 Too Many Requests)"}
{"type":"error","message":"Reconnecting... waiting for network (error sending request)"}
{"type":"item.completed","item":{"type":"agent_message","text":"Fertig."}}
{"type":"turn.completed","usage":{"input_tokens":7,"output_tokens":2}}
"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("t1".into()),
                AgentEvent::Text("Fertig.".into()),
                AgentEvent::Usage {
                    input: Some(7),
                    output: Some(2),
                    cost: None
                },
            ]
        );
        // A final error comes as `error` and again as `turn.failed`: one failure.
        let events = feed(
            &mut Codex::default(),
            r#"
{"type":"error","message":"stream disconnected before completion: boom"}
{"type":"turn.failed","error":{"message":"stream disconnected before completion: boom"}}
"#,
        );
        assert_eq!(
            events,
            [AgentEvent::Error(
                "stream disconnected before completion: boom".into()
            )]
        );
    }
}
