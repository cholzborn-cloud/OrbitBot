//! What an Orbi that rests keeps open on its Docker computer. Its browser has a window, so
//! `agent-browser` never closes it by itself, and each one takes about 1 GB of a small server.

use crate::db::now;
use crate::runner::{App, lock};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// How long an Orbi did nothing before its browser is closed.
const BROWSER_REST: i64 = 2 * HOUR;
/// A handoff the user went past with a new request still keeps the browser for this long.
const LEFT_HANDOFF: i64 = 7 * 24 * HOUR;
/// After a turn that ended this long ago, something of it may still be in use: a page, a login, a
/// test server.
const STILL_IN_USE: i64 = 6 * HOUR;
/// A computer in constant use gets the new programs after this time at the latest.
const NEW_PROGRAMS_WITHIN: Duration = Duration::from_secs(48 * 3600);

/// Orders the user can still pay on the page the Orbi left open.
const OPEN_ORDERS: [&str; 4] = ["awaiting_approval", "approved", "paying", "waiting_3ds"];

#[derive(Default)]
pub(crate) struct Rest {
    /// By Orbi: the live screens that show it now, and when the last one was closed.
    screens: HashMap<String, (usize, i64)>,
    /// By Orbi: its last activity when its browser was closed, so that this happens once.
    closed: HashMap<String, i64>,
}

/// A live screen that is open until this drops.
pub(crate) struct Watching<'a>(&'a App, String);

impl Drop for Watching<'_> {
    fn drop(&mut self) {
        let mut rest = lock(&self.0.rest);
        let screen = rest.screens.entry(self.1.clone()).or_default();
        *screen = (screen.0.saturating_sub(1), now());
    }
}

