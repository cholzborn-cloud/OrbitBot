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

fn interval_ms() -> i64 {
    (INTERVAL.load(Ordering::Relaxed) * 1000) as i64
}

/// What the page offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub cents: Option<i64>,
    pub available: Option<bool>,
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

/// Reads the page, following at most `MAX_HOPS` redirects (each one checked again), up to 2 MB.
pub async fn fetch_page(url: &str) -> Result<String, String> {
    let body = fetch_bytes(
        url,
        MAX_BODY,
        "Mozilla/5.0 (compatible; OrbitBot price watch)",
    )
    .await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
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
            return Err(format!(
                "Die Seite antwortet mit {}.",
                response.status().as_u16()
            ));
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
            // One separator with 1 or 2 digits behind it is the decimal point; with 3 it is thousands.
            (number.matches(sep).count() == 1 && (1..=2).contains(&after)).then_some(i)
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
        _ => frac[..2].parse::<i64>().ok()?,
    };
    whole.checked_mul(100)?.checked_add(cents)
}

fn offer_of(node: &Value) -> Option<Offer> {
    match node {
        Value::Array(list) => {
            // Several offers: the cheapest one that is available, else the cheapest.
            let offers: Vec<Offer> = list.iter().filter_map(offer_of).collect();
            offers
                .iter()
                .filter(|o| o.available != Some(false))
                .min_by_key(|o| o.cents.unwrap_or(i64::MAX))
                .or_else(|| offers.iter().min_by_key(|o| o.cents.unwrap_or(i64::MAX)))
                .cloned()
        }
        Value::Object(map) => {
            if let Some(offers) = map.get("offers") {
                return offer_of(offers);
            }
            if let Some(graph) = map.get("@graph") {
                return offer_of(graph);
            }
            let price = map
                .get("price")
                .or_else(|| map.get("lowPrice"))
                .and_then(|p| match p {
                    Value::String(s) => parse_price(s),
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
            })
        }
        _ => None,
    }
}

/// The offer in the first JSON-LD block that has one.
pub fn parse_offer(html: &str) -> Option<Offer> {
    // Same length as `html`: "İ" has more bytes in full lower case, and the places found would shift.
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(start) = lower[from..].find("application/ld+json") {
        let tag_end = lower[from + start..].find('>')? + from + start + 1;
        let close = lower[tag_end..].find("</script")? + tag_end;
        if let Ok(json) = serde_json::from_str::<Value>(html[tag_end..close].trim())
            && let Some(offer) = offer_of(&json)
        {
            return Some(offer);
        }
        from = close;
    }
    None
}

/// Whether the offer meets the watch's condition now.
fn condition(watch: &Watch, cents: Option<i64>, available: Option<bool>) -> bool {
    let cheap = watch
        .below_cents
        .is_some_and(|limit| cents.is_some_and(|c| c <= limit));
    let there = watch.want_available && available == Some(true);
    cheap || there
}

/// A hit: the condition holds now and did not hold at the last check (or there was none). Fires once per change.
pub fn is_hit(watch: &Watch, offer: &Offer) -> bool {
    let before =
        watch.checked_at.is_some() && condition(watch, watch.last_cents, watch.last_available);
    condition(watch, offer.cents, offer.available) && !before
}

// ---------------------------------------------------------------- creating and ticking

fn refused(message: impl Into<String>) -> ApiError {
    ApiError::coded(StatusCode::BAD_REQUEST, "watch_url_refused", message.into())
}

