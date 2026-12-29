//! What becomes due while its program cannot work: at the usage limit or signed out. A reminder needs
//! no program, its words arrive on time. Other work says on time that it comes later, and after a new
//! sign-in it is made up for once. A child module of `runner`, so it shares its private state.

use super::{App, lock, when_de, when_en};
use crate::db::{DbResult, Message, Report, Routine, now};
use crate::routine::report::{Reports, reports};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What the clock starts, not the user, a mail or a webhook.
const CLOCK: [&str; 3] = ["schedule", "once", "catch-up"];
/// `routine_runs.held`: the chat said that this run comes later.
const TOLD: &str = "told";
/// The sign-in was gone. The run waits for the next one.
const LOGIN: &str = "login";
/// It had its second try, or was only named: never again by itself.
const OVER: &str = "over";
/// Older than this, a missed run is only named.
const FRESH_MS: i64 = 24 * 3_600_000;
/// At most this many missed runs of one Orbi start after a sign-in.
const MAX_AGAIN: usize = 5;

/// Orders, what has to be looked up, and conditions. In doubt it is work: then the chat still says on
/// time what the reminder is about.
const WORK: &str = "\
    such suche schau schaue prüf prüfe check checke recherchiere fass fasse schreib schreibe \
    schick schicke sende hol hole lies öffne erstell erstelle mach mache zeig zeige sag sage \
    nenn nenne berechne finde füge trag trage starte gib lade plane buche bestell bestelle \
    vergleiche melde search look read send write summarize summarise open create find show \
    tell list get fetch compare book add wetter kalender termine terminen mails posteingang \
    nachrichten aktuell aktuelle aktuellen neuigkeiten preis preise übersicht \
    zusammenfassung welche welcher welches weather calendar appointments inbox emails news \
    latest current prices summary overview which wenn falls sofern sobald ob außer if when \
    unless whether";

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect()
}

/// Whether these words only remind of something, so that saying them is the whole job.
fn only_words(text: &str) -> bool {
    if text.chars().count() > 300 || text.contains('`') || text.contains("://") {
        return false;
    }
    let words = words_of(text);
    let words = match words.first().map(String::as_str) {
        Some("bitte" | "please") => &words[1..],
        _ => &words[..],
    };
    let Some(first) = words.first() else {
        return false;
    };
    let second = words.get(1).map_or("", String::as_str);
    let reminds = (first.starts_with("erinner") || first.starts_with("remind"))
        && !matches!(first.as_str(), "erinnerungen" | "reminders")
        || matches!(first.as_str(), "denk" | "denke") && matches!(second, "an" | "ans" | "daran")
        || first == "vergiss" && second == "nicht"
        || first == "don" && second == "t" && words.get(2).is_some_and(|w| w == "forget");
    reminds
        && words.iter().enumerate().all(|(at, word)| {
            !WORK.split_whitespace().any(|w| w == word)
                // "Mama eine Mail zu schreiben", "remind me to check the oven": the user does it.
                || at > 0 && matches!(words[at - 1].as_str(), "zu" | "to")
        })
}

/// The reminder as the user reads it: "Erinnere Anna daran, Milch zu kaufen" is an order to the Orbi.
fn spoken(text: &str) -> String {
    let text = text.trim();
    let words: Vec<&str> = text.split_whitespace().collect();
    let lower = |at: usize| {
        words
            .get(at)
            .map(|w| w.trim_end_matches([',', ':']).to_lowercase())
            .unwrap_or_default()
    };
    let first = usize::from(matches!(lower(0).as_str(), "bitte" | "please"));
    let verb = lower(first);
    if matches!(verb.as_str(), "erinner" | "erinnere") {
        let at = (first + 1..words.len().min(first + 9))
            .find(|at| matches!(lower(*at).as_str(), "an" | "ans" | "daran"));
        if let Some(at) = at {
            return format!("Denk {}", words[at..].join(" "));
        }
    }
    if verb == "remind" && words.len() > first + 3 {
        let rest = first + 2;
        match lower(rest).as_str() {
            "to" | "that" => return format!("Remember {}", words[rest..].join(" ")),
            "of" | "about" => return format!("Remember {}", words[rest + 1..].join(" ")),
            _ => {}
        }
    }
    text.to_string()
}

/// How many missed runs of an Orbi start again, and the names of the routines that do not.
#[derive(Default)]
struct Missed {
    again: usize,
    named: Vec<String>,
}

