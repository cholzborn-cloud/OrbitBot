//! Price and availability watches (ADR 29 D9, C3). A watch is a routine with the trigger kind `watch` (no schedule) plus a row in
//! `watch_state`. Every 6 hours the server reads the page itself with `reqwest` (no browser, no model),
//! finds the schema.org `Offer` in its JSON-LD and starts one model turn only on a hit: the price fell
//! below the limit, or the item became available. The fetch is guarded against the server being
//! used to reach its own network: https only, every resolved address must be public, the address
//! checked is the address used, redirects are followed by hand and checked again, the body is capped.

use super::store::Watch;
use crate::db::{Report, RoutinePatch};
use crate::error::ApiError;
use crate::public_net::ip_allowed;
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const MAX_WATCHES: i64 = 20;
const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_HOPS: usize = 4;

/// Seconds between two checks of one watch: 6 hours; `SHOP_WATCH_INTERVAL_SECONDS` shortens it for tests.
static INTERVAL: AtomicU64 = AtomicU64::new(6 * 60 * 60);

pub fn set_interval_seconds(seconds: u64) {
    INTERVAL.store(seconds.max(1), Ordering::Relaxed);
}

/// A page that did not answer once is tried again after 15 minutes, not after 6 hours.
const RETRY_MS: i64 = 15 * 60 * 1000;
/// What `watch_state.error` starts with while that second try is open.
const RETRYING: &str = "Neuer Versuch in 15 Minuten: ";
/// The page was read, but it names nothing the server can compare.
const NO_OFFER: &str =
    "Auf der Seite steht nicht, worauf die Beobachtung wartet: Preis oder Vorrat (JSON-LD).";

/// Errors of `fetch_page` that asking again does not change.
const TOO_MANY_HOPS: &str = "Zu viele Weiterleitungen.";
const PRIVATE_NET: &str =
    "Die Adresse zeigt auf ein privates oder internes Netz und wird nicht abgerufen.";
const HTTPS_ONLY: &str = "Nur https-Adressen werden abgerufen.";

/// What `fetch_page` starts its error with when the server answered, but not with the page.
const ANSWERED: &str = "Die Seite antwortet mit ";

/// The status of a shop that says no (4xx): asking again brings the same. 408 and 429 pass.
fn refused_status(error: &str) -> Option<u16> {
    let status: u16 = error
        .strip_prefix(ANSWERED)?
        .trim_end_matches('.')
        .parse()
        .ok()?;
    ((400..500).contains(&status) && status != 408 && status != 429).then_some(status)
}

/// Whether the offer says anything about what the watch waits for. A sold-out product may have
/// no price for now.
fn answers(below: bool, want_available: bool, offer: &Offer) -> bool {
    (below && offer.cents.is_some())
        || (want_available && offer.available.is_some())
        || offer.available == Some(false)
}

fn interval_ms() -> i64 {
    (INTERVAL.load(Ordering::Relaxed) * 1000) as i64
}

/// What the page offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub cents: Option<i64>,
    pub available: Option<bool>,
    /// Sold out or discontinued: its price is one nobody can pay.
    pub sold_out: bool,
    /// The currency the page names (`CHF`); most pages without one mean euros.
    pub currency: Option<String>,
    /// What the page calls the product.
    pub name: Option<String>,
}

// ---------------------------------------------------------------- the guard

/// A client that talks to exactly the addresses this check approved.
async fn pinned_client(url: &reqwest::Url, agent: &str) -> Result<reqwest::Client, String> {
    let host = url
        .host_str()
        .ok_or("Die Adresse hat keinen Rechnernamen.")?
        .to_string();
    let port = url
        .port_or_known_default()
        .ok_or("Die Adresse hat keinen Port.")?;
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        // HTTP(S)_PROXY would make the proxy resolve the name, past the address check below.
        .no_proxy()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(20))
        .user_agent(agent);
    match url.scheme() {
        "https" => {
            let addresses: Vec<SocketAddr> =
                if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
                    vec![SocketAddr::new(ip, port)]
                } else {
                    tokio::net::lookup_host((host.as_str(), port))
                        .await
                        .map_err(|e| format!("Der Rechnername ist nicht erreichbar: {e}"))?
                        .collect()
                };
            if addresses.is_empty() || addresses.iter().any(|a| !ip_allowed(a.ip())) {
                return Err(PRIVATE_NET.into());
            }
            // All of them: where one way (IPv4 or IPv6) is dead, the other one is taken.
            builder = builder.resolve_to_addrs(&host, &addresses);
        }
        "http" => {
            let origin = format!("http://{host}:{port}");
            if super::test_origin().as_deref() != Some(origin.as_str()) {
                return Err(HTTPS_ONLY.into());
            }
        }
        _ => return Err(HTTPS_ONLY.into()),
    }
    builder.build().map_err(|e| e.to_string())
}

/// Reads the page, following at most `MAX_HOPS` redirects (each one checked again), its first 2 MB (the data a
/// shop keeps for machines stands near the top). Also says where it was in the end.
pub async fn fetch_page(url: &str) -> Result<(String, String), String> {
    let agent = "Mozilla/5.0 (compatible; OrbitBot price watch)";
    let (body, end) = fetch_limited(url, MAX_BODY, agent, true).await?;
    Ok((String::from_utf8_lossy(&body).into_owned(), end))
}

/// The raw body behind `url` with the same guard as `fetch_page` (https, public addresses only,
/// pinned, redirects checked again), at most `max` bytes. Also used for brand favicons (`logos.rs`).
pub async fn fetch_bytes(url: &str, max: usize, agent: &str) -> Result<Vec<u8>, String> {
    Ok(fetch_limited(url, max, agent, false).await?.0)
}

/// Like [`fetch_bytes`], but a longer body is cut at `max` bytes instead of refused: the head of a
/// page (its meta tags) is enough for a card's preview picture (`card_images.rs`). Also says where
/// the page was in the end, after its redirects: its links are relative to that address.
pub async fn fetch_head(url: &str, max: usize, agent: &str) -> Result<(Vec<u8>, String), String> {
    fetch_limited(url, max, agent, true).await
}

async fn fetch_limited(
    url: &str,
    max: usize,
    agent: &str,
    cut: bool,
) -> Result<(Vec<u8>, String), String> {
    let mut current =
        reqwest::Url::parse(url).map_err(|_| "Das ist keine gültige Adresse.".to_string())?;
    for _ in 0..=MAX_HOPS {
        let client = pinned_client(&current, agent).await?;
        let mut response = client
            .get(current.clone())
            .send()
            .await
            .map_err(|e| format!("Die Seite antwortet nicht: {e}"))?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| current.join(v).ok())
                .ok_or("Eine Weiterleitung ohne Ziel.")?;
            current = next;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("{ANSWERED}{}.", response.status().as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("Die Seite bricht ab: {e}"))?
        {
            if body.len() + chunk.len() > max {
                if cut {
                    body.extend_from_slice(&chunk[..max - body.len()]);
                    return Ok((body, current.into()));
                }
                return Err(format!("Die Seite ist größer als {} KB.", max / 1024));
            }
            body.extend_from_slice(&chunk);
        }
        return Ok((body, current.into()));
    }
    Err(TOO_MANY_HOPS.into())
}

// ---------------------------------------------------------------- reading the offer

/// `1.234,56`, `1,234.56`, `12.90`, `12,90` or `1290` into cents. The text around the number may
/// hold words with dots ("inkl. MwSt.") or other small numbers ("3 Artikel", "19 % MwSt."): only
/// the one price in it counts. Two prices with cents ("statt 15,90 jetzt 12,90") are no price.
pub fn parse_price(text: &str) -> Option<i64> {
    let numbers = numbers_in(text);
    let with_cents: Vec<&String> = numbers.iter().filter(|n| decimal_at(n).is_some()).collect();
    let number = match (numbers.as_slice(), with_cents.as_slice()) {
        ([one], _) => one,
        (_, [one]) => *one,
        _ => return None,
    };
    number_cents(number)
}

/// Whether a price for machines may mean two amounts: "4.990" is 4,99 by the rules of schema.org and 4990 as many
/// German shops write it. A last digit other than 0 is no fraction of a cent: "1.299" is 1299.
pub(crate) fn two_ways(text: &str) -> bool {
    let text = text.trim();
    text.len() <= 7
        && text.ends_with('0')
        && !text.starts_with('0')
        && text.split_once(['.', ',']).is_some_and(|(whole, rest)| {
            let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
            !whole.is_empty() && digits(whole) && rest.len() == 3 && digits(rest)
        })
}

/// The price a page states for machines (schema.org, meta tags), in cents. `None` when nothing says which of two
/// amounts is meant: another price of the page or the one the Orbi read then counts, never a guess.
pub(crate) fn data_cents(text: &str, currency: Option<&str>) -> Option<i64> {
    let text = text.trim();
    let grouped = text.split_once('.').is_some_and(|(whole, rest)| {
        (1..=3).contains(&whole.len())
            && rest.len() == 3
            && text.bytes().all(|b| b == b'.' || b.is_ascii_digit())
    });
    match currency.map(str::to_uppercase).as_deref() {
        // Three digits after the point are how these are written.
        Some("BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND") if grouped => {
            parse_price(&format!("{text}0"))
        }
        // These have no smaller unit.
        Some("JPY" | "KRW" | "VND" | "CLP" | "ISK" | "IDR") => parse_price(text),
        _ if two_ways(text) => None,
        _ => parse_price(text),
    }
}

/// One fixed price with its currency: "1.299,00 €", "CHF 59.90", "12,99 USD", "44,- €". Everything else ("ab 44 €",
/// "12,99 €/Monat", "44,90 – 59 €", an amount without a currency) is no price an item can be put into a cart with.
pub fn fixed_price(text: &str) -> Option<(i64, String)> {
    let text = text.trim().trim_end_matches('*');
    let rest: String = text
        .chars()
        .filter(|c| {
            !c.is_ascii_digit() && !c.is_whitespace() && !matches!(c, '.' | ',' | '\'' | '’')
        })
        .collect();
    let currency = match rest.trim_end_matches(['-', '–', '—']) {
        "€" | "Euro" => "EUR".to_string(),
        "$" | "US$" => "USD".into(),
        "£" => "GBP".into(),
        "zł" => "PLN".into(),
        "Kč" => "CZK".into(),
        code if code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()) => code.into(),
        // "44,- €": the dash stands before the sign.
        sign if sign.trim_start_matches(['-', '–']) == "€" && !text.starts_with(['-', '–']) => {
            "EUR".into()
        }
        _ => return None,
    };
    match numbers_in(text).as_slice() {
        [one] => number_cents(one).map(|cents| (cents, currency)),
        _ => None,
    }
}

