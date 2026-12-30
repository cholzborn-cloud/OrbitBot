//! Travel blocks: flights, hotels, places and the map. The client puts the pins on a picture the
//! server draws (`map_render.rs`, `core/map-view.js`). Places and hotels always show on it.

use super::{Spec, TypeSpec, opt, req};
use serde_json::{Map, Value};

const FLIGHT: Spec = Spec::Obj(&[
    req("airline", Spec::Text(60)),
    req("code", Spec::Text(8)),
    opt("color", Spec::Color),
    opt("cls", Spec::Text(40)),
    req("dep", Spec::Text(20)),
    req("arr", Spec::Text(20)),
    req("dur", Spec::Text(30)),
    opt("stops", Spec::Text(40)),
    req("price", Spec::Text(40)),
    opt("date", Spec::Text(40)),
    opt("from", Spec::Text(80)),
    opt("to", Spec::Text(80)),
    opt("plane", Spec::Text(60)),
    opt("no", Spec::Text(20)),
    opt("bags", Spec::Text(80)),
]);

const LEG: Spec = Spec::Obj(&[
    req("route", Spec::Text(80)),
    req("date", Spec::Text(40)),
    req("rows", Spec::Filled(&FLIGHT, 12)),
]);

/// Sorting tabs, until 2026-12-20. Still accepted, no longer shown: the card marks its flights itself.
const TAB: Spec = Spec::Tuple(&[Spec::Text(40), Spec::Text(20)]);

const FLIGHTS: Spec = Spec::Obj(&[
    req("pax", Spec::Text(60)),
    req("cls", Spec::Text(40)),
    req("total", Spec::Text(40)),
    opt("tabs", Spec::List(&TAB, 4)),
    req("legs", Spec::Filled(&LEG, 2)),
    opt("view", Spec::View),
]);

/// What an Orbi reads when its card names prices for both ways but only lists one (see `lacks_return`).
pub const NO_RETURN: &str = "fehlt der Rückflug: Die Preise gelten für hin und zurück, also braucht die Karte zwei Einträge \
(Hinflug, Rückflug). Lies jetzt im Modul `reisen.md` unter Flug den Schritt 2, auch wenn du ihn schon kennst: Dort steht \
die Suche, die beide Listen auf einmal zeigt, und was du tust, wenn eine Seite nichts hergibt. Erst wenn alle Wege dort \
leer sind, schreib dem Nutzer das in einem Satz, ohne Karte";

/// Half of a round trip: the fares are for both ways, the way back is not there. The user asked for two pages and got one
/// (three times in a row, 2026-12-20), because the Orbi stopped at the first list of the portal.
pub fn lacks_return(card: &Map<String, Value>) -> bool {
    let legs = card.get("legs").and_then(Value::as_array);
    let Some([leg]) = legs.map(Vec::as_slice) else {
        return false;
    };
    let rows = leg["rows"].as_array().into_iter().flatten();
    rows.map(|row| &row["price"])
        .chain(card.get("total"))
        .filter_map(Value::as_str)
        .any(for_both_ways)
}

/// "524 € (hin + zurück)", "249 €, Hin- und Rückflug", "$249 round trip", but not "131 € (nur Hinflug, ohne Rückflug)",
/// "131 € (Hinflug, nicht rückerstattbar)" or "$131 one way, no return". Compared without spaces and hyphens.
fn for_both_ways(price: &str) -> bool {
    let price: String = price
        .to_lowercase()
        .replace(" und ", "+")
        .replace([' ', '\u{a0}', '-', '–'], "")
        .replace(['&', '/'], "+")
        .replace("returnable", "");
    let has = |words: &[&str]| words.iter().any(|word| price.contains(word));
    has(&[
        "hin+zurück",
        "hin+rück",
        "hinzurück",
        "hinflug+rück",
        "inkl.rückflug",
        "inklusiverückflug",
        "mitrückflug",
        "beidestrecken",
        "beidewege",
        "beiderichtungen",
        "roundtrip",
    ]) || has(&["return"]) && !has(&["noreturn", "withoutreturn"])
}

