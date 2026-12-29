//! Who may use the user routes (ADR 35): the login key of this server, or `AUTH_PASSWORD`.
//!
//! The server listens on loopback only, but loopback is not the user: an Orbi's command on the
//! user's Mac reaches the same port through the app's SSH tunnel. So every user route wants a
//! secret. `DATA_DIR/login.key` always exists, also on servers without a password; the Mac app
//! reads it over SSH (or keeps the one the user pasted) and signs its window in. It is never
//! logged and never sent to an Orbi.

use crate::runner::{App, lock};
use axum::Json;
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::collections::HashMap;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The cookie of a signed-in window. Only the Mac app's window has one: a cookie of 127.0.0.1 goes
/// to every port there, so in a normal browser any local web server could collect it.
const COOKIE: &str = "orbitbot_login";

const FILE: &str = "login.key";

/// Wrong passwords allowed per sender and window.
const MISSES: u32 = 10;
const WINDOW: Duration = Duration::from_secs(60);

/// A password shorter than this is worth a warning at the start.
const GOOD_PASSWORD: usize = 16;

/// The login key of this server: 64 hex digits in a file only its account reads. Made once;
/// deleting the file and restarting makes a new one and signs everybody out.
pub fn key(data_dir: &Path) -> Result<String, String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let path = data_dir.join(FILE);
    let fail = |what: &str, error: std::io::Error| {
        format!("Could not {what} the login key {}: {error}", path.display())
    };
    match std::fs::read_to_string(&path) {
        Ok(text) if valid(text.trim()) => {
            // A restored backup may have opened it to others.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|error| fail("protect", error))?;
            return Ok(text.trim().to_string());
        }
        // Empty or damaged: a key nobody can have is no reason to keep the user out.
        Ok(_) => std::fs::remove_file(&path).map_err(|error| fail("replace", error))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(fail("read", error)),
    }
    let key = crate::hex(&crate::random_bytes(32));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut file| file.write_all(format!("{key}\n").as_bytes()))
        .map_err(|error| fail("write", error))?;
    info!("auth", "Made the login key {}", path.display());
    Ok(key)
}

fn valid(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn warn_about(password: &str) {
    if !password.is_empty() && password.chars().count() < GOOD_PASSWORD {
        warn!(
            "auth",
            "AUTH_PASSWORD is shorter than {GOOD_PASSWORD} characters. Take a long, random one: it is all that protects a server on the internet."
        );
    }
}

/// Wrong passwords per sender.
#[derive(Default)]
pub struct Misses(Mutex<HashMap<String, (Instant, u32)>>);

impl Misses {
    fn locked(&self, sender: &str) -> bool {
        lock(&self.0)
            .get(sender)
            .is_some_and(|(since, count)| since.elapsed() < WINDOW && *count >= MISSES)
    }

    /// Counts a wrong password. True for the one that locks the sender out.
    fn missed(&self, sender: &str) -> bool {
        let mut misses = lock(&self.0);
        if misses.len() > 1000 {
            // Senders must not grow the map without end; the locks that still hold stay.
            misses.retain(|_, (since, count)| since.elapsed() < WINDOW && *count >= MISSES);
        }
        let entry = misses
            .entry(sender.to_string())
            .or_insert_with(|| (Instant::now(), 0));
        if entry.0.elapsed() >= WINDOW {
            *entry = (Instant::now(), 0);
        }
        entry.1 += 1;
        entry.1 == MISSES
    }
}

/// Who sent this: the peer, or behind Caddy (a peer on this computer) the last address in
/// `X-Forwarded-For`, which Caddy itself wrote. Without the header every local caller shares one
/// name. An IPv6 user owns a whole /64, so that is one sender.
fn sender(headers: &HeaderMap, peer: Option<IpAddr>) -> String {
    let client = match peer {
        Some(peer) if !peer.is_loopback() => Some(peer),
        _ => headers
            .get_all("x-forwarded-for")
            .iter()
            .next_back()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.rsplit(',').next())
            .and_then(|value| value.trim().parse().ok()),
    };
    match client.map(|ip| ip.to_canonical()) {
        Some(IpAddr::V6(ip)) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
        Some(ip) => ip.to_string(),
        None => "local".into(),
    }
}

/// The password of `Authorization: Basic` (any user name).
fn basic(headers: &HeaderMap) -> Option<Vec<u8>> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let credentials = crate::text::base64_decode(value.strip_prefix("Basic ")?)?;
    let password = credentials.splitn(2, |byte| *byte == b':').nth(1);
    Some(password.unwrap_or_default().to_vec())
}

fn has_cookie(headers: &HeaderMap, key: &str) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(name, value)| name == COOKIE && crate::same(value.as_bytes(), key.as_bytes()))
}

