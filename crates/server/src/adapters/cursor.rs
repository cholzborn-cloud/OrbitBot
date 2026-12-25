//! Cursor Agent CLI: `cursor-agent -p --output-format stream-json`.
//! Resumes with `--resume <chat id>`. Model efforts use the documented bracket override.
//! Approvals: `preToolUse` and `beforeShellExecution` hooks in the workspace's `.cursor/hooks.json`.
//! The headless CLI ignores hooks from `--plugin-dir` plugins (verified live, 2026-11-24).
//! References: https://cursor.com/docs/cli/reference/output-format and https://cursor.com/docs/hooks.

use super::{
    Adapter, AgentEvent, ModelOption, Name, Place, RunInput, describe, short, str_of, write_hooks,
};
use crate::computer::Computer;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Cursor {
    session_sent: bool,
}

impl Cursor {
    fn session(&mut self, id: &str, out: &mut Vec<AgentEvent>) {
        if !self.session_sent && !id.is_empty() {
            self.session_sent = true;
            out.push(AgentEvent::Session(id.into()));
        }
    }
}

/// The database of a chat below a folder per project, and its transcript.
const SESSIONS: &[Place] = &[
    Place {
        folder: &[".cursor", "chats", "*"],
        name: Name::Id,
    },
    Place {
        folder: &[".cursor", "projects", "*", "agent-transcripts"],
        name: Name::Id,
    },
    Place {
        folder: &[".cursor", "projects", "*", "agent-transcripts"],
        name: Name::AnyEnding,
    },
];

impl Adapter for Cursor {
    fn bin(&self) -> &'static str {
        "cursor-agent"
    }

    fn sessions(&self) -> &'static [Place] {
        SESSIONS
    }

    fn prepare(&self, input: &RunInput, pc: &Computer, bot_id: &str) -> Result<(), String> {
        let path = format!(
            "{}/.cursor/hooks.json",
            pc.run_workspace(bot_id).trim_end_matches('/')
        );
        let (hook, timeout) = &input.hook;
        write_hooks(pc, bot_id, &path, |root| {
            root.insert("version".into(), json!(1));
            let events = root
                .entry("hooks")
                .or_insert_with(|| json!({}))
                .as_object_mut()?;
            for (event, shell) in [("preToolUse", false), ("beforeShellExecution", true)] {
                let list = events.entry(event).or_insert_with(|| json!([]));
                let list = list.as_array_mut()?;
                // Replace an earlier OrbitBot entry, keep everything else.
                list.retain(|entry| {
                    !entry["command"]
                        .as_str()
                        .is_some_and(|c| c.contains(HOOK_MARK))
                });
                list.push(json!({
                    "command": hook_command(hook, shell),
                    "timeout": timeout,
                    "failClosed": true
                }));
            }
            Some(())
        })
    }

    fn args(&mut self, input: &RunInput, _out: &mut Vec<AgentEvent>) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--stream-partial-output",
            "--force",
            "--trust",
        ]
        .map(String::from)
        .into();
        if let Some(id) = &input.session_id {
            a.extend(["--resume".into(), id.clone()]);
        }
        // Always a model: the CLI stores `--model` as the account's choice and a resumed chat keeps
        // its last one (read in cursor-agent 2026.12.14), so without it the small model of
        // onboarding would stay.
        a.extend([
            "--model".into(),
            input.model.as_deref().map_or_else(
                || "auto".into(),
                |model| model_with_effort(model, input.effort.as_deref()),
            ),
        ]);
        a.push(format!("{}\n\n{}", input.system, input.prompt));
        a
    }

    fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
        match str_of(e, "type") {
            "system" if str_of(e, "subtype") == "init" => {
                self.session(str_of(e, "session_id"), out)
            }
            "assistant" => {
                let delta = e.get("timestamp_ms").is_some_and(|v| !v.is_null())
                    && e.get("model_call_id").and_then(Value::as_str).is_none();
                for c in e["message"]["content"].as_array().into_iter().flatten() {
                    if str_of(c, "type") != "text" {
                        continue;
                    }
                    let text = str_of(c, "text");
                    if delta {
                        out.push(AgentEvent::TextDelta(text.into()));
                    } else if !text.trim().is_empty() {
                        out.push(AgentEvent::Text(text.into()));
                    }
                }
            }
            "tool_call" if str_of(e, "subtype") == "started" => {
                if let Some((name, detail)) = tool(&e["tool_call"]) {
                    out.push(AgentEvent::Tool { name, detail });
                }
            }
            "result" => {
                self.session(str_of(e, "session_id"), out);
                if e["is_error"].as_bool() == Some(true) {
                    out.push(super::failure(
                        e["result"].as_str().unwrap_or("Cursor failed"),
                    ));
                }
            }
            "error" => out.push(super::failure(
                e["error"]["message"]
                    .as_str()
                    .or(e["message"].as_str())
                    .unwrap_or("Cursor failed"),
            )),
            _ => {}
        }
    }

    fn models(
        &self,
        pc: &Computer,
        home: Option<&std::path::Path>,
    ) -> Result<Vec<ModelOption>, String> {
        let output = pc.output("cursor-agent", &["models"], home)?;
        let models = parse_models(&output);
        if models.is_empty() {
            let shown: String = strip_ansi(&output).trim().chars().take(200).collect();
            return Err(format!("cursor-agent models returned no models: {shown}"));
        }
        Ok(models)
    }
}

