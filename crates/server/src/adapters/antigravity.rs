//! Antigravity CLI: `agy --output-format stream-json --print <prompt>`.
//! Resumes with `--conversation <conversation id>` and supports `--model` and `--effort`.
//! Approvals: a workspace `PreToolUse` hook translates Antigravity's payload for `botctl`.
//! References: https://antigravity.google/docs/cli/headless and https://antigravity.google/docs/hooks?tab=cli.

use super::{
    Adapter, AgentEvent, ModelOption, Name, Place, RunInput, describe, short, str_of,
    write_computer_files, write_hooks,
};
use crate::computer::{Computer, quote};
use serde_json::{Value, json};
use std::collections::HashSet;

const HOOK_SCRIPT: &str = r#"const { spawnSync } = require("node:child_process");
let input = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", chunk => input += chunk);
process.stdin.on("end", () => {
  let result;
  try {
    const payload = JSON.parse(input);
    const call = payload.toolCall;
    if (!call || typeof call.name !== "string" || !call.args || typeof call.args !== "object" || Array.isArray(call.args)) {
      throw new Error("invalid toolCall payload");
    }
    let name = call.name;
    let args = call.args;
    if (name === "run_command") {
      if (typeof args.CommandLine !== "string") throw new Error("run_command has no CommandLine");
      name = "Bash";
      args = { ...args, command: args.CommandLine };
    }
    const checked = spawnSync("sh", ["-c", process.argv[2]], {
      input: JSON.stringify({ tool_name: name, tool_input: args }),
      encoding: "utf8",
      env: process.env
    });
    const reason = (checked.stderr || "").trim() ||
      (checked.error && checked.error.message) || "OrbitBot approval denied or unavailable.";
    result = checked.status === 0 ? { decision: "allow" } : { decision: "deny", reason };
  } catch (error) {
    result = { decision: "deny", reason: `OrbitBot hook failed: ${error.message}` };
  }
  process.stdout.write(`${JSON.stringify(result)}\n`);
});
"#;

#[derive(Default)]
pub struct Antigravity {
    session_sent: bool,
    tool_steps: HashSet<u64>,
    acted: bool,
}

impl Antigravity {
    fn session(&mut self, id: &str, out: &mut Vec<AgentEvent>) {
        if !self.session_sent && !id.is_empty() {
            self.session_sent = true;
            out.push(AgentEvent::Session(id.into()));
        }
    }

    fn script_path(input: &RunInput) -> String {
        format!(
            "{}/{}",
            input.state_dir.trim_end_matches('/'),
            super::guard::ANTIGRAVITY_SCRIPT
        )
    }
}

/// `<conversation id>.db` or `.pb` with its side files, and a folder with what it noted.
const SESSIONS: &[Place] = &[
    Place {
        folder: &[".gemini", "antigravity-cli", "conversations"],
        name: Name::AnyEnding,
    },
    Place {
        folder: &[".gemini", "antigravity-cli", "implicit"],
        name: Name::AnyEnding,
    },
    Place {
        folder: &[".gemini", "antigravity-cli", "annotations"],
        name: Name::AnyEnding,
    },
    Place {
        folder: &[".gemini", "antigravity-cli", "brain"],
        name: Name::Id,
    },
];

