//! What can be chosen on a product (color, size, storage, set …), as its page says it: schema.org
//! (`hasVariant`, `variesBy`, sibling products, several offers), the data a shop system puts into its page,
//! and as a last resort the labelled fields of the add-to-cart form. Only what is read is offered: an unknown
//! price stays unknown, and a missing combination counts as impossible only when the source lists all of them.
//!
//! In a `products` card (see `cards/shop.rs`), flat so that a card stays within its depth:
//! `options` `[{name, values}]`, `variants` `[{pick, price?, was?, stock?, image?, url?}]`, `shown` (the choice the
//! page's price stands for, -1 = none), `chosen` (the preselection), `exact` (the list has every combination).
//! `pick`, `shown` and `chosen` hold one index into `values` per option.

use crate::hotel_page::{number, text};
use crate::product_page::{amount, key, links, money, plain, same_site, stock_words};
use serde_json::{Map, Value, json};

pub const MAX_OPTIONS: usize = 4;
pub const MAX_VALUES: usize = 40;
pub const MAX_VARIANTS: usize = 120;
/// A value longer than this is not offered: cut labels could make two variants one.
const MAX_VALUE: usize = 32;
const MAX_NAME: usize = 24;
/// The cart keeps this much of a variant's words.
const MAX_LABEL: usize = 60;
/// Share of a card one product's choices may take.
const MAX_BYTES: usize = 14 * 1024;
pub const FIELDS: &[&str] = &["options", "variants", "shown", "chosen", "exact"];

/// One variant as a source says it: a value per trait, and what it costs.
#[derive(Default)]
struct Raw {
    traits: Vec<(String, String)>,
    price: Option<String>,
    was: Option<String>,
    stock: Option<&'static str>,
    image: Option<String>,
    url: Option<String>,
}

/// One trait by its many names.
pub fn kind_of(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let name = name.rsplit('/').next().unwrap_or("").trim_end_matches(':');
    match name.trim() {
        "color" | "colour" | "farbe" | "farbname" | "color name" | "farbton" => "color",
        "size" | "größe" | "groesse" | "größen" | "kleidergröße" | "schuhgröße" => "size",
        "storage" | "speicher" | "speicherkapazität" | "speicherplatz" | "capacity" => "storage",
        "material" => "material",
        "pattern" | "muster" => "pattern",
        _ => "",
    }
}

/// Traits that are no choice of the buyer, or a way of buying and not the product.
fn no_choice(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "gtin",
        "ean",
        "sku",
        "mpn",
        "asin",
        "artikel",
        "modellnummer",
        "herstellernummer",
        "land",
        "country",
        "sprache",
        "language",
        "sortier",
        "sort",
        "versand",
        "shipping",
        "lieferung",
        "delivery",
        "zahl",
        "payment",
        "garantie",
        "warranty",
        "versicherung",
        "gewicht",
        "weight",
    ]
    .iter()
    .any(|word| name.starts_with(word))
}

fn short(value: &Value, most: usize) -> Option<String> {
    let value = match value {
        Value::Number(n) => n.to_string(),
        Value::Object(_) => return short(&value["name"], most),
        other => text(other)?.to_string(),
    };
    let value = plain(&value);
    (!value.is_empty() && value.chars().count() <= most && !value.contains(['<', '>']))
        .then_some(value)
}

/// The traits of one schema.org node: its own fields and `additionalProperty`.
fn traits(node: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = ["color", "size", "material", "pattern"]
        .iter()
        .filter_map(|name| Some((name.to_string(), short(&node[*name], MAX_VALUE)?)))
        .collect();
    for row in node["additionalProperty"]
        .as_array()
        .into_iter()
        .flatten()
        .take(30)
    {
        let (Some(name), Some(value)) = (
            short(&row["name"], MAX_NAME),
            short(&row["value"], MAX_VALUE),
        ) else {
            continue;
        };
        let known = kind_of(&name);
        if !out
            .iter()
            .any(|(n, _)| n == &name || (!known.is_empty() && kind_of(n) == known))
        {
            out.push((name, value));
        }
    }
    out
}

