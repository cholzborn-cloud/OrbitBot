//! The cart (ADR 29 D16, D27): one per direct chat, shown as the server-built `cart` block that is
//! updated in place. The Orbi fills it (`botctl cart add`); the user changes quantities with the
//! block's +/- buttons (`PATCH /api/bots/{id}/cart/{item}`) and puts a product of a card in with one
//! tap (`POST /api/bots/{id}/cart`, [`add_shown`]), without a message to the Orbi. "Zur Kasse" only
//! prefills the message box.

use super::store::CartItem;
use super::{color_of, domain_of, money, origin_of};
use crate::cards::shop::{MAX_CART_ITEMS, MAX_CART_VARIANT};
use crate::cards::{self, Producer};
use crate::error::ApiError;
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};

fn meta_key(bot_id: &str) -> String {
    format!("cart_msg:{bot_id}")
}

fn card_of(items: &[CartItem]) -> Option<Value> {
    if items.is_empty() {
        return Some(
            json!({ "kind": "line", "icon": "cart", "title": "Warenkorb", "text": "Der Warenkorb ist leer." }),
        );
    }
    let rows: Vec<Value> = items
        .iter()
        .map(|item| {
            let domain = domain_of(&item.origin);
            let mut row = json!({
                "id": item.id.to_string(),
                "name": item.name.chars().take(120).collect::<String>(),
                "shop": (if item.shop.is_empty() { domain.clone() } else { item.shop.clone() }).chars().take(80).collect::<String>(),
                "color": color_of(&domain),
                "amount": item.unit_cents as f64 / 100.0,
                "qty": item.qty,
                "currency": item.currency,
            });
            if !item.variant.is_empty() {
                row["size"] = json!(item.variant.chars().take(MAX_CART_VARIANT).collect::<String>());
            }
            if let Some(image) = item.image.as_deref().filter(|i| i.starts_with("attachment:")) {
                row["image"] = json!(image);
            }
            row
        })
        .collect();
    cards::validate(Producer::Server, &json!({ "type": "cart", "items": rows })).ok()
}

/// Draws the cart into its chat message: updates the one there, or posts it. An empty cart becomes a quiet line.
pub fn sync(app: &App, bot_id: &str) {
    draw(app, bot_id, true);
}

/// After a purchase: the open apps and a cart card that is there follow; no new one is posted.
pub(super) fn redraw(app: &App, bot_id: &str) {
    draw(app, bot_id, false);
}

/// Like [`sync`]; without `post` a chat that has no cart card yet gets none. Every open app learns
/// the new cart (`{type: "cart"}`), so the product cards show what is in it.
fn draw(app: &App, bot_id: &str, post: bool) {
    let items = app.db.cart_items(bot_id);
    app.send(json!({ "type": "cart", "botId": bot_id, "cart": view(app, bot_id) }));
    let Some(card) = card_of(&items) else {
        return;
    };
    let key = meta_key(bot_id);
    let existing = app
        .db
        .meta(&key)
        .and_then(|v| v.parse::<i64>().ok())
        .and_then(|id| app.db.message(id).filter(|m| m.bot_id == bot_id))
        .filter(|m| {
            m.card
                .as_ref()
                .is_some_and(|c| c["kind"] == "block" || items.is_empty())
        });
    match existing {
        Some(message) => {
            app.update_card(message.id, |old| {
                let rev = old["rev"].clone();
                *old = card.clone();
                old["rev"] = rev;
                true
            });
        }
        None if post && !items.is_empty() => {
            // "Der Warenkorb ist leer." of an exchange (out with one, in with the other) or of an
            // earlier purchase is no longer true: a chat has one cart.
            retire(app, bot_id);
            if let Ok(message) = app.add_card(bot_id, card) {
                let _ = app.db.set_meta(&key, &message.id.to_string());
            }
        }
        None => {}
    }
}

/// Hides the cart card (or its "empty" line) further up, because a new one follows.
fn retire(app: &App, bot_id: &str) {
    if let Some(old) = app
        .db
        .meta(&meta_key(bot_id))
        .and_then(|v| v.parse::<i64>().ok())
        && app.db.message(old).is_some_and(|m| m.bot_id == bot_id)
    {
        app.update_card(old, |card| {
            *card = json!({ "kind": "moved", "rev": card["rev"] });
            true
        });
    }
}

fn not_here() -> ApiError {
    ApiError::coded(
        StatusCode::FORBIDDEN,
        "shop_not_here",
        "Den Warenkorb gibt es nur im Einzelchat des Nutzers.",
    )
}

fn totals(items: &[CartItem]) -> i64 {
    items.iter().map(|i| i.unit_cents * i.qty).sum()
}

/// What the Orbi and the app read: the items and the total.
pub fn view(app: &App, bot_id: &str) -> Value {
    let items = app.db.cart_items(bot_id);
    let total = totals(&items);
    let currency = items
        .first()
        .map_or("EUR", |i| i.currency.as_str())
        .to_string();
    json!({
        "items": items.iter().map(|i| json!({
            "id": i.id.to_string(), "name": i.name, "shop": i.shop, "origin": i.origin, "url": i.url,
            "variant": i.variant, "qty": i.qty, "unitCents": i.unit_cents, "currency": i.currency,
            "image": i.image, "color": color_of(&domain_of(&i.origin)),
        })).collect::<Vec<_>>(),
        "totalCents": total, "total": money(total, &currency),
    })
}

