//! The batch approval card as it runs (ADR 34): the card in the chat, the user's click, the use
//! of an item and its end. What is stored and decided is in `crate::approval_batch`. A child
//! module of `runner`, so it shares its private state.

use super::{App, lock};
use crate::approval_batch::{Action, Caller, Decision, Redeem};
use crate::approval_review::ApprovalMode;
use crate::approvals::Risk;
use crate::db::{Approval, DbResult, Message, Report, now};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinSet;

/// The reviewer of the mode "auto" sees this many items at once.
const REVIEWS_AT_ONCE: usize = 3;
/// All reviews of one card together: what is not decided by then goes on the card.
const REVIEWS_LAST: Duration = Duration::from_secs(30);

impl App {
    /// Whether the mode of the Orbi lets each of these items go without a card, the mode's name
    /// for the ones it does. "all" waives what no rule holds, "auto" asks the reviewer (three at
    /// once, 30 seconds together), "ask" waives nothing.
    pub(crate) async fn batch_waivers(
        self: &Arc<Self>,
        bot_id: &str,
        items: &[(Risk, String)],
    ) -> Vec<Option<&'static str>> {
        let mut waived = vec![None; items.len()];
        let mode = self
            .db
            .bot(bot_id)
            .map_or(ApprovalMode::Ask, |b| b.approval_mode);
        match mode {
            ApprovalMode::Ask => {}
            ApprovalMode::All => {
                for (slot, (risk, content)) in waived.iter_mut().zip(items) {
                    if self.mode_allows_showing(bot_id, risk, content).await {
                        *slot = Some(mode.as_str());
                    }
                }
            }
            ApprovalMode::Auto => {
                let deadline = tokio::time::Instant::now() + REVIEWS_LAST;
                let mut waiting = items.iter().cloned().enumerate();
                let mut reviews = JoinSet::new();
                loop {
                    while reviews.len() < REVIEWS_AT_ONCE {
                        let Some((index, (risk, content))) = waiting.next() else {
                            break;
                        };
                        let (app, bot_id) = (self.clone(), bot_id.to_owned());
                        reviews.spawn(async move {
                            (
                                index,
                                app.mode_allows_showing(&bot_id, &risk, &content).await,
                            )
                        });
                    }
                    match tokio::time::timeout_at(deadline, reviews.join_next()).await {
                        Ok(Some(Ok((index, true)))) => waived[index] = Some(mode.as_str()),
                        Ok(Some(_)) => {}
                        Ok(None) | Err(_) => break,
                    }
                }
                reviews.abort_all();
            }
        }
        waived
    }

    /// The turn a new card belongs to. `None` once it is being ended (Stop, a new message) or a
    /// newer request than `since` came in: it keeps its place until the process is gone.
    pub(crate) fn batch_turn(&self, bot_id: &str, since: i64) -> Option<i64> {
        self.current_turn(bot_id)
            .filter(|_| !self.run_aborted(bot_id) && self.batch_since(bot_id) == since)
    }

    /// Shows the card of a new batch and waits for the click, like every approval card. `None`
    /// while it is undecided after `wait`. A card that cannot be saved is never granted.
    pub(crate) async fn wait_batch(
        self: &Arc<Self>,
        bot_id: &str,
        approval_id: i64,
        questions: Option<&[Value]>,
        wait: Duration,
    ) -> Option<bool> {
        // Declared before the channel: the receiver is gone when this one is dropped.
        let waiting = BatchWaiter {
            map: &self.approval_waiters,
            id: approval_id,
        };
        let (tx, mut rx) = oneshot::channel();
        lock(&self.approval_waiters).insert(approval_id, tx);
        // `None`: the card of the same list is already there, only wait for it again.
        if let Some(questions) = questions {
            let shown = {
                // The click waits until the card is linked to its message.
                let _guard = lock(&self.batch_ops);
                let Ok(Some(card)) = self.db.batch_card(approval_id, questions) else {
                    return Some(false);
                };
                match self.add_card(bot_id, card).report("show a batch card") {
                    Some(m) => {
                        self.db
                            .set_approval_message(approval_id, m.id)
                            .report("link an approval to its card");
                        true
                    }
                    None => false,
                }
            };
            if !shown {
                self.close_batch(approval_id);
                return Some(false);
            }
        }
        // A stop or a new message may have closed it while the card was made.
        if self
            .db
            .approval(approval_id)
            .is_none_or(|a| a.status != "pending")
        {
            self.refresh_batches(&[approval_id]);
            return Some(false);
        }
        self.send(json!({ "type": "approval", "approval": self.db.approval(approval_id) }));
        self.refresh_handoffs_to(bot_id);
        self.reconcile_mission_hold(bot_id);
        let before = self.show_waiting(bot_id);
        let parked = self.park_slot(bot_id);
        let decision = match tokio::time::timeout(wait, &mut rx).await {
            Ok(decision) => decision.ok(),
            Err(_) => {
                rx.close();
                rx.try_recv().ok()
            }
        };
        if let Some(parked) = parked {
            parked.finish().await;
        }
        self.done_waiting(bot_id, &before);
        drop(rx);
        drop(waiting);
        self.reconcile_mission_hold(bot_id);
        decision
    }

    /// The user's click on a batch card. `answers` writes them into the card's questions and
    /// returns one line per answered question, for the Orbi.
    pub(crate) fn decide_batch_card<E: From<crate::error::ApiError>>(
        self: &Arc<Self>,
        a: &Approval,
        allow: Option<&[i64]>,
        answers: impl FnOnce(&mut Vec<Value>) -> Result<Vec<String>, E>,
    ) -> Result<Approval, E> {
        let decided = || {
            E::from(crate::error::ApiError::coded(
                axum::http::StatusCode::CONFLICT,
                "already_decided",
                "Already decided",
            ))
        };
        let guard = lock(&self.batch_ops);
        // Read again under the lock: the card's message may have been linked just now.
        let mut m = self
            .db
            .approval(a.id)
            .and_then(|a| a.message_id)
            .and_then(|id| self.db.message(id))
            .ok_or_else(decided)?;
        let mut card = m.card.take().ok_or_else(decided)?;
        if card["status"] != "pending" {
            return Err(decided());
        }
        let mut questions = card["questions"].as_array().cloned().unwrap_or_default();
        let lines = answers(&mut questions)?;
        let decision = match allow {
            Some(items) => Decision::Allow(items),
            None => Decision::Deny,
        };
        let status = self
            .db
            .decide_batch(a.id, &decision)
            .map_err(|error| E::from(crate::error::ApiError::bad(error.code(), error.to_string())))?
            .ok_or_else(decided)?;
        card["status"] = json!(status);
        card["questions"] = json!(questions);
        self.db
            .refresh_batch_card(a.id, &mut card)
            .report("update a batch card");
        self.db.set_card(m.id, &card).report("update a batch card");
        m.card = Some(card);
        drop(guard);
        self.push_message(&m);
        let now = self.db.approval(a.id).ok_or_else(decided)?;
        self.send(json!({ "type": "approval", "approval": now }));
        self.refresh_handoffs_to(&a.bot_id);
        let waiter = lock(&self.approval_waiters).remove(&a.id);
        let delivered = waiter.is_some_and(|tx| tx.send(status == "allowed").is_ok());
        if !delivered && self.db.bot(&a.bot_id).is_some() {
            self.wake_with_batch(&now, &lines);
        }
        self.reconcile_mission_hold(&a.bot_id);
        Ok(now)
    }

    /// The `[event]` of a decision nobody waited for. It starts with "Freigabe N (", which the
    /// gate reads (ADR 16); its turn may use the items.
    fn wake_with_batch(self: &Arc<Self>, a: &Approval, answers: &[String]) {
        let word = if a.status == "allowed" {
            "entschieden"
        } else {
            "abgelehnt"
        };
        let card = a
            .message_id
            .and_then(|id| self.db.message(id))
            .and_then(|m| m.card);
        let text = format!(
            "Freigabe {} ({}) wurde {word}.\n{}{}",
            a.id,
            a.text,
            self.batch_report(a.id, answers),
            self.late_answer_note(card.as_ref())
        );
        let m = self
            .db
            .add_message(&a.bot_id, "event", &text, None, false, Some("queued"));
        if let Some(m) = m.report("queue an approval answer") {
            if let Some(job) = card.as_ref().and_then(|c| c["delegation"].as_i64()) {
                self.db
                    .link_to_delegation(m.id, job)
                    .report("link a late answer to its job");
            }
            self.db
                .outside_of_approval(m.id, a.id)
                .report("keep where an approval came from");
            self.db
                .set_batch_event(a.id, m.id)
                .report("link a batch to its event");
            self.push_message(&m);
            self.enqueue(m);
        }
    }

    /// Every item and every answer in words, as the Orbi reads them.
    pub(crate) fn batch_report(&self, approval_id: i64, answers: &[String]) -> String {
        let mut lines: Vec<String> = self
            .db
            .batch_items(approval_id)
            .unwrap_or_default()
            .into_iter()
            .map(|(n, status, text)| {
                let word = match status.as_str() {
                    "allowed" | "used" => "Erlaubt",
                    "waived" => "Erlaubt (ohne Karte)",
                    "denied" => "Abgelehnt",
                    _ => "Nicht mehr gültig",
                };
                format!("{n}. {word}: {text}")
            })
            .collect();
        if !answers.is_empty() {
            lines.push("Antworten:".into());
            lines.extend(answers.iter().cloned());
        }
        lines.push(
            "Führ jede erlaubte Handlung einzeln und unverändert aus; jede gilt einmal. Abgelehntes lässt du weg, auch auf anderem Weg."
                .into(),
        );
        let worded = self.db.batch_worded_items(approval_id).unwrap_or_default();
        if !worded.is_empty() {
            let numbers: Vec<_> = worded.iter().map(i64::to_string).collect();
            lines.push(format!(
                "Punkt {} ist nur freier Text: Er gilt für einen Klick im Browser. Ein Befehl, Plugin-Aufruf oder `botctl send` ist damit nicht erlaubt und fragt noch einmal; trag solche Handlungen künftig als shell, mac, plugin oder send ein.",
                numbers.join(", ")
            ));
        }
        lines.join("\n")
    }

    /// The questions of a batch card with their answers, one line each.
    pub(crate) fn batch_answers(&self, approval_id: i64) -> Vec<String> {
        let card = self
            .db
            .approval(approval_id)
            .and_then(|a| a.message_id)
            .and_then(|id| self.db.message(id))
            .and_then(|m| m.card);
        card.iter()
            .flat_map(|card| card["questions"].as_array().into_iter().flatten())
            .filter_map(|q| {
                let question = q["question"].as_str()?;
                let answer = q["sent"].as_str()?;
                Some(format!("{question}\n→ {answer}"))
            })
            .collect()
    }

    /// Uses the batch item of exactly this action, if one covers it (ADR 34). Every route asks
    /// this before `allowed_without_card`.
    pub(crate) fn redeem(&self, bot_id: &str, action: &Action, risk: &Risk) -> Redeem {
        if *risk == Risk::Free || self.relayed_turn(bot_id).is_some() {
            return Redeem::Gate;
        }
        let (Some(facts), Some(bot)) = (self.run_facts(bot_id), self.db.bot(bot_id)) else {
            return Redeem::Gate;
        };
        let caller = Caller {
            bot_id,
            now: now(),
            request_since: self.batch_since(bot_id),
            turn: facts.turn,
            order_id: self.order_of(&facts),
            mode: bot.approval_mode.as_str(),
            ask_rule_at: self.ask_rule_at(bot_id, risk),
        };
        let found = self
            .db
            .redeem_batch(&caller, action, risk)
            .report("use a batch item")
            .unwrap_or(Redeem::Gate);
        if let Redeem::Use { approval_id, .. } = found {
            let text = match risk {
                Risk::Ask { text, .. } => self.on_card(text).replace(['\n', '\r'], " "),
                Risk::Free => String::new(),
            };
            self.db
                .add_log(
                    bot_id,
                    self.chat_of_run(bot_id).as_deref(),
                    &format!("Aus der Sammelkarte ausgeführt: {text}"),
                )
                .report("write a used batch item to the work log");
            self.refresh_batches(&[approval_id]);
        }
        found
    }

    /// Gives an item back that surely did not run (the Mac was not connected).
    pub(crate) fn give_back(&self, approval_id: i64, item_id: i64) {
        self.db
            .give_back_batch_item(item_id)
            .report("give a batch item back");
        self.refresh_batches(&[approval_id]);
    }

    /// Closes a superseded or unshowable card.
    pub(crate) fn close_batch(self: &Arc<Self>, approval_id: i64) {
        self.decide(approval_id, "closed")
            .report("close a batch card");
    }

    /// Closes the open batch cards asked before the running request: a click on one would
    /// allow nothing any more.
    pub(crate) fn end_stale_batches(self: &Arc<Self>, bot_id: &str) {
        let since = self.batch_since(bot_id);
        for a in self.db.pending_approvals(Some(bot_id)) {
            if a.kind == "batch" && a.created_at <= since {
                self.close_batch(a.id);
            }
        }
    }

    /// Stop, a new message, "Chat leeren": no open batch card and no unused item stays.
    pub(crate) fn end_batches(self: &Arc<Self>, bot_id: &str) {
        for a in self.db.pending_approvals(Some(bot_id)) {
            if a.kind == "batch" {
                self.close_batch(a.id);
            }
        }
        if let Some(ids) = self.db.end_batch_items(bot_id).report("end batch items") {
            self.refresh_batches(&ids);
        }
    }

    /// The sweep: items past their 12 hours.
    pub(super) fn end_dead_batches(&self) {
        if let Some(ids) = self
            .db
            .end_dead_batch_items(now())
            .report("end batch items")
        {
            self.refresh_batches(&ids);
        }
    }

    /// Writes the stored states into the chat cards.
    pub(super) fn refresh_batches(&self, approval_ids: &[i64]) {
        for id in approval_ids {
            let pushed: DbResult<Option<Message>> = {
                let _guard = lock(&self.batch_ops);
                let found = self.db.approval(*id).and_then(|a| {
                    let mut m = self.db.message(a.message_id?)?;
                    let card = m.card.as_mut()?;
                    card["status"] = json!(a.status);
                    self.db
                        .refresh_batch_card(a.id, card)
                        .report("update a batch card");
                    Some(m)
                });
                match found {
                    Some(m) => m
                        .card
                        .as_ref()
                        .map_or(Ok(()), |card| self.db.set_card(m.id, card))
                        .map(|()| Some(m)),
                    None => Ok(None),
                }
            };
            if let Some(Some(m)) = pushed.report("update a batch card") {
                self.push_message(&m);
            }
        }
    }
}