fn https_link(value: Option<&str>, page: &str) -> Option<String> {
    let link = value?;
    let link = match reqwest::Url::parse(page) {
        Ok(base) => base.join(link).ok()?.to_string(),
        Err(_) => link.to_string(),
    };
    (crate::cards::is_link(&link) && same_site(&link, page)).then_some(link)
}

fn picture(value: &Value) -> Option<String> {
    let mut found = Vec::new();
    links(value, &mut found);
    found.into_iter().find(|l| crate::cards::is_link(l))
}

/// The price of a schema.org offer; a range ("lowPrice") is no price of a variant.
fn offer_price(offer: &Value) -> (Option<String>, Option<String>) {
    let rows: Vec<&Value> = match &offer["priceSpecification"] {
        Value::Array(list) => list.iter().collect(),
        one => vec![one],
    };
    let old = |row: &&&Value| {
        text(&row["priceType"])
            .is_some_and(|t| t.contains("ListPrice") || t.contains("Strikethrough"))
    };
    let now = amount(&offer["price"]).or_else(|| {
        rows.iter()
            .find(|r| !old(r))
            .and_then(|r| amount(&r["price"]))
    });
    let currency = text(&offer["priceCurrency"])
        .or_else(|| rows.iter().find_map(|r| text(&r["priceCurrency"])))
        .unwrap_or("EUR");
    let was = rows.iter().find(old).and_then(|r| amount(&r["price"]));
    let was = was.zip(now).filter(|(was, now)| was > now).map(|w| w.0);
    (
        now.and_then(|a| money(a, currency)),
        was.and_then(|a| money(a, currency)),
    )
}

/// A variant from its product node, or from an offer that says what it is.
fn raw(node: &Value, offer: &Value, page: &str) -> Raw {
    let (price, was) = offer_price(offer);
    Raw {
        traits: traits(node),
        price,
        was,
        stock: stock_words(&offer["availability"]),
        image: picture(&node["image"]),
        url: https_link(text(&offer["url"]).or_else(|| text(&node["url"])), page),
    }
}

fn first_offer(node: &Value) -> &Value {
    match &node["offers"] {
        Value::Array(list) => list.first().unwrap_or(&Value::Null),
        one => one,
    }
}

/// The names in `variesBy`, as words or addresses of schema.org.
fn varies(product: &Value) -> Vec<String> {
    let list = match &product["variesBy"] {
        Value::Array(list) => list.iter().collect(),
        Value::Null => Vec::new(),
        one => vec![one],
    };
    list.into_iter()
        .filter_map(|one| short(one, 200))
        .filter_map(|one| one.rsplit('/').next().map(String::from))
        .take(MAX_OPTIONS)
        .collect()
}

/// The group a product says it belongs to.
fn group(product: &Value) -> Option<String> {
    let of = &product["isVariantOf"];
    [
        &product["inProductGroupWithID"],
        &of["productGroupID"],
        &of["@id"],
        &product["productGroupID"],
    ]
    .iter()
    .find_map(|v| short(v, 200))
}

