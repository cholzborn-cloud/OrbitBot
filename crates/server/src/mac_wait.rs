//! Orbis that wait for the Mac (step 6 night, package B3): when `need_mac` fails in a turn that
//! serves the user, the server remembers the Orbi and wakes it once when the Mac is back. Waiters
//! survive a restart until they expire or the user stops the task. A child module of `runner`, so it shares its
//! private state. The same file holds the lease that lets one Orbi at a time drive the Mac UI.

use super::{App, MacWait, lock, user_origin};
use crate::db::Report;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A wait older than this is dropped, and the chat says so. Long enough for a Mac that sleeps from
/// one evening to the next.
const MAX_WAIT_MS: i64 = 24 * 60 * 60 * 1000;
/// How long after its last call an Orbi keeps the Mac UI to itself.
const LEASE: Duration = Duration::from_secs(60);
/// How often one order wakes an Orbi for the Mac, at most.
const MAX_WAKES: usize = 2;
const WAKE: &str = "Der Mac ist wieder verbunden. Mach dort weiter, wo er gefehlt hat; Erledigtes nicht wiederholen.";

impl App {
    /// Remembers that `bot_id` waits for the Mac, when its turn serves the user (their message, a
    /// continuation of their order). Returns whether the server will wake it.
    pub(crate) fn wait_for_mac(&self, bot_id: &str) -> bool {
        let (continues, turn) = {
            let state = self.state();
            let Some(run) = state.get(bot_id).and_then(|s| s.run.as_ref()) else {
                return false;
            };
            let serves_user = user_origin(Some(&run.origin)) || run.continues.is_some();
            // A stopped or paused turn has forgotten its wait; what is still on its way brings none back.
            let ended = run.abort.borrow().is_some();
            if !serves_user || ended || run.group.is_some() || run.serving.is_some() {
                return false;
            }
            (run.continues, run.turn)
        };
        let turn = (turn > 0).then(|| self.db.message(turn)).flatten();
        let unseen = turn.as_ref().is_some_and(super::ends_unseen);
        // A card answer ("Erledigt", an option) is no order to quote.
        let order = continues.or_else(|| turn.filter(|m| !m.card_answer).map(|m| m.id));
        // The wake-ups of this order are used up: promise nothing that will not come.
        if self.mac_wakes(bot_id, order) >= MAX_WAKES {
            self.forget_mac_wait(bot_id);
            return false;
        }
        // A new miss starts the wait anew: an older one may be stale after newer user words.
        let wait = MacWait {
            outside: self.outside_run(bot_id),
            order,
            since: crate::db::now(),
            unseen,
        };
        self.store_mac_wait(bot_id, wait);
        // No reconcile here: the mission holds only at the end of the turn, so that `finish`
        // in this very turn still finds it running.
        true
    }

    /// The list and the saved copy change under one lock, so a restart finds the same waits.
    fn store_mac_wait(&self, bot_id: &str, wait: MacWait) {
        let mut waiters = lock(&self.mac_waiters);
        self.db
            .set_meta(&format!("mac_wait:{bot_id}"), &json!(wait).to_string())
            .report("save Mac wait");
        waiters.insert(bot_id.to_owned(), wait);
    }

    /// The Orbi no longer waits (stopped, paused, deleted, mission closed, Mac back): no wake-up.
    pub(crate) fn forget_mac_wait(&self, bot_id: &str) -> bool {
        self.forget_mac_wait_if(bot_id, None)
    }

    /// `forget_mac_wait`, with `since`: only the wait that was looked at. A newer wait of the same
    /// Orbi, stored meanwhile by its next turn, stays. Look and removal happen under one lock.
    fn forget_mac_wait_if(&self, bot_id: &str, since: Option<i64>) -> bool {
        let mut waiters = lock(&self.mac_waiters);
        if since.is_some_and(|since| waiters.get(bot_id).is_some_and(|w| w.since != since)) {
            return false;
        }
        let removed = waiters.remove(bot_id).is_some();
        if removed {
            self.db
                .set_meta(&format!("mac_wait:{bot_id}"), "null")
                .report("clear Mac wait");
        }
        removed
    }

    /// Whether `bot_id` waits for the Mac.
    pub(crate) fn waits_for_mac(&self, bot_id: &str) -> bool {
        // Newer user words or an expired wait end the hold, even before the Mac is back.
        let Some(since) = lock(&self.mac_waiters).get(bot_id).map(|wait| wait.since) else {
            return false;
        };
        !self.stale_mac_wait(bot_id, since)
    }

    fn user_wrote_since(&self, bot_id: &str, since: i64) -> bool {
        self.db
            .last_message(bot_id, "user")
            .is_some_and(|m| m.created_at > since)
    }

