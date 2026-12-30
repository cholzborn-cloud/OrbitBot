//! The only contract between the server and a harness.
//! Each adapter builds a command line and maps the harness's JSON lines to `AgentEvent`s.
//! Spawning (through the `Computer`), streaming, stopping and exit handling are shared here.
//! To add a harness: write one adapter file and register it in `NAMES` and `get`.

mod antigravity;
pub(crate) mod claude;
mod codex;
mod cursor;
pub(crate) mod guard;

use crate::computer::{Computer, output_within, quote};
use crate::sessions::{Name, Place};
use serde_json::Value;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::watch;

#[derive(Debug, PartialEq)]
pub enum AgentEvent {
    /// Limit windows the program reported itself (`limits.rs`).
    Windows(Vec<crate::limits::Window>),
    /// Harness session to resume next time.
    Session(String),
    /// Streaming piece of the current text block.
    TextDelta(String),
    /// A finished text block: one chat bubble.
    Text(String),
    /// The agent started using a tool.
    Tool {
        name: String,
        detail: String,
    },
    Error(String),
    /// A tool worked although the approval hook never asked, in a program of `WARNS_ONLY`. Once per run.
    Unchecked,
    /// A usage or rate limit of the provider, not an error of the task: the run can go on at
    /// `retry_at` (ms since the epoch) or, when the message names no time, after a backoff.
    Limit {
        retry_at: Option<i64>,
    },
    /// Token and cost figures the harness reported; a run may send several. What
    /// `Adapter::running_totals` names counts the whole session so far, the rest only this run.
    Usage {
        input: Option<i64>,
        output: Option<i64>,
        cost: Option<f64>,
    },
    /// How many tokens one call of the model read and wrote: the size of the session after it. The
    /// last one of a run counts; `Usage` adds up all calls.
    Context(i64),
    /// The program summed up the older part of the session: what stood there is gone for the model.
    Compacted,
    /// The text that stands in its place now.
    Summary(String),
}

pub struct RunInput {
    pub prompt: String,
    /// Identity, CORE.md, memory, team. Rebuilt every run.
    pub system: String,
    /// None = start a new harness session.
    pub session_id: Option<String>,
    pub model: Option<String>,
    /// Reasoning effort, in the harness's own words (e.g. "high").
    pub effort: Option<String>,
    /// The harness's fast mode (only where `Adapter::fast` is true).
    pub fast: bool,
    /// The program may sum up its session in the middle of this run (`App::may_brake`).
    pub brake: bool,
    pub env: Vec<(String, String)>,
    /// The Orbi's private folder on the computer.
    pub state_dir: String,
    /// Approval hook: `botctl check-tool` and its timeout in seconds.
    pub hook: (String, u64),
    /// Set by `check_tool` as soon as the hook of this run has asked once.
    pub hook_asked: Asked,
    /// Straight on the user's Mac, without a computer of its own (ADR 38).
    pub on_mac: bool,
}

pub type Asked = std::sync::Arc<std::sync::atomic::AtomicBool>;

/// The figures a harness reports for the whole session so far, not for the run alone.
#[derive(Clone, Copy, Default)]
pub struct RunningTotals {
    pub tokens: bool,
    pub cost: bool,
}

pub trait Adapter: Send {
    fn bin(&self) -> &'static str;
    /// Writes adapter-local configuration on the computer before the harness starts.
    fn prepare(&mut self, _input: &RunInput, _pc: &Computer, _bot_id: &str) -> Result<(), String> {
        Ok(())
    }
    /// Command-line arguments. May emit events up front (e.g. a session id it chose).
    fn args(&mut self, input: &RunInput, out: &mut Vec<AgentEvent>) -> Vec<String>;
    /// Map one JSON line from the harness to zero or more events.
    fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>);
    /// Models this harness can run on the computer, with their reasoning efforts. Blocking.
    /// Err explains why the list could not be read (e.g. not signed in).
    fn models(
        &self,
        pc: &Computer,
        home: Option<&std::path::Path>,
    ) -> Result<Vec<ModelOption>, String>;
    /// Whether a session keeps the system prompt it started with: a later one never reaches the
    /// model, so what the user changed since has to come with the turn.
    fn keeps_first_system_prompt(&self) -> bool {
        false
    }

    /// Which figures of `AgentEvent::Usage` go on counting when a session is resumed.
    fn running_totals(&self) -> RunningTotals {
        RunningTotals::default()
    }
    /// Where the program keeps the files of a session, below the home of an Orbi: "Chat leeren"
    /// deletes them (`sessions::delete`). Only names that hold the whole session id.
    fn sessions(&self) -> &'static [Place] {
        &[]
    }
    /// The prompt that sums up a session (`compaction.rs`), with what the summary has to keep. `None`:
    /// the program does that by itself, or not at all, and nobody hears when. One that has it reports
    /// every summary as `AgentEvent::Compacted`.
    fn compact_prompt(&self, _keep: &str) -> Option<String> {
        None
    }
    /// Whether the harness has a fast mode that `RunInput::fast` switches on.
    fn fast(&self) -> bool {
        false
    }
    /// Arguments for one plain answer to `prompt` on `model`: no tools, no session, no hook,
    /// nothing saved. `effort` is one of the model's own efforts, `None` = the default.
    /// `None` where the harness cannot run like that.
    fn oneshot_args(
        &self,
        _model: &str,
        _effort: Option<&str>,
        _prompt: &str,
    ) -> Option<Vec<String>> {
        None
    }
    /// Changes `oneshot_args` for a server straight on a Mac (ADR 38): the program runs in OrbitBot's
    /// sandbox, and `env` (`App::program_env`) names the file with its API key instead of the key.
    fn oneshot_on_mac(&mut self, _args: &mut Vec<String>, _env: &[(String, String)]) {}

    /// Whether the run has failed for good although the program goes on trying. Its error is out already.
    fn gave_up(&self) -> bool {
        false
    }

    /// Whether a tool that has to ask first (a shell command, writing a file) has worked in this run.
    /// Only a success counts: a refused or failed call says nothing about the hook.
    fn acted(&self) -> bool {
        false
    }
}

#[derive(Clone, serde::Serialize)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    /// Efforts this model accepts. Empty = no effort setting.
    pub efforts: Vec<String>,
    /// Other names the harness accepts for this model (e.g. "opus").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// The small model of a list for onboarding: Haiku, else what is comparable. A list has the newest first.
pub fn small_model(models: &[ModelOption]) -> Option<&ModelOption> {
    ["haiku", "luna", "flash", "mini"]
        .iter()
        .find_map(|name| models.iter().find(|m| m.id.contains(name)))
        // Antigravity offers one family only: then it is that one.
        .or(models.first().filter(|_| models.len() == 1))
}

/// The middle model of a list: Sonnet of Claude Code, Sol of Codex. A list has the newest first.
pub fn middle_model(models: &[ModelOption]) -> Option<&ModelOption> {
    ["sonnet", "-sol"]
        .iter()
        .find_map(|name| models.iter().find(|m| m.id.contains(name)))
}

/// Whether this model id or alias names a small model, whatever program runs it. ("mini" alone
/// is also in "gemini".)
pub fn is_small(model: &str) -> bool {
    ["haiku", "luna", "flash", "-mini"]
        .iter()
        .any(|name| model.contains(name))
}