/// Variants and the traits they vary by, as schema.org says them.
fn from_schema(page: &Value, found: &[&Value]) -> (Vec<Raw>, Vec<String>) {
    let url = text(&page["url"]).unwrap_or("");
    let all: Vec<&Value> = page["products"].as_array().into_iter().flatten().collect();
    for product in found {
        let nodes = match &product["hasVariant"] {
            Value::Array(list) => list.iter().collect(),
            Value::Null => product["isVariantOf"]["hasVariant"]
                .as_array()
                .into_iter()
                .flatten()
                .collect(),
            one => vec![one],
        };
        if nodes.len() >= 2 {
            let variants = nodes
                .iter()
                .take(MAX_VARIANTS + 1)
                .map(|n| raw(n, first_offer(n), url));
            let by = if varies(product).is_empty() {
                varies(&product["isVariantOf"])
            } else {
                varies(product)
            };
            return (variants.collect(), by);
        }
    }
    // Sibling products of one group.
    if let Some(id) = found.iter().find_map(|p| group(p)) {
        let same: Vec<&Value> = all
            .iter()
            .filter(|p| !p["offers"].is_null() && group(p).as_ref() == Some(&id))
            .copied()
            .collect();
        if same.len() >= 2 {
            let by = found
                .iter()
                .map(|p| varies(&p["isVariantOf"]))
                .find(|v| !v.is_empty());
            let variants = same
                .iter()
                .take(MAX_VARIANTS + 1)
                .map(|n| raw(n, first_offer(n), url));
            return (variants.collect(), by.unwrap_or_default());
        }
    }
    // Several offers of one product that each say which variant they are.
    for product in found {
        let Value::Array(offers) = &product["offers"] else {
            continue;
        };
        let variants: Vec<Raw> = offers
            .iter()
            .take(MAX_VARIANTS + 1)
            .map(|offer| {
                let item = if offer["itemOffered"].is_object() {
                    &offer["itemOffered"]
                } else {
                    offer
                };
                raw(item, offer, url)
            })
            .filter(|r| !r.traits.is_empty())
            .collect();
        if variants.len() >= 2 && variants.len() == offers.len().min(MAX_VARIANTS + 1) {
            return (variants, Vec::new());
        }
    }
    (Vec::new(), Vec::new())
}

/// Options and picks of `raws`, over the traits every one of them has and that differ.
fn built(
    raws: Vec<Raw>,
    varies: &[String],
) -> Option<(Vec<(String, Vec<String>)>, Vec<Value>, bool)> {
    let all = raws.len() <= MAX_VARIANTS;
    let raws: Vec<Raw> = raws.into_iter().take(MAX_VARIANTS).collect();
    let mut names: Vec<String> = Vec::new();
    for (name, _) in raws.iter().flat_map(|r| &r.traits) {
        let wanted = varies.is_empty()
            || varies.iter().any(|v| {
                v.eq_ignore_ascii_case(name)
                    || (!kind_of(name).is_empty() && kind_of(v) == kind_of(name))
            });
        if wanted && !no_choice(name) && !names.contains(name) {
            names.push(name.clone());
        }
    }
    let mut options: Vec<(String, Vec<String>)> = Vec::new();
    let mut columns: Vec<Vec<usize>> = Vec::new();
    for name in names {
        let column: Option<Vec<&str>> = raws
            .iter()
            .map(|r| {
                r.traits
                    .iter()
                    .find(|(n, _)| n == &name)
                    .map(|(_, v)| v.as_str())
            })
            .collect();
        let Some(column) = column else { continue };
        let mut values: Vec<String> = Vec::new();
        let picks: Vec<usize> = column
            .iter()
            .map(|value| {
                values
                    .iter()
                    .position(|v| v.eq_ignore_ascii_case(value))
                    .unwrap_or_else(|| {
                        values.push(value.to_string());
                        values.len() - 1
                    })
            })
            .collect();
        if values.len() > MAX_VALUES {
            return None;
        }
        // A trait that says the same as another one ("Farbe" and "Farbcode") is one choice.
        if values.len() < 2 || columns.contains(&picks) || options.len() == MAX_OPTIONS {
            continue;
        }
        options.push((name, values));
        columns.push(picks);
    }
    if options.is_empty() {
        return None;
    }
    // Two variants with the same choices differ in something unknown: their price is unknown.
    let mut variants: Vec<Value> = Vec::new();
    for (i, r) in raws.into_iter().enumerate() {
        let pick: Vec<usize> = columns.iter().map(|c| c[i]).collect();
        let mut entry = Map::new();
        entry.insert("pick".into(), json!(pick));
        for (k, v) in [
            ("price", r.price),
            ("was", r.was),
            ("image", r.image),
            ("url", r.url),
        ] {
            if let Some(v) = v {
                entry.insert(k.into(), json!(v));
            }
        }
        if let Some(stock) = r.stock {
            entry.insert("stock".into(), json!(stock));
        }
        match variants.iter_mut().find(|v| v["pick"] == entry["pick"]) {
            Some(same) => {
                if same["price"] != *entry.get("price").unwrap_or(&Value::Null)
                    && let Some(same) = same.as_object_mut()
                {
                    same.remove("price");
                    same.remove("was");
                }
            }
            None => variants.push(Value::Object(entry)),
        }
    }
    Some((options, variants, all))
}

