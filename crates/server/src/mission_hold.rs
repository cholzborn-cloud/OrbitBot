//! Waiting statuses of missions and the typed stop (step 6 phase 3, package B).
//! One idempotent "reconcile" moves the open missions of an Orbi between running, waiting_user and
//! paused_limit (plan D8). A child module of `runner`, so it shares its private state.

use super::{App, lock};
use crate::db::{DbResult, Message};
use crate::mission::text;
use crate::mission::{ChatRef, MissionError, MissionId, MissionStatus};
use std::sync::Arc;

/// The status a mission should have, given what holds it up.
fn wanted_status(waits_for_user: bool, waits_for_mac: bool, limited: bool) -> MissionStatus {
    if waits_for_user {
        MissionStatus::WaitingUser
    } else if waits_for_mac {
        MissionStatus::WaitingMac
    } else if limited {
        MissionStatus::PausedLimit
    } else {
        MissionStatus::Running
    }
}

/// The statuses reconcile moves through to get from `from` to `to`: the waiting statuses
/// only connect through running, because the transition table allows nothing else.
fn path(from: MissionStatus, to: MissionStatus) -> Vec<MissionStatus> {
    if from == to {
        Vec::new()
    } else if to == MissionStatus::Running || from == MissionStatus::Running {
        vec![to]
    } else {
        vec![MissionStatus::Running, to]
    }
}

impl App {
    /// Looks at every open mission this Orbi owns (running, waiting_user, waiting_mac or paused_limit) and moves
    /// it to the status it should have now: waiting_user while a takeover, a pending approval of a
    /// turn the user started (with a waiting Orbi) or a handoff wait holds it up, waiting_mac while
    /// the Orbi waits for the Mac, paused_limit during a usage limit, else running. Idempotent.
    /// Never touches planning or verifying. A lost race (`WrongState`) is only logged.
    pub(crate) fn reconcile_mission_hold(&self, bot_id: &str) {
        let missions: Vec<_> = self
            .db
            .open_missions()
            .into_iter()
            .filter(|m| m.owner == bot_id)
            .filter(|m| {
                matches!(
                    m.status,
                    MissionStatus::Running
                        | MissionStatus::WaitingUser
                        | MissionStatus::WaitingMac
                        | MissionStatus::PausedLimit
                )
            })
            .collect();
        if missions.is_empty() {
            return;
        }
        let wanted = wanted_status(
            self.user_holds(bot_id),
            self.waits_for_mac(bot_id),
            self.limited(bot_id),
        );
        for m in missions {
            let mut from = m.status;
            for to in path(from, wanted) {
                if !self.hold_move(m.id, from, to) {
                    break;
                }
                from = to;
            }
        }
    }

    /// Reconcile for every Orbi that owns an open mission (after a restart).
    pub(crate) fn reconcile_all_mission_holds(&self) {
        let mut owners: Vec<String> = self
            .db
            .open_missions()
            .into_iter()
            .map(|m| m.owner)
            .collect();
        owners.sort();
        owners.dedup();
        for owner in owners {
            self.reconcile_mission_hold(&owner);
        }
    }

    /// The one place reconcile writes a status. Pushes the mission to the clients.
    fn hold_move(&self, id: MissionId, _from: MissionStatus, to: MissionStatus) -> bool {
        // Through the one write path: it pushes the snapshot with the real `changed`.
        match self.mission_write(id, |db| db.set_mission_status(id, to, None)) {
            Ok(_) => true,
            Err(MissionError::WrongState { current, wanted }) => {
                warn!(
                    "mission",
                    "Mission {id} was {current} when it should become {wanted}: left as is."
                );
                false
            }
            Err(error) => {
                warn!("mission", "Could not move mission {id} to {to:?}: {error}");
                false
            }
        }
    }

    /// The user has to do something before this Orbi can go on.
    fn user_holds(&self, bot_id: &str) -> bool {
        if self
            .state()
            .get(bot_id)
            .is_some_and(|state| state.paused && state.takeover)
        {
            return true;
        }
        let approval = self
            .db
            .pending_approvals(Some(bot_id))
            .iter()
            .any(|a| a.origin == "user" && lock(&self.approval_waiters).contains_key(&a.id));
        if approval {
            return true;
        }
        let waiting: Vec<i64> = lock(&self.waiters).keys().copied().collect();
        waiting.into_iter().any(|id| {
            self.db.message(id).is_some_and(|m| {
                m.bot_id == bot_id && m.card.is_some_and(|card| card["kind"] == "handoff")
            })
        })
    }

