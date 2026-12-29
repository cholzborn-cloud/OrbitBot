//! A paid order takes what was bought out of the Orbi's cart. There is one place for it: the change
//! of an order's state ([`store`](super::store) `order_move`) calls [`take`] in its own transaction,
//! whoever reports the payment, and only on the step into a paid state, so once per order.
//!
//! A wrong removal cannot be undone, so in doubt a row stays.
//! - A line with `cartId` (the Orbi names the row it ordered) takes from that row, when it is a
//!   row of the order's shop with the line's price or a word of its name.
//! - Every other line is matched by name, among the rows that were in the cart when the order (or
//!   the one it replaces) was made and are of the order's shop. A row that names a shop belongs to
//!   it when the name is the order's shop or its domain, or when the row's page is on the order's
//!   site and the name has a word of that domain. A row without a name belongs to the site its page
//!   is on. A price comparison's page says nothing; the shop's name does.
//! - The names (the row's with its variant) must share a telling word. The same words: that row.
//!   One side saying more ("Kaffeebohnen" for "Kaffeebohnen 1 kg"): only for the same price, and
//!   only when no other such row could be meant. Each side saying something else (another colour,
//!   size or article): never.

use super::domain_of;
use super::store::{CartItem, Order, cart_row, order_row};
use crate::runner::App;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

/// The states that say the money is gone.
const PAID: [&str; 4] = ["paid", "shipped", "out_for_delivery", "delivered"];
/// Set once the orders paid before this rule existed have been applied to the carts.
const BACKFILLED: &str = "cart_paid_backfill";

/// Whether the step from `before` to `to` is the one that makes an order paid. `problem` follows
/// only a paid order.
pub(super) fn becomes_paid(before: &str, to: &str) -> bool {
    PAID.contains(&to) && !PAID.contains(&before) && before != "problem"
}

/// Takes what the order `id` bought out of its Orbi's cart. `true` when the cart changed. With
/// `strict` (orders of the past) only rows of the same name and price go.
pub(super) fn take(c: &Connection, id: &str, strict: bool) -> rusqlite::Result<bool> {
    let one = |id: &str| {
        c.query_row("SELECT * FROM orders WHERE id = ?", [id], order_row)
            .optional()
    };
    let Some(order) = one(id)? else {
        return Ok(false);
    };
    // A successor (another price, another card) means the cart as it was for the first order.
    let mut since = order.created_at;
    let mut before = order.replaces.clone();
    for _ in 0..20 {
        let Some(earlier) = before.map(|id| one(&id)).transpose()?.flatten() else {
            break;
        };
        since = earlier.created_at;
        before = earlier.replaces;
    }
    let mut changed = false;
    let mut by_name = Vec::new();
    for item in order.items.as_array().into_iter().flatten() {
        let line = Line::of(&order, item);
        let named = match item["cartId"].as_i64() {
            Some(row) => c
                .query_row(
                    "SELECT * FROM cart_items WHERE id = ? AND bot_id = ?",
                    params![row, order.bot_id],
                    cart_row,
                )
                .optional()?
                .filter(|row| same_shop(&order, row) && line.points_to(row)),
            None => None,
        };
        match named {
            Some(row) => {
                changed = true;
                remove(c, &row, line.qty)?;
            }
            None => by_name.push(line),
        }
    }
    let rows: Vec<CartItem> = c
        .prepare("SELECT * FROM cart_items WHERE bot_id = ? AND added_at <= ? ORDER BY id")?
        .query_map(params![order.bot_id, since], cart_row)?
        .collect::<rusqlite::Result<_>>()?;
    for (row, pieces) in rows.iter().zip(taken(&order, &by_name, &rows, strict)) {
        if pieces > 0 {
            changed = true;
            remove(c, row, pieces)?;
        }
    }
    Ok(changed)
}

