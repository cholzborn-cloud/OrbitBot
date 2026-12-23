//! What a hotel's own page says about the hotel (maintainer, 2026-12-19: "deutlich mehr Daten"):
//! stars, guest rating, address, point, phone, check-in and amenities from the schema.org data most
//! hotel sites carry for search engines. The page is fetched for its photos anyway
//! (`card_images.rs`), so this costs no request. Only facts are taken, never advertising text.

use crate::place_details::{Same, distinct, own_words, same_hotel};
use serde_json::{Map, Value, json};

/// Types of schema.org that are a place to sleep.
const KINDS: &[&str] = &[
    "Hotel",
    "Hostel",
    "Motel",
    "Resort",
    "LodgingBusiness",
    "BedAndBreakfast",
];

/// Words of an amenity and the feature they mean. A word with a space is looked for in the whole
/// text, any other one among its words, so "spa" is not found in "Spaziergang".
const AMENITIES: &[(&str, &[&str])] = &[
    ("wifi", &["wifi", "wlan", "wi fi", "wireless", "internet"]),
    (
        "breakfast",
        &["breakfast", "fruhstuck", "pequeno almoco", "desayuno"],
    ),
    ("pool", &["pool", "schwimmbad", "piscina", "swimmingpool"]),
    ("spa", &["spa", "wellness", "sauna"]),
    (
        "gym",
        &["gym", "fitness", "fitnessraum", "fitnesscenter", "gimnasio"],
    ),
    (
        "parking",
        &["parking", "parkplatz", "parkplatze", "garage", "tiefgarage"],
    ),
    (
        "aircon",
        &[
            "klimaanlage",
            "air condition",
            "ar condicionado",
            "aire acondicionado",
        ],
    ),
    ("restaurant", &["restaurant", "restaurante"]),
    ("bar", &["bar", "lounge"]),
    ("rooftop", &["rooftop", "dachterrasse"]),
    ("terrace", &["terrace", "terrasse"]),
    ("garden", &["garden", "garten"]),
    ("beach", &["beach", "strand"]),
    ("elevator", &["elevator", "lift", "aufzug", "fahrstuhl"]),
    ("family", &["family room", "familienzimmer"]),
    ("shuttle", &["shuttle"]),
    ("dogs", &["pets", "haustiere", "hunde"]),
    ("wheelchair", &["wheelchair", "barrierefrei", "rollstuhl"]),
    ("roomservice", &["room service", "zimmerservice"]),
    ("reception24", &["24 hour", "24h", "24 stunden"]),
    (
        "nonsmoking",
        &[
            "non smoking",
            "smoke free",
            "nichtraucher",
            "nichtraucherzimmer",
        ],
    ),
    ("ev", &["electric vehicle", "ladestation", "ladesaule"]),
];

/// The texts of the `<script type="application/ld+json">` blocks of a page.
pub(crate) fn blocks(html: &str) -> Vec<Value> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("application/ld+json") {
        let Some(start) = lower[from + at..].find('>').map(|e| from + at + e + 1) else {
            break;
        };
        let end = lower[start..]
            .find("</script")
            .map_or(lower.len(), |e| start + e);
        // Line breaks inside a text are no JSON, but many sites have them.
        let text: String = html[start..end]
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        out.extend(serde_json::from_str::<Value>(text.trim()).ok());
        from = end;
    }
    out
}

/// Every place to sleep in `value`, however deep.
fn hotels<'a>(value: &'a Value, depth: usize, out: &mut Vec<&'a Value>) {
    if depth > 8 {
        return;
    }
    match value {
        Value::Array(list) => list.iter().for_each(|v| hotels(v, depth + 1, out)),
        Value::Object(map) => {
            let named = |v: &Value| v.as_str().is_some_and(|t| KINDS.contains(&t));
            if map
                .get("@type")
                .is_some_and(|t| named(t) || t.as_array().is_some_and(|l| l.iter().any(named)))
            {
                out.push(value);
            }
            map.values().for_each(|v| hotels(v, depth + 1, out));
        }
        _ => {}
    }
}

