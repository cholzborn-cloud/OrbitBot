//! `botctl product URL…`: opens the pages of a shop in the Orbi's own browser, several at once
//! (`product/pages.rs`), and lets the server read what they say (`product_page.rs`): pictures, rating, offers, data
//! sheet, or the products of a result list. `botctl show` then fills the product card from it. Where that way does
//! not work, `agent-browser` reads one page after the other.

#[path = "product/guard.rs"]
mod guard;
#[path = "product/keeper.rs"]
mod keeper;
#[path = "product/pages.rs"]
mod pages;

use super::{api, browser_args};
use guard::Leads;
use pages::{Caller, Limits, Page, Scripts};
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const READ: &str = include_str!("product.js");
const READY: &str =
    "document.readyState === 'complete' && !!document.body && document.body.innerText.length > 400";
const USAGE: &str = "Nutzung: botctl product URL [URL …] (bis 8; eine Suchseite nennt ihre Treffer, eine Artikelseite ihre Daten)";
const MOST: usize = 8;
const LIMITS: Limits = Limits {
    at_once: 4,
    per_shop: 2,
    page: Duration::from_secs(9),
    read: Duration::from_secs(8),
    // The harness stops a command after two minutes.
    within: Duration::from_secs(95),
    look: Duration::from_millis(300),
};

/// What a page said: the object, or its JSON text.
fn answer(said: Value) -> Option<Value> {
    let said = match said {
        Value::String(text) => serde_json::from_str(&text).ok()?,
        other => other,
    };
    said.is_object().then_some(said)
}

/// The script that leads the empty page to `url`.
fn go_to(url: &str) -> String {
    format!("location.href = {}; true", json!(url))
}

/// Where the browser takes DevTools calls: on a Mac the server says it (`mac_browser.rs`), else the open browser does.
fn address(browser: &impl Fn(&[&str]) -> Option<String>) -> Option<String> {
    let given = std::env::var_os("AGENT_BROWSER_CONFIG")
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|config| config["cdp"].as_str().map(str::to_string));
    let asked = || {
        let said = browser(&["get", "cdp-url"])?;
        said.lines()
            .map(str::trim)
            .find(|line| line.starts_with("ws://"))
            .map(str::to_string)
    };
    given.or_else(asked).or_else(|| {
        browser(&["open", "about:blank"])?;
        asked()
    })
}

/// Reads the pages at once; `None` when this browser cannot do that.
fn at_once(
    browser: &impl Fn(&[&str]) -> Option<String>,
    urls: &[String],
    start: Instant,
) -> Option<Vec<Page>> {
    let address = address(browser)?;
    // Without somebody who closes the tabs after a stop none is opened.
    let mut keeper = keeper::Keeper::start(&address)?;
    let mark = keeper.mark.clone();
    let mut caller = Caller {
        mark: &mark,
        made: &mut |tab| {
            keeper.say(tab);
        },
        leads: guard::leads,
        start,
    };
    let scripts = Scripts {
        ready: READY,
        read: READ,
    };
    let (pages, closed) = pages::read(&address, urls, &scripts, &LIMITS, &mut caller).ok()?;
    if closed {
        keeper.done();
    }
    Some(pages)
}

/// Reads one page in the tab in front.
fn alone(
    browser: &impl Fn(&[&str]) -> Option<String>,
    url: &str,
    start: Instant,
    leads: impl Fn(&str) -> Leads,
) -> Page {
    if start.elapsed() > LIMITS.within {
        return Page::Late;
    }
    match leads(url) {
        Leads::Open => {}
        Leads::Private => return Page::Private,
        Leads::Nowhere => return Page::Read(None),
    }
    let opened = Instant::now();
    // `open URL` waits up to 25 seconds for a shop that never finishes, and the driver takes no other
    // command meanwhile. From an empty page the way there needs no waiting, and READY means the new page.
    if browser(&["open", "about:blank"]).is_none() || browser(&["eval", &go_to(url)]).is_none() {
        return Page::Read(None);
    }
    while opened.elapsed() < LIMITS.page
        && browser(&["eval", READY]).is_none_or(|r| r.trim() != "true")
    {
        std::thread::sleep(LIMITS.look);
    }
    // Where it is in the end, before and after it was read: it may go on in between.
    let place = || browser(&["get", "url"]).map_or(Leads::Nowhere, |at| leads(at.trim()));
    let mut there = place();
    let mut said = None;
    if there == Leads::Open {
        said = browser(&["eval", READ]).and_then(|text| serde_json::from_str(text.trim()).ok());
        there = place();
    }
    match there {
        Leads::Open => Page::Read(said),
        Leads::Private => {
            browser(&["open", "about:blank"]);
            Page::Private
        }
        Leads::Nowhere => Page::Read(None),
    }
}