/// Checks a request for a user route. `Err` is the finished refusal.
#[allow(clippy::result_large_err)] // the refusal is an answer, not an error that travels
pub fn check(app: &App, req: &Request) -> Result<(), Response> {
    let headers = req.headers();
    let open = app.cfg.password.is_empty();
    // No password means loopback only. Check Host, so a web page can't reach this server through
    // DNS rebinding. Only the name matters: the Mac app's SSH tunnel may listen on another local
    // port when its usual one is taken.
    if open && !loopback_host(text(headers, header::HOST)) {
        return Err((StatusCode::FORBIDDEN, "Unknown Host header").into_response());
    }
    let given = basic(headers);
    // The key first: guessing passwords never shuts out the Mac app.
    if has_cookie(headers, &app.login_key)
        || given
            .as_ref()
            .is_some_and(|given| crate::same(given, app.login_key.as_bytes()))
    {
        return Ok(());
    }
    if open {
        return Err(if navigation(req) {
            page(app, headers, StatusCode::UNAUTHORIZED, false)
        } else {
            required()
        });
    }
    // A request without a password is a browser's first visit, not a guess. The app's window has
    // no prompt for one; it comes through the SSH tunnel.
    let Some(given) = given else {
        let tunnel = app_window(headers) && loopback_host(text(headers, header::HOST));
        return Err(if tunnel && navigation(req) {
            page(app, headers, StatusCode::UNAUTHORIZED, false)
        } else {
            required()
        });
    };
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| peer.ip());
    let sender = sender(headers, peer);
    if app.password_misses.locked(&sender) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many wrong passwords. Try again in a minute.",
        )
            .into_response());
    }
    if crate::same(&given, app.cfg.password.as_bytes()) {
        return Ok(());
    }
    if app.password_misses.missed(&sender) {
        warn!(
            "auth",
            "{MISSES} wrong passwords within a minute from {sender}; it is refused until the minute is over"
        );
    }
    Err(required())
}

fn required() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"OrbitBot\"")],
        "Login required",
    )
        .into_response()
}

/// Somebody opens the app in a window, instead of a script or the app's own requests.
fn navigation(req: &Request) -> bool {
    *req.method() == Method::GET
        && !req.uri().path().starts_with("/api/")
        && text(req.headers(), header::ACCEPT).contains("text/html")
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

/// The Mac app's window: WebKit on macOS without the name of a browser. It shows no password
/// prompt, so an app that does not know the key (it could not read it, or it is older than this
/// server) gets a form.
fn app_window(headers: &HeaderMap) -> bool {
    let agent = text(headers, header::USER_AGENT);
    agent.contains("Macintosh")
        && agent.contains("AppleWebKit/")
        && !["Safari/", "Chrome/", "Firefox/", "Edg/"]
            .iter()
            .any(|browser| agent.contains(browser))
}

/// A Host header naming this computer (127.0.0.1, localhost or [::1]) with any port.
pub fn loopback_host(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|allowed| name.eq_ignore_ascii_case(allowed))
}

/// The language of the page: the one of the settings. A new server has none until the first window is in, and
/// this page comes before that: then the first language of the browser, as in the app (`pickLanguage`).
fn speaks_german(settings: &Value, accepted: &str) -> bool {
    match settings["language"].as_str() {
        Some(language) => language == "de",
        None => accepted.trim_start().to_ascii_lowercase().starts_with("de"),
    }
}

