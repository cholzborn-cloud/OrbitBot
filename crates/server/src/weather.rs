//! Weather (step 7, W1-TRAVEL): Bright Sky (DWD) in Germany, Open-Meteo everywhere else. Both are
//! free, keyless HTTPS services. The answer is the data of the `weather` block card
//! (`cards/day.rs`), so an Orbi can pass it to `botctl show` unchanged. Answers are kept for
//! 15 minutes per place.

use crate::place::{self, Failure};
use chrono::{Datelike, Duration as Days, NaiveDate, Weekday};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const BRIGHT_SKY: &str = "https://api.brightsky.dev";
const OPEN_METEO: &str = "https://api.open-meteo.com";
const FRESH: Duration = Duration::from_secs(15 * 60);
pub const MAX_DAYS: usize = 10;
/// A week: the card shows five days and the rest behind "Mehr anzeigen", and `--day` reaches
/// every day of the coming week without `--days`.
pub const DEFAULT_DAYS: usize = 7;
/// The days the card shows before "Mehr anzeigen" (`WX_DAYS` in `core/blocks-day.js`).
const CARD_DAYS: usize = 5;
// Checked when building: with fewer days a real card never shows "Mehr anzeigen", and "next Sunday" needs `--days`.
const _: () = assert!(DEFAULT_DAYS > CARD_DAYS && DEFAULT_DAYS >= 7 && DEFAULT_DAYS <= MAX_DAYS);

#[derive(Debug, PartialEq, Eq)]
pub enum WeatherError {
    /// The place is not known.
    NoPlace,
    /// Too many lookups at once.
    Busy,
    /// A weather service did not answer or answered nonsense.
    Unavailable,
}

impl From<Failure> for WeatherError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Busy => Self::Busy,
            Failure::Unavailable => Self::Unavailable,
        }
    }
}

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, Value)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The weather block for a place name: resolves it with Photon, then asks the right service.
pub fn lookup(place_name: &str, days: usize) -> Result<Value, WeatherError> {
    let days = days.clamp(1, MAX_DAYS);
    let key = format!("{}|{days}", place_name.trim().to_lowercase());
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, block)) = cache.get(&key)
            && at.elapsed() < FRESH
        {
            return Ok(block.clone());
        }
    }
    let found = place::search(place_name, 1)?;
    let spot = found.first().ok_or(WeatherError::NoPlace)?;
    let (lat, lon) = (
        spot["lat"].as_f64().ok_or(WeatherError::Unavailable)?,
        spot["lon"].as_f64().ok_or(WeatherError::Unavailable)?,
    );
    let city = spot["name"].as_str().unwrap_or(place_name);
    let client = place::client()?;
    let block = if spot["countrycode"] == "DE" {
        bright_sky(&client, city, lat, lon, days)?
    } else {
        open_meteo(&client, city, lat, lon, days)?
    };
    remember(key, &block);
    Ok(block)
}

/// Entries kept at most; the oldest go first.
const CACHE_MAX: usize = 500;

/// Stores an answer; first drops what is stale and, when full, the oldest entries.
fn remember(key: String, block: &Value) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|_, (at, _)| at.elapsed() < FRESH);
    while cache.len() >= CACHE_MAX {
        let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        cache.remove(&oldest);
    }
    cache.insert(key, (Instant::now(), block.clone()));
}

fn get_json(
    client: &reqwest::blocking::Client,
    url: String,
    query: &[(&str, String)],
) -> Result<Value, WeatherError> {
    let response = client
        .get(url)
        .query(query)
        .send()
        .map_err(|_| WeatherError::Unavailable)?;
    if !response.status().is_success() {
        return Err(WeatherError::Unavailable);
    }
    response.json().map_err(|_| WeatherError::Unavailable)
}

fn bright_sky(
    client: &reqwest::blocking::Client,
    city: &str,
    lat: f64,
    lon: f64,
    days: usize,
) -> Result<Value, WeatherError> {
    let base = place::upstream(BRIGHT_SKY, "brightsky");
    let point = |extra: Vec<(&'static str, String)>| {
        let mut query = vec![
            ("lat", format!("{lat:.4}")),
            ("lon", format!("{lon:.4}")),
            ("tz", "Europe/Berlin".to_string()),
            ("units", "dwd".to_string()),
        ];
        query.extend(extra);
        query
    };
    let current = get_json(client, format!("{base}/current_weather"), &point(vec![]))?;
    let today = berlin_today(&current);
    let last = today + Days::days(days as i64);
    let hourly = get_json(
        client,
        format!("{base}/weather"),
        &point(vec![
            ("date", today.to_string()),
            ("last_date", last.to_string()),
        ]),
    )?;
    // On a mountain Bright Sky fills a missing reading from a valley station (2026-12-24: 4° on the
    // Zugspitze, measured in Garmisch). Open-Meteo computes for the height of the place.
    if other_height(&current, &hourly) {
        return open_meteo(client, city, lat, lon, days);
    }
    bright_sky_block(city, &current, &hourly, days).ok_or(WeatherError::Unavailable)
}

/// Metres between two stations from which their temperatures are not the same place's.
const HEIGHT_GAP: f64 = 300.0;

