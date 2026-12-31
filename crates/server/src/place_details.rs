//! What a place card needs besides a name and a point (maintainer, 2026-12-18: "ne groß ansicht
//! die alles hat"): website, phone, opening hours, cuisine and features from OpenStreetMap.
//!
//! - `botctl place search` adds them to what Photon finds, with one Nominatim call for the list;
//! - `botctl show` fills whatever the Orbi left out of a `places` or `hotels` card ([`complete`]),
//!   from the places searched lately, else from a short Photon search by name and address (a hotel:
//!   by name and the town in the card's title). That also gives the point, so the card has its map.
//!
//! Nothing the Orbi wrote is overwritten. Every lookup is optional: without it the card is shown
//! as it came. Nominatim is asked at most once per second with the project's User-Agent.

use crate::place::{self, Failure, Throttle};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const NOMINATIM: &str = "https://nominatim.openstreetmap.org";
static NOMINATIM_BUCKET: LazyLock<Throttle> =
    LazyLock::new(|| Throttle::new(1.0, Duration::from_secs(1)));

/// Completing a card never takes longer than about this.
const COMPLETE_WITHIN: Duration = Duration::from_secs(11);
/// At most this many searches by name for one show (one per second).
const MAX_SEARCHED: usize = 8;
/// At most this many entries of one show are completed.
const MAX_COMPLETED: usize = 40;
/// Places found lately, the newest last.
const KEEP: Duration = Duration::from_secs(24 * 3600);
const MAX_KEPT: usize = 1000;
static KNOWN: LazyLock<Mutex<VecDeque<(Instant, Value)>>> = LazyLock::new(Mutex::default);

/// Card fields that are taken from a known place when the Orbi did not write them.
const FIELDS: &[&str] = &[
    "address",
    "kind",
    "lat",
    "lon",
    "countrycode",
    "url",
    "phone",
    "opening_hours",
    "cuisine",
    "features",
    "stars",
];
/// The same for a hotel. Its website goes into `site`: `url` is the offer the Orbi found.
const HOTEL_FIELDS: &[&str] = &[
    "address",
    "kind",
    "lat",
    "lon",
    "countrycode",
    "phone",
    "features",
    "stars",
    "site",
];

fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

/// German words for the cuisines OpenStreetMap names most; anything else is shown as a word.
fn cuisine_word(value: &str) -> String {
    let known = match value {
        "coffee_shop" => "Kaffee",
        "cake" => "Kuchen",
        "pastry" => "Gebäck",
        "tea" => "Tee",
        "ice_cream" => "Eis",
        "breakfast" => "Frühstück",
        "brunch" => "Brunch",
        "german" => "Deutsch",
        "bavarian" => "Bayerisch",
        "austrian" => "Österreichisch",
        "regional" => "Regional",
        "international" => "International",
        "italian" => "Italienisch",
        "french" => "Französisch",
        "spanish" => "Spanisch",
        "portuguese" => "Portugiesisch",
        "greek" => "Griechisch",
        "turkish" => "Türkisch",
        "kebab" => "Döner",
        "lebanese" => "Libanesisch",
        "indian" => "Indisch",
        "chinese" => "Chinesisch",
        "japanese" => "Japanisch",
        "korean" => "Koreanisch",
        "thai" => "Thailändisch",
        "vietnamese" => "Vietnamesisch",
        "asian" => "Asiatisch",
        "mexican" => "Mexikanisch",
        "american" => "Amerikanisch",
        "seafood" => "Meeresfrüchte",
        "fish" => "Fisch",
        "steak_house" => "Steak",
        "noodle" => "Nudeln",
        "chicken" => "Hähnchen",
        "soup" => "Suppen",
        "salad" => "Salate",
        "fine_dining" => "Gehobene Küche",
        "vegetarian" => "Vegetarisch",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    let text = value.replace('_', " ");
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// The card fields in the tags of one OpenStreetMap entry.
fn from_tags(tags: &Value) -> Map<String, Value> {
    let text = |keys: &[&str]| {
        keys.iter()
            .filter_map(|k| tags[*k].as_str())
            .map(str::trim)
            .find(|t| !t.is_empty())
    };
    let mut out = Map::new();
    if let Some(url) = text(&["website", "contact:website", "url"])
        .and_then(|u| u.split(';').next())
        .map(str::trim)
    {
        // A card takes https links only; nearly every site answers there.
        let url = url
            .strip_prefix("http://")
            .map_or_else(|| url.to_string(), |rest| format!("https://{rest}"));
        if crate::cards::is_link(&url) && reqwest::Url::parse(&url).is_ok() {
            out.insert("url".into(), json!(url));
        }
    }
    if let Some(phone) = text(&["phone", "contact:phone", "contact:mobile"]) {
        out.insert(
            "phone".into(),
            json!(cut(phone.split(';').next().unwrap_or(phone), 60)),
        );
    }
    if let Some(hours) = text(&["opening_hours"]).filter(|h| h.chars().count() <= 300) {
        out.insert("opening_hours".into(), json!(hours));
    }
    if let Some(cuisine) = text(&["cuisine"]) {
        let words: Vec<String> = cuisine
            .split([';', ','])
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .take(4)
            .map(cuisine_word)
            .collect();
        out.insert("cuisine".into(), json!(cut(&words.join(", "), 120)));
    }
    // "4", "4S" and "4.5" all start with the number.
    if let Some(stars) = text(&["stars"])
        .and_then(|s| s.chars().next()?.to_digit(10))
        .filter(|s| (1..=5).contains(s))
    {
        out.insert("stars".into(), json!(stars));
    }
    let is = |key: &str, words: &[&str]| tags[key].as_str().is_some_and(|v| words.contains(&v));
    let features: Vec<&str> = [
        (
            "outdoor",
            tags["outdoor_seating"].as_str().is_some_and(|v| v != "no"),
        ),
        ("wheelchair", is("wheelchair", &["yes", "designated"])),
        ("wheelchair_limited", is("wheelchair", &["limited"])),
        ("vegetarian", is("diet:vegetarian", &["yes", "only"])),
        ("vegan", is("diet:vegan", &["yes", "only"])),
        ("takeaway", is("takeaway", &["yes", "only"])),
        ("delivery", is("delivery", &["yes", "only"])),
        ("wifi", is("internet_access", &["yes", "wlan", "wifi"])),
        ("dogs", is("dog", &["yes", "leashed"])),
        (
            "reservation",
            is("reservation", &["yes", "recommended", "required"]),
        ),
        ("breakfast", is("breakfast", &["yes", "buffet"])),
        ("pool", is("swimming_pool", &["yes", "indoor", "outdoor"])),
        ("spa", is("sauna", &["yes"]) || is("spa", &["yes"])),
        ("aircon", is("air_conditioning", &["yes"])),
        ("bar", is("bar", &["yes"])),
        ("parking", is("parking", &["yes"])),
        ("elevator", is("elevator", &["yes"])),
        (
            "nonsmoking",
            is("tourism", &["hotel"]) && is("smoking", &["no"]),
        ),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect();
    if !features.is_empty() {
        out.insert("features".into(), json!(features));
    }
    out
}

/// The details of every id ("N123", "W45", "R6"; at most 50), in one call.
fn lookup(ids: &[String], max_wait: Duration) -> Result<HashMap<String, Value>, Failure> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    if !NOMINATIM_BUCKET.acquire(max_wait) {
        return Err(Failure::Busy);
    }
    let url = format!("{}/lookup", place::upstream(NOMINATIM, "nominatim"));
    let ids = ids[..ids.len().min(50)].join(",");
    let response = place::client_with(max_wait.max(Duration::from_secs(1)))?
        .get(url)
        .query(&[
            ("osm_ids", ids.as_str()),
            ("format", "jsonv2"),
            ("extratags", "1"),
            ("accept-language", "de"),
        ])
        .send()
        .map_err(|_| Failure::Unavailable)?;
    if !response.status().is_success() {
        return Err(Failure::Unavailable);
    }
    let body: Value = response.json().map_err(|_| Failure::Unavailable)?;
    Ok(parse_lookup(&body))
}

fn parse_lookup(body: &Value) -> HashMap<String, Value> {
    body.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let kind = match entry["osm_type"].as_str()? {
                "node" => 'N',
                "way" => 'W',
                "relation" => 'R',
                _ => return None,
            };
            let id = format!("{kind}{}", entry["osm_id"].as_u64()?);
            Some((id, Value::Object(from_tags(&entry["extratags"]))))
        })
        .collect()
}