/// The data of a shop system (Shopify's form): option names, and per variant its values, price and stock.
/// Whole numbers are cents there, texts are units. The prices count only when the page's own price is among them.
fn from_shop(page: &Value) -> Vec<Raw> {
    let data = &page["shop"];
    let url = text(&page["url"]).unwrap_or("");
    let names: Vec<String> = data["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| short(n, MAX_NAME))
        .collect();
    let list = data["variants"].as_array().map_or(&[][..], |l| l);
    if names.is_empty() || names.len() > MAX_OPTIONS || list.len() < 2 {
        return Vec::new();
    }
    let currency = text(&page["currency"])
        .or_else(|| page["products"][0]["offers"]["priceCurrency"].as_str())
        .unwrap_or("EUR");
    let units = |v: &Value| match v {
        Value::Number(n) => n.as_i64().map(|cents| cents as f64 / 100.0),
        _ => amount(v),
    };
    // The page's own price, to check the unit of the data against.
    let own: Vec<f64> = std::iter::once(&page["amount"])
        .chain(
            page["products"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| &first_offer(p)["price"]),
        )
        .filter_map(amount)
        .collect();
    let agrees = list
        .iter()
        .filter_map(|v| units(&v["price"]))
        .any(|a| own.iter().any(|o| (o - a).abs() < 0.005));
    let image = |v: &Value| {
        let link = text(&v["image"])?;
        let link = if link.starts_with("//") {
            format!("https:{link}")
        } else {
            link.to_string()
        };
        crate::cards::is_link(&link).then_some(link)
    };
    let linked = |id: &Value| {
        let id = id.as_u64()?;
        let mut link = reqwest::Url::parse(url).ok()?;
        let others: Vec<(String, String)> = link
            .query_pairs()
            .filter(|(k, _)| k != "variant")
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        link.query_pairs_mut()
            .clear()
            .extend_pairs(others)
            .append_pair("variant", &id.to_string());
        https_link(Some(link.as_str()), url)
    };
    list.iter()
        .take(MAX_VARIANTS + 1)
        .map(|v| {
            let price = units(&v["price"]).filter(|_| agrees);
            let was = units(&v["was"]).filter(|w| price.is_some_and(|p| *w > p));
            Raw {
                traits: names
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| Some((n.clone(), short(&v["values"][i], MAX_VALUE)?)))
                    .collect(),
                price: price.and_then(|a| money(a, currency)),
                was: was.and_then(|a| money(a, currency)),
                stock: v["available"]
                    .as_bool()
                    .map(|a| if a { "Auf Lager" } else { "Nicht auf Lager" }),
                image: image(v),
                url: linked(&v["id"]),
            }
        })
        .collect()
}

/// Whether a field of the form is how many of the product, not which one: "1, 2, 3 …".
fn counts_pieces(name: &str, values: &[String]) -> bool {
    let name = name.to_lowercase();
    ["menge", "anzahl", "quantity", "qty", "stückzahl"]
        .iter()
        .any(|w| name.contains(w))
        && values
            .iter()
            .enumerate()
            .all(|(i, v)| v.parse::<usize>() == Ok(i + 1))
}

