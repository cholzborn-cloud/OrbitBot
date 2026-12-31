//! What the shopping track stores (ADR 29): the cart, orders with their event log, parcels and
//! watches. Everything is additive. Every change of an order is one compare-and-set
//! (`UPDATE … WHERE id = ? AND status IN (…)`) together with an `order_events` row in the same
//! transaction, so two callers at the same moment cannot both win. Card data never gets here:
//! only the vault ids and the last four digits (ADR 29 D28).

use crate::db::{Db, DbError, DbResult, found, now};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cart_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  origin TEXT NOT NULL, url TEXT NOT NULL DEFAULT '', name TEXT NOT NULL, shop TEXT NOT NULL DEFAULT '',
  variant TEXT NOT NULL DEFAULT '', qty INTEGER NOT NULL DEFAULT 1, unit_cents INTEGER NOT NULL,
  currency TEXT NOT NULL DEFAULT 'EUR', image TEXT, added_at INTEGER NOT NULL,
  UNIQUE(bot_id, origin, url, variant));
CREATE TABLE IF NOT EXISTS orders (
  id TEXT PRIMARY KEY,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  run_origin TEXT NOT NULL DEFAULT 'user', routine_id TEXT, grant_id TEXT,
  idem_key TEXT NOT NULL UNIQUE, replaces TEXT,
  shop_origin TEXT NOT NULL, shop_name TEXT NOT NULL DEFAULT '', checkout_url TEXT NOT NULL,
  items TEXT NOT NULL, items_hash TEXT NOT NULL, total_cents INTEGER NOT NULL, currency TEXT NOT NULL DEFAULT 'EUR',
  address_entry TEXT, payment_kind TEXT NOT NULL DEFAULT 'screen', payment_entry TEXT,
  gift TEXT, deliver_by TEXT, approval_id INTEGER UNIQUE, message_id INTEGER,
  status TEXT NOT NULL, attempt INTEGER NOT NULL DEFAULT 0, confirmed_by_user INTEGER NOT NULL DEFAULT 0,
  claim TEXT, order_no TEXT, carrier TEXT, tracking TEXT, error TEXT,
  created_at INTEGER NOT NULL, expires_at INTEGER, finished_at INTEGER);
CREATE INDEX IF NOT EXISTS orders_bot ON orders(bot_id, created_at);
CREATE INDEX IF NOT EXISTS orders_status ON orders(status);
CREATE TABLE IF NOT EXISTS order_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  order_id TEXT NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
  at INTEGER NOT NULL, from_status TEXT, to_status TEXT NOT NULL, actor TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS order_events_order ON order_events(order_id, id);
CREATE TABLE IF NOT EXISTS parcels (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  order_id TEXT, carrier TEXT NOT NULL, number TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'registered',
  last_event TEXT, next_poll_at INTEGER, message_id INTEGER, created_at INTEGER NOT NULL, done_at INTEGER,
  UNIQUE(bot_id, carrier, number));
CREATE INDEX IF NOT EXISTS parcels_poll ON parcels(next_poll_at) WHERE done_at IS NULL;
CREATE TABLE IF NOT EXISTS watch_state (
  routine_id TEXT PRIMARY KEY REFERENCES routines(id) ON DELETE CASCADE,
  bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  url TEXT NOT NULL, variant TEXT, below_cents INTEGER, want_available INTEGER NOT NULL DEFAULT 0,
  last_cents INTEGER, last_available INTEGER, checked_at INTEGER, next_check_at INTEGER NOT NULL DEFAULT 0,
  hits INTEGER NOT NULL DEFAULT 0, error TEXT, created_at INTEGER NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS approvals_one_order ON approvals(kind) WHERE kind LIKE 'order:%';
";

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)
}

