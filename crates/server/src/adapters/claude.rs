//! Claude Code CLI: `claude -p --output-format stream-json`.
//! Resumes with `--resume <session id>`. A resumed session keeps the system prompt it started with
//! (*measured* with 2.1.347 and 2.1.358), so what changed since comes with the turn.
//! That turn may be summarized away later without loss: once Claude Code compacts (by itself, also
//! in the middle of a run, or by `/compact`), the next request carries the system prompt of the
//! current run (*measured* with 2.1.347). Nothing has to be sent again.
//! Approvals: a `PreToolUse` hook (`botctl check-tool`) installed through `--settings`.

use super::{Adapter, AgentEvent, ModelOption, Name, Place, RunInput, describe, new_uuid, str_of};
use crate::computer::Computer;
use serde_json::{Value, json};

/// Names the file with the API key on a server straight on a Mac (ADR 38): every process there can read
/// the environment of the others, but not this file. Claude Code reads the key with `apiKeyHelper`.
pub const KEY_FILE_ENV: &str = "ORBITBOT_CLAUDE_KEY_FILE";

/// With `apiKeyHelper` Claude Code asks for the key again and again after a 401: ten times, for almost
/// five minutes (*measured* with 2.1.352). The file does not change, so a few are enough.
const REFUSED_KEY_TRIES: i64 = 3;

/// From this many tokens on Claude Code sums up the older part of a chat. Left alone, a model with a
/// window of a million waits until that is full: a chat of one day grew to 810,000 tokens, all of it
/// read again with every call and written anew after each longer break (*measured* 2026-12-30).
const COMPACT_WINDOW: u32 = 200_000;

#[derive(Default)]
pub struct Claude {
    id: String,
    saw_turn: bool,
    key_file: bool,
    gave_up: bool,
    /// Calls under way of the tools in `ASKS`.
    calls: std::collections::HashSet<String>,
    acted: bool,
}

/// The tools that have to ask first in every mode of the hook, and always ran when they succeed.
const ASKS: [&str; 6] = [
    "Bash",
    "Monitor",
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
];

impl Claude {
    fn key_helper(&mut self, settings: &mut Value, env: &[(String, String)]) {
        if let Some((_, file)) = env.iter().find(|(name, _)| name == KEY_FILE_ENV) {
            settings["apiKeyHelper"] = json!(format!("/bin/cat {}", crate::computer::quote(file)));
            self.key_file = true;
        }
    }
}

/// The transcript, with a folder of the same name for long tool results and subagents; and what
/// Claude Code keeps per session beside it.
const SESSIONS: &[Place] = &[
    Place {
        folder: &[".claude", "projects", "*"],
        name: Name::With(".jsonl"),
    },
    Place {
        folder: &[".claude", "projects", "*"],
        name: Name::Id,
    },
    Place {
        folder: &[".claude", "file-history"],
        name: Name::Id,
    },
    Place {
        folder: &[".claude", "session-env"],
        name: Name::Id,
    },
    Place {
        folder: &[".claude", "tasks"],
        name: Name::Id,
    },
    Place {
        folder: &[".claude", "debug"],
        name: Name::With(".txt"),
    },
];