/// The numbers of a text: digits with `.` or `,` between them, and thousands grouped by one space
/// or apostrophe (`1 234,56`, `1'234.50`). Separators of a group are kept, spaces dropped.
fn numbers_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let digits_from = |at: usize| {
        chars[at..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let mut numbers = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut number = String::new();
        loop {
            let run = digits_from(i);
            number.extend(&chars[i..i + run]);
            i += run;
            let Some(&sep) = chars.get(i) else { break };
            let next = if i + 1 < chars.len() {
                digits_from(i + 1)
            } else {
                0
            };
            if matches!(sep, '.' | ',') && next > 0 {
                number.push(sep);
            } else if matches!(sep, ' ' | '\u{a0}' | '\u{202f}' | '\'' | '’') && next == 3 {
                // A group of thousands: dropped from the number.
            } else {
                break;
            }
            i += 1;
        }
        numbers.push(number);
    }
    numbers
}

/// Where the decimal separator of one number is: the last separator, if it is a different one
/// from the others or the only one with one or two digits after it.
fn decimal_at(number: &str) -> Option<usize> {
    let last_dot = number.rfind('.');
    let last_comma = number.rfind(',');
    match (last_dot, last_comma) {
        (Some(d), Some(c)) => Some(d.max(c)),
        (Some(i), None) | (None, Some(i)) => {
            let sep = number.as_bytes()[i] as char;
            let after = number.len() - i - 1;
            // One separator with 1 or 2 digits behind it is the decimal point; with 3 it is thousands. Never
            // thousands: "59.9900", "1290.000" and "0.990", as some shops write a price for machines.
            let grouped = after == 3 && i <= 3 && !number.starts_with('0');
            (number.matches(sep).count() == 1 && !grouped).then_some(i)
        }
        (None, None) => None,
    }
}

fn number_cents(number: &str) -> Option<i64> {
    let (whole, frac) = match decimal_at(number) {
        Some(i) => (&number[..i], &number[i + 1..]),
        None => (number, ""),
    };
    let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let frac: String = frac.chars().filter(char::is_ascii_digit).collect();
    let cents = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        2 => frac.parse::<i64>().ok()?,
        _ => (frac[..3].parse::<i64>().ok()? + 5) / 10,
    };
    whole.checked_mul(100)?.checked_add(cents)
}

/// The words that tell a variant apart ("Größe M, schwarz" is `m` and `schwarz`). A point or comma between two
/// digits belongs to the number: "42,5" and "42.5" are one size, and neither of them is 42. The same goes for
/// "42 1/2" and "42 2/3".
fn variant_words(text: &str) -> Vec<String> {
    let mut text = text.to_lowercase();
    for (sign, part, point) in [
        ("½", " 1/2", ".5"),
        ("⅓", " 1/3", ".33"),
        ("⅔", " 2/3", ".67"),
    ] {
        text = text.replace(&format!(" {sign}"), sign).replace(sign, part);
        for digit in '0'..='9' {
            text = text.replace(&format!("{digit}{part}"), &format!("{digit}{point}"));
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    let text: String = chars
        .iter()
        .enumerate()
        .map(|(i, &c)| match c {
            '.' | ',' if i > 0 && digit(i - 1) && digit(i + 1) => '.',
            '.' => ' ',
            c => c,
        })
        .collect();
    text.split(|c: char| !c.is_alphanumeric() && c != '.')
        .filter(|w| {
            !w.is_empty() && !["größe", "groesse", "size", "farbe", "color", "colour"].contains(w)
        })
        .map(String::from)
        .collect()
}

/// The fields that say which one it is, and those that also name it.
const TRAITS: &[&str] = &["size", "color", "material", "pattern"];
const NAMED: &[&str] = &["name", "sku", "size", "color", "material", "pattern"];

/// The words of these fields of a node, and of the article an offer names (`itemOffered`). With `more`, the traits
/// that stand as name and value count too (storage, sets): "Speicher" "256 GB".
fn words_of(node: &Value, keys: &[&str], more: bool) -> Vec<String> {
    let mut texts = Vec::new();
    for product in [node, &node["itemOffered"]] {
        for key in keys {
            let value = &product[*key];
            match value.as_str().or_else(|| value["name"].as_str()) {
                Some(text) => texts.push(text.to_string()),
                None if value.is_number() => texts.push(value.to_string()),
                None => {}
            }
        }
        let rows = product["additionalProperty"].as_array();
        for row in rows.filter(|_| more).into_iter().flatten() {
            if let (Some(name), Some(value)) = (row["name"].as_str(), row["value"].as_str()) {
                texts.push(format!("{name} {value}"));
            }
        }
    }
    variant_words(&texts.join(" "))
}

/// Whether these fields of a node hold every word of the wish.
fn holds(node: &Value, keys: &[&str], wanted: &[String], more: bool) -> bool {
    let words = words_of(node, keys, more);
    wanted.iter().all(|word| words.contains(word))
}

/// The ones of `items` that are wanted: those whose traits hold every word, else those whose names do too, else
/// the only one whose named traits do (a size named in a model's measurements is no size).
fn fitting<'a>(items: &[&'a Value], wanted: &[String]) -> Vec<&'a Value> {
    // A letter of a name all of them carry ("H&M", "s.Oliver") is no size.
    let shared = match items {
        [first, rest @ ..]
            if !rest.is_empty() && rest.iter().all(|item| item["name"] == first["name"]) =>
        {
            variant_words(first["name"].as_str().unwrap_or_default())
        }
        _ => Vec::new(),
    };
    let letter = |word: &String| {
        word.chars().count() == 1 && word.chars().all(char::is_alphabetic) && shared.contains(word)
    };
    let keys = if wanted.iter().any(letter) {
        TRAITS
    } else {
        NAMED
    };
    let with = |keys: &[&str], more: bool| -> Vec<&'a Value> {
        let all = items.iter().copied();
        all.filter(|item| holds(item, keys, wanted, more)).collect()
    };
    for found in [with(TRAITS, false), with(keys, false)] {
        if !found.is_empty() {
            return found;
        }
    }
    let named = with(keys, true);
    if named.len() == 1 { named } else { Vec::new() }
}

/// Whether an entry says which one it is (a size, a colour …), so entries can be told apart.
fn has_traits(node: &Value) -> bool {
    [node, &node["itemOffered"]].into_iter().any(|n| {
        ["size", "color", "material", "pattern", "additionalProperty"]
            .iter()
            .any(|key| !n[*key].is_null())
    })
}

/// The offers of a product as a list, also the ones inside an `AggregateOffer`.
fn offers_of(node: &Value) -> Option<&Vec<Value>> {
    let offers = &node["offers"];
    offers.as_array().or_else(|| offers["offers"].as_array())
}

/// Whether the entries of a list say which one each of them is: by a size or a colour, or by names that differ
/// ("Schwarz / 42", "Schwarz / 43").
fn told_apart(entries: &[&Value]) -> bool {
    let mut names: Vec<Vec<String>> = entries
        .iter()
        .map(|node| words_of(node, &["name"], false))
        .filter(|words| !words.is_empty())
        .collect();
    names.sort();
    names.dedup();
    let traits = entries
        .iter()
        .filter(|node| has_traits(node) || narrowed(node));
    names.len() >= 2 || traits.count() >= 2
}

/// Whether an entry holds choices of its own, among which `offer_of` has applied the wish already.
fn narrowed(node: &Value) -> bool {
    !node["hasVariant"].is_null()
        || offers_of(node).is_some_and(|list| told_apart(&list.iter().collect::<Vec<_>>()))
}

/// Whether several products say which one they are, and not all the same.
fn differ(products: &[&Value]) -> bool {
    let mut words = products
        .iter()
        .filter(|p| has_traits(p))
        .map(|p| words_of(p, TRAITS, true));
    words
        .next()
        .is_some_and(|first| words.any(|other| other != first))
}

/// The cheapest one that is available, else the cheapest.
fn cheapest(offers: Vec<Offer>) -> Option<Offer> {
    offers
        .iter()
        .filter(|o| o.available != Some(false))
        .min_by_key(|o| o.cents.unwrap_or(i64::MAX))
        .or_else(|| offers.iter().min_by_key(|o| o.cents.unwrap_or(i64::MAX)))
        .cloned()
}

/// The offer of a list: the cheapest. With a wish, and entries that say which one they are, only the wanted ones
/// count. `above` is the product the list belongs to: what it names itself (its colour) no entry has to repeat.
fn among(list: &[Value], variant: &[String], above: &Value) -> Option<Offer> {
    let entries: Vec<(&Value, Offer)> = list
        .iter()
        .filter_map(|node| Some((node, offer_of(node, variant)?)))
        .collect();
    // Asked of the whole list: one entry that is left because the others did not fit is not the wanted one yet.
    if variant.is_empty() || !told_apart(&list.iter().collect::<Vec<_>>()) {
        return cheapest(entries.into_iter().map(|(_, offer)| offer).collect());
    }
    // An entry with choices of its own (a colour with its sizes) is wanted when one of them was.
    let (deep, entries): (Vec<_>, Vec<_>) =
        entries.into_iter().partition(|(node, _)| narrowed(node));
    let nodes: Vec<&Value> = entries.iter().map(|(node, _)| *node).collect();
    let mut own = fitting(&nodes, variant);
    if own.is_empty() {
        // A single letter or a number of the product's name ("H&M", "Air 90") may well be the size.
        let mut traits = above.clone();
        if let Some(map) = traits.as_object_mut() {
            map.remove("name");
        }
        let mut known = words_of(&traits, NAMED, false);
        let name = variant_words(above["name"].as_str().unwrap_or_default());
        known.extend(name.into_iter().filter(|w| {
            w.chars().count() > 1 && !w.chars().all(|c| c.is_ascii_digit() || c == '.')
        }));
        let rest: Vec<String> = variant
            .iter()
            .filter(|w| !known.contains(w))
            .cloned()
            .collect();
        own = if rest.is_empty() {
            nodes
        } else {
            fitting(&nodes, &rest)
        };
    }
    let own = entries
        .into_iter()
        .filter(|(node, _)| own.iter().any(|one| std::ptr::eq(*one, *node)));
    cheapest(
        deep.into_iter()
            .chain(own)
            .map(|(_, offer)| offer)
            .collect(),
    )
}

/// The currency of an offer: its own, else the one of its price specification.
fn currency_of(map: &serde_json::Map<String, Value>) -> Option<String> {
    let of = |v: &Value| v["priceCurrency"].as_str().map(str::to_string);
    map.get("priceCurrency")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| match map.get("priceSpecification")? {
            Value::Array(list) => list.iter().find_map(of),
            one => of(one),
        })
        .map(|code| code.trim().to_uppercase())
        .filter(|code| code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()))
}