const HOTEL: Spec = Spec::Obj(&[
    req("name", Spec::Text(120)),
    opt("image", Spec::Image),
    // Optional (2026-12-14): an Orbi that had no price wrote "nicht abgefragt" into it.
    opt("price", Spec::Text(40)),
    opt("total", Spec::Text(40)),
    opt("rating", Spec::Num(0.0, 5.0)),
    opt("area", Spec::Text(80)),
    opt("breakfast", Spec::Text(60)),
    opt("cancel", Spec::Text(80)),
    opt("url", Spec::Link),
    opt("lat", Spec::Num(-90.0, 90.0)),
    opt("lon", Spec::Num(-180.0, 180.0)),
    // The large view (2026-12-19). The server fills what OpenStreetMap (`place_details.rs`) and the
    // hotel's own page (`hotel_page.rs`) say, and up to five pictures of that page.
    opt("images", Spec::List(&Spec::Image, 8)),
    opt("about", Spec::Text(400)),
    opt("was", Spec::Text(40)),
    opt("room", Spec::Text(80)),
    opt("stars", Spec::Num(0.0, 5.0)),
    opt("reviews", Spec::Int(0, 10_000_000)),
    opt("address", Spec::Text(160)),
    opt("distance", Spec::Text(80)),
    opt("checkin", Spec::Text(40)),
    opt("checkout", Spec::Text(40)),
    opt("phone", Spec::Text(60)),
    opt("features", Spec::List(&Spec::Text(40), 16)),
    // The hotel's own page; `url` is where the offer was found.
    opt("site", Spec::Link),
    opt("kind", Spec::Text(60)),
    opt("countrycode", Spec::Text(2)),
    opt("osm", Spec::Text(24)),
    opt("opening_hours", Spec::Text(300)),
    opt("cuisine", Spec::Text(120)),
]);

const HOTELS: Spec = Spec::Obj(&[
    req("title", Spec::Text(120)),
    req("nights", Spec::Text(40)),
    opt("guests", Spec::Text(60)),
    req("total", Spec::Int(0, 9999)),
    req("items", Spec::Filled(&HOTEL, super::MAX_ITEMS)),
    opt("view", Spec::View),
]);

const PLACE: Spec = Spec::Obj(&[
    req("name", Spec::Text(120)),
    opt("image", Spec::Image),
    opt("open", Spec::Bool),
    opt("hours", Spec::Text(60)),
    // The large view (2026-12-18). The server fills what `botctl place search` knows
    // (`place_details.rs`) and up to five pictures of the website (`card_images.rs`).
    opt("images", Spec::List(&Spec::Image, 8)),
    opt("about", Spec::Text(400)),
    opt("phone", Spec::Text(60)),
    opt("opening_hours", Spec::Text(300)),
    opt("cuisine", Spec::Text(120)),
    opt("stars", Spec::Num(0.0, 5.0)),
    opt("features", Spec::List(&Spec::Text(40), 16)),
    opt("countrycode", Spec::Text(2)),
    opt("osm", Spec::Text(24)),
    opt("kind", Spec::Text(60)),
    opt("price", Spec::Text(20)),
    req("address", Spec::Text(160)),
    opt("rating", Spec::Num(0.0, 5.0)),
    opt("table", Spec::Bool),
    opt("url", Spec::Link),
    opt("lat", Spec::Num(-90.0, 90.0)),
    opt("lon", Spec::Num(-180.0, 180.0)),
]);

/// `source` names where the places come from ("Google Maps", "OpenStreetMap"); the card's foot shows it.
const PLACES: Spec = Spec::Obj(&[
    req("items", Spec::Filled(&PLACE, super::MAX_ITEMS)),
    // The day the user asked about ("2027-01-02"), set by the server only: the card then says whether a
    // place is open on that day instead of now.
    opt("day", Spec::Text(10)),
    // When the card was shown (milliseconds), set by the server only: the Orbi's `open` goes stale.
    opt("seenAt", Spec::Num(0.0, 1e14)),
    opt("source", Spec::Text(60)),
    opt("view", Spec::View),
]);