impl Adapter for Antigravity {
    fn bin(&self) -> &'static str {
        "agy"
    }

    fn sessions(&self) -> &'static [Place] {
        SESSIONS
    }

    fn prepare(&mut self, input: &RunInput, pc: &Computer, bot_id: &str) -> Result<(), String> {
        let script = Self::script_path(input);
        write_computer_files(pc, bot_id, &[(script.clone(), HOOK_SCRIPT.into())])?;
        let path = format!(
            "{}/.agents/hooks.json",
            pc.run_workspace(bot_id).trim_end_matches('/')
        );
        let (hook, timeout) = &input.hook;
        let hooks = json!({
            "orbitbot-approval": {
                "PreToolUse": [{
                    "matcher": "*",
                    "hooks": [{
                        "type": "command",
                        "command": format!("node {} {}", quote(&script), quote(hook)),
                        "timeout": timeout
                    }]
                }]
            }
        });
        write_hooks(pc, bot_id, &path, &hooks)
    }

    fn args(&mut self, input: &RunInput, _out: &mut Vec<AgentEvent>) -> Vec<String> {
        let mut a: Vec<String> = [
            "--output-format",
            "stream-json",
            "--dangerously-skip-permissions",
        ]
        .map(String::from)
        .into();
        if let Some(id) = &input.session_id {
            a.extend(["--conversation".into(), id.clone()]);
        }
        // `agy` takes a model and its effort apart ("gemini-4-hydrogen" + "--effort high"); an
        // older choice of a level variant ("…-high") becomes that, an explicit effort wins.
        if let Some(model) = &input.model {
            let (base, level) = super::effort_variant(model).unwrap_or((model.as_str(), ""));
            a.extend(["--model".into(), base.into()]);
            let effort = input.effort.as_deref().unwrap_or(level);
            if !effort.is_empty() {
                a.extend(["--effort".into(), effort.into()]);
            }
        } else if let Some(effort) = &input.effort {
            a.extend(["--effort".into(), effort.clone()]);
        }
        // `--print` takes the prompt as its value.
        a.extend([
            "--print".into(),
            format!("{}\n\n{}", input.system, input.prompt),
        ]);
        a
    }

    fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
        match str_of(e, "event") {
            "init" => self.session(str_of(e, "conversation_id"), out),
            "step_update" => {
                let step = &e["step_update"];
                match str_of(step, "step_type") {
                    "agent_response" => {
                        let text = str_of(step, "text_delta");
                        if !text.is_empty() {
                            out.push(AgentEvent::TextDelta(text.into()));
                        }
                    }
                    "tool" => {
                        self.acted |= str_of(step, "state") == "DONE"
                            && str_of(step, "tool_name") == "run_command";
                        let index = step["step_index"].as_u64().unwrap_or(u64::MAX);
                        if self.tool_steps.insert(index) {
                            let info = &step["tool_info"];
                            let name = info["name"].as_str().unwrap_or(str_of(step, "tool_name"));
                            out.push(AgentEvent::Tool {
                                name: if name.is_empty() {
                                    "tool".into()
                                } else {
                                    name.into()
                                },
                                detail: tool_detail(&info["parameters"]),
                            });
                        }
                    }
                    _ => {}
                }
            }
            "result" => {
                let result = &e["result"];
                self.session(str_of(result, "conversation_id"), out);
                match str_of(result, "status") {
                    "SUCCESS" => {
                        let text = str_of(result, "response");
                        if !text.trim().is_empty() {
                            out.push(AgentEvent::Text(text.into()));
                        }
                    }
                    "ERROR" | "INVALID" => out.push(super::failure(
                        result["error"]
                            .as_str()
                            .or(result["response"].as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Antigravity failed"),
                    )),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn acted(&self) -> bool {
        self.acted
    }

    fn models(
        &self,
        pc: &Computer,
        home: Option<&std::path::Path>,
    ) -> Result<Vec<ModelOption>, String> {
        Ok(parse_models(&pc.output("agy", &["models"], home)?))
    }
}

fn tool_detail(parameters: &Value) -> String {
    for key in [
        "CommandLine",
        "TargetFile",
        "AbsolutePath",
        "SearchPath",
        "Url",
        "query",
    ] {
        if let Some(value) = parameters[key].as_str() {
            return short(value);
        }
    }
    describe(parameters)
}

/// `agy models` lists one line per level ("gemini-4-hydrogen-high\tGemini 4 Hydrogen (High)"):
/// one model per family, its levels become the efforts (low, medium, high, xhigh in that order).
fn parse_models(output: &str) -> Vec<ModelOption> {
    const ORDER: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let mut models: Vec<ModelOption> = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        let (id, label) = line
            .split_once('\t')
            .map(|(id, label)| (id.trim(), label.trim()))
            .unwrap_or((line, ""));
        if id.is_empty() || id.chars().any(char::is_whitespace) {
            continue;
        }
        let label = if label.is_empty() { id } else { label };
        let Some((base, effort)) = super::effort_variant(id) else {
            models.push(ModelOption {
                id: id.into(),
                label: label.into(),
                efforts: vec![],
                aliases: vec![],
            });
            continue;
        };
        let family = label.rsplit_once(" (").map_or(label, |(name, _)| name);
        let index = models.iter().position(|m| m.id == base).unwrap_or_else(|| {
            models.push(ModelOption {
                id: base.into(),
                label: family.into(),
                efforts: vec![],
                aliases: vec![],
            });
            models.len() - 1
        });
        let model = &mut models[index];
        if !model.efforts.iter().any(|e| e == effort) {
            model.efforts.push(effort.into());
        }
        model.aliases.push(id.into());
        model
            .efforts
            .sort_by_key(|e| ORDER.iter().position(|o| o == e).unwrap_or(ORDER.len()));
    }
    models
}

#[cfg(test)]
mod tests {
    use super::super::{feed, input};
    use super::*;
    use std::fs;

    #[test]
    fn args_resume_and_select_model_and_effort() {
        let mut i = input();
        i.session_id = Some("conversation-1".into());
        i.effort = Some("high".into());
        let a = Antigravity::default().args(&i, &mut vec![]);
        assert!(
            a.windows(2)
                .any(|x| x == ["--conversation", "conversation-1"])
        );
        assert!(a.windows(2).any(|x| x == ["--model", "m"]));
        assert!(a.windows(2).any(|x| x == ["--effort", "high"]));
        assert!(a.contains(&"--dangerously-skip-permissions".into()));
        assert_eq!(a[a.len() - 2..], ["--print", "SYS\n\n@hi"]);
    }

    #[test]
    fn prepares_hook_and_keeps_no_others() {
        let root =
            std::env::temp_dir().join(format!("orbitbot-antigravity-{}", super::super::new_uuid()));
        let workspace = root.join("workspace");
        fs::create_dir_all(workspace.join(".agents")).unwrap();
        fs::write(
            workspace.join(".agents/hooks.json"),
            r#"{"existing":{"Stop":[]}}"#,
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
        Antigravity::default().prepare(&i, &pc, "b1").unwrap();
        let hooks: Value = serde_json::from_str(
            &fs::read_to_string(workspace.join(".agents/hooks.json")).unwrap(),
        )
        .unwrap();
        assert!(hooks.get("existing").is_none());
        assert!(workspace.join(".agents/hooks.json.bak").exists());
        let hook = &hooks["orbitbot-approval"]["PreToolUse"][0]["hooks"][0];
        assert_eq!(hook["timeout"], 1860);
        assert!(
            hook["command"]
                .as_str()
                .unwrap()
                .contains("antigravity-hook.cjs")
        );
        assert!(
            hook["command"]
                .as_str()
                .unwrap()
                .contains("/bin/botctl check-tool")
        );
        let script = fs::read_to_string(root.join("antigravity-hook.cjs")).unwrap();
        assert!(script.contains("name = \"Bash\""));
        assert!(script.contains("decision: \"deny\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(workspace.join(".agents/hooks.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_documented_stream_json() {
        let events = feed(
            &mut Antigravity::default(),
            r#"
{"event":"init","conversation_id":"c1","init":{"cwd":"/workspace/project","tools":["run_command"],"permission_mode":"always-proceed"}}
{"event":"step_update","step_update":{"conversation_id":"c1","step_index":0,"state":"DONE","step_type":"user_input"}}
{"event":"step_update","step_update":{"conversation_id":"c1","step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"Hal"}}
{"event":"step_update","step_update":{"conversation_id":"c1","step_index":3,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"ls -la","Cwd":"/workspace/project"}}}}
{"event":"step_update","step_update":{"conversation_id":"c1","step_index":3,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"ls -la"},"output":"file"}}}
{"event":"step_update","step_update":{"conversation_id":"c1","step_index":4,"state":"DONE","step_type":"agent_response","text_delta":"lo"}}
{"event":"result","result":{"conversation_id":"c1","status":"SUCCESS","response":"Hallo","duration_seconds":1.2,"num_turns":1}}
"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("c1".into()),
                AgentEvent::TextDelta("Hal".into()),
                AgentEvent::Tool {
                    name: "run_command".into(),
                    detail: "ls -la".into()
                },
                AgentEvent::TextDelta("lo".into()),
                AgentEvent::Text("Hallo".into()),
            ]
        );
    }

    #[test]
    fn parses_errors_and_model_list() {
        let events = feed(
            &mut Antigravity::default(),
            r#"{"event":"result","result":{"conversation_id":"c2","status":"ERROR","response":"","error":"quota"}}"#,
        );
        assert_eq!(
            events,
            [
                AgentEvent::Session("c2".into()),
                AgentEvent::Limit { retry_at: None }
            ]
        );
        let models = parse_models(
            "Fetching available models...\nclaude-sonnet-4-6\tClaude Sonnet 4.6 (Thinking)\ngpt-oss-120b-medium\tGPT-OSS 120B (Medium)\n",
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "claude-sonnet-4-6");
        assert_eq!(models[1].id, "gpt-oss-120b");
        assert_eq!(models[1].label, "GPT-OSS 120B");
        // The live list (2026-12-01): four levels of one model become one model with efforts.
        let models = parse_models(
            "Fetching available models...\ngemini-4-hydrogen-high\tGemini 4 Hydrogen (High)\ngemini-4-hydrogen-xhigh\tGemini 4 Hydrogen (XHigh)\ngemini-4-hydrogen-medium\tGemini 4 Hydrogen (Medium)\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n",
        );
        assert_eq!(models.len(), 1);
        assert_eq!(
            (models[0].id.as_str(), models[0].label.as_str()),
            ("gemini-4-hydrogen", "Gemini 4 Hydrogen")
        );
        assert_eq!(models[0].efforts, ["low", "medium", "high", "xhigh"]);
        assert!(models[0].aliases.contains(&"gemini-4-hydrogen-high".into()));
    }

    #[test]
    fn a_level_variant_is_sent_as_model_and_effort() {
        let mut i = input();
        i.model = Some("gemini-4-hydrogen-medium".into());
        let a = Antigravity::default().args(&i, &mut vec![]);
        assert!(a.windows(2).any(|x| x == ["--model", "gemini-4-hydrogen"]));
        assert!(a.windows(2).any(|x| x == ["--effort", "medium"]));
        i.effort = Some("xhigh".into());
        let a = Antigravity::default().args(&i, &mut vec![]);
        assert!(a.windows(2).any(|x| x == ["--effort", "xhigh"]));
        assert_eq!(a.iter().filter(|x| *x == "--effort").count(), 1);
    }
}
