//! Block cards of step 7 (ADR 29): what an Orbi may show in the chat besides text, as data.
//! `validate` turns a file of the Orbi (or a card the server builds itself) into the stored
//! envelope `{kind:"block", v:1, type, rev, ...}` or says exactly what is wrong. The client draws
//! it (`assets/core/blocks.js`); nothing here is HTML. Per-type shapes live in `shop`, `travel`
//! and `day`, so each track owns its file.
//!
//! Rules (build plan §2, raised for many results on 2026-12-10): at most 128 KB, depth 6, 200
//! items per list (each type sets its own smaller cap where a long list makes no sense), strings
//! up to 500 characters, finite numbers, fixed enums, pictures only as `attachment:<id>`, links
//! only `https:`. Unknown fields are refused, so a typo is told to the
//! Orbi, not dropped.
//!
//! One message carries any number of cards (`stack`): one card is stored as itself, two or more
//! as `{kind:"stack", v:1, rev, cards:[card, …]}` in the same `card` column, so old messages and
//! single-card answers stay as they were.

pub mod day;
pub mod shop;
pub mod travel;

use serde_json::{Map, Value, json};

/// The stored version of the envelope. The client shows "Karte nicht darstellbar" for any other.
pub const VERSION: i64 = 1;
/// Largest card, serialised: a technical cap against abuse, not a limit on useful results.
pub const MAX_BYTES: usize = 128 * 1024;
/// Deepest nesting of arrays and objects, the card itself counted as 1.
pub const MAX_DEPTH: usize = 6;
/// The most entries of any list: the cap of the result lists (products, hotels, places).
pub const MAX_ITEMS: usize = 200;
/// The most cards one message carries; a further card starts a new bubble.
pub const MAX_CARDS: usize = 20;
/// Largest stack of cards on one message, serialised; a further card starts a new bubble.
pub const MAX_STACK_BYTES: usize = 512 * 1024;
/// The longest string of any field.
pub const MAX_TEXT: usize = 500;

/// Who builds the card: an Orbi through `botctl show`, or the server itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Producer {
    Orbi,
    /// Built by the server itself (cart, order).
    Server,
}

/// A refused card: the stable `code` and a German sentence the Orbi reads and passes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardError {
    pub code: &'static str,
    pub message: String,
}

impl CardError {
    fn invalid(path: &str, what: impl std::fmt::Display) -> Self {
        Self {
            code: "card_invalid",
            message: format!("Karte nicht gezeigt: {path} {what}."),
        }
    }
}