    /// The provider's usage limit holds this Orbi.
    pub(crate) fn limited(&self, bot_id: &str) -> bool {
        self.state()
            .get(bot_id)
            .and_then(|state| state.limited_until)
            .is_some_and(|until| until > crate::db::now())
    }

    /// A turn the user started in the direct chat of `bot_id` runs now (a continuation after a
    /// limit or a restart serves the user's order too).
    fn works_for_user(&self, bot_id: &str) -> bool {
        self.state()
            .get(bot_id)
            .and_then(|state| state.run.as_ref())
            .is_some_and(|run| {
                run.group.is_none()
                    && run.serving.is_none()
                    && (matches!(run.origin.as_str(), "user" | "wake") || run.continues.is_some())
            })
    }

    /// A pause, a usage limit, the setup of a new server or the wait for a free run slot holds
    /// work of `bot_id` that would run later.
    fn holds_work(&self, bot_id: &str) -> bool {
        self.state().get(bot_id).is_some_and(|state| {
            state.holds_work()
                || state.setup_wait
                || state.shows_slot_wait() && state.queue.iter().any(|m| m.role == "user")
        })
    }

    /// "Stopp" typed while a turn of the user runs in the direct chat of `bot_id`, or while
    /// work of the Orbi waits (`holds_work`) or only a handoff goes on: saved as a done
    /// message and handled like the stop button (the run ends, queued turns and the Orbi's
    /// delegations are cancelled). `None` when it is no stop request or nothing runs or waits: then it is
    /// an ordinary message. The caller holds `chat_ops`: everything is saved and signalled under
    /// it, while ending the computer runs (seconds over SSH or docker) happens in the background,
    /// so no other chat waits for it. Until then no new turn of this Orbi starts.
    pub(crate) fn stop_on_request(
        self: &Arc<Self>,
        bot_id: &str,
        text: &str,
        key: Option<&str>,
    ) -> DbResult<Option<Message>> {
        if !text::is_stop_request(text)
            || !(self.works_for_user(bot_id)
                || self.holds_work(bot_id)
                || self.waits_for_handoff(bot_id))
        {
            return Ok(None);
        }
        let message = self.db.save_handled_message(bot_id, text, key, false)?;
        self.push_message(&message);
        let (_, kills) = self.stop_marked(bot_id);
        self.stop_plan_of_job(bot_id);
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let app = self.clone();
                drop(runtime.spawn_blocking(move || app.end_stop(kills)));
            }
            Err(_) => self.end_stop(kills),
        }
        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests {
    use super::super::mission_run::PlanRequest;
    use super::super::{test_app, tests::idle_run};
    use super::*;
    use crate::approvals::{Risk, RiskReason};
    use crate::db::Bot;
    use crate::mission::NewStep;
    use MissionStatus::*;
    use std::time::Duration;

    #[test]
    fn the_wanted_status_prefers_the_user_over_the_limit() {
        assert_eq!(wanted_status(true, true, true), WaitingUser);
        assert_eq!(wanted_status(true, false, false), WaitingUser);
        assert_eq!(wanted_status(false, false, true), PausedLimit);
        assert_eq!(wanted_status(false, true, true), WaitingMac);
        assert_eq!(wanted_status(false, false, false), Running);
    }

    #[test]
    fn waiting_and_paused_only_connect_through_running() {
        assert_eq!(path(Running, WaitingUser), [WaitingUser]);
        assert_eq!(path(Running, PausedLimit), [PausedLimit]);
        assert_eq!(path(WaitingUser, Running), [Running]);
        assert_eq!(path(PausedLimit, Running), [Running]);
        assert_eq!(path(WaitingUser, PausedLimit), [Running, PausedLimit]);
        assert_eq!(path(PausedLimit, WaitingUser), [Running, WaitingUser]);
        assert!(path(Running, Running).is_empty());
        assert!(path(WaitingUser, WaitingUser).is_empty());
    }

    /// An app with one Orbi in the middle of a turn of the user, and its open plan.
    fn with_plan() -> (Arc<App>, Bot, MissionId) {
        let app = test_app();
        let ava = app.db.create_bot("Ava", None, "claude", None, None, true);
        let msg = app
            .db
            .add_message(
                &ava.id,
                "user",
                "Bitte erledige das",
                None,
                false,
                Some("running"),
            )
            .unwrap();
        let mut run = idle_run();
        run.turn = msg.id;
        run.request = "Bitte erledige das".into();
        run.status = "Liest deine E-Mails".into();
        {
            let mut all = app.state();
            let state = all.entry(ava.id.clone()).or_default();
            // As in a real turn: the queue is draining while the run goes on.
            state.draining = true;
            state.run = Some(run);
        }
        let step = |title: &str| NewStep {
            title: title.into(),
            owner: None,
            proof_kind: None,
        };
        let plan = PlanRequest {
            title: None,
            goal: "Ziel".into(),
            done_when: "alles fertig".into(),
            steps: vec![step("a"), step("b")],
            revise: None,
            new: false,
        };
        let m = app.plan_mission(&ava.id, plan).unwrap();
        (app, ava, m.mission.id)
    }

    fn status(app: &App, id: MissionId) -> MissionStatus {
        app.db.mission(id).unwrap().mission.status
    }

    fn status_events(app: &App, id: MissionId) -> usize {
        app.db
            .mission_events(id, 0)
            .iter()
            .filter(|e| e.kind == crate::mission::EventKind::StatusChanged)
            .count()
    }

    fn money_risk() -> Risk {
        Risk::Ask {
            reason: RiskReason::Money,
            kind: "approve".into(),
            text: "Domain kaufen".into(),
            detail: None,
        }
    }

    async fn pending_card(app: &Arc<App>, bot: &str) -> i64 {
        for _ in 0..200 {
            if let Some(a) = app.db.pending_approvals(Some(bot)).first() {
                return a.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no approval card");
    }

    #[tokio::test]
    async fn an_approval_of_the_user_holds_the_mission_until_every_kind_of_end() {
        for end in ["allowed", "denied", "closed", "expired"] {
            let (app, ava, id) = with_plan();
            assert_eq!(status(&app, id), Running);
            let (waiting, bot) = (app.clone(), ava.id.clone());
            let ask = tokio::spawn(async move {
                waiting
                    .approval(&bot, &money_risk(), Duration::from_secs(10))
                    .await
            });
            let card = pending_card(&app, &ava.id).await;
            assert_eq!(status(&app, id), WaitingUser, "{end}: waits for the user");
            app.decide(card, end).unwrap();
            let answer = ask.await.unwrap();
            assert!(answer.is_some(), "{end}");
            assert_eq!(status(&app, id), Running, "{end}: goes on");
            assert_eq!(status_events(&app, id), 2, "{end}: there and back");
        }
    }

    #[tokio::test]
    async fn an_approval_that_ran_out_of_wait_time_no_longer_holds_the_mission() {
        let (app, ava, id) = with_plan();
        let answer = app
            .approval(&ava.id, &money_risk(), Duration::from_millis(50))
            .await;
        assert_eq!(answer, None);
        assert_eq!(
            status(&app, id),
            Running,
            "nobody waits at the card any more"
        );
        // The card is open, but no waiter holds the mission: its decision arrives as an event.
        assert_eq!(app.db.pending_approvals(Some(&ava.id)).len(), 1);
    }

    #[tokio::test]
    async fn a_handoff_wait_holds_the_mission_until_it_is_answered() {
        let (app, ava, id) = with_plan();
        let (waiting, bot) = (app.clone(), ava.clone());
        let wait = tokio::spawn(async move {
            waiting
                .handoff(&bot, "Login bei Beispiel", Duration::from_secs(10))
                .await
        });
        for _ in 0..200 {
            if status(&app, id) == WaitingUser {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(status(&app, id), WaitingUser);
        let card = app
            .db
            .last_message(&ava.id, "bot")
            .expect("the handoff card");
        let tx = app.take_handoff(card.id).expect("the Orbi waits");
        tx.send("Erledigt".into()).unwrap();
        assert_eq!(wait.await.unwrap().unwrap().as_deref(), Some("Erledigt"));
        assert_eq!(status(&app, id), Running);
    }

    #[tokio::test]
    async fn a_takeover_holds_the_mission_until_it_ends() {
        let (app, ava, id) = with_plan();
        app.state().get_mut(&ava.id).unwrap().paused = true;
        app.start_takeover(&ava.id);
        assert_eq!(status(&app, id), WaitingUser);
        app.finish_takeover(&ava.id);
        assert_eq!(status(&app, id), Running);
        // A plain pause is no wait for the user.
        app.state().get_mut(&ava.id).unwrap().paused = true;
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), Running);
    }

    #[tokio::test]
    async fn resume_ends_a_takeover_and_the_mission_goes_on_at_once() {
        let (app, ava, id) = with_plan();
        assert!(app.pause(&ava.id, true));
        app.start_takeover(&ava.id);
        assert_eq!(status(&app, id), WaitingUser);
        // "Fortsetzen" (the chat button or the pause menu) is `pause(false)`: no queue, no turn
        // to bring the mission back, so the pause itself has to.
        assert!(app.pause(&ava.id, false));
        assert_eq!(status(&app, id), Running);
    }

    #[test]
    fn a_limit_pauses_the_mission_and_the_next_turn_brings_it_back() {
        let (app, ava, id) = with_plan();
        let until = crate::db::now() + 600_000;
        app.state().get_mut(&ava.id).unwrap().limited_until = Some(until);
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), PausedLimit);
        // A limit that has lifted holds nobody.
        app.state().get_mut(&ava.id).unwrap().limited_until = Some(crate::db::now() - 1);
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), Running);
    }

    #[tokio::test]
    async fn the_move_between_waiting_and_paused_goes_through_running() {
        let (app, ava, id) = with_plan();
        app.db.set_mission_status(id, WaitingUser, None).unwrap();
        app.state().get_mut(&ava.id).unwrap().limited_until = Some(crate::db::now() + 600_000);
        let before = status_events(&app, id);
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), PausedLimit);
        assert_eq!(
            status_events(&app, id),
            before + 2,
            "waiting, running, paused"
        );
        // And back: a user wait wins over the limit.
        app.state().get_mut(&ava.id).unwrap().paused = true;
        app.state().get_mut(&ava.id).unwrap().takeover = true;
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), WaitingUser);
    }

    fn events(app: &App, bot: &str) -> usize {
        app.db
            .messages_page(bot, None, 100, None)
            .iter()
            .filter(|m| m.role == "event")
            .count()
    }

    #[test]
    fn a_missing_mac_holds_the_mission_and_the_wake_up_releases_it_once() {
        let (app, ava, id) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        assert!(app.waits_for_mac(&ava.id));
        assert_eq!(
            status(&app, id),
            Running,
            "the hold starts at the end of the turn"
        );
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), WaitingMac);
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(status(&app, id), Running);
        assert!(!app.waits_for_mac(&ava.id));
        assert_eq!(events(&app, &ava.id), 1);
        let wake = app.db.last_message(&ava.id, "event").unwrap();
        assert!(wake.text.contains("Der Mac ist wieder verbunden"));
        // The wake-up is an event of the server: no word of the user, so no approval is waived.
        assert!(!super::super::user_origin(Some(&wake.role)));
        // A second call has nobody left to wake.
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(events(&app, &ava.id), 1);
    }

    #[test]
    fn finish_after_a_missing_mac_closes_the_mission() {
        let (app, ava, id) = with_plan();
        for position in [1, 2] {
            app.move_mission_step(
                &ava.id,
                position,
                crate::runner::mission_run::StepAction::Skip("egal".into()),
            )
            .unwrap();
        }
        assert!(app.wait_for_mac(&ava.id));
        // The turn goes on and ends the mission before the turn is over.
        app.end_mission(&ava.id, crate::runner::mission_run::Outcome::Done)
            .unwrap();
        assert_eq!(status(&app, id), MissionStatus::Done);
        assert!(
            !app.waits_for_mac(&ava.id),
            "the wait is gone with the mission"
        );
    }

    #[test]
    fn stop_and_pause_remove_the_waiter() {
        let (app, ava, id) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        app.stop(&ava.id);
        assert!(!lock(&app.mac_waiters).contains_key(&ava.id));
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(events(&app, &ava.id), 0, "nobody wakes a stopped Orbi");
        assert_ne!(status(&app, id), WaitingMac);

        let (app, ava, _) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        app.pause(&ava.id, true);
        assert!(!lock(&app.mac_waiters).contains_key(&ava.id));
    }

    #[test]
    fn an_expired_waiter_is_dropped_without_the_mac() {
        let (app, ava, id) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), WaitingMac);
        lock(&app.mac_waiters).get_mut(&ava.id).unwrap().since -= 24 * 3_600_000 + 1;
        app.drop_stale_mac_waiters();
        assert!(!lock(&app.mac_waiters).contains_key(&ava.id));
        assert_eq!(status(&app, id), Running);
        assert_eq!(events(&app, &ava.id), 0);
    }

    #[test]
    fn one_order_wakes_at_most_twice() {
        let (app, ava, _) = with_plan();
        for round in 1..=3 {
            assert!(app.wait_for_mac(&ava.id));
            lock(&app.mac_waiters).get_mut(&ava.id).unwrap().order = Some(7);
            app.wake_mac_waiters(crate::db::now());
            assert_eq!(events(&app, &ava.id), round.min(2), "round {round}");
        }
    }

    #[test]
    fn a_card_answer_is_no_order_to_quote() {
        let (app, ava, _) = with_plan();
        let answer = app
            .db
            .add_message(&ava.id, "user", "Erledigt", None, false, Some("queued"))
            .unwrap();
        app.db.mark_card_answer(answer.id).unwrap();
        app.state()
            .get_mut(&ava.id)
            .unwrap()
            .run
            .as_mut()
            .unwrap()
            .turn = answer.id;
        assert!(app.wait_for_mac(&ava.id));
        assert_eq!(lock(&app.mac_waiters)[&ava.id].order, None);
    }

    #[test]
    fn a_turn_for_nobody_waits_for_nothing() {
        let (app, ava, id) = with_plan();
        app.state()
            .get_mut(&ava.id)
            .unwrap()
            .run
            .as_mut()
            .unwrap()
            .origin = "routine".into();
        assert!(!app.wait_for_mac(&ava.id));
        assert!(!app.waits_for_mac(&ava.id));
        assert_eq!(status(&app, id), Running);
    }

    #[test]
    fn no_wake_up_after_a_message_of_the_user_or_after_a_day() {
        let (app, ava, id) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        app.reconcile_mission_hold(&ava.id);
        lock(&app.mac_waiters).get_mut(&ava.id).unwrap().since -= 5_000;
        app.db
            .add_message(&ava.id, "user", "Vergiss es", None, false, Some("queued"))
            .unwrap();
        assert!(
            !app.waits_for_mac(&ava.id),
            "newer user words end the hold before the Mac is back"
        );
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), Running);
        app.wake_mac_waiters(crate::db::now());
        assert_eq!(events(&app, &ava.id), 0, "the user wrote since");
        assert_eq!(status(&app, id), Running, "the hold ends anyway");

        let (app, ava, _) = with_plan();
        assert!(app.wait_for_mac(&ava.id));
        app.wake_mac_waiters(crate::db::now() + 24 * 3_600_000 + 1);
        assert_eq!(events(&app, &ava.id), 0, "the wait expired");
    }

    #[test]
    fn reconcile_is_idempotent_and_leaves_other_missions_and_states_alone() {
        let (app, ava, id) = with_plan();
        app.reconcile_mission_hold(&ava.id);
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(
            status_events(&app, id),
            0,
            "nothing to change, nothing written"
        );
        // Verifying is not its business, whatever holds the Orbi.
        app.db.set_mission_status(id, Verifying, None).unwrap();
        app.state().get_mut(&ava.id).unwrap().limited_until = Some(crate::db::now() + 600_000);
        app.reconcile_mission_hold(&ava.id);
        assert_eq!(status(&app, id), Verifying);
        // Missions of another Orbi are not looked at.
        app.db.set_mission_status(id, Running, None).unwrap();
        app.reconcile_mission_hold("somebody-else");
        assert_eq!(status(&app, id), Running);
    }

    #[test]
    fn a_lost_race_is_only_logged() {
        let (app, _, id) = with_plan();
        app.db.set_mission_status(id, Cancelled, None).unwrap();
        assert!(!app.hold_move(id, Running, WaitingUser));
        assert_eq!(status(&app, id), Cancelled);
        // Gone altogether: also no panic.
        assert!(!app.hold_move(9_999, Running, WaitingUser));
    }

    #[test]
    fn after_a_restart_every_waiting_mission_runs_again() {
        let (app, _, id) = with_plan();
        app.db.set_mission_status(id, WaitingUser, None).unwrap();
        app.state().clear(); // the restart: no run, no waiter, no takeover
        app.reconcile_all_mission_holds();
        assert_eq!(status(&app, id), Running);
    }
}