/// Whether the current temperature and the forecast of the same hour come from stations at clearly
/// different heights. Without heights nothing is known against the reading.
fn other_height(current: &Value, hourly: &Value) -> bool {
    let height = |answer: &Value, reading: &Value| {
        let id = reading["fallback_source_ids"]["temperature"]
            .as_i64()
            .or_else(|| reading["source_id"].as_i64())?;
        answer["sources"]
            .as_array()?
            .iter()
            .find(|source| source["id"].as_i64() == Some(id))?["height"]
            .as_f64()
    };
    let now = &current["weather"];
    let Some(hour) = now["timestamp"].as_str().and_then(|stamp| stamp.get(..13)) else {
        return false;
    };
    let same_hour = hourly["weather"].as_array().and_then(|hours| {
        hours
            .iter()
            .find(|h| h["timestamp"].as_str().and_then(|t| t.get(..13)) == Some(hour))
    });
    match (
        height(current, now),
        same_hour.and_then(|h| height(hourly, h)),
    ) {
        (Some(a), Some(b)) => (a - b).abs() > HEIGHT_GAP,
        _ => false,
    }
}

/// Today in Germany: the date of the service's own reading (asked with `tz=Europe/Berlin`, so it
/// carries the Berlin time). Without one, the server clock in Berlin time.
fn berlin_today(current: &Value) -> NaiveDate {
    current["weather"]["timestamp"]
        .as_str()
        .and_then(|t| NaiveDate::parse_from_str(t.get(..10)?, "%Y-%m-%d").ok())
        .unwrap_or_else(|| berlin_date(chrono::Utc::now()))
}

/// The date in Berlin at a UTC moment: UTC+1, and UTC+2 in summer time (EU rule: from the last
/// Sunday of March to the last Sunday of October, each at 01:00 UTC).
fn berlin_date(utc: chrono::DateTime<chrono::Utc>) -> NaiveDate {
    let last_sunday = |month: u32| {
        let first_next = NaiveDate::from_ymd_opt(utc.year(), month + 1, 1).unwrap_or_default();
        let last = first_next.pred_opt().unwrap_or_default();
        last - Days::days(i64::from(last.weekday().num_days_from_sunday()))
    };
    let switch = |month: u32| {
        last_sunday(month)
            .and_hms_opt(1, 0, 0)
            .unwrap_or_default()
            .and_utc()
    };
    let summer = utc >= switch(3) && utc < switch(10);
    (utc + Days::hours(if summer { 2 } else { 1 })).date_naive()
}

fn open_meteo(
    client: &reqwest::blocking::Client,
    city: &str,
    lat: f64,
    lon: f64,
    days: usize,
) -> Result<Value, WeatherError> {
    let body = get_json(
        client,
        format!("{}/v1/forecast", place::upstream(OPEN_METEO, "openmeteo")),
        &[
            ("latitude", format!("{lat:.4}")),
            ("longitude", format!("{lon:.4}")),
            (
                "current",
                "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day".into(),
            ),
            ("hourly", "temperature_2m,weather_code,is_day".into()),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max".into(),
            ),
            ("timezone", "auto".into()),
            ("forecast_days", days.to_string()),
        ],
    )?;
    open_meteo_block(city, &body, days).ok_or(WeatherError::Unavailable)
}

// ---------------------------------------------------------------- mapping to the card's fixed words

/// Bright Sky icon names to the card's glyphs and a German condition.
fn bright_icon(icon: &str) -> (&'static str, &'static str) {
    match icon {
        "clear-day" => ("sun", "Sonnig"),
        "clear-night" => ("moon", "Klar"),
        "partly-cloudy-day" | "partly-cloudy-night" => ("part", "Teils bewölkt"),
        "fog" => ("cloud", "Nebel"),
        "wind" => ("cloud", "Windig"),
        "rain" => ("rain", "Regen"),
        "sleet" => ("snow", "Schneeregen"),
        "snow" => ("snow", "Schnee"),
        "hail" => ("snow", "Hagel"),
        "thunderstorm" => ("rain", "Gewitter"),
        _ => ("cloud", "Bewölkt"),
    }
}

/// WMO weather codes (Open-Meteo) to the card's glyphs and a German condition.
fn wmo(code: i64, day: bool) -> (&'static str, &'static str) {
    match code {
        0 if day => ("sun", "Sonnig"),
        0 => ("moon", "Klar"),
        1 if day => ("sun", "Überwiegend sonnig"),
        1 => ("moon", "Überwiegend klar"),
        2 => ("part", "Teils bewölkt"),
        45 | 48 => ("cloud", "Nebel"),
        51..=57 => ("rain", "Nieselregen"),
        61..=67 => ("rain", "Regen"),
        71..=77 => ("snow", "Schnee"),
        80..=82 => ("rain", "Schauer"),
        85 | 86 => ("snow", "Schneeschauer"),
        95..=99 => ("rain", "Gewitter"),
        _ => ("cloud", "Bewölkt"),
    }
}

fn weekday(date: &str) -> String {
    NaiveDate::parse_from_str(date.get(..10).unwrap_or(""), "%Y-%m-%d")
        .map(|d| {
            match d.weekday() {
                Weekday::Mon => "Mo.",
                Weekday::Tue => "Di.",
                Weekday::Wed => "Mi.",
                Weekday::Thu => "Do.",
                Weekday::Fri => "Fr.",
                Weekday::Sat => "Sa.",
                Weekday::Sun => "So.",
            }
            .to_string()
        })
        .unwrap_or_else(|_| date.to_string())
}