pub(crate) fn text(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|t| !t.is_empty())
}

/// A number, also one written as a text ("4", "8,9").
pub(crate) fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| text(value)?.replace(',', ".").parse().ok())
        .filter(|n| n.is_finite())
}

/// A count: "1,240", "1.240" and "1 240" are all 1240. More than a card takes is no count.
pub(crate) fn count(value: &Value) -> Option<u64> {
    let whole = match text(value) {
        Some(text) => {
            let groups: Vec<&str> = text
                .split(|c: char| !c.is_ascii_digit())
                .filter(|g| !g.is_empty())
                .collect();
            let grouped = groups.iter().skip(1).all(|g| g.len() == 3);
            if grouped {
                groups.concat().parse().ok()?
            } else {
                number(value)? as u64
            }
        }
        None => number(value)? as u64,
    };
    (1..=10_000_000).contains(&whole).then_some(whole)
}

/// "T15:00:00+01:00" or "15:00" as "15:00"; any other way to write it is left out.
fn time(value: &Value) -> Option<String> {
    let text = text(value)?.trim_start_matches('T');
    let (hour, rest) = text.split_once(':')?;
    let hour: u8 = hour.parse().ok().filter(|h| *h < 24)?;
    let minute: u8 = rest.get(..2)?.parse().ok().filter(|m| *m < 60)?;
    let tail = &rest[2..];
    (tail.is_empty() || tail.starts_with([':', '+', 'Z'])).then(|| format!("{hour}:{minute:02}"))
}

/// The features the amenities of a hotel mean, in the order of [`AMENITIES`].
fn features(hotel: &Value) -> Vec<&'static str> {
    let names: Vec<String> = match &hotel["amenityFeature"] {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    }
    .into_iter()
    .filter(|f| {
        f["value"] != json!(false) && f["value"] != json!("False") && f["value"] != json!("false")
    })
    .filter_map(|f| text(&f["name"]).or_else(|| text(f)))
    .map(|name| format!(" {} ", crate::place_details::plain(name)))
    // "No pets allowed", "Kein Pool": what the hotel does not have.
    .filter(|name| {
        ![
            " no ",
            " not ",
            " kein ",
            " keine ",
            " nicht ",
            " ohne ",
            " without ",
            " sem ",
            " sin ",
        ]
        .iter()
        .any(|w| name.contains(w))
    })
    .collect();
    let mut out: Vec<&str> = AMENITIES
        .iter()
        .filter(|(_, words)| {
            words.iter().any(|w| {
                // "air condition" also stands for "air conditioning".
                let wanted = if w.contains(' ') {
                    format!(" {w}")
                } else {
                    format!(" {w} ")
                };
                names.iter().any(|name| name.contains(&wanted))
            })
        })
        .map(|(feature, _)| *feature)
        .collect();
    let pets = &hotel["petsAllowed"];
    if (pets == &json!(true) || text(pets).is_some_and(|t| t.eq_ignore_ascii_case("true")))
        && !out.contains(&"dogs")
    {
        out.push("dogs");
    }
    out
}