/// The longest text a card takes in this field (`cards/travel.rs`).
fn most(key: &str) -> usize {
    match key {
        "countrycode" => 2,
        "kind" | "phone" => 60,
        "cuisine" => 120,
        "address" => 160,
        "opening_hours" => 300,
        _ => 500,
    }
}

/// The most entries a card takes in `features` (`cards/travel.rs`).
const MOST_LISTED: usize = 16;

/// The last time of day in a text: "Heute bis 22 Uhr" is (22, 0), "bis 22:30" is (22, 30). `None` without one.
fn last_time(text: &str) -> Option<(u32, u32)> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | ',' | ';' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    let time = |at: usize| {
        let word = words[at].trim_end_matches('.');
        let (hour, minute) = match word.split_once([':', '.']) {
            Some((hour, minute)) if minute.len() == 2 => (hour, minute.parse().ok()?),
            None if words.get(at + 1).is_some_and(|w| w.starts_with("Uhr")) => (word, 0),
            _ => return None,
        };
        let hour: u32 = hour.parse().ok()?;
        (hour <= 24 && minute < 60).then_some((hour, minute))
    };
    (0..words.len()).rev().find_map(time)
}

/// Whether the Orbi read another closing time than OpenStreetMap has: its `hours` end at a time these never name.
/// It looked at the place just now, the map is often older.
fn other_hours(said: Option<&Value>, opening: &str) -> bool {
    let Some((hour, minute)) = said.and_then(Value::as_str).and_then(last_time) else {
        return false;
    };
    let named = |hour: u32| opening.contains(&format!("{hour:02}:{minute:02}"));
    // "bis 1 Uhr" is 01:00 or 25:00 there, midnight 00:00 or 24:00.
    !(named(hour) || named(hour % 24) || named(hour % 24 + 24))
}

/// Writes the `fields` of `from` that `to` does not have.
fn fill(to: &mut Value, from: &Value, fields: &[&str]) {
    let (Some(to), Some(from)) = (to.as_object_mut(), from.as_object()) else {
        return;
    };
    // A point is taken whole or not at all.
    let placed =
        to.get("lat").is_some_and(Value::is_number) && to.get("lon").is_some_and(Value::is_number);
    for key in fields {
        if placed && matches!(*key, "lat" | "lon") {
            continue;
        }
        let missing = match to.get(*key) {
            None | Some(Value::Null) => true,
            Some(Value::String(text)) => text.trim().is_empty(),
            _ => false,
        };
        // Longer than the card takes: left out, so a known place never spoils the card.
        let fits = |v: &&Value| {
            v.as_str()
                .is_none_or(|t| !t.is_empty() && t.chars().count() <= most(key))
        };
        if (missing || matches!(*key, "lat" | "lon"))
            && let Some(value) = from.get(*key).filter(|v| !v.is_null()).filter(fits)
            && !(*key == "opening_hours"
                && other_hours(to.get("hours"), value.as_str().unwrap_or("")))
        {
            let mut value = value.clone();
            if let Value::Array(list) = &mut value {
                list.truncate(MOST_LISTED);
            }
            to.insert((*key).into(), value);
        }
    }
}

/// Writes what is known about a hotel into its entry; what the Orbi wrote stays.
pub fn fill_hotel(item: &mut Value, facts: &Value) {
    const PAGE: &[&str] = &["rating", "reviews", "checkin", "checkout"];
    // The number of guests belongs to the rating it was counted with: both or none.
    let rated = item["rating"].is_number() || item["reviews"].is_number();
    fill(item, facts, HOTEL_FIELDS);
    fill(item, facts, if rated { &PAGE[2..] } else { PAGE });
}

/// Adds the details to what Photon found and remembers the places for the card that follows.
pub fn enrich(places: &mut [Value], max_wait: Duration) {
    let ids: Vec<String> = places
        .iter()
        .filter_map(|p| p["osm"].as_str().map(String::from))
        .collect();
    if let Ok(details) = lookup(&ids, max_wait) {
        for found in places.iter_mut() {
            if let Some(more) = found["osm"].as_str().and_then(|id| details.get(id)) {
                fill(found, more, FIELDS);
            }
        }
    }
    let now = Instant::now();
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.retain(|(at, _)| now.duration_since(*at) < KEEP);
    for found in places.iter().filter(|p| p["osm"].is_string()) {
        known.retain(|(_, old)| old["osm"] != found["osm"]);
        known.push_back((now, found.clone()));
    }
    while known.len() > MAX_KEPT {
        known.pop_front();
    }
}