/// `POST /api/orbi/cart`: puts one item in the cart. `image` is an attachment of this Orbi by now
/// (`card_images::resolve_entry` turned a link or the page's picture into one).
pub fn add(app: &App, me: &str, v: &Value) -> Result<Value, ApiError> {
    if app.in_other_chat(me) {
        return Err(not_here());
    }
    // Read on its own first, to know which row it is. The same product from another shop takes its place.
    let wanted = check(app, me, v, &[])?;
    let named = v["shop"].as_str().is_some_and(|s| !s.trim().is_empty());
    let (before, others): (Vec<_>, Vec<_>) = app.db.cart_items(me).into_iter().partition(|old| {
        named
            && old.url == wanted.url
            && old.variant == wanted.variant
            && old.shop.to_lowercase() != wanted.shop.to_lowercase()
    });
    // Another price without a shop, for a row of a price comparison: whose price it is stays open.
    if !named
        && let Some(old) = others.iter().find(|old| {
            old.url == wanted.url
                && old.variant == wanted.variant
                && old.unit_cents != wanted.unit_cents
                && !super::cart_paid::sold_on_page(old)
        })
    {
        return Err(ApiError::bad(
            "cart_invalid",
            format!(
                "Der Artikel liegt schon für {} von {} im Warenkorb. Nenn mit --shop, welcher Shop den neuen Preis hat.",
                money(old.unit_cents, &old.currency),
                old.shop
            ),
        ));
    }
    let item = check(app, me, v, &others)?;
    put(app, me, &before, &item, v["qty"].as_i64())?;
    sync(app, me);
    Ok(json!({ "ok": true, "cart": view(app, me) }))
}

/// `POST /api/bots/{id}/cart` `{message, card?, item, offer?, url?, price?}`: the user's tap on a product of a
/// card. What it is, costs and where it is sold comes from the stored card, never from the client; `url` and
/// `price` only say what the app showed, so that a card changed in between puts nothing else into the cart.
/// No message is sent and the Orbi is not woken; it reads the cart when it needs it.
pub fn add_shown(app: &App, bot_id: &str, v: &Value) -> Result<Value, ApiError> {
    let gone = || {
        ApiError::not_found(
            "cart_item_not_found",
            "Diesen Artikel gibt es in der Karte nicht.",
        )
    };
    let message = v["message"]
        .as_i64()
        .and_then(|id| app.db.message(id))
        .filter(|m| m.bot_id == bot_id)
        .ok_or_else(gone)?;
    let place = |key: &str| v[key].as_u64().unwrap_or(0) as usize;
    let blocks = cards::blocks_of(message.card.as_ref());
    let card = blocks
        .get(place("card"))
        .filter(|card| card["type"] == "products")
        .ok_or_else(gone)?;
    let item = v["item"]
        .as_u64()
        .and_then(|i| card["items"].get(i as usize))
        .ok_or_else(gone)?;
    let offer = match &v["offer"] {
        Value::Null => item,
        at => at
            .as_u64()
            .and_then(|i| item["offers"].get(i as usize))
            .ok_or_else(gone)?,
    };
    let sold_out = |why: &str| ApiError::coded(StatusCode::CONFLICT, "cart_sold_out", why);
    // A price comparison says nothing about the stock of its shops.
    if !crate::product_variants::choosable(item)
        && item["offers"].as_array().is_none_or(Vec::is_empty)
        && item["stock"] == crate::product_page::SOLD_OUT
    {
        return Err(sold_out("Dieser Artikel ist ausverkauft."));
    }
    // A product with something to choose goes in as one variant: its price, page and picture are those the
    // stored card holds for this choice, never what the app says.
    let choice = if crate::product_variants::choosable(item) {
        let pick = match v["variant"].as_array() {
            Some(list) => Some(list.iter().map(|i| i.as_i64().unwrap_or(-1)).collect()),
            None => crate::product_variants::preselected(item),
        };
        let choose = || {
            ApiError::coded(
                StatusCode::CONFLICT,
                "cart_choose_variant",
                "Wähle zuerst die Variante auf der Produktseite.",
            )
        };
        let found =
            crate::product_variants::choice(item, &pick.ok_or_else(choose)?).ok_or_else(choose)?;
        if found.sold_out() {
            return Err(sold_out("Diese Variante ist ausverkauft."));
        }
        Some(found)
    } else {
        None
    };
    // The page's own price stands for the variant it showed, other variants have their own or none.
    let price = match &choice {
        None => offer["price"].as_str(),
        Some(c) => c
            .get("price")
            .or_else(|| offer["price"].as_str().filter(|_| c.shown)),
    }
    .unwrap_or_default();
    let changed = |key: &str, now: &str| v[key].as_str().is_some_and(|shown| now != shown);
    if changed("url", item["url"].as_str().unwrap_or_default()) || changed("price", price) {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "cart_item_changed",
            "Die Karte hat sich inzwischen geändert. Sieh dir den Artikel noch einmal an.",
        ));
    }
    // The page offers no choice that could be read: the size or color the Orbi was asked for goes in as it stands on
    // the card, else nobody orders it.
    let label = match &choice {
        Some(c) => c.label.clone(),
        None => wish_of(item),
    };
    if changed("label", &label) {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "cart_item_changed",
            "Die Karte hat sich inzwischen geändert. Sieh dir den Artikel noch einmal an.",
        ));
    }
    let (cents, currency) = super::watch::fixed_price(price).ok_or_else(|| {
        ApiError::bad(
            "cart_no_price",
            "Zu diesem Artikel steht kein fester Preis in der Karte.",
        )
    })?;
    let item_url = item["url"].as_str().unwrap_or("");
    let own = |key: &str| choice.as_ref().and_then(|c| c.get(key));
    let url = own("url")
        .filter(|u| crate::product_page::same_site(u, item_url))
        .unwrap_or(item_url);
    // Another shop of the same product takes the place of the one before, with its quantity and variant.
    let shop = &offer["shop"];
    let (before, others): (Vec<_>, Vec<_>) =
        app.db.cart_items(bot_id).into_iter().partition(|old| {
            old.url == url
                && Some(old.shop.as_str()) != shop.as_str()
                && (label.is_empty() || old.variant == label)
        });
    let mut fresh = json!({
        // The page of the product stays its address: the link of an offer in a price comparison
        // only leads on to the shop and runs out.
        "url": url, "name": item["name"], "shop": offer["shop"], "unitCents": cents,
        "currency": currency, "image": own("image").map_or(item["image"].clone(), |i| json!(i)),
        "variant": label,
    });
    // A picture deleted from the files in the meantime is no reason to keep the product out.
    let here = |id: &str| {
        app.db
            .attachment(id)
            .is_some_and(|file| file.bot_id == bot_id)
    };
    if !fresh["image"]
        .as_str()
        .and_then(|i| i.strip_prefix("attachment:"))
        .is_some_and(here)
    {
        fresh["image"] = Value::Null;
    }
    // Checked first: what cannot go in leaves the cart as it is.
    let fresh = check(app, bot_id, &fresh, &others)?;
    put(app, bot_id, &before, &fresh, None)?;
    draw(app, bot_id, false);
    Ok(view(app, bot_id))
}

