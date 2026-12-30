//! Which amount of a shop page is the price of the article: what one pays for it without a further step.
//!
//! The data a page keeps for machines (schema.org, meta tags) sometimes names another amount and does not say so:
//! the price of one square metre (toom: 25 €, the pack costs 10 €) or the price after a voucher one has to
//! activate first (zooplus: 9,89 € instead of 10,99 €). Only the text beside the buy button tells them apart, so
//! the reader sends that text along (`near`), and [`correct`] puts the right amount into the data before anything
//! is read from it. Without such a hint in the text nothing changes.

use crate::hotel_page::text;
use crate::product_page::{amount, money, plain};
use serde_json::{Value, json};

/// How much of the page after its heading belongs to buying the article.
const ZONE: usize = 5000;
/// A line that gives an amount only to those who do something first. A longer line is running text.
const ON_CONDITION: &[&str] = &[
    "aktivier",
    "extra-rabatt",
    "extrarabatt",
    "coupon",
    "gutschein",
    "rabattcode",
    "spar-abo",
    "sparabo",
    "abo-preis",
    "im abo",
    "activate",
    "voucher",
    "promo code",
    "subscribe",
];
const LINE: usize = 90;
/// The button that ends what belongs to this article: below it stand other articles with their prices.
const BUY: &[&str] = &[
    "warenkorb",
    "einkaufswagen",
    "in den korb",
    "jetzt kaufen",
    "add to cart",
    "add to basket",
    "add to bag",
    "buy now",
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Plain,
    /// "10,00 € / Pack": for the whole article.
    Piece,
    /// "25,00 € / m²": for a measure.
    Measure,
    /// "9,49 € im Spar-Abo".
    OnCondition,
    /// "Versand 4,95 €", "versandkostenfrei ab 39 €": nothing the article costs.
    Beside,
}

struct Seen {
    cents: i64,
    kind: Kind,
}

/// The price, the old price and the currency of one schema.org offer. A row for members or for a measure is not
/// what everybody pays for the article.
pub(crate) fn of_offer(offer: &Value) -> (Option<f64>, Option<f64>, String) {
    let rows: Vec<&Value> = match &offer["priceSpecification"] {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    };
    let old = |row: &&&Value| {
        text(&row["priceType"])
            .is_some_and(|t| t.contains("ListPrice") || t.contains("Strikethrough"))
    };
    // With `valueReference` the row says how much is in the pack: then its price is the one of the pack.
    let measure = |row: &Value| {
        !row["referenceQuantity"].is_null() && row["referenceQuantity"]["valueReference"].is_null()
    };
    let currency = text(&offer["priceCurrency"])
        .or_else(|| rows.iter().find_map(|r| text(&r["priceCurrency"])))
        .unwrap_or("EUR");
    let amount = |value: &Value| amount(value, currency);
    let usual = rows
        .iter()
        .filter(|r| !old(r) && r["validForMemberTier"].is_null() && !measure(r))
        .find_map(|r| amount(&r["price"]));
    let special = |now: f64| {
        rows.iter()
            .filter(|r| !r["validForMemberTier"].is_null() || measure(r))
            .any(|r| amount(&r["price"]) == Some(now))
    };
    let now = match amount(&offer["price"]) {
        Some(now) if special(now) => usual.or(Some(now)),
        own => own.or(usual),
    };
    let was = rows.iter().find(old).and_then(|r| amount(&r["price"]));
    (now, was, currency.to_uppercase())
}

