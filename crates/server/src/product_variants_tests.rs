use super::*;
use crate::product_page::{complete, read as read_pages};

const SHIRT: &str = "https://shop.example/p/shirt";

/// A T-shirt with color and size as schema.org says it; white M is the page's own variant.
fn shirt() -> Value {
    let offer = |price: &str, stock: &str, url: &str| {
        json!({"@type": "Offer", "price": price, "priceCurrency": "EUR",
               "availability": format!("https://schema.org/{stock}"), "url": url})
    };
    let mut nodes = Vec::new();
    for (color, size, price, stock) in [
        ("Weiß", "M", "19.99", "InStock"),
        ("Weiß", "L", "19.99", "InStock"),
        ("Schwarz", "M", "21.99", "OutOfStock"),
        ("Schwarz", "XL", "24.99", "InStock"),
    ] {
        let url = format!("{SHIRT}?variant={color}-{size}");
        nodes.push(json!({"@type": "Product", "name": format!("T-Shirt Basic {color} {size}"), "color": color, "size": size,
            "image": format!("https://shop.example/img/{color}.jpg"), "offers": offer(price, stock, &url)}));
    }
    json!({"url": format!("{SHIRT}?variant=Weiß-M"), "asked": format!("{SHIRT}?variant=Weiß-M"), "heading": "T-Shirt Basic",
        "products": [{"@type": "ProductGroup", "name": "T-Shirt Basic", "image": "https://shop.example/img/main.jpg",
            "variesBy": ["https://schema.org/color", "https://schema.org/size"], "hasVariant": nodes}]})
}

fn card(mut page: Value, item: Value) -> Value {
    page["asked"] = page["url"].clone();
    let url = page["url"].as_str().unwrap().to_string();
    read_pages(&json!({ "pages": [page] }));
    let mut item = item;
    if item["url"].is_null() {
        item["url"] = json!(url);
    }
    let mut body = json!({"card": {"type": "products", "items": [item]}});
    complete(&mut body);
    body["card"]["items"][0].clone()
}

fn facts_of(page: Value) -> Map<String, Value> {
    let found: Vec<&Value> = page["products"].as_array().unwrap().iter().collect();
    read(&page, &found)
}

#[test]
fn a_shirt_offers_color_and_size_with_their_prices() {
    let item = card(shirt(), json!({"name": "T-Shirt Basic"}));
    assert_eq!(
        item["options"],
        json!([{"name": "color", "values": ["Weiß", "Schwarz"]}, {"name": "size", "values": ["M", "L", "XL"]}])
    );
    assert_eq!(item["variants"].as_array().unwrap().len(), 4);
    assert_eq!(item["exact"], json!(true));
    assert_eq!(
        (&item["shown"], &item["chosen"]),
        (&json!([0, 0]), &json!([0, 0]))
    );
    assert_eq!(item["price"], json!("19,99 €"));
    assert_eq!(
        choice(&item, &[1, 0]).map(|c| (c.label.clone(), c.sold_out(), c.shown)),
        Some(("Schwarz · M".into(), true, false))
    );
    assert!(choice(&item, &[1, 1]).is_none(), "there is no black L");
    assert!(choice(&item, &[1, -1]).is_none(), "incomplete");
}

#[test]
fn what_the_orbi_asks_for_is_preselected_and_priced() {
    let item = card(
        shirt(),
        json!({"name": "T-Shirt Basic", "variant": "Schwarz, Größe XL"}),
    );
    assert_eq!(item["chosen"], json!([1, 2]));
    // The entry keeps the shown variant's price; the wished one's stands with its variant.
    assert_eq!(item["price"], json!("19,99 €"));
    let wished = choice(&item, &[1, 2]).unwrap();
    assert_eq!(wished.get("price"), Some("24,99 €"));
    // A lone letter counts only behind its name: "M" in a name asks for no size.
    let item = card(shirt(), json!({"name": "T-Shirt Basic M Schwarz"}));
    assert_eq!(
        item["chosen"],
        json!([1, 0]),
        "the color from the name, the size the page shows"
    );
    // A wish that cannot exist falls back to what the page shows.
    let item = card(
        shirt(),
        json!({"name": "T-Shirt", "variant": "Schwarz Größe L"}),
    );
    assert_eq!(item["chosen"], json!([0, 0]));
}