/// The variant the Orbi named on an entry without choices, as a row of the cart holds it. core/product-variants.js
/// `wishOf` reads the same.
fn wish_of(item: &Value) -> String {
    let wish = item["variant"].as_str().unwrap_or_default();
    wish.trim().to_string()
}

/// Puts `fresh` in the cart. The rows in `before` are the same product from another shop: each
/// moves to the new one with its own variant and, unless `qty` names one, its own quantity.
fn put(
    app: &App,
    bot_id: &str,
    before: &[CartItem],
    fresh: &CartItem,
    qty: Option<i64>,
) -> Result<(), ApiError> {
    if before.is_empty() {
        app.db.cart_add(bot_id, fresh)?;
        return Ok(());
    }
    let moved: Vec<CartItem> = before
        .iter()
        .map(|old| CartItem {
            variant: old.variant.clone(),
            qty: qty.unwrap_or(old.qty),
            ..fresh.clone()
        })
        .collect();
    let rows: Vec<i64> = before.iter().map(|old| old.id).collect();
    app.db.cart_swap(bot_id, &rows, &moved)?;
    Ok(())
}

/// `POST /api/orbi/cart/show`: the cart card comes once more, at the end of the chat; the earlier
/// one is hidden (`{kind: "moved"}`), so a chat has one cart.
pub fn show(app: &App, me: &str) -> Result<Value, ApiError> {
    if app.in_other_chat(me) {
        return Err(not_here());
    }
    if app.db.cart_items(me).is_empty() {
        return Ok(
            json!({ "ok": true, "message": "Der Warenkorb ist leer. Es wurde keine Karte gezeigt." }),
        );
    }
    retire(app, me);
    sync(app, me);
    Ok(
        json!({ "ok": true, "message": "Der Warenkorb steht als Karte im Chat.", "cart": view(app, me) }),
    )
}

/// The highest price of one piece; the UI says it in `cart_too_dear`.
const MAX_UNIT_CENTS: i64 = 5_000_000;