/// Puts the price one pays into the data of a page that names another amount there. What it says about it, in words
/// for the Orbi.
pub(crate) fn correct(page: &mut Value) -> Option<String> {
    let near = to_the_button(text(&page["near"])?).to_string();
    let seen = amounts(&near);
    let percents = percents(&near);
    let mut note = None;
    let mut right = |now: f64, was: Option<f64>, currency: &str| {
        let cents = |amount: f64| (amount * 100.0).round() as i64;
        let (price, why) = price(cents(now), was.map(cents), &seen, &percents)?;
        note.get_or_insert_with(|| {
            let shown = money(now, currency).unwrap_or_default();
            match why {
                Kind::Measure => format!("{shown} ist hier nur der Grundpreis"),
                _ => format!("{shown} gilt nur mit Gutschein, Extra-Rabatt oder Abo"),
            }
        });
        Some(price.map(|cents| json!(cents as f64 / 100.0)))
    };
    let currency = text(&page["currency"]).unwrap_or("EUR").to_string();
    if let Some(price) =
        amount(&page["amount"], &currency).and_then(|now| right(now, None, &currency))
    {
        page["amount"] = price.unwrap_or_default();
    }
    for product in page["products"].as_array_mut().into_iter().flatten() {
        let variants = product["hasVariant"].as_array_mut().map(std::mem::take);
        let mut nodes = variants.unwrap_or_default();
        for node in std::iter::once(&mut *product).chain(&mut nodes) {
            let offers = match node.get_mut("offers") {
                Some(Value::Array(list)) => list.iter_mut().collect(),
                Some(one) => vec![one],
                None => Vec::new(),
            };
            for offer in offers {
                let (Some(now), was, currency) = of_offer(offer) else {
                    continue;
                };
                if let (Some(price), Some(offer)) =
                    (right(now, was, &currency), offer.as_object_mut())
                {
                    offer.remove("priceSpecification");
                    offer.insert("priceCurrency".into(), json!(currency));
                    offer.insert("price".into(), price.unwrap_or_default());
                }
            }
        }
        if !nodes.is_empty() {
            product["hasVariant"] = json!(nodes);
        }
    }
    note
}

/// The price of the article when the page names `now` for machines: `None` when `now` is it, else the right one, or
/// nothing when the page does not say it clearly.
fn price(
    now: i64,
    was: Option<i64>,
    seen: &[Seen],
    percents: &[i64],
) -> Option<(Option<i64>, Kind)> {
    let seen: Vec<&Seen> = seen.iter().filter(|s| s.kind != Kind::Beside).collect();
    let here: Vec<Kind> = seen
        .iter()
        .filter(|s| s.cents == now)
        .map(|s| s.kind)
        .collect();
    if here.is_empty() {
        // Nobody sees this amount: it is an old price less a discount one has to activate.
        let less = |old: i64| percents.iter().any(|p| (old * (100 - p) + 50) / 100 == now);
        let mut before = was.into_iter().chain(
            seen.iter()
                .filter(|s| matches!(s.kind, Kind::Plain | Kind::Piece))
                .map(|s| s.cents),
        );
        return before
            .find(|old| less(*old))
            .map(|old| (Some(old), Kind::OnCondition));
    }
    if here.iter().all(|k| *k == Kind::Measure) {
        // The price of the article stands right beside it, mostly below.
        let at = seen.iter().position(|s| s.cents == now)?;
        let beside: Vec<&Seen> = [at.checked_add(1), at.checked_sub(1)]
            .into_iter()
            .filter_map(|at| seen.get(at?).copied())
            .collect();
        let piece = beside.iter().find(|s| s.kind == Kind::Piece);
        // No other amount: it is sold by the metre.
        return beside
            .iter()
            .any(|s| s.kind != Kind::Measure)
            .then(|| (piece.map(|s| s.cents), Kind::Measure));
    }
    here.iter()
        .all(|k| matches!(k, Kind::Measure | Kind::OnCondition))
        .then(|| {
            let old = was.filter(|was| {
                seen.iter()
                    .any(|s| s.cents == *was && s.kind == Kind::Plain)
            });
            // Whoever does nothing for it pays more.
            let mut more = seen
                .iter()
                .filter(|s| matches!(s.kind, Kind::Plain | Kind::Piece) && s.cents > now)
                .map(|s| s.cents);
            let first = more.next();
            let one = first.filter(|first| more.all(|cents| cents == *first));
            (old.or(one), Kind::OnCondition)
        })
}

/// The text up to the buy button that follows the first amount.
fn to_the_button(near: &str) -> &str {
    let mut at = 0;
    let mut priced = false;
    for line in near.split_inclusive('\n') {
        priced = priced
            || line.contains(['€', '£', '$'])
            || line.contains("CHF")
            || line.contains("EUR");
        at += line.len();
        let line = line.to_lowercase();
        if priced && line.chars().count() <= LINE && BUY.iter().any(|w| line.contains(w)) {
            break;
        }
    }
    &near[..at]
}