/// `HH` of an ISO timestamp (`2026-12-09T14:00:00+01:00`).
fn hour_label(stamp: &str) -> String {
    stamp
        .get(11..13)
        .map(|h| format!("{h} Uhr"))
        .unwrap_or_default()
}

fn deg(value: f64) -> f64 {
    // `+ 0.0` turns a rounded -0 into 0.
    value.round() + 0.0
}

/// One hour of forecast, whatever the service: ISO stamp, temperature, glyph, rain chance in percent.
struct Hour {
    stamp: String,
    temp: f64,
    icon: &'static str,
    pct: Option<i64>,
}

/// The block from the hours: the next 8 hours (the first labelled "Jetzt") and one entry per day,
/// with the day's glyph taken at noon (or the first hour the service gave).
fn assemble(city: &str, now: &Value, hours: &[Hour], days: usize) -> Option<Value> {
    let stamp = now["stamp"].as_str()?;
    let key = stamp.get(..13)?;
    let upcoming: Vec<&Hour> = hours
        .iter()
        .filter(|h| h.stamp.get(..13) >= Some(key))
        .collect();
    let hourly: Vec<Value> = upcoming
        .iter()
        .take(8)
        .enumerate()
        .map(|(i, h)| {
            let label = if i == 0 {
                "Jetzt".to_string()
            } else {
                hour_label(&h.stamp)
            };
            json!([label, h.icon, deg(h.temp)])
        })
        .collect();
    let mut dates: Vec<&str> = Vec::new();
    for h in hours {
        let day = h.stamp.get(..10)?;
        if !dates.contains(&day) {
            dates.push(day);
        }
    }
    let first_day = key.get(..10)?;
    let daily: Vec<Value> = dates
        .iter()
        .filter(|d| **d >= first_day)
        .take(days)
        .enumerate()
        .filter_map(|(i, date)| {
            let of_day: Vec<&Hour> = hours.iter().filter(|h| h.stamp.starts_with(date)).collect();
            let hi = of_day.iter().map(|h| h.temp).fold(f64::MIN, f64::max);
            let lo = of_day.iter().map(|h| h.temp).fold(f64::MAX, f64::min);
            let icon = of_day
                .iter()
                .find(|h| h.stamp.get(11..13) == Some("12"))
                .or(of_day.first())?
                .icon;
            let pct = of_day.iter().filter_map(|h| h.pct).max().unwrap_or(0);
            Some(json!({
                "day": if i == 0 { "Heute".to_string() } else { weekday(date) },
                "icon": icon, "pct": pct.clamp(0, 100), "lo": deg(lo), "hi": deg(hi),
            }))
        })
        .collect();
    finish(city, now, hourly, daily)
}

fn finish(city: &str, now: &Value, hours: Vec<Value>, days: Vec<Value>) -> Option<Value> {
    let today = days.first()?;
    let mut block = json!({
        "type": "weather",
        "city": city.chars().take(80).collect::<String>(),
        "icon": now["icon"], "temp": now["temp"], "cond": now["cond"],
        "hi": today["hi"], "lo": today["lo"],
        "hours": hours, "days": days,
    });
    for (from, to) in [
        ("feels", "feels"),
        ("wind", "wind"),
        ("humid", "humid"),
        ("at", "at"),
    ] {
        if !now[from].is_null() {
            block[to] = now[from].clone();
        }
    }
    (!block["hours"].as_array()?.is_empty()).then_some(block)
}

/// Bright Sky `current_weather` plus `weather` (hourly) as the block.
pub fn bright_sky_block(city: &str, current: &Value, hourly: &Value, days: usize) -> Option<Value> {
    let c = &current["weather"];
    let (icon, cond) = bright_icon(c["icon"].as_str().unwrap_or(""));
    let wind = c["wind_speed_10"]
        .as_f64()
        .or_else(|| c["wind_speed"].as_f64());
    let stamp = c["timestamp"].as_str()?;
    let now = json!({
        "stamp": stamp, "icon": icon, "cond": cond, "temp": deg(c["temperature"].as_f64()?),
        "wind": wind.map(|w| format!("{} km/h", w.round())),
        "humid": c["relative_humidity"].as_f64().map(|h| format!("{} %", h.round())),
        "at": stamp.get(11..16),
    });
    let hours: Vec<Hour> = hourly["weather"]
        .as_array()?
        .iter()
        .filter_map(|h| {
            Some(Hour {
                stamp: h["timestamp"].as_str()?.to_string(),
                temp: h["temperature"].as_f64()?,
                icon: bright_icon(h["icon"].as_str().unwrap_or("")).0,
                pct: h["precipitation_probability"].as_i64(),
            })
        })
        .collect();
    let mut block = assemble(city, &now, &hours, days)?;
    block["source"] = json!("Deutscher Wetterdienst");
    Some(block)
}

