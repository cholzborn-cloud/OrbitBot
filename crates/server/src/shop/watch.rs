//! Price and availability watches (ADR 29 D9, C3). A watch is a routine with the trigger kind `watch` (no schedule) plus a row in
//! `watch_state`. Every 6 hours the server reads the page itself with `reqwest` (no browser, no model),
//! finds the schema.org `Offer` in its JSON-LD and starts one model turn only on a hit: the price fell
//! below the limit, or the item became available. The fetch is guarded against the server being
//! used to reach its own network: https only, every resolved address must be public, the address
//! checked is the address used, redirects are followed by hand and checked again, the body is capped.

use super::store::Watch;
use crate::db::{Report, RoutinePatch};
use crate::error::ApiError;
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
    /// The currency the page names (`CHF`); most pages without one mean euros.
    pub currency: Option<String>,
    /// What the page calls the product.
    pub name: Option<String>,
}

// ---------------------------------------------------------------- the guard

/// Whether an address is one the server may call: nothing private, loopback, link-local or reserved.
pub fn ip_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] == 0
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ip_allowed(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let first = seg[0];
            // An IPv4 address in disguise: `::a.b.c.d` (compatible), 6to4 `2002:a.b.c.d::` and NAT64 `64:ff9b::a.b.c.d`.
            let embedded = |hi: u16, lo: u16| {
                let [a, b] = hi.to_be_bytes();
                let [c, d] = lo.to_be_bytes();
                std::net::Ipv4Addr::new(a, b, c, d)
            };
            if seg[..6] == [0; 6] {
                return ip_allowed(IpAddr::V4(embedded(seg[6], seg[7])));
            }
            if first == 0x2002 {
                return ip_allowed(IpAddr::V4(embedded(seg[1], seg[2])));
            }
            if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return ip_allowed(IpAddr::V4(embedded(seg[6], seg[7])));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                // Old site-local addresses and the NAT64 prefix a network picks for itself.
                || (first & 0xffc0) == 0xfec0
                || seg[..3] == [0x64, 0xff9b, 1])
        }
    }
}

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
                return Err("Die Adresse zeigt auf ein privates oder internes Netz und wird nicht abgerufen.".into());
            }
            // All of them: where one way (IPv4 or IPv6) is dead, the other one is taken.
            builder = builder.resolve_to_addrs(&host, &addresses);
        }
        "http" => {
            let origin = format!("http://{host}:{port}");
            if super::test_origin().as_deref() != Some(origin.as_str()) {
                return Err("Nur https-Adressen werden abgerufen.".into());
            }
        }
        _ => return Err("Nur https-Adressen werden abgerufen.".into()),
    }
    builder.build().map_err(|e| e.to_string())
}

/// Reads the page, following at most `MAX_HOPS` redirects (each one checked again), up to 2 MB. Also says where it
/// was in the end.
pub async fn fetch_page(url: &str) -> Result<(String, String), String> {
    let agent = "Mozilla/5.0 (compatible; OrbitBot price watch)";
    let (body, end) = fetch_limited(url, MAX_BODY, agent, false).await?;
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
    Err("Zu viele Weiterleitungen.".into())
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

/// The words that tell a variant apart ("Größe M, schwarz" is `m` and `schwarz`).
fn variant_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            !w.is_empty() && !["größe", "groesse", "size", "farbe", "color", "colour"].contains(w)
        })
        .map(String::from)
        .collect()
}

/// Whether a product of `hasVariant` is the wanted one: its own fields hold every word of it.
fn is_variant(product: &Value, wanted: &[String]) -> bool {
    holds(product, wanted, false)
}

