//! A command for the Mac with the script files it starts: their text is read from the Mac and
//! judged like the same text written into the command (`approvals::script_starts_of`).

use crate::approvals::{self, Risk, ScriptStart};
use crate::error::ApiError;
use crate::runner::App;
use crate::{mac, mac_run_risk, mac_run_risk_in};
use serde_json::json;

/// What `botctl mac run` judged.
pub(crate) struct Judged {
    pub risk: Risk,
    /// The folder the command runs in.
    pub folder: Option<String>,
    /// The command that runs: a script that could be put into it stands there as text.
    pub command: String,
    /// The command and the texts of its scripts, as direct commands: what they replace is saved.
    given: Vec<String>,
    /// A script file the command starts could not be read: `unread_on` marks the card.
    unread: bool,
}

impl Judged {
    /// The command and every script of it, each as a direct command.
    pub(crate) fn runs(&self) -> Vec<&str> {
        self.given.iter().map(String::as_str).collect()
    }

    /// `risk` as the card for a script nobody read. Called last: nothing may take the mark away.
    pub(crate) fn unread_on(&self, risk: Risk) -> Risk {
        match self.unread {
            true => approvals::with_unread_script(risk, &self.command),
            false => risk,
        }
    }
}

enum Read {
    Text(String),
    /// A program, not a script.
    Binary,
    /// Nothing there: nothing runs, unless it comes before the script does.
    Missing,
    Not,
}

async fn read(app: &App, command: &str, start: &ScriptStart, cwd: Option<&str>) -> Read {
    let Some(script) = approvals::script_read_command(command, start) else {
        return Read::Not;
    };
    let mut request = json!({ "command": script, "timeout": 10 });
    if let Some(cwd) = cwd {
        request["cwd"] = json!(cwd);
    }
    let Ok(result) = mac::run(&app.cfg.mac_socket_dir, &request, 10).await else {
        return Read::Not;
    };
    if result["exitCode"] == approvals::NO_SCRIPT {
        return match approvals::runs_after_others(command, start) {
            true => Read::Not,
            false => Read::Missing,
        };
    }
    match result["stdout"].as_str() {
        Some(text) if result["exitCode"] == 0 && text.len() <= approvals::MOST_SCRIPT => {
            match text.contains(['\0', '\u{fffd}']) {
                true => Read::Binary,
                false => Read::Text(text.to_string()),
            }
        }
        _ => Read::Not,
    }
}

/// `mac_run_risk_in` of `command` and of every script it starts.
pub(crate) async fn judge(app: &App, command: &str, cwd: Option<&str>) -> Result<Judged, ApiError> {
    let mut run = command.to_string();
    // Texts to judge beside the command; the flag says whether exactly this text runs.
    let mut texts: Vec<(String, bool)> = approvals::written_texts(command)
        .into_iter()
        .map(|text| (text, true))
        .collect();
    // Files that are no script, or not there: they matter when the command leaves the sandbox.
    let mut programs = false;
    let mut unread = false;
    // What the command itself is judged as: with AppleScript in place of its file.
    let mut base = command.to_string();
    for start in approvals::script_starts_of(command) {
        match read(app, command, &start, cwd).await {
            Read::Text(text) => {
                let inlined = approvals::inline_script(&run, &start, &text);
                let sure = inlined.is_some();
                if let Some(inlined) = inlined {
                    run = inlined;
                }
                match sure && start.is_applescript(&text) {
                    true => base = run.clone(),
                    false => texts.push((start.as_command(&text), sure)),
                }
            }
            // A program of one's own is no script, unless it is to run outside the sandbox.
            Read::Missing => programs = true,
            Read::Binary if start.by_path() => programs = true,
            Read::Not if !start.looks_like_script() => programs = true,
            Read::Binary | Read::Not => unread = true,
        }
    }
    let (mut risk, folder) = mac_run_risk_in(app, &base, cwd).await?;
    let mut given = vec![base];
    for (text, sure) in texts {
        let found = Box::pin(mac_run_risk(app, &text, folder.as_deref())).await?;
        // What gets out of the sandbox from a file that may change until it runs was not judged.
        unread |= !sure && approvals::leaves_sandbox(&found);
        risk = approvals::merge([risk, found]);
        given.push(text);
    }
    unread |= programs && approvals::leaves_sandbox(&risk);
    Ok(Judged {
        risk,
        folder,
        command: run,
        given,
        unread,
    })
}
