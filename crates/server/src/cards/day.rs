//! Everyday blocks: weather, table booking, data table (`grid`) and the calendar.

use super::{CardError, MAX_ITEMS, Spec, TypeSpec, opt, req};
use chrono::NaiveDate;
use serde_json::{Map, Value, json};

/// The weather glyphs `core/blocks-day.js` draws.
const WEATHER_ICONS: &[&str] = &["sun", "moon", "cloud", "rain", "snow", "part"];

const HOUR: Spec = Spec::Tuple(&[
    Spec::Text(12),
    Spec::Choice(WEATHER_ICONS),
    Spec::Num(-90.0, 70.0),
]);

const DAY: Spec = Spec::Obj(&[
    req("day", Spec::Text(20)),
    req("icon", Spec::Choice(WEATHER_ICONS)),
    opt("pct", Spec::Int(0, 100)),
    req("lo", Spec::Num(-90.0, 70.0)),
    req("hi", Spec::Num(-90.0, 70.0)),
]);

const WEATHER: Spec = Spec::Obj(&[
    req("city", Spec::Text(80)),
    req("icon", Spec::Choice(WEATHER_ICONS)),
    req("temp", Spec::Num(-90.0, 70.0)),
    req("cond", Spec::Text(60)),
    opt("feels", Spec::Num(-90.0, 70.0)),
    req("hi", Spec::Num(-90.0, 70.0)),
    req("lo", Spec::Num(-90.0, 70.0)),
    opt("wind", Spec::Text(30)),
    opt("humid", Spec::Text(30)),
    opt("at", Spec::Text(20)),
    opt("source", Spec::Text(60)),
    req("hours", Spec::List(&HOUR, 24)),
    req("days", Spec::List(&DAY, 14)),
    opt("focus", Spec::Int(0, 13)),
]);

const TABLE: Spec = Spec::Obj(&[
    req("place", Spec::Text(120)),
    req("people", Spec::Int(1, 99)),
    req("when", Spec::Text(80)),
    opt("hint", Spec::Text(80)),
    opt("note", Spec::Text(160)),
]);

const GRID_ROW: Spec = Spec::List(&Spec::Text(120), 8);

const GRID: Spec = Spec::Obj(&[
    req("columns", Spec::Filled(&Spec::Text(60), 8)),
    req("rows", Spec::Filled(&GRID_ROW, 60)),
]);

const EVENT: Spec = Spec::Obj(&[
    req("date", Spec::Text(10)),
    opt("until", Spec::Text(10)),
    opt("from", Spec::Text(20)),
    opt("to", Spec::Text(20)),
    req("title", Spec::Text(160)),
    opt("where", Spec::Text(120)),
    opt("color", Spec::Color),
]);

/// Every appointment names its own date, so one card holds any number of days (the client pages it by week or month).
const CALENDAR: Spec = Spec::Obj(&[
    opt("title", Spec::Text(60)),
    opt("free", Spec::Text(80)),
    req("items", Spec::Filled(&EVENT, MAX_ITEMS)),
]);

const ONE_CARD: &str = "Alle Termine kommen in eine einzige Karte, jeder mit seinem eigenen Datum: \
{\"type\":\"calendar\",\"items\":[{\"date\":\"2026-12-18\",\"from\":\"08:00\",\"to\":\"09:30\",\"title\":\"…\"}]}. \
`day` und `sub` gibt es nicht mehr, ganztägige Termine haben kein `from`";

/// The card before one card held all days: a `day` as text, or an appointment without its date.
pub fn is_day_card(body: &Map<String, Value>) -> Option<CardError> {
    let undated = body
        .get("items")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item["date"].is_null()));
    (undated || body.contains_key("day") || body.contains_key("sub"))
        .then(|| CardError::invalid("calendar", format!("passt so nicht. {ONE_CARD}")))
}