impl Adapter for Claude {
    fn bin(&self) -> &'static str {
        "claude"
    }

    fn sessions(&self) -> &'static [Place] {
        SESSIONS
    }

    fn keeps_first_system_prompt(&self) -> bool {
        true
    }

    fn args(&mut self, input: &RunInput, _out: &mut Vec<AgentEvent>) -> Vec<String> {
        self.id = input.session_id.clone().unwrap_or_else(new_uuid);
        let (hook, timeout) = (super::closed(&input.hook.0), input.hook.1);
        // Claude Code's own memory is off: it would carry topics from one chat into all others.
        // No "Co-Authored-By: Claude" in commits the Orbi makes in a repository of the user.
        let mut settings = json!({ "autoMemoryEnabled": false, "autoCompactWindow": COMPACT_WINDOW, "attribution": { "commit": "", "pr": "" }, "disableAllHooks": false, "hooks": { "PreToolUse": [{ "hooks": [{ "type": "command", "command": hook, "timeout": timeout }] }] } });
        if input.fast {
            // Claude Code keeps `/fast` as this setting.
            settings["fastMode"] = json!(true);
        }
        self.key_helper(&mut settings, &input.env);
        let mut a: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--dangerously-skip-permissions",
            "--settings",
            &settings.to_string(),
            "--append-system-prompt",
            &input.system,
        ]
        .map(String::from)
        .into();
        a.extend([
            if input.session_id.is_some() {
                "--resume"
            } else {
                "--session-id"
            }
            .into(),
            self.id.clone(),
        ]);
        // A resumed session keeps the model of its last run (the small one of onboarding, or one
        // the user took back): "no choice" has to be said (*measured* with 2.1.347 and 2.1.358).
        // The effort is not kept.
        match &input.model {
            Some(m) => a.extend(["--model".into(), m.clone()]),
            None if input.session_id.is_some() => {
                a.extend(["--model".into(), "default".into()]);
            }
            None => {}
        }
        if let Some(e) = &input.effort {
            a.extend(["--effort".into(), e.clone()]);
        }
        a.extend(["--".into(), input.prompt.clone()]);
        a
    }

    fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
        match str_of(e, "type") {
            "system"
                if self.key_file
                    && !self.gave_up
                    && str_of(e, "subtype") == "api_retry"
                    && e["error_status"].as_i64() == Some(401)
                    && e["attempt"].as_i64() >= Some(REFUSED_KEY_TRIES) =>
            {
                self.gave_up = true;
                out.push(super::failure(
                    "Failed to authenticate. API Error: 401 the API key was refused",
                ));
            }
            "rate_limit_event" => {
                if let Some(w) = crate::limits::claude_window(&e["rate_limit_info"]) {
                    out.push(AgentEvent::Windows(vec![w]));
                }
            }
            "stream_event" => {
                let ev = &e["event"];
                if str_of(ev, "type") == "content_block_delta"
                    && str_of(&ev["delta"], "type") == "text_delta"
                {
                    out.push(AgentEvent::TextDelta(str_of(&ev["delta"], "text").into()));
                }
            }
            "assistant" => {
                // Save the session only once it really exists.
                if !self.saw_turn {
                    self.saw_turn = true;
                    out.push(AgentEvent::Session(self.id.clone()));
                }
                for c in e["message"]["content"].as_array().into_iter().flatten() {
                    match str_of(c, "type") {
                        // What a helper of its own reports goes to Claude Code, not into the chat.
                        "text" if e["parent_tool_use_id"].is_string() => {}
                        "text" if !str_of(c, "text").trim().is_empty() => {
                            out.push(AgentEvent::Text(str_of(c, "text").into()))
                        }
                        "tool_use" => {
                            if ASKS.contains(&str_of(c, "name")) {
                                self.calls.insert(str_of(c, "id").into());
                            }
                            out.push(AgentEvent::Tool {
                                name: str_of(c, "name").into(),
                                detail: describe(&c["input"]),
                            })
                        }
                        _ => {}
                    }
                }
            }
            "user" => {
                for c in e["message"]["content"].as_array().into_iter().flatten() {
                    self.acted |= str_of(c, "type") == "tool_result"
                        && self.calls.remove(str_of(c, "tool_use_id"))
                        && c["is_error"].as_bool() != Some(true);
                }
            }
            "result" => {
                if e["is_error"].as_bool() == Some(true) {
                    // An `error_during_execution` (e.g. a lost session to resume) has no
                    // `result` text, only `errors`: without them no lost session is noticed.
                    let errors: Vec<&str> = e["errors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .collect();
                    let msg = match e["result"].as_str().filter(|s| !s.trim().is_empty()) {
                        Some(result) => result.to_string(),
                        None if !errors.is_empty() => errors.join("\n"),
                        None => "Claude Code failed".into(),
                    };
                    out.push(super::failure(msg));
                }
                let u = &e["usage"];
                out.push(AgentEvent::Usage {
                    // Cached prompt tokens are reported separately from input_tokens.
                    input: u["input_tokens"].as_i64().map(|i| {
                        i + u["cache_creation_input_tokens"].as_i64().unwrap_or(0)
                            + u["cache_read_input_tokens"].as_i64().unwrap_or(0)
                    }),
                    output: u["output_tokens"].as_i64(),
                    cost: e["total_cost_usd"].as_f64(),
                });
            }
            _ => {}
        }
    }

    /// `total_cost_usd` goes on counting with `--resume`, the tokens do not (2.1.347).
    fn running_totals(&self) -> super::RunningTotals {
        super::RunningTotals {
            tokens: false,
            cost: true,
        }
    }

    /// Claude Code has no command to list models, so this is the current lineup.
    fn fast(&self) -> bool {
        true
    }

    /// No built-in tools, no MCP servers, no settings files (and so no hooks), no skills,
    /// nothing saved. Flags checked against Claude Code 2.1.347 (`init` lists no tools).
    fn oneshot_args(&self, model: &str, effort: Option<&str>, prompt: &str) -> Option<Vec<String>> {
        let settings = json!({ "autoMemoryEnabled": false }).to_string();
        let mut a: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--strict-mcp-config",
            "--setting-sources",
            "",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--settings",
            &settings,
            "--model",
            model,
        ]
        .map(String::from)
        .into();
        if let Some(effort) = effort {
            a.extend(["--effort".into(), effort.into()]);
        }
        a.extend(["--".into(), prompt.into()]);
        Some(a)
    }

    fn gave_up(&self) -> bool {
        self.gave_up
    }

    fn acted(&self) -> bool {
        self.acted
    }

    fn oneshot_on_mac(&mut self, args: &mut Vec<String>, env: &[(String, String)]) {
        let settings = args.iter().position(|a| a == "--settings");
        if let Some(text) = settings.and_then(|at| args.get_mut(at + 1))
            && let Ok(mut settings) = serde_json::from_str(text)
        {
            self.key_helper(&mut settings, env);
            *text = settings.to_string();
        }
    }

    fn models(
        &self,
        _pc: &Computer,
        _home: Option<&std::path::Path>,
    ) -> Result<Vec<ModelOption>, String> {
        let efforts: Vec<String> = ["low", "medium", "high", "xhigh", "max"]
            .map(String::from)
            .into();
        // Claude Code has no command that lists models, so this is the full current list
        // (same order as Claude Code's own picker). "[1m]" runs the 1M-token context.
        let list: Vec<ModelOption> = [
            (
                "claude-opus-5-6[1m]",
                "Opus 5.6 1M",
                &["opus", "claude-opus-5-6"][..],
            ),
            (
                "claude-opus-5-5[1m]",
                "Opus 5.5 1M",
                &["claude-opus-5-5"][..],
            ),
            ("claude-fable-5-2", "Fable 5.2", &["fable"][..]),
            ("claude-fable-5-1", "Fable 5.1", &[][..]),
            ("claude-fable-5", "Fable 5", &[][..]),
            ("claude-opus-5[1m]", "Opus 5 1M", &["claude-opus-5"][..]),
            (
                "claude-opus-4-8[1m]",
                "Opus 4.8 1M",
                &["claude-opus-4-8"][..],
            ),
            (
                "claude-opus-4-7[1m]",
                "Opus 4.7 1M",
                &["claude-opus-4-7"][..],
            ),
            (
                "claude-opus-4-6[1m]",
                "Opus 4.6 1M",
                &["claude-opus-4-6"][..],
            ),
            ("claude-sonnet-5-6", "Sonnet 5.6", &["sonnet"][..]),
            ("claude-sonnet-5-5", "Sonnet 5.5", &[][..]),
            ("claude-sonnet-5", "Sonnet 5", &[][..]),
            ("claude-sonnet-4-6", "Sonnet 4.6", &[][..]),
            ("claude-haiku-5-5", "Haiku 5.5", &["haiku"][..]),
            ("claude-haiku-4-5", "Haiku 4.5", &[][..]),
        ]
        .map(|(id, label, aliases)| ModelOption {
            id: id.into(),
            label: label.into(),
            efforts: if id == "claude-haiku-4-5" {
                vec![]
            } else {
                efforts.clone()
            },
            aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
        })
        .into();
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{feed, input};
    use super::*;

    #[test]
    fn a_resumed_session_without_a_chosen_model_is_told_the_default() {
        let args = |model: Option<&str>, session: Option<&str>| {
            let i = RunInput {
                model: model.map(String::from),
                session_id: session.map(String::from),
                ..input()
            };
            Claude::default().args(&i, &mut vec![])
        };
        let named = |a: &[String], m: &str| a.windows(2).any(|x| x == ["--model", m]);
        assert!(named(&args(None, Some("s1")), "default"));
        assert!(named(
            &args(Some("claude-opus-5-6"), Some("s1")),
            "claude-opus-5-6"
        ));
        assert!(!args(None, None).contains(&"--model".to_string()));
    }

    #[test]
    fn a_oneshot_names_an_effort_only_when_asked() {
        let c = Claude::default();
        let plain = c.oneshot_args("haiku", None, "hi").unwrap();
        assert!(!plain.contains(&"--effort".to_string()));
        let low = c.oneshot_args("haiku", Some("low"), "hi").unwrap();
        assert_eq!(low[low.len() - 4..], ["--effort", "low", "--", "hi"]);
        assert_eq!(low.len(), plain.len() + 2);
    }

    #[test]
    fn only_a_refused_key_from_the_file_ends_the_run_early() {
        let retry = |attempt: i64, status: i64| {
            json!({"type":"system","subtype":"api_retry","attempt":attempt,"error_status":status})
                .to_string()
        };
        let refused = retry(REFUSED_KEY_TRIES, 401);
        // Signed in, or with the key of another computer: Claude Code decides alone.
        let mut c = Claude::default();
        assert!(feed(&mut c, &refused).is_empty() && !c.gave_up());

        let env = [(KEY_FILE_ENV.to_string(), "/k".to_string())];
        let mut settings = json!({});
        c.key_helper(&mut settings, &env);
        for other in [retry(1, 401), retry(9, 529)] {
            assert!(feed(&mut c, &other).is_empty() && !c.gave_up());
        }
        let events = feed(&mut c, &refused);
        assert!(matches!(&events[..], [AgentEvent::Error(_)]), "{events:?}");
        assert!(c.gave_up());
        assert!(feed(&mut c, &refused).is_empty(), "one error only");
    }

    #[test]
    fn a_key_file_becomes_the_key_helper() {
        let settings = |a: &[String]| -> Value {
            let i = a.iter().position(|x| x == "--settings").unwrap();
            serde_json::from_str(&a[i + 1]).unwrap()
        };
        let env = vec![(KEY_FILE_ENV.to_string(), "/data/it's/api-key".to_string())];
        let helper = r"/bin/cat '/data/it'\''s/api-key'";
        let run = RunInput {
            env: env.clone(),
            ..input()
        };
        let run = settings(&Claude::default().args(&run, &mut vec![]));
        assert_eq!(run["apiKeyHelper"], helper);
        assert!(run["hooks"]["PreToolUse"].is_array());
        assert_eq!(run["attribution"], json!({ "commit": "", "pr": "" }));

        let mut c = Claude::default();
        let plain = c.oneshot_args("haiku", None, "hi").unwrap();
        let mut keyed = plain.clone();
        c.oneshot_on_mac(&mut keyed, &env);
        assert_eq!(settings(&keyed)["apiKeyHelper"], helper);
        assert_eq!(settings(&keyed)["autoMemoryEnabled"], false);
        let mut login = plain.clone();
        c.oneshot_on_mac(&mut login, &[]);
        assert_eq!(login, plain);
    }

    #[test]
    fn what_a_helper_says_is_not_the_answer_of_the_orbi() {
        // Claude Code 2.1.352 with `Task`: the helper runs on after the answer that started it.
        let events = feed(
            &mut Claude::default(),
            r#"
{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"Läuft."}]}}
{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}
{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"content":[{"type":"text","text":"Interner Bericht."}]}}
"#,
        );
        let texts: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, AgentEvent::Text(_)))
            .collect();
        assert_eq!(texts, [&AgentEvent::Text("Läuft.".into())]);
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Tool { .. })));
    }

    #[test]
    fn args_install_the_approval_hook() {
        let mut c = Claude::default();
        let a = c.args(&input(), &mut vec![]);
        let i = a.iter().position(|x| x == "--settings").unwrap();
        let s: Value = serde_json::from_str(&a[i + 1]).unwrap();
        assert_eq!(
            s["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "/bin/botctl check-tool || exit 2"
        );
        assert_eq!(s["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"], 1860);
        assert_eq!(s["autoCompactWindow"], 200_000); // a long chat does not grow to a million
        assert_eq!(a[a.len() - 2..], ["--".to_string(), "@hi".into()]);
        assert!(a.contains(&"--session-id".to_string()));
        assert!(s.get("fastMode").is_none());
        let fast = RunInput {
            fast: true,
            ..input()
        };
        let a = Claude::default().args(&fast, &mut vec![]);
        let i = a.iter().position(|x| x == "--settings").unwrap();
        let s: Value = serde_json::from_str(&a[i + 1]).unwrap();
        assert_eq!(s["fastMode"], true);
    }

    #[test]
    fn parses_stream_json() {
        let mut c = Claude {
            id: "s1".into(),
            saw_turn: false,
            ..Claude::default()
        };
        let events = feed(
            &mut c,
            r#"
{"type":"system","subtype":"init","session_id":"s1"}
{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hal"}}}
{"type":"assistant","message":{"content":[{"type":"text","text":"Hallo!"},{"type":"tool_use","name":"Bash","input":{"command":"ls  -la"}}]}}
{"type":"result","is_error":true,"result":"Limit erreicht","total_cost_usd":0.25,"usage":{"input_tokens":2,"cache_read_input_tokens":10,"output_tokens":3}}
"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::TextDelta("Hal".into()),
                AgentEvent::Session("s1".into()),
                AgentEvent::Text("Hallo!".into()),
                AgentEvent::Tool {
                    name: "Bash".into(),
                    detail: "ls -la".into()
                },
                AgentEvent::Error("Limit erreicht".into()),
                AgentEvent::Usage {
                    input: Some(12),
                    output: Some(3),
                    cost: Some(0.25)
                },
            ]
        );
    }

    #[test]
    fn an_error_result_without_text_reports_its_errors() {
        // Claude Code 2.1, live: a resume of a lost session ends like this (no "result" text).
        let events = feed(
            &mut Claude::default(),
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"session_id":"x","total_cost_usd":0,"usage":{"input_tokens":0,"output_tokens":0},"errors":["No conversation found with session ID: x"],"startup_failure_reason":"resume_target_not_found"}"#,
        );
        assert_eq!(
            events[0],
            AgentEvent::Error("No conversation found with session ID: x".into())
        );
        // A limit named only in `errors` is still a limit.
        let events = feed(
            &mut Claude::default(),
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"","errors":["You've hit your limit · resets 3am"]}"#,
        );
        assert!(matches!(events[0], AgentEvent::Limit { .. }), "{events:?}");
        // Nothing to say: the generic text.
        let events = feed(
            &mut Claude::default(),
            r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#,
        );
        assert_eq!(events[0], AgentEvent::Error("Claude Code failed".into()));
    }
}