fn offer_of(node: &Value, variant: &[String]) -> Option<Offer> {
    match node {
        Value::Array(list) => among(list, variant, &Value::Null),
        Value::Object(map) => {
            // The price correction leaves an empty `hasVariant` on a product without variants.
            let variants = map.get("hasVariant").filter(|v| !v.is_null());
            let variants = variants.map(|v| match v {
                Value::Array(list) => list.as_slice(),
                one => std::slice::from_ref(one),
            });
            // A watch for one variant never hits on the price of another one.
            if let Some(variants) = variants
                && !variant.is_empty()
            {
                let all: Vec<&Value> = variants.iter().collect();
                // The offers of the wanted one do not name its size again.
                let own = fitting(&all, variant).into_iter();
                return cheapest(own.filter_map(|product| offer_of(product, &[])).collect());
            }
            if let Some(offers) = map.get("offers") {
                let found = match offers {
                    Value::Array(list) => among(list, variant, node),
                    // The entries of an "AggregateOffer" do not repeat what the product names either.
                    one => match one["offers"].as_array() {
                        Some(list) => among(list, variant, node).map(|offer| Offer {
                            currency: offer
                                .currency
                                .or_else(|| one.as_object().and_then(currency_of)),
                            ..offer
                        }),
                        None => offer_of(one, variant),
                    },
                };
                return found.map(|offer| Offer {
                    currency: offer.currency.or_else(|| currency_of(map)),
                    name: name_of(map).or(offer.name),
                    ..offer
                });
            }
            if let Some(graph) = map.get("@graph") {
                return offer_of(graph, variant);
            }
            if let Some(Value::Array(_)) = map.get("hasVariant") {
                return offer_of(&map["hasVariant"], variant);
            }
            // The same amount the product card takes: also from `priceSpecification`, never a members' price.
            // A `price` that is there but unclear does not fall back to `lowPrice`.
            let currency = currency_of(map);
            let amount = crate::product_price::of_offer(node).0.or_else(|| {
                let low = map.get("lowPrice").filter(|_| !map.contains_key("price"))?;
                crate::product_page::amount(low, currency.as_deref().unwrap_or("EUR"))
            });
            let price = amount
                .map(|amount| (amount * 100.0).round())
                .filter(|c| c.is_finite() && *c >= 0.0 && *c < 1e15)
                .map(|c| c as i64);
            let available = map.get("availability").and_then(Value::as_str).map(|a| {
                let a = a.to_lowercase();
                a.contains("instock")
                    || a.contains("limitedavailability")
                    || a.contains("onlineonly")
                    || a.contains("presale")
            });
            (price.is_some() || available.is_some()).then_some(Offer {
                cents: price,
                available,
                sold_out: crate::product_page::stock_words(&node["availability"])
                    == Some(crate::product_page::SOLD_OUT),
                currency,
                name: name_of(map),
            })
        }
        _ => None,
    }
}

/// The product name of a JSON-LD node, as one short line.
fn name_of(map: &serde_json::Map<String, Value>) -> Option<String> {
    one_line(
        &map.get("name")?
            .as_str()?
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&#x27;", "'")
            .replace("&amp;", "&"),
    )
}

/// At most 70 characters without line breaks, cut with "…".
fn one_line(text: &str) -> Option<String> {
    let text = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let cut = match text.char_indices().nth(70) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text,
    };
    (!cut.is_empty()).then_some(cut)
}

/// The shop of a watched address, and what the address itself says about the article: its last
/// readable part ("gelbe lampe" of `/p/gelbe-lampe.html`).
fn shop_and_path(url: &str) -> (String, Option<String>) {
    let Ok(url) = reqwest::Url::parse(url) else {
        return (url.to_string(), None);
    };
    let host = url.host_str().unwrap_or_default();
    let shop = host.strip_prefix("www.").unwrap_or(host).to_string();
    let words = url.path_segments().and_then(|segments| {
        segments
            .rev()
            .map(|part| {
                let part = part.rsplit_once('.').map_or(part, |(stem, _)| stem);
                part.replace(['-', '_', '+'], " ")
            })
            .find(|part| part != "index" && part.chars().filter(|c| c.is_alphabetic()).count() >= 3)
    });
    (shop, words.and_then(|words| one_line(&words)))
}

/// The products a page describes, each with what is for sale of it.
fn products_in<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    match node {
        Value::Array(list) => list.iter().for_each(|n| products_in(n, out)),
        Value::Object(map) => match map.get("@graph") {
            Some(graph) if !map.contains_key("offers") => products_in(graph, out),
            _ => {
                let kind = |v: &Value| {
                    matches!(
                        v.as_str(),
                        Some("Product" | "ProductGroup" | "IndividualProduct" | "ProductModel")
                    )
                };
                let kinds = &node["@type"];
                if kind(kinds)
                    || kinds.as_array().is_some_and(|l| l.iter().any(kind))
                    || map.contains_key("offers")
                {
                    out.push(node);
                } else if let Some(main) = map.get("mainEntity") {
                    // A "WebPage" that holds its product.
                    products_in(main, out);
                }
            }
        },
        _ => {}
    }
}

/// The one the page is about, when it describes several different articles (a lamp and the bulb for it): the one
/// with the page's address, else the one its title names. `Err` when neither says so: no price beats a wrong one.
fn main_product<'a>(
    products: &[&'a Value],
    html: &str,
    pages: &[&str],
) -> Result<Option<&'a Value>, ()> {
    use crate::product_page::{key, letters, title};
    let name = |p: &Value| letters(p["name"].as_str().unwrap_or_default());
    let Some(first) = products.first().map(|p| name(p)) else {
        return Ok(None);
    };
    if products.iter().all(|p| name(p) == first) {
        return Ok(None);
    }
    let own: Vec<String> = pages.iter().filter_map(|p| key(p)).collect();
    let here = |link: &Value| {
        link.as_str()
            .and_then(|l| reqwest::Url::parse(pages.first()?).ok()?.join(l).ok())
            .and_then(|l| key(l.as_str()))
            .is_some_and(|k| own.contains(&k))
    };
    let mut at_home = products
        .iter()
        .filter(|p| here(&p["url"]) || here(&p["offers"]["url"]));
    if let (Some(one), None) = (at_home.next(), at_home.next()) {
        return Ok(Some(*one));
    }
    // "Lampe Nova 3" names both "Lampe Nova 3" and "Lampe Nova": the longer name is meant.
    let title = letters(&title(html).unwrap_or_default());
    let mut named: Vec<(usize, &'a Value)> = products
        .iter()
        .map(|p| (name(p), *p))
        .filter(|(name, _)| !name.is_empty() && title.contains(name.as_str()))
        .map(|(name, p)| (name.len(), p))
        .collect();
    named.sort_by_key(|(len, _)| std::cmp::Reverse(*len));
    match named.as_slice() {
        [(_, one)] => Ok(Some(*one)),
        [(a, one), (b, _), ..] if a > b => Ok(Some(*one)),
        _ => Err(()),
    }
}

/// The offer of the one part of the page that stands at the watched address: a variant, an offer of a list, or one
/// of several products of one name. `None` when not exactly one does; `Some(None)` when it names nothing to read.
fn at_address(products: &[&Value], page: &str) -> Option<Option<Offer>> {
    use crate::product_page::key;
    let base = reqwest::Url::parse(page).ok()?;
    let own = key(page)?;
    let here = |node: &Value| {
        let offers = match &node["offers"] {
            Value::Array(list) => list.as_slice(),
            one => std::slice::from_ref(one),
        };
        [node, &node["itemOffered"]]
            .into_iter()
            .chain(offers)
            .any(|n| {
                n["url"]
                    .as_str()
                    .filter(|link| !link.trim().is_empty())
                    .and_then(|link| base.join(link).ok())
                    .and_then(|link| key(link.as_str()))
                    .is_some_and(|k| k == own)
            })
    };
    for field in ["hasVariant", "offers"] {
        let mut hits = products
            .iter()
            .copied()
            .flat_map(|product| {
                let parts = match field {
                    "offers" => offers_of(product),
                    _ => product[field].as_array(),
                };
                let parts = parts.into_iter().flatten();
                parts.map(move |part| (product, part))
            })
            .filter(|(_, part)| here(part));
        if let (Some((product, part)), None) = (hits.next(), hits.next()) {
            return Some(offer_of(part, &[]).map(|offer| {
                let above = product.as_object().and_then(name_of);
                let name = if field == "offers" {
                    above.or(offer.name)
                } else {
                    offer.name.or(above)
                };
                let currency = offer
                    .currency
                    .or_else(|| product.as_object().and_then(currency_of))
                    .or_else(|| product["offers"].as_object().and_then(currency_of));
                Offer {
                    name,
                    currency,
                    ..offer
                }
            }));
        }
    }
    if products.len() > 1 {
        let mut hits = products.iter().copied().filter(|product| here(product));
        if let (Some(one), None) = (hits.next(), hits.next()) {
            return Some(offer_of(one, &[]));
        }
    }
    None
}

/// The offer of the article the page is about, from its JSON-LD; of a page with variants the wanted one. `pages`:
/// the address that is watched and the one its redirects led to.
pub fn parse_offer(html: &str, pages: &[&str], variant: Option<&str>) -> Option<Offer> {
    let variant = variant_words(variant.unwrap_or_default());
    let blocks = crate::hotel_page::blocks(html);
    let mut products = Vec::new();
    blocks.iter().for_each(|b| products_in(b, &mut products));
    // A price per square metre or with a voucher is no drop of the price.
    let near = crate::product_price::near(html);
    let priced = |products: &[&Value]| {
        let mut page = serde_json::json!({ "near": near, "products": products });
        crate::product_price::correct(&mut page);
        page["products"].take()
    };
    let main = main_product(&products, html, pages);
    // Without a wish, the link that was given names the one meant. A wish always goes first.
    if variant.is_empty() {
        let meant: &[&Value] = match &main {
            Ok(Some(one)) => std::slice::from_ref(one),
            Ok(None) => &products,
            Err(()) => &[],
        };
        let fixed = priced(meant);
        let list: Vec<&Value> = fixed.as_array().into_iter().flatten().collect();
        // The watched address first; where its redirects led only when that one names nothing.
        if let Some(found) = pages.iter().find_map(|page| at_address(&list, page)) {
            return found;
        }
    }
    match main {
        Ok(Some(one)) => offer_of(&priced(&[one]), &variant),
        // Products of one name that differ in size or colour are one list, also from blocks of their own.
        Ok(None) if !variant.is_empty() && differ(&products) => {
            offer_of(&priced(&products), &variant)
        }
        Ok(None) => blocks.iter().find_map(|block| {
            let mut own = Vec::new();
            products_in(block, &mut own);
            offer_of(&priced(&own), &variant).or_else(|| offer_of(block, &variant))
        }),
        Err(()) => None,
    }
}

/// Whether the offer meets the watch's condition now.
fn condition(watch: &Watch, cents: Option<i64>, available: Option<bool>) -> bool {
    let cheap = watch
        .below_cents
        .is_some_and(|limit| cents.is_some_and(|c| c <= limit));
    let there = watch.want_available && available == Some(true);
    cheap || there
}

/// A hit: the condition holds now and did not hold at the last check, or the price within the limit
/// fell further. A first price that only equals the limit is the price of now, not a drop.
pub fn is_hit(watch: &Watch, offer: &Offer) -> bool {
    let before =
        watch.checked_at.is_some() && condition(watch, watch.last_cents, watch.last_available);
    let fell = offer
        .cents
        .zip(watch.last_cents)
        .zip(watch.below_cents)
        .is_some_and(|((now, last), limit)| now < last && now <= limit);
    let unchanged = watch.last_cents.is_none()
        && offer.cents.is_some()
        && offer.cents == watch.below_cents
        && !(watch.want_available && offer.available == Some(true));
    condition(watch, offer.cents, offer.available) && !unchanged && (!before || fell)
}

