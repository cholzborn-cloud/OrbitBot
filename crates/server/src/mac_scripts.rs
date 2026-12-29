//! A command for the Mac with the script files it starts: their text is read from the Mac and
//! judged like the same text written into the command (`approvals::script_starts_of`).

use crate::approvals::{self, Risk, ScriptStart};
use crate::error::ApiError;
use crate::runner::App;
use crate::{mac, mac_part_risk, mac_run_risk_in};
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
    /// A script with bytes that are no text (an umlaut in an old encoding, a packed end): it runs, and
    /// its commands were not judged.
    Garbled,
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
                true if text.starts_with("#!") || start.looks_like_script() => Read::Garbled,
                true => Read::Binary,
                false => Read::Text(text.to_string()),
            }
        }
        _ => Read::Not,
    }
}

/// Scripts that start scripts are followed this far; beyond it the text counts as unread.
const MOST_DEEP: usize = 4;
const MOST_TEXTS: usize = 16;

/// A text the command runs beside itself.
struct Text {
    command: String,
    /// Exactly this text runs: it stands in the command and is no file that may change.
    sure: bool,
    /// The script files that led here: one of them again is a loop.
    from: Vec<String>,
}

/// What a text runs, collected while the command is followed.
#[derive(Default)]
struct Follow {
    texts: Vec<Text>,
    /// Files that are no script, or not there: they matter when the command leaves the sandbox.
    programs: bool,
    unread: bool,
    /// Code starts a command that is only known when it runs.
    unsure: bool,
}

impl Follow {
    /// The texts `command` holds itself: what it writes and starts, and what it hands to a shell.
    fn held(&mut self, command: &str, sure: bool, from: &[String]) {
        let inner = approvals::inner_commands(command);
        self.unread |= inner.unread;
        self.unsure |= inner.unsure;
        for command in approvals::written_texts(command)
            .into_iter()
            .chain(inner.commands)
        {
            self.texts.push(Text {
                command,
                sure,
                from: from.to_vec(),
            });
        }
    }

    /// The script files `command` starts. `run` is the command that will run, where a file can be
    /// replaced by its text; `base` what it is judged as.
    async fn files(
        &mut self,
        app: &App,
        command: &str,
        cwd: Option<&str>,
        from: &[String],
        mut run: Option<(&mut String, &mut String)>,
    ) {
        for start in approvals::script_starts_of(command) {
            if from.contains(&start.path) {
                self.unread = true;
                continue;
            }
            match read(app, command, &start, cwd).await {
                Read::Text(text) => {
                    let mut sure = false;
                    let mut judged_in_place = false;
                    if let Some((run, base)) = &mut run
                        && let Some(inlined) = approvals::inline_script(run, &start, &text)
                    {
                        sure = true;
                        **run = inlined;
                        if start.is_applescript(&text) {
                            **base = (**run).clone();
                            judged_in_place = true;
                        }
                    }
                    let mut chain = from.to_vec();
                    chain.push(start.path.clone());
                    if !judged_in_place {
                        self.texts.push(Text {
                            command: start.as_command(&text),
                            sure,
                            from: chain,
                        });
                    } else {
                        self.held(
                            run.as_ref().map_or("", |(run, _)| run.as_str()),
                            true,
                            &chain,
                        );
                    }
                }
                // A program of one's own is no script, unless it is to run outside the sandbox.
                Read::Missing => self.programs = true,
                Read::Binary if start.by_path() => self.programs = true,
                Read::Not if !start.looks_like_script() => self.programs = true,
                Read::Garbled | Read::Binary | Read::Not => self.unread = true,
            }
        }
    }
}

/// `mac_run_risk_in` of `command` and of every script it starts.
pub(crate) async fn judge(app: &App, command: &str, cwd: Option<&str>) -> Result<Judged, ApiError> {
    let mut run = command.to_string();
    // What the command itself is judged as: with AppleScript in place of its file.
    let mut base = command.to_string();
    let mut follow = Follow::default();
    follow.held(command, true, &[]);
    follow
        .files(app, command, cwd, &[], Some((&mut run, &mut base)))
        .await;
    let (mut risk, folder) = mac_run_risk_in(app, &base, cwd).await?;
    let mut given = vec![base];
    let mut at = 0;
    while at < follow.texts.len() {
        if at >= MOST_TEXTS {
            follow.unread = true;
            break;
        }
        let Text {
            command: text,
            sure,
            from,
        } = std::mem::replace(
            &mut follow.texts[at],
            Text {
                command: String::new(),
                sure: true,
                from: Vec::new(),
            },
        );
        at += 1;
        let found = Box::pin(mac_part_risk(app, &text, folder.as_deref(), false)).await?;
        // What gets out of the sandbox from a file that may change until it runs was not judged.
        follow.unread |= !sure && approvals::leaves_sandbox(&found);
        risk = approvals::merge([risk, found]);
        if from.len() < MOST_DEEP {
            follow.held(&text, sure, &from);
            follow
                .files(app, &text, folder.as_deref(), &from, None)
                .await;
        } else {
            follow.unread |= !approvals::script_starts_of(&text).is_empty();
        }
        given.push(text);
    }
    if follow.unsure {
        if risk == approvals::Risk::Free {
            risk = approvals::mac_unsure_card(command);
        }
        risk = approvals::unsure(risk);
    }
    let unread = follow.unread || follow.programs && approvals::leaves_sandbox(&risk);
    Ok(Judged {
        risk,
        folder,
        command: run,
        given,
        unread,
    })
}
