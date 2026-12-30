//! Reads several pages at once, over one DevTools connection to the browser that is open anyway.
//!
//! `agent-browser` takes one command after the other, and a shop that never answers holds all of them for half a
//! minute. Here every page has a tab of its own in the background and its own time: a dead one ends alone. The page in
//! front, where the Orbi is, stays as it is. Before a page is asked for, and at every place it leads on to, `guard.rs`
//! says whether that is on the open internet.

use super::guard::{Leads, came_from_private};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tungstenite::{Error, Message, WebSocket};

/// As long as a start of Chrome may take (`mac_browser.rs`).
const START: Duration = Duration::from_secs(30);

/// What holds for all pages and for each one.
pub struct Limits {
    /// Pages open at the same time, in all and of one shop.
    pub at_once: usize,
    pub per_shop: usize,
    /// How long one page may take until it has its content, and then to say what it holds.
    pub page: Duration,
    pub read: Duration,
    /// After this no further page is opened.
    pub within: Duration,
    /// Between two looks at whether a page is there.
    pub look: Duration,
}

/// What became of one address.
#[derive(Debug, PartialEq)]
pub enum Page {
    /// What the script said; `None` when the page did not come or did not answer.
    Read(Option<Value>),
    /// It was not its turn in time.
    Late,
    /// It leads into a private or local network.
    Private,
    /// The browser or the tab was gone before this page had an end: it can be read another way.
    Lost,
}

/// What the caller adds.
pub struct Caller<'a> {
    /// The address of an empty tab, known to nobody else.
    pub mark: &'a str,
    /// Hears of every tab that was made.
    pub made: &'a mut dyn FnMut(&str),
    /// Where an address leads. It may block.
    pub leads: fn(&str) -> Leads,
    /// Since when the time runs.
    pub start: Instant,
}

/// The scripts: whether the page is there (`true`), and what it says.
pub struct Scripts<'a> {
    pub ready: &'a str,
    pub read: &'a str,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Waiting,
    /// The tab is made and entered.
    Opening,
    /// The page is on its way. Asked whether it is there, or asked again from then on.
    Coming {
        asked: bool,
        again: Instant,
    },
    Reading,
    Done,
}

struct Tab {
    step: Step,
    until: Instant,
    target: Option<String>,
    session: Option<String>,
    /// It died once and was opened again.
    again: bool,
    said: Page,
}

#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Tab,
    Enter,
    Ready,
    Read,
    Close,
    Other,
}

/// What the browser says.
enum Heard {
    Answer(usize, Asked, Value),
    /// A page is about to be asked for: `session`, and the event.
    Paused(String, Value),
    /// The head of an answer came.
    Came(String, Value),
    /// The tab is dead and answers nothing any more. Real Chrome does that now and then.
    Crashed(String),
}

struct Line {
    socket: WebSocket<TcpStream>,
    last: u64,
    open: HashMap<u64, (usize, Asked)>,
}

/// The shop of an address, as far as two pages of it would load the same server: `www.` and other names below the
/// domain are one shop.
fn shop(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("").to_lowercase();
    let host = host.split(':').next().unwrap_or("");
    let names: Vec<&str> = host.split('.').filter(|name| !name.is_empty()).collect();
    // "shop.co.uk" has three names, "www.shop.de" two.
    let short = names.len() > 2 && names[names.len() - 2].len() <= 3;
    names[names.len().saturating_sub(if short { 3 } else { 2 })..].join(".")
}

impl Line {
    fn open(address: &str) -> Result<Line, String> {
        let host = address
            .strip_prefix("ws://")
            .and_then(|rest| rest.split('/').next())
            .ok_or("The browser has no address.")?;
        let stream = TcpStream::connect(host).map_err(|e| format!("browser: {e}"))?;
        // The browser may just be starting.
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let (socket, _) =
            tungstenite::client(address, stream).map_err(|e| format!("browser: {e}"))?;
        let wait = Some(Duration::from_millis(25));
        socket
            .get_ref()
            .set_read_timeout(wait)
            .map_err(|e| format!("browser: {e}"))?;
        Ok(Line {
            socket,
            last: 0,
            open: HashMap::new(),
        })
    }

