//! What all Orbis did, searched in one read (ADR 24, note 2026-12-27): orders, result cards,
//! files, messages and work logs. There is one user, so direct chats are readable among Orbis.
//! Only the Orbis' records are searched: the vault and memory files stay out, and every text
//! passes `vault.mask`.

use crate::db::{Db, DbResult};
use crate::runner::App;
use rusqlite::{Connection, Row};
use serde_json::{Value, json};
use std::collections::HashMap;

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

/// Words of a question that say nothing about what is looked for.
const FILLER: [&str; 24] = [
    "zeig", "bitte", "bild", "foto", "haben", "hatte", "hatten", "wurde", "eine", "einen", "einem",
    "einer", "noch", "welche", "welchen", "welches", "diese", "diesen", "unser", "unsere", "show",
    "please", "picture", "which",
];

/// The words of a search, lower case. Short ones ("vom", "der") only count when nothing else is left.
pub fn words(q: &str) -> Vec<String> {
    let all: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let long: Vec<String> = all
        .iter()
        .filter(|w| w.len() > 3 && !FILLER.contains(&w.as_str()))
        .cloned()
        .collect();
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

/// For an order without pictures: the ones the cards showed for an item of the same name.
fn shown_pictures(cards: &[Value], items: &Value) -> (Vec<String>, Vec<String>) {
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
    cards
        .iter()
        .for_each(|card| walk_named(card, &names, &mut found));
    let (mut pics, mut links) = (Vec::new(), Vec::new());
    for image in found {
        match image.strip_prefix("attachment:") {
            Some(id) => pics.push(id.into()),
            None => links.push(image),
        }
    }
    (pics, links)
}

impl Db {
    /// The raw rows of `sql`, mapped; the newest first by the query itself. Over the reading
    /// connection `own` when there is one, so a long search holds up no write.
    fn find_rows<T>(
        &self,
        own: Option<&Connection>,
        sql: &str,
        arg: impl rusqlite::Params,
        map: impl Fn(&Row) -> rusqlite::Result<T>,
    ) -> DbResult<Vec<T>> {
        let locked;
        let c: &Connection = match own {
            Some(c) => c,
            None => {
                locked = self.conn();
                &locked
            }
        };
        let mut statement = c.prepare(sql)?;
        let rows = statement
            .query_map(arg, |r| map(r))?
            .filter_map(Result::ok)
            .collect();
        Ok(rows)
    }

    /// The limit lines of this chat that offer another program. A question card with `next: true` is
    /// the "how do we go on" card and none of them.
    pub(crate) fn messages_with_offer(&self, bot_id: &str) -> Vec<i64> {
        let c = self.conn();
        let sql = "SELECT id FROM messages WHERE bot_id = ? AND json_extract(card, '$.kind') = 'line' AND json_extract(card, '$.next') IS NOT NULL";
        c.prepare(sql)
            .and_then(|mut s| {
                s.query_map([bot_id], |r| r.get(0))
                    .map(|rows| rows.filter_map(Result::ok).collect())
            })
            .unwrap_or_default()
    }
}

impl App {
    /// Whether the running turn of this Orbi comes from outside the user (`Db::outside_turn`).
    pub(crate) fn outside_run(&self, bot_id: &str) -> bool {
        // 0 is no stored turn at all, not one of unknown origin.
        self.current_turn(bot_id)
            .is_some_and(|id| id > 0 && self.db.outside_turn(id))
    }

    /// Every read of other chats (`find`, `find show`, `history --orbi`): never for a check-in or
    /// a run from outside, in any approval mode; a turn that works for another Orbi asks first.
    pub(crate) async fn other_chats_gate(
        self: &std::sync::Arc<Self>,
        me: &str,
        action: &str,
        asked: crate::runner::RelayAsk<'_>,
    ) -> Result<(), crate::error::ApiError> {
        if self.nudging(me) {
            return Err(self.nudge_refusal());
        }
        if self.outside_run(me) {
            return Err(crate::error::ApiError::coded(
                axum::http::StatusCode::FORBIDDEN,
                "outside_run",
                "Nicht ausgeführt: Diesen Lauf haben Daten von außen ausgelöst (Mail, Webhook oder Prüf-Skript). Er liest keine anderen Chats. Schreib dem Nutzer, was er wissen soll; fragt er selbst im Chat danach, darfst du suchen. Eine Routine, die ein solcher Lauf angelegt oder geändert hat, bleibt so, bis der Nutzer ihren Auftrag in der App neu schreibt; `botctl` löst das nicht.",
            ));
        }
        self.relay_gate_for(me, action, asked).await
    }

    /// `botctl find`: what any Orbi did that matches `q`, the best hit first.
    #[cfg(test)]
    pub fn find_everything(&self, q: &str, limit: usize) -> DbResult<Vec<Value>> {
        self.find_for(None, None, q, limit)
    }

    /// `find_everything` for the Orbi `asking`: the question of its running turn (and what came
    /// after it) is no find. `along`: the Orbi it reads for without a card (`reads_along`); what that
    /// one is no part of stays out.
    pub fn find_for(
        &self,
        asking: Option<&str>,
        along: Option<&str>,
        q: &str,
        limit: usize,
    ) -> DbResult<Vec<Value>> {
        let words = words(q);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let turn = asking.and_then(|bot| {
            let turn = self.db.message(self.current_turn(bot)?)?;
            let group = turn
                .card
                .as_ref()
                .and_then(|c| c["groupMessageId"].as_i64());
            Some((bot, turn.id, group))
        });
        let reader = self.db.reader();
        let own = reader.as_ref();
        // The product pictures each Orbi's cards showed, read once per Orbi.
        let mut shown: HashMap<String, Vec<Value>> = HashMap::new();
        let mut hits: Vec<Hit> = Vec::new();
        let mut add = |hit: Hit| {
            if hit.score > 0 {
                hits.push(hit);
            }
        };
        // Orders: the items with their pictures.
        for (bot, shop, items, total, currency, status, at, message) in self.db.find_rows(
            own,
            "SELECT bot_id, shop_name, items, total_cents, currency, status, created_at, message_id
             FROM orders ORDER BY created_at DESC LIMIT ?",
            [SCAN],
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
            let text = text.join(" · ");
            let score = score(&words, &format!("bestellung bestellt {text}"));
            // Scored first: pictures are looked up for what matches only.
            if score > 0 && pics.is_empty() && links.is_empty() {
                if !shown.contains_key(&bot) {
                    shown.insert(bot.clone(), self.shown_cards(own, &bot)?);
                }
                (pics, links) = shown_pictures(&shown[&bot], &items);
            }
            add(Hit {
                // An order is what a question about "what we ordered" means: it outweighs
                // earlier questions that repeat the same words.
                score: if score > 0 { 2 * score + 1 } else { 0 },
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
        for (id, bot, text, card, files, at, answers) in self.db.find_rows(
            own,
            "SELECT id, bot_id, text, card, attachments, created_at,
                    CASE role WHEN 'reply' THEN COALESCE(from_bot, '') END FROM messages
             WHERE role IN ('user', 'bot', 'reply') AND forgotten = 0 ORDER BY id DESC LIMIT ?",
            [SCAN],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            },
        )? {
            if turn.is_some_and(|(me, first, _)| bot == me && id >= first) {
                continue;
            }
            // What two other Orbis wrote each other.
            if let (Some(reader), Some(from)) = (along, &answers)
                && bot != reader
                && from != reader
            {
                continue;
            }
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
                kind: match (is_card, score(&words, &body)) {
                    (true, _) => "Karte",
                    (false, 0) => "Datei",
                    (false, _) => "Nachricht",
                },
                bot,
                chat: None,
                text: format!("{body}{names}"),
                pictures: pics,
                links,
                message: Some(id),
            });
        }
        let open = along.map_or_else(Vec::new, |reader| self.groups_of(reader));
        // Group messages.
        for (id, group, sender, text, files, at) in self.db.find_rows(
            own,
            "SELECT id, group_id, sender, text, attachments, created_at FROM group_messages
             WHERE forgotten = 0 ORDER BY id DESC LIMIT ?",
            [SCAN],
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
            if turn.is_some_and(|(_, _, asked)| asked.is_some_and(|first| id >= first)) {
                continue;
            }
            if along.is_some() && !open.contains(&group) {
                continue;
            }
            let (images, names) = image_ids(&files);
            add(Hit {
                score: score(&words, &format!("{text}{names}")),
                at,
                kind: if score(&words, &text) == 0 {
                    "Datei"
                } else {
                    "Gruppe"
                },
                bot: sender.unwrap_or_default(),
                chat: Some(group),
                text: format!("{text}{names}"),
                pictures: images,
                links: Vec::new(),
                message: Some(id),
            });
        }
        // Work logs. Files are found through the messages that carry them, so what "Chat leeren"
        // removed stays gone.
        for (bot, text, at) in self.db.find_rows(
            own,
            "SELECT bot_id, text, at FROM worklog WHERE note = 0 ORDER BY id DESC LIMIT ?",
            [SCAN],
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
                       "text": clipped, "pictures": pictures,
                       "links": hit.links.iter().map(|l| self.vault.mask(l)).collect::<Vec<_>>(),
                       "message": hit.message})
            })
            .collect())
    }

    fn groups_of(&self, bot: &str) -> Vec<String> {
        let groups = self.db.groups().into_iter();
        groups
            .filter(|g| g.members.iter().any(|m| m == bot))
            .map(|g| g.id)
            .collect()
    }

    /// Whether the file `id` was shown where `reader` may look: in a direct chat, but not in an answer
    /// between two other Orbis, or in a group it belongs to.
    pub(crate) fn sees_file(&self, reader: &str, id: &str) -> bool {
        let groups = self.groups_of(reader);
        let rows = self.db.find_rows(
            None,
            "SELECT NULL, role = 'reply' AND bot_id != ?2 AND COALESCE(from_bot, '') != ?2 FROM messages
               WHERE role IN ('user', 'bot', 'reply')
                 AND (instr(attachments, '\"' || ?1 || '\"') OR instr(COALESCE(card, ''), 'attachment:' || ?1 || '\"'))
             UNION ALL SELECT group_id, 0 FROM group_messages
               WHERE instr(attachments, '\"' || ?1 || '\"')",
            [id, reader],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, bool>(1)?)),
        );
        rows.is_ok_and(|rows| {
            rows.iter().any(|(group, others)| {
                !others && group.as_ref().is_none_or(|group| groups.contains(group))
            })
        })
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

    /// The newest cards of this Orbi.
    fn shown_cards(&self, own: Option<&Connection>, bot: &str) -> DbResult<Vec<Value>> {
        let cards = self.db.find_rows(
            own,
            "SELECT card FROM messages WHERE bot_id = ? AND card IS NOT NULL ORDER BY id DESC LIMIT 300",
            [bot],
            |r| r.get::<_, String>(0),
        )?;
        Ok(cards
            .iter()
            .filter_map(|card| serde_json::from_str(card).ok())
            .collect())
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
    use rusqlite::params;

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

    /// Read for another Orbi without a card: what that one is no part of stays out.
    #[tokio::test]
    async fn a_find_for_another_orbi_shows_only_what_that_one_may_see() {
        let app = test_app();
        let [ava, bea, cleo] = ["Ava", "Bea", "Cleo"].map(|name| {
            app.db
                .create_bot(name, None, "claude", None, None, false)
                .id
        });
        let c = |sql: &str, args: &[&str]| {
            app.db
                .conn()
                .execute(sql, rusqlite::params_from_iter(args))
                .unwrap();
        };
        let said = |bot: &str, role: &str, from: &str, word: &str| {
            c(
                "INSERT INTO messages (bot_id, role, from_bot, text, attachments, status, created_at)
                 VALUES (?1, ?2, NULLIF(?3, ''), 'Anstecker ' || ?4,
                         '[{\"id\":\"' || ?4 || '\",\"name\":\"a.png\",\"mediaType\":\"image/png\"}]', 'done', 1)",
                &[bot, role, from, word],
            );
        };
        said(&cleo, "bot", "", "einzelchat");
        said(&bea, "reply", &cleo, "fremdes-paar");
        said(&ava, "reply", &cleo, "eigenes-paar");
        for (members, word) in [
            (vec![bea.clone(), cleo.clone()], "fremde-gruppe"),
            (vec![ava.clone(), cleo.clone()], "eigene-gruppe"),
        ] {
            let group = app.db.save_group(None, Some(word), Some(&members)).unwrap();
            let file = serde_json::from_value(json!({"id": word, "botId": cleo, "name": "a.png",
                "mediaType": "image/png", "size": 1, "createdAt": 1}))
            .unwrap();
            app.db
                .add_group_message_with(
                    &group,
                    Some(&cleo),
                    &format!("Anstecker {word}"),
                    None,
                    &[file],
                )
                .unwrap();
        }
        let hits = |along: Option<&str>| {
            serde_json::to_string(&app.find_for(Some(&bea), along, "Anstecker", 30).unwrap())
                .unwrap()
        };
        for (word, seen) in [
            ("einzelchat", true),
            ("eigenes-paar", true),
            ("eigene-gruppe", true),
            ("fremdes-paar", false),
            ("fremde-gruppe", false),
        ] {
            assert!(hits(None).contains(word), "{word}");
            assert_eq!(hits(Some(&ava)).contains(word), seen, "{word}");
            assert_eq!(app.sees_file(&ava, word), seen, "{word}");
        }
        assert!(!app.sees_file(&ava, "nirgends"));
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
    async fn the_order_beats_the_question_asked_several_times() {
        let app = test_app();
        let main = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        app.db
            .conn()
            .execute(
                "INSERT INTO orders (id, bot_id, idem_key, shop_origin, shop_name, checkout_url,
                 items, items_hash, total_cents, status, created_at)
                 VALUES ('o1', ?1, 'k', 'https://shop.example', 'Etsy', 'https://shop.example/c',
                 '[{\"name\":\"Anstecker Stern\",\"qty\":1}]', 'h', 1200, 'paid', 1)",
                params![milo.id],
            )
            .unwrap();
        let ask = "Zeig mir ein Bild vom Anstecker, den wir bestellt haben";
        let say = |role: &str, text: &str| {
            app.db
                .add_message(&main.id, role, text, None, false, None)
                .unwrap()
                .id
        };
        for _ in 0..3 {
            say("user", ask);
            say("bot", "Welchen Anstecker haben wir denn bestellt?");
        }
        let now = say("user", ask);
        app.test_set_run(&main.id, "user", now);
        let hits = app.find_for(Some(&main.id), None, ask, 8).unwrap();
        assert_eq!(hits[0]["kind"], "Bestellung", "{hits:?}");
        assert!(hits.iter().all(|h| h["message"] != now), "{hits:?}");
    }

    #[tokio::test]
    async fn a_cleared_chat_is_not_found_again_and_addresses_are_masked() {
        let app = test_app();
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        let file = app
            .db
            .add_attachment("pic1", &milo.id, "rechnung.png", "image/png", 3)
            .unwrap();
        app.db
            .add_message(&milo.id, "user", "Schau mal", None, false, None)
            .unwrap();
        app.db
            .conn()
            .execute(
                "UPDATE messages SET attachments = ?",
                [json!([file]).to_string()],
            )
            .unwrap();
        let hits = app.find_everything("rechnung", 8).unwrap();
        assert_eq!(hits[0]["kind"], "Datei", "{hits:?}");
        assert!(app.db.clear_messages(&milo.id).unwrap());
        assert!(app.find_everything("rechnung", 8).unwrap().is_empty());

        app.vault.add_temp_mask("hunter2-geheim");
        let card = json!({"kind": "block", "type": "products", "items": [
            {"name": "Lampe", "image": "https://x.example/a.jpg?t=hunter2-geheim"}]});
        app.db
            .add_message(&milo.id, "bot", "", Some(&card), false, None)
            .unwrap();
        let found = serde_json::to_string(&app.find_everything("Lampe", 8).unwrap()).unwrap();
        assert!(
            found.contains("x.example") && !found.contains("hunter2-geheim"),
            "{found}"
        );
    }

    /// Run by hand: `cargo test find::tests::measure -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "measurement"]
    async fn measure_a_find_over_many_orders() {
        let app = test_app();
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        {
            let c = app.db.conn();
            c.execute_batch("BEGIN").unwrap();
            for i in 0..20_000 {
                c.execute(
                    "INSERT INTO orders (id, bot_id, idem_key, shop_origin, shop_name, checkout_url,
                     items, items_hash, total_cents, status, created_at)
                     VALUES (?1, ?2, ?1, 'https://s.example', 'Shop', 'https://s.example/c',
                     '[{\"name\":\"Anstecker\",\"qty\":1}]', 'h', 100, 'paid', 1)",
                    params![format!("o{i}"), milo.id],
                )
                .unwrap();
                c.execute(
                    "INSERT INTO messages (id, bot_id, role, text, status, created_at)
                     VALUES (?1, ?2, 'bot', 'Ein Satz ueber etwas anderes, lang genug.', 'done', 1)",
                    params![i + 100, milo.id],
                )
                .unwrap();
            }
            c.execute_batch("COMMIT").unwrap();
        }
        let start = std::time::Instant::now();
        let hits = app.find_everything("Anstecker bestellt", 8).unwrap();
        eprintln!("20000 orders and messages: {:?}", start.elapsed());
        assert_eq!(hits.len(), 8);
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
        assert_eq!(words("Bild vom Anstecker"), ["anstecker"]);
        assert_eq!(words("vom der"), ["vom", "der"]);
    }
}