// ---------------------------------------------------------------- creating and ticking

fn refused(message: impl Into<String>) -> ApiError {
    ApiError::coded(StatusCode::BAD_REQUEST, "watch_url_refused", message.into())
}

/// An address that is a private IP itself (the test shop aside).
fn literal_private(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        })
        .is_some_and(|ip| {
            !ip_allowed(ip) && super::origin_of(url).as_deref() != super::test_origin().as_deref()
        })
}

/// Reads the page once before a watch is promised. A shop that says no, a page that is not there
/// and a page without what the watch waits for are refused; a shop's block is never worked around.
/// `Some` is what to say instead of the plain promise when the page did not answer just now.
pub async fn probe(v: &Value) -> Result<(Option<Offer>, Option<&'static str>), ApiError> {
    let url = v["url"].as_str().map(str::trim).unwrap_or_default();
    let below = v["belowCents"].as_i64().is_some();
    let want = v["wantAvailable"].as_bool().unwrap_or(false);
    // What `create` refuses anyway is not fetched.
    if super::origin_of(url).is_none() || literal_private(url) || !(below || want) {
        return Ok((None, None));
    }
    let unreadable = |why: String| {
        ApiError::coded(
            StatusCode::BAD_REQUEST,
            "watch_page_unreadable",
            format!(
                "{why} Es ist keine Beobachtung angelegt. Sag dem Nutzer, dass diese Seite nicht beobachtet werden kann. Hat er die Seite oder den Shop genannt, nimm ohne sein Ja kein anderes Angebot und richte auch keinen Ersatz ein (Routine): nenn höchstens ein anderes Angebot mit Shop und Preis und frag. Nur wenn er keinen Shop genannt hat, nimm die Seite eines anderen Shops."
            ),
        )
    };
    match fetch_page(url).await {
        Ok((html, end)) => parse_offer(&html, &[url, end.as_str()], v["variant"].as_str())
            .filter(|offer| answers(below, want, offer))
            .map(|offer| (Some(offer), None))
            .ok_or_else(|| unreadable(NO_OFFER.into())),
        Err(error) => match refused_status(&error) {
            Some(404 | 410) => Err(unreadable("Diese Seite gibt es nicht.".into())),
            Some(status) => Err(unreadable(format!(
                "Dieser Shop lässt die Abfrage nicht zu ({status})."
            ))),
            None if [TOO_MANY_HOPS, PRIVATE_NET, HTTPS_ONLY].contains(&error.as_str()) => {
                Err(unreadable(error))
            }
            None => Ok((
                None,
                Some(
                    "Die Beobachtung ist angelegt, aber die Seite ließ sich gerade nicht lesen. Ob sie klappt, zeigt sich bei der nächsten Prüfung; versprich nichts.",
                ),
            )),
        },
    }
}

/// `POST /api/orbi/watches`: the page is read once, then the watch is created.
pub async fn add(app: &App, me: &str, v: &Value) -> Result<Value, ApiError> {
    let (seen, note) = probe(v).await?;
    let mut reply = create(app, me, v, seen.as_ref())?;
    if let Some(note) = note {
        reply["message"] = json!(note);
    }
    Ok(reply)
}

/// `POST /api/orbi/watches`: a routine that starts only when the page shows what the user waits for.
pub fn create(app: &App, me: &str, v: &Value, seen: Option<&Offer>) -> Result<Value, ApiError> {
    if app.in_other_chat(me) {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "shop_not_here",
            "Beobachtungen gibt es nur im Einzelchat des Nutzers.",
        ));
    }
    let url = v["url"]
        .as_str()
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if super::origin_of(&url).is_none() {
        return Err(refused("Beobachtet werden nur https-Adressen."));
    }
    if literal_private(&url) {
        return Err(refused("Diese Adresse liegt in einem privaten Netz."));
    }
    let below = v["belowCents"].as_i64();
    if below.is_some_and(|b| !(1..=5_000_000).contains(&b)) {
        return Err(ApiError::bad(
            "watch_invalid",
            "belowCents muss ein Preis in Cent sein.",
        ));
    }
    let want_available = v["wantAvailable"].as_bool().unwrap_or(false);
    // "Cheaper" without a named limit comes as the price of now: only a lower one is news.
    // Nobody can pay the price of a sold-out article: it reaches no limit yet.
    let shown_cents = seen.and_then(|offer| offer.cents);
    let sold_out = seen.is_some_and(|offer| offer.sold_out);
    let now_cents = shown_cents.filter(|_| !sold_out);
    let asked_now = below.is_some() && below == shown_cents;
    let below = below.map(|b| if asked_now { (b - 1).max(1) } else { b });
    let reached = below.zip(now_cents).is_some_and(|(b, now)| now <= b) || asked_now;
    let there = want_available && seen.is_some_and(|offer| offer.available == Some(true));
    if below.is_none() && !want_available {
        return Err(ApiError::bad(
            "watch_invalid",
            "Nenn belowCents (Preisgrenze in Cent) oder wantAvailable:true.",
        ));
    }
    if app.db.watch_count() >= MAX_WATCHES {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "watch_limit",
            format!(
                "Es gibt schon {MAX_WATCHES} Beobachtungen. Lösch eine, bevor du eine neue anlegst."
            ),
        ));
    }
    let name: String = v["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Preis beobachten")
        .chars()
        .take(80)
        .collect();
    let instruction: String = v["instruction"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("Sag dem Nutzer kurz, was sich an Preis oder Verfügbarkeit geändert hat, und frag mit `botctl question`, ob du kaufen sollst. Kauf nichts ohne seine Freigabe.")
        .chars()
        .take(1000)
        .collect();
    let routine = app.db.add_routine(
        me,
        &name,
        &instruction,
        RoutinePatch {
            enabled: Some(true),
            catch_up: Some(false),
            ..Default::default()
        },
    )?;
    let watch = Watch {
        routine_id: routine.id.clone(),
        bot_id: me.to_string(),
        url: url.chars().take(500).collect(),
        variant: v["variant"].as_str().map(|s| s.chars().take(60).collect()),
        below_cents: below,
        want_available,
        last_cents: None,
        last_available: None,
        checked_at: None,
        next_check_at: crate::db::now(),
        hits: 0,
        error: None,
        created_at: crate::db::now(),
    };
    app.db.watch_put(&watch)?;
    app.db.set_watch_trigger(&routine.id)?;
    // What the page said a moment ago is the first check: nothing that holds already is a hit.
    if let Some(offer) = seen {
        app.db.watch_checked(
            &routine.id,
            now_cents,
            offer.available,
            false,
            None,
            crate::db::now() + interval_ms(),
        )?;
    }
    let currency = seen.and_then(|o| o.currency.as_deref()).unwrap_or("EUR");
    let price = |cents| super::money(cents, currency);
    // The confirmation is the server's: article, shop, today's price and limit, whatever the
    // Orbi says about it.
    let (shop, from_path) = shop_and_path(&watch.url);
    let article = seen
        .and_then(|o| o.name.clone())
        .or_else(|| {
            v["name"]
                .as_str()
                .filter(|n| !n.trim().is_empty())
                .and_then(one_line)
        })
        .or(from_path)
        .unwrap_or_else(|| "Artikel".into());
    let today = match shown_cents {
        Some(now) => format!("heute {}", price(now)),
        None => "Preis heute unbekannt".to_string(),
    };
    let goal = match (below, shown_cents) {
        (Some(_), Some(now)) if asked_now => format!("Meldung unter {}", price(now)),
        (Some(cents), Some(_)) if reached => format!(
            "Grenze {} schon erreicht, Meldung erst, wenn es billiger wird",
            price(cents)
        ),
        (Some(cents), Some(_)) => format!("Meldung bei {} oder weniger", price(cents)),
        // The page was not read: only the shop knows its currency.
        (Some(cents), None) => format!(
            "Meldung bei {} (Währung des Shops) oder weniger",
            super::amount(cents)
        ),
        (None, _) if there => "ist jetzt schon da".to_string(),
        (None, _) => "Meldung, wenn wieder da".to_string(),
    };
    let line = format!("{article} bei {shop}: {today}, {goal}");
    let mut message = format!(
        "Die Beobachtung läuft: {line}. Nenn in deiner Antwort Artikel, Shop, heutigen Preis und Grenze. Der Server prüft die Seite alle 6 Stunden und weckt dich nur bei einem Treffer."
    );
    if let Some(now) = now_cents.filter(|_| reached) {
        message.push_str(&format!(
            " Es kostet jetzt {}: Hat der Nutzer diese Grenze genannt, sag ihm sofort, dass sie schon erreicht ist. Ein Treffer kommt erst, wenn es billiger wird.",
            price(now)
        ));
    }
    if there {
        message.push_str(" Es ist jetzt schon verfügbar: Sag das sofort.");
    }
    if sold_out {
        message.push_str(" Es ist gerade ausverkauft: Sag das dazu.");
    }
    status_line(app, me, "Beobachtung läuft", &line);
    Ok(json!({ "ok": true, "routineId": routine.id, "watch": watch.view(), "message": message }))
}

impl crate::db::Db {
    /// The routine of a watch carries the trigger kind `watch`: the clock never starts it, the
    /// watch tick does (ADR 29 D9).
    pub fn set_watch_trigger(&self, routine_id: &str) -> crate::db::DbResult<()> {
        self.conn().execute(
            "UPDATE routines SET \"trigger\" = '{\"kind\":\"watch\"}', cron = '', once_at = NULL WHERE id = ?",
            [routine_id],
        )?;
        Ok(())
    }
}

/// A short line in the chat (the watch started, the watch hit); never a reason to fail the watch.
fn status_line(app: &App, bot_id: &str, title: &str, text: &str) {
    use crate::db::Report;
    app.add_card(
        bot_id,
        json!({ "kind": "line", "icon": "bell", "title": title, "text": text.chars().take(200).collect::<String>() }),
    )
    .report("post a watch line");
}

