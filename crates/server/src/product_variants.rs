//! What can be chosen on a product (color, size, storage, set …), as its page says it: schema.org
//! (`hasVariant`, `variesBy`, sibling products, several offers), the data a shop system puts into its page,
//! and as a last resort the labelled fields of the add-to-cart form. Only what is read is offered: an unknown
//! price stays unknown, and a missing combination counts as impossible only when the source lists all of them.
//!
//! In a `products` card (see `cards/shop.rs`), flat so that a card stays within its depth:
//! `options` `[{name, values}]`, `variants` `[{pick, price?, was?, stock?, image?, url?}]`, `shown` (the choice the
//! page's price stands for, -1 = none), `chosen` (the preselection), `exact` (the list has every combination).
//! `pick`, `shown` and `chosen` hold one index into `values` per option. `wish` is what the Orbi asked for and the page
//! gives no choice for ("42" where only the color can be chosen): it goes along with every choice.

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
pub const FIELDS: &[&str] = &["options", "variants", "shown", "chosen", "exact", "wish"];

/// Per option its name and its values.
type Options = Vec<(String, Vec<String>)>;
/// Options, variants, and whether they are every combination (`built`) or what the fields have selected.
type Built = (Options, Vec<Value>, bool);
type Fields = (Options, Vec<Value>, Vec<i64>);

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
    let currency = text(&offer["priceCurrency"])
        .or_else(|| rows.iter().find_map(|r| text(&r["priceCurrency"])))
        .unwrap_or("EUR");
    let amount = |value: &Value| amount(value, currency);
    let now = amount(&offer["price"]).or_else(|| {
        rows.iter()
            .find(|r| !old(r))
            .and_then(|r| amount(&r["price"]))
    });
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
fn built(raws: Vec<Raw>, varies: &[String]) -> Option<Built> {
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
    let mut options = Options::new();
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
    // Two variants with the same choices and another price, page or picture differ in a trait that was not read
    // (too long, missing on one of them): offering the rest could put the wrong variant into the cart.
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
        let entry = Value::Object(entry);
        match variants.iter().find(|v| v["pick"] == entry["pick"]) {
            Some(same) if *same != entry => return None,
            Some(_) => {}
            None => variants.push(entry),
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
        _ => amount(v, currency),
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
        .filter_map(|v| amount(v, currency))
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
fn from_fields(page: &Value) -> Option<Fields> {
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
        let repeated = options
            .iter()
            .any(|(n, _): &(String, Vec<String>)| n == &name);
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
    /// Whether the page's own price stands for it.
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
    // The page's own price stands for the variant it shows, named in full, never for another.
    let shown = picks(&item["shown"]).as_slice() == pick;
    let mut label = label_of(&options, pick);
    if let Some(wish) = text(&item["wish"]) {
        label = format!("{label} · Wunsch: {wish}");
    }
    Some(Choice {
        label,
        variant,
        shown,
    })
}

/// The lowest price of `variants` when they cost different amounts, "19,99 €"; `None` when all cost the same.
pub fn lowest(variants: &Value) -> Option<String> {
    let prices = variants.as_array()?.iter().filter_map(|v| {
        let price = text(&v["price"])?;
        Some((crate::shop::watch::fixed_price(price)?.0, price))
    });
    let prices: Vec<(i64, &str)> = prices.collect();
    let low = prices.iter().min()?;
    prices
        .iter()
        .any(|p| p.0 != low.0)
        .then(|| low.1.to_string())
}

/// The words of `text`, each one lowercased.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Whether a word names the option `name`.
fn names(w: &str, name: &str) -> bool {
    w == name.to_lowercase() || (!kind_of(name).is_empty() && kind_of(w) == kind_of(name))
}

/// The words of a wish ("Blau, 42") that need no name of their option before them: it says nothing but values, and
/// each of these stands in one option only.
fn plain_wish(wish: &[String], options: &[(String, Vec<String>)]) -> Vec<String> {
    let of = |w: &String| {
        let has = |values: &[String]| values.iter().any(|v| words(v).contains(w));
        options.iter().filter(|(_, values)| has(values)).count()
    };
    let named = |w: &String| options.iter().any(|(name, _)| names(w, name));
    if !wish.iter().all(|w| of(w) > 0 || named(w)) {
        return Vec::new();
    }
    wish.iter().filter(|w| of(w) == 1).cloned().collect()
}

/// Which value of an option the words ask for. A value of one letter or a bare number counts only behind the
/// name of its option ("Größe M", "Galaxy S 24" asks for no size) or when it is one of the `clear` words.
fn asked(said: &[String], name: &str, values: &[String], clear: &[String]) -> Option<usize> {
    values
        .iter()
        .enumerate()
        .filter_map(|(i, value)| {
            let want = words(value);
            let weak = want.len() == 1
                && (want[0].chars().count() < 2 || want[0].chars().all(|c| c.is_ascii_digit()));
            let found = !want.is_empty()
                && said.windows(want.len()).enumerate().any(|(at, w)| {
                    w == want.as_slice()
                        && (!weak
                            || clear.contains(&want[0])
                            || (at > 0 && names(&said[at - 1], name)))
                });
            found.then_some((i, value.chars().count()))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(i, _)| i)
}

/// The parts of a wish: "Blau, Größe 42" has two. A comma between digits is none ("1,5 l").
fn parts(wish: &str) -> Vec<String> {
    let chars: Vec<char> = wish.chars().collect();
    let digit = |at: Option<usize>| {
        at.and_then(|at| chars.get(at))
            .is_some_and(char::is_ascii_digit)
    };
    let mut out = vec![String::new()];
    for (at, &c) in chars.iter().enumerate() {
        let between = c == ',' && digit(at.checked_sub(1)) && digit(Some(at + 1));
        match out.last_mut() {
            Some(last) if between || !matches!(c, ',' | ';' | '·' | '|') => last.push(c),
            _ => out.push(String::new()),
        }
    }
    out.iter()
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

/// Words between the values of a wish.
fn filler(piece: &str) -> bool {
    matches!(
        piece.to_lowercase().as_str(),
        "in" | "und" | "and" | "mit" | "with" | "&" | "+" | "/" | "-"
    )
}

/// Whether a piece of a wish names a color.
fn is_color(piece: &str) -> bool {
    const COLORS: [&str; 30] = [
        "schwarz", "black", "weiß", "weiss", "white", "grau", "grey", "gray", "silber", "silver",
        "rot", "red", "blau", "blue", "navy", "grün", "green", "gelb", "yellow", "orange", "lila",
        "violett", "purple", "pink", "rosa", "braun", "brown", "beige", "gold", "türkis",
    ];
    words(piece)
        .iter()
        .any(|w| COLORS.iter().any(|color| w.ends_with(color)))
}

/// Whether a piece of a wish can be a size: "44", "42,5", "3XL".
fn is_size(piece: &str) -> bool {
    let said = words(piece);
    let one = |w: &String| {
        let letters = w.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | 'x'));
        w == "m" || matches!(letters, "" | "s" | "l")
    };
    !said.is_empty() && said.iter().all(one)
}

/// Whether a part of a wish says nothing but sizes, colors and names of options: then a bare number in it is a size.
fn plain_part(pieces: &[&str], options: &[(String, Vec<String>)]) -> bool {
    pieces.iter().all(|piece| {
        let named =
            |w: &String| !kind_of(w).is_empty() || options.iter().any(|(name, _)| names(w, name));
        is_size(piece) || is_color(piece) || filler(piece) || words(piece).iter().all(named)
    })
}

/// A part of a wish without what it says about the option `name`, though the page has no such value: "44" where the
/// sizes end at 43. `None` when it says nothing about it.
fn without(part: &str, name: &str, options: &[(String, Vec<String>)]) -> Option<String> {
    let pieces: Vec<&str> = part.split_whitespace().collect();
    let plain = plain_part(&pieces, options);
    let named = |at: usize| words(pieces[at]).iter().any(|w| names(w, name));
    let bytes = |piece: &str| {
        let piece = piece.to_lowercase();
        piece.ends_with("gb") || piece.ends_with("tb")
    };
    let about = |at: usize| {
        named(at)
            || (at > 0 && named(at - 1))
            || match kind_of(name) {
                "color" => is_color(pieces[at]),
                "size" => plain && is_size(pieces[at]),
                "storage" => {
                    bytes(pieces[at])
                        || (is_size(pieces[at]) && pieces.get(at + 1).is_some_and(|p| bytes(p)))
                }
                _ => false,
            }
    };
    let hit: Vec<bool> = (0..pieces.len()).map(about).collect();
    if !hit.contains(&true) {
        return None;
    }
    let left: Vec<&str> = pieces
        .iter()
        .zip(&hit)
        .filter(|(piece, hit)| !**hit && !filler(piece))
        .map(|(piece, _)| *piece)
        .collect();
    Some(left.join(" "))
}

/// What is left of a wish without the values the page offers (`found`: option and value): "42" of "Blau, 42".
fn rest_of(wish: &str, found: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for part in parts(wish) {
        let pieces: Vec<&str> = part.split_whitespace().collect();
        // Every word with the piece it stands in: "Space-Grey" has two.
        let said: Vec<(usize, String)> = pieces
            .iter()
            .enumerate()
            .flat_map(|(at, piece)| words(piece).into_iter().map(move |w| (at, w)))
            .collect();
        let mut used = vec![false; pieces.len()];
        for (name, value) in found {
            let want = words(value);
            for at in 0..said.len() {
                let end = at + want.len();
                if want.is_empty()
                    || end > said.len()
                    || !said[at..end].iter().map(|(_, w)| w).eq(want.iter())
                {
                    continue;
                }
                said[at..end]
                    .iter()
                    .for_each(|(piece, _)| used[*piece] = true);
                if at > 0 && names(&said[at - 1].1, name) {
                    used[said[at - 1].0] = true;
                }
            }
        }
        let some = used.contains(&true);
        let left: Vec<&str> = pieces
            .iter()
            .zip(&used)
            .filter(|(piece, used)| !**used && !(some && filler(piece)))
            .map(|(piece, _)| *piece)
            .collect();
        if !left.is_empty() {
            out.push(left.join(" "));
        }
    }
    out
}

/// Sets `chosen` from what the Orbi asked for (`variant`, else the name), else what the page shows.
pub fn settle(item: &mut Value) {
    if item["offers"].as_array().is_some_and(|l| l.len() >= 2)
        && let Some(map) = item.as_object_mut()
    {
        FIELDS.iter().for_each(|k| {
            map.remove(*k);
        });
    }
    if let Some(map) = item.as_object_mut() {
        map.remove("wish");
    }
    let options = options_of(item);
    if options.is_empty() {
        return;
    }
    let mut seen = picks(&item["shown"]);
    seen.resize(options.len(), -1);
    let wish = words(text(&item["variant"]).unwrap_or(""));
    let title = words(text(&item["name"]).unwrap_or(""));
    let mut clear = plain_wish(&wish, &options);
    let asked_for = text(&item["variant"]).unwrap_or("").to_string();
    // A bare number among nothing but colors and sizes is a value, also where the page has no choice for the others.
    for part in parts(&asked_for) {
        if !plain_part(&part.split_whitespace().collect::<Vec<_>>(), &options) {
            continue;
        }
        for word in words(&part) {
            let holds = |values: &[String]| values.iter().any(|v| words(v) == [word.as_str()]);
            if options.iter().filter(|(_, v)| holds(v)).count() == 1 {
                clear.push(word);
            }
        }
    }
    let mut wanted: Vec<i64> = options
        .iter()
        .map(|(name, values)| asked(&wish, name, values, &clear).map_or(-1, |i| i as i64))
        .collect();
    let found: Vec<(&str, &str)> = options
        .iter()
        .zip(&wanted)
        .filter(|(_, at)| **at >= 0)
        .map(|((name, values), at)| (name.as_str(), values[*at as usize].as_str()))
        .collect();
    let mut rest = rest_of(&asked_for, &found);
    // A size the page does not have: the buyer decides, neither the name nor what the page shows is taken for it.
    let mut missed = vec![false; options.len()];
    for (at, (name, values)) in options.iter().enumerate() {
        if wanted[at] >= 0 {
            continue;
        }
        for part in &mut rest {
            if let Some(left) = without(part, name, &options) {
                *part = left;
                missed[at] = true;
            }
        }
        if !missed[at] {
            wanted[at] = asked(&title, name, values, &[]).map_or(-1, |i| i as i64);
        }
    }
    rest.retain(|part| !part.is_empty());
    let possible = |pick: &[i64]| {
        item["exact"].as_bool() != Some(true)
            || item["variants"].as_array().into_iter().flatten().any(|v| {
                picks(&v["pick"])
                    .iter()
                    .zip(pick)
                    .all(|(v, p)| *p < 0 || v == p)
            })
    };
    // What the page shows fills the rest as far as it goes with the wish: a black shirt that is not there in the size
    // of the page is still black, and the size stays open.
    let mut chosen = if possible(&wanted) {
        wanted
    } else {
        vec![-1; options.len()]
    };
    for at in 0..chosen.len() {
        if chosen[at] < 0 && !missed[at] {
            chosen[at] = seen[at];
            if !possible(&chosen) {
                chosen[at] = -1;
            }
        }
    }
    item["chosen"] = json!(chosen);
    if !rest.is_empty() {
        let rest: String = rest.join(", ").chars().take(80).collect();
        item["wish"] = json!(rest.trim());
    }
    // Price and stock of the entry always belong to what the page shows, never to what was asked for: the app
    // draws the chosen variant's own from `variants`.
    let Some(found) = choice(item, &seen) else {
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