/// Open-Meteo `forecast` (current, hourly, daily) as the block.
pub fn open_meteo_block(city: &str, body: &Value, days: usize) -> Option<Value> {
    let c = &body["current"];
    let day = c["is_day"].as_i64().unwrap_or(1) == 1;
    let (icon, cond) = wmo(c["weather_code"].as_i64()?, day);
    let stamp = c["time"].as_str()?;
    let now = json!({
        "stamp": stamp, "icon": icon, "cond": cond, "temp": deg(c["temperature_2m"].as_f64()?),
        "feels": c["apparent_temperature"].as_f64().map(deg),
        "wind": c["wind_speed_10m"].as_f64().map(|w| format!("{} km/h", w.round())),
        "humid": c["relative_humidity_2m"].as_f64().map(|h| format!("{} %", h.round())),
        "at": stamp.get(11..16),
    });
    let h = &body["hourly"];
    let times = h["time"].as_array()?;
    // Each hour keeps its own time: an hour without a value is dropped, and must not shift the
    // ones after it onto the wrong time.
    let hourly: Vec<(&str, Value)> = times
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let t = t.as_str()?;
            let night = h["is_day"][i].as_i64() == Some(0);
            let (glyph, _) = wmo(h["weather_code"][i].as_i64()?, !night);
            Some((
                t,
                json!([
                    t.get(11..13).map(|x| format!("{x} Uhr")),
                    glyph,
                    deg(h["temperature_2m"][i].as_f64()?)
                ]),
            ))
        })
        .collect();
    let key = stamp.get(..13)?;
    let hours: Vec<Value> = hourly
        .iter()
        .filter(|(t, _)| t.get(..13) >= Some(key))
        .take(8)
        .enumerate()
        .map(|(i, (_, hour))| {
            let label = if i == 0 {
                json!("Jetzt")
            } else {
                hour[0].clone()
            };
            json!([label, hour[1], hour[2]])
        })
        .collect();
    let d = &body["daily"];
    let daily: Vec<Value> = d["time"]
        .as_array()?
        .iter()
        .enumerate()
        .take(days)
        .filter_map(|(i, date)| {
            Some(json!({
                "day": if i == 0 { "Heute".to_string() } else { weekday(date.as_str()?) },
                "icon": wmo(d["weather_code"][i].as_i64()?, true).0,
                "pct": d["precipitation_probability_max"][i].as_i64().unwrap_or(0).clamp(0, 100),
                "lo": deg(d["temperature_2m_min"][i].as_f64()?),
                "hi": deg(d["temperature_2m_max"][i].as_f64()?),
            }))
        })
        .collect();
    let mut block = finish(city, &now, hours, daily)?;
    block["source"] = json!("Open-Meteo.com");
    Some(block)
}

/// The weekdays as users write them, Monday first, each with its name on a card. Of the short forms
/// only those that are no other word ("so", "do", "mi").
const WEEKDAY_NAMES: [(&[&str], &str); 7] = [
    (&["montag", "monday"], "Mo."),
    (&["dienstag", "tuesday"], "Di."),
    (&["mittwoch", "wednesday"], "Mi."),
    (&["donnerstag", "thursday"], "Do."),
    (&["freitag", "friday", "fr"], "Fr."),
    (&["samstag", "sonnabend", "saturday", "sa"], "Sa."),
    (&["sonntag", "sunday"], "So."),
];

/// The request in lower case, as the day words are looked for.
fn day_text(request: &str) -> String {
    // "Morgen-Überblick" is a name, not a day.
    request.to_lowercase().replace("morgen-", " ")
}

fn words_of(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect()
}

/// "heute" (0), "morgen" (1) or "übermorgen" (2); they win over a weekday.
fn relative_day(lower: &str, words: &[&str]) -> Option<usize> {
    let has = |word: &str| words.contains(&word);
    // Today and another day ("Termine heute und morgen, das Wetter"): the card leads with today.
    if has("heute") || has("heut") || has("today") {
        return Some(0);
    }
    // "morgen" is the day word, unless it is the morning: "heute Morgen", "am Morgen", "Guten Morgen".
    let morgen_day = words.iter().enumerate().any(|(i, w)| {
        *w == "morgen"
            && !(i > 0
                && matches!(
                    words[i - 1],
                    "heute"
                        | "heut"
                        | "am"
                        | "guten"
                        | "diesen"
                        | "jeden"
                        | "gestern"
                        | "vom"
                        | "zum"
                        | "den"
                        | "dem"
                        | "frühen"
                        | "fruehen"
                ))
    });
    if has("übermorgen") || has("uebermorgen") || lower.contains("day after tomorrow") {
        Some(2)
    } else if morgen_day || has("tomorrow") {
        Some(1)
    } else {
        None
    }
}

fn month_of(word: &str) -> Option<u32> {
    Some(match word {
        "januar" | "jänner" | "january" | "jan" => 1,
        "februar" | "february" | "feb" => 2,
        "märz" | "maerz" | "march" | "mär" | "mar" => 3,
        "april" | "apr" => 4,
        "mai" | "may" => 5,
        "juni" | "june" | "jun" => 6,
        "juli" | "july" | "jul" => 7,
        "august" | "aug" => 8,
        "september" | "sep" | "sept" => 9,
        "oktober" | "october" | "okt" | "oct" => 10,
        "november" | "nov" => 11,
        "dezember" | "december" | "dez" | "dec" => 12,
        _ => return None,
    })
}

/// "9", "9." or "9th" as a day of a month.
fn day_number(word: &str) -> Option<u32> {
    let word = word.trim_end_matches('.');
    let digits = ["st", "nd", "rd", "th"]
        .into_iter()
        .find_map(|end| word.strip_suffix(end))
        .unwrap_or(word);
    digits
        .parse::<u32>()
        .ok()
        .filter(|day| (1..=31).contains(day))
}