/// One check of one watch. A hit starts the routine's turn, once.
pub async fn check(app: &Arc<App>, watch: &Watch) {
    let next = crate::db::now() + interval_ms();
    let page = fetch_page(&watch.url).await;
    // Read after the fetch: a watch switched off meanwhile keeps its state.
    let Some(routine) = app.db.routine(&watch.routine_id).filter(|r| r.enabled) else {
        return;
    };
    let failed = |error: &str, next: i64| {
        app.db
            .watch_checked(&watch.routine_id, None, None, false, Some(error), next)
            .report("save a watch check");
    };
    let before = watch.error.as_deref();
    let (html, end) = match page {
        Ok(read) => read,
        // One hiccup is tried again soon. Only when that fails too the user hears of it, once.
        Err(error) if before.is_none_or(|e| e == NO_OFFER) => {
            failed(
                &format!("{RETRYING}{error}"),
                next.min(crate::db::now() + RETRY_MS),
            );
            return;
        }
        Err(error) => {
            failed(&error, next);
            if before.is_some_and(|e| e.starts_with(RETRYING)) {
                // A no, an error page and silence are three different things.
                let (title, what) = match (refused_status(&error), error.strip_prefix(ANSWERED)) {
                    (Some(status), _) => (
                        "Seite gesperrt",
                        format!(
                            "Der Shop lässt die Abfrage nicht zu ({status}). So kommt kein Hinweis."
                        ),
                    ),
                    (None, Some(status)) => (
                        "Seite nicht erreichbar",
                        format!(
                            "Zweimal antwortete die Seite mit Fehler {status} Der Server versucht es alle 6 Stunden weiter."
                        ),
                    ),
                    (None, None) => (
                        "Seite nicht erreichbar",
                        "Zweimal kam keine Antwort. Der Server versucht es alle 6 Stunden weiter."
                            .into(),
                    ),
                };
                status_line(
                    app,
                    &watch.bot_id,
                    title,
                    &format!("{}: {what}", routine.name),
                );
            }
            return;
        }
    };
    // The page has to answer what the watch waits for; otherwise it would stay silent for good.
    let Some(mut offer) = parse_offer(
        &html,
        &[watch.url.as_str(), end.as_str()],
        watch.variant.as_deref(),
    )
    .filter(|offer| answers(watch.below_cents.is_some(), watch.want_available, offer)) else {
        failed(NO_OFFER, next);
        if before != Some(NO_OFFER) {
            status_line(
                app,
                &watch.bot_id,
                "Seite nicht lesbar",
                &format!(
                    "{}: Der Server kann auf der Seite nicht lesen, worauf die Beobachtung wartet (Preis oder Vorrat). So kommt kein Hinweis.",
                    routine.name
                ),
            );
        }
        return;
    };
    // Nobody can buy at the price of a sold-out article: no hit, and the last price one could pay stays.
    if offer.sold_out {
        offer.cents = None;
    }
    let hit = is_hit(watch, &offer);
    app.db
        .watch_checked(
            &watch.routine_id,
            offer.cents,
            offer.available,
            hit,
            None,
            next,
        )
        .report("save a watch check");
    if !hit {
        return;
    }
    let currency = offer.currency.as_deref().unwrap_or("EUR");
    let seen = match offer.cents {
        Some(cents) => format!("Jetzt {}", super::money(cents, currency)),
        None => "Wieder da".to_string(),
    };
    status_line(
        app,
        &watch.bot_id,
        "Treffer",
        &format!("{}: {seen}", routine.name),
    );
    let data = json!({
        "url": watch.url, "priceCents": offer.cents, "currency": currency, "available": offer.available,
        "belowCents": watch.below_cents, "wantAvailable": watch.want_available, "variant": watch.variant,
    });
    crate::cron::fire(app, &routine, "watch", Some(&data.to_string())).report("start a watch turn");
}