/// Takes its own waiter away. The same list asked twice at once replaces the first waiter; the
/// first one's end must not take the second one's.
struct BatchWaiter<'a> {
    map: &'a Mutex<HashMap<i64, oneshot::Sender<bool>>>,
    id: i64,
}

impl Drop for BatchWaiter<'_> {
    fn drop(&mut self) {
        let mut map = lock(self.map);
        if map.get(&self.id).is_some_and(oneshot::Sender::is_closed) {
            map.remove(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::outbound_app;
    use super::*;
    use crate::approval_batch::{NewBatch, NewItem};
    use crate::outbound::Draft;
    use std::sync::atomic::Ordering;

    /// A card of the running turn with one item, allowed.
    fn allowed(app: &Arc<App>, bot: &str, action: Action, risk: Risk) -> i64 {
        std::thread::sleep(Duration::from_millis(3));
        let created = app
            .db
            .create_batch(
                &NewBatch {
                    bot_id: bot,
                    origin: "user",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![NewItem {
                        action,
                        risk,
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        app.db
            .decide_batch(created.approval_id, &Decision::Allow(&[1]))
            .unwrap();
        created.approval_id
    }

    #[tokio::test]
    async fn a_ticked_send_item_goes_out_once_also_in_a_routine() {
        // No message of the user at all, as after "Chat leeren".
        let (app, bot, sender) = outbound_app("routine", "");
        let draft = Draft::from_request(&json!({
            "channel": "email", "recipients": ["a@example.com"], "body": "Bis Montag"
        }))
        .unwrap();
        let risk = app.batch_send(&bot.id, &draft).risk;
        let value = serde_json::to_value(&draft).unwrap();
        allowed(&app, &bot.id, Action::Send { draft: &value }, risk);
        // Another recipient is another message: a draft, nothing goes out.
        let mut other = draft.clone();
        other.recipients = vec!["b@example.com".into()];
        let reply = app.request_send(&bot.id, &other).await.unwrap();
        assert_eq!(reply["status"], "draft", "{reply}");
        let reply = app.request_send(&bot.id, &draft).await.unwrap();
        assert_eq!(reply["status"], "sent", "{reply}");
        let reply = app.request_send(&bot.id, &draft).await.unwrap();
        assert_eq!(reply["status"], "draft", "{reply}");
        assert_eq!(sender.0.load(Ordering::Relaxed), 1);
    }

    /// Cursor has two hooks, and nothing proves which one asks: an item never passes twice.
    #[tokio::test]
    async fn one_item_never_passes_two_checks() {
        let (app, _, _) = outbound_app("user", "");
        let bot = app.db.create_bot("Cy", None, "cursor", None, None, false);
        app.test_set_run(&bot.id, "user", 0);
        app.db
            .add_message(&bot.id, "user", "Los", None, false, None)
            .unwrap();
        let command = "rm -rf old/a";
        let action = || Action::Shell {
            command,
            cwd: Some("/w"),
        };
        let risk = crate::approvals::classify_tool("Bash", &json!({ "command": command }));
        allowed(&app, &bot.id, action(), risk.clone());
        assert!(matches!(
            app.redeem(&bot.id, &action(), &risk),
            Redeem::Use { .. }
        ));
        assert!(matches!(
            app.redeem(&bot.id, &action(), &risk),
            Redeem::Gate
        ));
    }

    #[tokio::test]
    async fn the_same_call_twice_keeps_the_newer_one_waiting() {
        let (app, bot, _) = outbound_app("user", "");
        app.db
            .add_message(&bot.id, "user", "Los", None, false, None)
            .unwrap();
        let command = "rm -rf old/a";
        let created = app
            .db
            .create_batch(
                &NewBatch {
                    bot_id: &bot.id,
                    origin: "user",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![NewItem {
                        action: Action::Shell {
                            command,
                            cwd: Some("/w"),
                        },
                        risk: crate::approvals::classify_tool(
                            "Bash",
                            &json!({ "command": command }),
                        ),
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        let id = created.approval_id;
        let wait = |questions: bool| {
            let (app, bot) = (app.clone(), bot.id.clone());
            tokio::spawn(async move {
                let none: &[Value] = &[];
                app.wait_batch(&bot, id, questions.then_some(none), Duration::from_secs(5))
                    .await
            })
        };
        let first = wait(true);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let second = wait(false);
        assert_eq!(first.await.unwrap(), None);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let a = app.db.approval(id).unwrap();
        app.decide_batch_card(&a, Some(&[1]), |_| {
            Ok::<_, crate::error::ApiError>(Vec::new())
        })
        .unwrap();
        assert_eq!(second.await.unwrap(), Some(true));
    }

    #[tokio::test]
    async fn without_any_message_an_unticked_item_stays_refused() {
        let (app, bot, _) = outbound_app("routine", "");
        let command = "rm -rf old/a";
        let action = || Action::Shell {
            command,
            cwd: Some("/w"),
        };
        let risk = crate::approvals::classify_tool("Bash", &json!({ "command": command }));
        std::thread::sleep(Duration::from_millis(3));
        let created = app
            .db
            .create_batch(
                &NewBatch {
                    bot_id: &bot.id,
                    origin: "background",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![NewItem {
                        action: action(),
                        risk: risk.clone(),
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        app.db
            .decide_batch(created.approval_id, &Decision::Deny)
            .unwrap();
        assert!(matches!(
            app.redeem(&bot.id, &action(), &risk),
            Redeem::Denied { .. }
        ));
        assert!(app.must_ask(&bot.id, &risk));
    }

    #[tokio::test]
    async fn a_turn_that_is_being_ended_gets_no_card() {
        let (app, bot, _) = outbound_app("user", "");
        app.db
            .add_message(&bot.id, "user", "Los", None, false, None)
            .unwrap();
        app.test_set_run(&bot.id, "user", 0);
        let since = app.batch_since(&bot.id);
        assert!(app.batch_turn(&bot.id, since).is_some());
        // A newer message than the one the card was checked for.
        assert_eq!(app.batch_turn(&bot.id, since - 1), None);
        // Stopped, but the run is still there until its process is gone.
        app.test_abort_run(&bot.id);
        assert!(app.current_turn(&bot.id).is_some());
        assert_eq!(app.batch_turn(&bot.id, since), None);
    }

    #[tokio::test]
    async fn clearing_the_chat_forgets_what_was_unticked() {
        let (app, bot, _) = outbound_app("routine", "");
        let command = "rm -rf old/a";
        let action = Action::Shell {
            command,
            cwd: Some("/w"),
        };
        let risk = crate::approvals::classify_tool("Bash", &json!({ "command": command }));
        std::thread::sleep(Duration::from_millis(3));
        let created = app
            .db
            .create_batch(
                &NewBatch {
                    bot_id: &bot.id,
                    origin: "background",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![NewItem {
                        action,
                        risk: risk.clone(),
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        app.db
            .decide_batch(created.approval_id, &Decision::Deny)
            .unwrap();
        // A new message ends items and keeps the refusal of its request.
        app.close_open_cards(&bot.id);
        assert!(app.must_ask(&bot.id, &risk));
        app.end_batches_of_cleared(&bot.id);
        assert!(!app.must_ask(&bot.id, &risk));
    }

    #[test]
    fn an_old_refusal_costs_no_account_lookup() {
        let (app, bot, _) = outbound_app("routine", "");
        let risk = crate::approvals::classify_tool("Bash", &json!({"command": "rm -rf old"}));
        let created = app
            .db
            .create_batch(
                &NewBatch {
                    bot_id: &bot.id,
                    origin: "background",
                    turn: 0,
                    order_id: None,
                    request_since: 0,
                    items: vec![NewItem {
                        action: Action::Shell {
                            command: "rm -rf old",
                            cwd: Some("/w"),
                        },
                        risk,
                        why: None,
                        rule: false,
                        waived_by: None,
                        account: None,
                    }],
                    questions: &[],
                },
                &str::to_owned,
            )
            .unwrap();
        app.db
            .decide_batch(created.approval_id, &Decision::Deny)
            .unwrap();
        assert!(app.db.has_batch_item(&bot.id, "shell", 0).unwrap());
        assert!(!app.db.has_batch_item(&bot.id, "shell", now() + 1).unwrap());
    }
}