#[derive(Debug, Clone, PartialEq)]
pub struct CartItem {
    pub id: i64,
    pub origin: String,
    pub url: String,
    pub name: String,
    pub shop: String,
    pub variant: String,
    pub qty: i64,
    pub unit_cents: i64,
    pub currency: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Order {
    pub id: String,
    pub bot_id: String,
    pub run_origin: String,
    pub routine_id: Option<String>,
    pub replaces: Option<String>,
    pub shop_origin: String,
    pub shop_name: String,
    pub checkout_url: String,
    pub items: Value,
    pub items_hash: String,
    pub total_cents: i64,
    pub currency: String,
    pub address_entry: Option<String>,
    pub payment_kind: String,
    pub payment_entry: Option<String>,
    pub gift: Option<Value>,
    pub deliver_by: Option<String>,
    pub approval_id: Option<i64>,
    pub message_id: Option<i64>,
    pub status: String,
    pub attempt: i64,
    pub confirmed_by_user: bool,
    pub claim: Option<String>,
    pub order_no: Option<String>,
    pub carrier: Option<String>,
    pub tracking: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub finished_at: Option<i64>,
}

impl Order {
    /// What the app and the Orbi may read: never a vault value.
    pub fn view(&self) -> Value {
        json!({
            "id": self.id, "botId": self.bot_id, "status": self.status, "shop": self.shop_name,
            "origin": self.shop_origin, "items": self.items, "totalCents": self.total_cents,
            "currency": self.currency, "gift": self.gift, "orderNo": self.order_no,
            "carrier": self.carrier, "tracking": self.tracking, "replaces": self.replaces,
            "confirmedByUser": self.confirmed_by_user, "error": self.error, "attempt": self.attempt,
            "claim": self.claim, "itemsHash": self.items_hash,
            "createdAt": self.created_at, "expiresAt": self.expires_at, "finishedAt": self.finished_at,
        })
    }
}

/// An order the Orbi asks for (`botctl order create`), already checked by `order::create`.
pub struct NewOrder {
    pub id: String,
    pub bot_id: String,
    pub run_origin: String,
    pub routine_id: Option<String>,
    pub idem_key: String,
    pub replaces: Option<String>,
    pub shop_origin: String,
    pub shop_name: String,
    pub checkout_url: String,
    pub items: Value,
    pub items_hash: String,
    pub total_cents: i64,
    pub currency: String,
    pub address_entry: Option<String>,
    pub payment_kind: String,
    pub payment_entry: Option<String>,
    pub gift: Option<Value>,
    pub deliver_by: Option<String>,
    pub expires_at: i64,
}

/// One compare-and-set of an order. `from` lists the states it may leave; `attempt_up` is the
/// "first and only submit" guard: it needs `attempt = 0` and makes it 1.
#[derive(Default)]
pub struct Move<'a> {
    pub from: &'a [&'a str],
    pub to: &'a str,
    pub actor: &'a str,
    pub detail: String,
    pub attempt_up: bool,
    pub confirmed: bool,
    pub order_no: Option<String>,
    pub carrier: Option<String>,
    pub tracking: Option<String>,
    pub error: Option<String>,
    pub claim: Option<String>,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parcel {
    pub id: i64,
    pub bot_id: String,
    pub order_id: Option<String>,
    pub carrier: String,
    pub number: String,
    pub status: String,
    pub last_event: Option<String>,
    pub next_poll_at: Option<i64>,
    pub message_id: Option<i64>,
    pub created_at: i64,
    pub done_at: Option<i64>,
}

