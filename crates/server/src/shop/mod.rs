//! Shopping (ADR 29): cart, orders, pay path A, parcels, price and availability watches. The
//! server owns the money path: an order only ever pays after "Erlauben" on its approval card
//! (D2), and only becomes `paid` when the user, the Orbi and (with a sandbox) the page agree
//! (D28). Card data is never handled here.

pub mod cart;
pub mod cart_paid;
#[cfg(test)]
mod cart_paid_tests;
pub mod grant;
pub mod order;
pub mod parcel;
pub mod pay_a;
pub mod pay_answer;
pub mod pay_b;
pub mod pay_c;
pub mod pay_own;
pub mod recipes;
pub mod store;
pub mod watch;

use std::sync::RwLock;

/// The one loopback origin the tests may treat like a shop (`SHOP_TEST_ORIGIN`, D9). Never set in production.
static TEST_ORIGIN: RwLock<Option<String>> = RwLock::new(None);

/// Reads `SHOP_TEST_ORIGIN`. Only `http://127.0.0.1:<port>` is accepted; anything else stops the server.
pub fn init() -> Result<(), String> {
    // Short timers for the tests; production leaves them unset (15 minutes, 6 hours).
    let seconds = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
    };
    if let Some(n) = seconds("SHOP_ORDER_EXPIRES_SECONDS") {
        order::set_ttl_seconds(n);
    }
    if let Some(n) = seconds("SHOP_WATCH_INTERVAL_SECONDS") {
        watch::set_interval_seconds(n);
    }
    if let Some(n) = seconds("SHOP_PAY_TIMEOUT_SECONDS") {
        pay_a::set_pay_timeout_seconds(n);
    }
    let Ok(value) = std::env::var("SHOP_TEST_ORIGIN") else {
        return Ok(());
    };
    let value = value.trim().trim_end_matches('/').to_string();
    if value.is_empty() {
        return Ok(());
    }
    let port_ok = value
        .strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()));
    if !port_ok {
        return Err(
            "SHOP_TEST_ORIGIN must be http://127.0.0.1:<port> (a loopback test shop)".into(),
        );
    }
    set_test_origin(Some(value));
    Ok(())
}

pub fn test_origin() -> Option<String> {
    TEST_ORIGIN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn set_test_origin(origin: Option<String>) {
    *TEST_ORIGIN.write().unwrap_or_else(|e| e.into_inner()) = origin;
}

/// `https://host[:port]` of a web address, lower case, or `None`. Plain `http` counts only for the test origin.
pub fn origin_of(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_lowercase();
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    let origin = format!("{}://{host}{port}", parsed.scheme());
    match parsed.scheme() {
        "https" => Some(origin),
        "http" if test_origin().as_deref() == Some(origin.as_str()) => Some(origin),
        _ => None,
    }
}

/// The shop's short name for a card: the host without `www.`.
pub fn domain_of(origin: &str) -> String {
    let host = origin.split("://").nth(1).unwrap_or(origin);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// A stable colour per shop for its round logo (`#rrggbb`).
pub fn color_of(domain: &str) -> &'static str {
    const COLORS: [&str; 8] = [
        "#d6001c", "#3378ec", "#43a561", "#df6521", "#8152eb", "#199ecd", "#b53acb", "#8a6038",
    ];
    let sum = domain.bytes().fold(0usize, |n, b| {
        n.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    COLORS[sum % COLORS.len()]
}

/// `12,90 €` for a price in cents.
pub fn money(cents: i64, currency: &str) -> String {
    let symbol = match currency {
        "EUR" => "€",
        other => other,
    };
    format!("{} {symbol}", amount(cents))
}

/// `12,90` for a price in cents whose currency nobody knows yet.
pub fn amount(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.abs();
    format!("{sign}{},{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The test origin is process-wide: tests that set it take this lock first.
    pub static ORIGIN_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn origins_are_https_only_and_plain_http_only_for_the_test_origin() {
        let _lock = ORIGIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_test_origin(None);
        assert_eq!(
            origin_of("https://www.Otto.de/x?y=1").as_deref(),
            Some("https://www.otto.de")
        );
        assert_eq!(origin_of("http://127.0.0.1:4242/x"), None);
        assert_eq!(origin_of("https://user:pw@otto.de/"), None);
        assert_eq!(origin_of("javascript:alert(1)"), None);
        set_test_origin(Some("http://127.0.0.1:4242".into()));
        assert_eq!(
            origin_of("http://127.0.0.1:4242/checkout").as_deref(),
            Some("http://127.0.0.1:4242")
        );
        assert_eq!(origin_of("http://127.0.0.1:4243/checkout"), None);
        assert_eq!(origin_of("http://evil.example/"), None);
        set_test_origin(None);
    }

    #[test]
    fn money_reads_like_the_user_writes_it() {
        assert_eq!(money(1290, "EUR"), "12,90 €");
        assert_eq!(money(5, "EUR"), "0,05 €");
        assert_eq!(money(100000, "CHF"), "1000,00 CHF");
    }
}