impl App {
    /// The routine this turn started with, when it only reminds of something: no script, no data, no
    /// next Orbi, and it is not one that stays silent without news.
    fn reminder_of(&self, msg: &Message) -> Option<Routine> {
        if msg.role != "routine" {
            return None;
        }
        let (trigger, _) = self.db.run_held(msg.id)?;
        let r = self.db.routine(&self.db.routine_of_message(msg.id)?)?;
        let pure = (trigger == "manual" || CLOCK.contains(&trigger.as_str()))
            && r.check.is_none()
            && r.trigger.is_none()
            && r.next.is_empty()
            && reports(&r) != Some(Reports::News)
            && msg.text == format!("{}: {}", r.name, r.instruction)
            && only_words(&r.instruction);
        pure.then_some(r)
    }

    /// The program of this turn cannot work. A reminder arrives all the same: its words go into the
    /// chat and its run is done. False: this turn is no reminder.
    pub(crate) fn remind_instead(&self, msg: &Message) -> bool {
        let Some(r) = self.reminder_of(msg) else {
            return false;
        };
        // The run may have said it before the limit cut it off.
        if !self.db.said_in_request(&msg.bot_id, msg.id) {
            self.say(&msg.bot_id, &spoken(&r.instruction), false);
        }
        self.db
            .finish_routine_turn(msg.id, "done")
            .report("end a reminder");
        self.send(json!({ "type": "routinesChanged", "botId": msg.bot_id }));
        true
    }

    /// A routine came due and its turn is not queued yet. True: it was a reminder and has arrived.
    pub(crate) fn remind_when_out(&self, r: &Routine, msg: &Message) -> bool {
        let (paused, limited) = self
            .state()
            .get(&r.bot_id)
            .map(|s| (s.paused, s.limited_until.is_some_and(|until| until > now())))
            .unwrap_or_default();
        !paused && (limited || self.lost_sign_in(r)) && self.remind_instead(msg)
    }

    /// Whether the program this routine runs with has lost its sign-in.
    fn lost_sign_in(&self, r: &Routine) -> bool {
        let harness = match &r.own_model {
            Some(own) => own.harness.clone(),
            None => self
                .db
                .bot(&r.bot_id)
                .map(|b| b.harness)
                .unwrap_or_default(),
        };
        self.failed_logins().contains_key(&harness)
    }

    /// What the clock started waits behind a usage limit: reminders arrive now, other work says once
    /// that it comes later. Also what was queued before the limit was met.
    pub(crate) fn tell_what_waits(&self) {
        let at = now();
        let waiting: Vec<(Message, i64)> = self
            .state()
            .values()
            .filter(|s| !s.paused && !s.deleting && !s.resetting)
            .filter_map(|s| Some((s, s.limited_until.filter(|until| *until > at)?)))
            .flat_map(|(s, until)| {
                let routines = s.queue.iter().filter(|m| m.role == "routine");
                routines.map(move |m| (m.clone(), until))
            })
            .collect();
        for (msg, until) in waiting {
            let Some((trigger, held)) = self.db.run_held(msg.id) else {
                continue;
            };
            if !CLOCK.contains(&trigger.as_str()) {
                continue;
            }
            if self.reminder_of(&msg).is_some() {
                // Out of the queue first: only who took it may say it.
                let taken = self.with_state(&msg.bot_id, |s| {
                    let before = s.queue.len();
                    s.queue.retain(|m| m.id != msg.id);
                    s.queue.len() < before
                });
                if taken {
                    self.remind_instead(&msg);
                    self.push_bot(&msg.bot_id);
                }
                continue;
            }
            let routine = self.db.routine_of_message(msg.id);
            let Some(r) = routine.and_then(|id| self.db.routine(&id)) else {
                continue;
            };
            if held.is_some() || until - at < 60_000 || reports(&r) == Some(Reports::News) {
                continue;
            }
            if self
                .db
                .hold_run(msg.id, TOLD)
                .report("remember that a run comes later")
                .is_some()
            {
                self.say(&msg.bot_id, &self.comes_later(&r, until), false);
            }
        }
    }

    fn comes_later(&self, r: &Routine, until: i64) -> String {
        // What may be a reminder after all says at least what it is about.
        let about = crate::prompt::is_reminder(&r.instruction);
        let words: String = r.instruction.trim().chars().take(300).collect();
        if self.language() == "Englisch" {
            let mut text = format!(
                "“{}” is due, but the usage limit is reached. I will do it {}.",
                r.name,
                when_en(until)
            );
            if about {
                text.push_str(&format!(" It is about: {words}"));
            }
            return text;
        }
        let mut text = format!(
            "„{}“ ist fällig, aber das Nutzungslimit ist erreicht. Ich hole es {} nach.",
            r.name,
            when_de(until)
        );
        if about {
            text.push_str(&format!(" Es geht um: {words}"));
        }
        text
    }

