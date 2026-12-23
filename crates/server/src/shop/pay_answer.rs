//! The pure part of the pay container, shared by `pay_c.rs` and the docker integration test
//! (`tests/pay_container.rs` includes this file by path): the `docker run` and `docker exec`
//! argument lists and the reading of one `agent-browser batch --json` answer. A green run of that
//! test therefore proves the very flags and parsers the server uses, not a copy of them.
//! Depends on `serde_json` only.

// The docker test includes this file and does not use every item.
#![allow(dead_code)]

use serde_json::Value;

/// The browser session name inside the pay container.
pub const SESSION: &str = "pay";

/// The index of the click in batch two (four fills come first).
pub const CLICK_STEP: usize = 4;

/// The writable home of the pay container's user. `nobody` has the home `/nonexistent`, but
/// agent-browser and Chrome need one for their socket and profile; the image's `/tmp` is 1777.
pub const PAY_HOME: &str = "/tmp";

/// `docker run …` for a pay container: no socket, no mounts, no capabilities, not root, 1 CPU,
/// 1 GB, gone after 10 minutes.
pub fn run_args(name: &str, label: &str, image: &str) -> Vec<String> {
    [
        "run",
        "--detach",
        "--rm",
        "--name",
        name,
        "--label",
        &format!("orbitbot.pay={label}"),
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--user",
        "65534:65534",
        "--init",
        "--cpus",
        "1",
        "--memory",
        "1g",
        "--pids-limit",
        "256",
        "--env",
        &format!("HOME={PAY_HOME}"),
        "--env",
        &format!("TMPDIR={PAY_HOME}"),
        "--env",
        "AGENT_BROWSER_EXECUTABLE_PATH=/usr/local/bin/orbitbot-chrome",
        "--env",
        "AGENT_BROWSER_ARGS=--no-sandbox",
        image,
        "sleep",
        "600",
    ]
    .map(String::from)
    .to_vec()
}

/// `docker exec -i <c> agent-browser … batch --json --omit-command --bail`: the commands come on stdin, and
/// `--omit-command` (a batch option: agent-browser 0.45 refuses it before `batch`) keeps the reply from echoing them (they hold the card).
pub fn exec_args(name: &str) -> Vec<String> {
    [
        "exec",
        "-i",
        name,
        "agent-browser",
        "--session",
        SESSION,
        "batch",
        "--json",
        "--omit-command",
        "--bail",
    ]
    .map(String::from)
    .to_vec()
}

pub fn step_ok(step: &Value) -> bool {
    step.get("success") == Some(&Value::Bool(true)) && step.get("error").is_none_or(Value::is_null)
}

/// The text a `get` step returned, whichever key the program used.
pub fn step_text(step: &Value) -> Option<String> {
    for key in ["result", "data", "output", "value"] {
        match step.get(key) {
            Some(Value::String(s)) => return Some(s.clone()),
            Some(Value::Object(o)) => {
                for inner in ["text", "url", "value", "result"] {
                    if let Some(Value::String(s)) = o.get(inner) {
                        return Some(s.clone());
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// What the page says after the click.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub url: String,
    pub text: String,
}

/// How the second batch ended.
#[derive(Debug)]
pub enum Submitted {
    /// A step before the click failed: nothing was sent to the shop.
    Not(String),
    /// The click happened; this is the page afterwards.
    Page(Page),
    /// The click may or may not have happened and the page is unreadable: nobody knows.
    Unclear(String),
}

fn steps_of(stdout: &[u8]) -> Option<Vec<Value>> {
    match serde_json::from_slice::<Value>(stdout).ok()? {
        Value::Array(steps) => Some(steps),
        _ => None,
    }
}

/// Reads the answer of batch one: the text of the total.
pub fn read_total_from(stdout: &[u8]) -> Result<String, String> {
    let steps = steps_of(stdout).ok_or("Der Browser hat nicht geantwortet.")?;
    if steps.len() < 2 || !steps.iter().all(step_ok) {
        return Err("Die Kasse ließ sich nicht öffnen oder der Betrag nicht lesen.".into());
    }
    step_text(&steps[1]).ok_or_else(|| "Der Betrag stand nicht auf der Seite.".into())
}

/// Reads the answer of batch two.
pub fn submitted_from(stdout: &[u8], exited_ok: bool) -> Submitted {
    let Some(steps) = steps_of(stdout) else {
        return Submitted::Unclear("Keine Antwort vom Browser nach dem Bezahlen.".into());
    };
    // `--bail` stops at the first failure: the steps that ran are all there is.
    // Only a fill before the click that failed proves nothing was sent. A click that failed,
    // timed out or is missing may still have posted the form: that is "unclear", never "not sent".
    if steps.iter().take(CLICK_STEP).any(|s| !step_ok(s)) {
        return Submitted::Not("Ein Feld ließ sich nicht ausfüllen.".into());
    }
    if !steps.get(CLICK_STEP).is_some_and(step_ok) {
        return Submitted::Unclear("Der Klick auf Bezahlen wurde nicht bestätigt.".into());
    }
    let url = steps.get(CLICK_STEP + 2).and_then(step_text);
    let text = steps.get(CLICK_STEP + 3).and_then(step_text);
    match (url, text) {
        (Some(url), Some(text)) if exited_ok => Submitted::Page(Page { url, text }),
        (_, Some(text)) => Submitted::Page(Page {
            url: String::new(),
            text,
        }),
        _ => Submitted::Unclear("Die Seite nach dem Bezahlen war nicht lesbar.".into()),
    }
}

/// What the page after the click means.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Paid(Option<String>),
    Declined,
    /// 3-D Secure or a CAPTCHA: a person has to go on.
    NeedsPerson,
    Unknown,
}

/// Tells the page after the click apart by the words the shop writes (from its pay recipe).
/// Two answers at once is no answer. The order number is the word after the confirmation, at
/// most 40 characters.
pub fn classify_with(confirm: &str, declines: &[&str], waits: &[&str], page: &Page) -> Outcome {
    let all = format!("{}\n{}", page.url, page.text);
    let paid = all.contains(confirm);
    let declined = declines.iter().any(|m| all.contains(m));
    let wait = waits.iter().any(|m| all.contains(m));
    match (paid, declined, wait) {
        (true, false, false) => {
            let after = all
                .split_once(confirm)
                .map(|(_, rest)| rest.trim_start())
                .unwrap_or_default();
            let number: String = after
                .chars()
                .take(40)
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '#'))
                .collect();
            Outcome::Paid((!number.is_empty()).then_some(number))
        }
        (false, true, false) => Outcome::Declined,
        (false, false, true) => Outcome::NeedsPerson,
        _ => Outcome::Unknown,
    }
}