/// The labelled fields of the add-to-cart form: what can be chosen, without prices or combinations.
fn from_fields(page: &Value) -> Option<(Vec<(String, Vec<String>)>, Vec<Value>, Vec<i64>)> {
    let (mut options, mut shown, mut off) = (Vec::new(), Vec::new(), Vec::new());
    for field in page["fields"].as_array().into_iter().flatten().take(12) {
        let Some(name) = short(&field["name"], MAX_NAME) else {
            continue;
        };
        let name = name.trim_end_matches([':', '*']).trim().to_string();
        let (mut values, mut out, mut selected) = (Vec::<String>::new(), Vec::new(), -1i64);
        let list = field["values"].as_array().map_or(&[][..], |l| l);
        for one in list.iter().take(MAX_VALUES + 1) {
            let Some(value) = short(&one["text"], MAX_VALUE) else {
                continue;
            };
            if values.contains(&value) {
                continue;
            }
            if one["on"].as_bool() == Some(true) {
                selected = values.len() as i64;
            }
            if one["off"].as_bool() == Some(true) {
                out.push(values.len());
            }
            values.push(value);
        }
        let repeated = options.iter().any(|(n, _): &(String, _)| n == &name);
        if name.is_empty()
            || no_choice(&name)
            || repeated
            || values.len() < 2
            || values.len() > MAX_VALUES
            || counts_pieces(&name, &values)
            || options.len() == MAX_OPTIONS
        {
            continue;
        }
        options.push((name, values));
        shown.push(selected);
        off.push(out);
    }
    if options.is_empty() {
        return None;
    }
    // With one field a disabled value is sold out; with several it may only not fit the others.
    let variants = match off.as_slice() {
        [one] => one
            .iter()
            .map(|i| json!({ "pick": [i], "stock": "Nicht auf Lager" }))
            .collect(),
        _ => Vec::new(),
    };
    Some((options, variants, shown))
}

/// The choice the page itself shows: the variant of its address, else what its fields have selected.
fn shown(page: &Value, options: &[(String, Vec<String>)], variants: &[Value]) -> Vec<i64> {
    let own = key(text(&page["url"]).unwrap_or(""));
    let mine: Vec<&Value> = variants
        .iter()
        .filter(|v| own.is_some() && text(&v["url"]).and_then(key) == own)
        .collect();
    if let [one] = mine.as_slice() {
        return one["pick"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| number(i).map_or(-1, |n| n as i64))
            .collect();
    }
    let fields = from_fields(page);
    options
        .iter()
        .map(|(name, values)| {
            let Some((names, _, picked)) = &fields else {
                return -1;
            };
            let same = |n: &str| {
                n.eq_ignore_ascii_case(name)
                    || (!kind_of(n).is_empty() && kind_of(n) == kind_of(name))
            };
            names
                .iter()
                .zip(picked)
                .find(|((n, _), i)| same(n) && **i >= 0)
                .and_then(|((_, list), i)| {
                    let value = &list[*i as usize];
                    values.iter().position(|v| v.eq_ignore_ascii_case(value))
                })
                .map_or(-1, |i| i as i64)
        })
        .collect()
}