    /// The error line of a run that met a lost sign-in: names the routine, and remembers the run for the
    /// next sign-in. A run started by hand, or one that had its second try, stays with the button.
    pub(crate) fn note_lost_login(&self, msg: &Message, line: String) -> String {
        if msg.role == "group" {
            return line;
        }
        let Some((trigger, held)) = self.db.run_held(msg.id) else {
            return line;
        };
        let routine = self.db.routine_of_message(msg.id);
        let Some(r) = routine.and_then(|id| self.db.routine(&id)) else {
            return line;
        };
        if trigger == "manual" || held.as_deref() == Some(OVER) {
            return line;
        }
        if self
            .db
            .hold_run(msg.id, LOGIN)
            .report("remember a run without a login")
            .is_none()
        {
            return line;
        }
        if self.language() == "Englisch" {
            format!(
                "“{}” could not run. {line} Then I will catch up on it if it still makes sense.",
                r.name
            )
        } else {
            format!(
                "„{}“ ist ausgefallen. {line} Danach hole ich es nach, wenn es noch passt.",
                r.name
            )
        }
    }

    /// A program is signed in again, whatever way: what failed without the sign-in runs once more. What
    /// is outdated is only named, in one line for each Orbi.
    pub(crate) fn catch_up_after_login(self: &Arc<Self>) {
        // Not at the same moment as "Try again" (`retry_failed`).
        let _operation = lock(&self.chat_ops);
        let runs = self.db.runs_without_login();
        if runs.is_empty() {
            return;
        }
        let at = now();
        let mut seen = HashSet::new();
        let mut found: HashMap<String, Missed> = HashMap::new();
        // The newest first: it stands for the ones of the same routine before it.
        for run in runs {
            let Some(r) = self.db.routine(&run.routine_id) else {
                continue;
            };
            if self.lost_sign_in(&r) || self.sits_out(&r.bot_id) {
                continue;
            }
            let clock = CLOCK.contains(&run.trigger.as_str());
            let newer = clock && (!seen.insert(r.id.clone()) || self.db.ran_since(&r.id, run.id));
            // The user switched it off meanwhile. A one-time routine does that itself when it starts.
            let off = !r.enabled && r.once_at.is_none();
            let turn = self.db.message(run.message_id).filter(|_| !newer && !off);
            let missed = found.entry(r.bot_id.clone()).or_default();
            if let Some(turn) = turn {
                let late = at - run.at;
                // Closer to its next run than to the one it missed.
                let soon = || {
                    clock
                        && r.once_at.is_none()
                        && crate::cron::next_run(&r.cron, &chrono::Local::now())
                            .is_some_and(|next| next.timestamp_millis() - at < late)
                };
                let outdated =
                    late > FRESH_MS || clock && !r.catch_up || missed.again >= MAX_AGAIN || soon();
                if !outdated {
                    let line = self.db.error_line_of(&turn);
                    match self.run_turn_again(turn, line) {
                        Ok(true) => missed.again += 1,
                        Ok(false) => {}
                        Err(error) => {
                            warn!("runner", "Could not make up for a routine: {error}");
                            continue; // the next tick tries again
                        }
                    }
                } else if !missed.named.contains(&r.name) {
                    missed.named.push(r.name.clone());
                }
            }
            self.db
                .hold_run(run.message_id, OVER)
                .report("remember that a run was made up for");
        }
        for (bot_id, missed) in found {
            if missed.named.is_empty() {
                continue;
            }
            let english = self.language() == "Englisch";
            let quoted = |name: &String| {
                if english {
                    format!("“{name}”")
                } else {
                    format!("„{name}“")
                }
            };
            let mut names: Vec<String> = missed.named.iter().take(5).map(quoted).collect();
            if missed.named.len() > 5 {
                names.push(format!("+{}", missed.named.len() - 5));
            }
            let title = self.tr("Nicht nachgeholt", "Not made up for");
            self.add_card(
                &bot_id,
                json!({ "kind": "line", "icon": "clock", "title": title, "text": names.join(", ") }),
            )
            .report("name the runs that are outdated");
        }
    }