/// With `more`, the traits that stand as name and value count too (storage, sets): "Speicher" "256 GB".
fn holds(product: &Value, wanted: &[String], more: bool) -> bool {
    let text = ["name", "sku", "size", "color", "material", "pattern"]
        .iter()
        .filter_map(|key| {
            let value = &product[key];
            value.as_str().or_else(|| value["name"].as_str())
        })
        .collect::<Vec<_>>()
        .join(" ");
    let rows = product["additionalProperty"]
        .as_array()
        .into_iter()
        .flatten();
    let rows = rows.filter(|_| more).filter_map(|row| {
        Some(format!(
            "{} {}",
            row["name"].as_str()?,
            row["value"].as_str()?
        ))
    });
    let text = std::iter::once(text)
        .chain(rows)
        .collect::<Vec<_>>()
        .join(" ");
    let words = variant_words(&text);
    wanted.iter().all(|word| words.contains(word))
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
        Value::Array(list) => {
            // Several offers: the cheapest one that is available, else the cheapest.
            let offers: Vec<Offer> = list.iter().filter_map(|n| offer_of(n, variant)).collect();
            offers
                .iter()
                .filter(|o| o.available != Some(false))
                .min_by_key(|o| o.cents.unwrap_or(i64::MAX))
                .or_else(|| offers.iter().min_by_key(|o| o.cents.unwrap_or(i64::MAX)))
                .cloned()
        }
        Value::Object(map) => {
            let variants = map.get("hasVariant").map(|v| match v {
                Value::Array(list) => list.as_slice(),
                one => std::slice::from_ref(one),
            });
            // A watch for one variant never hits on the price of another one.
            if let Some(variants) = variants
                && !variant.is_empty()
            {
                let own = variants
                    .iter()
                    .filter(|product| is_variant(product, variant));
                if own.clone().next().is_some() {
                    return own
                        .into_iter()
                        .find_map(|product| offer_of(product, variant));
                }
                // A size named in a model's measurements is no size: only a single hit counts here.
                let mut named = variants.iter().filter(|p| holds(p, variant, true));
                return match (named.next(), named.next()) {
                    (Some(one), None) => offer_of(one, variant),
                    _ => None,
                };
            }
            if let Some(offers) = map.get("offers") {
                return offer_of(offers, variant).map(|offer| Offer {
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
            let price = map
                .get("price")
                .or_else(|| map.get("lowPrice"))
                .and_then(|p| match p {
                    Value::String(s) => data_cents(s, currency_of(map).as_deref()),
                    // A JSON number is always a decimal price: `9.999` is not 9999.
                    Value::Number(n) => n
                        .as_i64()
                        .filter(|whole| *whole >= 0)
                        .and_then(|whole| whole.checked_mul(100))
                        .or_else(|| {
                            n.as_f64()
                                .map(|f| (f * 100.0).round())
                                .filter(|c| c.is_finite() && *c >= 0.0 && *c < 1e15)
                                .map(|c| c as i64)
                        }),
                    _ => None,
                });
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
                currency: currency_of(map),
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

/// The offer of the article the page is about, from its JSON-LD; of a page with variants the wanted one. `pages`:
/// the address that is watched and the one its redirects led to.
pub fn parse_offer(html: &str, pages: &[&str], variant: Option<&str>) -> Option<Offer> {
    let variant = variant_words(variant.unwrap_or_default());
    // Same length as `html`: "İ" has more bytes in full lower case, and the places found would shift.
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    let mut blocks = Vec::new();
    while let Some(start) = lower[from..].find("application/ld+json") {
        let Some(tag_end) = lower[from + start..].find('>') else {
            break;
        };
        let tag_end = tag_end + from + start + 1;
        let Some(close) = lower[tag_end..].find("</script") else {
            break;
        };
        let close = close + tag_end;
        if let Ok(json) = serde_json::from_str::<Value>(html[tag_end..close].trim()) {
            blocks.push(json);
        }
        from = close;
    }
    let mut products = Vec::new();
    blocks.iter().for_each(|b| products_in(b, &mut products));
    match main_product(&products, html, pages) {
        Ok(Some(one)) => offer_of(one, &variant),
        Ok(None) => blocks.iter().find_map(|b| offer_of(b, &variant)),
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

/// Reads the page once before a watch is promised. A shop that says no, a page that is not there
/// and a page without what the watch waits for are refused; a shop's block is never worked around.
/// `Some` is what to say instead of the plain promise when the page did not answer just now.
pub async fn probe(v: &Value) -> Result<(Option<Offer>, Option<&'static str>), ApiError> {
    let url = v["url"].as_str().map(str::trim).unwrap_or_default();
    let below = v["belowCents"].as_i64().is_some();
    let want = v["wantAvailable"].as_bool().unwrap_or(false);
    // What `create` refuses anyway is not fetched.
    if super::origin_of(url).is_none() || !(below || want) {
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
    let literal_private = reqwest::Url::parse(&url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        })
        .is_some_and(|ip| {
            !ip_allowed(ip) && super::origin_of(&url).as_deref() != super::test_origin().as_deref()
        });
    if literal_private {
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
    let now_cents = seen.and_then(|offer| offer.cents);
    let asked_now = below.is_some() && below == now_cents;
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
            offer.cents,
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
    let today = match now_cents {
        Some(now) => format!("heute {}", price(now)),
        None => "Preis heute unbekannt".to_string(),
    };
    let goal = match (below, now_cents) {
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
    let Some(offer) = parse_offer(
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
}