/// One item as it goes into the cart beside `others`, or why it cannot.
fn check(app: &App, me: &str, v: &Value, others: &[CartItem]) -> Result<CartItem, ApiError> {
    let text = |key: &str, max: usize| {
        v[key]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(max).collect::<String>())
    };
    let url = text("url", 500)
        .ok_or_else(|| ApiError::bad("cart_invalid", "url fehlt: die Seite des Artikels."))?;
    let origin = origin_of(&url).ok_or_else(|| {
        ApiError::bad(
            "shop_origin_mismatch",
            "Die Artikelseite muss eine https-Adresse sein.",
        )
    })?;
    let name = text("name", 120).ok_or_else(|| ApiError::bad("cart_invalid", "name fehlt."))?;
    if v["unitCents"].as_i64().is_some_and(|c| c > MAX_UNIT_CENTS) {
        return Err(ApiError::bad(
            "cart_too_dear",
            "Artikel über 50.000 € gehen nicht in den Warenkorb.",
        ));
    }
    let unit_cents = v["unitCents"].as_i64().filter(|c| *c >= 0).ok_or_else(|| {
        ApiError::bad(
            "cart_invalid",
            "unitCents muss der Preis eines Stücks in Cent sein.",
        )
    })?;
    let qty = v["qty"].as_i64().unwrap_or(1);
    if !(1..=99).contains(&qty) {
        return Err(ApiError::bad(
            "cart_invalid",
            "qty muss zwischen 1 und 99 liegen.",
        ));
    }
    let image = match text("image", 220) {
        Some(image) => {
            let id = image.strip_prefix("attachment:").unwrap_or_default();
            if !app.db.attachment(id).is_some_and(|file| file.bot_id == me) {
                return Err(ApiError::bad(
                    "card_image_not_attachment",
                    "Das Bild gehört nicht zu dir. Nenne es als https-Link oder die Datei als `file:PFAD`.",
                ));
            }
            Some(image)
        }
        None => None,
    };
    let currency = text("currency", 3)
        .unwrap_or_else(|| "EUR".into())
        .to_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(ApiError::bad(
            "cart_invalid",
            "currency muss ein Währungscode wie EUR sein.",
        ));
    }
    // One cart, one currency: its total is shown as one amount.
    if let Some(other) = others.iter().find(|i| i.currency != currency) {
        return Err(ApiError::bad(
            "cart_other_currency",
            format!(
                "Im Warenkorb liegen Artikel in {}. Ein Artikel in {currency} passt nicht dazu; leg ihn nach der Bestellung in einen neuen Warenkorb.",
                other.currency
            ),
        ));
    }
    let variant = text("variant", MAX_CART_VARIANT).unwrap_or_default();
    // A further position needs room on the card; more of one that is there does not.
    if others.len() >= MAX_CART_ITEMS
        && !others.iter().any(|i| i.url == url && i.variant == variant)
    {
        return Err(ApiError::bad(
            "cart_full",
            format!(
                "Der Warenkorb ist voll: Mehr als {MAX_CART_ITEMS} verschiedene Artikel passen nicht hinein."
            ),
        ));
    }
    Ok(CartItem {
        id: 0,
        origin: origin.clone(),
        url,
        name,
        shop: text("shop", 80).unwrap_or_else(|| domain_of(&origin)),
        variant,
        qty,
        unit_cents,
        currency,
        image,
    })
}

/// `PATCH /api/bots/{id}/cart/{item}`: the stepper. 0 deletes the item. The user's
/// own taps change a cart card that is in the chat, they never put one there.
pub fn set_qty(app: &App, bot_id: &str, item: i64, qty: i64) -> Result<Value, ApiError> {
    if !(0..=99).contains(&qty) {
        return Err(ApiError::bad(
            "cart_invalid",
            "qty muss zwischen 0 und 99 liegen.",
        ));
    }
    if !app.db.cart_set_qty(bot_id, item, qty)? {
        return Err(ApiError::not_found(
            "cart_item_not_found",
            "Diesen Artikel gibt es im Warenkorb nicht.",
        ));
    }
    draw(app, bot_id, false);
    Ok(view(app, bot_id))
}