    /// Wakes every waiter once the Mac is connected again.
    pub(crate) async fn resume_mac_waiters(self: &Arc<Self>) {
        if lock(&self.mac_waiters).is_empty() {
            return;
        }
        // Old waits and waits the user moved past go even without the Mac.
        self.drop_stale_mac_waiters();
        if lock(&self.mac_waiters).is_empty()
            || !crate::mac::connected(&self.cfg.mac_socket_dir).await
        {
            return;
        }
        self.wake_mac_waiters(crate::db::now());
    }

    /// Forgets the waiters that expired or that the user wrote to since; the missions are released.
    pub(super) fn drop_stale_mac_waiters(&self) {
        let waiting: Vec<(String, MacWait)> = lock(&self.mac_waiters)
            .iter()
            .map(|(id, wait)| (id.clone(), *wait))
            .collect();
        for (bot_id, wait) in waiting {
            if !self.stale_mac_wait(&bot_id, wait.since) {
                continue;
            }
            let dropped = self.forget_mac_wait_if(&bot_id, Some(wait.since));
            // The Orbi said that it goes on by itself, and now nothing comes any more.
            if dropped && !wait.unseen && !self.user_wrote_since(&bot_id, wait.since) {
                let text = self.tr(
                    "Dein Mac war einen Tag lang nicht erreichbar, deshalb warte ich nicht länger. Der Auftrag ist noch offen. Schreib mir, wenn der Mac wieder verbunden ist, dann mache ich weiter.",
                    "Your Mac was out of reach for a day, so I no longer wait. The job is still open. Write to me when the Mac is connected again, and I will go on.",
                );
                self.say(&bot_id, text, false);
            }
            // A newer wait keeps the mission held.
            if !self.waits_for_mac(&bot_id) {
                self.reconcile_mission_hold(&bot_id);
            }
        }
    }

    /// Whether a wait that began at `since` is over: too old, or the user wrote since.
    fn stale_mac_wait(&self, bot_id: &str, since: i64) -> bool {
        crate::db::now() - since > MAX_WAIT_MS || self.user_wrote_since(bot_id, since)
    }

    /// How many wake-ups of the Mac this order already got.
    fn mac_wakes(&self, bot_id: &str, order: Option<i64>) -> usize {
        // Without an order (a card answer) nothing ties one wait to the last: the wake-up event
        // continues nothing, so its turn never waits again and there is no loop to cap. Counting
        // would add up every such wake-up the Orbi ever had and leave later waits asleep.
        let Some(order) = order else {
            return 0;
        };
        self.db
            .messages_page(bot_id, None, 200, Some(WAKE))
            .iter()
            .filter(|m| {
                m.role == "event"
                    && m.card.as_ref().and_then(|card| card["continues"].as_i64()) == Some(order)
            })
            .count()
    }

    /// Each waiter gets one event unless the user wrote since or the wait is too old, and leaves the
    /// list. One whose event could not be saved (a full disk) stays for the next try. The event
    /// waives no approval (ADR 16): it is no message of the user.
    pub(super) fn wake_mac_waiters(self: &Arc<Self>, now: i64) {
        let waiters: Vec<(String, MacWait)> = lock(&self.mac_waiters)
            .iter()
            .map(|(id, wait)| (id.clone(), *wait))
            .collect();
        for (bot_id, wait) in waiters {
            let mut wake = None;
            let user_wrote = self.user_wrote_since(&bot_id, wait.since);
            if !user_wrote
                && now - wait.since <= MAX_WAIT_MS
                && self.mac_wakes(&bot_id, wait.order) < MAX_WAKES
            {
                let mut card = wait.order.map(|id| json!({ "continues": id }));
                if wait.unseen {
                    card.get_or_insert_with(|| json!({}))["mayBeSilent"] = json!(true);
                }
                wake = self
                    .db
                    .add_message(&bot_id, "event", WAKE, card.as_ref(), false, Some("queued"))
                    .report("queue the wake-up after the Mac is back");
                if let Some(wake) = wake.as_ref().filter(|_| wait.outside) {
                    self.db
                        .mark_outside(wake.id)
                        .report("keep where a Mac wait came from");
                }
                if wake.is_none() {
                    continue;
                }
            }
            // Before its turn can start and wait for the Mac again.
            self.forget_mac_wait_if(&bot_id, Some(wait.since));
            if let Some(event) = wake {
                self.push_message(&event);
                self.enqueue_at(event, false);
            }
            self.reconcile_mission_hold(&bot_id);
        }
    }

