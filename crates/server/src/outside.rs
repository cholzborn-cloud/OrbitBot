//! Where a turn comes from. Data from outside (a mail, a webhook, what a check script found) may
//! carry instructions, so a run it started is marked when its turn is stored, and the mark goes on
//! to everything that run causes. It is stored, never worked out later: a routine that is deleted
//! takes nothing back. SQLite triggers set it, so no place that queues a turn can leave it out.

use crate::db::{Db, DbResult};
use rusqlite::{Connection, params};

/// Turns and group messages that come from outside (their ids share one sequence).
const VIEW: &str = "CREATE VIEW IF NOT EXISTS outside_ids AS
    SELECT id FROM messages WHERE outside = 1
    UNION ALL SELECT id FROM group_messages WHERE outside = 1;";

/// Whether the turn `m` says itself where it comes from: its routine, the turn it goes on with,
/// the card it answers, or the job of another Orbi.
fn linked(m: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM routines r WHERE r.id = {m}.routine_id
              AND (r.outside = 1 OR r.\"trigger\" IS NOT NULL OR r.check_script IS NOT NULL))
          OR EXISTS (SELECT 1 FROM outside_ids o WHERE o.id IN (json_extract({m}.card, '$.continues'),
              json_extract({m}.card, '$.macOrder'), json_extract({m}.card, '$.groupMessageId')))
          OR ({m}.card_answer = 1 AND EXISTS (SELECT 1 FROM outside_ids o WHERE o.id = {m}.reply_to))
          OR EXISTS (SELECT 1 FROM delegations d JOIN outside_ids o
              ON o.id = d.turn_id OR o.id = d.message_id WHERE d.id = {m}.delegation_id)
          OR EXISTS (SELECT 1 FROM delegations d
              JOIN routine_runs rr ON d.idempotency_key LIKE 'chain:' || rr.id || ':%'
              JOIN outside_ids o ON o.id = rr.message_id WHERE d.id = {m}.delegation_id))"
    )
}

/// What the Orbi `bot` is doing right now: its running turn, else its latest one.
fn now_of(bot: &str) -> String {
    format!(
        "COALESCE(
           (SELECT outside FROM messages WHERE bot_id = {bot} AND status = 'running' LIMIT 1),
           (SELECT outside FROM messages WHERE bot_id = {bot} AND status IS NOT NULL
              AND role NOT IN ('bot', 'status') ORDER BY id DESC LIMIT 1),
           0)"
    )
}