impl Parcel {
    pub fn view(&self) -> Value {
        json!({
            "id": self.id, "orderId": self.order_id, "carrier": self.carrier, "number": self.number,
            "status": self.status, "lastEvent": self.last_event, "createdAt": self.created_at,
            "doneAt": self.done_at,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    pub routine_id: String,
    pub bot_id: String,
    pub url: String,
    pub variant: Option<String>,
    pub below_cents: Option<i64>,
    pub want_available: bool,
    pub last_cents: Option<i64>,
    pub last_available: Option<bool>,
    pub checked_at: Option<i64>,
    pub next_check_at: i64,
    pub hits: i64,
    pub error: Option<String>,
    pub created_at: i64,
}

impl Watch {
    pub fn view(&self) -> Value {
        json!({
            "routineId": self.routine_id, "url": self.url, "variant": self.variant,
            "belowCents": self.below_cents, "wantAvailable": self.want_available,
            "lastCents": self.last_cents, "lastAvailable": self.last_available,
            "checkedAt": self.checked_at, "hits": self.hits, "error": self.error,
        })
    }
}

pub(super) fn cart_row(r: &Row) -> rusqlite::Result<CartItem> {
    Ok(CartItem {
        id: r.get("id")?,
        origin: r.get("origin")?,
        url: r.get("url")?,
        name: r.get("name")?,
        shop: r.get("shop")?,
        variant: r.get("variant")?,
        qty: r.get("qty")?,
        unit_cents: r.get("unit_cents")?,
        currency: r.get("currency")?,
        image: r.get("image")?,
    })
}

pub(super) fn order_row(r: &Row) -> rusqlite::Result<Order> {
    let json = |col: &str| -> rusqlite::Result<Option<Value>> {
        Ok(r.get::<_, Option<String>>(col)?
            .and_then(|text| serde_json::from_str(&text).ok()))
    };
    Ok(Order {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        run_origin: r.get("run_origin")?,
        routine_id: r.get("routine_id")?,
        replaces: r.get("replaces")?,
        shop_origin: r.get("shop_origin")?,
        shop_name: r.get("shop_name")?,
        checkout_url: r.get("checkout_url")?,
        items: json("items")?.unwrap_or_else(|| json!([])),
        items_hash: r.get("items_hash")?,
        total_cents: r.get("total_cents")?,
        currency: r.get("currency")?,
        address_entry: r.get("address_entry")?,
        payment_kind: r.get("payment_kind")?,
        payment_entry: r.get("payment_entry")?,
        gift: json("gift")?,
        deliver_by: r.get("deliver_by")?,
        approval_id: r.get("approval_id")?,
        message_id: r.get("message_id")?,
        status: r.get("status")?,
        attempt: r.get("attempt")?,
        confirmed_by_user: r.get::<_, i64>("confirmed_by_user")? != 0,
        claim: r.get("claim")?,
        order_no: r.get("order_no")?,
        carrier: r.get("carrier")?,
        tracking: r.get("tracking")?,
        error: r.get("error")?,
        created_at: r.get("created_at")?,
        expires_at: r.get("expires_at")?,
        finished_at: r.get("finished_at")?,
    })
}

fn parcel_row(r: &Row) -> rusqlite::Result<Parcel> {
    Ok(Parcel {
        id: r.get("id")?,
        bot_id: r.get("bot_id")?,
        order_id: r.get("order_id")?,
        carrier: r.get("carrier")?,
        number: r.get("number")?,
        status: r.get("status")?,
        last_event: r.get("last_event")?,
        next_poll_at: r.get("next_poll_at")?,
        message_id: r.get("message_id")?,
        created_at: r.get("created_at")?,
        done_at: r.get("done_at")?,
    })
}

fn watch_row(r: &Row) -> rusqlite::Result<Watch> {
    Ok(Watch {
        routine_id: r.get("routine_id")?,
        bot_id: r.get("bot_id")?,
        url: r.get("url")?,
        variant: r.get("variant")?,
        below_cents: r.get("below_cents")?,
        want_available: r.get::<_, i64>("want_available")? != 0,
        last_cents: r.get("last_cents")?,
        last_available: r.get::<_, Option<i64>>("last_available")?.map(|v| v != 0),
        checked_at: r.get("checked_at")?,
        next_check_at: r.get("next_check_at")?,
        hits: r.get("hits")?,
        error: r.get("error")?,
        created_at: r.get("created_at")?,
    })
}

/// The `cancelled` details of an open order that was closed so that the Orbi builds its checkout again.
pub(super) const CHECKOUT_TAKEN: &str = "another checkout is open";
pub(super) const NEW_ADDRESS: &str = "another address";
pub(super) const NEW_DELIVERY: &str = "another delivery";

impl Db {
    // ------------------------------------------------------------ cart

    /// Puts an item in the cart; the same item (shop, page, variant) adds to its quantity.
    pub fn cart_add(&self, bot_id: &str, item: &CartItem) -> DbResult<CartItem> {
        Self::cart_insert(&self.conn(), bot_id, item)
    }

    /// Puts `items` in the place of the rows `before`: all of it or nothing.
    pub fn cart_swap(&self, bot_id: &str, before: &[i64], items: &[CartItem]) -> DbResult<()> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        for id in before {
            tx.execute(
                "DELETE FROM cart_items WHERE id = ? AND bot_id = ?",
                params![id, bot_id],
            )?;
        }
        for item in items {
            Self::cart_insert(&tx, bot_id, item)?;
        }
        Ok(tx.commit()?)
    }

    fn cart_insert(c: &Connection, bot_id: &str, item: &CartItem) -> DbResult<CartItem> {
        c.execute(
            "INSERT INTO cart_items (bot_id, origin, url, name, shop, variant, qty, unit_cents, currency, image, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(bot_id, origin, url, variant) DO UPDATE SET
               qty = MIN(99, qty + excluded.qty), unit_cents = excluded.unit_cents, name = excluded.name,
               image = COALESCE(excluded.image, image)",
            params![bot_id, item.origin, item.url, item.name, item.shop, item.variant, item.qty, item.unit_cents, item.currency, item.image, now()],
        )?;
        let row = c
            .query_row(
                "SELECT * FROM cart_items WHERE bot_id = ? AND origin = ? AND url = ? AND variant = ?",
                params![bot_id, item.origin, item.url, item.variant],
                cart_row,
            )
            .optional()?;
        found(row)
    }

    pub fn cart_items(&self, bot_id: &str) -> Vec<CartItem> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT * FROM cart_items WHERE bot_id = ? ORDER BY origin, id")
        else {
            return Vec::new();
        };
        s.query_map([bot_id], cart_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Sets a quantity; 0 deletes the item. `false` when the item is not in this cart.
    pub fn cart_set_qty(&self, bot_id: &str, id: i64, qty: i64) -> DbResult<bool> {
        let c = self.conn();
        let rows = if qty <= 0 {
            c.execute(
                "DELETE FROM cart_items WHERE id = ? AND bot_id = ?",
                params![id, bot_id],
            )?
        } else {
            c.execute(
                "UPDATE cart_items SET qty = ? WHERE id = ? AND bot_id = ?",
                params![qty.min(99), id, bot_id],
            )?
        };
        Ok(rows == 1)
    }

    pub fn cart_clear(&self, bot_id: &str) -> DbResult<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM cart_items WHERE bot_id = ?", [bot_id])?)
    }

    // ------------------------------------------------------------ orders

    /// Creates an order in `awaiting_approval`. A repeated `idem_key` creates nothing and gives the
    /// existing order back with `false`.
    pub fn order_insert(&self, new: &NewOrder) -> DbResult<(Order, bool)> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let rows = tx.execute(
            "INSERT OR IGNORE INTO orders (id, bot_id, run_origin, routine_id, idem_key, replaces, shop_origin, shop_name,
               checkout_url, items, items_hash, total_cents, currency, address_entry, payment_kind, payment_entry, gift,
               deliver_by, status, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 'awaiting_approval', ?19, ?20)",
            params![
                new.id, new.bot_id, new.run_origin, new.routine_id, new.idem_key, new.replaces, new.shop_origin,
                new.shop_name, new.checkout_url, new.items.to_string(), new.items_hash, new.total_cents,
                new.currency, new.address_entry, new.payment_kind, new.payment_entry,
                new.gift.as_ref().map(Value::to_string), new.deliver_by, now(), new.expires_at
            ],
        )?;
        if rows == 1 {
            tx.execute(
                "INSERT INTO order_events (order_id, at, from_status, to_status, actor, detail) VALUES (?, ?, NULL, 'awaiting_approval', ?, ?)",
                params![new.id, now(), format!("bot:{}", new.bot_id), format!("{} {}", new.total_cents, new.currency)],
            )?;
        }
        let order = tx
            .query_row(
                "SELECT * FROM orders WHERE idem_key = ?",
                [&new.idem_key],
                order_row,
            )
            .optional()?;
        tx.commit()?;
        Ok((found(order)?, rows == 1))
    }

