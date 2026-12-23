//! One plain answer of a program's model: no tools, no session, no hook, nothing saved
//! (`Adapter::oneshot_args`), in an empty folder, stopped after a time limit. Used by the
//! memory summary, the approval reviewer and the operator of the Mac (`operate`).

use crate::adapters::{self, AgentEvent};
use crate::runner::App;
use std::sync::Arc;
use std::time::Duration;

/// A harness that sends more text than this is stopped.
const RECEIVED_LIMIT: usize = 200_000;

pub struct Answer {
    /// The last text block (Codex may send commentary before the answer).
    pub text: String,
    pub errors: Vec<String>,
    /// Why the run was stopped (`timeout`, `too_long`). A stopped run is only a part.
    pub stopped: adapters::AbortReason,
    pub usage: Usage,
}

/// What the program said the answer used; `None` where it says nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input: Option<i64>,
    pub output: Option<i64>,
    pub cost: Option<f64>,
}

pub enum Failure {
    /// The program cannot run like this.
    NoModel,
    /// The empty folder could not be made.
    Folder(String),
    /// The program could not be started.
    Start(String),
}

impl App {
    pub async fn oneshot(
        self: &Arc<Self>,
        harness: &str,
        model: &str,
        prompt: &str,
        timeout: Duration,
    ) -> Result<Answer, Failure> {
        self.oneshot_with(harness, model, None, prompt, timeout)
            .await
    }

    /// `oneshot` with a reasoning effort, one the model knows (`adapters::lowest_effort`).
    pub async fn oneshot_with(
        self: &Arc<Self>,
        harness: &str,
        model: &str,
        effort: Option<&str>,
        prompt: &str,
        timeout: Duration,
    ) -> Result<Answer, Failure> {
        let mut adapter = adapters::get(harness).ok_or(Failure::NoModel)?;
        let mut args = adapter
            .oneshot_args(model, effort, prompt)
            .ok_or(Failure::NoModel)?;
        let own = self.pc.has_own_programs();
        let name = crate::sandbox::query_name();
        let dir = if own {
            // The sandbox compares real paths, and the start of the server tidies here.
            self.pc.mac.tmp.join(&name)
        } else {
            std::env::temp_dir().join(format!("orbitbot-oneshot-{}", crate::short_id()))
        };
        std::fs::create_dir_all(&dir).map_err(|e| Failure::Folder(e.to_string()))?;
        // Also when nobody waits for the answer any more and this future is dropped.
        let _end = End {
            pc: self.pc.clone(),
            name: name.clone(),
            dir: dir.clone(),
        };
        if harness == "claude" || own {
            let (app, harness) = (self.clone(), harness.to_string());
            let _ = tokio::task::spawn_blocking(move || app.sync_auth(&harness)).await;
        }
        let env = self.program_env(harness);
        if own {
            adapter.oneshot_on_mac(&mut args, &env);
        }
        let home = self.status_home(harness);
        let login = self.claude_login().filter(|_| harness == "claude");
        let command = self.pc.oneshot_command(
            adapter.bin(),
            &args,
            &env,
            home.as_deref(),
            login.as_deref(),
            &dir,
            &name,
        );
        match command {
            Ok(command) => Ok(run(adapter.as_mut(), command, timeout).await),
            Err(e) => Err(Failure::Start(e)),
        }
    }
}

/// Ends what an answer left running, a container or a process, and removes its folder.
struct End {
    pc: crate::computer::Computer,
    name: String,
    dir: std::path::PathBuf,
}

impl Drop for End {
    fn drop(&mut self) {
        let (pc, name, dir) = (
            self.pc.clone(),
            std::mem::take(&mut self.name),
            std::mem::take(&mut self.dir),
        );
        // Removing the container takes a moment the answer does not have to wait for.
        tokio::task::spawn_blocking(move || {
            pc.end_oneshot(&name);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

/// Runs the command to its end, at most `timeout`.
async fn run(
    adapter: &mut dyn adapters::Adapter,
    command: std::process::Command,
    timeout: Duration,
) -> Answer {
    let (stop, stopped) = tokio::sync::watch::channel(None);
    let timer = tokio::spawn({
        let stop = stop.clone();
        async move {
            tokio::time::sleep(timeout).await;
            let _ = stop.send(Some("timeout"));
        }
    });
    let mut last = String::new();
    let mut errors: Vec<String> = Vec::new();
    let mut received = 0usize;
    let mut usage = Usage::default();
    adapters::stream(adapter, command, stopped, |event| match event {
        AgentEvent::Text(text) => {
            received += text.len();
            if received > RECEIVED_LIMIT {
                let _ = stop.send(Some("too_long"));
            } else if !text.trim().is_empty() {
                last = text;
            }
        }
        AgentEvent::Error(message) => errors.push(message),
        AgentEvent::Limit { .. } => errors.push("Das Nutzungslimit ist erreicht.".into()),
        AgentEvent::Usage {
            input,
            output,
            cost,
        } => {
            usage = Usage {
                input,
                output,
                cost,
            }
        }
        _ => {}
    })
    .await;
    timer.abort();
    let stopped = *stop.borrow();
    Answer {
        text: last,
        errors,
        stopped,
        usage,
    }
}