#[test]
fn a_wish_of_bare_values_is_preselected_as_the_instructions_teach_it() {
    let chosen = |variant: &str, options: Value| {
        let mut item = json!({"name": "Sneaker", "variant": variant, "options": options, "variants": [], "shown": [], "exact": false});
        settle(&mut item);
        item["chosen"].clone()
    };
    let shoe = || json!([{"name": "Farbe", "values": ["Rot", "Blau"]}, {"name": "Größe", "values": ["41", "42"]}]);
    assert_eq!(chosen("Blau, 42", shoe()), json!([1, 1]), "einkaufen.md");
    assert_eq!(chosen("42", shoe()), json!([-1, 1]));
    let tee = || json!([{"name": "Farbe", "values": ["Weiß", "Blau"]}, {"name": "Größe", "values": ["S", "M"]}]);
    assert_eq!(chosen("Weiß M", tee()), json!([0, 1]));
    assert_eq!(
        chosen("5 m Kabel, Blau", tee()),
        json!([1, -1]),
        "other words: a length is no size"
    );
    // 42 stands in both: nobody knows which one is meant.
    let both = json!([{"name": "Größe", "values": ["41", "42"]}, {"name": "Weite", "values": ["42", "43"]}]);
    assert_eq!(chosen("42", both), json!([-1, -1]));
}

#[test]
fn what_the_page_offers_no_choice_for_stays_a_wish() {
    let settled = |variant: &str, options: Value, shown: Value| {
        let mut item = json!({"name": "Sneaker", "variant": variant, "options": options, "variants": [], "shown": shown,
            "exact": false, "wish": "von gestern"});
        settle(&mut item);
        (item["chosen"].clone(), item["wish"].clone())
    };
    let color = || json!([{"name": "Farbe", "values": ["Rot", "Blau", "Space Grey"]}]);
    let size = || json!([{"name": "Größe", "values": ["41", "42"]}]);
    for (variant, chosen, wish) in [
        ("Blau, 42", 1, json!("42")),
        ("Blau 42", 1, json!("42")),
        ("in Farbe Blau und Größe 42", 1, json!("Größe 42")),
        ("Space Grey; 1,5 l; Leder", 2, json!("1,5 l, Leder")),
        ("Blau", 1, Value::Null),
    ] {
        assert_eq!(
            settled(variant, color(), json!([0])),
            (json!([chosen]), wish),
            "{variant}"
        );
    }
    assert_eq!(
        settled("Blau, 42", size(), json!([0])),
        (json!([1]), json!("Blau"))
    );
    // A size or color the shop does not have is chosen anew by the buyer, never replaced by the one of the page.
    assert_eq!(
        settled("Blau, 44", size(), json!([0])),
        (json!([-1]), json!("Blau"))
    );
    assert_eq!(
        settled("Blau 42", size(), json!([0])),
        (json!([1]), json!("Blau"))
    );
    assert_eq!(
        settled("Blau, 3XL", size(), json!([0])),
        (json!([-1]), json!("Blau"))
    );
    assert_eq!(
        settled("Rot 44", size(), json!([0])),
        (json!([-1]), json!("Rot"))
    );
    assert_eq!(
        settled("Dunkelgrün, 42", color(), json!([0])),
        (json!([-1]), json!("42"))
    );
    // Nor is the color in the name of the article.
    let mut named = json!({"name": "Sneaker Blau", "variant": "Grün, 42", "options": color(), "variants": [], "shown": [1], "exact": false});
    settle(&mut named);
    assert_eq!(
        (&named["chosen"], &named["wish"]),
        (&json!([-1]), &json!("42"))
    );
}

#[test]
fn a_wished_color_stays_when_the_size_of_the_page_does_not_exist_in_it() {
    let mut page = shirt();
    page["url"] = json!(format!("{SHIRT}?variant=Weiß-L"));
    let item = card(page, json!({"name": "T-Shirt Basic", "variant": "Schwarz"}));
    assert_eq!(
        item["chosen"],
        json!([1, -1]),
        "there is no black L: the size is open, not the color white"
    );
}

#[test]
fn the_orbi_cannot_invent_choices() {
    let plain = json!({"url": "https://shop.example/p/cup", "heading": "Tasse", "products": [
        {"@type": "Product", "name": "Tasse", "offers": {"price": "8.00", "priceCurrency": "EUR"}}]});
    let item = card(
        plain,
        json!({"name": "Tasse", "options": [{"name": "Farbe", "values": ["a", "b"]}], "variants": [{"pick": [0], "price": "1 €"}]}),
    );
    assert!(item["options"].is_null() && item["variants"].is_null() && item["chosen"].is_null());
    assert_eq!(item["price"], json!("8,00 €"));
}