/// The shape of one value.
pub enum Spec {
    /// A string of at most this many characters.
    Text(usize),
    /// A finite number in a range.
    Num(f64, f64),
    /// A whole number in a range.
    Int(i64, i64),
    Bool,
    /// `#rrggbb`.
    Color,
    /// One of a fixed set of words.
    Choice(&'static [&'static str]),
    /// `attachment:<id>`.
    Image,
    /// An `https:` link.
    Link,
    /// A list of at most this many entries, each of one shape.
    List(&'static Spec, usize),
    /// Like `List`, but with at least one entry: a card without rows says nothing.
    Filled(&'static Spec, usize),
    /// A list of exactly these shapes, in order.
    Tuple(&'static [Spec]),
    /// An object with these fields; every other key is refused.
    Obj(&'static [Field]),
    /// Names to short texts: (most entries, longest value).
    Map(usize, usize),
    /// The card's start state on the client (flight step, tab, picked and open row). A card never opens a dialog by itself.
    View,
}

/// One field of an object: name, shape, required.
pub struct Field(pub &'static str, pub Spec, pub bool);

pub(crate) const fn req(key: &'static str, spec: Spec) -> Field {
    Field(key, spec, true)
}
pub(crate) const fn opt(key: &'static str, spec: Spec) -> Field {
    Field(key, spec, false)
}

/// One block type: its name and its shape.
pub struct TypeSpec {
    pub name: &'static str,
    /// Only the server may build it (`403 card_kind_reserved` from `/show`).
    pub server_only: bool,
    pub spec: &'static Spec,
}

/// Icons a status line may name: the ones `core/icons.js` has.
pub const LINE_ICONS: &[&str] = &[
    "clock", "calendar", "spark", "bookmark", "check", "cart", "store", "plane", "pin", "mail",
    "bell", "star", "alert", "info", "key", "send", "globe", "shield",
];

const LINE: Spec = Spec::Obj(&[
    req("icon", Spec::Choice(LINE_ICONS)),
    req("title", Spec::Text(80)),
    req("text", Spec::Text(MAX_TEXT)),
]);

const VIEW_STEPS: Spec = Spec::Obj(&[opt("0", Spec::Int(-1, 99)), opt("1", Spec::Int(-1, 99))]);
const VIEW: Spec = Spec::Obj(&[
    opt("step", Spec::Int(0, 1)),
    opt("tab", Spec::Int(0, 99)),
    opt("pick", VIEW_STEPS),
    opt("open", VIEW_STEPS),
]);

fn types() -> impl Iterator<Item = &'static TypeSpec> {
    shop::TYPES
        .iter()
        .chain(travel::TYPES.iter())
        .chain(day::TYPES.iter())
}

fn orbi_types() -> String {
    types()
        .filter(|t| !t.server_only)
        .map(|t| t.name)
        .chain(["line"])
        .collect::<Vec<_>>()
        .join(", ")
}

fn depth(value: &Value) -> usize {
    match value {
        Value::Array(list) => 1 + list.iter().map(depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

fn is_image(text: &str) -> bool {
    text.strip_prefix("attachment:").is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 200
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    })
}

pub(crate) fn is_link(text: &str) -> bool {
    text.len() <= MAX_TEXT
        && text.len() > "https://".len()
        && text.starts_with("https://")
        && !text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>'))
}

fn is_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "fehlt oder ist null",
        Value::Bool(_) => "ist ein Ja/Nein",
        Value::Number(_) => "ist eine Zahl",
        Value::String(_) => "ist ein Text",
        Value::Array(_) => "ist eine Liste",
        Value::Object(_) => "ist ein Objekt",
    }
}

fn check(spec: &Spec, value: &Value, path: &str) -> Result<Value, CardError> {
    let wrong = |expected: &str| {
        CardError::invalid(path, format!("muss {expected} sein, {}", kind_of(value)))
    };
    match spec {
        Spec::Text(max) => {
            let Value::String(text) = value else {
                return Err(wrong("ein Text"));
            };
            let most = (*max).min(MAX_TEXT);
            if text.chars().count() > most {
                return Err(CardError::invalid(
                    path,
                    format!("ist länger als {most} Zeichen"),
                ));
            }
            Ok(value.clone())
        }
        Spec::Num(low, high) => match value.as_f64().filter(|n| n.is_finite()) {
            Some(n) if (*low..=*high).contains(&n) => Ok(value.clone()),
            Some(_) => Err(CardError::invalid(
                path,
                format!("muss zwischen {low} und {high} liegen"),
            )),
            None => Err(wrong("eine Zahl")),
        },
        Spec::Int(low, high) => match value.as_i64() {
            Some(n) if (*low..=*high).contains(&n) => Ok(value.clone()),
            Some(_) => Err(CardError::invalid(
                path,
                format!("muss zwischen {low} und {high} liegen"),
            )),
            None => Err(wrong("eine ganze Zahl")),
        },
        Spec::Bool => value
            .is_boolean()
            .then(|| value.clone())
            .ok_or_else(|| wrong("true oder false")),
        Spec::Color => match value.as_str() {
            Some(text) if is_color(text) => Ok(value.clone()),
            _ => Err(wrong("eine Farbe wie #d6001c")),
        },
        Spec::Choice(words) => match value.as_str() {
            Some(text) if words.contains(&text) => Ok(value.clone()),
            _ => Err(CardError::invalid(
                path,
                format!("muss eines von {} sein", words.join(", ")),
            )),
        },
        Spec::Image => match value.as_str() {
            Some(text) if is_image(text) => Ok(value.clone()),
            _ => Err(CardError {
                code: "card_image_not_attachment",
                message: format!(
                    "Karte nicht gezeigt: {path} muss ein https-Link zum Bild, `file:PFAD` einer Datei (botctl lädt sie hoch) oder `attachment:<id>` einer eigenen Datei sein."
                ),
            }),
        },
        Spec::Link => match value.as_str() {
            Some(text) if is_link(text) => Ok(value.clone()),
            _ => Err(wrong("ein https-Link")),
        },
        Spec::List(each, most) | Spec::Filled(each, most) => {
            let Value::Array(list) = value else {
                return Err(wrong("eine Liste"));
            };
            if list.is_empty() && matches!(spec, Spec::Filled(..)) {
                return Err(CardError::invalid(path, "ist leer"));
            }
            let most = (*most).min(MAX_ITEMS);
            if list.len() > most {
                return Err(CardError::invalid(
                    path,
                    format!("hat mehr als {most} Einträge"),
                ));
            }
            list.iter()
                .enumerate()
                .map(|(i, item)| check(each, item, &format!("{path}[{i}]")))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        Spec::Tuple(shapes) => {
            let Value::Array(list) = value else {
                return Err(wrong("eine Liste"));
            };
            if list.len() != shapes.len() {
                return Err(CardError::invalid(
                    path,
                    format!("muss genau {} Einträge haben", shapes.len()),
                ));
            }
            shapes
                .iter()
                .zip(list)
                .enumerate()
                .map(|(i, (shape, item))| check(shape, item, &format!("{path}[{i}]")))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        Spec::Obj(fields) => {
            let Value::Object(map) = value else {
                return Err(wrong("ein Objekt"));
            };
            let mut out = Map::new();
            for Field(key, shape, required) in *fields {
                match map.get(*key).filter(|v| !v.is_null()) {
                    Some(inner) => {
                        out.insert(
                            (*key).into(),
                            check(shape, inner, &format!("{path}.{key}"))?,
                        );
                    }
                    None if *required => {
                        return Err(CardError::invalid(&format!("{path}.{key}"), "fehlt"));
                    }
                    None => {}
                }
            }
            if let Some(extra) = map
                .keys()
                .find(|k| !fields.iter().any(|f| f.0 == k.as_str()))
            {
                return Err(CardError::invalid(
                    &format!("{path}.{extra}"),
                    "gibt es bei dieser Karte nicht",
                ));
            }
            Ok(Value::Object(out))
        }
        Spec::Map(most, longest) => {
            let Value::Object(map) = value else {
                return Err(wrong("ein Objekt aus Text zu Text"));
            };
            if map.len() > (*most).min(MAX_ITEMS) {
                return Err(CardError::invalid(path, "hat zu viele Einträge"));
            }
            let mut out = Map::new();
            for (key, inner) in map {
                if key.chars().count() > 60 {
                    return Err(CardError::invalid(path, "hat einen zu langen Namen"));
                }
                out.insert(
                    key.clone(),
                    check(&Spec::Text(*longest), inner, &format!("{path}.{key}"))?,
                );
            }
            Ok(Value::Object(out))
        }
        Spec::View => check(&VIEW, value, path),
    }
}

/// Checks `value` as a card of `producer`. The result is the card to store: only the known
/// fields, with `kind`, `v`, `type` and `rev` 1 added. A status line (`type:"line"`) becomes
/// `{kind:"line", icon, title, text}`.
pub fn validate(producer: Producer, value: &Value) -> Result<Value, CardError> {
    let Value::Object(map) = value else {
        return Err(CardError::invalid("Die Karte", "muss ein Objekt sein"));
    };
    if serde_json::to_string(value).map_or(usize::MAX, |s| s.len()) > MAX_BYTES {
        return Err(CardError::invalid(
            "Die Karte",
            format!("ist größer als {} KB", MAX_BYTES / 1024),
        ));
    }
    if depth(value) > MAX_DEPTH {
        return Err(CardError::invalid(
            "Die Karte",
            format!("ist mehr als {MAX_DEPTH} Ebenen tief"),
        ));
    }
    match map.get("kind").and_then(Value::as_str) {
        None | Some("block" | "line") => {}
        Some(other) => {
            return Err(CardError::invalid(
                "kind",
                format!("darf nur block oder line sein, nicht {other}"),
            ));
        }
    }
    if map.get("v").is_some_and(|v| v.as_i64() != Some(VERSION)) {
        return Err(CardError::invalid("v", format!("muss {VERSION} sein")));
    }
    let Some(name) = map.get("type").and_then(Value::as_str) else {
        return Err(CardError::invalid("type", "fehlt"));
    };
    let body: Map<String, Value> = map
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "kind" | "v" | "type" | "rev"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if name == "line" {
        let Value::Object(fields) = check(&LINE, &Value::Object(body), "line")? else {
            unreachable!("an object spec gives an object")
        };
        let mut card = Map::new();
        card.insert("kind".into(), json!("line"));
        card.extend(fields);
        return Ok(Value::Object(card));
    }
    let Some(kind) = types().find(|t| t.name == name) else {
        return Err(CardError::invalid(
            "type",
            format!("{name} gibt es nicht; erlaubt sind {}", orbi_types()),
        ));
    };
    if kind.server_only && producer == Producer::Orbi {
        return Err(CardError {
            code: "card_kind_reserved",
            message: format!("Karte nicht gezeigt: {name} baut nur der Server selbst."),
        });
    }
    if name == "calendar"
        && let Some(error) = day::is_day_card(&body)
    {
        return Err(error);
    }
    let Value::Object(mut fields) = check(kind.spec, &Value::Object(body), name)? else {
        unreachable!("an object spec gives an object")
    };
    if name == "calendar" {
        day::tidy(&mut fields)?;
    }
    if name == "flights" && producer == Producer::Orbi && travel::lacks_return(&fields) {
        return Err(CardError::invalid("flights.legs", travel::NO_RETURN));
    }
    let mut card = Map::new();
    card.insert("kind".into(), json!("block"));
    card.insert("v".into(), json!(VERSION));
    card.insert("type".into(), json!(name));
    card.insert("rev".into(), json!(1));
    card.extend(fields);
    Ok(Value::Object(card))
}

/// The block cards a stored message card holds, in order: the card itself, the cards of a
/// `stack`, or none (no card, or a card of another kind such as a question).
pub fn blocks_of(card: Option<&Value>) -> Vec<&Value> {
    match card {
        Some(c) if c["kind"] == "block" => vec![c],
        Some(c) if c["kind"] == "stack" => c["cards"]
            .as_array()
            .map(|list| list.iter().collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Whether a message holds a card only the server builds (cart, order). Such a card has its
/// message to itself: the code that draws it replaces the whole message card.
pub fn holds_server_card(card: Option<&Value>) -> bool {
    blocks_of(card)
        .iter()
        .any(|block| types().any(|t| t.server_only && block["type"] == t.name))
}

/// Whether a message with this card can take a further block card: no card yet, a block card or
/// a stack. Other kinds (question, handoff, pay card …) are never mixed with block cards.
pub fn takes_blocks(card: Option<&Value>) -> bool {
    card.is_none_or(|c| c["kind"] == "block" || c["kind"] == "stack")
}

/// The card of a message after `new` (a validated block card) is added to it. Without `replace`
/// the card goes after the others; with it, it takes the place of the last card of the same
/// `type` (appended when there is none), with a `rev` above that card's, so the client starts
/// its view over (and keeps its `afterText`, the text under it, when `new` has none; an empty
/// `afterText` of `new` removes it). One card stays a plain block card; two or more are a `stack`. The `rev` on
/// the top is always above the old one, so the client (which keeps the higher `rev`) shows it.
/// `None` when the message is full ([`MAX_CARDS`], [`MAX_STACK_BYTES`]): the caller starts a new
/// bubble.
pub fn add_to(old: Option<&Value>, mut new: Value, replace: bool) -> Option<Value> {
    let mut list: Vec<Value> = blocks_of(old).into_iter().cloned().collect();
    // An empty text under the card says "no text": it is never stored, and a fix drops the old one.
    let cleared = new["afterText"].as_str().is_some_and(str::is_empty);
    if cleared && let Some(fields) = new.as_object_mut() {
        fields.remove("afterText");
    }
    // The user sees all calendars of a message as one card, so a fix takes the place of all of them.
    if replace
        && new["type"] == "calendar"
        && let Some(first) = list.iter().position(|c| c["type"] == "calendar")
    {
        let shown = list
            .iter()
            .filter(|c| c["type"] == "calendar")
            .filter_map(|c| c["rev"].as_i64())
            .sum::<i64>();
        list[first]["rev"] = json!(shown);
        let mut i = 0;
        list.retain(|c| {
            i += 1;
            c["type"] != "calendar" || i - 1 == first
        });
    }
    let same = replace
        .then(|| list.iter().rposition(|c| c["type"] == new["type"]))
        .flatten();
    match same {
        Some(i) => {
            new["rev"] = json!(list[i]["rev"].as_i64().unwrap_or(0).max(0) + 1);
            // A fixed card keeps the text under it unless the fix brings its own.
            if !cleared
                && new.get("afterText").is_none()
                && let Some(after) = list[i].get("afterText")
            {
                new["afterText"] = after.clone();
            }
            list[i] = new;
        }
        None => {
            new["rev"] = json!(1);
            list.push(new);
        }
    }
    let top = old
        .and_then(|c| c["rev"].as_i64())
        .map_or(1, |r| r + 1)
        .max(1);
    if list.len() == 1 {
        let mut card = list.pop().expect("one card");
        card["rev"] = json!(top.max(card["rev"].as_i64().unwrap_or(1)));
        return Some(card);
    }
    let stack = json!({ "kind": "stack", "v": VERSION, "rev": top, "cards": list });
    let fits = list_fits(&stack);
    fits.then_some(stack)
}

fn list_fits(stack: &Value) -> bool {
    stack["cards"].as_array().map_or(0, Vec::len) <= MAX_CARDS
        && serde_json::to_string(stack).map_or(usize::MAX, |s| s.len()) <= MAX_STACK_BYTES
}

/// Every `attachment:<id>` a card names: the caller checks they are its own files.
pub fn attachment_ids(card: &Value) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => {
                if let Some(id) = text.strip_prefix("attachment:") {
                    out.push(id.to_string());
                }
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, out)),
            Value::Object(map) => map.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(card, &mut out);
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product() -> Value {
        json!({ "type": "products", "items": [{
            "name": "Gel-Nimbus 26", "shop": "Otto", "color": "#d6001c", "price": "109,95 €",
            "image": "attachment:abc-1", "note": "Fällt normal aus."
        }] })
    }

    #[test]
    fn a_good_card_gets_the_envelope() {
        let card = validate(Producer::Orbi, &product()).unwrap();
        assert_eq!(card["kind"], "block");
        assert_eq!(card["v"], 1);
        assert_eq!(card["type"], "products");
        assert_eq!(card["rev"], 1);
        assert_eq!(attachment_ids(&card), ["abc-1"]);
    }

    #[test]
    fn a_status_line_has_its_own_kind() {
        let line = json!({ "type": "line", "icon": "clock", "title": "Routine erstellt", "text": "Schul-Mails" });
        let card = validate(Producer::Orbi, &line).unwrap();
        assert_eq!(
            card,
            json!({ "kind": "line", "icon": "clock", "title": "Routine erstellt", "text": "Schul-Mails" })
        );
        let bad = json!({ "type": "line", "icon": "nope", "title": "x", "text": "y" });
        assert_eq!(
            validate(Producer::Orbi, &bad).unwrap_err().code,
            "card_invalid"
        );
    }

    #[test]
    fn unknown_fields_types_and_versions_are_refused() {
        let mut extra = product();
        extra["items"][0]["onclick"] = json!("x");
        assert_eq!(
            validate(Producer::Orbi, &extra).unwrap_err().code,
            "card_invalid"
        );
        let unknown = json!({ "type": "carousel" });
        assert!(
            validate(Producer::Orbi, &unknown)
                .unwrap_err()
                .message
                .contains("erlaubt sind")
        );
        let mut old = product();
        old["v"] = json!(2);
        assert_eq!(
            validate(Producer::Orbi, &old).unwrap_err().code,
            "card_invalid"
        );
        assert_eq!(
            validate(Producer::Orbi, &json!([1])).unwrap_err().code,
            "card_invalid"
        );
    }

    #[test]
    fn a_required_list_may_not_be_empty() {
        for card in [
            json!({"type": "products", "items": []}),
            json!({"type": "places", "items": []}),
            json!({"type": "map", "title": "A", "items": []}),
            json!({"type": "flights", "pax": "1", "cls": "E", "total": "1 €", "legs": []}),
            json!({"type": "grid", "columns": [], "rows": [["a"]]}),
            json!({"type": "grid", "columns": ["a"], "rows": []}),
        ] {
            let error = validate(Producer::Orbi, &card).unwrap_err();
            assert_eq!(error.code, "card_invalid", "{card}");
            assert!(error.message.contains("ist leer"), "{}", error.message);
        }
    }

    #[test]
    fn a_card_cannot_open_a_dialog_by_itself() {
        let mut card = product();
        card["view"] = json!({ "page": 0 });
        assert_eq!(
            validate(Producer::Orbi, &card).unwrap_err().code,
            "card_invalid"
        );
        card["view"] = json!({ "step": 1, "pick": { "0": 1 } });
        assert!(validate(Producer::Orbi, &card).is_ok());
    }

    #[test]
    fn size_depth_and_list_limits_hold() {
        let mut big = product();
        big["items"][0]["note"] = json!("x".repeat(501));
        assert_eq!(
            validate(Producer::Orbi, &big).unwrap_err().code,
            "card_invalid"
        );
        let many = json!({ "type": "grid", "columns": ["a"], "rows": vec![vec!["x"]; 61] });
        assert_eq!(
            validate(Producer::Orbi, &many).unwrap_err().code,
            "card_invalid"
        );
        let wide =
            json!({ "type": "grid", "columns": ["a"], "rows": vec![vec!["y".repeat(400)]; 400] });
        assert!(
            validate(Producer::Orbi, &wide)
                .unwrap_err()
                .message
                .contains("KB")
        );
        let deep = json!({ "type": "grid", "columns": ["a"], "rows": [[[[[["x"]]]]]] });
        assert!(
            validate(Producer::Orbi, &deep)
                .unwrap_err()
                .message
                .contains("Ebenen")
        );
    }

    #[test]
    fn numbers_must_be_finite_and_in_range() {
        let hotel = |rating: Value| {
            json!({ "type": "hotels", "title": "T", "nights": "7 Nächte", "total": 3, "items": [{
                "name": "A", "image": "attachment:x", "price": "54 €", "total": "378 €", "rating": rating,
                "area": "Alfama", "breakfast": "ja", "cancel": "gratis"
            }] })
        };
        assert!(validate(Producer::Orbi, &hotel(json!(4.6))).is_ok());
        assert!(validate(Producer::Orbi, &hotel(json!(7))).is_err());
        assert!(validate(Producer::Orbi, &hotel(json!("4"))).is_err());
    }

    #[test]
    fn images_must_be_attachments() {
        for bad in [
            "https://evil.example/a.png",
            "data:image/svg+xml,<svg/>",
            "attachment:",
            "/api/tiles/12/2200/1400.png",
            "javascript:alert(1)",
            "attachment:a b",
        ] {
            let mut card = product();
            card["items"][0]["image"] = json!(bad);
            assert_eq!(
                validate(Producer::Orbi, &card).unwrap_err().code,
                "card_image_not_attachment",
                "{bad}"
            );
        }
        let mut card = product();
        card["items"][0]["image"] = json!("attachment:a-b_1");
        assert!(validate(Producer::Orbi, &card).is_ok());
    }

    #[test]
    fn links_must_be_https_and_colours_hex() {
        let mut card = product();
        card["items"][0]["url"] = json!("http://shop.example/a");
        assert_eq!(
            validate(Producer::Orbi, &card).unwrap_err().code,
            "card_invalid"
        );
        card["items"][0]["url"] = json!("https://shop.example/a?b=1");
        assert!(validate(Producer::Orbi, &card).is_ok());
        card["items"][0]["color"] = json!("red\" onmouseover=\"x");
        assert_eq!(
            validate(Producer::Orbi, &card).unwrap_err().code,
            "card_invalid"
        );
    }

    #[test]
    fn cart_and_order_are_for_the_server_only() {
        let cart = json!({ "type": "cart", "items": [{
            "name": "Socken", "shop": "Otto", "color": "#d6001c", "amount": 14.99, "image": "attachment:s"
        }] });
        assert_eq!(
            validate(Producer::Orbi, &cart).unwrap_err().code,
            "card_kind_reserved"
        );
        assert!(validate(Producer::Server, &cart).is_ok());
        let order = json!({ "type": "order", "shop": "Otto", "domain": "otto.de", "color": "#d6001c",
            "status": "Bestellt", "items": "Schuhe", "no": "1-2", "progress": 0.5 });
        assert_eq!(
            validate(Producer::Orbi, &order).unwrap_err().code,
            "card_kind_reserved"
        );
        assert!(validate(Producer::Server, &order).is_ok());
    }

    #[test]
    fn list_cards_need_no_picture() {
        let products = json!({ "type": "products", "items": [{ "name": "Ghost 16", "shop": "Zalando", "price": "114,99 €" }] });
        assert!(validate(Producer::Orbi, &products).is_ok());
        let hotels = json!({ "type": "hotels", "title": "Lissabon", "nights": "7 Nächte", "total": 1,
            "items": [{ "name": "Casa", "price": "54 €" }] });
        assert!(validate(Producer::Orbi, &hotels).is_ok());
        let places =
            json!({ "type": "places", "items": [{ "name": "Taberna", "address": "Rua 1" }] });
        assert!(validate(Producer::Orbi, &places).is_ok());
    }

    fn shoes(n: usize, note: &str) -> Value {
        json!({ "type": "products", "items": (0..n)
            .map(|i| json!({ "name": format!("Schuh {i}"), "shop": "Otto", "price": "1 €", "note": note }))
            .collect::<Vec<_>>() })
    }

    #[test]
    fn a_result_list_holds_many_entries_up_to_the_abuse_cap() {
        for n in [13, 50, 120, MAX_ITEMS] {
            let card = validate(Producer::Orbi, &shoes(n, "Fällt normal aus.")).unwrap();
            assert_eq!(card["items"].as_array().unwrap().len(), n);
        }
        let places = json!({ "type": "places", "items": vec![json!({ "name": "Taberna", "address": "Rua 1" }); 60] });
        assert!(validate(Producer::Orbi, &places).is_ok());
        let error = validate(Producer::Orbi, &shoes(MAX_ITEMS + 1, "")).unwrap_err();
        assert_eq!(error.code, "card_invalid");
        assert!(error.message.contains("mehr als 200"), "{}", error.message);
        // The byte cap holds too: 200 entries with long notes are more than 128 KB.
        let mut heavy = shoes(MAX_ITEMS, &"x".repeat(300));
        for item in heavy["items"].as_array_mut().unwrap() {
            item["url"] = json!(format!("https://example.com/{}", "a".repeat(400)));
        }
        let heavy = validate(Producer::Orbi, &heavy).unwrap_err();
        assert!(heavy.message.contains("128 KB"), "{}", heavy.message);
    }

    fn weather(temp: i64) -> Value {
        validate(
            Producer::Orbi,
            &json!({ "type": "weather", "city": "Lissabon", "icon": "sun",
            "temp": temp, "cond": "Sonnig", "hi": 20, "lo": 12, "hours": [], "days": [] }),
        )
        .unwrap()
    }

    #[test]
    fn cards_append_to_one_message_and_replace_fixes_the_same_type() {
        let first = add_to(None, validate(Producer::Orbi, &product()).unwrap(), false).unwrap();
        assert_eq!(first["kind"], "block");
        assert_eq!(first["rev"], 1);
        let two = add_to(Some(&first), weather(18), false).unwrap();
        assert_eq!(two["kind"], "stack");
        assert_eq!(two["rev"], 2);
        let types = |c: &Value| {
            blocks_of(Some(c))
                .iter()
                .map(|b| b["type"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(types(&two), ["products", "weather"]);
        // The first card keeps its own rev, so the client keeps its view (opened list, tab).
        assert_eq!(two["cards"][0]["rev"], 1);
        let three = add_to(Some(&two), weather(16), false).unwrap();
        assert_eq!(types(&three), ["products", "weather", "weather"]);
        // --replace takes the place of the last card of the same type, with a higher rev.
        let fixed = add_to(Some(&three), weather(10), true).unwrap();
        assert_eq!(types(&fixed), ["products", "weather", "weather"]);
        assert_eq!(fixed["cards"][2]["temp"], 10);
        assert_eq!(fixed["cards"][2]["rev"], 2);
        assert_eq!(fixed["cards"][1]["temp"], 18);
        assert_eq!(fixed["rev"], 4);
        // --replace without a card of that type appends.
        let grid = validate(
            Producer::Orbi,
            &json!({ "type": "grid", "columns": ["a"], "rows": [["x"]] }),
        )
        .unwrap();
        assert_eq!(types(&add_to(Some(&fixed), grid, true).unwrap()).len(), 4);
        // A single card corrected stays a single card with a higher rev.
        let single = add_to(
            Some(&first),
            validate(Producer::Orbi, &product()).unwrap(),
            true,
        )
        .unwrap();
        assert_eq!(single["kind"], "block");
        assert_eq!(single["rev"], 2);
    }

    #[test]
    fn a_fixed_card_keeps_the_text_under_it_unless_the_fix_brings_one() {
        let mut first = weather(18);
        first["afterText"] = json!("Nimm eine Jacke mit.");
        let two = add_to(
            Some(&add_to(None, first, false).unwrap()),
            weather(9),
            false,
        )
        .unwrap();
        // --replace without a text under the card: the old text stays under the fixed card.
        let fixed = add_to(Some(&two), weather(10), true).unwrap();
        assert_eq!(fixed["cards"][1]["temp"], 10);
        assert!(fixed["cards"][1].get("afterText").is_none());
        let fixed = add_to(
            Some(&add_to(None, weather(1), false).unwrap()),
            weather(2),
            true,
        );
        assert!(fixed.unwrap().get("afterText").is_none());
        let mut only = weather(18);
        only["afterText"] = json!("Nimm eine Jacke mit.");
        let only = add_to(None, only, false).unwrap();
        let kept = add_to(Some(&only), weather(12), true).unwrap();
        assert_eq!(kept["temp"], 12);
        assert_eq!(kept["afterText"], "Nimm eine Jacke mit.");
        // A fix with its own text under it brings the new one.
        let mut new = weather(11);
        new["afterText"] = json!("Doch keine Jacke.");
        assert_eq!(
            add_to(Some(&kept), new, true).unwrap()["afterText"],
            "Doch keine Jacke."
        );
        // An empty text under the fix removes the old one, and an empty one is never stored.
        let mut new = weather(10);
        new["afterText"] = json!("");
        let cleared = add_to(Some(&kept), new.clone(), true).unwrap();
        assert!(cleared.get("afterText").is_none());
        let mut list = add_to(None, weather(1), false).unwrap();
        list = add_to(Some(&list), new, false).unwrap();
        assert!(list["cards"][1].get("afterText").is_none());
    }

    #[test]
    fn a_full_message_takes_no_further_card() {
        let mut card = add_to(None, weather(1), false).unwrap();
        for i in 1..MAX_CARDS {
            card = add_to(Some(&card), weather(i as i64), false).unwrap();
        }
        assert_eq!(blocks_of(Some(&card)).len(), MAX_CARDS);
        assert!(add_to(Some(&card), weather(0), false).is_none());
        // Replacing in a full message still works.
        assert!(add_to(Some(&card), weather(0), true).is_some());
        assert!(takes_blocks(None));
        assert!(takes_blocks(Some(&card)));
        assert!(!takes_blocks(Some(&json!({ "kind": "question" }))));
        assert!(blocks_of(Some(&json!({ "kind": "question" }))).is_empty());
    }

    #[test]
    fn an_orbi_shows_a_parcel_from_any_source() {
        let parcel = json!({ "type": "parcel", "carrier": "DHL", "number": "00340434161094042557",
            "status": "In Zustellung", "shop": "Modehaus", "items": "Jacke", "eta": "Heute 14–18 Uhr",
            "progress": 0.8, "url": "https://www.dhl.de/de/privatkunden/pakete-empfangen/verfolgen.html" });
        let card = validate(Producer::Orbi, &parcel).unwrap();
        assert_eq!(card["type"], "parcel");
        let bare = json!({ "type": "parcel", "carrier": "Hermes", "number": "H100", "status": "Unterwegs" });
        assert!(validate(Producer::Orbi, &bare).is_ok());
        let mut wrong = bare.clone();
        wrong["orderId"] = json!("o1");
        assert_eq!(
            validate(Producer::Orbi, &wrong).unwrap_err().code,
            "card_invalid"
        );
        let no_number = json!({ "type": "parcel", "carrier": "DHL", "status": "Unterwegs" });
        assert!(validate(Producer::Orbi, &no_number).is_err());
    }
}