    pub fn order(&self, id: &str) -> Option<Order> {
        self.conn()
            .query_row("SELECT * FROM orders WHERE id = ?", [id], order_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn orders_of(&self, bot_id: &str, limit: usize) -> Vec<Order> {
        let c = self.conn();
        let Ok(mut s) = c.prepare(
            "SELECT * FROM orders WHERE bot_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
        ) else {
            return Vec::new();
        };
        s.query_map(params![bot_id, limit as i64], order_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The chat cards of this kind (`payCard`, `handoff`) that belong to an order, however old they are.
    pub fn order_cards(&self, order: &Order, kind: &str) -> Vec<crate::db::Message> {
        let ids: Vec<i64> = {
            let c = self.conn();
            let Ok(mut s) = c.prepare(
                "SELECT id FROM messages WHERE bot_id = ? AND json_extract(card, '$.kind') = ?
                   AND json_extract(card, '$.orderId') = ? ORDER BY id",
            ) else {
                return Vec::new();
            };
            s.query_map(params![order.bot_id, kind, order.id], |r| r.get(0))
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default()
        };
        ids.into_iter().filter_map(|id| self.message(id)).collect()
    }

    /// Orders in these states, any Orbi (the startup sweep and the expiry tick).
    pub fn orders_in(&self, states: &[&str]) -> Vec<Order> {
        let c = self.conn();
        let Ok(mut s) = c.prepare(
            "SELECT * FROM orders WHERE status IN (SELECT value FROM json_each(?)) ORDER BY created_at",
        ) else {
            return Vec::new();
        };
        s.query_map([json!(states).to_string()], order_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The order of this Orbi the user is paying right now, unless `idem_key` is an order already there:
    /// asking again for that one only tells how it stands.
    pub fn order_in_payment(&self, bot_id: &str, idem_key: &str) -> DbResult<Option<Order>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT * FROM orders WHERE bot_id = ?1 AND status IN ('paying', 'waiting_3ds')
                   AND NOT EXISTS (SELECT 1 FROM orders WHERE idem_key = ?2)",
                params![bot_id, idem_key],
                order_row,
            )
            .optional()?)
    }

    /// The order made with this idemKey. An error is not "none": a second purchase hangs on it.
    pub fn order_by_key(&self, idem_key: &str) -> DbResult<Option<Order>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT * FROM orders WHERE idem_key = ?",
                [idem_key],
                order_row,
            )
            .optional()?)
    }

    /// Every order of this Orbi that waits for its pay card or is being paid. All of them share the
    /// Orbi's one browser. An error is not "none": money hangs on it.
    pub fn orders_open(&self, bot_id: &str) -> DbResult<Vec<Order>> {
        let c = self.conn();
        let mut s = c.prepare(
            "SELECT * FROM orders WHERE bot_id = ?
               AND status IN ('awaiting_approval', 'approved', 'paying', 'waiting_3ds') ORDER BY created_at",
        )?;
        let orders = s
            .query_map([bot_id], order_row)?
            .collect::<Result<_, _>>()?;
        Ok(orders)
    }