/// Words that say nothing about which place it is.
const COMMON: &[&str] = &[
    "cafe",
    "caffe",
    "restaurant",
    "bar",
    "hotel",
    "museum",
    "und",
    "and",
    "the",
    "der",
    "die",
    "das",
    "munchen",
    "berlin",
    "straße",
    "strasse",
    "str",
    "platz",
];

/// Lower case, accents folded.
fn folded(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => 'o',
            'ü' | 'ú' | 'ù' | 'û' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Lower-case words of three letters or more, accents folded.
fn words(text: &str) -> Vec<String> {
    folded(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(String::from)
        .collect()
}

/// The words of a text, lower case and without accents, one space between them.
pub fn plain(text: &str) -> String {
    folded(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words in the names of hotels that many houses share.
const LODGING: &[&str] = &[
    "hotel",
    "hotels",
    "hostel",
    "pension",
    "apartments",
    "apartment",
    "suites",
    "suite",
    "rooms",
    "inn",
    "house",
    "guesthouse",
    "residence",
    "resort",
    "casa",
    "palace",
    "pousada",
    "boutique",
    "the",
    "and",
    "und",
    "der",
    "die",
    "das",
    "am",
    "by",
    "city",
    "center",
    "centre",
    "zentrum",
];

/// Words of an address that many towns share: they never say which town it is.
const BROAD: &[&str] = &[
    "rua",
    "avenida",
    "calle",
    "carrer",
    "plaza",
    "praca",
    "largo",
    "via",
    "viale",
    "piazza",
    "rue",
    "avenue",
    "boulevard",
    "place",
    "street",
    "road",
    "lane",
    "square",
    "straße",
    "strasse",
    "str",
    "gasse",
    "weg",
    "platz",
    "allee",
    "ring",
    "ufer",
    "markt",
    "altstadt",
    "neustadt",
    "innenstadt",
    "zentrum",
    "stadtmitte",
    "mitte",
    "centro",
    "center",
    "centre",
    "nord",
    "sud",
    "ost",
    "west",
    "san",
    "santa",
    "saint",
    "sankt",
    "von",
    "der",
    "die",
    "das",
    "den",
    "dos",
    "das",
    "del",
    "des",
    "deutschland",
    "germany",
    "osterreich",
    "austria",
    "schweiz",
    "switzerland",
    "portugal",
    "spanien",
    "spain",
    "espana",
    "italien",
    "italy",
    "italia",
    "frankreich",
    "france",
    "niederlande",
    "netherlands",
    "belgien",
    "belgium",
    "danemark",
    "denmark",
    "schweden",
    "sweden",
    "norwegen",
    "norway",
    "polen",
    "poland",
    "tschechien",
    "griechenland",
    "greece",
    "turkei",
    "turkey",
    "kroatien",
    "croatia",
    "england",
    "vereinigtes",
    "konigreich",
    "irland",
    "ireland",
    "usa",
    "vereinigte",
    "staaten",
    "united",
    "kingdom",
    "states",
    "kanada",
    "canada",
    "brasilien",
    "brazil",
    "thailand",
    "japan",
    "indonesien",
];

/// The words of an address that can say which town it is in.
fn towns(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|w| !BROAD.contains(&w.as_str()))
        .collect()
}

/// Whether both texts name the same town, street or postcode.
fn shared(a: &str, b: &str) -> bool {
    let there = towns(b);
    towns(a).iter().any(|w| there.contains(w))
}

/// The words of a hotel's name without the ones that only say it is a hotel. Short ones count when
/// they carry a number: "H2" and "H4" are two houses.
pub fn distinct(name: &str) -> Vec<String> {
    folded(name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 || w.chars().any(|c| c.is_ascii_digit()))
        .filter(|w| !matches!(*w, "hotel" | "hotels" | "the" | "and" | "und" | "by"))
        .map(String::from)
        .collect()
}

/// Words that tell the houses of one chain apart.
const WHERE: &[&str] = &[
    "nord",
    "sud",
    "ost",
    "west",
    "north",
    "south",
    "east",
    "mitte",
    "messe",
    "altstadt",
    "bahnhof",
    "hauptbahnhof",
    "flughafen",
    "airport",
    "downtown",
    "fair",
    "station",
    "park",
];

/// "Palácio do Visconde - The Coffee Experience" is "Palácio do Visconde" on every map. Such a short
/// name is only searched for, never shown, and only when the address of the offer (`url`) leaves the
/// motto out as well and the motto names no place: "Holiday Inn - Messe" is another house of a chain.
fn without_motto(name: &str, url: &str, around: &str) -> Option<String> {
    let (short, motto) = [" - ", " – ", " — ", " | "]
        .iter()
        .find_map(|cut| name.split_once(cut))?;
    // Addresses write "duesseldorf" for "Düsseldorf".
    let loose = |w: &String| w.replace("ae", "a").replace("oe", "o").replace("ue", "u");
    let path: Vec<String> = words(url.split_once("://")?.1.split_once('/')?.1)
        .iter()
        .map(loose)
        .collect();
    let around: Vec<String> = words(around).iter().map(loose).collect();
    let short_words = distinct(short);
    let motto_words = distinct(motto);
    let said = |w: &String| path.contains(&loose(w));
    let place = |w: &String| {
        WHERE.contains(&w.as_str()) || LODGING.contains(&w.as_str()) || around.contains(&loose(w))
    };
    (short_words.len() >= 2
        && short_words.iter().all(said)
        && !motto_words.is_empty()
        && !motto_words.iter().any(|w| said(w) || place(w)))
    .then(|| short.trim().to_string())
}

/// The hotel `item` among `all` when it is the only house there that could carry its name.
fn only_house<'v>(item: &Value, town: &str, all: &'v [Value]) -> Option<&'v Value> {
    let name = |v: &Value| v["name"].as_str().unwrap_or("").to_string();
    let mut houses = all.iter().filter(|found| {
        SLEEPS.contains(&found["kind"].as_str().unwrap_or(""))
            && same_hotel(&name(item), &name(found), town) != Same::No
    });
    let one = houses.next()?;
    let same_place = |other: &Value| {
        let far = point(one).zip(point(other)).map(|(a, b)| metres(a, b));
        far.is_some_and(|far| far <= 150.0)
    };
    (houses.all(same_place) && is_hotel(item, town, one) == Same::Whole).then_some(one)
}

/// What is left of a name without the words many houses share and the ones of its town.
pub fn own_words(name: &str, town: &str) -> Vec<String> {
    let town = words(town);
    distinct(name)
        .into_iter()
        .filter(|w| !LODGING.contains(&w.as_str()) && !town.contains(w))
        .collect()
}

/// How sure two names mean the same house.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Same {
    No,
    /// One says more than the other ("Motel One", "Motel One München-Messe"): the same house or
    /// another one of the same name, so its place has to prove it.
    Partly,
    Whole,
}