/// What can be chosen on the product of this page, as the fields of a card; empty when there is nothing.
pub fn read(page: &Value, found: &[&Value]) -> Map<String, Value> {
    let mut out = Map::new();
    // A price comparison has one price per shop, not per variant: it offers no choice.
    if page["offers"].as_array().is_some_and(|l| l.len() >= 2) {
        return out;
    }
    let (raws, varies) = from_schema(page, found);
    let (options, variants, exact, seen) = if let Some((o, v, all)) = built(raws, &varies) {
        let seen = shown(page, &o, &v);
        (o, v, all, seen)
    } else if let Some((o, v, all)) = built(from_shop(page), &[]) {
        let seen = shown(page, &o, &v);
        (o, v, all, seen)
    } else if let Some((o, v, seen)) = from_fields(page) {
        (o, v, false, seen)
    } else {
        return out;
    };
    let too_long = variants.iter().any(|v| {
        let pick: Vec<i64> = v["pick"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .collect();
        label_of(&options, &pick).chars().count() > MAX_LABEL
    });
    let options: Vec<Value> = options
        .into_iter()
        .map(|(name, values)| json!({ "name": name, "values": values }))
        .collect();
    out.insert("options".into(), json!(options));
    out.insert("variants".into(), json!(variants));
    out.insert("shown".into(), json!(seen));
    out.insert("exact".into(), json!(exact));
    let size = serde_json::to_string(&out).map_or(usize::MAX, |s| s.len());
    if too_long || size > MAX_BYTES {
        out.clear();
    }
    out
}

/// "color" → "Farbe": how a trait is named where its value alone says nothing ("Größe 42").
fn german(name: &str) -> &str {
    match kind_of(name) {
        "color" => "Farbe",
        "size" => "Größe",
        "storage" => "Speicher",
        "material" => "Material",
        "pattern" => "Muster",
        _ => name,
    }
}

/// The words of a choice, as the cart and the Orbi know the variant: the values, "Schwarz · M". A value that is
/// only a number carries its name. `core/product-variants.js` writes the same.
fn label_of(options: &[(String, Vec<String>)], pick: &[i64]) -> String {
    let words = options.iter().zip(pick).filter_map(|((name, values), i)| {
        let value = values.get(usize::try_from(*i).ok()?)?;
        let bare = value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '/' | '-'));
        Some(if bare {
            format!("{} {value}", german(name))
        } else {
            value.clone()
        })
    });
    words.collect::<Vec<_>>().join(" · ")
}

fn options_of(item: &Value) -> Vec<(String, Vec<String>)> {
    item["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            let values = o["values"].as_array().into_iter().flatten();
            (
                text(&o["name"]).unwrap_or("").to_string(),
                values
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect(),
            )
        })
        .collect()
}

fn picks(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_i64().unwrap_or(-1))
        .collect()
}

/// One complete choice of a card entry.
pub struct Choice<'a> {
    pub label: String,
    /// Its entry in `variants`, when the source lists it.
    pub variant: Option<&'a Value>,
    /// Whether it is what the page's own price stands for.
    pub shown: bool,
}

impl Choice<'_> {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.variant.and_then(|v| v[key].as_str())
    }
    pub fn sold_out(&self) -> bool {
        self.get("stock") == Some("Nicht auf Lager")
    }
}

/// Whether a card entry has something to choose.
pub fn choosable(item: &Value) -> bool {
    item["options"].as_array().is_some_and(|l| !l.is_empty())
}

/// The preselection of an entry, when it names every option.
pub fn preselected(item: &Value) -> Option<Vec<i64>> {
    let pick = picks(&item["chosen"]);
    (pick.len() == options_of(item).len() && pick.iter().all(|i| *i >= 0)).then_some(pick)
}

/// The choice `pick` of an entry; `None` when it is incomplete, unknown or cannot exist.
pub fn choice<'a>(item: &'a Value, pick: &[i64]) -> Option<Choice<'a>> {
    let options = options_of(item);
    let fits = pick.len() == options.len()
        && pick
            .iter()
            .zip(&options)
            .all(|(i, (_, v))| *i >= 0 && (*i as usize) < v.len());
    if !fits || options.is_empty() {
        return None;
    }
    let variant = item["variants"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| picks(&v["pick"]) == pick);
    if variant.is_none() && item["exact"].as_bool() == Some(true) {
        return None;
    }
    let seen = picks(&item["shown"]);
    let shown = seen.len() == pick.len()
        && seen.iter().any(|i| *i >= 0)
        && seen.iter().zip(pick).all(|(s, p)| *s < 0 || s == p);
    Some(Choice {
        label: label_of(&options, pick),
        variant,
        shown,
    })
}