    /// Runs the ended turn again. `line`: its error line, whose button is used up with that. The caller
    /// holds `chat_ops`. False: its group discussion was stopped.
    pub(super) fn run_turn_again(
        self: &Arc<Self>,
        turn: Message,
        line: Option<i64>,
    ) -> DbResult<bool> {
        if turn.status.as_deref() != Some("done") {
            return Ok(false);
        }
        // It may have done something already, so nothing of it waives a card again.
        self.db.mark_cut(turn.id)?;
        self.db.set_status(turn.id, "queued")?;
        if !self.db.still_queued(turn.id) {
            self.db.set_status(turn.id, "done")?;
            return Ok(false);
        }
        self.db.reopen_routine_run(turn.id)?;
        if let Some(line) = line {
            self.update_card(line, |card| {
                card["retried"] = json!(true);
                true
            });
        }
        let mut again = turn;
        again.status = Some("running".into()); // its prompt says that it goes on
        self.enqueue(again);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Bot, RoutinePatch};

    const DENTIST: &str = "Erinnere Anna an den Zahnarzt um 15 Uhr.";

    fn orbi(app: &Arc<App>) -> Bot {
        app.db.create_bot("Orbi", None, "claude", None, None, true)
    }

    fn routine(app: &Arc<App>, bot: &Bot, name: &str, text: &str, cron: Option<&str>) -> Routine {
        let patch = RoutinePatch {
            cron: cron.map(String::from),
            once_at: cron.is_none().then(|| Some(now() - 1000)),
            catch_up: Some(true),
            ..Default::default()
        };
        app.db.add_routine(&bot.id, name, text, patch).unwrap()
    }

    fn limit(app: &Arc<App>, bot: &Bot) {
        app.with_state(&bot.id, |s| s.limited_until = Some(now() + 3_600_000));
    }

    /// The bubbles of the Orbi, oldest first.
    fn said(app: &Arc<App>, bot: &Bot) -> Vec<String> {
        let list = app.db.messages_page(&bot.id, None, 80, None).into_iter();
        list.filter(|m| m.role == "bot" && !m.text.is_empty())
            .map(|m| m.text)
            .collect()
    }

    fn status(app: &Arc<App>, r: &Routine) -> String {
        app.db.routine_runs(&r.id)[0].status.clone()
    }

    #[test]
    fn only_plain_reminders_count_as_reminders() {
        for (text, heard) in [
            ("denk an Zahnarzt", "denk an Zahnarzt"),
            (DENTIST, "Denk an den Zahnarzt um 15 Uhr."),
            (
                "Erinnere Anna daran, Mama eine Mail zu schreiben",
                "Denk daran, Mama eine Mail zu schreiben",
            ),
            (
                "Remind Anna to check the oven",
                "Remember to check the oven",
            ),
            ("Remind Anna of the meeting", "Remember the meeting"),
            (
                "Erinnerung: Müll rausbringen",
                "Erinnerung: Müll rausbringen",
            ),
        ] {
            assert!(only_words(text), "{text}");
            assert_eq!(spoken(text), heard);
        }
        for text in [
            "",
            "Bitte",
            "Fass die Mails zusammen und erinnere mich an offene",
            "Erinnere mich, wenn es regnet",
            "Erinnere mich an die Termine von morgen",
            "Erinnere mich an den Flug und such die Abfahrt der Bahn",
            "Erinnerungen von heute vorlesen",
        ] {
            assert!(!only_words(text), "{text}");
        }
    }

