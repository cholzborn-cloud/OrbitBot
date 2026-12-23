//! Places (step 7, W1-TRAVEL): Photon search over OpenStreetMap data, and the pieces the
//! weather and the map data share: the project's User-Agent, the upstream override for tests
//! and a token bucket that keeps us at one request per second towards the free public services.
//! The maintainer's contact is never part of the User-Agent.

use serde_json::{Value, json};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const PHOTON: &str = "https://photon.komoot.io";

/// `OrbitBot/<version>`: names the project, never a person.
pub fn user_agent() -> String {
    format!("OrbitBot/{}", env!("CARGO_PKG_VERSION"))
}

/// True for `http://127.0.0.1`, `http://localhost` and `http://[::1]` (with an optional port and
/// path), without a user name or password: the address a client really connects to is then the
/// loopback one.
pub fn is_loopback_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "http"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// A local fake replaces the public services (tests, test instance).
pub fn fake_upstream() -> bool {
    std::env::var("TRAVEL_UPSTREAM").is_ok_and(|base| is_loopback_url(&base))
}

/// The base of a public service. `TRAVEL_UPSTREAM` (tests and the test instance) replaces every
/// public base with `<it>/<fake_path>`, but only when it is a loopback address: a typo can never
/// send test traffic to a real server, and the variable can never name a real one.
pub fn upstream(default: &str, fake_path: &str) -> String {
    match std::env::var("TRAVEL_UPSTREAM") {
        Ok(base) if is_loopback_url(&base) => {
            format!("{}/{fake_path}", base.trim_end_matches('/'))
        }
        _ => default.to_string(),
    }
}

/// A token bucket: `cap` tokens at most, one more every `every`; a caller waits for its token.
pub struct Throttle {
    cap: f64,
    every: Duration,
    state: Mutex<(f64, Instant)>,
}

impl Throttle {
    pub fn new(cap: f64, every: Duration) -> Self {
        Self {
            cap,
            every,
            state: Mutex::new((cap, Instant::now())),
        }
    }

    /// Takes a token at `now`: `Some(wait)` is how long the caller waits before it may send
    /// (zero when a token was free), `None` when the wait would be longer than `max_wait`.
    pub fn reserve(&self, now: Instant, max_wait: Duration) -> Option<Duration> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let earned =
            now.saturating_duration_since(state.1).as_secs_f64() / self.every.as_secs_f64();
        let tokens = (state.0 + earned).min(self.cap);
        let wait = if tokens >= 1.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64((1.0 - tokens) * self.every.as_secs_f64())
        };
        if wait > max_wait {
            return None;
        }
        *state = (tokens - 1.0, now);
        Some(wait)
    }

    /// Blocks until a token is free. `false` when that would take longer than `max_wait`.
    /// With a local fake as the upstream (`TRAVEL_UPSTREAM`) nobody is protected, so nobody waits.
    pub fn acquire(&self, max_wait: Duration) -> bool {
        if fake_upstream() {
            return true;
        }
        match self.reserve(Instant::now(), max_wait) {
            Some(wait) => {
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
                true
            }
            None => false,
        }
    }
}

/// Why a lookup failed; the route turns it into a coded error.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// The one-request-per-second limit holds the request back for too long.
    Busy,
    /// The service did not answer or answered nonsense.
    Unavailable,
}

/// One request per second towards Photon, no burst.
static PHOTON_BUCKET: LazyLock<Throttle> =
    LazyLock::new(|| Throttle::new(1.0, Duration::from_secs(1)));

/// How long the weather services and the tile server may take.
const SERVICE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long Photon may take: it answered only after 35 to 50 seconds on 2026-12-09, so it gets a minute
/// (the maintainer's decision); weather lookups wait for it, too.
const PHOTON_TIMEOUT: Duration = Duration::from_secs(60);

/// The shared HTTP client settings of the travel services: the project's User-Agent, short timeouts, no redirects.
pub fn client() -> Result<reqwest::blocking::Client, Failure> {
    client_with(SERVICE_TIMEOUT)
}

/// The same client with its own timeout.
pub fn client_with(timeout: Duration) -> Result<reqwest::blocking::Client, Failure> {
    reqwest::blocking::Client::builder()
        .user_agent(user_agent())
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Failure::Unavailable)
}