/// The lowest effort this model knows, `None` when it has no effort setting.
pub fn lowest_effort(model: &ModelOption) -> Option<&str> {
    ["none", "minimal", "low", "medium", "high"]
        .into_iter()
        .find(|effort| model.efforts.iter().any(|e| e == effort))
}

pub const NAMES: [&str; 4] = ["claude", "codex", "cursor", "antigravity"];

pub fn get(name: &str) -> Option<Box<dyn Adapter>> {
    match name {
        "claude" => Some(Box::new(claude::Claude::default())),
        "codex" => Some(Box::new(codex::Codex::default())),
        "cursor" => Some(Box::new(cursor::Cursor::default())),
        "antigravity" => Some(Box::new(antigravity::Antigravity::default())),
        _ => None,
    }
}

/// Why a run was cut short.
pub type AbortReason = Option<&'static str>;

/// How long a run that is being ended still waits for a computer that does not answer.
#[cfg(not(test))]
const END_PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);
#[cfg(test)]
const END_PATIENCE: std::time::Duration = std::time::Duration::from_secs(1);

/// What `work` on the computer brings. `None`: the run was ended meanwhile (Stop, a new message) and the
/// computer still gave no answer; the Orbi goes on without it.
pub(crate) async fn unless_ended<T>(
    mut work: tokio::task::JoinHandle<T>,
    mut abort: watch::Receiver<AbortReason>,
) -> Option<Result<T, tokio::task::JoinError>> {
    let ended = async {
        if abort.wait_for(Option::is_some).await.is_err() {
            std::future::pending::<()>().await; // nobody can end it any more
        }
        tokio::time::sleep(END_PATIENCE).await;
    };
    tokio::select! {
        biased;
        done = &mut work => Some(done),
        () = ended => None,
    }
}

/// Runs the harness on the computer, calling `emit` for every event, until it exits or `abort` fires.
pub async fn run(
    mut adapter: Box<dyn Adapter>,
    input: RunInput,
    pc: &Computer,
    bot_id: &str,
    abort: watch::Receiver<AbortReason>,
    mut emit: impl FnMut(AgentEvent),
) {
    // Preparing may run `docker exec` or `ssh` and waits for it: keep it off the async threads.
    let (mut adapter, input, prepared) = {
        let (pc, bot_id) = (pc.clone(), bot_id.to_string());
        let ending = abort.clone();
        let preparing = tokio::task::spawn_blocking(move || {
            let prepared = pc.prepare_alone(
                &bot_id,
                || ending.borrow().is_some(),
                || guard::clean(&pc, &bot_id).and_then(|()| adapter.prepare(&input, &pc, &bot_id)),
            );
            (adapter, input, prepared)
        });
        match unless_ended(preparing, abort.clone()).await {
            None => return,
            Some(Ok(done)) => done,
            Some(Err(e)) => {
                return emit(AgentEvent::Error(format!("Couldn't prepare the run: {e}")));
            }
        }
    };
    if let Err(e) = prepared {
        if abort.borrow().is_some() {
            return; // it was ended, nothing failed
        }
        return emit(AgentEvent::Error(format!(
            "Couldn't prepare {}: {e}",
            adapter.bin()
        )));
    }
    let mut out = Vec::new();
    let args = adapter.args(&input, &mut out);
    out.drain(..).for_each(&mut emit);

    // On an SSH computer this first copies the environment over ssh, which blocks.
    let built = {
        let (pc, bin, env, bot_id) = (
            pc.clone(),
            adapter.bin().to_string(),
            input.env.clone(),
            bot_id.to_string(),
        );
        tokio::task::spawn_blocking({
            let args = args.clone();
            move || pc.harness_command(&bin, &args, &env, &bot_id)
        })
        .await
    };
    let Ok(built) = built else {
        return emit(AgentEvent::Error(format!(
            "Couldn't start {}",
            adapter.bin()
        )));
    };
    watch(
        adapter.as_mut(),
        built,
        abort,
        Some(&input.hook_asked),
        emit,
    )
    .await;
}

/// The programs (`Adapter::bin`) whose hook has not been seen working in a real run yet. There a
/// tool that worked unasked is said in the chat (`App::say_unchecked`) and the run goes on; every
/// other program is stopped. Once the real test of a program passed, take it off this list.
const WARNS_ONLY: &[&str] = &["codex", "cursor-agent"];

/// Ends a run whose program used a tool without ever asking: then its hook is off or broken, and
/// nothing it does is checked. `errors::Kind::Unchecked` says it to the user.
pub const UNCHECKED: &str = "OrbitBot: the program used tools without asking first";

/// `hook` for a program that goes on when its hook fails: Claude Code and Codex stop a tool only for exit
/// code 2 and run it when `botctl` is missing or crashes (*measured* with 2.1.352 and 0.180.0).
fn closed(hook: &str) -> String {
    format!("{hook} || exit 2")
}

/// Starts a built harness command, maps its JSON lines through `adapter` and calls `emit`, until
/// it exits or `abort` fires (then the whole process group is stopped).
pub async fn stream(
    adapter: &mut dyn Adapter,
    built: std::process::Command,
    abort: watch::Receiver<AbortReason>,
    emit: impl FnMut(AgentEvent),
) {
    watch(adapter, built, abort, None, emit).await;
}