fn address(value: &Value) -> Option<String> {
    let part = |key: &str| text(&value[key]);
    let town = [part("postalCode"), part("addressLocality")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let street = part("streetAddress")?;
    Some(if town.is_empty() {
        street.into()
    } else {
        format!("{street}, {town}")
    })
}

/// The card fields the page of the hotel `name` gives. A page that names other hotels only (a chain)
/// gives nothing. `town` are the words of its town and quarter.
pub fn facts(html: &str, name: &str, town: &str) -> Map<String, Value> {
    let blocks = blocks(html);
    let mut found = Vec::new();
    blocks.iter().for_each(|b| hotels(b, 0, &mut found));
    let same = |h: &Value| {
        let around = text(&h["address"]["addressLocality"]).unwrap_or("");
        text(&h["name"]).map_or(Same::No, |n| {
            same_hotel(name, n, &format!("{town} {around}"))
        })
    };
    // A name that only fits in part is enough when the page speaks of no other hotel.
    let names: Vec<&str> = found.iter().filter_map(|h| text(&h["name"])).collect();
    let alone = names.windows(2).all(|pair| pair[0] == pair[1]);
    let Some(hotel) = found
        .into_iter()
        .filter(|h| match same(h) {
            Same::Whole => true,
            Same::Partly => alone,
            Same::No => false,
        })
        .max_by_key(|h| h.as_object().map_or(0, Map::len))
    else {
        return Map::new();
    };
    let mut out = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    };
    let stars =
        number(&hotel["starRating"]["ratingValue"]).or_else(|| number(&hotel["starRating"]));
    put(
        "stars",
        stars.filter(|s| (1.0..=5.0).contains(s)).map(|s| json!(s)),
    );
    let guests = &hotel["aggregateRating"];
    if let Some(value) = number(&guests["ratingValue"]) {
        let best = number(&guests["bestRating"]).unwrap_or(if value > 5.0 { 10.0 } else { 5.0 });
        let of_five = (value / best * 50.0).round() / 10.0;
        if (1.0..=5.0).contains(&of_five) {
            put("rating", Some(json!(of_five)));
            let guests = count(&guests["reviewCount"]).or_else(|| count(&guests["ratingCount"]));
            put("reviews", guests.map(|c| json!(c)));
        }
    }
    put("address", address(&hotel["address"]).map(Value::from));
    put("phone", text(&hotel["telephone"]).map(Value::from));
    if let (Some(lat), Some(lon)) = (
        number(&hotel["geo"]["latitude"]).filter(|n| n.abs() <= 90.0 && *n != 0.0),
        number(&hotel["geo"]["longitude"]).filter(|n| n.abs() <= 180.0),
    ) {
        put("lat", Some(json!(lat)));
        put("lon", Some(json!(lon)));
    }
    put("checkin", time(&hotel["checkinTime"]).map(Value::from));
    put("checkout", time(&hotel["checkoutTime"]).map(Value::from));
    let features = features(hotel);
    put("features", (!features.is_empty()).then(|| json!(features)));
    out
}