/// What a window without the key sees: where the key is, and in the Mac app a field for it.
fn page(app: &App, headers: &HeaderMap, status: StatusCode, wrong: bool) -> Response {
    let german = speaks_german(&app.settings(), text(headers, header::ACCEPT_LANGUAGE));
    let tr = |de: &'static str, en: &'static str| if german { de } else { en };
    let nonce = crate::hex(&crate::random_bytes(16));
    let form = app_window(headers);
    let file = app.cfg.data_dir.join(FILE);
    let file = file.display().to_string();
    let file = file
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let language = tr("de", "en");
    let title = tr("Anmelden", "Sign in");
    let lead = if form {
        tr(
            "Die App konnte den Schlüssel dieses Servers nicht selbst lesen. Füge ihn hier ein. Eine aktuelle OrbitBot-App merkt ihn sich, eine ältere fragt nach jedem Start wieder.",
            "The app could not read the key of this server by itself. Paste it here. A current OrbitBot app remembers it, an older one asks again after every start.",
        )
    } else {
        tr(
            "Lade die Seite neu und gib den Schlüssel des Servers als Passwort ein. Der Benutzername ist egal.",
            "Reload the page and enter the key of the server as the password. Any user name will do.",
        )
    };
    let place = tr(
        "So zeigst du den Schlüssel auf dem Server an:",
        "This shows the key on the server:",
    );
    let error = if wrong {
        format!(
            "<p class=\"error\" role=\"alert\">{}</p>",
            tr(
                "Dieser Schlüssel passt nicht. Kopiere ihn noch einmal komplett.",
                "This key does not match. Copy it again, all of it."
            )
        )
    } else {
        String::new()
    };
    let form = if form {
        format!(
            "<form method=\"post\" action=\"/login\"><label for=\"key\">{}</label><input id=\"key\" name=\"key\" type=\"password\" autocomplete=\"off\" autofocus required>{error}<button>{title}</button></form>",
            tr("Schlüssel", "Key"),
        )
    } else {
        String::new()
    };
    let html = format!(
        "<!doctype html><html lang=\"{language}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>OrbitBot</title><style nonce=\"{nonce}\">\
         :root{{color-scheme:light dark}}body{{font:15px/1.5 -apple-system,system-ui,sans-serif;max-width:420px;margin:18vh auto 0;padding:0 24px}}\
         h1{{font-size:22px;margin:0 0 8px}}code{{display:block;padding:10px 12px;border-radius:10px;background:color-mix(in srgb,currentColor 8%,transparent);overflow-wrap:anywhere}}\
         label{{display:block;margin:20px 0 6px}}input,button{{font:inherit;box-sizing:border-box;width:100%;height:40px;border-radius:10px;border:1px solid color-mix(in srgb,currentColor 25%,transparent);padding:0 12px}}\
         button{{margin-top:12px}}.error{{margin:8px 0 0;color:#d33}}</style>\
         <main><h1>{title}</h1><p>{lead}</p><p>{place}</p><code>sudo cat {file}</code>{form}</main></html>"
    );
    let mut response = (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (
                header::CONTENT_SECURITY_POLICY,
                format!("default-src 'none'; style-src 'nonce-{nonce}'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"),
            ),
        ],
        html,
    )
        .into_response();
    if !app_window(headers) {
        // The browser asks itself and keeps the key for this very address and port.
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Basic realm=\"OrbitBot\""),
        );
    }
    response
}

/// `GET /login?challenge=<32 to 128 hex digits>`: which file holds the login key of this very
/// server, and the proof that it has the key. So the Mac app reads the right file over SSH, never a
/// fixed path that belongs to another installation, and tells a right key from a wrong one without
/// sending either. The key has 256 random bits: nobody finds it from proofs. Only for the tunnel
/// (a loopback Host): the path is of no use to others.
pub async fn prove(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !loopback_host(text(&headers, header::HOST)) {
        return (StatusCode::FORBIDDEN, "Unknown Host header").into_response();
    }
    // Somebody reloads the address the form was sent to.
    let Some(challenge) = query.get("challenge") else {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/")]).into_response();
    };
    if !(32..=128).contains(&challenge.len())
        || !challenge.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return (StatusCode::BAD_REQUEST, "challenge: 32 to 128 hex digits").into_response();
    }
    let file = app.cfg.data_dir.join(FILE);
    let answer = json!({"keyFile": file, "proof": proof(&app.login_key, challenge)});
    ([(header::CACHE_CONTROL, "no-store")], Json(answer)).into_response()
}

/// The words in front keep this apart from every other use of the key.
fn proof(key: &str, challenge: &str) -> String {
    let mut mac =
        <Hmac<Sha1> as Mac>::new_from_slice(key.as_bytes()).expect("HMAC takes any key length");
    mac.update(format!("orbitbot-login:{challenge}").as_bytes());
    crate::hex(&mac.finalize().into_bytes())
}

/// `POST /login`, the form of `page`: only the window of the Mac app may keep the key in a cookie.
pub async fn submit(State(app): State<Arc<App>>, headers: HeaderMap, body: String) -> Response {
    if app.cfg.password.is_empty() && !loopback_host(text(&headers, header::HOST)) {
        return (StatusCode::FORBIDDEN, "Unknown Host header").into_response();
    }
    if crate::cross_site_write(&Method::POST, &headers) || !app_window(&headers) {
        return (StatusCode::FORBIDDEN, "Only the OrbitBot app signs in here").into_response();
    }
    // The key is hex, so only blanks around a pasted one arrive encoded ("+", "%0A").
    let given = body
        .split('&')
        .find_map(|pair| pair.strip_prefix("key="))
        .and_then(|value| {
            value
                .split(['+', '%'])
                .find_map(|part| part.get(part.len().checked_sub(app.login_key.len())?..))
        })
        .unwrap_or_default();
    if !crate::same(given.as_bytes(), app.login_key.as_bytes()) {
        return page(&app, &headers, StatusCode::UNAUTHORIZED, true);
    }
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, "/".to_string()),
            (header::SET_COOKIE, cookie(&app.login_key, &headers)),
        ],
    )
        .into_response()
}