/// The runs of a webhook or a routine from outside mark what they started, also a group round
/// whose turns were stored before the run was.
const RUN_MARKS: &str = "
    UPDATE messages SET outside = 1 WHERE (id = NEW.message_id
        OR (role = 'group' AND json_extract(card, '$.groupMessageId') = NEW.message_id))
      AND (NEW.trigger = 'webhook' OR EXISTS (SELECT 1 FROM routines r WHERE r.id = NEW.routine_id
        AND (r.outside = 1 OR r.\"trigger\" IS NOT NULL OR r.check_script IS NOT NULL)));
    UPDATE group_messages SET outside = 1 WHERE id = NEW.message_id
      AND (NEW.trigger = 'webhook' OR EXISTS (SELECT 1 FROM routines r WHERE r.id = NEW.routine_id
        AND (r.outside = 1 OR r.\"trigger\" IS NOT NULL OR r.check_script IS NOT NULL)));";

/// Adds the marks and their triggers; old rows get theirs once, from what they still say.
pub(crate) fn migrate(c: &Connection) -> rusqlite::Result<()> {
    // In one step: cut off before the old rows have their marks, it starts from the beginning.
    let step = c.unchecked_transaction()?;
    let c = &step;
    let fresh = crate::db::add_column(c, "messages", "outside INTEGER")?;
    // NULL on an approval from before: unknown, and that counts as outside.
    for table in [
        "group_messages",
        "approvals",
        "orders",
        "parcels",
        "missions",
    ] {
        crate::db::add_column(c, table, "outside INTEGER")?;
    }
    c.execute_batch(VIEW)?;
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS messages_running ON messages(bot_id) WHERE status = 'running';
         -- For `messages_outside`: without it, every new message read a long chat back to the last run
         -- that was not the user's own. The condition has to be the same words as there.
         CREATE INDEX IF NOT EXISTS messages_turns ON messages(bot_id, id)
           WHERE status IS NOT NULL AND role NOT IN ('user', 'bot', 'status');",
    )?;
    let link = linked("NEW");
    let now = now_of("NEW.bot_id");
    let owner = now_of("NEW.owner_bot");
    c.execute_batch(&format!(
        "DROP TRIGGER IF EXISTS messages_outside;
         CREATE TRIGGER messages_outside AFTER INSERT ON messages BEGIN
           UPDATE messages SET outside = (COALESCE({link}, 0)
             OR (NEW.role IN ('event', 'wake', 'bot') AND (
               EXISTS (SELECT 1 FROM messages p WHERE p.bot_id = NEW.bot_id AND p.status = 'running'
                         AND p.outside = 1)
               OR (NEW.delegation_id IS NULL AND NEW.routine_id IS NULL
                   AND json_extract(NEW.card, '$.continues') IS NULL
                   AND json_extract(NEW.card, '$.macOrder') IS NULL
                   AND json_extract(NEW.card, '$.groupMessageId') IS NULL
                   -- The latest turn before this one that is not the user's own words: what
                   -- the user wrote in between does not make an old run's follow-up theirs.
                   AND COALESCE((SELECT outside FROM messages WHERE bot_id = NEW.bot_id
                          AND id < NEW.id AND status IS NOT NULL
                          AND role NOT IN ('user', 'bot', 'status') ORDER BY id DESC LIMIT 1), 0) = 1))))
           WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS group_messages_outside;
         CREATE TRIGGER group_messages_outside AFTER INSERT ON group_messages BEGIN
           UPDATE group_messages SET outside = (NEW.sender IS NOT NULL AND {sender} = 1)
           WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS approvals_outside;
         CREATE TRIGGER approvals_outside AFTER INSERT ON approvals BEGIN
           UPDATE approvals SET outside = {now} WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS orders_outside;
         CREATE TRIGGER orders_outside AFTER INSERT ON orders BEGIN
           UPDATE orders SET outside = {now} WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS parcels_outside;
         CREATE TRIGGER parcels_outside AFTER INSERT ON parcels BEGIN
           UPDATE parcels SET outside = {now} WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS missions_outside;
         CREATE TRIGGER missions_outside AFTER INSERT ON missions BEGIN
           UPDATE missions SET outside = {owner} WHERE id = NEW.id;
         END;
         DROP TRIGGER IF EXISTS runs_outside;
         CREATE TRIGGER runs_outside AFTER INSERT ON routine_runs BEGIN {RUN_MARKS} END;
         DROP TRIGGER IF EXISTS runs_moved_outside;
         CREATE TRIGGER runs_moved_outside AFTER UPDATE OF message_id ON routine_runs
         BEGIN {RUN_MARKS} END;",
        sender = now_of("NEW.sender"),
    ))?;
    if fresh {
        backfill(c)?;
    }
    step.commit()
}

fn backfill(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "UPDATE messages SET outside = 0;
         UPDATE group_messages SET outside = 0;
         UPDATE messages SET outside = 1 WHERE id IN (SELECT rr.message_id FROM routine_runs rr
           JOIN routines r ON r.id = rr.routine_id WHERE rr.trigger = 'webhook' OR r.outside = 1
             OR r.\"trigger\" IS NOT NULL OR r.check_script IS NOT NULL);
         UPDATE group_messages SET outside = 1 WHERE id IN (SELECT rr.message_id FROM routine_runs rr
           JOIN routines r ON r.id = rr.routine_id WHERE rr.trigger = 'webhook' OR r.outside = 1
             OR r.\"trigger\" IS NOT NULL OR r.check_script IS NOT NULL);",
    )?;
    // Links point back, so a pass per step of the longest chain.
    let sql = format!(
        "UPDATE messages AS m SET outside = 1 WHERE outside = 0 AND role NOT IN ('user', 'bot')
           AND {}",
        linked("m")
    );
    while c.execute(&sql, [])? > 0 {}
    Ok(())
}

impl Db {
    /// Whether the turn `id` comes from outside. What cannot be read is held back.
    pub(crate) fn outside_turn(&self, id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT COALESCE(outside, 1) FROM messages WHERE id = ?",
                [id],
                |r| r.get(0),
            )
            .unwrap_or(true)
    }

    /// The turn `id` goes on with the turn or card `from`, which it does not name itself.
    pub(crate) fn inherit_outside(&self, id: i64, from: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET outside = 1 WHERE id = ?1
               AND EXISTS (SELECT 1 FROM outside_ids o WHERE o.id = ?2)",
            params![id, from],
        )?;
        Ok(())
    }

    /// The turn `id` hears the answer to the approval `approval`: it comes from where the asking
    /// run came from, whatever happened in between.
    pub(crate) fn outside_of_approval(&self, id: i64, approval: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET outside = COALESCE((SELECT outside FROM approvals WHERE id = ?2), 1)
             WHERE id = ?1",
            params![id, approval],
        )?;
        Ok(())
    }

    /// An order event tells of a purchase that may have started outside, days ago.
    pub(crate) fn outside_of_orders(&self, id: i64, bot_id: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET outside = 1 WHERE id = ?1 AND (
               EXISTS (SELECT 1 FROM orders WHERE bot_id = ?2 AND outside = 1 AND created_at > ?3)
               OR EXISTS (SELECT 1 FROM parcels WHERE bot_id = ?2 AND outside = 1 AND created_at > ?3))",
            params![id, bot_id, crate::db::now() - 14 * 24 * 3_600_000],
        )?;
        Ok(())
    }

    /// The reminder of a mission goes on with the run that planned it.
    pub(crate) fn outside_of_mission(&self, id: i64, mission: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE messages SET outside = 1 WHERE id = ?1
               AND EXISTS (SELECT 1 FROM missions WHERE id = ?2 AND outside = 1)",
            params![id, mission],
        )?;
        Ok(())
    }

    pub(crate) fn mark_outside(&self, id: i64) -> DbResult<()> {
        self.conn()
            .execute("UPDATE messages SET outside = 1 WHERE id = ?", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::runner::test_app;
    use rusqlite::StatementStatus;

    #[tokio::test]
    async fn a_new_message_costs_the_same_in_a_long_chat() {
        let app = test_app();
        let milo = app.db.create_bot("Milo", None, "claude", None, None, false);
        let c = app.db.conn();
        let mut add = c
            .prepare(
                "INSERT INTO messages (id, bot_id, role, text, status, created_at)
                 VALUES (?1, ?2, 'bot', 'Ein Satz.', 'done', 1)",
            )
            .unwrap();
        let mut steps = |id: i64| {
            add.reset_status(StatementStatus::VmStep);
            add.execute(rusqlite::params![id, milo.id]).unwrap();
            add.get_status(StatementStatus::VmStep)
        };
        let first = steps(1000);
        let last = (1001..2000).map(&mut steps).last().unwrap();
        assert!(last < first * 2, "{first} steps at first, {last} later");
    }
}