/// German names for the OSM values people search for most; anything else is shown as OSM names it.
fn kind_of(key: &str, value: &str) -> String {
    let known = match value {
        "restaurant" => "Restaurant",
        "cafe" => "Café",
        "bar" => "Bar",
        "pub" => "Kneipe",
        "fast_food" => "Imbiss",
        "biergarten" => "Biergarten",
        "hotel" => "Hotel",
        "hostel" => "Hostel",
        "guest_house" => "Pension",
        "museum" => "Museum",
        "attraction" => "Sehenswürdigkeit",
        "viewpoint" => "Aussichtspunkt",
        "pharmacy" => "Apotheke",
        "supermarket" => "Supermarkt",
        "bakery" => "Bäckerei",
        "station" => "Bahnhof",
        "aerodrome" => "Flughafen",
        "city" => "Stadt",
        "town" => "Stadt",
        "village" => "Dorf",
        "park" => "Park",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    if key == "place" || value.is_empty() {
        return String::new();
    }
    value.replace('_', " ")
}

/// The places of a Photon GeoJSON answer: `{name, kind, address, lat, lon, countrycode, osm?, opening_hours?}`;
/// `osm` is the OpenStreetMap entry ("N123"), the key for its details (`place_details.rs`).
/// Entries without a name or without a point are dropped.
pub fn parse_photon(body: &Value) -> Vec<Value> {
    let Some(features) = body["features"].as_array() else {
        return Vec::new();
    };
    features
        .iter()
        .filter_map(|f| {
            let p = &f["properties"];
            let coords = f["geometry"]["coordinates"].as_array()?;
            let (lon, lat) = (coords.first()?.as_f64()?, coords.get(1)?.as_f64()?);
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return None;
            }
            let text = |k: &str| p[k].as_str().map(str::trim).filter(|s| !s.is_empty());
            let name = text("name").or_else(|| text("street"))?;
            let street = match (text("street"), text("housenumber")) {
                (Some(s), Some(n)) => Some(format!("{s} {n}")),
                (Some(s), None) => Some(s.to_string()),
                _ => None,
            };
            let town = match (text("postcode"), text("city").or_else(|| text("county"))) {
                (Some(z), Some(c)) => Some(format!("{z} {c}")),
                (None, Some(c)) => Some(c.to_string()),
                (Some(z), None) => Some(z.to_string()),
                _ => None,
            };
            let address = [street, town, text("country").map(String::from)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ");
            let mut place = json!({
                "name": name,
                "kind": kind_of(text("osm_key").unwrap_or(""), text("osm_value").unwrap_or("")),
                "address": address,
                "lat": lat,
                "lon": lon,
                "countrycode": text("countrycode").unwrap_or("").to_uppercase(),
            });
            if let (Some(kind @ ("N" | "W" | "R")), Some(id)) =
                (text("osm_type"), p["osm_id"].as_u64())
            {
                place["osm"] = json!(format!("{kind}{id}"));
            }
            if let Some(hours) = text("opening_hours") {
                place["opening_hours"] = json!(hours);
            }
            Some(place)
        })
        .collect()
}

/// Photon search: at most `limit` (1 to 10) places for `query`, German names where OSM has them.
pub fn search(query: &str, limit: usize) -> Result<Vec<Value>, Failure> {
    search_within(query, limit, PHOTON_TIMEOUT)
}

/// The same with its own patience: for its turn (at most 5 seconds) and Photon's answer together.
pub fn search_within(query: &str, limit: usize, timeout: Duration) -> Result<Vec<Value>, Failure> {
    let start = Instant::now();
    if !PHOTON_BUCKET.acquire(timeout.min(Duration::from_secs(5))) {
        return Err(Failure::Busy);
    }
    let timeout = timeout
        .saturating_sub(start.elapsed())
        .max(Duration::from_secs(1));
    let url = format!("{}/api/", upstream(PHOTON, "photon"));
    let response = client_with(timeout)?
        .get(url)
        .query(&[
            ("q", query),
            ("limit", &limit.clamp(1, 10).to_string()),
            ("lang", "de"),
        ])
        .send()
        .map_err(|_| Failure::Unavailable)?;
    if !response.status().is_success() {
        return Err(Failure::Unavailable);
    }
    let body: Value = response.json().map_err(|_| Failure::Unavailable)?;
    Ok(parse_photon(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photon_gets_a_minute_and_the_other_services_ten_seconds() {
        assert_eq!(PHOTON_TIMEOUT, Duration::from_secs(60));
        assert_eq!(SERVICE_TIMEOUT, Duration::from_secs(10));
        assert!(client_with(PHOTON_TIMEOUT).is_ok());
    }

    #[test]
    fn photon_parse() {
        let body = json!({"features": [
            {"geometry": {"coordinates": [-9.1303, 38.7118]}, "properties": {
                "name": "Antú Alfama", "street": "Rua de São Miguel", "housenumber": "2", "postcode": "1100-544",
                "city": "Lisboa", "country": "Portugal", "countrycode": "pt", "osm_key": "amenity",
                "osm_value": "restaurant", "osm_type": "N", "osm_id": 42, "opening_hours": "Mo-Su 12:00-23:00"}},
            {"geometry": {"coordinates": [11.5754, 48.1372]}, "properties": {
                "name": "München", "country": "Deutschland", "countrycode": "DE", "osm_key": "place", "osm_value": "city"}},
            {"geometry": {"coordinates": [1.0, 99.0]}, "properties": {"name": "Zu hoch"}},
            {"geometry": {"coordinates": [1.0, 2.0]}, "properties": {"osm_value": "x"}}
        ]});
        let places = parse_photon(&body);
        assert_eq!(places.len(), 2);
        assert_eq!(places[0]["name"], "Antú Alfama");
        assert_eq!(places[0]["kind"], "Restaurant");
        assert_eq!(
            places[0]["address"],
            "Rua de São Miguel 2, 1100-544 Lisboa, Portugal"
        );
        assert_eq!(places[0]["countrycode"], "PT");
        assert_eq!(places[0]["osm"], "N42");
        assert_eq!(places[0]["opening_hours"], "Mo-Su 12:00-23:00");
        assert_eq!(places[1]["kind"], "Stadt");
        assert_eq!(places[1]["address"], "Deutschland");
        assert!(places[1].get("opening_hours").is_none());
        assert!(parse_photon(&json!({})).is_empty());
    }

    #[test]
    fn token_bucket_allows_one_per_second() {
        let start = Instant::now();
        let bucket = Throttle::new(1.0, Duration::from_secs(1));
        let t0 = start + Duration::from_secs(10);
        assert_eq!(
            bucket.reserve(t0, Duration::from_secs(5)),
            Some(Duration::ZERO)
        );
        // The next one in the same instant waits a second, the one after that two.
        assert_eq!(
            bucket.reserve(t0, Duration::from_secs(5)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            bucket.reserve(t0, Duration::from_secs(5)),
            Some(Duration::from_secs(2))
        );
        // Too long a queue is refused and takes no token.
        assert_eq!(bucket.reserve(t0, Duration::from_millis(500)), None);
        assert_eq!(
            bucket.reserve(t0 + Duration::from_secs(10), Duration::from_secs(5)),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn token_bucket_bursts_up_to_its_size() {
        let bucket = Throttle::new(9.0, Duration::from_secs(1));
        let now = Instant::now();
        for _ in 0..9 {
            assert_eq!(
                bucket.reserve(now, Duration::from_secs(1)),
                Some(Duration::ZERO)
            );
        }
        assert_eq!(
            bucket.reserve(now, Duration::from_secs(5)),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn the_upstream_override_is_loopback_only() {
        assert!(is_loopback_url("http://127.0.0.1:7531"));
        assert!(is_loopback_url("http://localhost/x"));
        assert!(is_loopback_url("http://[::1]:80"));
        assert!(!is_loopback_url("https://127.0.0.1"));
        assert!(!is_loopback_url("http://evil.example"));
        assert!(!is_loopback_url("http://127.0.0.1.evil.example"));
        assert!(!is_loopback_url("http://localhost.evil.example/"));
        assert!(!is_loopback_url("http://127.0.0.1:80@evil.example"));
        assert!(!is_loopback_url("http://localhost@evil.example"));
        assert!(!is_loopback_url("http://user:pw@127.0.0.1"));
        assert!(!is_loopback_url("not a url"));
    }

    #[test]
    fn user_agent_names_the_project_only() {
        let agent = user_agent();
        assert!(agent.starts_with("OrbitBot/"));
        // The ADR form "OrbitBot/<version> (+<repo url>)" is allowed; a person's contact is not.
        assert!(!agent.contains('@') && !agent.to_lowercase().contains("mailto"));
    }
}
