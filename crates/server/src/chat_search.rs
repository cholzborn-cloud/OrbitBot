//! What an Orbi can look up of its own chat after it was summed up (`compaction.rs`, ADR 50): every
//! message and card as it stood in the chat, and the notes the summaries left in the work log. One
//! search, `botctl history --search`: forgiving with typing slips and other forms of a word, short,
//! and the newest first, so what was overturned stands below what replaced it.

use crate::db::{Db, DbResult, now};
use crate::prompt::{fold_words, one_slip, starts_near};
use crate::runner::App;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Hits without `--limit`, the most text of one, and of all together.
pub const HITS: usize = 8;
const CLIP: usize = 320;
/// A list of products or places is only of use whole.
const CARD_CLIP: usize = 1_200;
const ALL: usize = 6_000;
/// The notes one summary may leave, and the most text of one.
const NOTES: usize = 15;
const NOTE_CLIP: usize = 300;
/// The heading in a summary under which the notes stand.
pub const NOTES_HEADING: &str = "Merkzettel";

/// Fields of a card that say nothing to somebody who reads.
const SILENT: [&str; 25] = [
    "v",
    "rev",
    "kind",
    "type",
    "image",
    "images",
    "icon",
    "color",
    "id",
    "url",
    "link",
    "links",
    "href",
    "lat",
    "lon",
    "messageId",
    "turn",
    "sha1",
    "code",
    "focus",
    "day",
    "seenAt",
    "version",
    "variants",
    "map",
];

fn card_name(card: &Value) -> &str {
    let name = card["type"].as_str().or(card["kind"].as_str());
    match name.unwrap_or_default() {
        "products" => "Produkte",
        "places" => "Orte",
        "hotels" | "stays" => "Unterkünfte",
        "flights" => "Flüge",
        "weather" => "Wetter",
        "order" | "cart" => "Einkauf",
        "approval" => "Freigabe",
        "question" | "ask" => "Frage",
        "draft" => "Entwurf",
        other => other,
    }
}