/// Compares the names of two hotels. `town` are the words of the town, the quarter and the address:
/// "Casa Alfama" is not every house of the Alfama, "Hotel Mundial Lisboa" is the Hotel Mundial.
pub fn same_hotel(a: &str, b: &str, town: &str) -> Same {
    let within = |a: &[String], b: &[String]| a.iter().all(|w| b.contains(w));
    let (all_a, all_b) = (distinct(a), distinct(b));
    if all_a.is_empty() || all_b.is_empty() {
        return Same::No;
    }
    if within(&all_a, &all_b) && within(&all_b, &all_a) {
        return Same::Whole;
    }
    let (a, b) = (own_words(a, town), own_words(b, town));
    if a.is_empty() || b.is_empty() || !(within(&a, &b) || within(&b, &a)) {
        return Same::No;
    }
    // Another number is another house.
    let numbers = |words: &[String]| {
        let mut found: Vec<String> = words
            .iter()
            .filter(|w| w.chars().any(|c| c.is_ascii_digit()))
            .cloned()
            .collect();
        found.sort();
        found
    };
    if numbers(&a) != numbers(&b) {
        return Same::No;
    }
    // "Casa Central" and "Central Palace" share a word, but each calls itself something else.
    let says = |all: &[String], other: &[String]| {
        all.iter()
            .any(|w| LODGING.contains(&w.as_str()) && !other.contains(w))
    };
    if a.len() == b.len() && !(says(&all_a, &all_b) && says(&all_b, &all_a)) {
        Same::Whole
    } else {
        Same::Partly
    }
}

/// Of `COMMON`, what kind of place it is.
const KINDS: &[&str] = &["cafe", "caffe", "restaurant", "bar", "hotel", "museum"];

/// `title` (a photo's file name) says the whole name of the place, the kind in it too: a photo of
/// the Rhein is none of the "Café Rhein".
pub fn names(title: &str, name: &str) -> bool {
    let title = words(title);
    if words(name)
        .iter()
        .any(|w| KINDS.contains(&w.as_str()) && !title.contains(w))
    {
        return false;
    }
    let name: Vec<String> = words(name)
        .into_iter()
        .filter(|w| !COMMON.contains(&w.as_str()))
        .collect();
    !name.is_empty() && name.iter().all(|w| title.contains(w))
}

/// The words of a name that are the place's own, each once.
fn own_of(name: &str) -> Vec<String> {
    let mut own = words(name);
    own.retain(|w| !COMMON.contains(&w.as_str()));
    own.sort();
    own.dedup();
    own
}

/// The names are the same, or one says all of the other's own words and more. A shared "Pizzeria"
/// or "Apotheke" alone is not enough.
fn same_name(a: &str, b: &str) -> bool {
    let (all_a, all_b) = (words(a), words(b));
    if !all_a.is_empty() && all_a == all_b {
        return true;
    }
    let (own_a, own_b) = (own_of(a), own_of(b));
    let (short, long, all_short, all_long) = if own_a.len() <= own_b.len() {
        (own_a, own_b, all_a, all_b)
    } else {
        (own_b, own_a, all_b, all_a)
    };
    if short.is_empty() || !short.iter().all(|w| long.contains(w)) {
        return false;
    }
    // "Deutsches Museum" is not the "Deutsches Theater": what the shorter name calls itself has to
    // stand in the longer one once that says something else.
    short.len() == long.len()
        || all_short
            .iter()
            .all(|w| !KINDS.contains(&w.as_str()) || all_long.contains(w))
}

pub fn point(value: &Value) -> Option<(f64, f64)> {
    Some((value["lat"].as_f64()?, value["lon"].as_f64()?))
}

/// Metres between two points; exact enough for neighbours.
fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    let north = (a.0 - b.0) * 111_320.0;
    let east = (a.1 - b.1) * 111_320.0 * a.0.to_radians().cos();
    north.hypot(east)
}

/// Whether `found` is the place the card's entry `item` names.
fn is_it(item: &Value, found: &Value) -> bool {
    // Two ids of OpenStreetMap settle it, whatever name and point say.
    if item["osm"].is_string() && found["osm"].is_string() {
        return item["osm"] == found["osm"];
    }
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let named = same_name(&text(item, "name"), &text(found, "name"));
    match (point(item), point(found)) {
        (Some(a), Some(b)) => {
            let far = metres(a, b);
            far <= 3.0 || named && far <= 200.0
        }
        _ => {
            let (ours, theirs) = (text(item, "address"), text(found, "address"));
            // Another number is another door, also of the same chain in the same town. But "350 5th
            // Avenue" is "5th Avenue 350", and "1010 Wien" is the town of "Graben 5, 1010 Wien".
            let (a, b) = (door_numbers(&ours), door_numbers(&theirs));
            let more = |numbers: &[String], address: &str| {
                let all = digits_of(address);
                numbers.iter().any(|n| !all.contains(n))
            };
            let apart = more(&a, &theirs) && more(&b, &ours);
            named && !apart && shared(&ours, &theirs)
        }
    }
}

/// The numbers in a text, of "5a" the 5.
fn digits_of(text: &str) -> Vec<String> {
    plain(text)
        .split(' ')
        .map(|w| {
            w.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|digits| !digits.is_empty())
        .collect()
}

/// The numbers beside the street; five digits are a postcode.
fn door_numbers(address: &str) -> Vec<String> {
    let mut numbers = digits_of(address.split(',').next().unwrap_or(""));
    numbers.retain(|digits| digits.len() != 5);
    numbers
}

/// What OpenStreetMap calls a place to sleep (`place::kind_of`).
const SLEEPS: &[&str] = &[
    "Hotel",
    "Hostel",
    "Pension",
    "apartment",
    "motel",
    "chalet",
    "resort",
    "guest house",
];

/// Street and number of an address ("Rua Direita 5, 1100 Lissabon") name the same door.
fn same_door(a: &str, b: &str) -> bool {
    let door = |address: &str| {
        let street = address.split(',').next().unwrap_or("").to_string();
        let number = plain(&street)
            .split(' ')
            .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
            .map(String::from);
        (street, number)
    };
    let ((street_a, number_a), (street_b, number_b)) = (door(a), door(b));
    number_a.is_some() && number_a == number_b && shared(&street_a, &street_b)
}

/// How sure `found` is the hotel of the entry `item`; `town` is the town in the card's title.
fn is_hotel(item: &Value, town: &str, found: &Value) -> Same {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    // Like in `is_it`: the other house of a chain is not this one, however near and alike.
    if item["osm"].is_string() && found["osm"].is_string() {
        return if item["osm"] == found["osm"] {
            Same::Whole
        } else {
            Same::No
        };
    }
    if !SLEEPS.contains(&text(found, "kind").as_str()) {
        return Same::No;
    }
    let (ours, theirs) = (text(item, "address"), text(found, "address"));
    let around = format!("{town} {}", text(item, "area"));
    let same = same_hotel(
        &text(item, "name"),
        &text(found, "name"),
        &format!("{around} {theirs}"),
    );
    let far = point(item).zip(point(found)).map(|(a, b)| metres(a, b));
    let here = match (same, far) {
        (Same::No, _) => false,
        (Same::Whole, Some(far)) => far <= 1500.0,
        (Same::Partly, Some(far)) => far <= 150.0 || same_door(&ours, &theirs),
        (Same::Partly, None) => same_door(&ours, &theirs),
        (Same::Whole, None) => {
            // The town stands behind the street; the same street name is in many towns.
            let behind = ours.split_once(',').map_or(ours.as_str(), |(_, town)| town);
            shared(&format!("{around} {behind}"), &theirs)
        }
    };
    if here { same } else { Same::No }
}

/// An entry of a card with pictures: a place, or a hotel with the town in the title of its card.
pub struct Entry<'a> {
    pub hotel: Option<String>,
    pub item: &'a mut Value,
}