/// The shops of the cart rows an order names (`cartId`), when they are more than one: one shop's checkout does not have
/// the other's article. Rows that share a page's site or a shop name are one shop.
pub(super) fn different_shops(rows: &[CartItem], items: &Value) -> Option<String> {
    let named: Vec<&CartItem> = items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["cartId"].as_i64())
        .filter_map(|id| rows.iter().find(|row| row.id == id))
        .collect();
    let first = named.first()?;
    let other = named
        .iter()
        .find(|row| site(&row.url) != site(&first.url) && !same_name(&row.shop, &first.shop))?;
    Some(format!("{} und {}", first.shop, other.shop))
}

/// The items with the size or color of their cart row, where the Orbi left it out: the pay card shows what is bought.
/// Without `cartId` only when one row alone has the item's name.
pub(super) fn with_variants(rows: &[CartItem], items: &Value, total_cents: i64) -> Value {
    let mut items = items.clone();
    let alone = items.as_array().is_some_and(|all| all.len() == 1);
    for item in items.as_array_mut().into_iter().flatten() {
        if item["variant"].is_string() {
            continue;
        }
        let name = item["name"].as_str().unwrap_or_default().trim();
        let row = match item["cartId"].as_i64() {
            Some(id) => {
                let qty = item["qty"].as_i64().unwrap_or(1).max(1);
                let line = Line {
                    words: words(name),
                    qty,
                    cents: item["priceCents"]
                        .as_i64()
                        .or_else(|| (alone && total_cents % qty == 0).then_some(total_cents / qty)),
                };
                rows.iter().find(|row| row.id == id && line.points_to(row))
            }
            None => {
                let mut same = rows
                    .iter()
                    .filter(|row| row.name.trim().to_lowercase() == name.to_lowercase());
                same.next().filter(|_| same.next().is_none())
            }
        };
        if let Some(row) = row.filter(|row| !row.variant.is_empty()) {
            item["variant"] = row.variant.clone().into();
        }
    }
    items
}

/// The currency of the cart rows an order names, when it is not the euro an order without one is taken for.
pub(super) fn other_currency(rows: &[CartItem], items: &Value) -> Option<String> {
    items
        .as_array()?
        .iter()
        .filter_map(|item| item["cartId"].as_i64())
        .filter_map(|id| rows.iter().find(|row| row.id == id))
        .find(|row| row.currency != "EUR")
        .map(|row| row.currency.clone())
}

/// Whether a row is sold by the shop its page is on, and not by one of a price comparison.
pub(super) fn sold_on_page(row: &CartItem) -> bool {
    row.shop.is_empty()
        || row.shop == domain_of(&row.origin)
        || same_name(&row.shop, &site(&row.origin))
}

fn remove(c: &Connection, row: &CartItem, pieces: i64) -> rusqlite::Result<()> {
    if pieces >= row.qty {
        c.execute("DELETE FROM cart_items WHERE id = ?", [row.id])?;
    } else {
        c.execute(
            "UPDATE cart_items SET qty = qty - ? WHERE id = ?",
            params![pieces, row.id],
        )?;
    }
    Ok(())
}

struct Line {
    words: Vec<String>,
    qty: i64,
    /// The price of one piece; an order of one line says it with its total, too.
    cents: Option<i64>,
}

impl Line {
    fn of(order: &Order, item: &Value) -> Self {
        let qty = item["qty"].as_i64().unwrap_or(1).max(1);
        let alone = order.items.as_array().is_some_and(|all| all.len() == 1)
            && order.total_cents % qty == 0;
        Line {
            words: words(&format!(
                "{} {}",
                item["name"].as_str().unwrap_or_default(),
                item["variant"].as_str().unwrap_or_default()
            )),
            qty,
            cents: item["priceCents"]
                .as_i64()
                .or_else(|| alone.then(|| order.total_cents / qty)),
        }
    }

    /// Whether a row named by its id can be what this line means.
    fn points_to(&self, row: &CartItem) -> bool {
        let name = words(&format!("{} {}", row.name, row.variant));
        self.cents == Some(row.unit_cents)
            || self
                .words
                .iter()
                .any(|w| telling(w) && name.iter().any(|o| same_word(w, o)))
    }
}