/// `asked`: whether the approval hook has asked. `None` for a call without tools and hook.
async fn watch(
    adapter: &mut dyn Adapter,
    built: std::process::Command,
    mut abort: watch::Receiver<AbortReason>,
    asked: Option<&Asked>,
    mut emit: impl FnMut(AgentEvent),
) {
    let mut out = Vec::new();
    let mut cmd = tokio::process::Command::from(built);
    let spawned = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0) // own group, so stop kills the whole tree
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            return emit(AgentEvent::Error(format!(
                "Couldn't start {}: {e}",
                adapter.bin()
            )));
        }
    };
    let pid = child.id();

    // Only the end of stderr is ever shown, so keep just that, however long the run is.
    // Shared, so it is there even when a background child keeps the pipe open.
    let mut stderr = child.stderr.take().unwrap();
    let stderr_tail = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let mut stderr_task = tokio::spawn({
        let tail = stderr_tail.clone();
        async move {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = stderr.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut tail = tail.lock().unwrap_or_else(|e| e.into_inner());
                tail.extend_from_slice(&chunk[..n]);
                if tail.len() > STDERR_KEPT * 2 {
                    let cut = tail.len() - STDERR_KEPT;
                    tail.drain(..cut);
                }
            }
        }
    });

    // JSON lines. Split only on "\n": some harnesses put U+2028 inside JSON strings.
    let mut lines = BufReader::new(child.stdout.take().unwrap()).split(b'\n');
    let mut saw_error = false;
    let mut aborted = false;
    let mut warned = false;
    let mut kill_task = None;
    // After an abort or the program's end the pipe may stay open (a background child inherited
    // it). After the end every line allows a little more time, up to `read_until`.
    let mut give_up_at = None;
    let mut read_until = None;
    loop {
        tokio::select! {
            line = lines.next_segment() => match line {
                Ok(Some(bytes)) => {
                    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
                    adapter.on_event(&v, &mut out);
                    for e in out.drain(..) {
                        saw_error |= matches!(e, AgentEvent::Error(_) | AgentEvent::Limit { .. });
                        emit(e);
                    }
                    let unchecked = adapter.acted()
                        && asked.is_some_and(|asked| !asked.load(std::sync::atomic::Ordering::SeqCst));
                    let ends = unchecked && !WARNS_ONLY.contains(&adapter.bin());
                    if ends && !aborted {
                        saw_error = true;
                        emit(AgentEvent::Error(UNCHECKED.into()));
                    } else if unchecked && !ends && !warned {
                        warned = true;
                        emit(AgentEvent::Unchecked);
                    }
                    if (adapter.gave_up() || ends) && !aborted {
                        aborted = true;
                        give_up_at.get_or_insert(tokio::time::Instant::now() + ABORT_GRACE);
                        kill_task = pid.map(stop_group);
                    }
                    if let Some(until) = read_until {
                        give_up_at = Some((tokio::time::Instant::now() + DRAIN_IDLE).min(until));
                    }
                }
                _ => break,
            },
            _ = child.wait(), if read_until.is_none() => {
                let now = tokio::time::Instant::now();
                read_until = Some(now + ABORT_GRACE);
                give_up_at = Some(now + DRAIN_IDLE);
            }
            _ = abort.wait_for(|r| r.is_some()), if !aborted => {
                aborted = true;
                give_up_at.get_or_insert(tokio::time::Instant::now() + ABORT_GRACE);
                kill_task = pid.map(stop_group);
            }
            _ = tokio::time::sleep_until(give_up_at.unwrap_or_else(tokio::time::Instant::now)), if give_up_at.is_some() => break,
        }
    }
    // A normal end may take its time (a harness flushing its session); only an aborted run
    // is cut off.
    let status = if aborted {
        match tokio::time::timeout(ABORT_GRACE, child.wait()).await {
            Ok(status) => status,
            Err(_) => Err(std::io::Error::other("did not exit")),
        }
    } else {
        // The output is closed, but the process may still be flushing. A Stop pressed now must
        // still end it.
        tokio::select! {
            status = child.wait() => status,
            stopped = async { abort.wait_for(|r| r.is_some()).await.is_ok() } => {
                if stopped {
                    aborted = true;
                    kill_task = pid.map(stop_group);
                }
                match tokio::time::timeout(ABORT_GRACE, child.wait()).await {
                    Ok(status) => status,
                    Err(_) => Err(std::io::Error::other("did not exit")),
                }
            }
        }
    };
    if let Some(task) = kill_task {
        // The leader is reaped: finish off its group now and drop the delayed kill, which
        // could hit an unrelated process that got the same pid since.
        task.abort();
        if let Some(pid) = pid {
            kill_group(pid, "KILL");
        }
    }
    if tokio::time::timeout(std::time::Duration::from_secs(2), &mut stderr_task)
        .await
        .is_err()
    {
        stderr_task.abort();
    }
    let stderr = {
        let tail = stderr_tail.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&tail[tail.len().saturating_sub(STDERR_KEPT)..]).into_owned()
    };
    let ok = status.as_ref().is_ok_and(|s| s.success());
    if !ok && !saw_error && !aborted {
        let tail: Vec<&str> = stderr.trim().lines().rev().take(3).collect();
        let msg = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        emit(failure(if msg.is_empty() {
            format!(
                "{} exited with {}",
                adapter.bin(),
                status.map(|s| s.to_string()).unwrap_or_default()
            )
        } else {
            msg
        }));
    }
}

/// The part of a run's stderr that is kept for the error message.
const STDERR_KEPT: usize = 16 * 1024;
/// How long to wait for another line once the program has ended but its output is still open.
const DRAIN_IDLE: std::time::Duration = std::time::Duration::from_millis(1500);
/// How long a stopped run may take to close its pipes and exit.
#[cfg(not(test))]
const ABORT_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(test)]
const ABORT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Asks the program and what it started to end, and ends them after five seconds.
fn stop_group(pid: u32) -> tokio::task::JoinHandle<()> {
    kill_group(pid, "TERM");
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        kill_group(pid, "KILL");
    })
}

// shortcut: on SSH computers this kills the local ssh client; the remote harness may run on
// until it next writes. Wrap remote runs in a kill-on-hangup script if stops must be instant.
fn kill_group(pid: u32, signal: &str) {
    let _ = std::process::Command::new("kill")
        .args([format!("-{signal}"), "--".into(), format!("-{pid}")])
        .stderr(Stdio::null())
        .status();
}

/// One short line describing a tool call, for the "working" status.
pub fn describe(input: &Value) -> String {
    let v = [
        "command",
        "cmd",
        "file_path",
        "path",
        "url",
        "query",
        "pattern",
        "description",
    ]
    .iter()
    .find_map(|k| input.get(*k));
    let s = match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    };
    short(&s)
}

/// A harness failure: a usage or rate limit becomes `Limit`, anything else `Error`. Every
/// adapter reports its failures through this, so a limit never looks like a broken task or
/// like the end of the context window.
pub fn failure(message: impl Into<String>) -> AgentEvent {
    let message = message.into();
    match limit_retry_at(&message, chrono::Local::now()) {
        Some(retry_at) => {
            // The provider's own words, for the operator: new wordings extend the parser.
            warn!("adapters", "Provider limit ({retry_at:?}): {message}");
            AgentEvent::Limit { retry_at }
        }
        None => AgentEvent::Error(message),
    }
}