const PIN: Spec = Spec::Obj(&[
    req("name", Spec::Text(120)),
    req("lat", Spec::Num(-90.0, 90.0)),
    req("lon", Spec::Num(-180.0, 180.0)),
    opt("note", Spec::Text(160)),
]);

const CENTER: Spec = Spec::Obj(&[
    req("lat", Spec::Num(-90.0, 90.0)),
    req("lon", Spec::Num(-180.0, 180.0)),
]);

/// Pins (at most 20) on a map; without `center` and `zoom` the client fits the pins.
const MAP: Spec = Spec::Obj(&[
    opt("title", Spec::Text(120)),
    opt("center", CENTER),
    opt("zoom", Spec::Int(1, 18)),
    req("items", Spec::Filled(&PIN, 20)),
]);

pub const TYPES: &[TypeSpec] = &[
    TypeSpec {
        name: "flights",
        server_only: false,
        spec: &FLIGHTS,
    },
    TypeSpec {
        name: "hotels",
        server_only: false,
        spec: &HOTELS,
    },
    TypeSpec {
        name: "places",
        server_only: false,
        spec: &PLACES,
    },
    TypeSpec {
        name: "map",
        server_only: false,
        spec: &MAP,
    },
];
#[cfg(test)]
mod tests {
    use super::super::{Producer, validate};
    use serde_json::{Value, json};

    fn pins(n: usize) -> Value {
        Value::Array(
            (0..n)
                .map(|i| json!({"name": format!("Ort {i}"), "lat": 38.71, "lon": -9.13}))
                .collect(),
        )
    }

    #[test]
    fn map_block_validation() {
        let ok = json!({"type": "map", "title": "Alfama", "center": {"lat": 38.7118, "lon": -9.1303}, "zoom": 15, "items": pins(20)});
        assert!(validate(Producer::Orbi, &ok).is_ok());
        let fitted = json!({"type": "map", "items": pins(1)});
        assert!(validate(Producer::Orbi, &fitted).is_ok());
        let bad = [
            json!({"type": "map", "items": pins(21)}),
            json!({"type": "map", "items": []}),
            json!({"type": "map", "zoom": 19, "items": pins(1)}),
            json!({"type": "map", "zoom": 0, "items": pins(1)}),
            json!({"type": "map", "center": {"lat": 91, "lon": 0}, "items": pins(1)}),
            json!({"type": "map", "center": {"lat": 0, "lon": 181}, "items": pins(1)}),
            json!({"type": "map", "center": {"lat": 0}, "items": pins(1)}),
            json!({"type": "map", "items": [{"name": "A", "lat": -90.5, "lon": 0}]}),
            json!({"type": "map", "items": [{"name": "A", "lat": 0, "lon": 200}]}),
            // No pictures on a map card: the map itself is the app's own.
            json!({"type": "map", "items": [{"name": "A", "lat": 0, "lon": 0, "image": "attachment:x"}]}),
            json!({"type": "map", "tiles": "https://tile.example/1/1/1", "items": pins(1)}),
        ];
        for card in bad {
            assert_eq!(
                validate(Producer::Orbi, &card).unwrap_err().code,
                "card_invalid",
                "{card}"
            );
        }
    }