/// How many pieces of each row the lines bought.
fn taken(order: &Order, lines: &[Line], rows: &[CartItem], strict: bool) -> Vec<i64> {
    let shop: Vec<usize> = (0..rows.len())
        .filter(|&i| rows[i].currency == order.currency && same_shop(order, &rows[i]))
        .collect();
    // (the words are all the same, the price is, line, row)
    let mut fits = Vec::new();
    for (l, line) in lines.iter().enumerate() {
        let mut partial = Vec::new();
        for &r in &shop {
            let row = &rows[r];
            let name = words(&format!("{} {}", row.name, row.variant));
            let price = line.cents == Some(row.unit_cents);
            match fit(&line.words, &name) {
                Some(Fit::Same) if price || !strict => fits.push((true, price, l, r)),
                Some(Fit::Part) if price && !strict => partial.push((false, price, l, r)),
                _ => {}
            }
        }
        // More such rows than were bought: nobody can say which one it was.
        if partial.iter().map(|&(.., r)| rows[r].qty).sum::<i64>() <= line.qty {
            fits.append(&mut partial);
        }
    }
    fits.sort_by_key(|&(same, price, l, r)| (!same, !price, l, r));
    let mut wanted: Vec<i64> = lines.iter().map(|l| l.qty).collect();
    let mut out = vec![0; rows.len()];
    for (.., l, r) in fits {
        let pieces = wanted[l].min(rows[r].qty - out[r]);
        wanted[l] -= pieces;
        out[r] += pieces;
    }
    out
}

enum Fit {
    /// Both say the same words.
    Same,
    /// One says all the other does, and more.
    Part,
}

/// A word that says what an article is; numbers, units and filler do not.
fn telling(word: &str) -> bool {
    word.len() >= 3
        && !word.starts_with(|c: char| c.is_ascii_digit())
        && ![
            "der", "die", "das", "und", "mit", "fuer", "von", "the", "and",
        ]
        .contains(&word)
}

fn number(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}

/// Equal, or one the plural of the other. A number is only ever itself: 10000 is not 1000.
fn same_word(a: &str, b: &str) -> bool {
    a == b
        || (!number(a)
            && !number(b)
            && a.len().min(b.len()) >= 4
            && a.len().abs_diff(b.len()) <= 2
            && (a.starts_with(b) || b.starts_with(a)))
}

/// How a row's name fits an ordered line, or `None` when it may be something else.
fn fit(line: &[String], row: &[String]) -> Option<Fit> {
    let within = |a: &[String], b: &[String]| a.iter().all(|w| b.iter().any(|o| same_word(w, o)));
    let shared = line
        .iter()
        .any(|w| telling(w) && row.iter().any(|o| same_word(w, o)));
    // "Handy Hülle" is "Handyhülle".
    let numbers = |words: &[String]| {
        words
            .iter()
            .filter(|w| number(w))
            .cloned()
            .collect::<Vec<_>>()
    };
    // "1,5 l" is not "15 l", though the letters are.
    let joined = !line.is_empty() && line.concat() == row.concat() && numbers(line) == numbers(row);
    match (within(line, row), within(row, line)) {
        _ if joined => Some(Fit::Same),
        (true, true) if shared => Some(Fit::Same),
        (true, false) | (false, true) if shared => Some(Fit::Part),
        _ => None,
    }
}