/// Dates that exist and times as "HH:MM", so the client can sort and page them. A word for "all day" is no time and goes.
pub fn tidy(card: &mut Map<String, Value>) -> Result<(), CardError> {
    let items = card.get_mut("items").and_then(Value::as_array_mut);
    for (i, item) in items.into_iter().flatten().enumerate() {
        let Some(item) = item.as_object_mut() else {
            continue;
        };
        let path = |key: &str| format!("calendar.items[{i}].{key}");
        let text = |item: &Map<String, Value>, key: &str| {
            let value = item.get(key).and_then(Value::as_str).unwrap_or_default();
            value.trim().to_string()
        };
        let day = |key: &str, value: &str| {
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .filter(|date| date.to_string() == value)
                .ok_or_else(|| {
                    CardError::invalid(&path(key), "muss ein echtes Datum wie 2026-12-18 sein")
                })
        };
        let date = day("date", &text(item, "date"))?;
        item.insert("date".into(), json!(date.to_string()));
        let until = text(item, "until");
        let last = if until.is_empty() {
            date
        } else {
            day("until", &until)?
        };
        if last < date {
            return Err(CardError::invalid(&path("until"), "liegt vor `date`"));
        }
        if last == date {
            item.remove("until");
        } else {
            item.insert("until".into(), json!(last.to_string()));
        }
        for key in ["from", "to"] {
            let value = text(item, key);
            if value.is_empty() || is_all_day(&value) {
                item.remove(key);
                continue;
            }
            let clock = clock(&value).ok_or_else(|| {
                CardError::invalid(
                    &path(key),
                    "muss eine Uhrzeit wie 08:00 sein; ganztägig heißt: Feld weglassen",
                )
            })?;
            item.insert(key.into(), json!(clock));
        }
        if !item.contains_key("from") {
            item.remove("to");
        }
    }
    Ok(())
}

/// The calendars of one show as one card in the place of the first (unless together they are too many): a card per day is
/// never what the user should see, and a fix (`replace`) must replace all of them. The client does the same for older messages.
pub fn join(cards: &mut Vec<Value>) {
    let items = |card: &Value| card["items"].as_array().map_or(0, Vec::len);
    let calendars = || cards.iter().filter(|card| card["type"] == "calendar");
    if calendars().map(items).sum::<usize>() > MAX_ITEMS {
        return;
    }
    let mut joined: Option<usize> = None;
    for mut card in std::mem::take(cards) {
        let first = joined.filter(|_| card["type"] == "calendar");
        let Some(first) = first else {
            if card["type"] == "calendar" {
                joined = Some(cards.len());
            }
            cards.push(card);
            continue;
        };
        let first = &mut cards[first];
        if let (Some(all), Some(more)) =
            (first["items"].as_array_mut(), card["items"].as_array_mut())
        {
            all.append(more);
        }
        let texts: Vec<&str> = [&*first, &card]
            .iter()
            .filter_map(|card| card["afterText"].as_str())
            .filter(|text| !text.is_empty())
            .collect();
        let after = texts.join("\n\n");
        let same_title = first["title"] == card["title"];
        if let Some(fields) = first.as_object_mut() {
            // What holds for one day or one part says nothing about the whole.
            fields.remove("free");
            if !same_title {
                fields.remove("title");
            }
            if !after.is_empty() {
                fields.insert("afterText".into(), json!(after));
            }
        }
    }
}

fn is_all_day(text: &str) -> bool {
    let plain: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    matches!(
        plain.as_str(),
        "ganztägig" | "ganztaegig" | "ganztags" | "ganzertag" | "allday"
    )
}

/// "8:00", "08.00" and "8 Uhr" as "08:00"; `None` for anything that is no time of a day (24:00 is its end).
fn clock(text: &str) -> Option<String> {
    let text = text.trim_end_matches("Uhr").trim();
    let (hour, minute) = text.split_once([':', '.']).unwrap_or((text, "00"));
    let digits = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(hour) || !digits(minute) || minute.len() != 2 {
        return None;
    }
    let (hour, minute): (u8, u8) = (hour.parse().ok()?, minute.parse().ok()?);
    ((hour < 24 && minute < 60) || (hour == 24 && minute == 0))
        .then(|| format!("{hour:02}:{minute:02}"))
}

pub const TYPES: &[TypeSpec] = &[
    TypeSpec {
        name: "weather",
        server_only: false,
        spec: &WEATHER,
    },
    TypeSpec {
        name: "table",
        server_only: false,
        spec: &TABLE,
    },
    TypeSpec {
        name: "grid",
        server_only: false,
        spec: &GRID,
    },
    TypeSpec {
        name: "calendar",
        server_only: false,
        spec: &CALENDAR,
    },
];

#[cfg(test)]
mod tests {
    use crate::cards::{Producer, validate};
    use serde_json::{Value, json};

    fn shown(items: Value) -> Result<Value, String> {
        validate(
            Producer::Orbi,
            &json!({ "type": "calendar", "items": items }),
        )
        .map(|card| card["items"].clone())
        .map_err(|error| error.message)
    }