    /// One Orbi at a time drives the Mac UI. `Err(holder)` when another Orbi called less than a
    /// minute ago; otherwise `me` holds the lease from now on.
    pub(crate) fn take_mac_ui(&self, me: &str) -> Result<(), String> {
        let mut lease = lock(&self.mac_ui_lease);
        if let Some((holder, at)) = lease.as_ref()
            && holder != me
            && at.elapsed() < LEASE
        {
            return Err(holder.clone());
        }
        *lease = Some((me.to_string(), Instant::now()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_orbi_drives_the_mac_ui_for_a_minute_after_its_last_call() {
        let app = super::super::test_app();
        assert!(app.take_mac_ui("ava").is_ok());
        assert!(app.take_mac_ui("ava").is_ok(), "the holder renews");
        assert_eq!(app.take_mac_ui("ben"), Err("ava".to_string()));
        // The holder's last call is over a minute old: the lease is free.
        *lock(&app.mac_ui_lease) = Some(("ava".into(), Instant::now() - LEASE * 2));
        assert!(app.take_mac_ui("ben").is_ok());
        assert_eq!(app.take_mac_ui("ava"), Err("ben".to_string()));
    }

    #[test]
    fn earlier_card_answers_never_use_up_the_wake_ups_of_a_new_one() {
        // A card answer ("Erledigt") is no order: its wait has `order: None`. Each such wait is
        // its own, so wake-ups of earlier ones must not count against it.
        let app = super::super::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        for round in 1..=4 {
            let answer = app
                .db
                .add_message(&ava.id, "user", "Erledigt", None, false, Some("queued"))
                .unwrap();
            app.db.mark_card_answer(answer.id).unwrap();
            let mut run = super::super::tests::idle_run();
            run.turn = answer.id;
            {
                let mut all = app.state();
                let state = all.entry(ava.id.clone()).or_default();
                // As in a real turn: the queue is draining, so the wake-up only queues.
                state.draining = true;
                state.run = Some(run);
            }
            assert!(app.wait_for_mac(&ava.id), "round {round}");
            assert_eq!(lock(&app.mac_waiters)[&ava.id].order, None);
            app.wake_mac_waiters(crate::db::now());
            let wakes = app
                .db
                .messages_page(&ava.id, None, 100, Some(WAKE))
                .iter()
                .filter(|m| m.role == "event")
                .count();
            assert_eq!(wakes, round, "round {round}: the server promised a wake-up");
        }
    }

    fn told(app: &App, bot: &str) -> Vec<(String, String)> {
        app.db
            .messages_page(bot, None, 100, None)
            .into_iter()
            .filter(|m| m.role != "user")
            .map(|m| (m.role, m.text))
            .collect()
    }

    #[test]
    fn an_order_that_used_its_wake_ups_is_promised_no_other() {
        let app = super::super::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let order = app
            .db
            .add_message(&ava.id, "user", "Räum auf", None, false, Some("queued"))
            .unwrap();
        let mut run = super::super::tests::idle_run();
        run.turn = order.id;
        {
            let mut all = app.state();
            let state = all.entry(ava.id.clone()).or_default();
            // As in a real turn: the queue is draining, so the wake-up only queues.
            state.draining = true;
            state.run = Some(run);
        }
        for round in 1..=MAX_WAKES {
            assert!(app.wait_for_mac(&ava.id), "round {round}");
            app.wake_mac_waiters(crate::db::now());
        }
        assert_eq!(told(&app, &ava.id).len(), MAX_WAKES);
        assert!(!app.wait_for_mac(&ava.id), "nobody would wake it");
        assert!(!app.waits_for_mac(&ava.id));
    }

    #[test]
    fn a_stopped_turn_no_longer_waits_and_hears_no_promise() {
        let app = super::super::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        app.test_set_run(&ava.id, "user", 1);
        let away = || crate::mac_failed(&app, &ava.id, crate::mac::MacError::NotConnected, true);
        assert!(away().error.contains("Der Server weckt dich, sobald"));
        // Stop: the wait is forgotten, and a request that is still on its way must not bring it back.
        app.forget_mac_wait(&ava.id);
        app.state()[&ava.id]
            .run
            .as_ref()
            .unwrap()
            .abort
            .send_replace(Some("stopped"));
        let told = away().error;
        assert!(!app.waits_for_mac(&ava.id), "{told}");
        // The rules of the Orbi promise a wake-up, so the answer has to take it back.
        assert!(told.starts_with("Mac not connected. "), "{told}");
        assert!(told.contains("weckt dich der Server nicht"), "{told}");
    }

    #[test]
    fn a_command_cut_off_by_a_pause_may_have_worked() {
        let app = super::super::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        app.test_set_run(&ava.id, "user", 1);
        let told = |text: &str, acts| {
            let error = crate::mac::MacError::Bridge(403, text.into());
            crate::mac_failed(&app, &ava.id, error, acts).error
        };
        // The texts of the bridge: ended while it ran, the app quit, and refused before it began.
        let cut = told("Der Mac-Zugriff ist pausiert.", true);
        assert!(cut.contains("Vielleicht schon geschehen"), "{cut}");
        assert!(cut.contains("Der Server weckt dich, sobald"), "{cut}");
        let quit = "OrbitBot wurde beendet, der Befehl ist abgebrochen.";
        assert!(told(quit, true).contains("Vielleicht schon geschehen"));
        let refused = "Der Mac-Zugriff ist pausiert. Du kannst ihn in den Einstellungen unter „Mac und Diktieren“ wieder einschalten.";
        for (text, acts) in [(refused, true), ("Der Mac-Zugriff ist pausiert.", false)] {
            assert!(!told(text, acts).contains("Vielleicht"), "{text}");
        }
    }

    #[test]
    fn a_mac_that_slept_the_night_still_wakes_and_later_the_chat_says_so() {
        let app = super::super::test_app();
        let since = |hours: i64| MacWait {
            outside: false,
            order: None,
            since: crate::db::now() - hours * 3_600_000,
            unseen: false,
        };
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        app.hold_drain(&ava.id);
        app.store_mac_wait(&ava.id, since(10));
        app.drop_stale_mac_waiters();
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(told(&app, &ava.id), [("event".into(), WAKE.into())]);

        let ben = app.db.create_bot("Ben", None, "claude", None, None, true);
        app.store_mac_wait(&ben.id, since(25));
        app.drop_stale_mac_waiters();
        app.drop_stale_mac_waiters();
        let told = told(&app, &ben.id);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].0, "bot");
        assert!(told[0].1.contains("Mac"), "{told:?}");
    }

    #[test]
    fn the_wake_up_of_an_outside_run_is_outside_too() {
        let app = super::super::test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        app.hold_drain(&ava.id);
        let wait = MacWait {
            outside: true,
            order: None,
            since: crate::db::now(),
            unseen: false,
        };
        app.store_mac_wait(&ava.id, wait);
        app.wake_mac_waiters(crate::db::now());
        let woke = app
            .db
            .messages_page(&ava.id, None, 1, Some(WAKE))
            .pop()
            .unwrap();
        assert!(app.db.outside_turn(woke.id));
    }

    #[test]
    fn dropping_a_stale_wait_never_drops_a_newer_one_of_the_same_orbi() {
        let app = super::super::test_app();
        let now = crate::db::now();
        let stale = MacWait {
            outside: false,
            order: None,
            since: now - MAX_WAIT_MS - 1,
            unseen: false,
        };
        let fresh = MacWait {
            outside: false,
            order: Some(7),
            since: now,
            unseen: false,
        };
        // The sweep saw the stale wait; the Orbi's next turn waits again before the removal.
        lock(&app.mac_waiters).insert("ava".into(), stale);
        assert!(app.stale_mac_wait("ava", stale.since));
        app.store_mac_wait("ava", fresh);
        assert!(!app.forget_mac_wait_if("ava", Some(stale.since)));
        assert!(app.waits_for_mac("ava"), "the newer wait stays");
        assert!(app.db.meta("mac_wait:ava").is_some_and(|m| m != "null"));
        // A sweep that sees the newer wait keeps it, and the stale one of another Orbi goes.
        lock(&app.mac_waiters).insert("ben".into(), stale);
        app.drop_stale_mac_waiters();
        assert!(app.waits_for_mac("ava"));
        assert!(!lock(&app.mac_waiters).contains_key("ben"));
        assert!(app.forget_mac_wait_if("ava", Some(fresh.since)));
        assert_eq!(app.db.meta("mac_wait:ava").as_deref(), Some("null"));
    }

    #[test]
    fn a_wake_up_that_cannot_be_saved_is_tried_again() {
        for table in ["messages", "meta"] {
            let app = super::super::test_app();
            let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
            app.hold_drain(&ava.id);
            let now = crate::db::now();
            let wait = MacWait {
                outside: false,
                order: None,
                since: now,
                unseen: false,
            };
            app.store_mac_wait(&ava.id, wait);
            let wakes = || {
                app.db
                    .messages_page(&ava.id, None, 100, Some(WAKE))
                    .iter()
                    .filter(|m| m.role == "event")
                    .count()
            };
            app.db.break_inserts(table);
            app.wake_mac_waiters(now);
            assert_eq!(wakes(), 0);
            assert!(app.waits_for_mac(&ava.id), "{table}: the wait is lost");
            let kept = app.db.meta(&format!("mac_wait:{}", ava.id));
            assert!(kept.is_some_and(|m| m != "null"), "{table}");
            app.db
                .conn()
                .execute_batch(&format!("DROP TRIGGER broken_{table}"))
                .unwrap();
            app.wake_mac_waiters(now);
            assert_eq!(wakes(), 1, "{table}");
            assert!(!app.waits_for_mac(&ava.id));
        }
    }
}