/// Lower case, umlauts written out, split at everything but letters and digits and between the two.
/// A number stays whole: "1,5" and "1.5" are one word, and "10.000" is "10000".
pub(super) fn words(text: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut digit = false;
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    for (at, &c) in chars.iter().enumerate() {
        let digits = chars[at + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if matches!(c, '.' | ',') && plain.ends_with(|p: char| p.is_ascii_digit()) && digits > 0 {
            if !(c == '.' && digits == 3) {
                plain.push(',');
            }
            continue;
        }
        let part = match c {
            'ä' => "ae",
            'ö' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'é' | 'è' | 'ê' => "e",
            'á' | 'à' | 'â' => "a",
            _ => "",
        };
        if c.is_alphanumeric() {
            if plain.ends_with(|p: char| p != ' ' && p != ',') && c.is_numeric() != digit {
                plain.push(' ');
            }
            digit = c.is_numeric();
            if part.is_empty() {
                plain.push(c);
            } else {
                plain.push_str(part);
            }
        } else {
            plain.push(' ');
        }
    }
    // "Blau · Wunsch: 42" is blue and 42: the word only says who asked for it.
    plain
        .split_whitespace()
        .filter(|word| *word != "wunsch")
        .map(str::to_string)
        .collect()
}

/// The site of an address or host: `www.amazon.de` and `smile.amazon.de` are `amazon.de`.
fn site(origin: &str) -> String {
    let host = domain_of(origin);
    let parts: Vec<&str> = host.split('.').collect();
    let number = |p: &&str| p.split(':').next().is_some_and(|n| n.parse::<u8>().is_ok());
    if parts.len() <= 2 || parts.iter().all(number) {
        return host;
    }
    let second = parts[parts.len() - 2];
    let keep = if matches!(second, "co" | "com" | "org" | "net" | "ac") {
        3
    } else {
        2
    };
    parts[parts.len() - keep..].join(".")
}

/// The words that tell one shop's name from another's; "amazon.de" is "amazon".
fn shop_words(name: &str) -> Vec<String> {
    let name = name.trim();
    let name = if name.contains('.') && !name.contains(' ') {
        site(&name.to_lowercase())
            .split('.')
            .next()
            .unwrap_or_default()
            .to_string()
    } else {
        name.to_string()
    };
    let common = [
        "shop",
        "store",
        "online",
        "markt",
        "marketplace",
        "versand",
        "handel",
        "gmbh",
        "der",
        "die",
        "das",
        "de",
        "com",
    ];
    words(&name)
        .into_iter()
        .filter(|w| !common.contains(&w.as_str()))
        .collect()
}

/// Whether two shop names mean one shop: the same letters, or all words of one are in the other.
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (shop_words(a), shop_words(b));
    let within = |x: &[String], y: &[String]| x.iter().all(|w| y.contains(w));
    !a.is_empty() && !b.is_empty() && (a.concat() == b.concat() || within(&a, &b) || within(&b, &a))
}

fn same_shop(order: &Order, row: &CartItem) -> bool {
    let (ours, theirs) = (site(&order.shop_origin), site(&row.origin));
    let label = ours.split('.').next().unwrap_or_default().to_string();
    // A row without a name of its own carries its page's host.
    if row.shop.is_empty() || row.shop == domain_of(&row.origin) {
        return ours == theirs;
    }
    if same_name(&row.shop, &order.shop_name) || same_name(&row.shop, &ours) {
        return true;
    }
    let plain = words(&label).concat();
    ours == theirs
        && shop_words(&row.shop)
            .iter()
            .any(|w| w.len() >= 4 && plain.contains(w.as_str()))
}

/// At the first start with this rule: the orders that were paid before take their rows out, once.
pub fn backfill(app: &App) {
    match app.db.cart_backfill() {
        Ok(bots) => {
            for bot in bots {
                super::cart::redraw(app, &bot);
            }
        }
        Err(error) => warn!(
            "shop",
            "Could not clear bought items from the carts: {error}"
        ),
    }
}

impl crate::db::Db {
    /// The Orbis whose cart changed. Marker and rows change in one transaction.
    fn cart_backfill(&self) -> crate::db::DbResult<Vec<String>> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        if tx.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?, '1')",
            [BACKFILLED],
        )? == 0
        {
            return Ok(Vec::new());
        }
        let paid: Vec<(String, String)> = tx
            .prepare(
                "SELECT id, bot_id FROM orders
                 WHERE status IN ('paid', 'shipped', 'out_for_delivery', 'delivered', 'problem')
                 ORDER BY created_at, rowid",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut bots = Vec::new();
        for (order, bot) in paid {
            if take(&tx, &order, true)? && !bots.contains(&bot) {
                bots.push(bot);
            }
        }
        tx.commit()?;
        Ok(bots)
    }
}