/// The dates written out in a request as (day, month): "9. Januar", "January 9", "9.1.", "9.1.2027".
/// The flag says that the month was named or the year given, so that the text surely means a date.
fn written_dates(lower: &str) -> Vec<(u32, u32, bool)> {
    let tokens: Vec<&str> = lower
        // With its colon "19:30" stays one token and is no day.
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | ':')))
        .map(|t| t.trim_matches(':'))
        .filter(|t| !t.is_empty())
        .collect();
    let mut found = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if let Some(month) = month_of(token.trim_end_matches('.')) {
            let before = match i.checked_sub(1).map(|j| tokens[j]) {
                Some("of") => i.checked_sub(2).map(|j| tokens[j]),
                other => other,
            };
            let o_clock = matches!(tokens.get(i + 2), Some(&("uhr" | "pm")));
            let after = tokens.get(i + 1).copied().filter(|_| !o_clock);
            let day = before
                .and_then(day_number)
                .or_else(|| after.and_then(day_number));
            if let Some(day) = day {
                // "Jan" is a first name too: "Samstag für 4, Jan kommt mit".
                found.push((day, month, *token != "jan"));
            }
        } else {
            // "9.1." or "9.1.2027": without the second dot "4.5" may be stars and "19.30" o'clock.
            let numbers: Vec<&str> = token.splitn(3, '.').collect();
            if let [day, month, year] = numbers[..]
                && let (Ok(day), Ok(month)) = (day.parse::<u32>(), month.parse::<u32>())
            {
                let year = year.trim_end_matches('.');
                let written = matches!(year.len(), 2 | 4) && year.parse::<u32>().is_ok();
                if written || year.is_empty() {
                    found.push((day, month, written));
                }
            }
        }
    }
    found
}

/// What stands beside a named weekday. `None`: nothing special, the next such day is meant.
/// `Some(Some(date))`: the date the words mean. `Some(None)`: a day that cannot be told.
fn weekday_date(lower: &str, today: NaiveDate) -> Option<Option<NaiveDate>> {
    let words = words_of(lower);
    let named: Vec<usize> = (0..WEEKDAY_NAMES.len())
        .filter(|&i| words.iter().any(|w| WEEKDAY_NAMES[i].0.contains(w)))
        .collect();
    let first = *named.first()?;
    let dates = written_dates(lower);
    // The weekday has to fit the date, else one of the two is a mistake.
    let fitting = dates.iter().find_map(|&(day, month, _)| {
        [today.year(), today.year() + 1]
            .into_iter()
            .filter_map(|year| NaiveDate::from_ymd_opt(year, month, day))
            // Only the next such date: a mistake must not lead to a year in which the two fit.
            .find(|date| *date >= today)
            .filter(|date| named.contains(&(date.weekday().num_days_from_monday() as usize)))
    });
    if let Some(date) = fitting {
        return Some(Some(date));
    }
    if dates.iter().any(|&(_, _, certain)| certain) {
        return Some(None);
    }
    let is_weekday = |word: &str| WEEKDAY_NAMES.iter().any(|(names, _)| names.contains(&word));
    let after_next =
        |word: &str| word.starts_with("übernächst") || word.starts_with("uebernaechst");
    let elsewhere = words.windows(2).any(|pair| {
        let other = matches!(
            pair[0],
            "letzte"
                | "letzten"
                | "letzter"
                | "vergangene"
                | "vergangenen"
                | "vergangener"
                | "vorige"
                | "vorigen"
                | "voriger"
                | "last"
        );
        (other && is_weekday(pair[1]))
            || (after_next(pair[0]) && (pair[1] == "woche" || is_weekday(pair[1])))
    });
    let joined = format!(" {} ", words.join(" "));
    // Digits are no words: "in 2 Wochen" reads "in wochen", "in 1 Woche" "in woche".
    let later = [
        " in einer woche ",
        " in zwei wochen ",
        " in drei wochen ",
        " in woche ",
        " in wochen ",
        " in a week ",
        " in two weeks ",
        " in weeks ",
    ]
    .iter()
    .any(|phrase| joined.contains(phrase));
    if elsewhere || later {
        return Some(None);
    }
    let next_week = words.windows(2).any(|pair| {
        let next = ["nächst", "naechst", "kommend"]
            .iter()
            .any(|start| pair[0].starts_with(start));
        (next && pair[1] == "woche") || (pair[0] == "next" && pair[1] == "week")
    });
    // The named day of the next calendar week.
    next_week.then(|| {
        let ahead = 7 - i64::from(today.weekday().num_days_from_monday()) + first as i64;
        Some(today + Days::days(ahead))
    })
}

/// The day a user asked about ("morgen", "übermorgen", "am Freitag", "tomorrow") as an index into
/// the card's `days` (0 = `today` or no day named). Only used when the Orbi forgot `--day`.
pub fn focus_from_request(request: &str, days: &[Value], today: NaiveDate) -> usize {
    let lower = day_text(request);
    let words = words_of(&lower);
    let wanted = relative_day(&lower, &words).or_else(|| match weekday_date(&lower, today) {
        Some(date) => date.and_then(|date| usize::try_from((date - today).num_days()).ok()),
        None => WEEKDAY_NAMES
            .iter()
            .find(|(names, _)| words.iter().any(|w| names.contains(w)))
            .and_then(|(_, short)| {
                days.iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, d)| d["day"] == *short)
                    .map(|(i, _)| i)
            }),
    });
    wanted.filter(|i| *i < days.len()).unwrap_or(0)
}