/// Whether a page is about this hotel: its title or its address (`url`, after all redirects) says
/// every word of the name that is the hotel's own. A link to the front page of a chain or to the
/// results of a portal would give photos of other houses; what was searched for stands behind the
/// `?` of such an address and does not count. `town` are the words of its town.
pub fn is_about(html: &str, url: &str, name: &str, town: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let title = lower.find("<title").and_then(|at| {
        let start = at + lower[at..].find('>')? + 1;
        let end = start + lower[start..].find("</title")?;
        Some(&html[start..end])
    });
    let url = url.split(['?', '#']).next().unwrap_or("");
    let told = crate::place_details::plain(&format!("{} {url}", title.unwrap_or("")));
    let address = crate::place_details::plain(url).replace(' ', "");
    let mut own = own_words(name, town);
    if own.is_empty() {
        own = distinct(name);
    }
    !own.is_empty()
        && own.iter().all(|w| {
            // Addresses write names in one word ("casaverde.example").
            told.split(' ').any(|t| t == w) || w.chars().count() >= 4 && address.contains(w)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head><title>Hotel Casa Verde | Lissabon</title>
        <script type="application/ld+json">{"@type": "WebSite", "name": "x"}</script>
        <script type='application/ld+json'>{"@context": "https://schema.org", "@graph": [
          {"@type": ["Hotel", "Organization"], "name": "Hotel Casa Verde", "description": "Zeile
            zwei", "starRating": {"@type": "Rating", "ratingValue": "4"},
           "aggregateRating": {"ratingValue": "8,9", "bestRating": 10, "reviewCount": "1240"},
           "address": {"streetAddress": "Rua 1", "postalCode": "1100", "addressLocality": "Lisboa"},
           "geo": {"latitude": "38.71", "longitude": -9.13}, "telephone": "+351 1",
           "checkinTime": "T15:00:00+01:00", "checkoutTime": "11:00", "petsAllowed": "True",
           "amenityFeature": [{"name": "Free Wi-Fi", "value": true}, {"name": "Air conditioning"},
             {"name": "Spaziergang"}, {"name": "Pool", "value": false}, {"name": "Frühstück"}]}]}</script>"#;

    #[test]
    fn the_page_of_a_hotel_gives_its_facts() {
        assert_eq!(
            Value::Object(facts(PAGE, "Casa Verde", "Lissabon")),
            json!({"stars": 4.0, "rating": 4.5, "reviews": 1240, "address": "Rua 1, 1100 Lisboa", "phone": "+351 1",
                "lat": 38.71, "lon": -9.13, "checkin": "15:00", "checkout": "11:00",
                "features": ["wifi", "breakfast", "aircon", "dogs"]})
        );
        assert!(facts(PAGE, "Pousada Alfama", "").is_empty());
        assert!(facts("<script type=\"application/ld+json\">{kaputt", "x", "").is_empty());
        assert!(facts("<script type=\"application/ld+json\"", "x", "").is_empty());
    }

    #[test]
    fn counts_and_amenities_are_read_as_they_are_meant() {
        for (written, meant) in [
            (json!("1,240"), Some(1240)),
            (json!("1.240"), Some(1240)),
            (json!("1 240 Bewertungen"), Some(1240)),
            (json!(87), Some(87)),
            (json!("87.0"), Some(87)),
            (json!(99_000_000), None),
            (json!("keine"), None),
        ] {
            assert_eq!(count(&written), meant, "{written}");
        }
        let hotel = json!({"amenityFeature": [{"name": "No pets allowed"}, {"name": "Kein Pool"}, {"name": "Free parking"}]});
        assert_eq!(features(&hotel), ["parking"]);
    }

    #[test]
    fn a_page_with_several_hotels_needs_the_whole_name() {
        let page = |names: &[&str]| {
            let list: Vec<Value> = names
                .iter()
                .map(|n| json!({"@type": "Hotel", "name": n, "telephone": n}))
                .collect();
            format!(
                "<script type=\"application/ld+json\">{}</script>",
                json!(list)
            )
        };
        let chain = page(&["Motel One München-Messe", "Motel One Berlin-Mitte"]);
        assert!(facts(&chain, "Motel One", "").is_empty());
        assert_eq!(
            facts(&chain, "Motel One München-Messe", "München")["phone"],
            "Motel One München-Messe"
        );
        let own = page(&["Memmo Alfama Design Hotels"]);
        assert_eq!(facts(&own, "Memmo Alfama", "Lissabon").len(), 1);
    }

    #[test]
    fn a_page_has_to_be_about_the_hotel() {
        assert!(is_about(PAGE, "https://x.example/", "Casa Verde Hotel", ""));
        let results = "<title>Hotels in Lissabon</title>";
        let search = "https://portal.example/searchresults.html?ss=Hotel+Casa+Verde#casa-verde";
        assert!(!is_about(results, search, "Hotel Casa Verde", "Lissabon"));
        assert!(is_about(
            "",
            "https://www.casaverde.example/",
            "Casa Verde",
            ""
        ));
        let ibis = "<title>ibis Hotels Lissabon</title>";
        assert!(!is_about(
            ibis,
            "https://ibis.example/",
            "Ibis Lissabon Saldanha",
            "Lissabon"
        ));
        let chain = "<title>Pousadas de Portugal - Site oficial</title>";
        assert!(!is_about(
            chain,
            "https://www.pousadas.pt",
            "Pousada Alfama",
            "Lissabon Alfama"
        ));
    }
}