    fn ask(
        &mut self,
        of: (usize, Asked),
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<(), Error> {
        self.last += 1;
        self.open.insert(self.last, of);
        let mut call = json!({ "id": self.last, "method": method, "params": params });
        if let Some(session) = session {
            call["sessionId"] = json!(session);
        }
        self.socket.send(Message::text(call.to_string()))
    }

    fn run(&mut self, at: usize, what: Asked, script: &str, tab: &Tab) -> Result<(), Error> {
        let params = json!({ "expression": script, "returnByValue": true });
        self.ask(
            (at, what),
            "Runtime.evaluate",
            params,
            tab.session.as_deref(),
        )
    }

    /// Asks the browser itself and waits for the answer, a few seconds at most.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        self.ask((0, Asked::Other), method, params, None)?;
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if let Some(Heard::Answer(_, _, said)) = self.hear()? {
                return Ok(said);
            }
        }
        Err(Error::Io(ErrorKind::TimedOut.into()))
    }

    /// Waits for a browser that is just starting: its start is not the time of a page.
    fn wake(&mut self) -> Result<(), String> {
        let until = Instant::now() + START;
        self.ask((0, Asked::Other), "Target.getTargets", json!({}), None)
            .map_err(|e| format!("browser: {e}"))?;
        while Instant::now() < until {
            if self.hear().map_err(|e| format!("browser: {e}"))?.is_some() {
                return Ok(());
            }
        }
        Err("The browser does not answer.".into())
    }

    /// The next thing of interest; `None` when there is none yet.
    fn hear(&mut self) -> Result<Option<Heard>, Error> {
        let text = match self.socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(_) => return Ok(None),
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let Ok(mut said) = serde_json::from_str::<Value>(text.as_str()) else {
            return Ok(None);
        };
        let session = said["sessionId"].as_str().unwrap_or("").to_string();
        match said["method"].as_str() {
            Some("Fetch.requestPaused") => {
                return Ok(Some(Heard::Paused(session, said["params"].take())));
            }
            Some("Network.responseReceived") => {
                return Ok(Some(Heard::Came(session, said["params"].take())));
            }
            Some("Inspector.targetCrashed") => return Ok(Some(Heard::Crashed(session))),
            _ => {}
        }
        let of = said["id"].as_u64().and_then(|id| self.open.remove(&id));
        Ok(of.map(|(at, what)| Heard::Answer(at, what, said["result"].take())))
    }
}

/// Opens `urls` in the browser at `address` and reads them, in any order; the answers stand in the order of `urls`.
/// Also says whether every tab is closed.
pub fn read(
    address: &str,
    urls: &[String],
    scripts: &Scripts,
    limits: &Limits,
    caller: &mut Caller,
) -> Result<(Vec<Page>, bool), String> {
    let mut line = Line::open(address)?;
    line.wake()?;
    let mut tabs: Vec<Tab> = urls
        .iter()
        .map(|_| Tab {
            step: Step::Waiting,
            until: caller.start,
            target: None,
            session: None,
            again: false,
            said: Page::Read(None),
        })
        .collect();
    // What was read until a browser ends in between stays.
    let closed = work(&mut line, urls, &mut tabs, scripts, limits, caller).unwrap_or(false);
    let end = |tab: Tab| match tab.step {
        Step::Done => tab.said,
        _ => Page::Lost,
    };
    Ok((tabs.into_iter().map(end).collect(), closed))
}

/// Closes the tabs a `botctl` left behind that was ended in between: `tabs`, and those that still have the address
/// `mark` because nobody heard their number.
pub fn close_left(address: &str, mark: &str, tabs: &[String]) -> Result<(), String> {
    let failed = |e: Error| format!("browser: {e}");
    let mut line = Line::open(address)?;
    // One may just be on its way when `botctl` ends.
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(150));
        let all = line.call("Target.getTargets", json!({})).map_err(failed)?;
        for one in all["targetInfos"].as_array().into_iter().flatten() {
            let id = one["targetId"].as_str().unwrap_or("");
            if one["url"] == mark || tabs.iter().any(|tab| tab == id) {
                line.call("Target.closeTarget", json!({ "targetId": id }))
                    .map_err(failed)?;
            }
        }
    }
    Ok(())
}