/// None = not a limit. Some(None) = a limit without a time; Some(Some(ms)) = when it lifts.
/// The wording comes from real messages: Codex ("You’ve hit your usage limit … try again at
/// 9:30 AM" / "… in 2 days 3 hours"), Claude Code ("Claude AI usage limit reached|<epoch>",
/// "5-hour limit reached ∙ resets 3am", "Session limit reached ∙ resets 4pm"), Cursor and
/// Gemini ("RESOURCE_EXHAUSTED", "Quota exceeded", "429 Too Many Requests").
pub fn limit_retry_at(message: &str, now: chrono::DateTime<chrono::Local>) -> Option<Option<i64>> {
    use chrono::Duration;
    let lower = message.to_lowercase();
    // No limit that passes: waiting would never end.
    if crate::errors::out_of_credit(&lower) {
        return None;
    }
    let limit = [
        "usage limit",
        "rate limit",
        "rate_limit",
        "ratelimit",
        "hit your limit",
        "out of usage credits",
        "weekly limit",
        "limit reached",
        "quota",
        "resource_exhausted",
        "resource exhausted",
        "too many requests",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
        || hit_your_limit(&lower);
    if !limit || lower.contains("context") {
        return None;
    }
    // Claude Code's "…|1751716800" (seconds).
    if let Some((_, epoch)) = message.rsplit_once('|')
        && let Ok(seconds) = epoch.trim().parse::<i64>()
        && seconds > 1_000_000_000
    {
        return Some(Some(seconds * 1000));
    }
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '∙' | '·'))
        .filter(|w| !w.is_empty())
        .collect();
    // "try again in 2 days 3 hours 5 minutes", "resets in 2h 30m", "retry after 30 seconds".
    if let Some(at) = words.windows(2).position(|w| {
        matches!(w[0], "again" | "resets" | "reset" | "retry") && matches!(w[1], "in" | "after")
    }) {
        let mut total = Duration::zero();
        let mut number: Option<i64> = None;
        for word in &words[at + 2..] {
            let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
            let unit = word
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_end_matches('.');
            if !digits.is_empty() {
                number = digits.parse().ok();
            }
            let Some(n) = number else { break };
            let step = match unit {
                "" => continue,
                u if u.starts_with('d') => Duration::days(n),
                u if u.starts_with('h') => Duration::hours(n),
                u if u.starts_with("mi") || u == "m" => Duration::minutes(n),
                u if u.starts_with('s') => Duration::seconds(n),
                _ => break,
            };
            total += step;
            number = None;
        }
        if total > Duration::zero() {
            return Some(Some((now + total).timestamp_millis()));
        }
    }
    // "try again at 4:30 PM", "resets 3am", "reset at 16:30": the next time it is that o'clock.
    // Weekly limits name the day too: "resets Dec 4, 3pm", "resets Mon 10am",
    // "try again at 9:30 AM on 5 Dec", "try again at Dec 5th, 2026 3:04 PM". A reset phrase
    // beats a bare "at" ("Weekly limit reached at 8am. Resets Fri 3pm" ends on Friday).
    let reset_phrase = |at: usize| {
        matches!(words[at], "resets" | "reset")
            || (words[at] == "at" && at > 0 && matches!(words[at - 1], "again" | "retry"))
    };
    for phrases in [true, false] {
        for at in (0..words.len())
            .filter(|&at| (reset_phrase(at) == phrases) && (phrases || words[at] == "at"))
        {
            match reset_moment(&words[at + 1..], now) {
                Some(Some(when)) => return Some(Some(when.timestamp_millis())),
                Some(None) => return Some(None),
                None => {}
            }
        }
    }
    Some(None)
}

/// "You've hit your 5-hour limit", "you've reached your Opus session limit": "hit/reached your"
/// with up to three words before "limit" (Claude Code names the kind of limit in between).
fn hit_your_limit(lower: &str) -> bool {
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).enumerate().any(|(at, w)| {
        matches!(w[0], "hit" | "reached")
            && w[1] == "your"
            && words[at + 2..]
                .iter()
                .take(4)
                .any(|word| matches!(*word, "limit" | "limits"))
    })
}

