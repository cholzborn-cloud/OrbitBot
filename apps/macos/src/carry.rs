//! Takes unsent texts along when a server gets another local port (`origin.rs`): the page keeps them in the
//! web view, separately for every address.
//!
//! A hidden window shows an empty page of the app at both addresses. Nothing is loaded from either port, so
//! whoever has the old one by now is neither asked nor told anything.

use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// The labels of the hidden windows start like this. No capability names them: their page may call nothing.
pub const LABEL: &str = "carry-";
const SCRIPT: &str = include_str!("carry.js");
/// The connect waits for this; the texts stay where they are when it takes longer.
const LIMIT: Duration = Duration::from_secs(5);

/// Copies the unsent texts from port `old` to port `new`. Never on the main thread.
pub fn over(app: &AppHandle, old: u16, new: u16) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let label = format!("{LABEL}{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (tell, loaded) = channel();
    let blank: Url = "about:blank".parse().map_err(|_| "no blank page")?;
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank))
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .on_page_load(move |_, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = tell.send(payload.url().port());
            }
        })
        .build()
        .map_err(|error| error.to_string())?;
    let result = copy(&window, &loaded, old, new);
    let _ = window.destroy();
    result
}

fn copy(
    window: &WebviewWindow,
    loaded: &Receiver<Option<u16>>,
    old: u16,
    new: u16,
) -> Result<(), String> {
    let end = Instant::now() + LIMIT;
    // The blank page of the start.
    wait(loaded, end)?;
    visit(window, loaded, old, end)?;
    let saved = run(window, &at(old, "take(localStorage)"), end)?;
    let Value::Object(texts) = &saved else {
        return Err("the old address is not readable".into());
    };
    if texts.is_empty() {
        return Ok(());
    }
    visit(window, loaded, new, end)?;
    match run(
        window,
        &at(new, &format!("put(localStorage, {saved})")),
        end,
    )? {
        Value::Bool(true) => Ok(()),
        _ => Err("the new address took nothing".into()),
    }
}

/// `call` of `carry.js`, only at the address of `port`; else `null`.
fn at(port: u16, call: &str) -> String {
    format!("location.origin === 'http://127.0.0.1:{port}' ? ({SCRIPT}\n).{call} : null")
}

fn visit(
    window: &WebviewWindow,
    loaded: &Receiver<Option<u16>>,
    port: u16,
    end: Instant,
) -> Result<(), String> {
    let address = format!("http://127.0.0.1:{port}/");
    window
        .with_webview(move |view| {
            if let Err(error) = crate::system::show_empty_page(view.inner(), &address) {
                eprintln!("{error}");
            }
        })
        .map_err(|error| error.to_string())?;
    while wait(loaded, end)? != Some(port) {}
    Ok(())
}

fn run(window: &WebviewWindow, script: &str, end: Instant) -> Result<Value, String> {
    let (tell, answer) = channel();
    window
        .eval_with_callback(script, move |result| {
            let _ = tell.send(result);
        })
        .map_err(|error| error.to_string())?;
    serde_json::from_str(&wait(&answer, end)?).map_err(|error| error.to_string())
}

fn wait<T>(from: &Receiver<T>, end: Instant) -> Result<T, String> {
    from.recv_timeout(end.saturating_duration_since(Instant::now()))
        .map_err(|_| "the hidden window did not answer".into())
}