    #[tokio::test]
    async fn a_reminder_arrives_on_time_at_the_limit_and_other_work_says_it_comes_later() {
        let app = crate::runner::test_app();
        let bot = orbi(&app);
        // Nothing may start by itself.
        app.hold_drain(&bot.id);
        // Queued before the limit is met.
        let early = routine(&app, &bot, "Tee", "Denk an den Tee", None);
        crate::cron::fire(&app, &early, "once", None).unwrap();
        limit(&app, &bot);
        app.tell_what_waits();
        assert_eq!(said(&app, &bot), ["Denk an den Tee"]);
        assert_eq!(status(&app, &early), "done");
        // Due while the limit lasts.
        let due = routine(&app, &bot, "Zahnarzt", DENTIST, None);
        crate::cron::fire(&app, &due, "once", None).unwrap();
        assert_eq!(said(&app, &bot)[1..], ["Denk an den Zahnarzt um 15 Uhr."]);
        assert_eq!(status(&app, &due), "done");
        // Work waits, and says so once.
        let work = routine(&app, &bot, "Lage", "Fass die Lage zusammen", None);
        crate::cron::fire(&app, &work, "once", None).unwrap();
        app.tell_what_waits();
        app.tell_what_waits();
        let all = said(&app, &bot);
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all[2].contains("„Lage“ ist fällig"), "{all:?}");
        assert_eq!(status(&app, &work), "queued");
        // A paused Orbi keeps quiet.
        app.with_state(&bot.id, |s| s.paused = true);
        let paused = routine(&app, &bot, "Bus", "Denk an den Bus", None);
        crate::cron::fire(&app, &paused, "once", None).unwrap();
        app.tell_what_waits();
        assert_eq!(said(&app, &bot).len(), 3);
    }

    #[tokio::test]
    async fn a_reminder_whose_own_run_meets_the_limit_arrives_too() {
        let app = crate::runner::test_app();
        let bot = orbi(&app);
        app.hold_drain(&bot.id);
        let r = routine(&app, &bot, "Zahnarzt", DENTIST, None);
        let id = crate::cron::fire(&app, &r, "once", None).unwrap().unwrap();
        app.test_hold_for_limit(&bot, &app.db.message(id).unwrap());
        assert_eq!(said(&app, &bot), ["Denk an den Zahnarzt um 15 Uhr."]);
        assert_eq!(status(&app, &r), "done");
    }

    /// A run of `r` that failed `hours` ago because the sign-in was gone.
    fn fail(app: &Arc<App>, bot: &Bot, r: &Routine, trigger: &str, hours: i64) -> i64 {
        let id = crate::cron::fire(app, r, trigger, None).unwrap().unwrap();
        app.with_state(&bot.id, |s| s.queue.clear());
        let line = app.note_lost_login(&app.db.message(id).unwrap(), "Abgemeldet.".into());
        app.say_error(&bot.id, &line, "login", id, "claude");
        app.db.finish_routine_turn(id, "error").unwrap();
        app.db
            .conn()
            .execute(
                "UPDATE routine_runs SET at = at - ?2 WHERE message_id = ?1",
                rusqlite::params![id, hours * 3_600_000],
            )
            .unwrap();
        id
    }

    #[tokio::test]
    async fn after_a_new_sign_in_missed_runs_start_once_and_outdated_ones_are_named() {
        let app = crate::runner::test_app();
        let bot = orbi(&app);
        app.hold_drain(&bot.id);
        app.mark_auth_failed("claude");
        let brief = routine(&app, &bot, "Lage", "Fass die Lage zusammen", None);
        let old = routine(&app, &bot, "Uralt", "Fass alles zusammen", None);
        // Every year on one day: its next run is far away.
        let month = chrono::Datelike::month(&chrono::Utc::now());
        let half_a_year_on = format!("0 0 1 {} *", (month + 5) % 12 + 1);
        let yearly = routine(
            &app,
            &bot,
            "Jahr",
            "Fass das Jahr zusammen",
            Some(&half_a_year_on),
        );
        let minutely = routine(
            &app,
            &bot,
            "Takt",
            "Fass den Takt zusammen",
            Some("* * * * *"),
        );
        let missed = fail(&app, &bot, &brief, "once", 1);
        fail(&app, &bot, &old, "once", 30);
        fail(&app, &bot, &yearly, "schedule", 2);
        fail(&app, &bot, &minutely, "schedule", 1);
        let first = fail(&app, &bot, &minutely, "schedule", 1);
        assert!(said(&app, &bot)[0].contains("„Lage“ ist ausgefallen"));
        let queued = || {
            app.with_state(&bot.id, |s| {
                s.queue.iter().map(|m| m.id).collect::<Vec<_>>()
            })
        };
        app.catch_up_after_login();
        assert!(queued().is_empty(), "still signed out");
        // Any way of signing in ends in this.
        app.clear_auth_failed("claude");
        app.catch_up_after_login();
        let started = queued();
        assert!(
            started.contains(&missed) && !started.contains(&first),
            "{started:?}"
        );
        assert!(started.len() <= 2, "{started:?}");
        assert_eq!(status(&app, &brief), "queued");
        let lines: Vec<String> = app
            .db
            .messages_page(&bot.id, None, 80, None)
            .into_iter()
            .filter_map(|m| m.card.filter(|c| c["kind"] == "line"))
            .map(|c| c["text"].as_str().unwrap_or_default().to_string())
            .collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("„Uralt“") && lines[0].contains("„Takt“"),
            "{lines:?}"
        );
        assert_eq!(lines[0].matches("Takt").count(), 1);
        // Once: not with the next tick, and not after a second failure of the same turn.
        app.db.finish_routine_turn(missed, "error").unwrap();
        app.with_state(&bot.id, |s| s.queue.clear());
        app.catch_up_after_login();
        assert!(queued().is_empty());
        // The button of the error line is used up as well.
        let button = app
            .db
            .error_line_of(&app.db.message(missed).unwrap())
            .unwrap();
        assert!(!app.retry_failed(&bot.id, button).unwrap());
    }
}