impl Entry<'_> {
    fn is_it(&self, found: &Value) -> Same {
        match &self.hotel {
            Some(town) => is_hotel(self.item, town, found),
            None if !is_it(self.item, found) => Same::No,
            // The same id or the same own words; "Roma Express" only counts where no "Roma" is.
            None => {
                let name = |v: &Value| own_of(v["name"].as_str().unwrap_or(""));
                let same_id = self.item["osm"].is_string() && self.item["osm"] == found["osm"];
                if same_id || name(self.item) == name(found) {
                    Same::Whole
                } else {
                    Same::Partly
                }
            }
        }
    }

    /// The one of `all` that is this entry: the first with the whole name, else the first that may be.
    fn pick<'v>(&self, all: impl Iterator<Item = &'v Value>) -> Option<&'v Value> {
        let mut partly = None;
        for found in all {
            match self.is_it(found) {
                Same::Whole => return Some(found),
                Same::Partly if partly.is_none() => partly = Some(found),
                _ => {}
            }
        }
        partly
    }

    /// The town and the quarter of a hotel, for the check of its page.
    pub fn around(&self) -> String {
        let area = self.item["area"].as_str().unwrap_or("");
        format!("{} {area}", self.hotel.as_deref().unwrap_or(""))
    }

    /// Without these its large view (or the map) would be empty.
    fn bare(&self) -> bool {
        let none = |key: &str| self.item[key].is_null();
        point(self.item).is_none()
            || if self.hotel.is_some() {
                none("address") || (none("phone") && none("site"))
            } else {
                none("url") || none("opening_hours")
            }
    }

    fn fill(&mut self, found: &Value) {
        if self.hotel.is_none() {
            return fill(self.item, found, FIELDS);
        }
        let mut found = found.clone();
        found["site"] = found["url"].take();
        fill_hotel(self.item, &found);
    }

    /// What to search for, the best first; with an item when it is the hotel under its short name.
    fn searches(&self) -> Vec<Search> {
        let text = |key: &str| self.item[key].as_str().unwrap_or("");
        let mut list: Vec<_> = self.queries().into_iter().map(|q| (q, None)).collect();
        if let Some(town) = self.hotel.as_deref()
            && let Some(short) = without_motto(text("name"), text("url"), &self.around())
        {
            let mut item = self.item.clone();
            item["name"] = json!(short);
            let first = town.split_whitespace().next().unwrap_or("");
            // First: hardly any map writes the motto.
            list.insert(
                0,
                (format!("{short} {first}").trim().to_string(), Some(item)),
            );
        }
        list
    }

    /// The searches under the full name.
    fn queries(&self) -> Vec<String> {
        let text = |key: &str| self.item[key].as_str().unwrap_or("").trim().to_string();
        let name = text("name");
        if name.is_empty() {
            return Vec::new();
        }
        let Some(town) = &self.hotel else {
            return vec![format!("{name} {}", text("address")).trim().to_string()];
        };
        // "Lissabon Altstadt" is no town of the map, "Lissabon" is.
        let first = town.split_whitespace().next().unwrap_or("");
        let mut list = vec![format!("{name} {town}").trim().to_string()];
        if first != town {
            list.push(format!("{name} {first}"));
        }
        list
    }
}