/// Shipping and "from … on" by the words right around an amount. "9,99 € zzgl. Versand" is a price.
fn is_beside(before: &str, after: &str) -> bool {
    let shipping = ["versand", "liefer", "shipping", "delivery", "porto"];
    let (before, after) = (before.to_lowercase(), after.to_lowercase());
    let after = after.trim_start();
    let last = before.split_whitespace().last();
    shipping
        .iter()
        .any(|w| before.contains(w) || after.starts_with(w))
        || matches!(last, Some("ab" | "from" | "über" | "over"))
}

fn on_condition(line: &str) -> bool {
    let line = line.to_lowercase();
    line.chars().count() <= LINE
        && (ON_CONDITION.iter().any(|w| line.contains(w))
            || line
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == "code"))
}

/// The discounts of the lines that ask for something: "-10% Extra-Rabatt aktivieren".
fn percents(near: &str) -> Vec<i64> {
    let lines = near.lines().filter(|l| on_condition(l));
    let numbers = lines.flat_map(|line| {
        line.match_indices('%').filter_map(|(at, _)| {
            let head = line[..at].trim_end();
            let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            head[head.len() - digits..].parse().ok()
        })
    });
    numbers.filter(|p| (1..=90).contains(p)).collect()
}

/// Every amount with a currency in the text, and what it is for.
fn amounts(near: &str) -> Vec<Seen> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((at, sign)) = ["€", "EUR", "CHF", "£", "$"]
        .iter()
        .filter_map(|sign| Some((from + near[from..].find(sign)?, *sign)))
        .min()
    {
        let of_number = |c: char| {
            c.is_ascii_digit()
                || matches!(
                    c,
                    '.' | ',' | '\'' | '’' | '\u{a0}' | '\u{202f}' | '-' | '–'
                )
        };
        let (head, tail) = (&near[from..at], &near[at + sign.len()..]);
        let before = head.trim_end();
        let start = before.trim_end_matches(of_number).len();
        let after = tail.trim_start_matches([' ', '\u{a0}']);
        let digits = after.len() - after.trim_start_matches(of_number).len();
        let parse = |text: &str| crate::shop::watch::parse_price(text.trim_matches(['-', '–']));
        let (cents, begin, end) = match (parse(&before[start..]), parse(&after[..digits])) {
            (Some(cents), _) => (cents, from + start, at + sign.len()),
            (None, Some(cents)) => (cents, at, near.len() - after.len() + digits),
            _ => {
                from = at + sign.len();
                continue;
            }
        };
        out.push(Seen {
            cents,
            kind: kind(near, begin, end),
        });
        from = end;
    }
    out
}

/// What the amount at `begin..end` is for, by the words around it.
fn kind(near: &str, begin: usize, end: usize) -> Kind {
    let head = near[..begin].trim_end_matches(|c: char| c.is_whitespace() || c == '(');
    let named = head.to_lowercase();
    let label = named.trim_end_matches([':', ' ']);
    if label.ends_with("grundpreis") || label.ends_with("unit price") {
        return Kind::Measure;
    }
    // "1 l = 3,33 €"
    if let Some(left) = named.strip_suffix('=')
        && let Some(unit) = left.split_whitespace().last().and_then(unit)
    {
        return unit;
    }
    let tail: String = near[end..]
        .chars()
        .take(40)
        .collect::<String>()
        .to_lowercase();
    let tail = tail.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '*' | '¹' | '²' | '³' | '⁴' | '⁾' | ')')
    });
    let each = ["/", "pro ", "je ", "per "]
        .iter()
        .find_map(|word| tail.strip_prefix(word));
    let word = each.and_then(|rest| {
        rest.trim_start_matches(|c: char| {
            c.is_whitespace() || c.is_ascii_digit() || matches!(c, '.' | ',')
        })
        .split(|c: char| c.is_whitespace() || matches!(c, ')' | ',' | ';' | '*' | '|' | '('))
        .next()
    });
    if let Some(kind) = word.and_then(unit) {
        return kind;
    }
    let from = near[..begin].rfind('\n').map_or(0, |at| at + 1);
    let to = near[end..].find('\n').map_or(near.len(), |at| end + at);
    if on_condition(&near[from..to]) {
        Kind::OnCondition
    } else if is_beside(&near[from..begin], &near[end..to]) {
        Kind::Beside
    } else {
        Kind::Plain
    }
}

