//! `botctl product URL…`: opens the pages of a shop in the Orbi's own browser, one after the other, and
//! lets the server read what they say (`product_page.rs`): pictures, rating, offers, data sheet, or
//! the products of a result list. `botctl show` then fills the product card from it.

use super::{api, browser_args};
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const READ: &str = include_str!("product.js");
const READY: &str =
    "document.readyState === 'complete' && !!document.body && document.body.innerText.length > 400";
const USAGE: &str = "Nutzung: botctl product URL [URL …] (bis 8; eine Suchseite nennt ihre Treffer, eine Artikelseite ihre Daten)";
const MOST: usize = 8;
/// All pages together; the harness stops a command after two minutes.
const WITHIN: Duration = Duration::from_secs(95);
/// How long one page may take until it has its content.
const PER_PAGE: Duration = Duration::from_secs(9);

/// What `eval` printed: the JSON text, bare or as a quoted string.
fn answer(output: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    match value {
        Value::String(text) => serde_json::from_str(&text).ok(),
        other => Some(other),
    }
}

/// The script that leads the empty page to `url`.
fn go_to(url: &str) -> String {
    format!("location.href = {}; true", json!(url))
}

pub fn run(urls: &[String]) -> Result<(String, u8), String> {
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
    let mut pages = Vec::new();
    let mut late = Vec::new();
    for url in urls {
        if start.elapsed() > WITHIN {
            late.push(url.as_str());
            continue;
        }
        let opened = Instant::now();
        let mut page = None;
        // `open URL` waits up to 25 seconds for a shop that never finishes, and the driver takes no other
        // command meanwhile. From an empty page the way there needs no waiting, and READY means the new page.
        if browser(&["open", "about:blank"]).is_some() && browser(&["eval", &go_to(url)]).is_some()
        {
            while opened.elapsed() < PER_PAGE
                && browser(&["eval", READY]).is_none_or(|r| r.trim() != "true")
            {
                std::thread::sleep(Duration::from_millis(300));
            }
            page = browser(&["eval", READ]).as_deref().and_then(answer);
        }
        let mut page = page.filter(Value::is_object).unwrap_or_else(|| json!({}));
        page["asked"] = json!(url);
        pages.push(page);
    }
    let reply = api("POST", "/products", Some(json!({ "pages": pages })))?;
    let mut text = reply["message"].as_str().unwrap_or_default().to_string();
    if !late.is_empty() {
        text.push_str(&format!(
            "\nNoch nicht gelesen (zu langsam), ruf sie noch einmal auf: {}",
            late.join(" ")
        ));
    }
    Ok((text, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_a_page_is_read_bare_or_quoted() {
        assert_eq!(answer("{\"a\":1}\n"), Some(json!({"a": 1})));
        assert_eq!(answer("\"{\\\"a\\\":1}\""), Some(json!({"a": 1})));
        assert_eq!(answer("✗ error"), None);
    }

    #[test]
    fn an_address_stays_text_in_the_script() {
        assert_eq!(
            go_to("https://shop.example/p?a=\"';alert(1)//"),
            r#"location.href = "https://shop.example/p?a=\"';alert(1)//"; true"#
        );
    }

    #[test]
    fn only_a_few_https_pages_at_a_time() {
        assert!(run(&[]).is_err());
        assert!(run(&["http://shop.example/p".into()]).is_err());
        assert!(run(&vec!["https://shop.example/p".to_string(); 9]).is_err());
    }
}