/// Identifies OrbitBot's own entries in a shared `.cursor/hooks.json`.
const HOOK_MARK: &str = "OrbitBot denied this action";

fn hook_command(hook: &str, shell_input: bool) -> String {
    let input = if shell_input {
        r#"printf '{"tool_name":"Bash","tool_input":%s}' "$input""#
    } else {
        r#"printf '%s' "$input""#
    };
    format!(
        r#"input=$(cat); if {input} | {hook}; then printf '%s' '{{"permission":"allow"}}'; else printf '%s' '{{"permission":"deny","user_message":"OrbitBot denied this action or could not check it.","agent_message":"OrbitBot denied this action or could not check it."}}'; fi"#
    )
}

/// `cursor-agent` (2026.12.01) takes the names of its own list: "gemini-4-neon-medium". The older
/// "gemini-4-neon[effort=medium]" ends with "Cannot use this model".
fn model_with_effort(model: &str, effort: Option<&str>) -> String {
    // Models without levels, and those whose plain name is the medium level.
    let plain = model == "auto"
        || model.starts_with("composer")
        || ["-max", "-fast", "-none"]
            .iter()
            .any(|end| model.ends_with(end))
        || effort == Some("medium") && ["gpt-5.2", "gpt-5.3-codex"].contains(&model);
    match effort {
        _ if plain => model.into(),
        Some(e) if model.ends_with(']') && model.contains('[') => {
            format!("{},effort={e}]", &model[..model.len() - 1])
        }
        Some(e) => format!("{model}-{e}"),
        None => model.into(),
    }
}

fn tool(call: &Value) -> Option<(String, String)> {
    if let Some(function) = call.get("function") {
        let name = str_of(function, "name");
        let arguments = str_of(function, "arguments");
        let detail = serde_json::from_str(arguments)
            .map(|v| describe(&v))
            .unwrap_or_else(|_| short(arguments));
        return Some((
            if name.is_empty() { "function" } else { name }.into(),
            detail,
        ));
    }
    let (kind, call) = call.as_object()?.iter().next()?;
    Some((
        kind.strip_suffix("ToolCall").unwrap_or(kind).into(),
        describe(&call["args"]),
    ))
}

fn parse_models(output: &str) -> Vec<ModelOption> {
    let mut models: Vec<ModelOption> = Vec::new();
    let output = strip_ansi(output);
    for line in output.lines() {
        // Cursor may print a bullet or a "(current, default)" note around the entry.
        let line = line.trim().trim_start_matches(['•', '-', '*', '✓']).trim();
        let (id, label) = line
            .split_once('\t')
            .or_else(|| line.split_once(" - "))
            .map(|(id, label)| (id.trim(), label.trim()))
            .unwrap_or((line, ""));
        if id.is_empty() || id.ends_with(':') || id.chars().any(char::is_whitespace) {
            continue;
        }
        let label = if label.is_empty() { id } else { label };
        if let Some((base, effort)) = super::effort_variant(id) {
            if let Some(model) = models.iter_mut().find(|m| m.id == base) {
                if !model.efforts.iter().any(|e| e == effort) {
                    model.efforts.push(effort.into());
                }
                model.aliases.push(id.into());
            } else {
                models.push(ModelOption {
                    id: base.into(),
                    label: base.into(),
                    efforts: vec![effort.into()],
                    aliases: vec![id.into()],
                });
            }
        } else if let Some(model) = models.iter_mut().find(|m| m.id == id) {
            model.label = label.into();
        } else {
            models.push(ModelOption {
                id: id.into(),
                label: label.into(),
                efforts: vec![],
                aliases: vec![],
            });
        }
    }
    // Google models: only the Neon family (maintainer, 2026-12-01).
    models.retain(|model| !model.id.starts_with("gemini-") || model.id.contains("-neon"));
    models
}