pub fn clear(app: &App, bot_id: &str) -> Result<Value, ApiError> {
    app.db.cart_clear(bot_id)?;
    draw(app, bot_id, false);
    Ok(view(app, bot_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(url: &str, qty: i64) -> CartItem {
        CartItem {
            id: 7,
            origin: "https://shop.example".into(),
            url: url.into(),
            name: "Kaffeebohnen".into(),
            shop: "shop.example".into(),
            variant: "1 kg".into(),
            qty,
            unit_cents: 1290,
            currency: "EUR".into(),
            image: None,
        }
    }

    #[test]
    fn the_cart_card_is_a_valid_block_with_string_ids() {
        let card = card_of(&[item("https://shop.example/p/1", 2)]).unwrap();
        assert_eq!(card["type"], "cart");
        assert_eq!(card["items"][0]["id"], "7");
        assert_eq!(card["items"][0]["amount"], 12.9);
        assert_eq!(card["items"][0]["size"], "1 kg");
        assert_eq!(card_of(&[]).unwrap()["kind"], "line");
    }

    #[test]
    fn the_cart_message_is_updated_in_place_and_an_empty_cart_becomes_a_line() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let v = json!({"url": "https://shop.example/p/1", "name": "Kaffee", "unitCents": 1290});
        add(&app, &bot.id, &v).unwrap();
        let id: i64 = app.db.meta(&meta_key(&bot.id)).unwrap().parse().unwrap();
        assert_eq!(app.db.message(id).unwrap().card.unwrap()["rev"], 1);
        add(&app, &bot.id, &v).unwrap();
        let card = app.db.message(id).unwrap().card.unwrap();
        assert_eq!(
            (card["rev"].as_i64(), card["items"][0]["qty"].as_i64()),
            (Some(2), Some(2))
        );
        let item = app.db.cart_items(&bot.id)[0].id;
        set_qty(&app, &bot.id, item, 3).unwrap();
        assert_eq!(
            app.db.message(id).unwrap().card.unwrap()["items"][0]["qty"],
            3
        );
        set_qty(&app, &bot.id, item, 0).unwrap();
        let card = app.db.message(id).unwrap().card.unwrap();
        assert_eq!(card["kind"], "line");
        assert!(card["rev"].as_i64() > Some(2));
        // The next item comes as a new block message, not into the old line.
        add(&app, &bot.id, &v).unwrap();
        let new_id: i64 = app.db.meta(&meta_key(&bot.id)).unwrap().parse().unwrap();
        assert_ne!(new_id, id);
        // "Der Warenkorb ist leer." above a cart with something in it would be untrue.
        assert_eq!(app.db.message(id).unwrap().card.unwrap()["kind"], "moved");
    }

    #[test]
    fn what_is_sold_out_stays_out_of_the_cart_and_a_comparison_says_nothing_about_it() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let item = |n: u8, more: Value| {
            let mut item = json!({"name": "Tasse", "shop": "Shop", "price": "8,90 €", "stock": "Nicht auf Lager", "url": format!("https://shop.example/p/{n}")});
            item.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            item
        };
        let items = json!([
            item(1, json!({})),
            item(2, json!({"offers": [{"shop": "Shop", "price": "8,90 €"}]})),
            item(3, json!({"stock": "Später lieferbar"})),
        ]);
        let card = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": items});
        let id = app.add_card(&bot.id, card).unwrap().id;
        let put = |i: u8| add_shown(&app, &bot.id, &json!({"message": id, "item": i}));
        assert_eq!(put(0).unwrap_err().code, "cart_sold_out");
        assert!(put(1).is_ok() && put(2).is_ok());
        assert_eq!(app.db.cart_items(&bot.id).len(), 2);
    }

    #[test]
    fn a_variant_goes_in_as_the_stored_card_says() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let url = "https://shop.example/p/tee";
        let tee = json!({"name": "T-Shirt", "shop": "Shop", "price": "19,99 €", "url": url,
            "options": [{"name": "color", "values": ["Weiß", "Schwarz"]}, {"name": "size", "values": ["M", "L"]}],
            "shown": [0, 0], "chosen": [0, -1], "exact": true,
            "variants": [{"pick": [0, 0]}, {"pick": [0, 1], "price": "21,99 €"},
                {"pick": [1, 0], "price": "22,50 €", "url": "https://shop.example/p/tee?variant=3"},
                {"pick": [1, 1], "price": "22,50 €", "stock": "Nicht auf Lager"}]});
        let card = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [tee]});
        let id = app.add_card(&bot.id, card).unwrap().id;
        let put = |body: Value| {
            let mut body = body;
            body["message"] = json!(id);
            body["item"] = json!(0);
            add_shown(&app, &bot.id, &body)
        };
        // The size is still open, black L is sold out, and a price the app made up is not taken.
        for (body, code) in [
            (json!({}), "cart_choose_variant"),
            (json!({"variant": [0, -1]}), "cart_choose_variant"),
            (json!({"variant": [0, 9]}), "cart_choose_variant"),
            (json!({"variant": [1, 1]}), "cart_sold_out"),
            (
                json!({"variant": [0, 1], "price": "1,00 €"}),
                "cart_item_changed",
            ),
            (
                json!({"variant": [0, 1], "label": "Schwarz · M"}),
                "cart_item_changed",
            ),
        ] {
            assert_eq!(put(body.clone()).unwrap_err().code, code, "{body}");
        }
        // Two sizes on one address are two rows; the page's own price stands for the variant it showed.
        put(json!({"variant": [0, 0], "price": "19,99 €", "label": "Weiß · M", "url": url}))
            .unwrap();
        put(json!({"variant": [0, 1]})).unwrap();
        put(json!({"variant": [1, 0]})).unwrap();
        assert_eq!(
            rows(&app, &bot.id),
            vec![
                ("Shop".into(), "Weiß · M".into(), 1999, 1),
                ("Shop".into(), "Weiß · L".into(), 2199, 1),
                ("Shop".into(), "Schwarz · M".into(), 2250, 1),
            ]
        );
        assert_eq!(
            app.db.cart_items(&bot.id)[2].url,
            "https://shop.example/p/tee?variant=3"
        );
    }

    #[test]
    fn a_variant_without_a_price_stays_out_of_the_cart() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let bag = json!({"name": "Rucksack", "shop": "Shop", "price": "69,00 €", "url": "https://shop.example/r",
            "options": [{"name": "Farbe", "values": ["Oliv", "Sand"]}], "variants": [], "shown": [0],
            "chosen": [1], "exact": false});
        let card = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [bag]});
        let id = app.add_card(&bot.id, card).unwrap().id;
        let put = |pick: i64| {
            add_shown(
                &app,
                &bot.id,
                &json!({"message": id, "item": 0, "variant": [pick]}),
            )
        };
        assert_eq!(put(1).unwrap_err().code, "cart_no_price");
        let dear =
            json!({"url": "https://shop.example/p/9", "name": "Uhr", "unitCents": 6_000_000});
        assert_eq!(
            check(&app, &bot.id, &dear, &[]).unwrap_err().code,
            "cart_too_dear"
        );
        assert_eq!(put(0).unwrap()["total"], "69,00 €");
    }

    #[test]
    fn a_tap_on_a_product_fills_the_cart_from_the_stored_card() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app.db.create_bot("B", None, "claude", None, None, false);
        let products = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [
            {"name": "Sony WH-CH720N", "shop": "Amazon", "price": "59,00 €", "url": "https://vergleich.example/p/1",
             "offers": [{"shop": "Amazon", "price": "59,00 €"}, {"shop": "Otto", "price": "61,50 €", "url": "https://vergleich.example/go/2"}]},
            {"name": "Ohne Preis", "shop": "Otto", "price": "auf Anfrage", "url": "https://otto.example/p/2"},
        ]});
        let id = app.add_card(&bot.id, products).unwrap().id;
        let before = app.db.messages_page(&bot.id, None, 50, None).len();
        let cart = add_shown(&app, &bot.id, &json!({"message": id, "item": 0})).unwrap();
        assert_eq!(cart["total"], "59,00 €");
        assert_eq!(cart["items"][0]["shop"], "Amazon");
        // No message and no card of its own.
        assert_eq!(app.db.messages_page(&bot.id, None, 50, None).len(), before);
        // Neither do plus, minus and the bin on the cart page.
        let line = app.db.cart_items(&bot.id)[0].id;
        set_qty(&app, &bot.id, line, 2).unwrap();
        set_qty(&app, &bot.id, line, 0).unwrap();
        add_shown(&app, &bot.id, &json!({"message": id, "item": 0})).unwrap();
        clear(&app, &bot.id).unwrap();
        assert_eq!(app.db.messages_page(&bot.id, None, 50, None).len(), before);
        // Another shop of the same product takes its place.
        let cart = add_shown(
            &app,
            &bot.id,
            &json!({"message": id, "item": 0, "offer": 1}),
        )
        .unwrap();
        assert_eq!(
            (&cart["total"], &cart["items"][0]["shop"]),
            (&json!("61,50 €"), &json!("Otto"))
        );
        assert_eq!(cart["items"][0]["url"], "https://vergleich.example/p/1");
        for (who, body, code) in [
            (&bot.id, json!({"message": id, "item": 1}), "cart_no_price"),
            (
                &bot.id,
                json!({"message": id, "item": 7}),
                "cart_item_not_found",
            ),
            (
                &bot.id,
                json!({"message": id, "item": 0, "offer": 9}),
                "cart_item_not_found",
            ),
            (&bot.id, json!({"item": 0}), "cart_item_not_found"),
            (
                &other.id,
                json!({"message": id, "item": 0}),
                "cart_item_not_found",
            ),
        ] {
            assert_eq!(
                add_shown(&app, who, &body).unwrap_err().code,
                code,
                "{body}"
            );
        }
    }

    #[test]
    fn a_tap_never_changes_the_currency_the_quantity_or_the_product() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let url = "https://vergleich.example/p/1";
        let card = |items: Value| json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": items});
        let id = app
            .add_card(&bot.id, card(json!([
                {"name": "Buds", "shop": "Amazon", "price": "59,00 €", "url": url, "image": "attachment:weg",
                 "offers": [{"shop": "Amazon", "price": "59,00 €"}, {"shop": "Otto", "price": "61,50 €"}, {"shop": "B&H", "price": "40,00 USD"}]},
                {"name": "Kabel", "shop": "B&H", "price": "12,99 USD", "url": "https://bh.example/p/2"},
                {"name": "Vertrag", "shop": "Netz", "price": "ab 44 €", "url": "https://netz.example/p/3"},
            ])))
            .unwrap()
            .id;
        let tap = |body: Value| add_shown(&app, &bot.id, &body);
        // A picture that was deleted keeps nothing out.
        let cart = tap(json!({"message": id, "item": 0, "url": url, "price": "59,00 €"})).unwrap();
        let first: i64 = cart["items"][0]["id"].as_str().unwrap().parse().unwrap();
        set_qty(&app, &bot.id, first, 3).unwrap();
        // Another shop: its price, the same quantity.
        let cart = tap(json!({"message": id, "item": 0, "offer": 1})).unwrap();
        assert_eq!(
            (&cart["items"][0]["qty"], &cart["total"]),
            (&json!(3), &json!("184,50 €"))
        );
        // Dollars are no euros. What cannot go in leaves the cart as it was.
        let only_one = app.db.cart_items(&bot.id)[0].id;
        app.db.cart_set_qty(&bot.id, only_one, 0).unwrap();
        let cart = tap(json!({"message": id, "item": 1})).unwrap();
        assert_eq!(
            (&cart["total"], &cart["items"][0]["currency"]),
            (&json!("12,99 USD"), &json!("USD"))
        );
        assert_eq!(
            tap(json!({"message": id, "item": 0})).unwrap_err().code,
            "cart_other_currency"
        );
        clear(&app, &bot.id).unwrap();
        tap(json!({"message": id, "item": 0, "offer": 1})).unwrap();
        tap(json!({"message": id, "item": 0, "offer": 1})).unwrap();
        assert_eq!(app.db.cart_items(&bot.id)[0].qty, 2);
        // A price that is not fixed, and a card that was changed while its window was open.
        assert_eq!(
            tap(json!({"message": id, "item": 2})).unwrap_err().code,
            "cart_no_price"
        );
        for old in [
            json!({"message": id, "item": 0, "url": "https://vergleich.example/p/9"}),
            json!({"message": id, "item": 0, "price": "49,00 €"}),
        ] {
            assert_eq!(tap(old).unwrap_err().code, "cart_item_changed");
        }
        assert_eq!(view(&app, &bot.id)["total"], "123,00 €");
    }

    #[test]
    fn the_cart_can_be_shown_again_at_the_end_of_the_chat() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        assert!(
            show(&app, &bot.id).unwrap()["message"]
                .as_str()
                .unwrap()
                .contains("leer")
        );
        let v = json!({"url": "https://shop.example/p/1", "name": "Kaffee", "unitCents": 1290});
        add(&app, &bot.id, &v).unwrap();
        let first: i64 = app.db.meta(&meta_key(&bot.id)).unwrap().parse().unwrap();
        show(&app, &bot.id).unwrap();
        let second: i64 = app.db.meta(&meta_key(&bot.id)).unwrap().parse().unwrap();
        assert!(second > first);
        assert_eq!(
            app.db.message(first).unwrap().card.unwrap()["kind"],
            "moved"
        );
        assert_eq!(
            app.db.message(second).unwrap().card.unwrap()["type"],
            "cart"
        );
    }

    #[test]
    fn a_bad_item_is_refused() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        for body in [
            json!({"url": "http://shop.example/p", "name": "A", "unitCents": 1}),
            json!({"url": "https://shop.example/p", "name": "A"}),
            json!({"url": "https://shop.example/p", "name": "A", "unitCents": 1, "qty": 0}),
            json!({"url": "https://shop.example/p", "name": "A", "unitCents": 1, "image": "attachment:nicht-meins"}),
        ] {
            assert!(add(&app, &bot.id, &body).is_err(), "{body}");
        }
        assert!(app.db.cart_items(&bot.id).is_empty());
    }

    #[test]
    fn one_cart_has_one_currency_so_its_total_is_a_real_amount() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let eur = json!({"url": "https://shop.example/p/1", "name": "Kaffee", "unitCents": 1290});
        add(&app, &bot.id, &eur).unwrap();
        // 5 Franken are not 5 Euro: a total "17,90 €" would be a made-up sum.
        let chf = json!({"url": "https://shop.example/p/2", "name": "Tee", "unitCents": 500, "currency": "CHF"});
        assert_eq!(
            add(&app, &bot.id, &chf).unwrap_err().code,
            "cart_other_currency"
        );
        // The same item again in another currency must not keep the old one with the new price.
        let again = json!({"url": "https://shop.example/p/1", "name": "Kaffee", "unitCents": 500, "currency": "chf"});
        assert_eq!(
            add(&app, &bot.id, &again).unwrap_err().code,
            "cart_other_currency"
        );
        let bad = json!({"url": "https://shop.example/p/3", "name": "Tee", "unitCents": 500, "currency": "€"});
        assert_eq!(add(&app, &bot.id, &bad).unwrap_err().code, "cart_invalid");
        let view = view(&app, &bot.id);
        assert_eq!(view["totalCents"], 1290);
        assert_eq!(view["total"], "12,90 €");
        // An empty cart takes any currency again.
        clear(&app, &bot.id).unwrap();
        assert!(add(&app, &bot.id, &chf).is_ok());
    }

    fn rows(app: &App, bot: &str) -> Vec<(String, String, i64, i64)> {
        app.db
            .cart_items(bot)
            .into_iter()
            .map(|i| (i.shop, i.variant, i.unit_cents, i.qty))
            .collect()
    }

    #[test]
    fn another_shop_for_the_same_page_replaces_the_row() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let mut v = json!({"url": "https://x.example/p/1", "name": "Kopfhörer", "unitCents": 5900, "shop": "Amazon"});
        add(&app, &bot.id, &v).unwrap();
        v["shop"] = json!("Otto");
        v["unitCents"] = json!(6150);
        add(&app, &bot.id, &v).unwrap();
        assert_eq!(rows(&app, &bot.id), [("Otto".into(), "".into(), 6150, 1)]);
        // Without a shop it is the same item once more, at the shop it has.
        v.as_object_mut().unwrap().remove("shop");
        add(&app, &bot.id, &v).unwrap();
        assert_eq!(rows(&app, &bot.id), [("Otto".into(), "".into(), 6150, 2)]);
        // A named quantity counts for the new shop.
        v["shop"] = json!("Amazon");
        v["qty"] = json!(5);
        add(&app, &bot.id, &v).unwrap();
        assert_eq!(rows(&app, &bot.id), [("Amazon".into(), "".into(), 6150, 5)]);
    }

    #[test]
    fn a_new_price_in_a_comparison_needs_its_shop() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let mut v = json!({"url": "https://vergleich.example/p/1", "name": "Sony", "unitCents": 5900, "shop": "Otto"});
        add(&app, &bot.id, &v).unwrap();
        v.as_object_mut().unwrap().remove("shop");
        v["unitCents"] = json!(4900);
        let error = add(&app, &bot.id, &v).unwrap_err();
        assert!(error.error.contains("Otto"), "{}", error.error);
        assert_eq!(rows(&app, &bot.id), [("Otto".into(), "".into(), 5900, 1)]);
        // On the shop's own page there is no question whose price it is.
        let mut own = json!({"url": "https://www.saturn.example/p/1", "name": "Tee", "unitCents": 500, "shop": "Saturn"});
        add(&app, &bot.id, &own).unwrap();
        own.as_object_mut().unwrap().remove("shop");
        own["unitCents"] = json!(400);
        add(&app, &bot.id, &own).unwrap();
        assert!(rows(&app, &bot.id).contains(&("Saturn".into(), "".into(), 400, 2)));
    }

    #[test]
    fn the_wished_size_goes_in_when_the_page_offers_no_choice() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let shoe = |variant: &str| json!({"name": "Laufschuh", "shop": "Laden", "price": "89,00 €", "url": "https://laden.example/p/1", "variant": variant});
        let long = format!("{}für breite Füße, 42", "Mitternachtsblau ".repeat(3));
        let products = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [shoe("Blau, 42"), shoe(" Blau, 43 "), shoe(&long)]});
        let id = app.add_card(&bot.id, products).unwrap().id;
        let put = |item: i64, label: &str| {
            add_shown(
                &app,
                &bot.id,
                &json!({"message": id, "item": item, "label": label}),
            )
        };
        put(0, "Blau, 42").unwrap();
        put(1, "Blau, 43").unwrap();
        let variants = |app: &App| -> Vec<String> {
            let items = app.db.cart_items(&bot.id);
            items.into_iter().map(|i| i.variant).collect()
        };
        assert_eq!(variants(&app), ["Blau, 42", "Blau, 43"]);
        assert_eq!(view(&app, &bot.id)["items"][0]["variant"], "Blau, 42");
        // What the app showed is what goes in, and an app from before says nothing about it.
        assert_eq!(put(0, "Rot, 42").unwrap_err().code, "cart_item_changed");
        add_shown(&app, &bot.id, &json!({"message": id, "item": 2})).unwrap();
        assert_eq!(variants(&app)[2], long);
    }

    #[test]
    fn what_is_wished_beyond_the_choices_of_the_page_goes_in_with_each_of_them() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let shoe = json!({"name": "Laufschuh", "shop": "Laden", "price": "89,00 €", "url": "https://laden.example/p/1",
            "variant": "Blau, 42", "wish": "42", "options": [{"name": "color", "values": ["Blau", "Rot"]}],
            "variants": [{"pick": [0], "price": "89,00 €"}, {"pick": [1], "price": "79,00 €"}], "shown": [0], "chosen": [0], "exact": true});
        let products =
            json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [shoe]});
        let id = app.add_card(&bot.id, products).unwrap().id;
        for (pick, label) in [(0, "Blau · Wunsch: 42"), (1, "Rot · Wunsch: 42")] {
            add_shown(
                &app,
                &bot.id,
                &json!({"message": id, "item": 0, "variant": [pick], "label": label}),
            )
            .unwrap();
        }
        let items = app.db.cart_items(&bot.id);
        assert_eq!(items[0].variant, "Blau · Wunsch: 42");
        assert_eq!(items[1].variant, "Rot · Wunsch: 42");
        assert_eq!(
            card_of(&items).unwrap()["items"][0]["size"],
            "Blau · Wunsch: 42"
        );
    }

    #[test]
    fn another_shop_from_a_product_card_keeps_every_variant() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        for (variant, qty) in [("blau", 1), ("rot", 2)] {
            let v = json!({"url": "https://vergleich.example/p/1", "name": "Sony", "unitCents": 5900,
                "shop": "Amazon", "variant": variant, "qty": qty});
            add(&app, &bot.id, &v).unwrap();
        }
        let products = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [
            {"name": "Sony", "shop": "Amazon", "price": "59,00 €", "url": "https://vergleich.example/p/1",
             "offers": [{"shop": "Amazon", "price": "59,00 €"}, {"shop": "Otto", "price": "61,50 €"}]},
        ]});
        let id = app.add_card(&bot.id, products).unwrap().id;
        add_shown(
            &app,
            &bot.id,
            &json!({"message": id, "item": 0, "offer": 1}),
        )
        .unwrap();
        assert_eq!(
            rows(&app, &bot.id),
            [
                ("Otto".into(), "blau".into(), 6150, 1),
                ("Otto".into(), "rot".into(), 6150, 2)
            ]
        );
    }

    #[test]
    fn a_cart_holds_no_more_positions_than_its_card_lists() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let v = |n: usize| json!({"url": format!("https://shop.example/p/{n}"), "name": "Kaffee", "unitCents": 100});
        for n in 0..30 {
            add(&app, &bot.id, &v(n)).unwrap();
        }
        assert_eq!(
            add(&app, &bot.id, &v(30)).map(|_| ()).unwrap_err().code,
            "cart_full"
        );
        assert_eq!(app.db.cart_items(&bot.id).len(), 30);
        add(&app, &bot.id, &v(0)).unwrap();
        assert_eq!(app.db.cart_items(&bot.id)[0].qty, 2);
        show(&app, &bot.id).unwrap();
        let id: i64 = app.db.meta(&meta_key(&bot.id)).unwrap().parse().unwrap();
        let card = app.db.message(id).unwrap().card.unwrap();
        assert_eq!(card["type"], "cart");
        assert_eq!(card["items"].as_array().unwrap().len(), 30);
    }
}