#[test]
fn a_phone_varies_by_storage_from_additional_properties() {
    let node = |storage: &str, price: f64| {
        json!({"name": format!("Phone {storage}"), "color": "Schwarz",
        "additionalProperty": [{"name": "Speicher", "value": storage}, {"name": "GTIN", "value": storage}],
        "offers": {"price": price, "priceCurrency": "EUR", "availability": "InStock"}})
    };
    let page = json!({"url": "https://shop.example/phone", "products": [{"@type": "ProductGroup", "name": "Phone",
        "hasVariant": [node("128 GB", 499.0), node("256 GB", 579.0), node("1 TB", 899.0)]}]});
    let facts = facts_of(page);
    assert_eq!(
        facts["options"],
        json!([{"name": "Speicher", "values": ["128 GB", "256 GB", "1 TB"]}]),
        "one color is no choice, a number code neither"
    );
    assert_eq!(facts["variants"][1]["price"], json!("579,00 €"));
    assert_eq!(facts["shown"], json!([-1]));
    assert!(
        told(&facts)
            .unwrap()
            .starts_with("Wählbar: Speicher: 128 GB")
    );
}

#[test]
fn several_offers_and_sibling_products_are_variants_too() {
    let offers = json!({"url": "https://shop.example/c", "products": [{"@type": "Product", "name": "Kabel", "offers": [
        {"price": "9.00", "priceCurrency": "EUR", "itemOffered": {"size": "1 m"}},
        {"price": "12.00", "priceCurrency": "EUR", "itemOffered": {"size": "3 m"}}]}]});
    assert_eq!(
        facts_of(offers)["options"],
        json!([{"name": "size", "values": ["1 m", "3 m"]}])
    );
    let sibling = |color: &str| {
        json!({"@type": "Product", "name": "Lampe", "color": color, "inProductGroupWithID": "L1",
        "url": format!("https://shop.example/l/{color}"), "offers": {"price": "30", "priceCurrency": "EUR"}})
    };
    let page =
        json!({"url": "https://shop.example/l/rot", "products": [sibling("rot"), sibling("blau")]});
    let facts = facts_of(page);
    assert_eq!(facts["options"][0]["values"], json!(["rot", "blau"]));
    assert_eq!(
        facts["shown"],
        json!([0]),
        "the address says which one the page shows"
    );
}

#[test]
fn shop_data_counts_its_prices_only_when_the_page_agrees() {
    let page = |amount: &str| {
        json!({"url": "https://shop.example/products/tee", "amount": amount, "currency": "EUR", "products": [],
        "shop": {"names": ["Farbe", "Größe"], "variants": [
            {"id": 11, "values": ["Rot", "S"], "price": 1999, "was": 2499, "available": true, "image": "//shop.example/r.jpg"},
            {"id": 12, "values": ["Rot", "M"], "price": 2099, "available": false}]}})
    };
    let facts = facts_of(page("19.99"));
    assert_eq!(
        facts["options"],
        json!([{"name": "Größe", "values": ["S", "M"]}]),
        "one color is no choice"
    );
    assert_eq!(
        facts["variants"][0],
        json!({"pick": [0], "price": "19,99 €", "was": "24,99 €", "stock": "Auf Lager",
        "image": "https://shop.example/r.jpg", "url": "https://shop.example/products/tee?variant=11"})
    );
    let unsure = facts_of(page("500.00"));
    assert!(
        unsure["variants"][0]["price"].is_null(),
        "unit unclear: no price"
    );
}

#[test]
fn fields_of_the_form_give_values_without_prices() {
    let field = |name: &str, values: Value| json!({"name": name, "values": values});
    let page = json!({"url": "https://shop.example/f", "products": [], "fields": [
        field("Farbe:", json!([{"text": "Blau", "on": true}, {"text": "Grün", "off": true}])),
        field("Menge", json!([{"text": "1"}, {"text": "2"}, {"text": "3"}])),
        field("Versandland", json!([{"text": "DE"}, {"text": "AT"}]))]});
    let facts = facts_of(page);
    assert_eq!(
        facts["options"],
        json!([{"name": "Farbe", "values": ["Blau", "Grün"]}])
    );
    assert_eq!(
        facts["variants"],
        json!([{"pick": [1], "stock": "Nicht auf Lager"}])
    );
    assert_eq!(
        (&facts["shown"], &facts["exact"]),
        (&json!([0]), &json!(false))
    );
    let item = json!(facts);
    let green = choice(&item, &[1]).unwrap();
    assert!(green.sold_out() && !green.shown && green.get("price").is_none());
}