/// The due watches, one after the other (a page is never fetched twice at once).
pub async fn tick(app: &Arc<App>) {
    for watch in app.db.watches_due(crate::db::now()) {
        check(app, &watch).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(below: Option<i64>, want: bool) -> Watch {
        Watch {
            routine_id: "r".into(),
            bot_id: "b".into(),
            url: "https://shop.example/p".into(),
            variant: None,
            below_cents: below,
            want_available: want,
            last_cents: None,
            last_available: None,
            checked_at: None,
            next_check_at: 0,
            hits: 0,
            error: None,
            created_at: 0,
        }
    }

    #[test]
    fn a_base_price_or_a_voucher_price_is_no_drop() {
        let page = |offer: &str, text: &str| {
            format!(
                r#"<title>Brett</title><script type="application/ld+json">{{"@type":"Product","name":"Brett","offers":{offer}}}</script><h1>Brett</h1>{text}<button>In den Warenkorb</button>"#
            )
        };
        let cents = |html: &str| {
            parse_offer(html, &["https://b.example/brett"], None)
                .unwrap()
                .cents
        };
        let board = page(
            r#"{"price":"25","priceCurrency":"EUR"}"#,
            "<p>25,00 € / m²</p><p>10,00 € / Pack</p>",
        );
        assert_eq!(cents(&board), Some(1000));
        let voucher = page(
            r#"{"price":"9.89","priceCurrency":"EUR"}"#,
            "<p>10,99 €</p><p>-10% Extra-Rabatt aktivieren</p>",
        );
        assert_eq!(cents(&voucher), Some(1099));
        let plain = page(r#"{"price":"9.89","priceCurrency":"EUR"}"#, "<p>9,89 €</p>");
        assert_eq!(cents(&plain), Some(989));
    }

    #[test]
    fn only_one_fixed_amount_is_a_price_for_the_cart() {
        for (text, cents, currency) in [
            ("59,00 €", 5900, "EUR"),
            ("1.299,00 €", 129_900, "EUR"),
            ("1\u{a0}299,00\u{a0}€", 129_900, "EUR"),
            ("CHF 1'299.00", 129_900, "CHF"),
            ("12,99 USD", 1299, "USD"),
            ("$12.99", 1299, "USD"),
            ("£8", 800, "GBP"),
            ("49 zł", 4900, "PLN"),
            ("44,- €", 4400, "EUR"),
            ("59,00 €*", 5900, "EUR"),
        ] {
            assert_eq!(fixed_price(text), Some((cents, currency.into())), "{text}");
        }
        for text in [
            "ab 44 €",
            "12,99 €/Monat",
            "44,90 – 59 €",
            "59,00",
            "auf Anfrage",
            "-5 €",
            "3er Pack 9 €",
            "",
        ] {
            assert_eq!(fixed_price(text), None, "{text}");
        }
    }

    #[test]
    fn guard_refuses_127_0_0_1_and_169_254() {
        for ip in [
            "127.0.0.1",
            "169.254.169.254",
            "10.0.0.5",
            "192.168.1.1",
            "172.16.0.1",
            "0.0.0.0",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fec0::1",
            "64:ff9b:1::a00:1",
            "fc00::1",
            "::ffff:127.0.0.1",
            "::127.0.0.1",
            "::10.0.0.1",
            "2002:7f00:1::",
            "2002:a9fe:a9fe::1",
            "64:ff9b::7f00:1",
            "64:ff9b::a00:1",
            "192.0.0.8",
        ] {
            assert!(!ip_allowed(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "2606:4700::1111"] {
            assert!(ip_allowed(ip.parse().unwrap()), "{ip}");
        }
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn the_fetch_refuses_private_and_plain_http_without_the_test_origin() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(None);
        for url in [
            "https://127.0.0.1/x",
            "https://169.254.169.254/latest/meta-data",
            "https://[::1]/",
            "http://127.0.0.1:4242/",
            "http://example.com/",
            "ftp://example.com/",
            "https://10.1.2.3/",
        ] {
            let error = fetch_page(url).await.err().unwrap_or_default();
            assert!(!error.is_empty(), "{url} must be refused");
            assert!(
                error.contains("privat") || error.contains("https"),
                "{url}: {error}"
            );
        }
    }

    #[test]
    fn prices_in_both_notations_are_read() {
        for (text, cents) in [
            ("1.234,56", 123456),
            ("1,234.56", 123456),
            ("12.90", 1290),
            ("12,90", 1290),
            ("1290", 129000),
            ("9.99 EUR", 999),
            ("1.234", 123400),
            ("0,5", 50),
            ("59.9900", 5999),
            ("59.990000", 5999),
            ("59,9900", 5999),
            ("1290.000", 129000),
            ("0.990", 99),
            ("59.9950", 6000),
            ("19", 1900),
        ] {
            assert_eq!(parse_price(text), Some(cents), "{text}");
        }
        assert_eq!(parse_price("gratis"), None);
    }

    #[test]
    fn a_price_text_with_words_around_it_is_read_as_one_price() {
        // A checkout total next to "inkl. MwSt." or a count of items must not grow 100 or 10 times:
        // a misread total becomes a new pay card at the wrong amount (pay_c::fall_back).
        for (text, cents) in [
            ("12,90 € inkl. MwSt.", 1290),
            ("12,90 € zzgl. Versand", 1290),
            ("Summe: 12,90 €.", 1290),
            ("Gesamt (3 Artikel): 38,70 €", 3870),
            ("12,90 € inkl. 19 % MwSt.", 1290),
            ("1 234,56 €", 123456),
            ("1\u{202f}234,56 €", 123456),
            ("CHF 1'234.50", 123450),
        ] {
            assert_eq!(parse_price(text), Some(cents), "{text}");
        }
        // Two prices (an old and a new one) are not one total: nothing is guessed.
        assert_eq!(parse_price("Statt 15,90 € jetzt 12,90 €"), None);
    }

    #[test]
    fn a_price_for_machines_that_means_two_amounts_is_no_price() {
        for (text, currency, cents) in [
            ("4.990", "EUR", None),
            ("59,990", "EUR", None),
            ("59.9900", "EUR", Some(5999)),
            ("1.299", "EUR", Some(129900)),
            ("4.990", "KWD", Some(499)),
            ("4.990", "JPY", Some(499000)),
            // With its sign it is a text of the page, written the German way.
            ("4.990 €", "EUR", Some(499000)),
        ] {
            assert_eq!(data_cents(text, Some(currency)), cents, "{text} {currency}");
        }
    }

    #[test]
    fn a_watch_reads_the_article_of_the_page_not_the_cheapest_thing_on_it() {
        let url = "https://shop.example/p/lampe-nova";
        let node = |name: &str, link: &str, price: &str| json!({"@type": "Product", "name": name, "url": link, "offers": {"price": price, "priceCurrency": "EUR", "availability": "InStock"}});
        let block = |v: Value| format!(r#"<script type="application/ld+json">{v}</script>"#);
        let cents = |html: &str, pages: &[&str]| {
            parse_offer(html, pages, None).map(|o| (o.cents, o.name.unwrap()))
        };
        let lamp = node("Lampe Nova", "/p/lampe-nova", "59.00");
        let bulb = node("Leuchtmittel E27", "/p/e27", "5.00");
        let told = Some((Some(5900), "Lampe Nova".to_string()));
        // By its address: in one list, in a graph, in blocks of their own.
        assert_eq!(cents(&block(json!([bulb, lamp])), &[url]), told);
        assert_eq!(cents(&block(json!({"@graph": [bulb, lamp]})), &[url]), told);
        let own = format!("{}{}", block(bulb.clone()), block(lamp.clone()));
        assert_eq!(cents(&own, &[url]), told);
        // By the title of the page.
        let titled = format!("<title>Lampe Nova – Laden</title>{own}");
        assert_eq!(cents(&titled, &["https://shop.example/x"]), told);
        // The article is gone and the address leads to its category: no price of something else.
        assert_eq!(
            cents(
                &own,
                &["https://shop.example/x", "https://shop.example/lampen"]
            ),
            None
        );
    }

    #[test]
    fn a_json_ld_number_is_always_a_decimal_price() {
        let page = r#"<script type="application/ld+json">{"@type":"Product","offers":{"price":9.999,"availability":"InStock"}}</script>"#;
        assert_eq!(
            parse_offer(page, &[], None).and_then(|o| o.cents),
            Some(1000)
        );
        let page = r#"<script type="application/ld+json">{"@type":"Product","offers":{"price":1290,"availability":"InStock"}}</script>"#;
        assert_eq!(
            parse_offer(page, &[], None).and_then(|o| o.cents),
            Some(129000)
        );
    }

    #[test]
    fn json_ld_price_parsed() {
        let page = r#"<html><head><script type="application/ld+json">{"@context":"https://schema.org","@type":"Product","name":"Kaffee","offers":{"@type":"Offer","price":"12.90","priceCurrency":"EUR","availability":"https://schema.org/InStock"}}</script></head></html>"#;
        assert_eq!(
            parse_offer(page, &[], None),
            Some(Offer {
                cents: Some(1290),
                available: Some(true),
                sold_out: false,
                currency: Some("EUR".into()),
                name: Some("Kaffee".into()),
            })
        );
        let list = r#"<script type="application/ld+json">[{"@type":"Product","offers":[{"price":"14,99","availability":"https://schema.org/OutOfStock"},{"price":"1.299,00","availability":"https://schema.org/InStock"}]}]</script>"#;
        assert_eq!(
            parse_offer(list, &[], None),
            Some(Offer {
                cents: Some(129900),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            })
        );
        let graph = r#"<script type="application/ld+json">{"@graph":[{"@type":"Product","offers":{"price":9.99}}]}</script>"#;
        assert_eq!(parse_offer(graph, &[], None).unwrap().cents, Some(999));
        assert_eq!(parse_offer("<html>kein JSON-LD</html>", &[], None), None);
        // Letters that grow in lower case, before the block: the price is still found.
        assert_eq!(
            parse_offer(
                &format!("<title>{}</title>{page}", "İ".repeat(400)),
                &[],
                None
            ),
            parse_offer(page, &[], None)
        );
    }

    #[test]
    fn a_page_with_variants_is_read_and_only_the_wanted_one_counts() {
        let page = r#"<script type="application/ld+json">{"@type":"ProductGroup","name":"T-Shirt","hasVariant":[
            {"@type":"Product","name":"T-Shirt","size":"M","color":"Schwarz","offers":{"price":"59.00","priceCurrency":"EUR","availability":"https://schema.org/InStock"}},
            {"@type":"Product","name":"T-Shirt","size":"XL","color":"Weiß","offers":{"price":"19.00","priceCurrency":"EUR","availability":"https://schema.org/InStock"}}]}</script>"#;
        let cents = |variant| parse_offer(page, &[], variant).and_then(|o| o.cents);
        assert_eq!(cents(None), Some(1900));
        assert_eq!(cents(Some("Größe M, schwarz")), Some(5900));
        assert_eq!(cents(Some("XL")), Some(1900));
        // Not on the page: no price of another variant.
        assert_eq!(cents(Some("S")), None);
    }

    #[test]
    fn the_currency_of_the_page_is_read() {
        let currency = |offer: &str| {
            parse_offer(
                &format!(r#"<script type="application/ld+json">{{"offers":{offer}}}</script>"#),
                &[],
                None,
            )
            .and_then(|o| o.currency)
        };
        assert_eq!(
            currency(r#"{"price":48,"priceCurrency":"GBP"}"#).as_deref(),
            Some("GBP")
        );
        assert_eq!(
            currency(r#"{"price":48,"priceSpecification":[{"priceCurrency":"chf"}]}"#).as_deref(),
            Some("CHF")
        );
        assert_eq!(
            currency(r#"{"priceCurrency":"SEK","offers":[{"price":48}]}"#).as_deref(),
            Some("SEK")
        );
        assert_eq!(currency(r#"{"price":48}"#), None);
    }

    #[test]
    fn hit_fires_once() {
        let mut w = watch(Some(1000), false);
        // The first check, still too expensive: no hit.
        assert!(!is_hit(
            &w,
            &Offer {
                cents: Some(1290),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
        w.checked_at = Some(1);
        w.last_cents = Some(1290);
        // The price falls below the limit: one hit.
        assert!(is_hit(
            &w,
            &Offer {
                cents: Some(999),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
        w.last_cents = Some(999);
        // Still below at the next check: nothing new.
        assert!(!is_hit(
            &w,
            &Offer {
                cents: Some(999),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
        // It rises and falls again: a second hit.
        w.last_cents = Some(1100);
        assert!(is_hit(
            &w,
            &Offer {
                cents: Some(950),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
        // Availability watch: back in stock fires, staying in stock does not.
        let mut a = watch(None, true);
        a.checked_at = Some(1);
        a.last_available = Some(false);
        assert!(is_hit(
            &a,
            &Offer {
                cents: Some(1),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
        a.last_available = Some(true);
        assert!(!is_hit(
            &a,
            &Offer {
                cents: Some(1),
                available: Some(true),
                sold_out: false,
                currency: None,
                name: None,
            }
        ));
    }

    #[test]
    fn a_watch_is_a_routine_with_the_watch_trigger_and_the_clock_never_starts_it() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(None);
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let made = create(
            &app,
            &bot.id,
            &json!({"url": "https://shop.example/p", "belowCents": 1000}),
            None,
        )
        .unwrap();
        let routine = app.db.routine(made["routineId"].as_str().unwrap()).unwrap();
        assert_eq!(routine.trigger, Some(json!({"kind": "watch"})));
        assert!(routine.cron.is_empty() && routine.once_at.is_none());
        assert_eq!(crate::cron::next_run_at(&routine), None);
        // The routine list tells the app it is a watch, not a mailbox.
        assert_eq!(
            app.db.routines(Some(&bot.id))[0].trigger,
            Some(json!({"kind": "watch"}))
        );
    }

    #[test]
    fn a_watch_finds_a_variant_named_by_an_additional_property() {
        let page = r#"<script type="application/ld+json">{"@type":"ProductGroup","name":"Phone","hasVariant":[
            {"@type":"Product","additionalProperty":[{"name":"Speicher","value":"128 GB"}],"offers":{"price":"499","priceCurrency":"EUR"}},
            {"@type":"Product","additionalProperty":[{"name":"Speicher","value":"256 GB"}],"offers":{"price":"579","priceCurrency":"EUR"}}]}</script>"#;
        let cents = |variant| parse_offer(page, &[], Some(variant)).and_then(|o| o.cents);
        assert_eq!(cents("256 GB"), Some(57900));
        assert_eq!(cents("512 GB"), None);
        // "M" stands in every variant's model measurements: that names none of them.
        let shirts = r#"<script type="application/ld+json">{"@type":"ProductGroup","hasVariant":[
            {"@type":"Product","size":"S","additionalProperty":[{"name":"Modelgröße","value":"1,80 m"}],"offers":{"price":"10","priceCurrency":"EUR"}},
            {"@type":"Product","size":"L","additionalProperty":[{"name":"Modelgröße","value":"1,80 m"}],"offers":{"price":"12","priceCurrency":"EUR"}}]}</script>"#;
        assert_eq!(
            parse_offer(shirts, &[], Some("M")).and_then(|o| o.cents),
            None
        );
    }

    #[test]
    fn a_watch_needs_a_goal_a_safe_address_and_stays_under_the_limit() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(None);
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let code = |v: Value| create(&app, &bot.id, &v, None).err().map(|e| e.code);
        assert_eq!(
            code(json!({"url": "http://shop.example/p", "belowCents": 1000})),
            Some("watch_url_refused")
        );
        assert_eq!(
            code(json!({"url": "https://127.0.0.1/p", "belowCents": 1000})),
            Some("watch_url_refused")
        );
        assert_eq!(
            code(json!({"url": "https://169.254.169.254/", "belowCents": 1000})),
            Some("watch_url_refused")
        );
        assert_eq!(
            code(json!({"url": "https://shop.example/p"})),
            Some("watch_invalid")
        );
        for n in 0..MAX_WATCHES {
            let made = create(
                &app,
                &bot.id,
                &json!({"url": format!("https://shop.example/p/{n}"), "belowCents": 1000}),
                None,
            );
            assert!(made.is_ok(), "{n}");
        }
        assert_eq!(
            code(json!({"url": "https://shop.example/p/x", "belowCents": 1000})),
            Some("watch_limit")
        );
    }

    /// Serves a product page with `price` on a loopback port: the test shop.
    fn page_shop(price: std::sync::Arc<std::sync::atomic::AtomicI64>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.read(&mut [0; 4096]);
                let body = format!(
                    r#"<script type="application/ld+json">{{"@type":"Product","offers":{{"price":"{}.00","priceCurrency":"EUR"}}}}</script>"#,
                    price.load(std::sync::atomic::Ordering::SeqCst)
                );
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        origin
    }

    /// Serves each request with the next answer of the list, then with the last one.
    fn answering_shop(answers: Vec<(&'static str, String)>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.read(&mut [0; 4096]);
                let (status, body) = &answers[n.min(answers.len() - 1)];
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        origin
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_watch_that_reads_nothing_says_so_once() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let offer = |price: &str| {
            format!(
                r#"<script type="application/ld+json">{{"offers":{{"price":"{price}","priceCurrency":"GBP"}}}}</script>"#
            )
        };
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        // The titles of the lines after each check, without the one of the start.
        let run_for = async |goal: (&str, Value),
                             answers: Vec<(&'static str, String)>,
                             checks: usize| {
            let origin = answering_shop(answers);
            super::super::set_test_origin(Some(origin.clone()));
            let made = create(
                &app,
                &bot.id,
                &json!({"url": format!("{origin}/p"), goal.0: goal.1}),
                None,
            )
            .unwrap();
            let id = made["routineId"].as_str().unwrap().to_string();
            let start = app.db.last_message(&bot.id, "bot").unwrap();
            let first = start.id;
            if goal.0 == "belowCents" {
                // The currency of the shop is not known yet.
                assert_eq!(
                    start.card.unwrap()["text"],
                    "Artikel bei 127.0.0.1: Preis heute unbekannt, Meldung bei 50,00 (Währung des Shops) oder weniger"
                );
            }
            let mut waits = Vec::new();
            for _ in 0..checks {
                app.db
                    .conn()
                    .execute("UPDATE watch_state SET next_check_at = 0", [])
                    .unwrap();
                let now = crate::db::now();
                tick(&app).await;
                let watch = app.db.watches_of(&bot.id).remove(0);
                waits.push((watch.next_check_at - now + 30_000) / 60_000);
            }
            super::super::set_test_origin(None);
            app.db.watch_delete(&id).unwrap();
            let lines: Vec<String> = app
                .db
                .messages_page(&bot.id, None, 50, None)
                .into_iter()
                .filter(|m| m.id > first)
                .filter_map(|m| m.card)
                .map(|card| {
                    format!(
                        "{} {}",
                        card["title"].as_str().unwrap(),
                        card["text"].as_str().unwrap()
                    )
                })
                .collect();
            (lines, waits)
        };
        let run =
            async |answers, checks| run_for(("belowCents", json!(5000)), answers, checks).await;
        let ok = "200 OK";
        // No price on the page: said at once, and only once.
        let (lines, waits) = run(vec![(ok, "<html>nichts</html>".into())], 3).await;
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("Seite nicht lesbar"), "{lines:?}");
        assert_eq!(waits, [360, 360, 360]);
        // Who waits for the stock hears that the page names only a price.
        let stock = || ("wantAvailable", json!(true));
        let (lines, _) = run_for(stock(), vec![(ok, offer("60"))], 4).await;
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("Seite nicht lesbar"), "{lines:?}");
        // Sold out is an answer, also without a price.
        let sold_out = r#"<script type="application/ld+json">{"offers":{"availability":"https://schema.org/OutOfStock"}}</script>"#;
        let (lines, _) = run_for(stock(), vec![(ok, sold_out.into())], 2).await;
        assert!(lines.is_empty(), "{lines:?}");
        // One hiccup is tried again soon and says nothing.
        let down = || ("503 Service Unavailable", String::new());
        let (lines, waits) = run(vec![down(), (ok, offer("60"))], 2).await;
        assert!(lines.is_empty(), "{lines:?}");
        assert_eq!(waits, [15, 360]);
        // A page that stays away: said after the second try, and only once.
        let (lines, waits) = run(vec![down()], 4).await;
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("Seite nicht erreichbar"), "{lines:?}");
        assert_eq!(waits, [15, 360, 360, 360]);
        // A shop that says no is named as that, not as silence.
        let (lines, _) = run(vec![("403 Forbidden", String::new())], 3).await;
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("lässt die Abfrage nicht zu (403)"),
            "{lines:?}"
        );
        // A hit names the currency of the page.
        let (lines, _) = run(vec![(ok, offer("48.00"))], 1).await;
        assert!(lines[0].contains("Jetzt 48,00 GBP"), "{lines:?}");
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_watch_is_only_promised_for_a_page_that_can_be_read() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let price = r#"<script type="application/ld+json">{"offers":{"price":"60"}}</script>"#;
        let probed = async |status: &'static str, body: &str| {
            let origin = answering_shop(vec![(status, body.to_string())]);
            super::super::set_test_origin(Some(origin.clone()));
            probe(&json!({"url": format!("{origin}/p"), "belowCents": 5000}))
                .await
                .map(|(_, note)| note.is_some())
                .map_err(|e| e.error)
        };
        assert_eq!(probed("200 OK", price).await, Ok(false));
        for (status, body, why) in [
            ("403 Forbidden", "", "lässt die Abfrage nicht zu (403)"),
            ("404 Not Found", "", "gibt es nicht"),
            ("200 OK", "<html>nichts</html>", "JSON-LD"),
        ] {
            let error = probed(status, body).await.unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        // A hiccup is no refusal, but nothing is promised either.
        assert_eq!(probed("503 Service Unavailable", "").await, Ok(true));
        assert_eq!(probed("429 Too Many Requests", "").await, Ok(true));
        super::super::set_test_origin(None);
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn the_price_of_now_is_no_hit_and_every_further_drop_is_one() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let price = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(50));
        let origin = page_shop(price.clone());
        super::super::set_test_origin(Some(origin.clone()));
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let hits = async |now: i64| {
            price.store(now, std::sync::atomic::Ordering::SeqCst);
            app.db
                .conn()
                .execute("UPDATE watch_state SET next_check_at = 0", [])
                .unwrap();
            tick(&app).await;
            app.db.watches_of(&bot.id).remove(0).hits
        };
        let start = async |below: i64| {
            price.store(50, std::sync::atomic::Ordering::SeqCst);
            add(
                &app,
                &bot.id,
                &json!({"url": format!("{origin}/p"), "name": "Lampe", "belowCents": below}),
            )
            .await
            .unwrap()
        };
        // "Tell me when it gets cheaper": the Orbi passes today's price.
        let reply = start(5000).await;
        let line = app.db.last_message(&bot.id, "bot").unwrap().card.unwrap();
        assert_eq!(
            line["text"],
            "Lampe bei 127.0.0.1: heute 50,00 €, Meldung unter 50,00 €"
        );
        assert!(
            reply["message"].as_str().unwrap().contains("jetzt 50,00 €"),
            "{reply}"
        );
        for (now, expected) in [
            (50, 0),
            (55, 0),
            (50, 0),
            (48, 1),
            (48, 1),
            (45, 2),
            (60, 2),
            (49, 3),
        ] {
            assert_eq!(hits(now).await, expected, "at {now}");
        }
        app.db
            .watch_delete(&app.db.watches_of(&bot.id)[0].routine_id)
            .unwrap();
        // A limit that is reached already is said at once; only a lower price is news.
        let reply = start(6000).await;
        assert!(
            reply["message"]
                .as_str()
                .unwrap()
                .contains("schon erreicht"),
            "{reply}"
        );
        assert_eq!(hits(50).await, 0);
        assert_eq!(hits(40).await, 1);
        super::super::set_test_origin(None);
    }

    // The confirmation is the server's own line: it never depends on what the model says.
    #[tokio::test]
    async fn the_confirmation_names_article_shop_price_and_limit() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let html = r#"<script type="application/ld+json">{"@type":"Product","name":"A Light in the Attic","offers":{"price":"51.77","priceCurrency":"GBP"}}</script>"#;
        let seen = parse_offer(html, &[], None).unwrap();
        let said = |url: &str, below: i64, seen: Option<&Offer>| {
            let reply = create(
                &app,
                &bot.id,
                &json!({"url": url, "belowCents": below}),
                seen,
            )
            .unwrap();
            let line = app.db.last_message(&bot.id, "bot").unwrap().card.unwrap();
            let text = line["text"].as_str().unwrap().to_string();
            assert!(
                reply["message"].as_str().unwrap().contains(&text),
                "{reply}"
            );
            text
        };
        assert_eq!(
            said(
                "https://www.books.example/a-light_1000/index.html",
                3000,
                Some(&seen)
            ),
            "A Light in the Attic bei books.example: heute 51,77 GBP, Meldung bei 30,00 GBP oder weniger"
        );
        // A page the server could not read just now: the article comes from the address.
        assert_eq!(
            said("https://shop.example/p/gelbe-lampe.html", 3000, None),
            "gelbe lampe bei shop.example: Preis heute unbekannt, Meldung bei 30,00 (Währung des Shops) oder weniger"
        );
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_paused_watch_reports_its_hit_once_it_is_switched_on_again() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let price = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(60));
        let origin = page_shop(price.clone());
        super::super::set_test_origin(Some(origin.clone()));
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let made = create(
            &app,
            &bot.id,
            &json!({"url": format!("{origin}/p"), "belowCents": 5000}),
            None,
        )
        .unwrap();
        let id = made["routineId"].as_str().unwrap().to_string();
        let due = || {
            app.db
                .conn()
                .execute("UPDATE watch_state SET next_check_at = 0", [])
                .unwrap();
        };
        let state = || {
            let watch = app.db.watches_of(&bot.id).remove(0);
            (watch.last_cents, watch.hits)
        };
        let switch = |on: bool| {
            app.db
                .conn()
                .execute(
                    "UPDATE routines SET enabled = ?1 WHERE id = ?2",
                    rusqlite::params![on, id],
                )
                .unwrap();
        };
        tick(&app).await;
        assert_eq!(state(), (Some(6000), 0));
        switch(false);
        price.store(40, std::sync::atomic::Ordering::SeqCst);
        due();
        tick(&app).await;
        assert_eq!(state(), (Some(6000), 0));
        switch(true);
        due();
        tick(&app).await;
        super::super::set_test_origin(None);
        assert_eq!(state(), (Some(4000), 1));
        assert_eq!(app.db.routine_runs(&id)[0].trigger, "watch");
    }

    fn read(data: Value, pages: &[&str], variant: Option<&str>) -> Option<Offer> {
        let page = format!(r#"<script type="application/ld+json">{data}</script>"#);
        parse_offer(&page, pages, variant)
    }

    #[test]
    fn a_price_is_read_the_way_the_product_card_reads_it() {
        let cents = |html: String| parse_offer(&html, &[], None).and_then(|o| o.cents);
        let block = |data: &str| format!(r#"<script type="application/ld+json">{data}</script>"#);
        let product = |offers: &str| block(&format!(r#"{{"@type":"Product","offers":{offers}}}"#));
        assert_eq!(
            cents(product(
                r#"{"priceSpecification":[{"price":"59.00","priceCurrency":"EUR"}],"availability":"InStock"}"#
            )),
            Some(5900)
        );
        // A raw line break inside a text.
        assert_eq!(
            cents(block(
                "{\"@type\":\"Product\",\"description\":\"eins\nzwei\",\"offers\":{\"price\":\"59.00\"}}"
            )),
            Some(5900)
        );
        assert_eq!(
            cents(block(
                r#"{"@type":"WebPage","mainEntity":{"@type":"Product","offers":{"price":"59.00"}}}"#
            )),
            Some(5900)
        );
        assert_eq!(
            cents(product(
                r#"{"price":"49","priceSpecification":[{"price":"49","validForMemberTier":{}},{"price":"59"}]}"#
            )),
            Some(5900)
        );
        assert_eq!(
            cents(product(
                r#"{"price":null,"lowPrice":5,"availability":"InStock"}"#
            )),
            None
        );
    }

    #[test]
    fn a_wished_size_counts_also_in_a_list_of_offers() {
        let offer =
            |size: &str, stock: &str| json!({"size": size, "price": 59, "availability": stock});
        let there = |data: Value, wish: &str| read(data, &[], Some(wish)).map(|o| o.available);
        let shoe = json!({"@type": "Product", "name": "Schuh", "color": "Schwarz",
            "offers": [offer("38", "InStock"), offer("42", "OutOfStock")]});
        assert_eq!(there(shoe.clone(), "42"), Some(Some(false)));
        assert_eq!(there(shoe.clone(), "Schwarz, 42"), Some(Some(false)));
        assert_eq!(there(shoe.clone(), "Schwarz"), Some(Some(true)));
        assert_eq!(there(shoe, "44"), None);
        // The letter of a brand is not taken out of the wish.
        let shirt = json!({"@type": "Product", "name": "H&M Shirt",
            "offers": [offer("S", "InStock"), offer("M", "OutOfStock")]});
        assert_eq!(there(shirt, "M"), Some(Some(false)));
        // Products of one name, in one list and in blocks of their own.
        let one = |size: &str, stock: &str| json!({"@type": "Product", "name": "Schuh", "size": size, "offers": {"price": 59, "availability": stock}});
        let list = json!([one("38", "InStock"), one("42", "OutOfStock")]);
        assert_eq!(there(list, "42"), Some(Some(false)));
        let blocks = [one("38", "InStock"), one("42", "OutOfStock")]
            .map(|p| format!(r#"<script type="application/ld+json">{p}</script>"#))
            .concat();
        let seen = parse_offer(&blocks, &[], Some("42"));
        assert_eq!(seen.and_then(|o| o.available), Some(false));
        // Offers that tell themselves apart by their names only.
        let titled =
            |title: &str, stock: &str| json!({"name": title, "price": 59, "availability": stock});
        let named = json!({"@type": "Product", "name": "Schuh",
            "offers": [titled("Schwarz / 38", "InStock"), titled("Schwarz / 42", "OutOfStock")]});
        assert_eq!(there(named.clone(), "Schwarz, 42"), Some(Some(false)));
        assert_eq!(there(named, "43"), None);
        // The list inside an "AggregateOffer": the colour stands at the product.
        let inside = json!({"@type": "Product", "name": "Schuh", "color": "Schwarz",
            "offers": {"@type": "AggregateOffer", "priceCurrency": "CHF",
                "offers": [offer("38", "InStock"), offer("42", "OutOfStock")]}});
        assert_eq!(there(inside.clone(), "Schwarz, 42"), Some(Some(false)));
        let currency = read(inside, &[], Some("42")).and_then(|o| o.currency);
        assert_eq!(currency.as_deref(), Some("CHF"));
        // A single offer that names no size stays readable.
        let single =
            json!({"@type": "Product", "offers": {"price": 59, "availability": "InStock"}});
        assert_eq!(there(single.clone(), "42"), Some(Some(true)));
        // With text on the page the price correction runs; it must not turn the wish into "no such variant".
        let both = json!([
            {"@type": "Product", "name": "Schuh", "offers": {"price": 59}},
            {"@type": "Product", "name": "Socke", "offers": {"price": 5}}
        ]);
        let shown = format!(
            r#"<title>Schuh</title><script type="application/ld+json">{both}</script><h1>Schuh</h1><p>59,00 €</p><button>In den Warenkorb</button>"#
        );
        assert!(parse_offer(&shown, &[], Some("42")).is_some());
    }

    #[test]
    fn a_wish_reaches_sizes_below_a_colour_and_a_brand_letter_is_no_size() {
        let size =
            |size: &str, stock: &str| json!({"size": size, "price": 59, "availability": stock});
        let color = |color: &str, stock: &str| {
            json!({"@type": "Product", "name": "Schuh", "color": color,
                "offers": [size("38", "InStock"), size("42", stock)]})
        };
        let there = |data: Value, wish: &str| read(data, &[], Some(wish)).map(|o| o.available);
        let colors = json!([color("Schwarz", "OutOfStock"), color("Weiß", "InStock")]);
        assert_eq!(there(colors.clone(), "Schwarz, 42"), Some(Some(false)));
        assert_eq!(there(colors, "42"), Some(Some(true)));
        // The black one has no 42: the white one is not taken for it.
        let mixed = json!([
            {"@type": "Product", "name": "Schuh", "color": "Schwarz",
                "offers": [size("38", "InStock"), size("44", "InStock")]},
            {"@type": "Product", "name": "Schuh", "color": "Weiß",
                "offers": {"price": 49, "availability": "InStock"}}
        ]);
        assert_eq!(there(mixed, "Schwarz, 42"), None);
        // The same product in two blocks.
        let twice = format!(
            r#"<script type="application/ld+json">{}</script>"#,
            color("Schwarz", "OutOfStock")
        )
        .repeat(2);
        let seen = parse_offer(&twice, &[], Some("42"));
        assert_eq!(seen.and_then(|o| o.available), Some(false));
        let shirt = |size: &str, stock: &str| json!({"name": "H&M Shirt", "size": size, "price": 9, "availability": stock});
        let shirts = |other: Value| {
            json!({"@type": "Product", "name": "H&M Shirt",
                "offers": [shirt("S", "InStock"), other]})
        };
        assert_eq!(
            there(shirts(shirt("M", "OutOfStock")), "M"),
            Some(Some(false))
        );
        assert_eq!(there(shirts(shirt("L", "InStock")), "M"), None);
    }

    #[test]
    fn a_half_size_is_not_the_whole_one_and_every_fitting_variant_counts() {
        let group = |variants: Value| json!({"@type": "ProductGroup", "name": "Schuh", "hasVariant": variants});
        let one = |size: &str, color: &str, stock: &str| json!({"@type": "Product", "size": size, "color": color, "offers": {"price": 59, "availability": stock}});
        let halves = group(json!([
            one("41", "rot", "InStock"),
            one("42.5", "rot", "InStock")
        ]));
        assert_eq!(read(halves.clone(), &[], Some("42")), None);
        assert!(read(halves, &[], Some("42,5")).is_some());
        let thirds = group(json!([
            one("41 1/3", "rot", "InStock"),
            one("42 2/3", "rot", "InStock")
        ]));
        assert_eq!(read(thirds.clone(), &[], Some("42")), None);
        for wish in ["42 2/3", "Größe 42⅔, rot", "42 ⅔"] {
            assert!(read(thirds.clone(), &[], Some(wish)).is_some(), "{wish}");
        }
        let colors = group(json!([
            one("M", "Schwarz", "OutOfStock"),
            one("M", "Weiß", "InStock")
        ]));
        let seen = read(colors, &[], Some("M"));
        assert_eq!(seen.and_then(|o| o.available), Some(true));
    }

    #[test]
    fn a_link_to_one_variant_watches_that_one() {
        let second = "https://shop.example/p/x?variant=2";
        let offer = |price: u32, link: &str, stock: &str| json!({"price": price, "url": link, "availability": stock});
        let group = |stock: &str| {
            json!({"@type": "ProductGroup", "name": "Stick", "hasVariant": [
                {"@type": "Product", "offers": offer(19, "/p/x?variant=1", "InStock")},
                {"@type": "Product", "offers": offer(59, second, stock)}]})
        };
        let list = json!({"@type": "Product", "name": "Stick", "offers": [
            offer(19, "/p/x?variant=1", "InStock"), offer(59, "/p/x?variant=2", "InStock")]});
        for data in [group("InStock"), list] {
            let seen = read(data.clone(), &[second], None).unwrap();
            assert_eq!(
                (seen.cents, seen.name.as_deref()),
                (Some(5900), Some("Stick"))
            );
            let plain = read(data, &["https://shop.example/p/x"], None).unwrap();
            assert_eq!(plain.cents, Some(1900));
        }
        // A wish goes before the link.
        let sized = json!({"@type": "ProductGroup", "hasVariant": [
            {"@type": "Product", "size": "S", "offers": offer(19, "/p/x?variant=1", "InStock")},
            {"@type": "Product", "size": "L", "offers": offer(59, second, "InStock")}]});
        let wished = read(sized, &[second], Some("S"));
        assert_eq!(wished.and_then(|o| o.cents), Some(1900));
        let gone = read(group("OutOfStock"), &[second], None).unwrap();
        assert_eq!((gone.cents, gone.available), (Some(5900), Some(false)));
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn the_price_of_a_sold_out_article_is_no_hit() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        // The hits after each check of a watch with the limit 50.
        let hits = async |pages: &[(u32, &str)]| {
            let answers = pages.iter().map(|(price, stock)| {
                let body = format!(
                    r#"<script type="application/ld+json">{{"offers":{{"price":"{price}","availability":"{stock}"}}}}</script>"#
                );
                ("200 OK", body)
            });
            let origin = answering_shop(answers.collect());
            super::super::set_test_origin(Some(origin.clone()));
            let made = create(
                &app,
                &bot.id,
                &json!({"url": format!("{origin}/p"), "belowCents": 5000}),
                None,
            )
            .unwrap();
            let mut hits = Vec::new();
            for _ in pages {
                app.db
                    .conn()
                    .execute("UPDATE watch_state SET next_check_at = 0", [])
                    .unwrap();
                tick(&app).await;
                hits.push(app.db.watches_of(&bot.id).remove(0).hits);
            }
            super::super::set_test_origin(None);
            app.db
                .watch_delete(made["routineId"].as_str().unwrap())
                .unwrap();
            hits
        };
        let (there, gone, soon) = ("InStock", "OutOfStock", "PreOrder");
        assert_eq!(
            hits(&[(60, there), (45, gone), (45, there)]).await,
            [0, 0, 1]
        );
        assert_eq!(
            hits(&[(45, there), (45, gone), (45, there)]).await,
            [1, 1, 1]
        );
        assert_eq!(
            hits(&[(60, there), (45, soon), (45, soon)]).await,
            [0, 1, 1]
        );
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn an_article_sold_out_at_the_start_is_a_hit_once_one_can_buy_it() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let page = |stock: &str| {
            let body = format!(
                r#"<script type="application/ld+json">{{"offers":{{"price":"45","availability":"{stock}"}}}}</script>"#
            );
            ("200 OK", body)
        };
        let origin = answering_shop(vec![page("OutOfStock"), page("InStock")]);
        super::super::set_test_origin(Some(origin.clone()));
        let reply = add(
            &app,
            &bot.id,
            &json!({"url": format!("{origin}/p"), "belowCents": 5000}),
        )
        .await
        .unwrap();
        let message = reply["message"].as_str().unwrap();
        assert!(message.contains("heute 45,00 €"), "{message}");
        assert!(message.contains("ausverkauft"), "{message}");
        assert!(!message.contains("schon erreicht"), "{message}");
        app.db
            .conn()
            .execute("UPDATE watch_state SET next_check_at = 0", [])
            .unwrap();
        tick(&app).await;
        assert_eq!(app.db.watches_of(&bot.id).remove(0).hits, 1);
        app.db
            .watch_delete(reply["routineId"].as_str().unwrap())
            .unwrap();
        // "When it gets cheaper", asked while it is sold out: back at the same price is no news.
        let cheaper = page("InStock").1.replace("45", "44");
        let origin = answering_shop(vec![
            page("OutOfStock"),
            page("InStock"),
            ("200 OK", cheaper),
        ]);
        super::super::set_test_origin(Some(origin.clone()));
        let reply = add(
            &app,
            &bot.id,
            &json!({"url": format!("{origin}/p"), "belowCents": 4500}),
        )
        .await
        .unwrap();
        let message = reply["message"].as_str().unwrap();
        assert!(message.contains("Meldung unter 45,00 €"), "{message}");
        for expected in [0, 1] {
            app.db
                .conn()
                .execute("UPDATE watch_state SET next_check_at = 0", [])
                .unwrap();
            tick(&app).await;
            assert_eq!(app.db.watches_of(&bot.id).remove(0).hits, expected);
        }
        super::super::set_test_origin(None);
    }

    // The lock only keeps two tests from changing the test origin at the same time.
    #[allow(clippy::await_holding_lock)]
    #[tokio::test]
    async fn a_long_page_is_read_at_its_start_and_a_loop_is_refused() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let probed = async |status: &'static str, body: String| {
            let origin = answering_shop(vec![(status, body)]);
            super::super::set_test_origin(Some(origin.clone()));
            probe(&json!({"url": format!("{origin}/p"), "belowCents": 5000}))
                .await
                .map(|(offer, _)| offer.and_then(|o| o.cents))
                .map_err(|e| e.code)
        };
        let filler = "x".repeat(3 * 1024 * 1024);
        let data = r#"<script type="application/ld+json">{"offers":{"price":"60"}}</script>"#;
        assert_eq!(
            probed("200 OK", format!("{data}{filler}")).await,
            Ok(Some(6000))
        );
        assert_eq!(probed("200 OK", filler).await, Err("watch_page_unreadable"));
        assert_eq!(
            probed("302 Found\r\nLocation: /p", String::new()).await,
            Err("watch_page_unreadable")
        );
        super::super::set_test_origin(None);
    }
}