/// The words of `text`, each one lowercased.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Which value of an option the words ask for. A value of one letter or a bare number counts only behind the
/// name of its option ("Größe M", "Galaxy S 24" asks for no size).
fn asked(said: &[String], name: &str, values: &[String]) -> Option<usize> {
    let named = |w: &str| {
        w == name.to_lowercase() || (!kind_of(name).is_empty() && kind_of(w) == kind_of(name))
    };
    values
        .iter()
        .enumerate()
        .filter_map(|(i, value)| {
            let want = words(value);
            let weak = want.len() == 1
                && (want[0].chars().count() < 2 || want[0].chars().all(|c| c.is_ascii_digit()));
            let found = !want.is_empty()
                && said.windows(want.len()).enumerate().any(|(at, w)| {
                    w == want.as_slice() && (!weak || (at > 0 && named(&said[at - 1])))
                });
            found.then_some((i, value.chars().count()))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(i, _)| i)
}

/// Sets `chosen` from what the Orbi asked for (`variant`, else the name), else what the page shows, and lets
/// price and stock of the entry be those of the choice.
pub fn settle(item: &mut Value) {
    if item["offers"].as_array().is_some_and(|l| l.len() >= 2)
        && let Some(map) = item.as_object_mut()
    {
        FIELDS.iter().for_each(|k| {
            map.remove(*k);
        });
    }
    let options = options_of(item);
    if options.is_empty() {
        return;
    }
    let mut seen = picks(&item["shown"]);
    seen.resize(options.len(), -1);
    let said = words(&format!(
        "{} {}",
        text(&item["variant"]).unwrap_or(""),
        text(&item["name"]).unwrap_or("")
    ));
    let mut chosen = seen.clone();
    for (at, (name, values)) in options.iter().enumerate() {
        if let Some(i) = asked(&said, name, values) {
            chosen[at] = i as i64;
        }
    }
    let possible = |pick: &[i64]| {
        item["exact"].as_bool() != Some(true)
            || item["variants"].as_array().into_iter().flatten().any(|v| {
                picks(&v["pick"])
                    .iter()
                    .zip(pick)
                    .all(|(v, p)| *p < 0 || v == p)
            })
    };
    if !possible(&chosen) {
        chosen = seen;
    }
    item["chosen"] = json!(chosen);
    let Some(found) = choice(item, &chosen) else {
        // With options still open, a price that all the remaining variants share is the entry's.
        let mut prices = item["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| {
                picks(&v["pick"])
                    .iter()
                    .zip(&chosen)
                    .all(|(v, c)| *c < 0 || v == c)
            });
        let first = prices.next().and_then(|v| v["price"].as_str());
        if let Some(price) = first.map(String::from)
            && item["exact"].as_bool() == Some(true)
            && prices.all(|v| v["price"].as_str() == Some(price.as_str()))
        {
            item["price"] = json!(price);
        }
        return;
    };
    let (price, was, stock) = (found.get("price"), found.get("was"), found.get("stock"));
    let (price, was, stock) = (
        price.map(String::from),
        was.map(String::from),
        stock.map(String::from),
    );
    if let Some(price) = price {
        item["price"] = json!(price);
        if let Some(map) = item.as_object_mut() {
            map.remove("was");
        }
        if let Some(was) = was {
            item["was"] = json!(was);
        }
    }
    if let Some(stock) = stock {
        item["stock"] = json!(stock);
    }
}

/// The choices in one line, for the Orbi: "Farbe: Weiß, Schwarz; Größe: S, M".
pub fn told(facts: &Map<String, Value>) -> Option<String> {
    let options = options_of(&json!(facts));
    let parts: Vec<String> = options
        .iter()
        .map(|(name, values)| format!("{}: {}", german(name), values.join(", ")))
        .collect();
    (!parts.is_empty()).then(|| format!("Wählbar: {}", parts.join("; ")))
}

#[cfg(test)]
#[path = "product_variants_tests.rs"]
mod tests;
