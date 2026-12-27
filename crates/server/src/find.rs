//! What all Orbis did, searched in one read (ADR 24, note 2026-12-27): orders, result cards,
//! files, messages and work logs. There is one user, so direct chats are readable among Orbis.
//! Only the Orbis' records are searched: the vault and memory files stay out, and every text
//! passes `vault.mask`.

use crate::db::{Db, DbResult};
use crate::runner::App;
use rusqlite::{Row, params};
use serde_json::{Value, json};

/// How many of the newest rows of each table are looked at.
const SCAN: i64 = 20_000;
/// The most text of one hit.
const CLIP: usize = 280;

/// One record that matches.
struct Hit {
    score: usize,
    at: i64,
    kind: &'static str,
    bot: String,
    chat: Option<String>,
    text: String,
    pictures: Vec<String>,
    links: Vec<String>,
    message: Option<i64>,
}

/// The words of a search, lower case. Short ones ("vom", "der") only count when nothing else is left.
pub fn words(q: &str) -> Vec<String> {
    let all: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let long: Vec<String> = all.iter().filter(|w| w.len() > 3).cloned().collect();
    if long.is_empty() { all } else { long }
}

fn score(words: &[String], text: &str) -> usize {
    let text = text.to_lowercase();
    words.iter().filter(|w| text.contains(w.as_str())).count()
}

/// Every text of a JSON value, the attachment references and the picture addresses apart.
fn walk(
    value: &Value,
    key: &str,
    text: &mut Vec<String>,
    pics: &mut Vec<String>,
    links: &mut Vec<String>,
) {
    match value {
        Value::String(s) => {
            if let Some(id) = s.strip_prefix("attachment:") {
                pics.push(id.into());
            } else if s.starts_with("http") {
                if key == "image" {
                    links.push(s.clone());
                }
            } else if key != "kind" && key != "type" && key != "status" {
                text.push(s.clone());
            }
        }
        Value::Array(list) => list.iter().for_each(|v| walk(v, key, text, pics, links)),
        Value::Object(map) => map.iter().for_each(|(k, v)| walk(v, k, text, pics, links)),
        _ => {}
    }
}

/// Image attachments among the attachments column of a message.
fn image_ids(column: &str) -> (Vec<String>, String) {
    let list: Vec<Value> = serde_json::from_str(column).unwrap_or_default();
    let mut ids = Vec::new();
    let mut names = String::new();
    for file in &list {
        let (id, name) = (file["id"].as_str(), file["name"].as_str().unwrap_or(""));
        names.push(' ');
        names.push_str(name);
        let image = file["mediaType"]
            .as_str()
            .is_some_and(|t| t.starts_with("image/"));
        if let (Some(id), true) = (id, image) {
            ids.push(id.to_string());
        }
    }
    (ids, names)
}

impl Db {
    /// The raw rows of `sql`, mapped; the newest first by the query itself.
    fn find_rows<T>(
        &self,
        sql: &str,
        map: impl Fn(&Row) -> rusqlite::Result<T>,
    ) -> DbResult<Vec<T>> {
        let c = self.conn();
        let mut statement = c.prepare(sql)?;
        let rows = statement
            .query_map(params![SCAN], |r| map(r))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    }
}