pub fn run(urls: &[String]) -> Result<(String, u8), String> {
    if let Some(done) = keeper::inner(urls) {
        return done;
    }
    if urls.is_empty() || urls.len() > MOST || urls.iter().any(|u| !u.starts_with("https://")) {
        return Err(USAGE.into());
    }
    let profile = std::env::var("ORBITBOT_BROWSER_PROFILE")
        .map_err(|_| "The browser is off on this computer.")?;
    let screen = std::env::var("ORBITBOT_SCREEN_MODE").unwrap_or_default();
    let browser = |words: &[&str]| -> Option<String> {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let output = Command::new("agent-browser")
            .args(browser_args(&profile, &screen, &words))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let start = Instant::now();
    let mut read = at_once(&browser, urls, start).unwrap_or_default();
    read.resize_with(urls.len(), || Page::Lost);
    for (url, page) in urls.iter().zip(&mut read) {
        if *page == Page::Lost {
            *page = alone(&browser, url, start, guard::leads);
        }
    }
    let (pages, late, private) = sorted(urls, read);
    let reply = api("POST", "/products", Some(json!({ "pages": pages })))?;
    let mut text = reply["message"].as_str().unwrap_or_default().to_string();
    if !private.is_empty() {
        text.push_str(&format!(
            "\nAbgewiesen, sie führen in ein privates oder lokales Netz. Ruf sie nicht noch einmal auf: {}",
            private.join(" ")
        ));
    }
    if !late.is_empty() {
        text.push_str(&format!(
            "\nNoch nicht gelesen (zu langsam), ruf sie noch einmal auf: {}",
            late.join(" ")
        ));
    }
    Ok((text, 0))
}

/// The pages for the server, in the order they were asked for, the addresses it was too late for and those that were
/// turned away.
fn sorted(urls: &[String], read: Vec<Page>) -> (Vec<Value>, Vec<&str>, Vec<&str>) {
    let (mut pages, mut late, mut private) = (Vec::new(), Vec::new(), Vec::new());
    for (url, page) in urls.iter().zip(read) {
        let said = match page {
            Page::Late => {
                late.push(url.as_str());
                continue;
            }
            Page::Private => {
                private.push(url.as_str());
                None
            }
            Page::Read(said) => said,
            Page::Lost => None,
        };
        let mut page = said.and_then(answer).unwrap_or_else(|| json!({}));
        page["asked"] = json!(url);
        pages.push(page);
    }
    (pages, late, private)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_answer_of_a_page_is_read_bare_or_quoted() {
        assert_eq!(answer(json!({"a": 1})), Some(json!({"a": 1})));
        assert_eq!(answer(json!("{\"a\":1}")), Some(json!({"a": 1})));
        assert_eq!(answer(json!("error")), None);
        assert_eq!(answer(json!([1])), None);
    }

    #[test]
    fn an_address_stays_text_in_the_script() {
        assert_eq!(
            go_to("https://shop.example/p?a=\"';alert(1)//"),
            r#"location.href = "https://shop.example/p?a=\"';alert(1)//"; true"#
        );
    }

    #[test]
    fn every_page_keeps_its_address_and_its_place() {
        let urls = ["a", "b", "c", "d"].map(|name| format!("https://{name}.example"));
        let read = vec![
            Page::Read(None),
            Page::Late,
            Page::Read(Some(json!("{\"title\":\"C\"}"))),
            Page::Private,
        ];
        let (pages, late, private) = sorted(&urls, read);
        assert_eq!(
            pages,
            [
                json!({"asked": "https://a.example"}),
                json!({"title": "C", "asked": "https://c.example"}),
                json!({"asked": "https://d.example"})
            ]
        );
        assert_eq!(late, ["https://b.example"]);
        assert_eq!(private, ["https://d.example"]);
    }

    /// The old way: `lands` is where the browser ends up. Gives what became of the page and what was asked.
    fn alone_with(url: &str, lands: &str) -> (Page, String) {
        let calls = RefCell::new(String::new());
        let browser = |words: &[&str]| {
            calls.borrow_mut().push_str(match words {
                ["open", _] => "open ",
                ["get", "url"] => "where ",
                ["eval", READY] => "ready ",
                ["eval", READ] => "read ",
                _ => "go ",
            });
            Some(match words {
                ["get", "url"] => format!("{lands}\n"),
                ["eval", READ] => "\"{\\\"title\\\":\\\"A\\\"}\"\n".into(),
                _ => "true\n".into(),
            })
        };
        let leads = |url: &str| match url {
            url if url.contains("router") => Leads::Private,
            url if url.starts_with("https://") => Leads::Open,
            _ => Leads::Nowhere,
        };
        let page = alone(&browser, url, Instant::now(), leads);
        (page, calls.into_inner())
    }

    #[test]
    fn without_a_connection_a_page_is_read_in_front() {
        let shop = "https://shop.example/p";
        let (page, calls) = alone_with(shop, shop);
        assert_eq!(page, Page::Read(Some(json!("{\"title\":\"A\"}"))));
        assert_eq!(calls, "open go ready where read where ");
    }

    #[test]
    fn a_page_in_front_that_leads_into_a_private_network_is_not_read() {
        let (page, calls) = alone_with("https://shop.example/p", "http://router.example/");
        assert_eq!(page, Page::Private);
        assert_eq!(calls, "open go ready where open ", "nor does it stay there");
        let (page, calls) = alone_with("https://router.example/", "");
        assert_eq!((page, calls.as_str()), (Page::Private, ""));
        let (page, _) = alone_with("https://shop.example/p", "chrome-error://chromewebdata/");
        assert_eq!(page, Page::Read(None));
    }

    #[test]
    fn only_a_few_https_pages_at_a_time() {
        assert!(run(&[]).is_err());
        assert!(run(&["http://shop.example/p".into()]).is_err());
        assert!(run(&vec!["https://shop.example/p".to_string(); 9]).is_err());
    }
}