    /// Whether another purchase at the shop of `order` came into the Orbi's browser after `order` was
    /// made: a newer order, or an older one that was closed since and is being built again. By the
    /// ids of the events, two of them can have the same time.
    pub fn order_overtaken(&self, order: &Order) -> DbResult<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM order_events e JOIN orders o ON o.id = e.order_id
               WHERE o.bot_id = ?1 AND o.shop_origin = ?2 AND o.id != ?3
                 AND e.id > (SELECT MIN(id) FROM order_events WHERE order_id = ?3)
                 AND (e.from_status IS NULL
                   OR (e.to_status = 'cancelled' AND e.detail IN (?4, ?5, ?6))))",
            params![
                order.bot_id,
                order.shop_origin,
                order.id,
                CHECKOUT_TAKEN,
                NEW_ADDRESS,
                NEW_DELIVERY
            ],
            |r| r.get(0),
        )?)
    }

    /// The closed orders of this Orbi at this shop that it still has to build again: the [event] that
    /// names one waits or runs. An error is not "none": money hangs on it.
    pub fn orders_rebuilding(&self, bot_id: &str, origin: &str) -> DbResult<Vec<Order>> {
        let c = self.conn();
        let mut s = c.prepare(
            "SELECT * FROM orders o WHERE bot_id = ?1 AND shop_origin = ?2 AND status = 'cancelled'
               AND EXISTS (SELECT 1 FROM order_events e WHERE e.order_id = o.id AND e.to_status = 'cancelled'
                             AND e.detail IN (?3, ?4, ?5))
               AND EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = ?1 AND m.role = 'event'
                             AND m.status IN ('queued', 'running') AND instr(m.text, o.id) > 0)
             ORDER BY created_at",
        )?;
        let orders = s
            .query_map(
                params![bot_id, origin, CHECKOUT_TAKEN, NEW_ADDRESS, NEW_DELIVERY],
                order_row,
            )?
            .collect::<Result<_, _>>()?;
        Ok(orders)
    }

    /// Orders in these states whose last event is older than `before`.
    pub fn orders_idle(&self, states: &[&str], before: i64) -> Vec<Order> {
        let c = self.conn();
        let Ok(mut s) = c.prepare(
            "SELECT * FROM orders o WHERE status IN (SELECT value FROM json_each(?))
               AND COALESCE((SELECT MAX(at) FROM order_events e WHERE e.order_id = o.id), created_at) < ?
             ORDER BY created_at",
        ) else {
            return Vec::new();
        };
        s.query_map(params![json!(states).to_string(), before], order_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Whether this Orbi ordered at this shop before (for the "neuer Shop" note).
    pub fn has_order_at(&self, bot_id: &str, origin: &str, except: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM orders WHERE bot_id = ? AND shop_origin = ? AND id != ? AND status IN ('paid','shipped','out_for_delivery','delivered') LIMIT 1",
                params![bot_id, origin, except],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn order_link(
        &self,
        id: &str,
        approval_id: Option<i64>,
        message_id: Option<i64>,
    ) -> DbResult<()> {
        self.conn().execute(
            "UPDATE orders SET approval_id = COALESCE(?2, approval_id), message_id = COALESCE(?3, message_id) WHERE id = ?1",
            params![id, approval_id, message_id],
        )?;
        Ok(())
    }

    /// The compare-and-set: moves the order only when it is still in one of `m.from` (and, for
    /// `attempt_up`, has never submitted). `true` when this call won. The event row is written
    /// in the same transaction, and so is the cart of an order that becomes paid
    /// ([`cart_paid`](super::cart_paid)).
    pub fn order_move(&self, id: &str, m: &Move) -> DbResult<bool> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let before: Option<String> = tx
            .query_row("SELECT status FROM orders WHERE id = ?", [id], |r| r.get(0))
            .optional()?;
        let Some(before) = before else {
            return Ok(false);
        };
        let at = now();
        let rows = tx.execute(
            "UPDATE orders SET status = ?2,
               attempt = attempt + ?3,
               confirmed_by_user = MAX(confirmed_by_user, ?4),
               order_no = COALESCE(?5, order_no), carrier = COALESCE(?6, carrier), tracking = COALESCE(?7, tracking),
               error = COALESCE(?8, error), claim = COALESCE(?9, claim),
               finished_at = CASE WHEN ?10 THEN ?11 ELSE finished_at END
             WHERE id = ?1 AND status IN (SELECT value FROM json_each(?12)) AND (?3 = 0 OR attempt = 0)",
            params![
                id, m.to, i64::from(m.attempt_up), i64::from(m.confirmed), m.order_no, m.carrier, m.tracking,
                m.error, m.claim, m.finished, at, json!(m.from).to_string()
            ],
        )?;
        if rows == 1 {
            tx.execute(
                "INSERT INTO order_events (order_id, at, from_status, to_status, actor, detail) VALUES (?, ?, ?, ?, ?, ?)",
                params![id, at, before, m.to, m.actor, m.detail],
            )?;
            if super::cart_paid::becomes_paid(&before, m.to) {
                // The money is gone: a cart that cannot be changed never keeps the order from saying so.
                match super::cart_paid::take(&tx, id, false) {
                    Ok(true) => {
                        tx.execute(
                            "INSERT OR REPLACE INTO meta (key, value) VALUES (?, '1')",
                            [format!("cart_taken:{id}")],
                        )?;
                    }
                    Ok(false) => {}
                    Err(error) => warn!("shop", "Could not clear the cart of order {id}: {error}"),
                }
            }
        }
        tx.commit()?;
        Ok(rows == 1)
    }

    /// Whether `order_move` changed the cart for this order and nobody has said so yet; asking
    /// takes the note back.
    pub fn take_cart_note(&self, id: &str) -> bool {
        self.conn()
            .execute(
                "DELETE FROM meta WHERE key = ?",
                [format!("cart_taken:{id}")],
            )
            .is_ok_and(|rows| rows == 1)
    }

    /// Names a parcel on its order. `true` when the order showed another one, or none.
    pub fn order_tracking(&self, id: &str, carrier: &str, number: &str) -> DbResult<bool> {
        Ok(self.conn().execute(
            "UPDATE orders SET carrier = ?2, tracking = ?3
             WHERE id = ?1 AND (carrier IS NOT ?2 OR tracking IS NOT ?3)",
            params![id, carrier, number],
        )? == 1)
    }

    /// The user tapped "Fertig": a flag, no state change. `true` when the order is paying or waits for 3-D Secure.
    pub fn order_confirm(&self, id: &str) -> DbResult<bool> {
        let guard = self.conn();
        let tx = guard.unchecked_transaction()?;
        let rows = tx.execute(
            "UPDATE orders SET confirmed_by_user = 1 WHERE id = ? AND status IN ('paying', 'waiting_3ds')",
            [id],
        )?;
        if rows == 1 {
            tx.execute(
                "INSERT INTO order_events (order_id, at, from_status, to_status, actor, detail) VALUES (?, ?, 'paying', 'paying', 'user', 'Fertig')",
                params![id, now()],
            )?;
        }
        tx.commit()?;
        Ok(rows == 1)
    }

    /// Orders of this Orbi the user said "Erledigt" to before `turn` began, that nobody reported and
    /// that no waiting or running [event] names any more.
    pub fn orders_unreported(&self, bot_id: &str, turn: i64) -> Vec<Order> {
        let c = self.conn();
        let Ok(mut s) = c.prepare(
            "SELECT * FROM orders o WHERE bot_id = ?1 AND confirmed_by_user = 1 AND status IN ('paying', 'waiting_3ds')
               AND NOT EXISTS (SELECT 1 FROM order_events e WHERE e.order_id = o.id AND e.actor = 'user' AND e.detail = 'Fertig' AND e.at > ?2)
               AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = ?1 AND m.role = 'event'
                                 AND m.status IN ('queued', 'running') AND instr(m.text, o.id) > 0)
             ORDER BY created_at",
        ) else {
            return Vec::new();
        };
        s.query_map(params![bot_id, turn], order_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Notes that the Orbi was asked for its report. `true` only the first time after an "Erledigt".
    pub fn order_ask_report(&self, id: &str) -> DbResult<bool> {
        Ok(self.conn().execute(
            "INSERT INTO order_events (order_id, at, from_status, to_status, actor, detail)
             SELECT id, ?2, status, status, 'server', 'asked for the report' FROM orders o
             WHERE id = ?1 AND confirmed_by_user = 1 AND status IN ('paying', 'waiting_3ds')
               AND NOT EXISTS (SELECT 1 FROM order_events e WHERE e.order_id = o.id AND e.detail = 'asked for the report'
                                 AND e.id > (SELECT COALESCE(MAX(id), 0) FROM order_events t
                                             WHERE t.order_id = o.id AND t.actor = 'user' AND t.detail = 'Fertig'))",
            params![id, now()],
        )? == 1)
    }

    /// An unclear order of this Orbi at this shop with one of these articles, while the user has written
    /// nothing since it became unclear: whether it was bought is still open.
    pub fn order_unclear(
        &self,
        bot_id: &str,
        origin: &str,
        names: &[&str],
    ) -> DbResult<Option<Order>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT * FROM orders o WHERE bot_id = ?1 AND shop_origin = ?2 AND status = 'unknown'
                   AND EXISTS (SELECT 1 FROM json_each(o.items) i, json_each(?3) n
                               WHERE lower(trim(json_extract(i.value, '$.name'))) = lower(trim(n.value)))
                   AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = ?1 AND m.role = 'user'
                                     AND m.created_at > COALESCE(o.finished_at, o.created_at))
                 ORDER BY created_at DESC LIMIT 1",
                params![bot_id, origin, json!(names).to_string()],
                order_row,
            )
            .optional()?)
    }

    /// The bank still waits although the user tapped "Fertig": that tap no longer counts. `true` when
    /// there was one.
    pub fn order_unconfirm(&self, id: &str) -> DbResult<bool> {
        Ok(self.conn().execute(
            "UPDATE orders SET confirmed_by_user = 0 WHERE id = ? AND status = 'waiting_3ds' AND confirmed_by_user = 1",
            [id],
        )? == 1)
    }

    /// Records the Orbi's claim without moving the order (it only counts with the user's Fertig).
    pub fn order_note_claim(&self, id: &str, claim: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE orders SET claim = ? WHERE id = ?",
            params![claim, id],
        )?;
        Ok(())
    }

    pub fn order_events(&self, id: &str) -> Vec<Value> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT at, from_status, to_status, actor, detail FROM order_events WHERE order_id = ? ORDER BY id") else {
            return Vec::new();
        };
        s.query_map([id], |r| {
            Ok(json!({
                "at": r.get::<_, i64>(0)?, "from": r.get::<_, Option<String>>(1)?,
                "to": r.get::<_, String>(2)?, "actor": r.get::<_, String>(3)?, "detail": r.get::<_, String>(4)?,
            }))
        })
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
    }

    // ------------------------------------------------------------ parcels

    pub fn parcel_upsert(
        &self,
        bot_id: &str,
        order_id: Option<&str>,
        carrier: &str,
        number: &str,
    ) -> DbResult<Parcel> {
        let c = self.conn();
        c.execute(
            "INSERT INTO parcels (bot_id, order_id, carrier, number, next_poll_at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(bot_id, carrier, number) DO UPDATE SET order_id = COALESCE(order_id, excluded.order_id)",
            params![bot_id, order_id, carrier, number, now()],
        )?;
        found(
            c.query_row(
                "SELECT * FROM parcels WHERE bot_id = ? AND carrier = ? AND number = ?",
                params![bot_id, carrier, number],
                parcel_row,
            )
            .optional()?,
        )
    }

    pub fn parcels_of(&self, bot_id: &str) -> Vec<Parcel> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT * FROM parcels WHERE bot_id = ? ORDER BY id DESC") else {
            return Vec::new();
        };
        s.query_map([bot_id], parcel_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn parcel(&self, id: i64) -> Option<Parcel> {
        self.conn()
            .query_row("SELECT * FROM parcels WHERE id = ?", [id], parcel_row)
            .optional()
            .ok()
            .flatten()
    }

    pub fn parcel_update(
        &self,
        id: i64,
        status: &str,
        last_event: Option<&str>,
        done: bool,
        next_poll_at: Option<i64>,
    ) -> DbResult<()> {
        self.conn().execute(
            "UPDATE parcels SET status = ?2, last_event = COALESCE(?3, last_event),
               done_at = CASE WHEN ?4 THEN ?5 ELSE done_at END, next_poll_at = ?6 WHERE id = ?1",
            params![id, status, last_event, done, now(), next_poll_at],
        )?;
        Ok(())
    }

    /// Stops tracking.
    pub fn parcel_delete(&self, bot_id: &str, id: i64) -> DbResult<bool> {
        Ok(self.conn().execute(
            "DELETE FROM parcels WHERE id = ? AND bot_id = ?",
            params![id, bot_id],
        )? == 1)
    }

    pub fn parcels_due(&self, at: i64) -> Vec<Parcel> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT * FROM parcels WHERE done_at IS NULL AND next_poll_at IS NOT NULL AND next_poll_at <= ? ORDER BY id") else {
            return Vec::new();
        };
        s.query_map([at], parcel_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    // ------------------------------------------------------------ watches

    pub fn watch_count(&self) -> i64 {
        self.conn()
            .query_row("SELECT COUNT(*) FROM watch_state", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn watch_put(&self, w: &Watch) -> DbResult<()> {
        self.conn().execute(
            "INSERT INTO watch_state (routine_id, bot_id, url, variant, below_cents, want_available, next_check_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(routine_id) DO UPDATE SET url = excluded.url, variant = excluded.variant,
               below_cents = excluded.below_cents, want_available = excluded.want_available",
            params![w.routine_id, w.bot_id, w.url, w.variant, w.below_cents, w.want_available, w.next_check_at, w.created_at],
        )?;
        Ok(())
    }

    /// Whether the routine still has a page to check (`DELETE /watches/{id}` takes it away).
    pub fn watch_exists(&self, routine_id: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM watch_state WHERE routine_id = ?",
                [routine_id],
                |_| Ok(()),
            )
            .is_ok()
    }

    pub fn watches_of(&self, bot_id: &str) -> Vec<Watch> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT * FROM watch_state WHERE bot_id = ? ORDER BY created_at")
        else {
            return Vec::new();
        };
        s.query_map([bot_id], watch_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn watches_due(&self, at: i64) -> Vec<Watch> {
        let c = self.conn();
        let Ok(mut s) =
            // A paused watch is not checked at all: its state stays, so a hit is still new later.
            c.prepare("SELECT * FROM watch_state WHERE next_check_at <= ? AND routine_id IN (SELECT id FROM routines WHERE enabled = 1) ORDER BY next_check_at")
        else {
            return Vec::new();
        };
        s.query_map([at], watch_row)
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Stores the result of one check. `hit` counts one more.
    pub fn watch_checked(
        &self,
        routine_id: &str,
        cents: Option<i64>,
        available: Option<bool>,
        hit: bool,
        error: Option<&str>,
        next_check_at: i64,
    ) -> DbResult<()> {
        self.conn().execute(
            "UPDATE watch_state SET last_cents = COALESCE(?2, last_cents), last_available = COALESCE(?3, last_available),
               checked_at = ?4, hits = hits + ?5, error = ?6, next_check_at = ?7 WHERE routine_id = ?1",
            params![routine_id, cents, available, now(), i64::from(hit), error, next_check_at],
        )?;
        Ok(())
    }

    pub fn watch_delete(&self, routine_id: &str) -> DbResult<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM watch_state WHERE routine_id = ?", [routine_id])?
            == 1)
    }
}

impl From<rusqlite::Error> for crate::error::ApiError {
    fn from(error: rusqlite::Error) -> Self {
        DbError::from(error).into()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn new_order(bot: &str, key: &str) -> NewOrder {
        NewOrder {
            id: crate::short_id(),
            bot_id: bot.into(),
            run_origin: "user".into(),
            routine_id: None,
            idem_key: key.into(),
            replaces: None,
            shop_origin: "https://shop.example".into(),
            shop_name: "shop.example".into(),
            checkout_url: "https://shop.example/checkout".into(),
            items: json!([{"name": "Kaffee", "qty": 1}]),
            items_hash: "h".into(),
            total_cents: 1290,
            currency: "EUR".into(),
            address_entry: None,
            payment_kind: "screen".into(),
            payment_entry: None,
            gift: None,
            deliver_by: None,
            expires_at: now() + 900_000,
        }
    }

    fn db_with_bot() -> (Db, String) {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        let bot = db.create_bot("Orbi", None, "claude", None, None, true);
        (db, bot.id)
    }

    #[test]
    fn two_parallel_moves_exactly_one_wins() {
        let (db, bot) = db_with_bot();
        let (order, created) = db.order_insert(&new_order(&bot, "k1")).unwrap();
        assert!(created);
        let db = std::sync::Arc::new(db);
        let wins: usize = (0..8)
            .map(|n| {
                let (db, id) = (db.clone(), order.id.clone());
                std::thread::spawn(move || {
                    db.order_move(
                        &id,
                        &Move {
                            from: &["awaiting_approval"],
                            to: "approved",
                            actor: &format!("t{n}"),
                            ..Default::default()
                        },
                    )
                    .unwrap()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| usize::from(h.join().unwrap()))
            .sum();
        assert_eq!(wins, 1);
        assert_eq!(db.order_events(&order.id).len(), 2, "creation and one move");
    }

    #[test]
    fn one_submit_only() {
        let (db, bot) = db_with_bot();
        let (order, _) = db.order_insert(&new_order(&bot, "k2")).unwrap();
        let pay = Move {
            from: &["awaiting_approval", "approved", "paying"],
            to: "paying",
            actor: "t",
            attempt_up: true,
            ..Default::default()
        };
        assert!(db.order_move(&order.id, &pay).unwrap());
        assert!(
            !db.order_move(&order.id, &pay).unwrap(),
            "a second submit is refused"
        );
        assert_eq!(db.order(&order.id).unwrap().attempt, 1);
    }

    #[test]
    fn a_repeated_idem_key_returns_the_same_order() {
        let (db, bot) = db_with_bot();
        let (first, created) = db.order_insert(&new_order(&bot, "same")).unwrap();
        let (second, again) = db.order_insert(&new_order(&bot, "same")).unwrap();
        assert!(created && !again);
        assert_eq!(first.id, second.id);
        assert_eq!(db.orders_of(&bot, 10).len(), 1);
    }

    #[test]
    fn an_article_that_cannot_take_the_place_of_another_leaves_it_there() {
        let (db, bot) = db_with_bot();
        let item = |shop: &str, cents: i64| CartItem {
            id: 0,
            origin: "https://shop.example".into(),
            url: "https://shop.example/p/1".into(),
            name: "Kaffee".into(),
            shop: shop.into(),
            variant: String::new(),
            qty: 3,
            unit_cents: cents,
            currency: "EUR".into(),
            image: None,
        };
        let old = db.cart_add(&bot, &item("Otto", 1290)).unwrap();
        // The disk is full, or the like: the new row cannot be written.
        db.conn()
            .execute_batch(
                "CREATE TRIGGER full BEFORE INSERT ON cart_items WHEN NEW.shop = 'Saturn'
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();
        assert!(
            db.cart_swap(&bot, &[old.id], &[item("Saturn", 990)])
                .is_err()
        );
        let rows = db.cart_items(&bot);
        assert_eq!((rows.len(), rows[0].qty), (1, 3));
        db.cart_swap(&bot, &[old.id], &[item("Amazon", 990)])
            .unwrap();
        assert_eq!(db.cart_items(&bot)[0].shop, "Amazon");
    }

    #[test]
    fn the_cart_adds_the_same_item_and_a_quantity_of_zero_deletes() {
        let (db, bot) = db_with_bot();
        let item = CartItem {
            id: 0,
            origin: "https://shop.example".into(),
            url: "https://shop.example/p/1".into(),
            name: "Kaffee".into(),
            shop: "shop.example".into(),
            variant: String::new(),
            qty: 1,
            unit_cents: 1290,
            currency: "EUR".into(),
            image: None,
        };
        db.cart_add(&bot, &item).unwrap();
        let again = db.cart_add(&bot, &item).unwrap();
        assert_eq!(again.qty, 2);
        assert_eq!(db.cart_items(&bot).len(), 1);
        assert!(db.cart_set_qty(&bot, again.id, 5).unwrap());
        assert_eq!(db.cart_items(&bot)[0].qty, 5);
        assert!(db.cart_set_qty(&bot, again.id, 0).unwrap());
        assert!(db.cart_items(&bot).is_empty());
        assert!(!db.cart_set_qty(&bot, again.id, 1).unwrap());
    }

    #[test]
    fn a_second_order_card_for_one_order_cannot_exist() {
        let (db, bot) = db_with_bot();
        db.add_approval(&bot, "geld", "order:abc", "x", None, "user", None)
            .unwrap();
        assert!(
            db.add_approval(&bot, "geld", "order:abc", "x", None, "user", None)
                .is_err()
        );
        assert!(
            db.add_approval(&bot, "geld", "order:def", "x", None, "user", None)
                .is_ok()
        );
    }
}