/// The town in "Lissabon Altstadt · 15.–22. Jan." or "Hotels in Lissabon, 15. Jan.".
fn town_of(title: &str) -> String {
    let first = title
        .split(['·', ',', '|', '('])
        .next()
        .unwrap_or("")
        .trim();
    let rest = first.rsplit_once(" in ").map_or(first, |(_, town)| town);
    rest.split_whitespace()
        .take_while(|w| !w.starts_with(|c: char| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The entries of every `places` and `hotels` card in the body of a show (`card` or `cards`).
pub fn entries(body: &mut Value) -> Vec<Entry<'_>> {
    let Some(body) = body.as_object_mut() else {
        return Vec::new();
    };
    body.iter_mut()
        .filter(|(key, _)| matches!(key.as_str(), "card" | "cards"))
        .flat_map(|(_, value)| match value {
            Value::Array(list) => list.iter_mut().collect::<Vec<_>>(),
            one => vec![one],
        })
        .filter_map(|card| {
            let hotel = match card["type"].as_str()? {
                "places" => None,
                "hotels" => Some(town_of(card["title"].as_str().unwrap_or(""))),
                _ => return None,
            };
            let items = card.get_mut("items").and_then(Value::as_array_mut)?;
            Some(items.iter_mut().map(move |item| (hotel.clone(), item)))
        })
        .flatten()
        .filter(|(_, item)| item.is_object())
        .map(|(hotel, item)| Entry { hotel, item })
        .collect()
}

/// Words to search for, with the item when it is a hotel under its short name.
type Search = (String, Option<Value>);

/// Fills the entries of the `places` and `hotels` cards (blocking; bounded by [`COMPLETE_WITHIN`]).
pub fn complete(body: &mut Value) {
    let until = Instant::now() + COMPLETE_WITHIN;
    let left = || until.saturating_duration_since(Instant::now());
    let mut items = entries(body);
    for entry in items.iter_mut().filter(|e| e.hotel.is_some()) {
        // Most booking sites rate up to ten, the card up to five.
        if let Some(rating) = entry.item["rating"]
            .as_f64()
            .filter(|r| (5.1..=10.0).contains(r))
        {
            entry.item["rating"] = json!((rating * 5.0).round() / 10.0);
        }
    }
    let mut open: Vec<(usize, std::vec::IntoIter<Search>)> = Vec::new();
    let bare = items.iter_mut().enumerate().filter(|(_, e)| e.bare());
    for (i, entry) in bare.take(MAX_COMPLETED) {
        let known = {
            let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
            entry
                .pick(known.iter().rev().map(|(_, found)| found))
                .cloned()
        };
        match known {
            Some(found) => entry.fill(&found),
            None => open.push((i, entry.searches().into_iter())),
        }
    }
    let mut searched = 0;
    let mut hits: Vec<(usize, Value)> = Vec::new();
    // One search for each of them first, then a second for those still open: a name that is hard to
    // find takes nothing from the others.
    while !open.is_empty() {
        open.retain_mut(|(i, searches)| {
            // Two seconds stay for the details of all of them.
            if searched == MAX_SEARCHED || left() < Duration::from_secs(4) {
                return false;
            }
            let Some((query, short)) = searches.next() else {
                return false;
            };
            searched += 1;
            let wait = left()
                .saturating_sub(Duration::from_secs(2))
                .min(Duration::from_secs(4));
            let Ok(found) = place::search_within(&query, 5, wait) else {
                return true;
            };
            let entry = &items[*i];
            let hit = match &short {
                None => entry.pick(found.iter()),
                Some(item) => only_house(item, entry.hotel.as_deref().unwrap_or(""), &found),
            };
            if let Some(found) = hit {
                hits.push((*i, found.clone()));
            }
            hit.is_none()
        });
    }
    let (at, mut found): (Vec<usize>, Vec<Value>) = hits.into_iter().unzip();
    enrich(&mut found, left().min(Duration::from_secs(4)));
    for (i, found) in at.into_iter().zip(&found) {
        items[i].fill(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tags_become_card_fields() {
        let got = Value::Object(from_tags(&json!({
            "website": "http://dukatz.de/", "phone": "+49 89 23032444;+49 89 1", "cuisine": "coffee_shop;cake;uyghur",
            "opening_hours": "Mo-Fr 07:30-19:00", "outdoor_seating": "sidewalk", "wheelchair": "limited",
            "diet:vegan": "no", "takeaway": "yes", "internet_access": "wlan"
        })));
        assert_eq!(
            got,
            json!({
                "url": "https://dukatz.de/", "phone": "+49 89 23032444", "opening_hours": "Mo-Fr 07:30-19:00",
                "cuisine": "Kaffee, Kuchen, Uyghur", "features": ["outdoor", "wheelchair_limited", "takeaway", "wifi"]
            })
        );
        assert!(from_tags(&json!({"website": "javascript:alert(1)"})).is_empty());
        assert!(from_tags(&Value::Null).is_empty());
    }

    #[test]
    fn lookup_answers_are_keyed_by_kind_and_id() {
        let got = parse_lookup(&json!([
            {"osm_type": "node", "osm_id": 5, "extratags": {"phone": "1"}},
            {"osm_type": "way", "osm_id": 6, "extratags": null},
            {"osm_type": "planet", "osm_id": 7}
        ]));
        assert_eq!(got["N5"]["phone"], "1");
        assert_eq!(got["W6"], json!({}));
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn a_place_is_recognised_by_its_name_and_point() {
        let osm = json!({"osm": "N1", "name": "Conditorei und Café Kreutzkamm", "address": "Maffeistraße 4, 80333 München",
            "lat": 48.1395715, "lon": 11.5753066});
        let near =
            json!({"name": "Café Kreutzkamm", "address": "x", "lat": 48.1396, "lon": 11.5754});
        assert!(is_it(&near, &osm));
        // Another café next door is not it, the same name across town neither.
        let next_door = json!({"name": "Café Rischart", "lat": 48.1396, "lon": 11.5754});
        assert!(!is_it(&next_door, &osm));
        let across = json!({"name": "Café Kreutzkamm", "lat": 48.16, "lon": 11.59});
        assert!(!is_it(&across, &osm));
        // Without a point the address has to fit.
        let written = json!({"name": "Kreutzkamm", "address": "Maffeistraße 4"});
        assert!(is_it(&written, &osm));
        assert!(!is_it(
            &json!({"name": "Kreutzkamm", "address": "Dresden"}),
            &osm
        ));
        // "Café" alone says nothing.
        assert!(!same_name("Café Credo", "Café Dukatz"));
    }

    #[test]
    fn a_shared_kind_of_place_is_not_its_name() {
        let roma =
            json!({"name": "Pizzeria Roma", "address": "Hohenzollernstraße 5, 80801 München"});
        let napoli = json!({"osm": "N2", "name": "Pizzeria Napoli", "address": "Leopoldstraße 60, 80802 München"});
        assert!(!is_it(&roma, &napoli));
        for (a, b) in [
            ("Trattoria Bella", "Trattoria Da Paolo"),
            ("Stern Apotheke", "Rosen Apotheke"),
            ("Deutsches Museum", "Deutsches Theater"),
            ("Eiscafé Venezia", "Eiscafé Dolomiti"),
        ] {
            assert!(!same_name(a, b), "{a} / {b}");
        }
        assert!(same_name(
            "Café Kreutzkamm",
            "Conditorei und Café Kreutzkamm"
        ));
        // Two ids are two places, however close and alike.
        let one = json!({"osm": "N1", "name": "Pizzeria Roma", "lat": 48.1600, "lon": 11.58});
        let two = json!({"osm": "N2", "name": "Pizzeria Roma", "lat": 48.1609, "lon": 11.58});
        assert!(!is_it(&one, &two));
        // Without a point another house number is another house, a shorter street name is not.
        let other = json!({"name": "Pizzeria Roma", "address": "Leopoldstraße 90, 80802 München"});
        assert!(!is_it(&roma, &other));
        let short = json!({"name": "Pizzeria Roma", "address": "Leopoldstr. 5, München"});
        let long = json!({"name": "Pizzeria Roma", "address": "Leopoldstraße 5, 80802 München"});
        assert!(is_it(&short, &long));
        for (ours, theirs) in [
            ("350 5th Avenue, New York", "5th Avenue 350, 10118 New York"),
            ("1010 Wien", "Graben 5, 1010 Wien"),
            ("80802 München", "Leopoldstraße 5, 80802 München"),
            (
                "Leopoldstraße 5-7, München",
                "Leopoldstraße 7, 80802 München",
            ),
        ] {
            let ours = json!({"name": "Pizzeria Roma", "address": ours});
            let theirs = json!({"name": "Pizzeria Roma", "address": theirs});
            assert!(is_it(&ours, &theirs), "{ours} / {theirs}");
        }
        // A number both share (the street's, the town's) does not make two doors one.
        for (ours, theirs) in [
            ("350 5th Avenue, New York", "900 5th Avenue, 10118 New York"),
            ("Graben 5 1010 Wien", "Kärntner Straße 9, 1010 Wien"),
            (
                "Straße des 17. Juni 135, Berlin",
                "Straße des 17. Juni 1, 10623 Berlin",
            ),
        ] {
            let ours = json!({"name": "Pizzeria Roma", "address": ours});
            let theirs = json!({"name": "Pizzeria Roma", "address": theirs});
            assert!(!is_it(&ours, &theirs), "{ours} / {theirs}");
        }
        // The whole name wins over a longer one that stands first.
        let express = json!({"name": "Pizzeria Roma Express", "address": "Hohenzollernstraße 5, 80801 München"});
        let right = roma.clone();
        let mut item = roma.clone();
        let entry = Entry {
            hotel: None,
            item: &mut item,
        };
        assert_eq!(
            entry.pick([&napoli, &express, &right].into_iter()),
            Some(&right)
        );
    }

    #[test]
    fn filling_keeps_what_the_orbi_wrote() {
        let mut item = json!({"name": "A", "address": "Hier 1", "url": "https://a.example/", "phone": "", "kind": null});
        fill(
            &mut item,
            &json!({"name": "B", "address": "Dort 2", "url": "https://b.example/", "phone": "1", "kind": "Café", "lat": 1.0, "lon": 2.0, "osm": "N1"}),
            FIELDS,
        );
        assert_eq!(
            item,
            json!({"name": "A", "address": "Hier 1", "url": "https://a.example/", "phone": "1", "kind": "Café", "lat": 1.0, "lon": 2.0})
        );
    }

    #[test]
    fn entries_come_from_one_card_or_many_places_and_hotels() {
        let mut one = json!({"card": {"type": "places", "items": [{"name": "A"}, 3]}});
        assert_eq!(entries(&mut one).len(), 1);
        let mut many = json!({"cards": [{"type": "hotels", "title": "Lissabon Altstadt · 15.–22. Jan.", "items": [{"name": "H"}]},
            {"type": "map", "items": [{"name": "M"}]}, {"type": "places", "items": [{"name": "A"}, {"name": "B"}]}]});
        let towns: Vec<_> = entries(&mut many).into_iter().map(|e| e.hotel).collect();
        assert_eq!(towns, [Some("Lissabon Altstadt".to_string()), None, None]);
        assert!(entries(&mut json!({"card": {"type": "places"}})).is_empty());
        assert_eq!(town_of("Hotels in Bad Tölz, 3. Mai"), "Bad Tölz");
        assert_eq!(town_of("Rom 15. Jan."), "Rom");
    }

    #[test]
    fn a_hotel_is_found_by_its_name_in_its_town() {
        let found = |name: &str, kind: &str, address: &str| json!({"name": name, "kind": kind, "address": address, "lat": 38.71, "lon": -9.13});
        let item = |name: &str| json!({"name": name, "area": "Alfama"});
        let here = "Rua 1, 1100 Lissabon, Portugal";
        let is = |name: &str, f: &Value| is_hotel(&item(name), "Lissabon Altstadt", f) != Same::No;
        assert!(is(
            "Pousada Alfama",
            &found("Pousada Alfama", "Hotel", here)
        ));
        assert!(is(
            "Tandem Palacio Alfama",
            &found("Tandem Palácio Alfama Suites", "Hotel", here)
        ));
        assert!(is(
            "Hotel Convento do Salvador",
            &found("Convento do Salvador", "Hotel", here)
        ));
        // Another house of the same kind or quarter, another town, a charging station at the hotel.
        assert!(!is(
            "Pousada Alfama",
            &found("Pousada de Lisboa", "Hotel", here)
        ));
        assert!(!is(
            "Casa Alfama",
            &found("Casa do Fado Alfama", "Hotel", here)
        ));
        assert!(!is(
            "Pousada Alfama",
            &found("Pousada Alfama", "Hotel", "73380 Planaltina, Brasilien")
        ));
        assert!(!is(
            "Hotel Mundial",
            &found("Hotel Mundial", "charging station", here)
        ));
        // With a point of its own the town does not have to be named.
        let placed = json!({"name": "Hotel Mundial", "lat": 38.711, "lon": -9.131});
        assert_eq!(
            is_hotel(&placed, "", &found("Hotel Mundial", "Hotel", "")),
            Same::Whole
        );
        // The town in another language stands in the address that was found.
        assert!(is(
            "Hotel Mundial Lisboa",
            &found("Hotel Mundial", "Hotel", "Praça 4, 1100 Lisboa, Lissabon")
        ));
    }

    #[test]
    fn houses_with_nearly_the_same_name_stay_apart() {
        assert_eq!(
            same_hotel(
                "H2 Hotel München Messe",
                "H4 Hotel München Messe",
                "München"
            ),
            Same::No
        );
        assert_eq!(
            same_hotel("Motel One München-Messe", "Motel One", "München"),
            Same::Partly
        );
        assert_eq!(
            same_hotel("Casa Central", "Central Palace", ""),
            Same::Partly
        );
        // A chain needs the door or a point next to it, and the whole name wins.
        let one = |name: &str, address: &str, lat: f64| json!({"name": name, "kind": "Hotel", "address": address, "lat": lat, "lon": 11.5});
        let chain = one(
            "Motel One",
            "Herzog-Wilhelm-Straße 28, 80331 München",
            48.13,
        );
        let fair = one("Motel One München-Messe", "Riem 1, 81829 München", 48.14);
        let mut item = json!({"name": "Motel One München-Messe"});
        assert_eq!(is_hotel(&item, "München", &chain), Same::No);
        let entry = Entry {
            hotel: Some("München".into()),
            item: &mut item,
        };
        assert_eq!(entry.pick([&chain, &fair].into_iter()), Some(&fair));
        let door = json!({"name": "Motel One München-Sendlinger Tor", "address": "Herzog-Wilhelm-Straße 28"});
        assert_eq!(is_hotel(&door, "", &chain), Same::Partly);
        // Two ids are two houses, also of the same name nearby.
        let numbered = |id: &str| json!({"osm": id, "name": "Motel One", "kind": "Hotel", "lat": 48.13, "lon": 11.5});
        assert_eq!(
            is_hotel(&numbered("N1"), "München", &numbered("N2")),
            Same::No
        );
        assert_eq!(
            is_hotel(&numbered("N1"), "München", &numbered("N1")),
            Same::Whole
        );
        // "Rua" and the country are in every address.
        let porto = one(
            "Hotel Central",
            "Rua do Almada 9, 4050 Porto, Portugal",
            41.1,
        );
        let lisbon =
            json!({"name": "Hotel Central", "address": "Rua Direita 5, 1100 Lissabon, Portugal"});
        assert_eq!(is_hotel(&lisbon, "Lissabon", &porto), Same::No);
        let cafe = json!({"name": "Café Central", "address": "Rua Direita 5, Lissabon"});
        assert!(!is_it(
            &cafe,
            &json!({"name": "Café Central", "address": "Rua do Almada 9, Porto"})
        ));
    }

    #[test]
    fn a_hotel_is_searched_without_its_motto_only_when_that_is_safe() {
        let visconde = "Palácio do Visconde - The Coffee Experience";
        let offer = |path: &str| format!("https://www.booking.com/hotel/{path}.de.html?aid=1");
        let short = |name: &str, url: &str| without_motto(name, url, "Wien Neubau");
        assert_eq!(
            short(visconde, &offer("pt/o-palacio-do-visconde")).as_deref(),
            Some("Palácio do Visconde")
        );
        for (name, url) in [
            (visconde, offer("pt/palacio-visconde-coffee-experience")),
            (visconde, offer("pt/8812")),
            (visconde, String::new()),
            ("Holiday Inn - Messe", offer("de/holiday-inn-munich-messe")),
            // An address may leave the place out or write it in another way.
            ("Holiday Inn Express - Süd", offer("de/holiday-inn-express")),
            (
                "Holiday Inn Express - Düsseldorf",
                offer("de/holiday-inn-express-duesseldorf"),
            ),
            (
                "Holiday Inn Express - Wien Neubau",
                offer("at/holiday-inn-express-vienna"),
            ),
            ("Platzl - Hotel", offer("de/platzl")),
            ("Palácio do Visconde", offer("pt/o-palacio-do-visconde")),
        ] {
            assert_eq!(short(name, &url), None, "{name} {url}");
        }
    }

    #[test]
    fn a_short_name_counts_only_for_the_one_house_that_has_it() {
        let house = |name: &str, lat: f64| json!({"name": name, "kind": "Hotel", "address": "Rua 1, 1100 Lissabon, Portugal", "lat": lat, "lon": -9.1});
        let item = json!({"name": "Holiday Inn Express"});
        let all = [house("Holiday Inn Express", 38.71)];
        assert_eq!(only_house(&item, "Lissabon", &all), Some(&all[0]));
        let two = [
            house("Holiday Inn Express", 38.71),
            house("Holiday Inn Express Lisbon Airport", 38.77),
        ];
        assert_eq!(only_house(&item, "Lissabon", &two), None);
        let entrance = [
            house("Holiday Inn Express", 38.71),
            house("Holiday Inn Express", 38.7101),
        ];
        assert_eq!(only_house(&item, "Lissabon", &entrance), Some(&entrance[0]));
        assert_eq!(only_house(&item, "Porto", &all), None);
    }

    #[test]
    fn what_the_server_adds_always_fits_the_card() {
        let many: Vec<String> = (0..22).map(|i| format!("f{i}")).collect();
        let mut item = json!({"name": "Casa", "reviews": 12});
        fill_hotel(
            &mut item,
            &json!({"features": many, "rating": 4.5, "reviews": 900}),
        );
        assert_eq!(item["features"].as_array().unwrap().len(), MOST_LISTED);
        // A rating of one source never stands beside the count of another.
        assert_eq!(
            (&item["rating"], &item["reviews"]),
            (&Value::Null, &json!(12))
        );
        let card = json!({"type": "hotels", "title": "Rom", "nights": "1 Nacht", "total": 1, "items": [item]});
        let checked = crate::cards::validate(crate::cards::Producer::Orbi, &card);
        assert!(checked.is_ok(), "{checked:?}");
    }

    #[test]
    fn a_closing_time_the_orbi_read_beats_the_map() {
        let filled = |hours: Value, opening: &str| {
            let mut item = json!({"name": "Pizza Pilgrims", "open": true, "hours": hours});
            fill(&mut item, &json!({"opening_hours": opening}), FIELDS);
            item["opening_hours"].is_string()
        };
        // Real test, 2026-12-29: Google says 22:00, OpenStreetMap 23:00.
        let map = "Su-Th 11:30-23:00; Fr-Sa 11:30-00:00";
        for hours in ["Heute bis 22 Uhr", "11:30–22:00", "bis 22.30 Uhr"] {
            assert!(!filled(json!(hours), map), "{hours}");
        }
        assert!(!filled(json!("Heute bis 1 Uhr"), "Mo-Su 18:00-02:00"));
        for (hours, map) in [
            ("Heute bis 23 Uhr", map),
            ("Heute bis 0 Uhr", "Mo-Su 11:30-24:00"),
            ("bis 24 Uhr", map),
            ("Heute bis 1 Uhr", "Mo-Su 18:00-01:00"),
            ("Heute bis 1 Uhr", "Mo-Su 18:00-25:00"),
            ("Heute bis 22:30 Uhr", "Tu-Su 11:30-22:30"),
            ("seit 1987 geöffnet", map),
            ("noch 2 Stunden offen", map),
        ] {
            assert!(filled(json!(hours), map), "{hours}");
        }
        assert!(filled(Value::Null, map));
    }

    #[test]
    fn a_hotel_keeps_its_offer_and_gets_its_own_site() {
        let mut item =
            json!({"name": "Casa", "url": "https://www.booking.com/x", "rating": 4.2, "lat": 1.0});
        let found = json!({"url": "https://casa.example/", "stars": 4, "lat": 2.0, "lon": 3.0, "cuisine": "Kuchen", "opening_hours": "24/7"});
        Entry {
            hotel: Some("Rom".into()),
            item: &mut item,
        }
        .fill(&found);
        fill_hotel(
            &mut item,
            &json!({"rating": 5.0, "reviews": 7, "checkin": "15:00", "about": "Werbung"}),
        );
        assert_eq!(
            item,
            json!({"name": "Casa", "url": "https://www.booking.com/x", "rating": 4.2, "site": "https://casa.example/", "stars": 4,
                "lat": 2.0, "lon": 3.0, "checkin": "15:00"})
        );
    }
}