/// Removes terminal colour/cursor codes and carriage-return redraws from CLI output.
fn strip_ansi(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
        } else if c == '\r' {
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{feed, input};
    use super::*;
    use std::fs;

    #[test]
    fn no_chosen_model_is_said_so_the_last_one_does_not_stay() {
        for session in [None, Some("chat-1".to_string())] {
            let mut i = input();
            (i.model, i.session_id) = (None, session);
            let a = Cursor::default().args(&i, &mut vec![]);
            assert!(a.windows(2).any(|x| x == ["--model", "auto"]), "{a:?}");
        }
    }

    #[test]
    fn args_resume_and_add_model_effort() {
        let mut i = input();
        i.session_id = Some("chat-1".into());
        i.effort = Some("high".into());
        let a = Cursor::default().args(&i, &mut vec![]);
        assert!(a.windows(2).any(|x| x == ["--resume", "chat-1"]));
        assert!(a.windows(2).any(|x| x == ["--model", "m-high"]));
        assert!(!a.iter().any(|x| x == "--plugin-dir"));
        assert_eq!(a.last().unwrap(), "SYS\n\n@hi");
        assert_eq!(
            model_with_effort("m[context=1m]", Some("max")),
            "m[context=1m,effort=max]"
        );
        assert_eq!(
            model_with_effort("gemini-4-neon", Some("medium")),
            "gemini-4-neon-medium"
        );
        assert_eq!(model_with_effort("auto", Some("medium")), "auto");
        assert_eq!(
            model_with_effort("gpt-6.2-sol-max", Some("low")),
            "gpt-6.2-sol-max"
        );
    }

    #[test]
    fn prepares_workspace_hooks_and_keeps_existing_ones() {
        let root =
            std::env::temp_dir().join(format!("orbitbot-cursor-{}", super::super::new_uuid()));
        let workspace = root.join("workspace");
        fs::create_dir_all(workspace.join(".cursor")).unwrap();
        fs::write(
            workspace.join(".cursor/hooks.json"),
            r#"{"version":1,"hooks":{"preToolUse":[{"command":"own-check"}],"stop":[{"command":"bye"}]}}"#,
        )
        .unwrap();
        let pc = Computer::parse(
            "local",
            workspace.to_string_lossy().into_owned(),
            root.clone(),
            7420,
        )
        .unwrap();
        let mut i = input();
        i.state_dir = root.to_string_lossy().into_owned();
        // Twice: the second run replaces OrbitBot's entries instead of stacking them.
        Cursor::default().prepare(&i, &pc, "b1").unwrap();
        Cursor::default().prepare(&i, &pc, "b1").unwrap();
        let hooks: Value = serde_json::from_str(
            &fs::read_to_string(workspace.join(".cursor/hooks.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(hooks["hooks"]["stop"][0]["command"], "bye");
        let pre = hooks["hooks"]["preToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 2);
        assert_eq!(pre[0]["command"], "own-check");
        assert!(
            pre[1]["command"]
                .as_str()
                .unwrap()
                .contains("/bin/botctl check-tool")
        );
        let shell = hooks["hooks"]["beforeShellExecution"].as_array().unwrap();
        assert_eq!(shell.len(), 1);
        assert_eq!(shell[0]["timeout"], 1860);
        assert_eq!(shell[0]["failClosed"], true);
        assert!(
            shell[0]["command"]
                .as_str()
                .unwrap()
                .contains(r#"{"tool_name":"Bash","tool_input":%s}"#)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_documented_stream_json() {
        let events = feed(
            &mut Cursor::default(),
            r#"
{"type":"system","subtype":"init","apiKeySource":"login","cwd":"/workspace/project","session_id":"c1","model":"Claude Sonnet","permissionMode":"default"}
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Read README.md"}]},"session_id":"c1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hal"}]},"session_id":"c1","timestamp_ms":1}
{"type":"tool_call","subtype":"started","call_id":"toolu_1","tool_call":{"readToolCall":{"args":{"path":"README.md"}}},"session_id":"c1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hal"}]},"session_id":"c1","timestamp_ms":2,"model_call_id":"m1"}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Fertig."}]},"session_id":"c1"}
{"type":"result","subtype":"success","duration_ms":5234,"is_error":false,"result":"HalFertig.","session_id":"c1"}
"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("c1".into()),
                AgentEvent::TextDelta("Hal".into()),
                AgentEvent::Tool {
                    name: "read".into(),
                    detail: "README.md".into()
                },
                AgentEvent::Text("Hal".into()),
                AgentEvent::Text("Fertig.".into()),
            ]
        );
    }

    #[test]
    fn shell_hook_translates_input_and_denies() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let root =
            std::env::temp_dir().join(format!("orbitbot-cursor-hook-{}", super::super::new_uuid()));
        fs::create_dir_all(&root).unwrap();
        let fake = root.join("check-tool");
        let capture = root.join("input.json");
        fs::write(&fake, "#!/bin/sh\ncat > \"$1\"\nexit \"$HOOK_EXIT\"\n").unwrap();
        let mut permissions = fs::metadata(&fake).unwrap().permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(0o755);
            fs::set_permissions(&fake, permissions).unwrap();
        }
        let command = hook_command(
            &format!(
                "{} {}",
                crate::computer::quote(&fake.to_string_lossy()),
                crate::computer::quote(&capture.to_string_lossy())
            ),
            true,
        );
        let run = |exit: &str| {
            let mut child = Command::new("sh")
                .args(["-c", &command])
                .env("HOOK_EXIT", exit)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(br#"{"command":"echo hi","cwd":"/workspace"}"#)
                .unwrap();
            let output = child.wait_with_output().unwrap();
            serde_json::from_slice::<Value>(&output.stdout).unwrap()
        };
        assert_eq!(run("0")["permission"], "allow");
        let checked: Value = serde_json::from_str(&fs::read_to_string(&capture).unwrap()).unwrap();
        assert_eq!(checked["tool_name"], "Bash");
        assert_eq!(checked["tool_input"]["command"], "echo hi");
        assert_eq!(run("2")["permission"], "deny");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_errors_and_model_lists() {
        let events = feed(
            &mut Cursor::default(),
            r#"{"type":"result","subtype":"error","is_error":true,"result":"quota","session_id":"c2"}"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("c2".into()),
                AgentEvent::Limit { retry_at: None }
            ]
        );
        let models = parse_models(
            "Available models:\nclaude-sonnet-4-6\tClaude Sonnet 4.6\ngpt-5 - GPT-5\n",
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "claude-sonnet-4-6");
        assert_eq!(models[0].label, "Claude Sonnet 4.6");
        assert_eq!(models[1].id, "gpt-5");

        let variants = parse_models(
            "gpt-5.4-low\tGPT-5.4 Low\ngpt-5.4-medium\tGPT-5.4 Medium\ngpt-5.4-high\tGPT-5.4 High\ngpt-5.4-high-fast\tGPT-5.4 High Fast\ngpt-5.1-codex-max\tGPT-5.1 Codex Max\n",
        );
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].id, "gpt-5.4");
        assert_eq!(variants[0].efforts, ["low", "medium", "high"]);
        assert_eq!(variants[0].aliases.len(), 4);
        assert_eq!(variants[1].id, "gpt-5.1-codex-max");
        assert!(variants[1].efforts.is_empty());

        // Google models: only the Neon family stays (maintainer, 2026-12-01).
        let google = parse_models(
            "gemini-4-neon-low\tGemini 4 Neon Low\ngemini-4-neon-xhigh\tGemini 4 Neon XHigh\ngemini-4-hydrogen-high\tx\ngemini-3.1-pro\tGemini 3.1 Pro\nclaude-sonnet-4-6\tClaude Sonnet 4.6\n",
        );
        let ids: Vec<&str> = google.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-4-neon", "claude-sonnet-4-6"]);
        assert_eq!(google[0].efforts, ["low", "xhigh"]);
    }
}