/// `POST /api/orbi/watches`: a routine that starts only when the page shows what the user waits for.
pub fn create(app: &App, me: &str, v: &Value) -> Result<Value, ApiError> {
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
        .unwrap_or("Sag dem Nutzer kurz Bescheid, dass sich der Preis oder die Verfügbarkeit geändert hat, und frag, ob du kaufen sollst. Kauf nichts ohne seine Freigabe.")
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
    let goal = match below {
        Some(cents) => format!("bei {} oder weniger", super::money(cents, "EUR")),
        None => "wenn wieder da".to_string(),
    };
    status_line(app, me, "Beobachtung läuft", &format!("{name}: {goal}"));
    Ok(
        json!({ "ok": true, "routineId": routine.id, "watch": watch.view(), "message": "Die Beobachtung läuft. Der Server prüft die Seite alle 6 Stunden und weckt dich nur bei einem Treffer." }),
    )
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
    let offer = page.and_then(|html| {
        parse_offer(&html)
            .ok_or_else(|| "Auf der Seite stehen keine Preisdaten (JSON-LD).".to_string())
    });
    let offer = match offer {
        Ok(offer) => offer,
        Err(error) => {
            app.db
                .watch_checked(&watch.routine_id, None, None, false, Some(&error), next)
                .report("save a watch check");
            return;
        }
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
    let seen = match offer.cents {
        Some(cents) => format!("Jetzt {}", super::money(cents, "EUR")),
        None => "Wieder da".to_string(),
    };
    status_line(
        app,
        &watch.bot_id,
        "Treffer",
        &format!("{}: {seen}", routine.name),
    );
    let data = json!({
        "url": watch.url, "priceCents": offer.cents, "available": offer.available,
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
    fn a_json_ld_number_is_always_a_decimal_price() {
        let page = r#"<script type="application/ld+json">{"@type":"Product","offers":{"price":9.999,"availability":"InStock"}}</script>"#;
        assert_eq!(parse_offer(page).and_then(|o| o.cents), Some(1000));
        let page = r#"<script type="application/ld+json">{"@type":"Product","offers":{"price":1290,"availability":"InStock"}}</script>"#;
        assert_eq!(parse_offer(page).and_then(|o| o.cents), Some(129000));
    }

    #[test]
    fn json_ld_price_parsed() {
        let page = r#"<html><head><script type="application/ld+json">{"@context":"https://schema.org","@type":"Product","name":"Kaffee","offers":{"@type":"Offer","price":"12.90","priceCurrency":"EUR","availability":"https://schema.org/InStock"}}</script></head></html>"#;
        assert_eq!(
            parse_offer(page),
            Some(Offer {
                cents: Some(1290),
                available: Some(true)
            })
        );
        let list = r#"<script type="application/ld+json">[{"@type":"Product","offers":[{"price":"14,99","availability":"https://schema.org/OutOfStock"},{"price":"1.299,00","availability":"https://schema.org/InStock"}]}]</script>"#;
        assert_eq!(
            parse_offer(list),
            Some(Offer {
                cents: Some(129900),
                available: Some(true)
            })
        );
        let graph = r#"<script type="application/ld+json">{"@graph":[{"@type":"Product","offers":{"price":9.99}}]}</script>"#;
        assert_eq!(parse_offer(graph).unwrap().cents, Some(999));
        assert_eq!(parse_offer("<html>kein JSON-LD</html>"), None);
        // Letters that grow in lower case, before the block: the price is still found.
        assert_eq!(
            parse_offer(&format!("<title>{}</title>{page}", "İ".repeat(400))),
            parse_offer(page)
        );
    }

    #[test]
    fn hit_fires_once() {
        let mut w = watch(Some(1000), false);
        // The first check, still too expensive: no hit.
        assert!(!is_hit(
            &w,
            &Offer {
                cents: Some(1290),
                available: Some(true)
            }
        ));
        w.checked_at = Some(1);
        w.last_cents = Some(1290);
        // The price falls below the limit: one hit.
        assert!(is_hit(
            &w,
            &Offer {
                cents: Some(999),
                available: Some(true)
            }
        ));
        w.last_cents = Some(999);
        // Still below at the next check: nothing new.
        assert!(!is_hit(
            &w,
            &Offer {
                cents: Some(999),
                available: Some(true)
            }
        ));
        // It rises and falls again: a second hit.
        w.last_cents = Some(1100);
        assert!(is_hit(
            &w,
            &Offer {
                cents: Some(950),
                available: Some(true)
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
                available: Some(true)
            }
        ));
        a.last_available = Some(true);
        assert!(!is_hit(
            &a,
            &Offer {
                cents: Some(1),
                available: Some(true)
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
    fn a_watch_needs_a_goal_a_safe_address_and_stays_under_the_limit() {
        let _lock = super::super::tests::ORIGIN_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::super::set_test_origin(None);
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let code = |v: Value| create(&app, &bot.id, &v).err().map(|e| e.code);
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