fn spell(value: &Value, out: &mut String) {
    let mut part = |text: &str| {
        if !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push_str(" · ");
        }
        out.push_str(text);
    };
    match value {
        Value::String(s) if s.starts_with("http") || s.starts_with("attachment:") => {}
        Value::String(s) if !s.trim().is_empty() => part(s.trim()),
        Value::Number(n) => part(&n.to_string()),
        Value::Array(list) if list.iter().any(Value::is_object) => {
            for (i, item) in list.iter().enumerate() {
                let mut one = String::new();
                spell(item, &mut one);
                if !one.is_empty() {
                    out.push_str(&format!("\n{}. {one}", i + 1));
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| spell(v, out)),
        Value::Object(map) => {
            // Name and price first: a list may be cut.
            let first = ["title", "name", "price"];
            for key in first {
                spell(&map.get(key).cloned().unwrap_or(Value::Null), out);
            }
            for (key, v) in map {
                if !first.contains(&key.as_str()) && !SILENT.contains(&key.as_str()) {
                    spell(v, out);
                }
            }
        }
        _ => {}
    }
}

/// A card in words: what it is, and its entries in the order the user saw them.
pub fn card_words(card: &Value) -> String {
    let mut words = String::new();
    spell(card, &mut words);
    if words.trim().is_empty() {
        return String::new();
    }
    format!("[Karte {}] {}", card_name(card), words.trim())
}

/// A message as an Orbi reads it: its text, and its card in words.
pub fn with_card(text: &str, card: Option<&Value>) -> String {
    let card = card.map(card_words).unwrap_or_default();
    let card = clip_at(&card, 0, CARD_CLIP);
    match (text.trim().is_empty(), card.is_empty()) {
        (_, true) => text.to_string(),
        (true, false) => card,
        (false, false) => format!("{text}\n{card}"),
    }
}

/// One thing that can be found.
pub struct Doc {
    /// The message it is, or a note is about.
    pub id: i64,
    /// A note of the work log.
    pub note: Option<i64>,
    pub role: String,
    pub at: i64,
    pub text: String,
    pub card: String,
}

/// How well a word of the text answers a word of the search, from 0 to 1.
fn fits(wanted: &str, word: &str) -> f64 {
    if word == wanted {
        return 1.0;
    }
    let (a, b) = (wanted.chars().count(), word.chars().count());
    if a >= 3 && word.contains(wanted) {
        return 0.9;
    }
    if a >= 6 && starts_near(word, wanted) {
        return 0.8;
    }
    // "Lieferadresse" also asks for "Adresse".
    if b >= 5 && wanted.contains(word) {
        return 0.6;
    }
    if a.min(b) < 5 {
        return 0.0;
    }
    let (x, y): (Vec<char>, Vec<char>) = (wanted.chars().collect(), word.chars().collect());
    let wrong = x.iter().zip(&y).filter(|(a, b)| a != b).count();
    if one_slip(&x, &y) || a == b && wrong == 1 {
        return 0.7;
    }
    // Another form of the word: "bestellen", "Bestellung".
    let same = x.iter().zip(&y).take_while(|(a, b)| a == b).count();
    if same >= 5 && same * 10 >= a.min(b) * 6 {
        return 0.5;
    }
    0.0
}

/// The words of a search. Short ones only count when nothing else is left.
fn words_of(q: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let words = crate::find::words(q);
    words
        .iter()
        .flat_map(|w| fold_words(w).1)
        .filter(|w| seen.insert(w.clone()))
        .take(12)
        .collect()
}

/// What fits `q`, the best first: its worth and its place in `docs`.
fn ranked(q: &str, docs: &[Doc]) -> Vec<(f64, usize)> {
    let words = words_of(q);
    // The same words stand in many messages: each is compared once.
    let mut seen: HashMap<String, Vec<f64>> = HashMap::new();
    let marks: Vec<Vec<f64>> = docs
        .iter()
        .map(|doc| {
            let mut best = vec![0.0; words.len()];
            for own in fold_words(&format!("{} {}", doc.text, doc.card)).1 {
                let fit = seen
                    .entry(own)
                    .or_insert_with_key(|own| words.iter().map(|w| fits(w, own)).collect());
                for (best, fit) in best.iter_mut().zip(fit) {
                    *best = f64::max(*best, *fit);
                }
            }
            best
        })
        .collect();
    // A word that stands everywhere says little.
    let weight: Vec<f64> = (0..words.len())
        .map(|i| {
            let with = marks.iter().filter(|m| m[i] > 0.0).count().max(1);
            (1.0 + docs.len() as f64 / with as f64).ln()
        })
        .collect();
    let scores: Vec<f64> = marks
        .iter()
        .map(|m| m.iter().zip(&weight).map(|(a, b)| a * b).sum())
        .collect();
    let top = scores.iter().copied().fold(0.0, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let mut by_age: Vec<usize> = (0..docs.len()).collect();
    by_age.sort_by_key(|i| docs[*i].at);
    let mut hits: Vec<(f64, usize)> = Vec::new();
    for (place, i) in by_age.into_iter().enumerate() {
        if scores[i] >= top * 0.4 {
            // Of two that fit alike the newer one: it may have replaced the other.
            let age = (place + 1) as f64 / docs.len() as f64;
            hits.push((scores[i] + top * 0.2 * age, i));
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    hits
}

/// The best hits, the best first.
fn best(q: &str, docs: Vec<Doc>, limit: usize) -> Vec<Doc> {
    let mut places: Vec<usize> = ranked(q, &docs).into_iter().map(|(_, i)| i).collect();
    places.truncate(limit);
    let mut docs: Vec<Option<Doc>> = docs.into_iter().map(Some).collect();
    places.into_iter().filter_map(|i| docs[i].take()).collect()
}

/// At most `most` letters of `text`, from around letter `at`.
fn clip_at(text: &str, at: usize, most: usize) -> String {
    let all = text.chars().count();
    if all <= most {
        return text.to_string();
    }
    let start = at.saturating_sub(most / 3).min(all - most);
    let cut: String = text.chars().skip(start).take(most).collect();
    let (before, after) = (
        if start > 0 { "…" } else { "" },
        if start + most < all { "…" } else { "" },
    );
    format!("{before}{}{after}", cut.trim())
}

/// Where the first word of the search stands, in letters.
fn first_hit(q: &str, text: &str) -> usize {
    let words = words_of(q);
    let mut at = 0;
    for part in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let hit = fold_words(part)
            .1
            .iter()
            .any(|p| words.iter().any(|w| fits(w, p) > 0.0));
        if hit {
            return at;
        }
        at += part.chars().count();
    }
    0
}

/// The hits as `botctl history` prints them, the newest first and short enough for every search.
/// The room goes to the best ones: newer lists must not push out the one that was asked for.
fn shown(q: &str, hits: Vec<Doc>) -> Vec<Value> {
    let mut room = ALL;
    let mut out = Vec::new();
    for doc in hits {
        let day = chrono::DateTime::from_timestamp_millis(doc.at)
            .map(|at| at.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M"))
            .map_or_else(String::new, |day| day.to_string());
        let mut text = clip_at(&doc.text, first_hit(q, &doc.text), CLIP);
        if !doc.card.is_empty() {
            text = format!("{text}\n{}", clip_at(&doc.card, 0, CARD_CLIP));
        }
        let note = doc
            .note
            .map_or_else(String::new, |n| format!("Notiz n{n}: "));
        let text = format!("[{day}] {note}{}", text.trim());
        let long = text.chars().count();
        if long > room {
            continue;
        }
        room -= long;
        out.push(json!({ "id": doc.id, "role": doc.role, "text": text, "at": doc.at }));
    }
    out.sort_by_key(|hit| std::cmp::Reverse(hit["at"].as_i64()));
    out
}

/// The notes in a summary: the list under `NOTES_HEADING`, up to the next heading.
pub fn notes_in(summary: &str) -> Vec<String> {
    let mut inside = false;
    let mut notes = Vec::new();
    for line in summary.lines() {
        let line = line.trim();
        let bare = line.trim_matches(|c: char| "#*:0123456789. ".contains(c));
        if bare == NOTES_HEADING {
            inside = true;
            continue;
        }
        if !inside || line.is_empty() {
            continue;
        }
        let Some(note) = line.strip_prefix("- ").or(line.strip_prefix("* ")) else {
            inside = notes.is_empty() && !line.starts_with('#'); // a sentence above the list
            continue;
        };
        if !note.trim().is_empty() && notes.len() < NOTES {
            notes.push(clip_at(note.trim(), 0, NOTE_CLIP));
        }
    }
    notes
}

impl Db {
    /// The messages of a direct chat, oldest first: those that can be found, or the `forgotten` ones.
    fn chat_docs(&self, bot_id: &str, forgotten: bool) -> DbResult<Vec<Doc>> {
        let reader = self.reader();
        let locked;
        let c = match &reader {
            Some(own) => own,
            None => {
                locked = self.conn();
                &locked
            }
        };
        let mut s = c.prepare(
            "SELECT id, role, text, card, created_at FROM messages
             WHERE bot_id = ? AND forgotten = ? AND status_ask = 0
               AND role IN ('user', 'bot', 'reply', 'peer', 'routine', 'sent') ORDER BY id",
        )?;
        let rows = s.query_map(params![bot_id, forgotten], |r| {
            let card: Option<String> = r.get(3)?;
            let card: Option<Value> = card.and_then(|c| serde_json::from_str(&c).ok());
            // The look of a check script is part of no chat.
            let look = card
                .as_ref()
                .is_some_and(|card| card["routineCheck"] == true);
            Ok((!look).then_some(Doc {
                id: r.get(0)?,
                note: None,
                role: r.get(1)?,
                at: r.get(4)?,
                text: r.get(2)?,
                card: card.as_ref().map(card_words).unwrap_or_default(),
            }))
        })?;
        Ok(rows.filter_map(Result::ok).flatten().collect())
    }

    /// The notes of `chat` (as `sessions` names it).
    fn notes_of(&self, bot_id: &str, chat: &str) -> DbResult<Vec<Doc>> {
        let c = self.conn();
        let mut s = c.prepare(
            "SELECT id, text, at, message FROM worklog WHERE bot_id = ? AND chat = ? AND note = 1",
        )?;
        let rows = s.query_map(params![bot_id, chat], |r| {
            Ok(Doc {
                id: r.get::<_, Option<i64>>(3)?.unwrap_or_default(),
                note: Some(r.get(0)?),
                role: "notiz".into(),
                at: r.get(2)?,
                text: r.get(1)?,
                card: String::new(),
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Whether it was kept: a chat that was cleared or deleted meanwhile keeps nothing of `session`.
    fn add_note(
        &self,
        bot_id: &str,
        chat: &str,
        session: &str,
        about: Option<&Doc>,
        text: &str,
    ) -> DbResult<bool> {
        let kept = self.conn().execute(
            "INSERT INTO worklog (bot_id, chat, text, at, note, message)
             SELECT ?1, ?2, ?3, ?4, 1, ?5 WHERE EXISTS (SELECT 1 FROM chat_sessions
               WHERE bot_id = ?1 AND session_id = ?6 AND cleared = 0)",
            params![
                bot_id,
                chat,
                text,
                about.map_or_else(now, |doc| doc.at),
                about.map(|doc| doc.id),
                session
            ],
        )?;
        Ok(kept > 0)
    }

    /// Takes messages and notes of `chat` out of everything an Orbi can look up. How many there were.
    fn forget(&self, bot_id: &str, chat: &str, ids: &[i64], notes: &[i64]) -> DbResult<usize> {
        let c = self.conn();
        let mut gone = 0;
        for note in notes {
            gone += c.execute(
                "DELETE FROM worklog WHERE id = ? AND bot_id = ? AND chat = ? AND note = 1",
                params![note, bot_id, chat],
            )?;
        }
        // A group has one chat: what its other members noted about a message goes, too.
        let owner = (!chat.starts_with("group:")).then_some(bot_id);
        for id in ids {
            let of = match chat.strip_prefix("group:") {
                Some(group) => c.execute(
                    "UPDATE group_messages SET forgotten = 1 WHERE id = ? AND group_id = ?",
                    params![id, group],
                )?,
                None => c.execute(
                    "UPDATE messages SET forgotten = 1 WHERE id = ? AND bot_id = ?",
                    params![id, bot_id],
                )?,
            };
            if of > 0 {
                gone += of;
                c.execute(
                    "DELETE FROM worklog WHERE bot_id = coalesce(?, bot_id) AND chat = ? AND message = ?",
                    params![owner, chat, id],
                )?;
                // The work log quotes how the message began ("Nachricht von … „…“").
                let table = if chat.starts_with("group:") {
                    "group_messages"
                } else {
                    "messages"
                };
                let said: String = c.query_row(
                    &format!("SELECT coalesce(text, '') FROM {table} WHERE id = ?"),
                    params![id],
                    |row| row.get(0),
                )?;
                let quote = crate::adapters::short(&said);
                if !quote.is_empty() {
                    c.execute(
                        "DELETE FROM worklog WHERE bot_id = coalesce(?, bot_id) AND chat = ? AND note = 0 AND instr(text, ?) > 0",
                        params![owner, chat, format!("„{quote}“")],
                    )?;
                }
            }
        }
        Ok(gone)
    }
}

impl App {
    fn docs_of(&self, bot_id: &str, chat: &str, forgotten: bool) -> DbResult<Vec<Doc>> {
        let Some(group) = chat.strip_prefix("group:") else {
            return self.db.chat_docs(bot_id, forgotten);
        };
        let name = |sender: &Option<String>, routine: &Option<String>| match sender {
            Some(id) => self
                .db
                .bot(id)
                .map_or_else(|| "ein früherer Orbi".into(), |b| b.name),
            None => routine.clone().unwrap_or_else(|| "user".into()),
        };
        let gone = self.db.forgotten_in(group)?;
        let all = self.db.group_dialogue(group, i64::MAX, i64::MAX);
        let kept = all
            .into_iter()
            .filter(|m| gone.contains(&m.id) == forgotten);
        Ok(kept
            .map(|m| Doc {
                id: m.id,
                note: None,
                role: name(&m.sender, &m.routine),
                at: m.created_at,
                text: m.text,
                card: String::new(),
            })
            .collect())
    }

    /// The entries of the Orbi's memory file and of `USER.md`: only their start is part of the prompt.
    fn memory_docs(&self, bot_id: &str, in_group: bool) -> Vec<Doc> {
        let mut docs = Vec::new();
        for (role, path) in [
            ("gedächtnis", self.memory_file(bot_id)),
            ("nutzer", self.user_file()),
        ] {
            let Ok(text) = crate::attachments::read_plain_text(&path) else {
                continue;
            };
            let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            let at = changed
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |at| at.as_millis() as i64);
            let text = if in_group {
                crate::prompt::without_work_log(&text)
            } else {
                text
            };
            for line in text.lines().map(str::trim) {
                if !line.is_empty() && !line.starts_with('#') {
                    docs.push(Doc {
                        id: 0,
                        note: None,
                        role: role.into(),
                        at,
                        text: line.trim_start_matches("- ").into(),
                        card: String::new(),
                    });
                }
            }
        }
        docs
    }

    /// `botctl history --search`: what fits `q` in the chat (`sessions::DIRECT` or a group) of
    /// `bot_id`, before message `before`. `own`: with the notes this Orbi's summaries left.
    pub fn search_chat(
        &self,
        bot_id: &str,
        chat: &str,
        q: &str,
        before: Option<i64>,
        limit: usize,
        own: bool,
    ) -> DbResult<Vec<Value>> {
        let mut docs = self.docs_of(bot_id, chat, false)?;
        if own {
            docs.extend(self.db.notes_of(bot_id, chat)?);
            docs.extend(self.memory_docs(bot_id, chat != crate::sessions::DIRECT));
        }
        // The question that runs now is no answer to itself, also in a turn that goes on with it.
        let asks = own && chat == crate::sessions::DIRECT;
        let turn = self.current_turn(bot_id).filter(|_| asks);
        let order = self.current_order(bot_id).filter(|_| asks);
        docs.retain(|doc| doc.note.is_some() || Some(doc.id) != order);
        let until = [before, turn]
            .into_iter()
            .flatten()
            .filter(|id| *id > 0)
            .min();
        docs.retain(|doc| doc.note.is_some() || until.is_none_or(|id| doc.id < id));
        let mut hits = shown(q, best(q, docs, limit));
        for hit in &mut hits {
            hit["text"] = json!(self.vault.mask(hit["text"].as_str().unwrap_or_default()));
        }
        Ok(hits)
    }

    /// Keeps the notes of a summary, each with the day and the message it is about.
    pub(crate) fn keep_notes(
        &self,
        bot_id: &str,
        chat: &str,
        session: &str,
        summary: &str,
    ) -> DbResult<usize> {
        let notes = notes_in(summary);
        if notes.is_empty() {
            return Ok(0);
        }
        let mut known: HashSet<String> = HashSet::new();
        for old in self.db.notes_of(bot_id, chat)? {
            known.insert(old.text);
        }
        let mut docs = self.docs_of(bot_id, chat, false)?;
        let found = docs.len();
        docs.extend(self.docs_of(bot_id, chat, true)?);
        let mut kept = 0;
        for note in notes {
            let note = self.vault.mask(&note);
            if !known.insert(note.clone()) {
                continue;
            }
            // Its day is that of the message it comes from: a newer decision stands above it.
            let about = ranked(&note, &docs).first().map(|(_, i)| *i);
            // The user wanted that forgotten: a summary must not bring it back.
            if about.is_some_and(|i| i >= found) {
                continue;
            }
            let about = about.map(|i| &docs[i]);
            kept += usize::from(self.db.add_note(bot_id, chat, session, about, &note)?);
        }
        Ok(kept)
    }

    /// `botctl history forget`: "Vergiss das". The chat of the user stays as it is; the Orbi finds these
    /// messages and notes no more, and its session is summed up without them after this answer.
    pub fn forget_in_chat(&self, bot_id: &str, ids: &[i64], notes: &[i64]) -> DbResult<usize> {
        let Some(chat) = self.chat_of_run(bot_id) else {
            return Ok(0);
        };
        if chat == crate::sessions::PEER {
            return Ok(0);
        }
        let gone = self.db.forget(bot_id, &chat, ids, notes)?;
        // "Vergiss, dass ich in X wohne" says it itself.
        if chat == crate::sessions::DIRECT {
            let said = [self.current_turn(bot_id), self.current_order(bot_id)];
            let said: Vec<i64> = said.into_iter().flatten().collect();
            self.db.forget(bot_id, &chat, &said, &[])?;
        }
        self.note_forget(bot_id);
        Ok(gone)
    }
}

impl Db {
    /// The messages of a direct chat its Orbi was to forget.
    pub fn forgotten_of(&self, bot_id: &str) -> DbResult<HashSet<i64>> {
        let c = self.conn();
        let mut s = c.prepare("SELECT id FROM messages WHERE bot_id = ? AND forgotten = 1")?;
        let rows = s.query_map([bot_id], |r| r.get(0))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn forgotten_in(&self, group: &str) -> DbResult<HashSet<i64>> {
        let c = self.conn();
        let mut s =
            c.prepare("SELECT id FROM group_messages WHERE group_id = ? AND forgotten = 1")?;
        let rows = s.query_map([group], |r| r.get(0))?;
        Ok(rows.filter_map(Result::ok).collect())
    }
}

#[cfg(test)]
#[path = "chat_search_tests.rs"]
mod tests;