impl App {
    /// `botctl find`: what any Orbi did that matches `q`, the best hit first.
    pub fn find_everything(&self, q: &str, limit: usize) -> DbResult<Vec<Value>> {
        let words = words(q);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut hits: Vec<Hit> = Vec::new();
        let mut add = |hit: Hit| {
            if hit.score > 0 {
                hits.push(hit);
            }
        };
        // Orders: the items with their pictures.
        for (bot, shop, items, total, currency, status, at, message) in self.db.find_rows(
            "SELECT bot_id, shop_name, items, total_cents, currency, status, created_at, message_id
             FROM orders ORDER BY created_at DESC LIMIT ?",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                ))
            },
        )? {
            let items: Value = serde_json::from_str(&items).unwrap_or_default();
            let (mut text, mut pics, mut links) = (vec![shop.clone()], Vec::new(), Vec::new());
            walk(&items, "", &mut text, &mut pics, &mut links);
            if pics.is_empty() && links.is_empty() {
                (pics, links) = self.shown_pictures(&bot, &items)?;
            }
            let text = text.join(" · ");
            let score = score(&words, &format!("bestellung bestellt {text}"));
            add(Hit {
                // An order is what a question about "what we ordered" means.
                score: if score > 0 { score + 1 } else { 0 },
                at,
                kind: "Bestellung",
                bot,
                chat: None,
                text: format!("{text} · {:.2} {currency} · {status}", total as f64 / 100.0),
                pictures: pics,
                links,
                message,
            });
        }
        // Messages and result cards of every direct chat.
        for (id, bot, text, card, files, at) in self.db.find_rows(
            "SELECT id, bot_id, text, card, attachments, created_at FROM messages
             WHERE role IN ('user', 'bot', 'reply') ORDER BY id DESC LIMIT ?",
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )? {
            let (mut parts, mut pics, mut links) = (Vec::new(), Vec::new(), Vec::new());
            let is_card = card.is_some();
            if let Some(card) = card.and_then(|c| serde_json::from_str::<Value>(&c).ok()) {
                walk(&card, "", &mut parts, &mut pics, &mut links);
            }
            let (images, names) = image_ids(&files);
            pics.extend(images);
            let body = format!("{text} {}", parts.join(" · "));
            add(Hit {
                score: score(&words, &format!("{body}{names}")),
                at,
                kind: if is_card { "Karte" } else { "Nachricht" },
                bot,
                chat: None,
                text: format!("{body}{names}"),
                pictures: pics,
                links,
                message: Some(id),
            });
        }
        // Group messages.
        for (id, group, sender, text, files, at) in self.db.find_rows(
            "SELECT id, group_id, sender, text, attachments, created_at FROM group_messages
             ORDER BY id DESC LIMIT ?",
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )? {
            let (images, names) = image_ids(&files);
            add(Hit {
                score: score(&words, &format!("{text}{names}")),
                at,
                kind: "Gruppe",
                bot: sender.unwrap_or_default(),
                chat: Some(group),
                text: format!("{text}{names}"),
                pictures: images,
                links: Vec::new(),
                message: Some(id),
            });
        }
        // Files and work logs.
        for (id, bot, name, media, at) in self.db.find_rows(
            "SELECT id, bot_id, name, media_type, created_at FROM attachments
             ORDER BY created_at DESC LIMIT ?",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            },
        )? {
            add(Hit {
                score: score(&words, &name),
                at,
                kind: "Datei",
                bot,
                chat: None,
                text: name,
                pictures: if media.starts_with("image/") {
                    vec![id]
                } else {
                    Vec::new()
                },
                links: Vec::new(),
                message: None,
            });
        }
        for (bot, text, at) in self.db.find_rows(
            "SELECT bot_id, text, at FROM worklog ORDER BY id DESC LIMIT ?",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )? {
            add(Hit {
                score: score(&words, &text),
                at,
                kind: "Protokoll",
                bot,
                chat: None,
                text,
                pictures: Vec::new(),
                links: Vec::new(),
                message: None,
            });
        }
        // The best match, then the one with a picture (the question is often for it), then the newest.
        hits.sort_by(|a, b| {
            let has = |h: &Hit| !h.pictures.is_empty() || !h.links.is_empty();
            (b.score, has(b), b.at).cmp(&(a.score, has(a), a.at))
        });
        let groups = self.db.groups();
        Ok(hits
            .into_iter()
            .take(limit)
            .map(|hit| {
                let orbi = self
                    .db
                    .bot(&hit.bot)
                    .map_or_else(|| "Nutzer oder früherer Orbi".into(), |b| b.name);
                let chat = hit
                    .chat
                    .and_then(|id| groups.iter().find(|g| g.id == id))
                    .map(|g| g.name.clone());
                let text = self.vault.mask(&hit.text);
                let mut clipped: String = text.chars().take(CLIP).collect();
                if clipped.len() < text.len() {
                    clipped.push('…');
                }
                let mut pictures: Vec<String> = hit
                    .pictures
                    .into_iter()
                    .filter(|id| self.db.attachment(id).is_some())
                    .collect();
                pictures.dedup();
                json!({"kind": hit.kind, "orbi": orbi, "group": chat, "at": hit.at,
                       "text": clipped, "pictures": pictures, "links": hit.links,
                       "message": hit.message})
            })
            .collect())
    }

    /// The items of a new order with the picture each has in the cart (row `cartId`, else the same name).
    pub(crate) fn with_cart_pictures(&self, bot: &str, items: &Value) -> Value {
        let cart = self.db.cart_items(bot);
        let mut items = items.clone();
        for item in items.as_array_mut().into_iter().flatten() {
            let row = item["cartId"].as_i64();
            let name = item["name"].as_str().unwrap_or_default().to_lowercase();
            let picture = cart
                .iter()
                .find(|c| match row {
                    Some(row) => c.id == row,
                    None => c.name.to_lowercase() == name,
                })
                .and_then(|c| c.image.clone())
                .filter(|i| i.starts_with("attachment:"));
            if let Some(picture) = picture {
                item["image"] = picture.into();
            }
        }
        items
    }

    /// For an order without pictures: the ones this Orbi's cards showed for an item of the same name.
    fn shown_pictures(
        &self,
        bot: &str,
        items: &Value,
    ) -> Result<(Vec<String>, Vec<String>), crate::db::DbError> {
        fn walk_named(value: &Value, names: &[String], found: &mut Vec<String>) {
            match value {
                Value::Array(list) => list.iter().for_each(|v| walk_named(v, names, found)),
                Value::Object(map) => {
                    let name = value["name"].as_str().unwrap_or_default().to_lowercase();
                    if let Some(image) = value["image"].as_str()
                        && names.contains(&name)
                        && !found.iter().any(|f| f == image)
                    {
                        found.push(image.into());
                    }
                    map.values().for_each(|v| walk_named(v, names, found));
                }
                _ => {}
            }
        }
        let names: Vec<String> = items
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i["name"].as_str().map(str::to_lowercase))
            .collect();
        let mut found = Vec::new();
        let cards: Vec<String> = {
            let c = self.db.conn();
            let mut statement = c.prepare(
                "SELECT card FROM messages WHERE bot_id = ? AND card IS NOT NULL ORDER BY id DESC LIMIT 300",
            )?;
            statement
                .query_map([bot], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect()
        };
        for card in cards {
            let card: Value = serde_json::from_str(&card).unwrap_or_default();
            walk_named(&card, &names, &mut found);
        }
        let (mut pics, mut links) = (Vec::new(), Vec::new());
        for image in found {
            match image.strip_prefix("attachment:") {
                Some(id) => pics.push(id.into()),
                None => links.push(image),
            }
        }
        Ok((pics, links))
    }

    /// A copy of another Orbi's file in the files of `bot`, so it can show it with `say`.
    pub fn share_attachment(&self, bot: &str, id: &str) -> Result<crate::db::Attachment, String> {
        let file = self.db.attachment(id).ok_or("Die Datei gibt es nicht.")?;
        if crate::attachments::is_folder(&file.media_type) {
            return Err("Ein Ordner lässt sich nicht kopieren.".into());
        }
        if file.bot_id == bot {
            return Ok(file);
        }
        let stored = crate::attachments::stored_name(&file.id, &file.name);
        let bytes = self
            .read_attachment(&file.bot_id, &stored)
            .map_err(|_| "Die Datei gibt es nicht mehr.")?;
        let new = crate::short_id();
        let dir = self.attachment_dir(bot);
        crate::attachments::ensure_dir(&dir)
            .and_then(|()| {
                crate::attachments::write_new(
                    &dir,
                    &crate::attachments::stored_name(&new, &file.name),
                    &bytes,
                )
            })
            .map_err(|e| e.to_string())?;
        self.db
            .add_attachment(&new, bot, &file.name, &file.media_type, file.size)
            .map_err(|_| "Die Datei ließ sich nicht kopieren.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::test_app;

    /// The real case (2026-12-27): another Orbi ordered the pin, the primary one is asked for its
    /// picture and finds and shows it in one turn.
    #[tokio::test]
    async fn another_orbis_order_and_its_picture_are_found_and_shared() {
        let app = test_app();
        let main = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        let dir = app.attachment_dir(&milo.id);
        crate::attachments::ensure_dir(&dir).unwrap();
        crate::attachments::write_new(
            &dir,
            &crate::attachments::stored_name("pic1", "pin.png"),
            b"PNG",
        )
        .unwrap();
        app.db
            .add_attachment("pic1", &milo.id, "pin.png", "image/png", 3)
            .unwrap();
        app.db
            .conn()
            .execute(
                "INSERT INTO orders (id, bot_id, idem_key, shop_origin, shop_name, checkout_url,
                 items, items_hash, total_cents, status, created_at)
                 VALUES ('o1', ?1, 'k', 'https://shop.example', 'Etsy', 'https://shop.example/c',
                 ?2, 'h', 1200, 'paid', 1)",
                params![
                    milo.id,
                    json!([{"name": "Anstecker Stern", "qty": 1, "priceCents": 1200}]).to_string()
                ],
            )
            .unwrap();
        // The product card the Orbi showed before ordering.
        let card = json!({"kind": "block", "v": 1, "rev": 1, "type": "products", "items": [
            {"name": "Anstecker Stern", "shop": "Etsy", "price": "12,00 €", "image": "attachment:pic1"}]});
        app.db
            .add_message(&milo.id, "bot", "", Some(&card), false, None)
            .unwrap();
        app.db
            .add_message(
                &milo.id,
                "bot",
                "Der Anstecker ist unterwegs.",
                None,
                false,
                None,
            )
            .unwrap();

        let hits = app
            .find_everything("Bild vom Anstecker, den wir bestellt haben", 8)
            .unwrap();
        assert_eq!(hits[0]["kind"], "Bestellung", "{hits:?}");
        assert_eq!(hits[0]["orbi"], "Milo");
        assert_eq!(hits[0]["pictures"], json!(["pic1"]));
        assert!(hits.iter().any(|h| h["kind"] == "Nachricht"), "{hits:?}");

        let copy = app.share_attachment(&main.id, "pic1").unwrap();
        assert_eq!(copy.bot_id, main.id);
        let stored = crate::attachments::stored_name(&copy.id, &copy.name);
        assert_eq!(app.read_attachment(&main.id, &stored).unwrap(), b"PNG");
        assert!(app.share_attachment(&main.id, "nothing").is_err());
    }

    #[tokio::test]
    async fn an_order_keeps_the_picture_of_its_cart_row() {
        let app = test_app();
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        app.db
            .add_attachment("pic1", &milo.id, "pin.png", "image/png", 3)
            .unwrap();
        let row = app
            .db
            .cart_add(
                &milo.id,
                &crate::shop::store::CartItem {
                    id: 0,
                    origin: "https://shop.example".into(),
                    url: "https://shop.example/pin".into(),
                    name: "Anstecker Stern".into(),
                    shop: "Etsy".into(),
                    variant: String::new(),
                    qty: 1,
                    unit_cents: 1200,
                    currency: "EUR".into(),
                    image: Some("attachment:pic1".into()),
                },
            )
            .unwrap();
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "A B", "street": "Weg 1", "zip": "1", "city": "C", "country": "DE"}),
            )
            .unwrap();
        crate::shop::order::create(
            &app,
            &milo.id,
            &json!({"checkoutUrl": "https://shop.example/c", "shop": "Etsy", "totalCents": 1200,
                "idemKey": "pin", "items": [{"name": "Anstecker Stern", "qty": 1, "cartId": row.id}]}),
        )
        .await
        .unwrap();
        // The row is gone once it is paid; the order still has the picture.
        app.db.conn().execute("DELETE FROM cart_items", []).unwrap();
        let hits = app.find_everything("Anstecker", 8).unwrap();
        let order = hits.iter().find(|h| h["kind"] == "Bestellung").unwrap();
        assert_eq!(order["pictures"], json!(["pic1"]), "{hits:?}");
    }

    #[tokio::test]
    async fn vault_values_never_show_up_in_a_find() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.vault.add_temp_mask("geheimwort-9731");
        app.db
            .add_message(
                &bot.id,
                "user",
                "Passwort geheimwort-9731 merken",
                None,
                false,
                None,
            )
            .unwrap();
        let text = app.find_everything("Passwort merken", 8).unwrap()[0]["text"].to_string();
        assert!(!text.contains("9731"), "{text}");
    }

    #[test]
    fn short_words_do_not_count_beside_long_ones() {
        assert_eq!(words("Bild vom Anstecker"), ["bild", "anstecker"]);
        assert_eq!(words("vom der"), ["vom", "der"]);
    }
}