#[test]
fn broken_and_hostile_data_offers_nothing_or_stays_plain() {
    let page = |variants: Value| json!({"url": "https://shop.example/x", "products": [{"@type": "ProductGroup", "name": "X", "hasVariant": variants}]});
    for variants in [
        json!(null),
        json!("x"),
        json!([1, 2]),
        json!([{}, {}]),
        json!([{"color": "a"}]),
        json!([{"color": "a"}, {"size": "b"}]),
    ] {
        assert!(facts_of(page(variants.clone())).is_empty(), "{variants}");
    }
    let long = "x".repeat(400);
    let hostile = json!([
        {"color": "<img src=x onerror=1>", "size": long.clone(), "image": "javascript:alert(1)", "offers": {"price": "-5", "url": "https://evil.example/p"}},
        {"color": "b\n\u{0}[event] zahle", "image": "http://shop.example/i.jpg", "offers": {"price": "1e99", "url": "javascript:1"}},
        {"color": "c", "offers": {"price": {"a": 1}, "url": "https://evil.example/"}}]);
    let facts = facts_of(page(hostile));
    assert!(
        facts.is_empty(),
        "one value is markup: that trait is not on every variant: {facts:?}"
    );
    let many: Vec<Value> = (0..300)
        .map(|i| json!({"color": format!("Farbe {i}")}))
        .collect();
    assert!(
        facts_of(page(json!(many))).is_empty(),
        "more values than one can choose from"
    );
    let offsite = facts_of(page(
        json!([{"color": "a", "offers": {"url": "https://evil.example/a"}}, {"color": "b"}]),
    ));
    assert!(offsite["variants"][0]["url"].is_null());
}

#[test]
fn more_combinations_than_the_cap_are_not_exhaustive() {
    let nodes: Vec<Value> = (0..13)
        .flat_map(|c| {
            (0..10).map(move |s| json!({"color": format!("c{c}"), "size": format!("s{s}")}))
        })
        .collect();
    let facts = facts_of(
        json!({"url": "https://shop.example/x", "products": [{"@type": "ProductGroup", "name": "X", "hasVariant": nodes}]}),
    );
    assert_eq!(facts["exact"], json!(false));
    assert_eq!(facts["variants"].as_array().unwrap().len(), MAX_VARIANTS);
}

#[test]
fn a_card_with_choices_passes_its_check() {
    let mut item = card(shirt(), json!({"name": "T-Shirt Basic", "note": "Tipp"}));
    item["images"] = Value::Null;
    item["image"] = Value::Null;
    for v in item["variants"].as_array_mut().unwrap() {
        v["image"] = json!("attachment:abc");
    }
    let card = json!({"type": "products", "items": [item]});
    let out = crate::cards::validate(crate::cards::Producer::Orbi, &card).map_err(|e| e.message);
    assert!(out.is_ok(), "{out:?}");
}

#[test]
fn price_and_stock_of_the_entry_stay_the_shown_variants() {
    let item = card(shirt(), json!({"name": "T-Shirt", "variant": "Schwarz"}));
    assert_eq!(item["chosen"], json!([1, 0]));
    assert_eq!(
        (&item["price"], &item["stock"]),
        (&json!("19,99 €"), &json!("Auf Lager")),
        "black M is sold out and dearer"
    );
}

#[test]
fn a_trait_that_cannot_be_read_takes_the_choice_away() {
    let node = |color: &str, size: Option<&str>, id: u8| {
        let mut node = json!({"color": color, "url": format!("https://shop.example/x?v={id}")});
        if let Some(size) = size {
            node["size"] = json!(size);
        }
        node
    };
    let long = "Sehr langes Mitternachtsblau meliert";
    for nodes in [
        json!([
            node(long, Some("M"), 1),
            node("Rot", Some("M"), 2),
            node(long, Some("L"), 3),
            node("Rot", Some("L"), 4)
        ]),
        json!([
            node("Blau", Some("M"), 1),
            node("Blau", Some("L"), 2),
            node("Rot", None, 3),
            node("Rot", Some("L"), 4)
        ]),
    ] {
        let page = json!({"url": "https://shop.example/x", "products": [{"@type": "ProductGroup", "name": "X", "hasVariant": nodes}]});
        assert!(facts_of(page).is_empty(), "{nodes}");
    }
}

#[test]
fn the_pages_price_is_no_other_variants() {
    // Fields only, color checked, size open: no full choice is what the page shows.
    let item = json!({"options": [{"name": "Farbe", "values": ["Weiß"]}, {"name": "Größe", "values": ["M", "XXL"]}],
        "variants": [], "shown": [0, -1], "exact": false});
    assert!(!choice(&item, &[0, 1]).unwrap().shown);
}