fn work(
    line: &mut Line,
    urls: &[String],
    tabs: &mut [Tab],
    scripts: &Scripts,
    limits: &Limits,
    caller: &mut Caller,
) -> Result<bool, Error> {
    // A name is looked up beside the work: a slow answer holds up its own page only.
    let (tell, told) = mpsc::channel::<(usize, Value, bool, Leads)>();
    let shops: Vec<String> = urls.iter().map(|url| shop(url)).collect();
    while tabs.iter().any(|tab| tab.step != Step::Done) {
        for at in 0..tabs.len() {
            if tabs[at].step != Step::Waiting {
                continue;
            }
            if caller.start.elapsed() > limits.within {
                tabs[at].step = Step::Done;
                tabs[at].said = Page::Late;
                continue;
            }
            let busy = |i: &usize| !matches!(tabs[*i].step, Step::Waiting | Step::Done);
            let all: Vec<usize> = (0..tabs.len()).filter(busy).collect();
            let same = all.iter().filter(|i| shops[**i] == shops[at]).count();
            if all.len() < limits.at_once && same < limits.per_shop {
                tabs[at].step = Step::Opening;
                tabs[at].until = Instant::now() + limits.page;
                let empty = json!({ "url": caller.mark, "background": true });
                line.ask((at, Asked::Tab), "Target.createTarget", empty, None)?;
            }
        }
        let tab_of = |tabs: &[Tab], session: &str| {
            tabs.iter()
                .position(|tab| tab.step != Step::Done && tab.session.as_deref() == Some(session))
        };
        match line.hear()? {
            Some(Heard::Answer(at, what, said)) => {
                if let (Asked::Tab, Some(target)) = (what, said["targetId"].as_str()) {
                    (caller.made)(target);
                }
                heard(
                    line,
                    &urls[at],
                    &mut tabs[at],
                    scripts,
                    limits,
                    (at, what),
                    &said,
                )?;
            }
            Some(Heard::Paused(session, event)) => {
                if let Some(at) = tab_of(tabs, &session) {
                    let whole = event["frameId"].as_str() == tabs[at].target.as_deref();
                    let url = event["request"]["url"].as_str().unwrap_or("").to_string();
                    let (tell, leads) = (tell.clone(), caller.leads);
                    std::thread::spawn(move || {
                        let _ = tell.send((at, event["requestId"].clone(), whole, leads(&url)));
                    });
                }
            }
            Some(Heard::Came(session, event)) => {
                let answer = &event["response"];
                let text = |key: &str| answer[key].as_str().unwrap_or("");
                let port = answer["remotePort"].as_u64().unwrap_or(0);
                if let Some(at) = tab_of(tabs, &session)
                    && event["type"] == "Document"
                    && event["frameId"].as_str() == tabs[at].target.as_deref()
                    && came_from_private(text("url"), text("remoteIPAddress"), port)
                {
                    tabs[at].said = Page::Private;
                    close(line, at, &mut tabs[at])?;
                }
            }
            Some(Heard::Crashed(session)) => {
                if let Some(at) = tab_of(tabs, &session) {
                    let tab = &mut tabs[at];
                    close(line, at, tab)?;
                    if tab.again {
                        tab.said = Page::Lost;
                    } else {
                        // Once more here, where every address is checked before it is asked for. What the
                        // dead tab still owes does not count for the new one.
                        line.open
                            .retain(|_, (of, what)| *of != at || *what == Asked::Close);
                        tab.step = Step::Waiting;
                        tab.session = None;
                        tab.again = true;
                    }
                }
            }
            None => {}
        }
        while let Ok((at, request, whole, leads)) = told.try_recv() {
            let tab = &mut tabs[at];
            if tab.step == Step::Done {
                continue;
            }
            let (method, params) = match leads {
                Leads::Open => ("Fetch.continueRequest", json!({ "requestId": request })),
                _ => (
                    "Fetch.failRequest",
                    json!({ "requestId": request, "errorReason": "AddressUnreachable" }),
                ),
            };
            line.ask((at, Asked::Other), method, params, tab.session.as_deref())?;
            if whole && leads != Leads::Open {
                if leads == Leads::Private {
                    tab.said = Page::Private;
                }
                close(line, at, tab)?;
            }
        }
        for (at, tab) in tabs.iter_mut().enumerate() {
            let now = Instant::now();
            match tab.step {
                Step::Waiting | Step::Done => {}
                // It answers, only never says that it is complete: what is there is read.
                Step::Coming { asked: false, .. } if now >= tab.until => {
                    tab.step = Step::Reading;
                    tab.until = now + limits.read;
                    line.run(at, Asked::Read, scripts.read, tab)?;
                }
                _ if now >= tab.until => close(line, at, tab)?,
                Step::Coming {
                    asked: false,
                    again,
                } if now >= again => {
                    tab.step = Step::Coming { asked: true, again };
                    line.run(at, Asked::Ready, scripts.ready, tab)?;
                }
                _ => {}
            }
        }
    }
    // The tabs are gone when this is answered.
    let until = Instant::now() + Duration::from_secs(1);
    let closing = |line: &Line| {
        line.open
            .values()
            .any(|(_, a)| matches!(a, Asked::Close | Asked::Tab))
    };
    while closing(line) && Instant::now() < until {
        if let Some(Heard::Answer(at, Asked::Tab, said)) = line.hear()? {
            tabs[at].target = said["targetId"].as_str().map(str::to_string);
            close(line, at, &mut tabs[at])?;
        }
    }
    Ok(!closing(line))
}