/// The day a user asked about as a date after `today`, for a card without `days` of its own: one of
/// the next six, or further ahead when the words say which ("Samstag, 9. Januar").
pub fn day_from_request(request: &str, today: NaiveDate) -> Option<NaiveDate> {
    let lower = day_text(request);
    if relative_day(&lower, &words_of(&lower)).is_none()
        && let Some(date) = weekday_date(&lower, today)
    {
        return date.filter(|date| *date > today);
    }
    let dates: Vec<NaiveDate> = today.iter_days().take(7).collect();
    let days: Vec<Value> = dates
        .iter()
        .map(|date| json!({ "day": weekday(&date.to_string()) }))
        .collect();
    let asked = focus_from_request(request, &days, today);
    dates.get(asked).filter(|_| asked > 0).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{self, Producer};

    #[test]
    fn the_asked_day_is_found_in_the_users_words() {
        let days: Vec<Value> = ["Heute", "Do.", "Fr.", "Sa.", "So."]
            .iter()
            .map(|d| json!({"day": d}))
            .collect();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let focus = |text: &str| focus_from_request(text, &days, today);
        assert_eq!(focus("Wie wird morgen das Wetter?"), 1);
        assert_eq!(focus("Und übermorgen?"), 2);
        assert_eq!(focus("Wetter am Samstag in Berlin"), 3);
        assert_eq!(focus("Guten Morgen, wie ist das Wetter?"), 0);
        assert_eq!(focus("Wetter heute"), 0);
        assert_eq!(focus("Wie ist das Wetter heute Morgen?"), 0);
        assert_eq!(focus("Wetter am Morgen in Berlin"), 0);
        assert_eq!(focus("Wetter morgens"), 0);
        assert_eq!(focus("Wetter morgen früh"), 1);
        assert_eq!(focus("weather tomorrow"), 1);
        assert_eq!(focus("Wetter am Montag"), 0);
        assert_eq!(focus("essen berlin mitte sa abend"), 3);
        assert_eq!(focus("weather on saturday"), 3);
        assert_eq!(focus("so ein Wetter, was mach ich do"), 0);
        // A morning overview led with tomorrow (2026-12-25).
        assert_eq!(focus("Morgen-Überblick: Aufgaben, das Wetter in Köln"), 0);
        assert_eq!(focus("Termine heute (und morgen kurz), das Wetter"), 0);
        // The named date is past the card: not the Saturday before it.
        assert_eq!(focus("Wetter am Samstag, 9. Januar"), 0);
    }

    #[test]
    fn the_asked_day_is_a_date_for_the_places_card() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(); // a Tuesday
        let day = |text: &str| day_from_request(text, today).map(|d| d.to_string());
        let saturday = Some("2027-01-02".to_string());
        assert_eq!(
            day("wollen samstag zu dritt was essen in münchen"),
            saturday
        );
        assert_eq!(day("essen mit 5 leutn sa abend"), saturday);
        assert_eq!(day("morgen Mittag Pizza"), Some("2026-12-30".into()));
        assert_eq!(day("hab hunger pizza in schwabing jetz"), None);
        assert_eq!(day("am Dienstag"), None, "today itself is now");
        let date = |text: &str| Some(text.to_string());
        for text in [
            "Tisch am Samstag, 9. Januar um 19 Uhr",
            "Samstag 9.1. 19 Uhr",
            "Samstag, 9.1.2027, 19 Uhr",
            "Samstag, den 09.01.27.",
            "a table on Saturday, January 9th",
        ] {
            assert_eq!(day(text), date("2027-01-09"), "{text}");
        }
        assert_eq!(day("Samstag, 2. Januar"), saturday);
        assert_eq!(day("nächste Woche Freitag"), date("2027-01-08"));
        assert_eq!(day("nächste Woche Montag"), date("2027-01-04"));
        assert_eq!(day("Freitag in einer Woche"), None);
        assert_eq!(day("Freitag in 1 Woche"), None);
        assert_eq!(day("a table on friday in 2 weeks"), None);
        assert_eq!(day("letzten Samstag"), None);
        assert_eq!(day("vorigen Samstag"), None);
        assert_eq!(day("Sonntag, 9.1.2027"), None, "the two do not fit");
        assert_eq!(day("Sonntag, 9. Januar"), None, "the two do not fit");
        // "Jan" is a guest here, and the number the time or how many come.
        for text in [
            "Samstag mit Jan 19 Uhr",
            "Samstag mit Jan 16 Uhr",
            "Samstag mit Jan, 16:30",
            "Samstag für 4, Jan kommt mit",
        ] {
            assert_eq!(day(text), saturday, "{text}");
        }
        assert_eq!(day("Saturday, Jan 9"), date("2027-01-09"));
        // 9 January is a Sunday in 2028.
        let later = NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        assert_eq!(day_from_request("Sonntag, 9. Januar", later), None);
        assert_eq!(day("Samstag 19.30 Uhr, ab 4.5 Sterne"), saturday);
    }

    fn bright_fixture() -> (Value, Value) {
        let current = json!({"weather": {"timestamp": "2026-12-09T10:00:00+01:00", "temperature": 1.4,
            "icon": "cloudy", "relative_humidity": 92, "wind_speed_10": 8.6}});
        let mut hours = Vec::new();
        for day in ["2026-12-09", "2026-12-10", "2026-12-11"] {
            for h in 0..24 {
                let t = if h == 12 {
                    4.0
                } else {
                    -2.0 + f64::from(h) / 10.0
                };
                hours.push(json!({"timestamp": format!("{day}T{h:02}:00:00+01:00"), "temperature": t,
                    "icon": if h == 12 { "snow" } else { "cloudy" }, "precipitation_probability": if h == 3 { 70 } else { 10 }}));
            }
        }
        (current, json!({"weather": hours}))
    }

    #[test]
    fn weather_parse_brightsky_and_openmeteo() {
        let (current, hourly) = bright_fixture();
        let block = bright_sky_block("München", &current, &hourly, 3).unwrap();
        assert_eq!(block["type"], "weather");
        assert_eq!(block["city"], "München");
        assert_eq!(block["icon"], "cloud");
        assert_eq!(block["cond"], "Bewölkt");
        assert_eq!(block["temp"], 1.0);
        assert_eq!(block["wind"], "9 km/h");
        assert_eq!(block["humid"], "92 %");
        assert_eq!(block["at"], "10:00");
        assert_eq!(block["source"], "Deutscher Wetterdienst");
        assert_eq!(block["hours"][0], json!(["Jetzt", "cloud", -1.0]));
        assert_eq!(block["hours"][1][0], "11 Uhr");
        assert_eq!(block["hours"].as_array().unwrap().len(), 8);
        let days = block["days"].as_array().unwrap();
        assert_eq!(days.len(), 3);
        assert_eq!(days[0]["day"], "Heute");
        assert_eq!(days[1]["day"], "Do.");
        assert_eq!(days[1]["icon"], "snow");
        assert_eq!(days[1]["pct"], 70);
        assert_eq!(days[1]["hi"], 4.0);
        assert!(
            cards::validate(Producer::Orbi, &block).is_ok(),
            "{:?}",
            cards::validate(Producer::Orbi, &block)
        );

        let mut times = Vec::new();
        let (mut temps, mut codes, mut is_day) = (Vec::new(), Vec::new(), Vec::new());
        for h in 0..48 {
            times.push(format!("2026-12-{:02}T{:02}:00", 9 + h / 24, h % 24));
            temps.push(json!(f64::from(h % 24) / 4.0 - 3.0));
            codes.push(json!(if h % 24 < 12 { 3 } else { 61 }));
            is_day.push(json!(i64::from((7..17).contains(&(h % 24)))));
        }
        let body = json!({
            "current": {"time": "2026-12-09T22:15", "temperature_2m": 0.4, "apparent_temperature": -1.2,
                "relative_humidity_2m": 88, "weather_code": 0, "wind_speed_10m": 11.2, "is_day": 0},
            "hourly": {"time": times, "temperature_2m": temps, "weather_code": codes, "is_day": is_day},
            "daily": {"time": ["2026-12-09", "2026-12-10"], "weather_code": [3, 73],
                "temperature_2m_max": [2.4, -0.2], "temperature_2m_min": [-4.0, -5.1], "precipitation_probability_max": [10, 80]}
        });
        let block = open_meteo_block("Lissabon", &body, 5).unwrap();
        assert_eq!(block["source"], "Open-Meteo.com");
        assert_eq!(block["icon"], "moon");
        assert_eq!(block["cond"], "Klar");
        assert_eq!(block["feels"], -1.0);
        assert_eq!(block["hours"][0][0], "Jetzt");
        assert_eq!(block["hours"][1][0], "23 Uhr");
        assert_eq!(block["days"][1]["icon"], "snow");
        assert_eq!(block["days"][1]["day"], "Do.");
        assert_eq!(block["hi"], 2.0);
        assert!(
            cards::validate(Producer::Orbi, &block).is_ok(),
            "{:?}",
            cards::validate(Producer::Orbi, &block)
        );
        // A body without a current reading gives no block.
        assert!(open_meteo_block("X", &json!({}), 3).is_none());
        assert!(bright_sky_block("X", &json!({}), &json!({}), 3).is_none());
    }

    #[test]
    fn a_reading_from_the_valley_is_not_the_mountains() {
        // The stations of 2026-12-24: height of the current temperature, height of the same hour.
        let apart = |current: f64, hour: f64| {
            let answer = |height: f64, reading: Value| json!({"weather": reading, "sources": [{"id": 1, "height": 2956.0}, {"id": 2, "height": height}]});
            let now = json!({"timestamp": "2026-12-24T19:30:00+01:00", "source_id": 1,
                "fallback_source_ids": {"temperature": 2}});
            let hours = json!([{"timestamp": "2026-12-24T19:00:00+01:00", "source_id": 2}]);
            other_height(&answer(current, now), &answer(hour, hours))
        };
        assert!(apart(719.0, 2960.0), "Zugspitze from Garmisch");
        assert!(apart(614.0, 1142.0), "Brocken from Schierke");
        assert!(apart(885.0, 1710.0), "Füssen against the Tegelberg");
        assert!(!apart(48.0, 50.0), "Berlin");
        let (current, hourly) = bright_fixture();
        assert!(!other_height(&current, &hourly));
    }

    #[test]
    fn today_follows_the_berlin_reading_not_the_server_clock() {
        let current = json!({"weather": {"timestamp": "2026-12-09T00:20:00+01:00"}});
        assert_eq!(berlin_today(&current).to_string(), "2026-12-09");
        // No reading: a date, never a panic.
        let _ = berlin_today(&json!({}));
    }

    #[test]
    fn the_server_clock_fallback_uses_berlin_time_in_winter_and_summer() {
        let at = |t: &str| {
            chrono::DateTime::parse_from_rfc3339(t)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        // Winter (UTC+1): 23:30 UTC is 00:30 the next day, 22:30 UTC is still the same day.
        assert_eq!(
            berlin_date(at("2026-12-08T23:30:00Z")).to_string(),
            "2026-12-09"
        );
        assert_eq!(
            berlin_date(at("2026-12-08T22:30:00Z")).to_string(),
            "2026-12-08"
        );
        // Summer (UTC+2): 22:30 UTC is already the next day.
        assert_eq!(
            berlin_date(at("2026-07-01T22:30:00Z")).to_string(),
            "2026-07-02"
        );
        assert_eq!(
            berlin_date(at("2026-07-01T21:30:00Z")).to_string(),
            "2026-07-01"
        );
        // The switch days 2026: 29 March and 25 October, each at 01:00 UTC.
        assert_eq!(
            berlin_date(at("2026-03-29T22:30:00Z")).to_string(),
            "2026-03-30"
        );
        assert_eq!(
            berlin_date(at("2026-03-28T22:30:00Z")).to_string(),
            "2026-03-28"
        );
        assert_eq!(
            berlin_date(at("2026-10-25T22:30:00Z")).to_string(),
            "2026-10-25"
        );
        assert_eq!(
            berlin_date(at("2026-10-24T22:30:00Z")).to_string(),
            "2026-10-25"
        );
    }

    #[test]
    fn the_answer_cache_stays_small_and_drops_stale_entries() {
        for i in 0..(CACHE_MAX + 40) {
            remember(format!("cap-test-{i}"), &json!({"n": i}));
        }
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(cache.len() <= CACHE_MAX);
        // The newest entry survives, the oldest was dropped.
        assert!(cache.contains_key(&format!("cap-test-{}", CACHE_MAX + 39)));
        assert!(!cache.contains_key("cap-test-0"));
    }

    #[test]
    fn weather_words_map_to_the_card_glyphs() {
        for icon in [
            "clear-day",
            "clear-night",
            "partly-cloudy-day",
            "cloudy",
            "fog",
            "wind",
            "rain",
            "sleet",
            "snow",
            "hail",
            "thunderstorm",
            "nonsense",
        ] {
            assert!(
                ["sun", "moon", "cloud", "rain", "snow", "part"].contains(&bright_icon(icon).0),
                "{icon}"
            );
        }
        for code in 0..100 {
            assert!(
                ["sun", "moon", "cloud", "rain", "snow", "part"]
                    .contains(&wmo(code, code % 2 == 0).0),
                "{code}"
            );
        }
    }

    /// One real call each to the free public services (Photon, Bright Sky, Open-Meteo, a map tile):
    /// `cargo test --locked live_services -- --ignored`. Needs the internet and no `TRAVEL_UPSTREAM`.
    #[test]
    #[ignore = "calls the real free public services"]
    fn live_services_answer() {
        assert!(
            !place::fake_upstream(),
            "unset TRAVEL_UPSTREAM for the live check"
        );
        let germany = lookup("München", 3).expect("Bright Sky and Photon answer");
        assert_eq!(germany["type"], "weather");
        assert_eq!(germany["days"].as_array().unwrap().len(), 3);
        assert!(cards::validate(Producer::Orbi, &germany).is_ok());
        let abroad = lookup("Lissabon", 3).expect("Open-Meteo answers");
        assert!(cards::validate(Producer::Orbi, &abroad).is_ok());
        let places = place::search("Marienplatz München", 3).expect("Photon answers");
        assert!(!places.is_empty());
        let dir = std::env::temp_dir().join(format!("orbitbot-live-tile-{}", std::process::id()));
        let tile = crate::tiles::tile(&dir, &crate::tiles::upstream_base(), 12, 2200, 1343)
            .expect("a tile");
        assert!(tile.len() > 1000);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod opus_tests {
    use super::*;

    /// Open-Meteo sends `null` for hours it has no value for. A gap before "now" must not shift
    /// the later hours: "Jetzt" is the reading of the current hour, not of the one after it.
    #[test]
    fn a_missing_hour_does_not_shift_the_later_hours() {
        let mut times = Vec::new();
        let (mut temps, mut codes, mut is_day) = (Vec::new(), Vec::new(), Vec::new());
        for h in 0..48 {
            times.push(format!("2026-12-{:02}T{:02}:00", 9 + h / 24, h % 24));
            temps.push(json!(f64::from(h)));
            codes.push(if h == 5 { Value::Null } else { json!(3) });
            is_day.push(json!(0));
        }
        let body = json!({
            "current": {"time": "2026-12-09T22:15", "temperature_2m": 0.4, "weather_code": 0, "is_day": 0},
            "hourly": {"time": times, "temperature_2m": temps, "weather_code": codes, "is_day": is_day},
            "daily": {"time": ["2026-12-09", "2026-12-10"], "weather_code": [3, 73],
                "temperature_2m_max": [2.4, -0.2], "temperature_2m_min": [-4.0, -5.1],
                "precipitation_probability_max": [10, 80]}
        });
        let block = open_meteo_block("Lissabon", &body, 2).unwrap();
        assert_eq!(block["hours"][0], json!(["Jetzt", "cloud", 22.0]));
        assert_eq!(block["hours"][1], json!(["23 Uhr", "cloud", 23.0]));
        assert_eq!(block["hours"][2], json!(["00 Uhr", "cloud", 24.0]));
    }
}