fn unit(word: &str) -> Option<Kind> {
    match word.trim_end_matches('.') {
        "m²" | "m2" | "qm" | "m³" | "m3" | "cbm" | "m" | "lfm" | "lfdm" | "lfd" | "cm" | "kg"
        | "g" | "mg" | "l" | "ml" | "cl" | "meter" | "metre" | "quadratmeter" | "kubikmeter"
        | "liter" | "litre" | "kilogramm" | "kilo" | "gramm" | "ft" | "ft²" | "sqm" | "lb"
        | "oz" | "kwh" => Some(Kind::Measure),
        "pack" | "packung" | "paket" | "pck" | "pkg" | "stück" | "stk" | "st" | "set"
        | "karton" | "rolle" | "platte" | "beutel" | "sack" | "eimer" | "dose" | "flasche"
        | "bund" | "ve" | "piece" | "box" => Some(Kind::Piece),
        _ => None,
    }
}

/// The text of a page read without a browser, from its heading on, one line for each piece of text.
pub(crate) fn near(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut at = lower.find("<h1")?;
    let mut out = String::new();
    while out.len() < ZONE
        && let Some(open) = lower[at..].find('<').map(|o| at + o)
    {
        let line = plain(&html[at..open]);
        if !line.is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
        let hidden = ["script", "style", "noscript", "svg", "template"]
            .iter()
            .find(|tag| {
                lower[open + 1..]
                    .strip_prefix(**tag)
                    .is_some_and(|r| r.starts_with(|c: char| c == '>' || c.is_ascii_whitespace()))
            });
        let from = match hidden {
            Some(tag) => match lower[open..].find(&format!("</{tag}")) {
                Some(end) => open + end,
                None => break,
            },
            None => open,
        };
        match lower[from..].find('>') {
            Some(end) => at = from + end + 1,
            None => break,
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(near: &str, price: &str, more: Value) -> (Value, Option<String>) {
        let mut offer = json!({ "price": price, "priceCurrency": "EUR" });
        for (key, value) in more.as_object().unwrap() {
            offer[key] = value.clone();
        }
        let mut page = json!({ "near": near, "products": [{ "offers": offer }] });
        let note = correct(&mut page);
        (page["products"][0]["offers"]["price"].clone(), note)
    }

    #[test]
    fn the_price_of_a_measure_is_not_the_price_of_the_article() {
        // toom, 2026-12-30: the board costs 10,00 €, the data of the page say 25.
        for near in [
            "Leimholz Fichte\n25,00 € / m²\n10,00 € / Pack\nIn den Warenkorb\nHäufig dazu gekauft\n25,00 €\n15,10 € / Pack",
            "Leimholz\n10,00 €\n/ Pack\n25,00 €\n/ m²",
            "Leimholz\n10,00 €* / Stück (1 m² = 25,00 €)",
            "Leimholz\n10,00 € pro Paket\nGrundpreis: 25,00 €",
        ] {
            let (price, note) = cost(near, "25", json!({}));
            assert_eq!(price, json!(10.0), "{near}");
            assert!(
                note.unwrap()
                    .contains("25,00 € ist hier nur der Grundpreis")
            );
        }
        // Not clear what the article costs: no price is better than a wrong one.
        let (price, _) = cost("Öl\n3,33 € / l\n9,99 €\n4,95 € Versand", "3.33", json!({}));
        assert_eq!(price, Value::Null);
        // Sold by the metre, a pack of one kilogram, and an ordinary page.
        for (near, said) in [
            ("Stoff\n12,99 € / m\nMenge", "12.99"),
            ("Kaffee\n12,99 €\n(12,99 € / kg)", "12.99"),
            ("Shampoo\n2,95 € (1,18 € / 100 ml)\nVersand 4,95 €", "2.95"),
            ("Kabel\nVersand 4,95 €", "11.99"),
        ] {
            assert_eq!(cost(near, said, json!({})), (json!(said), None), "{near}");
        }
    }

    #[test]
    fn a_price_with_a_voucher_is_not_the_price() {
        let sale = json!({ "priceSpecification": [
            { "price": 10.99, "priceType": "https://schema.org/StrikethroughPrice" },
            { "price": 9.89, "priceType": "https://schema.org/SalePrice" },
            { "price": 9.89, "validForMemberTier": {} },
        ]});
        // zooplus, 2026-12-30.
        let (price, note) = cost(
            "Geschirr\n10,99 €\n-10% Extra-Rabatt aktivieren\nZum Warenkorb hinzufügen\nAuch gern gekauft\n9,89 €",
            "9.89",
            sale.clone(),
        );
        assert_eq!(price, json!(10.99));
        assert!(note.unwrap().contains("9,89 € gilt nur mit"));
        // An ordinary sale, also beside a voucher for something else, stays one.
        for near in [
            "Geschirr\n9,89 €\nstatt 10,99 €",
            "Geschirr\n9,89 €\n10,99 €\n10% mit Code NEU10",
            "Geschirr\n10,99 €\n-20% Extra-Rabatt aktivieren",
        ] {
            let (price, note) = cost(near, "9.89", sale.clone());
            assert_eq!((price, note), (json!("9.89"), None), "{near}");
        }
        for near in [
            "Tabs\n19,99 €\nIm Spar-Abo 17,99 €",
            "Tabs\n19,99 €\n17,99 € mit Code TABS",
        ] {
            assert_eq!(cost(near, "17.99", json!({})).0, json!(19.99), "{near}");
        }
        // Shipping never becomes the price: without the usual price on the page there is none.
        for more in [
            "Versand 4,95 €",
            "Versandkostenfrei ab 39 €",
            "49,95 € Versand",
            "12,00 €",
        ] {
            let near = format!("Kopfhörer\n29,99 € mit Code SOUND\n{more}\nIn den Warenkorb");
            assert_eq!(cost(&near, "29.99", json!({})).0, Value::Null, "{near}");
        }
        let near = "Kopfhörer\n39,99 € zzgl. Versand\n29,99 € mit Code SOUND\nVersand 4,95 €";
        assert_eq!(cost(near, "29.99", json!({})).0, json!(39.99));
    }

    #[test]
    fn each_variant_gets_its_own_price() {
        let variant = |price: f64| json!({ "offers": [{ "price": price }] });
        let mut page = json!({
            "near": "S\n-10% Extra-Rabatt\n9,99 €\nM\n12,99 €\nXL\n-25% Extra-Rabatt\n16,99 €",
            "products": [{ "hasVariant": [variant(8.99), variant(12.99), variant(12.74)] }],
        });
        correct(&mut page);
        let prices: Vec<f64> = page["products"][0]["hasVariant"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["offers"][0]["price"].as_f64())
            .collect();
        assert_eq!(prices, [9.99, 12.99, 16.99]);
    }

    #[test]
    fn a_row_for_members_or_a_measure_is_not_the_price() {
        let rows = json!({ "priceSpecification": [
            { "price": 1.18, "referenceQuantity": { "value": 100, "unitCode": "MLT" } },
            { "price": 2.5, "validForMemberTier": { "name": "Plus" } },
            { "price": 2.95, "priceCurrency": "EUR" },
        ]});
        assert_eq!(of_offer(&rows).0, Some(2.95));
        let mut member = rows.clone();
        member["price"] = json!("2.50");
        assert_eq!(of_offer(&member).0, Some(2.95));
        // The form Google asks for: the price of the pack, with what is in it.
        let pack = json!({ "priceSpecification": { "price": 9.99, "referenceQuantity": {
            "value": 3, "unitCode": "LTR", "valueReference": { "value": 1, "unitCode": "LTR" } } } });
        assert_eq!(of_offer(&pack).0, Some(9.99));
    }

    #[test]
    fn a_page_without_a_browser_has_its_text_too() {
        let html = "<p>1,00 €</p><h1 class=a>Brett</h1><script>'2,00 €'</script><b>25,00&nbsp;€</b><i> / m²</i><b>10,00 €</b> / Pack";
        let text = near(html).unwrap();
        assert_eq!(text, "Brett\n25,00 €\n/ m²\n10,00 €\n");
        assert_eq!(near("<p>1,00 €</p>"), None);
    }
}