/// Goes on with the page the browser answered for.
fn heard(
    line: &mut Line,
    url: &str,
    tab: &mut Tab,
    scripts: &Scripts,
    limits: &Limits,
    (at, what): (usize, Asked),
    said: &Value,
) -> Result<(), Error> {
    match (what, tab.step) {
        (Asked::Tab, step) => {
            tab.target = said["targetId"].as_str().map(str::to_string);
            // Made too late, or not at all.
            if step != Step::Opening || tab.target.is_none() {
                return close(line, at, tab);
            }
            let params = json!({ "targetId": tab.target, "flatten": true });
            line.ask((at, Asked::Enter), "Target.attachToTarget", params, None)
        }
        (Asked::Enter, Step::Opening) => {
            tab.session = said["sessionId"].as_str().map(str::to_string);
            if tab.session.is_none() {
                return close(line, at, tab);
            }
            // Chrome slows a tab that is not in front, and shops build their page with timers.
            let (other, session) = ((at, Asked::Other), tab.session.as_deref());
            let live = json!({ "enabled": true });
            line.ask(other, "Emulation.setFocusEmulationEnabled", live, session)?;
            // Every page and everything it leads on to waits for `guard.rs`.
            let pages = json!({ "patterns": [{ "urlPattern": "*", "resourceType": "Document" }] });
            line.ask(other, "Fetch.enable", pages, session)?;
            line.ask(other, "Network.enable", json!({}), session)?;
            line.ask(other, "Page.navigate", json!({ "url": url }), session)?;
            tab.step = Step::Coming {
                asked: false,
                again: Instant::now() + limits.look,
            };
            Ok(())
        }
        (Asked::Ready, Step::Coming { .. }) => {
            if said["result"]["value"] == json!(true) {
                tab.step = Step::Reading;
                tab.until = Instant::now() + limits.read;
                return line.run(at, Asked::Read, scripts.read, tab);
            }
            tab.step = Step::Coming {
                asked: false,
                again: Instant::now() + limits.look,
            };
            Ok(())
        }
        (Asked::Read, Step::Reading) => {
            let value = &said["result"]["value"];
            tab.said = Page::Read((!value.is_null()).then(|| value.clone()));
            close(line, at, tab)
        }
        _ => Ok(()),
    }
}

/// Ends a page, whatever it is doing: the browser closes a tab that does not answer as well.
fn close(line: &mut Line, at: usize, tab: &mut Tab) -> Result<(), Error> {
    tab.step = Step::Done;
    match tab.target.take() {
        Some(target) => {
            let params = json!({ "targetId": target });
            line.ask((at, Asked::Close), "Target.closeTarget", params, None)
        }
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