/// `Secure` once a proxy in front says the browser came over HTTPS. The window of the Mac app comes
/// through its tunnel over plain HTTP and would lose such a cookie. Who sends a wrong header only
/// changes their own cookie.
fn cookie(key: &str, headers: &HeaderMap) -> String {
    let https = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("https"));
    let secure = if https { "; Secure" } else { "" };
    format!("{COOKIE}={key}; Path=/; HttpOnly; SameSite=Lax{secure}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cookie_is_secure_only_behind_https() {
        let of = |pairs: &[(&'static str, &str)]| cookie("k", &headers(pairs));
        let plain = format!("{COOKIE}=k; Path=/; HttpOnly; SameSite=Lax");
        assert_eq!(of(&[]), plain);
        assert_eq!(of(&[("x-forwarded-proto", "http")]), plain);
        assert_eq!(
            of(&[("x-forwarded-proto", "https")]),
            format!("{plain}; Secure")
        );
    }

    #[test]
    fn a_new_server_greets_in_the_language_of_the_browser() {
        let new = json!({"language": null});
        assert!(speaks_german(&new, "de-DE,de;q=0.9,en;q=0.8"));
        assert!(!speaks_german(&new, "en-US,de;q=0.5"));
        assert!(!speaks_german(&new, ""));
        assert!(!speaks_german(&json!({"language": "en"}), "de-DE"));
        assert!(speaks_german(&json!({"language": "de"}), "en-US"));
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| {
                (
                    header::HeaderName::from_static(name),
                    value.parse().unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn the_key_is_made_once_and_only_the_server_reads_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-login-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = key(&dir).unwrap();
        assert!(valid(&first));
        let file = dir.join(FILE);
        let mode = || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o600);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(key(&dir).unwrap(), first, "it stays over a restart");
        assert_eq!(mode(), 0o600);
        // A damaged file would otherwise accept an empty or short key.
        std::fs::write(&file, "\n").unwrap();
        let second = key(&dir).unwrap();
        assert!(valid(&second) && second != first);
        assert_eq!(mode(), 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_sender_is_the_address_caddy_wrote() {
        let local = Some("127.0.0.1".parse().unwrap());
        let far = Some("198.51.100.7".parse().unwrap());
        let from = |value: &str, peer| sender(&headers(&[("x-forwarded-for", value)]), peer);
        assert_eq!(from("203.0.113.5", local), "203.0.113.5");
        // What the client wrote itself stands in front and does not count.
        assert_eq!(from("1.1.1.1, 203.0.113.5", local), "203.0.113.5");
        assert_eq!(from("2001:db8:1:2:3::4", local), "2001:db8:1:2::/64");
        assert_eq!(from("nonsense", local), "local");
        assert_eq!(sender(&HeaderMap::new(), local), "local");
        // Without a proxy on this computer the header is the caller's own claim.
        assert_eq!(from("203.0.113.5", far), "198.51.100.7");
    }

    #[test]
    fn only_the_window_of_the_mac_app_gets_the_form() {
        const MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";
        let app = |agent: &str| app_window(&headers(&[("user-agent", agent)]));
        assert!(app(MAC));
        assert!(!app(&format!("{MAC} Version/26.0 Safari/605.1.15")));
        assert!(!app(&format!("{MAC} Chrome/143.0.0.0 Safari/537.36")));
        // OrbitBot on the home screen of an iPhone has no "Safari/" either.
        assert!(!app(
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148"
        ));
        assert!(!app("curl/8.7.1"));
    }

    /// The same numbers stand in the app's `connection.rs`.
    #[test]
    fn the_proof_is_what_the_app_expects() {
        assert_eq!(
            proof(
                &"00112233445566778899aabbccddeeff".repeat(2),
                "0123456789abcdef0123456789abcdef"
            ),
            "d90d5273976b9eeb09c6ca30e011be45dcde1b5f"
        );
    }

    #[test]
    fn a_cookie_or_basic_password_is_read_from_its_place() {
        let key = "a".repeat(64);
        let good = format!("theme=dark; {COOKIE}={key}");
        assert!(has_cookie(&headers(&[("cookie", &good)]), &key));
        assert!(!has_cookie(
            &headers(&[("cookie", &format!("x{COOKIE}={key}"))]),
            &key
        ));
        assert!(!has_cookie(
            &headers(&[("cookie", &format!("{COOKIE}="))]),
            &key
        ));
        assert_eq!(
            basic(&headers(&[("authorization", "Basic dTpodW50ZXIy")])).unwrap(),
            b"hunter2"
        );
        assert!(basic(&HeaderMap::new()).is_none());
    }
}