    #[test]
    fn half_of_a_round_trip_is_refused() {
        let card = |price: &str, total: &str, legs: usize| {
            let row = json!({"airline": "TAP", "code": "TP", "dep": "06:05", "arr": "08:30", "dur": "3 h 25 min", "price": price});
            let leg =
                json!({"route": "München → Lissabon", "date": "Fr., 15. Jan.", "rows": [row]});
            json!({"type": "flights", "pax": "2 Erwachsene", "cls": "Economy", "total": total, "legs": vec![leg; legs]})
        };
        // Real answers of an Orbi, 2026-12-20.
        for (price, total) in [
            ("524 € (hin + zurück)", "524 € (hin + zurück)"),
            ("262 €", "ab 209 € hin und zurück"),
            ("249 €, Hin- & Rückflug", "249 €"),
            ("$249 round trip", "$249"),
            ("$249 return", "$249"),
            ("524 € inkl. Rückflug", "524 €"),
            ("524 € (beide Strecken)", "524 €"),
            ("524 € hin+zurück, nicht rückerstattbar", "524 €"),
        ] {
            let refused = validate(Producer::Orbi, &card(price, total, 1)).unwrap_err();
            assert_eq!(refused.code, "card_invalid", "{price}");
            assert!(refused.message.contains("Rückflug"), "{}", refused.message);
            assert!(validate(Producer::Orbi, &card(price, total, 2)).is_ok());
        }
        // One way alone stays one way.
        for price in [
            "131 €",
            "131 € (nur Hinflug, ohne Rückflug)",
            "131 € (Hinflug, nicht rückerstattbar)",
            "$131 one way, no return",
            "$131 (non-returnable)",
        ] {
            let shown = validate(Producer::Orbi, &card(price, price, 1));
            assert!(shown.is_ok(), "{price}: {:?}", shown.err());
        }
    }

    #[test]
    fn hotels_and_places_may_carry_coordinates() {
        let hotel = json!({"type": "hotels", "title": "Lissabon", "nights": "7 Nächte", "total": 1, "items": [
            {"name": "Casa", "image": "attachment:a", "price": "54 €", "lat": 38.71, "lon": -9.13}]});
        assert!(validate(Producer::Orbi, &hotel).is_ok());
        let place = json!({"type": "places", "items": [
            {"name": "Taberna", "image": "attachment:a", "open": true, "address": "Rua 1", "lat": 38.71, "lon": -9.13}]});
        assert!(validate(Producer::Orbi, &place).is_ok());
        let wrong = json!({"type": "places", "items": [
            {"name": "Taberna", "image": "attachment:a", "open": true, "address": "Rua 1", "lat": 138.71, "lon": -9.13}]});
        assert!(validate(Producer::Orbi, &wrong).is_err());
    }

    #[test]
    fn a_hotel_carries_everything_its_page_shows() {
        let full = json!({"type": "hotels", "title": "Lissabon · 15.–22. Jan.", "nights": "7 Nächte", "guests": "2 Erwachsene", "total": 1, "items": [{
            "name": "Casa", "images": ["attachment:a", "attachment:b"], "about": "Klein.", "was": "80 €", "room": "Doppelzimmer",
            "stars": 4, "reviews": 1240, "address": "Rua 1", "distance": "300 m", "checkin": "ab 15:00", "checkout": "bis 11:00",
            "phone": "+351 1", "features": ["wifi", "Blick auf den Tejo"], "site": "https://casa.example/", "kind": "Hotel",
            "countrycode": "PT", "osm": "N1", "url": "https://www.booking.com/x"}]});
        assert!(validate(Producer::Orbi, &full).is_ok());
        for (key, bad) in [
            ("stars", json!(6)),
            ("reviews", json!("viele")),
            ("site", json!("http://casa.example/")),
            ("images", json!(["https://casa.example/a.jpg"])),
        ] {
            let mut card = full.clone();
            card["items"][0][key] = bad;
            assert!(validate(Producer::Orbi, &card).is_err(), "{key}");
        }
    }

    #[test]
    fn places_may_name_their_source() {
        let item =
            json!({"name": "Breuninger", "kind": "Shopping", "address": "Sendlinger Str. 3"});
        let named = json!({"type": "places", "source": "Google Maps", "items": [item.clone()]});
        assert!(validate(Producer::Orbi, &named).is_ok());
        // An older card without a source still passes.
        let plain = json!({"type": "places", "items": [item.clone()]});
        assert!(validate(Producer::Orbi, &plain).is_ok());
        let long = json!({"type": "places", "source": "x".repeat(61), "items": [item]});
        assert_eq!(
            validate(Producer::Orbi, &long).unwrap_err().code,
            "card_invalid"
        );
    }
}