    #[test]
    fn one_card_holds_many_days() {
        let items = shown(json!([
            { "date": "2026-12-18", "from": "ganztags", "title": "Chorprobe", "color": "#ab74e0" },
            { "date": "2026-12-08", "from": "8:00", "to": "09.30", "title": "Werkstatt" },
            { "date": "2026-12-24", "until": "2027-01-06", "title": "Ferien" },
        ]))
        .unwrap();
        assert_eq!(
            items,
            json!([
                { "date": "2026-12-18", "title": "Chorprobe", "color": "#ab74e0" },
                { "date": "2026-12-08", "from": "08:00", "to": "09:30", "title": "Werkstatt" },
                { "date": "2026-12-24", "until": "2027-01-06", "title": "Ferien" },
            ])
        );
    }

    #[test]
    fn a_card_per_day_is_refused_and_says_how_it_goes() {
        for card in [
            json!({ "type": "calendar", "day": "Fr., 18. Dez.", "items": [{ "from": "08:00", "title": "Mathe" }] }),
            json!({ "type": "calendar", "day": "Morgen", "items": [{ "date": "2026-12-18", "title": "Mathe" }] }),
            json!({ "type": "calendar", "items": [{ "title": "Mathe" }] }),
        ] {
            let error = validate(Producer::Orbi, &card).unwrap_err();
            assert!(
                error.message.contains("eine einzige Karte"),
                "{}",
                error.message
            );
        }
    }

    #[test]
    fn dates_and_times_must_be_real() {
        for (item, field) in [
            (json!({ "date": "2026-02-30", "title": "A" }), "date"),
            (json!({ "date": "18.12.2026", "title": "A" }), "date"),
            (json!({ "date": "26-12-18", "title": "A" }), "date"),
            (
                json!({ "date": "2026-12-18", "until": "2026-12-17", "title": "A" }),
                "until",
            ),
            (
                json!({ "date": "2026-12-18", "from": "25:00", "title": "A" }),
                "from",
            ),
            (
                json!({ "date": "2026-12-18", "from": "früh", "title": "A" }),
                "from",
            ),
            (
                json!({ "date": "2026-12-18", "from": "08:00", "to": "9:5", "title": "A" }),
                "to",
            ),
        ] {
            let error = shown(json!([item])).unwrap_err();
            assert!(error.contains(&format!("items[0].{field} ")), "{error}");
        }
        assert!(shown(json!([])).unwrap_err().contains("ist leer"));
    }

    #[test]
    fn the_calendars_of_one_show_are_one_card_and_a_fix_replaces_them_all() {
        let day = |title: &str| {
            let card = json!({ "type": "calendar", "free": "Frei", "items": [{ "date": "2026-12-18", "title": title }] });
            validate(Producer::Orbi, &card).unwrap()
        };
        let titles = |card: &Value| {
            let items = card["items"].as_array().unwrap();
            items
                .iter()
                .map(|e| e["title"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        let map = json!({ "kind": "block", "type": "map", "rev": 1 });
        let mut list = vec![day("A"), map.clone(), day("B")];
        list[2]["afterText"] = json!("Viel Erfolg");
        super::join(&mut list);
        assert_eq!(list.len(), 2);
        assert_eq!(titles(&list[0]), ["A", "B"]);
        assert_eq!(list[0]["afterText"], "Viel Erfolg");
        assert!(list[0].get("free").is_none());
        assert_eq!(list[1], map);

        // Three shows, then one fix: nothing old may stay beside it.
        let mut stored: Option<Value> = None;
        for card in [day("A"), map, day("B"), day("C")] {
            stored = crate::cards::add_to(stored.as_ref(), card, false);
        }
        let rev = stored.as_ref().unwrap()["rev"].as_i64();
        let fixed = crate::cards::add_to(stored.as_ref(), day("D"), true).unwrap();
        assert!(fixed["rev"].as_i64() > rev);
        let cards = fixed["cards"].as_array().unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(titles(&cards[0]), ["D"]);
        assert_eq!(cards[1]["type"], "map");
    }

    #[test]
    fn times_are_written_one_way() {
        for (given, kept) in [
            ("8 Uhr", json!("08:00")),
            ("8.15 Uhr", json!("08:15")),
            ("Ganztägig", Value::Null),
            ("all day", Value::Null),
            ("", Value::Null),
        ] {
            let items = shown(
                json!([{ "date": "2026-12-18", "from": given, "to": "24:00", "title": "A" }]),
            )
            .unwrap();
            assert_eq!(items[0]["from"], kept, "{given}");
            assert_eq!(items[0]["to"].is_null(), kept.is_null(), "{given}");
        }
    }
}