impl App {
    pub(crate) fn watching(&self, bot_id: &str) -> Watching<'_> {
        let mut rest = lock(&self.rest);
        rest.screens.entry(bot_id.to_string()).or_default().0 += 1;
        Watching(self, bot_id.to_string())
    }

    /// Closes the browser of every Orbi that has rested for long. Blocks on Docker.
    pub(crate) fn rest_browsers(self: &Arc<Self>, now: i64) {
        if !self.pc.uses_containers() {
            return;
        }
        for bot in self.db.bots() {
            let Some(last) = self.rests_since(&bot.id, now) else {
                continue;
            };
            if lock(&self.rest).closed.get(&bot.id) == Some(&last) || !self.pc.sandbox.runs(&bot.id)
            {
                continue;
            }
            let closed = self.while_idle(&bot.id, || {
                // The user may have opened the live screen just now.
                (self.rests_since(&bot.id, now) == Some(last)).then(|| self.close_browser(&bot.id))
            });
            if let Some(Some(result)) = closed {
                lock(&self.rest).closed.insert(bot.id.clone(), last);
                if let Err(error) = result {
                    warn!(
                        "browser",
                        "Could not close the browser of {}: {error}", bot.id
                    );
                }
            }
        }
    }

    /// The last activity of an Orbi whose browser nobody needs any more.
    fn rests_since(&self, bot_id: &str, now: i64) -> Option<i64> {
        let seen = self.screen_seen(bot_id, now);
        let said = self
            .db
            .messages_page(bot_id, None, 1, None)
            .last()
            .map_or(0, |message| message.created_at);
        let ran = self.db.last_run(bot_id).map_or(0, |(_, end)| end);
        let last = said.max(ran).max(seen);
        let open = now - last < BROWSER_REST
            || self.db.waits_on_screen(bot_id, now - LEFT_HANDOFF)
            || self.can_be_paid(bot_id, 0);
        (!open).then_some(last)
    }

    /// When the user last had the live screen of this Orbi open: `now` while it is, 0 for never.
    fn screen_seen(&self, bot_id: &str, now: i64) -> i64 {
        match lock(&self.rest).screens.get(bot_id) {
            Some((0, closed)) => *closed,
            Some(_) => now,
            None => 0,
        }
    }

    /// The user can still pay an order of this Orbi that was made since then.
    fn can_be_paid(&self, bot_id: &str, since: i64) -> bool {
        self.db
            .orders_in(&OPEN_ORDERS)
            .iter()
            .any(|order| order.bot_id == bot_id && order.created_at >= since)
    }

    /// How old an Orbi's container may be to go on with older programs than the newest image has.
    /// The programs change every day; a new container starts without the open page, its login and
    /// what runs in the background, so it comes when nothing of that is in use.
    pub(crate) fn keeps_computer(&self, bot_id: &str, now: i64) -> Duration {
        let last = self.db.last_run(bot_id);
        let turn = last.map_or(0, |(start, _)| start);
        let left = now - LEFT_HANDOFF;
        // The page is the user's: they use it, are asked to, or this turn is about what they did.
        if now - self.screen_seen(bot_id, now) < STILL_IN_USE
            || self.db.handoff_in_use(bot_id, turn, left)
            || self.can_be_paid(bot_id, left)
        {
            return Duration::MAX;
        }
        match last {
            Some((_, end)) if now - end < STILL_IN_USE => NEW_PROGRAMS_WITHIN,
            _ => Duration::ZERO,
        }
    }

    /// Nobody needs what is open on this Orbi's computer: its last run ended a day ago, nothing is
    /// held, no order is being paid and the user did not just use its screen. A handoff card nobody
    /// answered keeps it for a week.
    pub(crate) fn computer_rests(&self, bot_id: &str, now: i64) -> bool {
        let rested = self
            .db
            .last_run_end(bot_id)
            .is_none_or(|end| now - end >= 24 * HOUR);
        rested
            && !self.is_held_or_busy(bot_id)
            && !self.is_compacting(bot_id)
            && now - self.screen_seen(bot_id, now) >= STILL_IN_USE
            && !self.can_be_paid(bot_id, 0)
            && !self.db.handoff_in_use(bot_id, i64::MAX, now - LEFT_HANDOFF)
    }

    fn close_browser(&self, bot_id: &str) -> Result<(), String> {
        let mut args = self.browser_base(bot_id);
        args.push("close".into());
        let command = self.pc.command("agent-browser", &args, &[], Some(bot_id));
        let out = crate::computer::output_within(command, Duration::from_secs(30))?;
        if out.status.success() {
            return Ok(());
        }
        Err(self.vault.mask(String::from_utf8_lossy(&out.stderr).trim()))
    }

    /// Wakes the computer of an Orbi without a run, which a stop or a restart of the machine left
    /// standing still, for the server's own use of its browser. `prepare` does it for a run. Blocks
    /// on Docker.
    pub(crate) fn wake_after_stop(self: &std::sync::Arc<Self>, bot_id: &str) {
        if !self.pc.uses_containers() || !self.lift_stop_mark(bot_id) {
            return;
        }
        if let Err(error) = self.wake_computer(bot_id) {
            warn!(
                "sandbox",
                "Could not wake the computer of {bot_id}: {error}"
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::computer::Computer;
    use crate::runner::{test_app_on, test_dir};
    use serde_json::json;
    use std::path::PathBuf;

    /// An app on a stand-in for Docker that writes down its calls. The container runs while the
    /// file `running` is there.
    pub(crate) fn app() -> (Arc<App>, String, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir();
        let docker = dir.join("docker");
        let at = dir.display();
        let script = format!(
            r#"#!/bin/sh
echo "$*" >> '{at}/calls'
case "$1 $*" in
  "inspect "*managed*Running*) test -e '{at}/running' && echo 'orbitbot|true' || echo 'orbitbot|false' ;;
  "inspect "*Running*) test -e '{at}/running' && echo true || echo false ;;
  "inspect "*managed*) echo orbitbot ;;
  "start "*) touch '{at}/running' ;;
esac
"#
        );
        std::fs::write(&docker, script).unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("running"), "").unwrap();
        let pc = Computer::parse("docker", "/w".into(), PathBuf::new(), 0)
            .unwrap()
            .with_docker_program(&docker.display().to_string());
        let app = test_app_on(dir.clone(), pc);
        let bot = app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        (app, bot, dir)
    }

    fn calls(dir: &std::path::Path, word: &str) -> usize {
        std::fs::read_to_string(dir.join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(word))
            .count()
    }

    fn ran(app: &App, bot: &str, start: i64) {
        app.db
            .add_usage_run(bot, "done", "claude", "m", start, 1_000, None, None, None)
            .unwrap();
    }

    fn handoff(app: &App, bot: &str) -> crate::db::Message {
        let card = json!({"kind": "handoff", "question": "Melde dich an."});
        app.add_card(bot, card).unwrap()
    }

    #[tokio::test]
    async fn the_browser_of_a_resting_orbi_is_closed_once() {
        let (app, bot, dir) = app();
        let at = now();
        ran(&app, &bot, at);
        app.rest_browsers(at + HOUR);
        assert_eq!(calls(&dir, " close"), 0, "it worked an hour ago");
        app.rest_browsers(at + 3 * HOUR);
        app.rest_browsers(at + 4 * HOUR);
        assert_eq!(calls(&dir, " close"), 1);
        assert_eq!(calls(&dir, &format!("--session orbitbot-{bot} close")), 1);
        // It worked again, so it is closed again; a container that stands still has no browser.
        ran(&app, &bot, at + 5 * HOUR);
        std::fs::remove_file(dir.join("running")).unwrap();
        app.rest_browsers(at + 9 * HOUR);
        assert_eq!(calls(&dir, " close"), 1);
        std::fs::write(dir.join("running"), "").unwrap();
        app.rest_browsers(at + 9 * HOUR);
        assert_eq!(calls(&dir, " close"), 2);
        assert_eq!(calls(&dir, "stop --time"), 0, "the computer itself goes on");
        assert!(!app.is_busy(&bot));
    }

    #[tokio::test]
    async fn whoever_still_needs_the_page_keeps_the_browser() {
        let (app, bot, dir) = app();
        let at = now();
        ran(&app, &bot, at);
        let later = at + 30 * HOUR;
        let none = |what: &str| {
            app.rest_browsers(later);
            assert_eq!(calls(&dir, " close"), 0, "{what}");
        };
        // Someone looks at the live screen.
        let screen = app.watching(&bot);
        none("the live screen is open");
        drop(screen);
        assert_eq!(app.rests_since(&bot, now() + HOUR), None);
        // It works, or is paused for a takeover.
        app.hold_drain(&bot);
        none("a turn runs");
        app.state_for_test(&bot, |working, paused| (*working, *paused) = (false, true));
        none("a takeover");
        app.state_for_test(&bot, |_, paused| *paused = false);
        // A handoff nobody answered, also after a new request.
        let card = handoff(&app, &bot);
        none("an open handoff");
        app.db
            .add_message(&bot, "user", "Und das Wetter?", None, false, None)
            .unwrap();
        none("a handoff the user went past");
        let mut done = card.card.clone().unwrap();
        done["picked"] = json!(0);
        app.db.set_card(card.id, &done).unwrap();
        app.rest_browsers(later);
        assert_eq!(calls(&dir, " close"), 1, "answered, and rested since");
    }

    #[test]
    fn new_programs_wait_while_the_computer_is_in_use() {
        let (app, bot, _dir) = app();
        let at = now();
        assert_eq!(app.keeps_computer(&bot, at), Duration::ZERO, "new");
        ran(&app, &bot, at);
        assert_eq!(app.keeps_computer(&bot, at + HOUR), NEW_PROGRAMS_WITHIN);
        assert_eq!(app.keeps_computer(&bot, at + 8 * HOUR), Duration::ZERO);
        // "Melde dich an" in the evening, "Erledigt" in the morning.
        let card = handoff(&app, &bot);
        assert_eq!(app.keeps_computer(&bot, at + 14 * HOUR), Duration::MAX);
        ran(&app, &bot, at + 15 * HOUR);
        let mut done = card.card.unwrap();
        done["picked"] = json!(0);
        app.db.set_card(card.id, &done).unwrap();
        assert_eq!(
            app.keeps_computer(&bot, at + 40 * HOUR),
            Duration::ZERO,
            "the handoff is long over"
        );
    }

    /// The card in the evening, a silent check-in after it, and the next one in the morning.
    #[test]
    fn a_check_in_after_a_handoff_leaves_its_page_open() {
        let (app, bot, _dir) = app();
        let at = now();
        let card = handoff(&app, &bot);
        ran(&app, &bot, at + HOUR);
        let morning = at + 14 * HOUR;
        assert_eq!(app.keeps_computer(&bot, morning), Duration::MAX);
        assert!(!app.computer_rests(&bot, at + 30 * HOUR));
        // Nobody answers: the programs do not stay old for good.
        let late = at + 8 * 24 * HOUR;
        assert_eq!(app.keeps_computer(&bot, late), Duration::ZERO);
        assert!(app.computer_rests(&bot, late));
        // "Erledigt" without a look at the live screen: the turn of that answer is about the page.
        let mut done = card.card.unwrap();
        done["picked"] = json!(0);
        app.db.set_card(card.id, &done).unwrap();
        assert_eq!(app.keeps_computer(&bot, morning), Duration::ZERO);
        ran(&app, &bot, card.created_at + 1);
        std::thread::sleep(Duration::from_millis(5));
        let answer = crate::db::Submission {
            text: "Erledigt",
            reply_to: Some(card.id),
            card_answer: true,
            ..Default::default()
        };
        app.db.submit_message(&bot, &answer).unwrap();
        assert_eq!(app.keeps_computer(&bot, morning), Duration::MAX);
    }

    #[test]
    fn a_computer_the_user_worked_on_is_kept() {
        let (app, bot, _dir) = app();
        let at = now();
        ran(&app, &bot, at - 30 * HOUR);
        assert_eq!(app.keeps_computer(&bot, at), Duration::ZERO);
        assert!(app.computer_rests(&bot, at));
        let kept = |at: i64| (app.keeps_computer(&bot, at), app.computer_rests(&bot, at));
        let screen = app.watching(&bot);
        assert_eq!(kept(at + 9 * HOUR), (Duration::MAX, false), "it is open");
        drop(screen);
        assert_eq!(kept(at + HOUR), (Duration::MAX, false), "just closed");
        assert_eq!(kept(at + 7 * HOUR), (Duration::ZERO, true));
    }

    #[test]
    fn a_routine_leaves_the_checkout_of_an_open_order() {
        let (app, _, _dir) = app();
        let order = crate::shop::pay_a::tests::order_in(&app, true);
        let kept = |at: i64| app.keeps_computer(&order.bot_id, at);
        assert_eq!(kept(now() + 9 * HOUR), Duration::MAX);
        assert_eq!(kept(now() + 8 * 24 * HOUR), Duration::ZERO);
    }

    #[test]
    fn a_stopped_computer_wakes_for_the_checkout_but_never_during_a_stop() {
        let (app, bot, dir) = app();
        let marker = dir.join("bots").join(&bot).join("run.stop");
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(&marker, "stopped\n").unwrap();
        std::fs::remove_file(dir.join("running")).unwrap();
        app.stopping_for_test(&bot, 1);
        app.wake_after_stop(&bot);
        assert!(marker.exists(), "the stop is still being done");
        assert_eq!(calls(&dir, "start "), 0);
        app.stopping_for_test(&bot, 0);
        app.wake_after_stop(&bot);
        assert!(!marker.exists(), "with it every command ends at once");
        assert_eq!(calls(&dir, "start "), 1);
    }

    /// Stop while the pay card stands in the chat, then the user pays.
    #[tokio::test]
    async fn the_checkout_after_a_stop_finds_a_computer_that_runs() {
        let (app, _, dir) = app();
        let order = crate::shop::pay_a::tests::order_in(&app, true);
        app.rest_browsers(now() + 30 * HOUR);
        assert_eq!(calls(&dir, &format!("orbitbot-{} close", order.bot_id)), 0);
        let marker = dir.join("bots").join(&order.bot_id).join("run.stop");
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(&marker, "stopped\n").unwrap();
        std::fs::remove_file(dir.join("running")).unwrap();
        crate::shop::pay_a::show_handoff(&app, &order, true);
        for _ in 0..200 {
            if calls(&dir, "start ") > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(calls(&dir, "start "), 1);
        assert!(!marker.exists());
    }
}