/// The moment the words after "at"/"resets" name, up to the end of that sentence: a clock time
/// and optionally a date ("dec 4", "5th dec", "2026"), a weekday and "UTC"/"GMT". A time alone
/// is its next occurrence, a weekday its next one; one that has just passed is a minute from now.
/// None = no moment in these words;
/// Some(None) = a moment that is not believable as a reset (see below), so retry with backoff.
fn reset_moment(
    words: &[&str],
    now: chrono::DateTime<chrono::Local>,
) -> Option<Option<chrono::DateTime<chrono::Local>>> {
    use chrono::{Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    const DAYS: [&str; 7] = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    // "dec", "sept", "thurs", "monday": a prefix of the full name, never "monthly" or "maybe".
    let named = |names: &[&str], word: &str| {
        (word.len() >= 3)
            .then(|| names.iter().position(|n| n.starts_with(word)))
            .flatten()
    };
    let (mut clock, mut month, mut day, mut year, mut weekday) = (None, None, None, None, None);
    let mut utc = false;
    let mut i = 0;
    while let Some(raw) = words.get(i) {
        let end = raw.ends_with('.') && !matches!(*raw, "a.m." | "p.m.");
        let word = raw.trim_end_matches('.');
        let next_ampm = words
            .get(i + 1)
            .map(|w| w.replace('.', ""))
            .filter(|w| matches!(w.as_str(), "am" | "pm"));
        let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
        let suffix = &word[digits.len()..];
        if clock.is_none()
            && !digits.is_empty()
            && (word.contains(':') || next_ampm.is_some() || matches!(suffix, "am" | "pm"))
        {
            let text = format!("{word}{}", next_ampm.as_deref().unwrap_or(""));
            let (pm, am) = (text.ends_with("pm"), text.ends_with("am"));
            let text = text.trim_end_matches("am").trim_end_matches("pm");
            let (h, m) = text.split_once(':').unwrap_or((text, "0"));
            let (mut h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
            if pm && h < 12 {
                h += 12;
            }
            if am && h == 12 {
                h = 0;
            }
            clock = Some(NaiveTime::from_hms_opt(h, m, 0)?);
            i += usize::from(next_ampm.is_some());
        } else if matches!(word, "utc" | "gmt") {
            utc = true;
        } else if let Some(m) = named(&MONTHS, word) {
            month = Some(m as u32 + 1);
        } else if let Some(d) = named(&DAYS, word) {
            weekday = Some(d as u32);
        } else if digits.len() == 4 && suffix.is_empty() {
            year = digits.parse::<i32>().ok();
        } else if (1..=2).contains(&digits.len())
            && matches!(suffix, "" | "st" | "nd" | "rd" | "th")
        {
            day = digits.parse::<u32>().ok();
        } else if !matches!(word, "on" | "at" | "the" | "of") {
            break;
        }
        i += 1;
        if end {
            break;
        }
    }
    let clock = match (clock, month.is_some() || weekday.is_some()) {
        (Some(clock), _) => clock,
        (None, true) => NaiveTime::MIN,
        (None, false) => return None,
    };
    // shortcut: only UTC/GMT are zones; a named zone like "(Europe/Berlin)" stays server-local
    // time (no chrono-tz), upgrade when the zones differ in practice.
    let resolve = |date: NaiveDate| {
        let at = date.and_time(clock);
        if utc {
            return Some(Utc.from_utc_datetime(&at).with_timezone(&chrono::Local));
        }
        // A wall-clock time inside a spring-forward gap does not exist: take the hour after.
        let local = |t| chrono::Local.from_local_datetime(&t).earliest();
        local(at).or_else(|| local(at + Duration::hours(1)))
    };
    let today = if utc {
        now.with_timezone(&Utc).date_naive()
    } else {
        now.date_naive()
    };
    // The next moment on `today + ahead` or a `period` (in days) later. A provider names only the
    // minute, so the limit can last some seconds longer: one that has just passed (also last
    // evening's "11:59 PM") is still this one, not the one a day or a week later.
    let next = |ahead: i64, period: i64| {
        let this = resolve(today + Duration::days(ahead))?;
        let before = resolve(today + Duration::days(ahead - period));
        let just_passed =
            |t: chrono::DateTime<chrono::Local>| t <= now && now - t <= Duration::minutes(2);
        if just_passed(this) || before.is_some_and(just_passed) {
            Some(now + Duration::minutes(1))
        } else if this <= now {
            resolve(today + Duration::days(ahead + period))
        } else {
            Some(this)
        }
    };
    // Day arithmetic is on the date, never on a local DateTime: that would shift across DST.
    let when = if let (Some(month), Some(day)) = (month, day) {
        let on = |y| NaiveDate::from_ymd_opt(y, month, day).and_then(resolve);
        match year {
            Some(y) => on(y),
            None => {
                // A limit lifts within days, a month at most. A date without year that passed
                // less than 2 days ago is over already, and one more than 62 days ahead is no
                // reset ("Nov 2" in late November would mean waiting a year): both go to the
                // caller as Some(None), a limit without time.
                let this = on(today.year());
                let over = this.is_some_and(|t| t <= now && now - t < Duration::days(2));
                let near = |d: Option<chrono::DateTime<chrono::Local>>| {
                    d.filter(|d| *d > now && *d - now <= Duration::days(62))
                };
                if over {
                    None
                } else {
                    near(this).or_else(|| near(on(today.year() + 1)))
                }
            }
        }
    } else if let Some(weekday) = weekday {
        let ahead = (weekday + 7 - today.weekday().num_days_from_monday()) % 7;
        next(i64::from(ahead), 7)
    } else {
        next(0, 1)
    };
    Some(when)
}

/// `model-high` → (`model`, `high`): a model id that names its effort (Cursor lists them so,
/// Antigravity too). A `-fast` suffix is ignored.
pub(super) fn effort_variant(id: &str) -> Option<(&str, &str)> {
    let without_fast = id.strip_suffix("-fast").unwrap_or(id);
    let (base, effort) = without_fast.rsplit_once('-')?;
    // Not "max": "gpt-5.1-codex-max" is a model name, not a level.
    matches!(effort, "minimal" | "low" | "medium" | "high" | "xhigh").then_some((base, effort))
}

pub fn short(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect()
}

pub fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn computer_script(pc: &Computer, bot_id: &str, script: &str) -> Result<String, String> {
    let command = pc.command("sh", &["-c".into(), script.into()], &[], Some(bot_id));
    let output = output_within(command, std::time::Duration::from_secs(60))
        .map_err(|e| format!("couldn't run hook setup: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "hook setup failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn read_computer_file(pc: &Computer, bot_id: &str, path: &str) -> Result<Option<String>, String> {
    let id = new_uuid();
    let path = quote(path);
    // Only a plain file is read (a pipe would block). One that cannot be read counts as empty.
    // The end mark (twice: no file) tells an empty file from a script that did not run (a stopped Orbi).
    let script = format!(
        "if [ -f {path} ]; then head -c {HOOKS_LIMIT} {path} 2>/dev/null; \
         elif [ ! -e {path} ]; then printf '%s' {id}; fi; printf '%s' {id}"
    );
    let output = computer_script(pc, bot_id, &script)?;
    let text = output
        .strip_suffix(&id)
        .ok_or("couldn't read hook configuration")?;
    Ok((text != id).then(|| text.into()))
}

/// The most of a hook configuration that is read. It is written back as one argument (128 KiB).
const HOOKS_LIMIT: usize = 64 * 1024;

/// Writes OrbitBot's hooks as the only ones of a hook configuration. The Orbi can write the file:
/// whatever else was there stays beside it as `<path>.bak`, so no entry of another run decides.
fn write_hooks(pc: &Computer, bot_id: &str, path: &str, hooks: &Value) -> Result<(), String> {
    let contents = format!("{}\n", serde_json::to_string_pretty(hooks).unwrap());
    if read_computer_file(pc, bot_id, path)?.is_some_and(|old| old != contents) {
        warn!("adapters", "{bot_id}: other hooks in {path} kept as .bak");
        guard::set_aside(pc, bot_id, path)?;
    }
    write_computer_files(pc, bot_id, &[(path.into(), contents)])
}

fn write_computer_files(
    pc: &Computer,
    bot_id: &str,
    files: &[(String, String)],
) -> Result<(), String> {
    let mut script = "set -eu\n".to_string();
    for (path, contents) in files {
        let parent = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.to_str())
            .ok_or("hook configuration has no parent directory")?;
        // Something else in the place of the folder or the file: kept as .bak. (`mv` onto a folder
        // would move the file into it.)
        let (parent, target) = (quote(parent), quote(path));
        script.push_str(&format!(
            "if [ ! -d {parent} ] && {{ [ -e {parent} ] || [ -L {parent} ]; }}; then rm -rf {parent}.bak; mv -f {parent} {parent}.bak; fi\n\
             if [ -d {target} ]; then rm -rf {target}.bak; mv -f {target} {target}.bak; fi\n\
             mkdir -p {parent}\n"
        ));
        script.push_str(&format!("tmp={}.orbitbot.$$.tmp\n", quote(path)));
        script.push_str(&format!("printf '%s' {} > \"$tmp\"\n", quote(contents)));
        script.push_str("chmod 0600 \"$tmp\"\n");
        script.push_str(&format!("mv -f \"$tmp\" {}\n", quote(path)));
    }
    let marker = "orbitbot-files-written";
    script.push_str(&format!("printf '%s' '{}'\n", quote(marker)));
    if computer_script(pc, bot_id, &script)? == marker {
        Ok(())
    } else {
        Err("couldn't write hook configuration".into())
    }
}

pub fn new_uuid() -> String {
    let mut b = crate::random_bytes(16);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = crate::hex(&b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

#[cfg(test)]
pub fn feed(adapter: &mut dyn Adapter, lines: &str) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    for l in lines.lines().filter(|l| !l.trim().is_empty()) {
        adapter.on_event(&serde_json::from_str(l).unwrap(), &mut out);
    }
    out
}

#[cfg(test)]
pub fn input() -> RunInput {
    RunInput {
        prompt: "@hi".into(),
        system: "SYS".into(),
        session_id: None,
        model: Some("m".into()),
        effort: None,
        fast: false,
        brake: true,
        env: vec![],
        state_dir: "/s".into(),
        hook: ("/bin/botctl check-tool".into(), 1860),
        hook_asked: Asked::default(),
        on_mac: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_and_small_models_are_told_by_name_and_efforts_from_the_bottom() {
        let model = |id: &str, efforts: &[&str]| ModelOption {
            id: id.into(),
            label: id.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            aliases: vec![],
        };
        let list = [
            model("claude-opus-5-6[1m]", &[]),
            model("claude-sonnet-5-6", &[]),
            model("claude-sonnet-5", &[]),
        ];
        assert_eq!(middle_model(&list).unwrap().id, "claude-sonnet-5-6");
        let codex = [model("gpt-6.2", &[]), model("gpt-6.2-sol", &[])];
        assert_eq!(middle_model(&codex).unwrap().id, "gpt-6.2-sol");
        assert!(middle_model(&codex[..1]).is_none());
        for small in ["haiku", "claude-haiku-5-5", "gpt-6-luna", "gemini-4-flash"] {
            assert!(is_small(small), "{small}");
        }
        for big in [
            "sonnet",
            "gemini-4-pro",
            "gpt-6.2-sol",
            "claude-opus-5-6[1m]",
        ] {
            assert!(!is_small(big), "{big}");
        }
        assert_eq!(lowest_effort(&model("a", &["high", "low"])), Some("low"));
        assert_eq!(
            lowest_effort(&model("a", &["low", "minimal"])),
            Some("minimal")
        );
        assert_eq!(lowest_effort(&model("a", &[])), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_that_gave_up_ends_with_one_error() {
        let mut claude = claude::Claude::default();
        let env = [(claude::KEY_FILE_ENV.to_string(), "/k".to_string())];
        let mut args = ["--settings", "{}"].map(String::from).to_vec();
        claude.oneshot_on_mac(&mut args, &env);
        let retry = |n: u32| {
            format!(
                r#"echo '{{"type":"system","subtype":"api_retry","attempt":{n},"error_status":401}}'"#
            )
        };
        let script = format!("{}; {}; {}; sleep 60", retry(1), retry(3), retry(4));
        let mut sh = std::process::Command::new("sh");
        sh.args(["-c", &script]);
        let (_stop, stopped) = watch::channel(None);
        let mut events = vec![];
        let started = std::time::Instant::now();
        stream(&mut claude, sh, stopped, |e| events.push(e)).await;
        assert!(started.elapsed().as_secs() < 20);
        assert!(
            matches!(&events[..], [AgentEvent::Error(e)] if e.contains("401")),
            "{events:?}"
        );
    }

    #[test]
    fn onboarding_takes_the_newest_small_model() {
        let list = |ids: &[&str]| -> Vec<ModelOption> {
            ids.iter()
                .map(|id| ModelOption {
                    id: (*id).into(),
                    label: String::new(),
                    efforts: vec![],
                    aliases: vec![],
                })
                .collect()
        };
        let small = |ids: &[&str]| small_model(&list(ids)).map(|m| m.id.clone());
        let claude = small(&[
            "claude-opus-5-5[1m]",
            "claude-haiku-5-5",
            "claude-haiku-4-5",
        ]);
        assert_eq!(claude.as_deref(), Some("claude-haiku-5-5"));
        let codex = small(&["gpt-6.2-sol", "gpt-6-luna", "gpt-5.6-luna"]);
        assert_eq!(codex.as_deref(), Some("gpt-6-luna"));
        let google = small(&["gemini-4-hydrogen"]);
        assert_eq!(google.as_deref(), Some("gemini-4-hydrogen"));
        assert_eq!(small(&["gpt-6.2-sol", "gpt-6.2-astra"]), None);
    }

    #[test]
    fn usage_and_rate_limits_are_limits_with_their_end_and_nothing_else_is() {
        use chrono::TimeZone;
        let now = chrono::Local
            .with_ymd_and_hms(2026, 11, 30, 14, 0, 0)
            .unwrap();
        // h:m today (0) or tomorrow (1).
        let at = |h, m, days| {
            let date = now.date_naive() + chrono::Duration::days(days);
            chrono::Local
                .from_local_datetime(&date.and_hms_opt(h, m, 0).unwrap())
                .unwrap()
                .timestamp_millis()
        };
        // The next h:m UTC after now.
        let utc_at = |h, m| {
            use chrono::Utc;
            let today = now.with_timezone(&Utc).date_naive();
            let t = Utc.from_utc_datetime(&today.and_hms_opt(h, m, 0).unwrap());
            let t = if t <= now {
                t + chrono::Duration::days(1)
            } else {
                t
            };
            t.timestamp_millis()
        };
        let in_ms = |ms: i64| now.timestamp_millis() + ms;
        let on = |y, mo, d, h, m| {
            chrono::Local
                .with_ymd_and_hms(y, mo, d, h, m, 0)
                .unwrap()
                .timestamp_millis()
        };
        let cases: [(&str, Option<Option<i64>>); 40] = [
            // Claude Code names the limit between "your" and "limit" (live, 2026-12-10).
            (
                "You've hit your 5-hour limit · resets 9:50pm (Europe/Berlin)",
                Some(Some(at(21, 50, 0))),
            ),
            (
                "You've hit your Opus session limit · resets 3am",
                Some(Some(at(3, 0, 1))),
            ),
            ("You have hit your head on the door", None),
            // The extra credits of a Claude account (2.1.347): only with their end they are a pause.
            (
                "You're out of usage credits · resets 3:36pm (Europe/Berlin)",
                Some(Some(at(15, 36, 0))),
            ),
            (
                "You're out of usage credits · /usage-credits to buy more",
                None,
            ),
            ("You've hit your monthly spend limit", None),
            (
                "API Error: Usage credits required for 1M context · turn on usage credits at https://claude.ai/settings/usage (they take effect in a new session), or use --model to switch to standard context",
                None,
            ),
            (
                "You hit your spend cap set in your workspace. Increase your spend cap to continue.",
                None,
            ),
            // Weekly limits name the day (now is Monday, 30 Nov 2026, 14:00).
            (
                "Weekly limit reached ∙ resets Dec 4, 3pm (Europe/Berlin)",
                Some(Some(on(2026, 12, 4, 15, 0))),
            ),
            (
                "You've hit your weekly limit · resets Thu 10am",
                Some(Some(on(2026, 12, 3, 10, 0))),
            ),
            (
                "You've hit your weekly limit · resets Mon 10am",
                Some(Some(on(2026, 12, 7, 10, 0))),
            ),
            (
                "You've hit your usage limit. Try again at 9:30 AM on 5 Dec. Upgrade to Pro.",
                Some(Some(on(2026, 12, 5, 9, 30))),
            ),
            (
                "You've hit your usage limit. Try again at Dec 5th, 2026 3:04 PM.",
                Some(Some(on(2026, 12, 5, 15, 4))),
            ),
            // A date without year is a reset within ~2 months; otherwise it is no usable time.
            ("Weekly limit reached ∙ resets Nov 2, 9am", Some(None)),
            ("Weekly limit reached ∙ resets Nov 29, 9am", Some(None)),
            ("Weekly limit reached ∙ resets Feb 20, 9am", Some(None)),
            (
                "Weekly limit reached ∙ resets Jan 2, 9am",
                Some(Some(on(2027, 1, 2, 9, 0))),
            ),
            (
                "Weekly limit reached ∙ resets Dec 1, 9am",
                Some(Some(on(2026, 12, 1, 9, 0))),
            ),
            // The reset phrase wins over the time the limit was hit.
            (
                "Weekly limit reached at 8am. Resets Fri 3pm",
                Some(Some(on(2026, 12, 4, 15, 0))),
            ),
            (
                "Usage limit hit at 8am. Available again at 4pm",
                Some(Some(at(16, 0, 0))),
            ),
            // UTC/GMT is read; IANA names stay server-local.
            (
                "Session limit reached ∙ resets 4pm (UTC)",
                Some(Some(utc_at(16, 0))),
            ),
            (
                "Session limit reached ∙ resets 4pm GMT",
                Some(Some(utc_at(16, 0))),
            ),
            (
                "Opus weekly limit reached ∙ resets Dec 3",
                Some(Some(on(2026, 12, 3, 0, 0))),
            ),
            ("Monthly usage limit reached, resets monthly", Some(None)),
            // Codex, word for word from the live test (fixtures/fake_codex.sh).
            (
                "You’ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/settings/usage to purchase more credits or try again at 9:30 AM.",
                Some(Some(at(9, 30, 1))),
            ),
            (
                "You've hit your usage limit. Try again in 2 days 3 hours 5 minutes.",
                Some(Some(in_ms(((2 * 24 + 3) * 60 + 5) * 60_000))),
            ),
            (
                "Claude AI usage limit reached|1764511200",
                Some(Some(1_764_511_200_000)),
            ),
            ("5-hour limit reached ∙ resets 3am", Some(Some(at(3, 0, 1)))),
            (
                "Session limit reached ∙ resets 4pm (Europe/Berlin)",
                Some(Some(at(16, 0, 0))),
            ),
            (
                "You've hit your limit · resets 13:45",
                Some(Some(at(13, 45, 1))),
            ),
            (
                "rate limit exceeded, retry after 30 seconds",
                Some(Some(in_ms(30_000))),
            ),
            (
                "exceeded retry limit, last status: 429 Too Many Requests",
                Some(None),
            ),
            (
                "RESOURCE_EXHAUSTED: Quota exceeded for quota metric",
                Some(None),
            ),
            (
                "You exceeded your current quota, please check your plan and billing details. Please retry in 32s",
                Some(Some(in_ms(32_000))),
            ),
            // Not limits: the context window ends, the task fails, the credit is used up.
            ("Quota exceeded. Check your plan and billing details.", None),
            ("429 Too Many Requests: insufficient_quota", None),
            ("Credit balance is too low", None),
            ("context window limit reached", None),
            ("Prompt is too long", None),
            ("Invalid API key", None),
        ];
        for (message, expected) in cases {
            assert_eq!(limit_retry_at(message, now), expected, "{message}");
        }
        assert!(matches!(failure("Invalid API key"), AgentEvent::Error(_)));
        assert!(matches!(
            failure("Claude AI usage limit reached|1764511200"),
            AgentEvent::Limit { retry_at: Some(_) }
        ));
    }

    #[test]
    fn a_reset_minute_that_has_just_passed_is_not_the_next_day_or_week() {
        use chrono::{Duration, TimeZone};
        let at = |d, h, mi, s| {
            chrono::Local
                .with_ymd_and_hms(2026, 11, d, h, mi, s)
                .unwrap()
        };
        // 30 Nov 2026 is a Monday.
        for (message, now) in [
            ("try again at 8:47 PM.", at(23, 20, 47, 6)),
            ("try again at 8:47 PM.", at(23, 20, 48, 30)),
            ("try again at 11:59 PM.", at(24, 0, 0, 10)),
            ("resets Mon 10am", at(30, 10, 0, 6)),
            ("resets Sun 11:59 PM", at(30, 0, 0, 10)),
        ] {
            let text = format!("You've hit your usage limit · {message}");
            let when = limit_retry_at(&text, now).unwrap().unwrap();
            let wait = Duration::milliseconds(when - now.timestamp_millis());
            assert!(
                wait > Duration::zero() && wait <= Duration::minutes(2),
                "{message} at {now}: {wait}"
            );
        }
        // Longer ago it is the next one.
        let now = at(23, 14, 0, 0);
        assert_eq!(
            limit_retry_at("You've hit your limit · resets 13:45", now),
            Some(Some(at(24, 13, 45, 0).timestamp_millis()))
        );
    }

    #[test]
    fn a_reset_time_keeps_its_wall_clock_across_a_dst_change() {
        use chrono::{Datelike, TimeZone, Timelike};
        // Every day of 2026 (and so every DST change of the server's zone): 10am stays 10am.
        let mut day = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        while day.year() == 2026 {
            let now = chrono::Local
                .from_local_datetime(&day.and_hms_opt(14, 0, 0).unwrap())
                .earliest()
                .unwrap();
            for message in ["resets 10am", "resets Mon 10am", "resets Wed 10am"] {
                let message = format!("Weekly limit reached ∙ {message}");
                let when = limit_retry_at(&message, now).unwrap().unwrap();
                let when = chrono::Local.timestamp_millis_opt(when).unwrap();
                assert_eq!(
                    (when.hour(), when.minute()),
                    (10, 0),
                    "{message} from {now}"
                );
                assert!(when > now && when - now <= chrono::Duration::days(8));
            }
            day = day.succ_opt().unwrap();
        }
    }

    #[test]
    fn a_broken_hook_file_is_kept_as_bak_and_the_hook_is_written() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("orbitbot-hooks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let pc = Computer::parse(
            "local",
            root.display().to_string(),
            std::path::PathBuf::new(),
            0,
        )
        .unwrap();
        let mut input = input();
        input.state_dir = root.join("state").display().to_string();
        for (name, file) in [
            ("cursor", ".cursor/hooks.json"),
            ("antigravity", ".agents/hooks.json"),
        ] {
            let path = root.join(file);
            let bak = root.join(format!("{file}.bak"));
            let prepared = || {
                get(name).unwrap().prepare(&input, &pc, "b1").unwrap();
                let hooks: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                assert!(hooks.to_string().contains("botctl check-tool"), "{hooks}");
                hooks
            };
            prepared();
            assert!(!bak.exists());
            let huge = format!("{{\"x\":\"{}\"}}", "x".repeat(HOOKS_LIMIT));
            let mut broken = vec!["", "{not json", "[]", "null", "missing", &huge];
            if name == "cursor" {
                broken.extend(["{\"hooks\":[]}", "{\"hooks\":{\"preToolUse\":{}}}"]);
            }
            for text in broken {
                fs::write(&path, text).unwrap();
                prepared();
                assert_eq!(fs::read_to_string(&bak).unwrap(), text);
            }
            // A folder in the place of the file, and a file in the place of the folder.
            fs::remove_file(&path).unwrap();
            fs::create_dir(&path).unwrap();
            prepared();
            assert!(bak.is_dir());
            let folder = path.parent().unwrap();
            fs::remove_dir_all(folder).unwrap();
            fs::write(folder, "x").unwrap();
            prepared();
            // Hooks of others go, too.
            let mine = "{\"mine\":{\"a\":1}}";
            fs::write(&path, mine).unwrap();
            assert!(prepared().get("mine").is_none());
            assert_eq!(fs::read_to_string(&bak).unwrap(), mine);
        }
        fs::remove_dir_all(root).unwrap();
    }

    /// A harness that is a shell script, to test spawning, stderr and stopping.
    struct Script(&'static str);

    impl Adapter for Script {
        fn bin(&self) -> &'static str {
            "sh"
        }
        fn args(&mut self, _input: &RunInput, _out: &mut Vec<AgentEvent>) -> Vec<String> {
            vec!["-c".into(), self.0.into()]
        }
        fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
            out.push(AgentEvent::Text(e.to_string()));
        }
        fn models(
            &self,
            _pc: &Computer,
            _home: Option<&std::path::Path>,
        ) -> Result<Vec<ModelOption>, String> {
            Err("test".into())
        }
    }

    /// Like `Script`; a line `"ran"` is a command that worked.
    struct Acting(Script, bool, &'static str);

    impl Adapter for Acting {
        fn bin(&self) -> &'static str {
            self.2
        }
        fn args(&mut self, input: &RunInput, out: &mut Vec<AgentEvent>) -> Vec<String> {
            self.0.args(input, out)
        }
        fn on_event(&mut self, e: &Value, out: &mut Vec<AgentEvent>) {
            self.1 |= e == "ran";
            self.0.on_event(e, out);
        }
        fn acted(&self) -> bool {
            self.1
        }
        fn models(
            &self,
            _pc: &Computer,
            _home: Option<&std::path::Path>,
        ) -> Result<Vec<ModelOption>, String> {
            Err("test".into())
        }
    }

    #[tokio::test]
    async fn a_run_that_acts_without_asking_is_ended() {
        let run_as = async |bin: &'static str, script: &'static str, asked: Option<bool>| {
            let mut adapter = Acting(Script(script), false, bin);
            let mut built = std::process::Command::new("sh");
            built.args(["-c", script]);
            let asked = asked.map(|yes| Asked::new(yes.into()));
            let (_stop, stopped) = watch::channel(None);
            let mut events = Vec::new();
            watch(&mut adapter, built, stopped, asked.as_ref(), |e| {
                events.push(e)
            })
            .await;
            events
        };
        let run =
            async |script: &'static str, asked: Option<bool>| run_as("claude", script, asked).await;
        let text = |t: &str| AgentEvent::Text(format!("\"{t}\""));
        let script = "echo '\"ran\"'; sleep 1; echo '\"ran\"'; sleep 1; echo '\"end\"'";
        let started = std::time::Instant::now();
        assert_eq!(
            run(script, Some(false)).await,
            [text("ran"), AgentEvent::Error(UNCHECKED.into())],
            "once, and nothing after it"
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        let whole = [text("ran"), text("ran"), text("end")];
        assert_eq!(run(script, Some(true)).await, whole);
        // A one-off call has no tools and no hook.
        assert_eq!(run(script, None).await, whole);
        // Not proven in a real run yet: said once, and the run goes on.
        for &bin in WARNS_ONLY {
            assert_eq!(
                run_as(bin, script, Some(false)).await,
                [text("ran"), AgentEvent::Unchecked, text("ran"), text("end")]
            );
            assert_eq!(run_as(bin, script, Some(true)).await, whole);
        }
        // Nothing that has to ask worked.
        let harmless = "echo '\"looked\"'; echo '\"end\"'";
        assert_eq!(
            run(harmless, Some(false)).await,
            [text("looked"), text("end")]
        );
    }

    #[test]
    fn only_a_tool_that_asks_first_and_worked_counts_as_acting() {
        let table = [
            (
                "claude",
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"a","name":"Bash","input":{"command":"ls"}},{"type":"tool_use","id":"b","name":"Read","input":{}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"hook error"}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b","content":"x"}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"from-before","content":"x"}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"c","name":"Write","input":{}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"c","content":"ok"}]}}"#,
            ),
            (
                "codex",
                r#"{"type":"item.started","item":{"type":"command_execution","command":"ls","status":"in_progress"}}
{"type":"item.completed","item":{"type":"command_execution","command":"ls","status":"failed","exit_code":1}}
{"type":"item.completed","item":{"type":"web_search","query":"x"}}"#,
                r#"{"type":"item.completed","item":{"type":"command_execution","command":"ls","status":"completed","exit_code":0}}"#,
            ),
            (
                "cursor",
                r#"{"type":"tool_call","subtype":"started","tool_call":{"shellToolCall":{"args":{"command":"ls"}}}}
{"type":"tool_call","subtype":"completed","tool_call":{"shellToolCall":{"args":{},"result":{"rejected":{}}}}}
{"type":"tool_call","subtype":"completed","tool_call":{"readToolCall":{"args":{},"result":{"success":{}}}}}"#,
                r#"{"type":"tool_call","subtype":"completed","tool_call":{"shellToolCall":{"args":{},"result":{"success":{"exitCode":0}}}}}"#,
            ),
            (
                "antigravity",
                r#"{"event":"step_update","step_update":{"step_index":3,"state":"ACTIVE","step_type":"tool","tool_name":"run_command"}}
{"event":"step_update","step_update":{"step_index":3,"state":"ERROR","step_type":"tool","tool_name":"run_command"}}
{"event":"step_update","step_update":{"step_index":4,"state":"DONE","step_type":"tool","tool_name":"view_file"}}"#,
                r#"{"event":"step_update","step_update":{"step_index":5,"state":"DONE","step_type":"tool","tool_name":"run_command"}}"#,
            ),
        ];
        for (name, looks, acts) in table {
            let mut adapter = get(name).unwrap();
            feed(adapter.as_mut(), looks);
            assert!(!adapter.acted(), "{name}");
            feed(adapter.as_mut(), acts);
            assert!(adapter.acted(), "{name}");
        }
    }

    fn local() -> Computer {
        Computer::parse("local", "/tmp".into(), std::path::PathBuf::new(), 0).unwrap()
    }

    #[tokio::test]
    async fn huge_invalid_stderr_still_shows_the_real_reason() {
        let events = {
            let (_tx, rx) = watch::channel(None);
            let mut events = Vec::new();
            run(
                Box::new(Script(
                    "head -c 10000000 /dev/zero | tr '\\0' x >&2; echo >&2; printf '\\377real reason\\n' >&2; exit 1",
                )),
                input(),
                &local(),
                "b1",
                rx,
                |e| events.push(e),
            )
            .await;
            events
        };
        assert!(
            matches!(events.as_slice(), [AgentEvent::Error(m)] if m.contains("real reason")),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn a_background_child_holding_the_output_does_not_keep_the_run_working() {
        let started = std::time::Instant::now();
        let (_tx, rx) = watch::channel(None);
        let mut events = Vec::new();
        // 2000 lines fill the pipe, so some are still in it when the program has ended.
        run(
            Box::new(Script(
                "sleep 30 & i=0; while [ $i -lt 2000 ]; do echo \"$i\"; i=$((i+1)); done; echo 'real reason' >&2; exit 1",
            )),
            input(),
            &local(),
            "b1",
            rx,
            |e| events.push(e),
        )
        .await;
        assert!(started.elapsed() < std::time::Duration::from_secs(25));
        assert_eq!(events.len(), 2001);
        assert_eq!(events[1999], AgentEvent::Text("1999".into()));
        assert_eq!(events[2000], AgentEvent::Error("real reason".into()));
    }

    #[tokio::test]
    async fn stop_ends_a_run_that_closed_its_output_but_is_still_flushing() {
        let (tx, rx) = watch::channel(None);
        let started = std::time::Instant::now();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            tx.send_replace(Some("stopped"));
            tx
        });
        // Closes stdout (the reader sees the end), then keeps running.
        run(
            Box::new(Script("exec 1>&-; sleep 8")),
            input(),
            &local(),
            "b1",
            rx,
            |_| {},
        )
        .await;
        let _ = stopper.await;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn stop_ends_the_run_even_if_a_daemon_keeps_the_pipe_open() {
        let (tx, rx) = watch::channel(None);
        let started = std::time::Instant::now();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            tx.send_replace(Some("stopped"));
            tx
        });
        run(
            // Perl's POSIX::setsid: macOS ships no setsid tool.
            Box::new(Script(
                "perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' sleep 6 & sleep 6",
            )),
            input(),
            &local(),
            "b1",
            rx,
            |_| {},
        )
        .await;
        let _ = stopper.await;
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}
