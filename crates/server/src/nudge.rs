//! "Proaktiv" (ADR 40): the server looks for an occasion itself, without a model, and wakes the
//! primary Orbi with `[check-in]` only when there is one. The Orbi then decides whether a short
//! question or a reminder really helps, else it answers STILL.
//!
//! An occasion is one line with a key. The key holds the state it is about, so the same thing comes
//! once and again only after it changed (`nudges` in the database). Its run counts only when it ended
//! well or the Orbi said something: one that was cut off or failed comes again.
//!
//! Nobody asked for a check-in, so it only looks, asks and reminds, in every approval mode. The mark
//! sits in the database (`Db::in_nudge`): it goes along with a job for another Orbi, its answer and a
//! noted reminder, and it outlives a restart. Two positive lists decide what goes: `may` for the ways
//! to the server and `approvals::tool_only_looks` for the program's own tools.

use crate::ApiError;
use crate::db::{Bot, Db, DbResult, Message, Report, RoutinePatch, now};
use crate::mission::MissionStatus;
use crate::plugins::Service;
use crate::runner::App;
use axum::http::{Method, StatusCode};
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Timelike};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Server time in which the Orbi may write by itself: 08:00 to 20:59.
const AWAKE: std::ops::Range<u32> = 8..21;
/// The most runs a day, silent ones too, and the time between two of them.
const RUNS_A_DAY: i64 = 10;
/// Runs only for appointments have their own cap: they never use up the other one, and a full one
/// never silences an appointment.
const APPOINTMENTS_A_DAY: i64 = 4;
/// Messages of its own a day; after that only what has a time still comes.
const SAID_A_DAY: usize = 3;
/// Money put into something: the Orbi never follows that up by itself.
const INVESTING: &[&str] = &[
    "aktie",
    "etf",
    "depot",
    "geldanlage",
    "sparplan",
    "krypto",
    "crypto",
    "bitcoin",
    "invest",
    "wertpapier",
    "broker",
    "fonds",
    "trading",
];
/// An appointment with one of these words is something that runs out.
const RUNS_OUT: &[&str] = &[
    "frist",
    "abgabe",
    "fällig",
    "deadline",
    "läuft ab",
    "ablauf",
    "kündig",
    "anmeldeschluss",
    "einreichen",
    "due ",
];
const GAP: i64 = 45 * MINUTE;
/// Somebody wrote less than this ago: the user is in the middle of something.
const TALKING: i64 = 15 * MINUTE;
/// An appointment with a fixed time is said this long before it (the look comes every five
/// minutes). It does not wait for the gap: later it would be useless.
const AHEAD: std::ops::RangeInclusive<i64> = 1..=35;
/// While the user is writing only an appointment this close interrupts.
const PRESSING: i64 = 15;
/// A run that could not start for this long is about what was, not about now.
const STALE: i64 = HOUR;
/// How many occasions one run gets; the rest waits for the next one.
const MOST: usize = 6;
/// How often the server looks (it only reads its own database).
const EVERY: i64 = 5 * MINUTE;

mod apps;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS nudges (
  key TEXT PRIMARY KEY, message_id INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL,
  done INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS messages_cards ON messages(created_at) WHERE card IS NOT NULL AND role = 'bot';
";

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(SCHEMA)
}

/// The moment of a tick, with the day and the hour on the user's clock.
#[derive(Clone, Copy)]
struct Clock {
    ms: i64,
    day: NaiveDate,
    hour: u32,
    /// Minutes since midnight.
    minute: u32,
}

impl<Tz: TimeZone> From<&DateTime<Tz>> for Clock {
    fn from(at: &DateTime<Tz>) -> Self {
        Self {
            ms: at.timestamp_millis(),
            day: at.date_naive(),
            hour: at.hour(),
            minute: at.hour() * 60 + at.minute(),
        }
    }
}

impl Clock {
    /// Twice a day the connected apps may be looked at: in the morning and in the afternoon.
    fn look(&self) -> Option<String> {
        let part = match self.hour {
            8..=11 => 1,
            15..=18 => 2,
            _ => return None,
        };
        Some(format!("look:{}:{part}", self.day))
    }
}

/// Something the user may want to be reminded of or asked about.
#[derive(Debug, Clone, PartialEq)]
struct Occasion {
    /// What it is and the state it is in: the same key never starts a second run.
    key: String,
    text: String,
}

/// Whether "Proaktiv" is on. Default: on. What the user chose before ADR 40 still counts.
pub fn enabled(app: &App) -> bool {
    app.db.meta("checkin_enabled").as_deref() != Some("0")
}

/// The check-in a message belongs to: its own id, or for a turn that goes on with one the first.
pub fn of(msg: &crate::db::Message) -> Option<i64> {
    match msg.role.as_str() {
        "checkin" => Some(msg.id),
        "event" => msg.card.as_ref()?["nudge"].as_i64(),
        _ => None,
    }
}

/// The error code of everything a check-in may not do.
pub const REFUSED: &str = "nudge_only_reads";

/// What an Orbi may call in a check-in (paths behind `/api/orbi`): every way to look, and writing only
/// to the user's chat, to its own note, to another Orbi (whose turn is a check-in then, too) and to the
/// reminders (`only_reminds`). A new route is refused until it stands here. `check-tool` and
/// `plugins/run` look at the call itself.
pub fn may(method: &Method, path: &str) -> bool {
    if matches!(*method, Method::GET | Method::HEAD) {
        return true;
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    *method == Method::POST
        && matches!(
            parts[..],
            ["say" | "question" | "show" | "attachments" | "check-images"]
                | ["ask" | "routines" | "check-tool"]
                | ["task", "note"]
                | ["plugins", "run"]
                | ["brain", "search" | "read"]
        )
}

/// Whether this new routine only reminds: once, in the Orbi's own chat, when it may write. Every field
/// is named, so a new one does not compile until somebody decided about it.
pub fn only_reminds(new: &RoutinePatch) -> bool {
    let RoutinePatch {
        name,
        instruction,
        enabled: _,
        once_at,
        catch_up: _,
        report: _,
        nudge: _,
        outside: _,
        revoke_grants: _, // only takes a permission away
        cron,
        webhook_key,
        group_id,
        mail,
        own_model,
        check,
        next,
    } = new;
    let at = once_at
        .flatten()
        .and_then(|ms| Local.timestamp_millis_opt(ms).single());
    let about = [name, instruction].map(|text| text.as_deref().unwrap_or_default());
    !about.iter().any(|text| investing(text))
        && at.is_some_and(|at| AWAKE.contains(&at.hour()))
        && cron.as_ref().is_none_or(|cron| cron.is_empty())
        && !matches!(webhook_key, Some(Some(_)))
        && !matches!(group_id, Some(Some(_)))
        && !matches!(mail, Some(Some(_)))
        // Another model, a script that runs by itself and Orbis that go on with the result.
        && !matches!(own_model, Some(Some(_)))
        && !matches!(check, Some(Some(_)))
        && next.as_ref().is_none_or(|next| next.is_empty())
}

impl App {
    /// The Orbi's current turn is a check-in or was handed on by one. It may only look, ask and
    /// remind: no approval mode lets anything through then.
    pub fn nudging(&self, bot_id: &str) -> bool {
        self.current_turn(bot_id)
            .is_some_and(|id| self.db.in_nudge(id))
    }

    pub fn nudge_refusal(&self) -> ApiError {
        ApiError::coded(
            StatusCode::FORBIDDEN,
            REFUSED,
            format!(
                "Beim Nachhaken liest du nur. Biete {} an, was du tun würdest.",
                self.user().dat()
            ),
        )
    }

    /// Whether a waiting turn of a check-in no longer runs: it is old, "Proaktiv" was switched off, it
    /// is night, or the user wrote meanwhile. Asked right before the start: it may have waited over a
    /// shutdown or behind other work.
    pub(crate) fn nudge_is_over(&self, msg: &Message) -> bool {
        #[allow(unused_mut)]
        let mut clock = Clock::from(&Local::now());
        #[cfg(test)]
        {
            clock.hour = 12;
        }
        self.db.in_nudge(msg.id) && self.over_at(msg, &clock)
    }

    fn over_at(&self, msg: &Message, clock: &Clock) -> bool {
        let wake = msg.role == "checkin";
        let wrote = || self.db.last_message(&msg.bot_id, "user");
        !enabled(self)
            || clock.ms - msg.created_at > STALE
            || wake && wrote().is_some_and(|m| m.created_at >= msg.created_at)
            // The answer of another Orbi may come while the user is there and waits for it.
            || !AWAKE.contains(&clock.hour)
                && (wake || !self.db.talked_since(&msg.bot_id, clock.ms - TALKING))
    }

    /// Ends such a turn. Its occasions are not dealt with and come again when they still hold.
    pub(crate) fn end_nudge(self: &Arc<Self>, msg: &Message) {
        self.db
            .set_status(msg.id, "done")
            .report("end an old check-in");
        self.db
            // As a failed run a reminder is an occasion itself, so it is not lost.
            .finish_routine_run(msg.id, "error")
            .report("end an old reminder");
        if let Some(d) = self.db.delegation_for_message(msg.id) {
            self.fail_delegation(d.id, msg.id, "Das Nachhaken ist vorbei.");
        }
    }
}

/// From the scheduler, every 15 seconds.
pub fn tick(app: &Arc<App>, at: &DateTime<Local>) {
    static LAST: AtomicI64 = AtomicI64::new(0);
    static BUSY: AtomicBool = AtomicBool::new(false);
    let clock = Clock::from(at);
    if (0..EVERY).contains(&(clock.ms - LAST.load(Ordering::Relaxed)))
        || awake_and_free(app, &clock).is_none()
        || BUSY.swap(true, Ordering::AcqRel)
    {
        return;
    }
    LAST.store(clock.ms, Ordering::Relaxed);
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }
    let app = app.clone();
    // Off the scheduler: asking Composio which apps are connected may take a while.
    tokio::task::spawn_blocking(move || {
        let _free = Free;
        // The apps are only read when a run may start: what was read is then dealt with.
        let services = match may_write(&app, &clock) {
            Some(_) => services(&app, &clock),
            None => Vec::new(),
        };
        let looking = !services.is_empty();
        read_mac(&app, &clock);
        let seen = apps::read(&app, &clock, services);
        if looking && seen.rest.is_empty() {
            // The server read it all: the Orbi only wakes for an occasion, the next read is at
            // the next time of the look.
            settle_look(&app, &clock);
        }
        run_seen(&app, &clock, seen);
    });
}

/// The primary Orbi, when a run may start at all: the hours, and it is free.
fn awake_and_free(app: &App, clock: &Clock) -> Option<Bot> {
    if !enabled(app) || !AWAKE.contains(&clock.hour) {
        return None;
    }
    let bots = app.db.bots();
    let primary = bots.iter().find(|bot| bot.primary)?;
    let free = !app.is_busy(&primary.id) && !app.limited(&primary.id);
    free.then(|| primary.clone())
}

/// Like [`awake_and_free`], while the day's cap has room.
fn free_to_write(app: &App, clock: &Clock) -> Option<Bot> {
    let (runs, _) = app.db.nudge_runs(clock.day);
    awake_and_free(app, clock).filter(|_| runs < RUNS_A_DAY)
}

/// The primary Orbi, when it may write by itself now.
fn may_write(app: &App, clock: &Clock) -> Option<Bot> {
    let primary = free_to_write(app, clock)?;
    let (_, last) = app.db.nudge_runs(clock.day);
    // A clock that was set back does not hold it up for ever.
    let midnight = clock.ms - i64::from(clock.minute) * MINUTE;
    let calm = app.db.said_since(midnight) < SAID_A_DAY
        && !(0..GAP).contains(&(clock.ms - last))
        && !app.db.talked_since(&primary.id, clock.ms - TALKING);
    calm.then_some(primary)
}

/// The connected apps worth a look now. None outside the two times of the day, and once per time.
fn services(app: &App, clock: &Clock) -> Vec<Service> {
    /// Composio did not answer: not again for half an hour.
    static FAILED: AtomicI64 = AtomicI64::new(0);
    let Some(key) = clock.look().filter(|key| !app.db.nudged(key)) else {
        return Vec::new();
    };
    let Some(primary) = app.db.bots().into_iter().find(|bot| bot.primary) else {
        return Vec::new();
    };
    if (0..30 * MINUTE).contains(&(clock.ms - FAILED.load(Ordering::Relaxed))) {
        return Vec::new();
    }
    match app.services_to_look_at(&primary.id) {
        Ok(found) if found.is_empty() => {
            // Nothing is connected: that is known for this time of the day.
            app.db
                .nudge_settled(&key, clock.ms)
                .report("remember that no app is connected");
            found
        }
        Ok(found) => found,
        Err(error) => {
            FAILED.store(clock.ms, Ordering::Relaxed);
            warn!(
                "nudge",
                "Could not ask which apps are connected: {}", error.error
            );
            Vec::new()
        }
    }
}

/// Apple Calendar of the Mac, every two hours while the Orbi may write: it costs no model.
fn read_mac(app: &App, clock: &Clock) {
    // Off for the test servers: a made-up Mac there runs commands on the real one.
    if std::env::var_os("ORBITBOT_MAC_LOOK").is_some_and(|value| value == "0") {
        return;
    }
    let key = format!("mac-look:{}:{}", clock.day, clock.hour / 2);
    let Some(primary) = app.db.bots().into_iter().find(|bot| bot.primary) else {
        return;
    };
    if !app.db.nudged(&key) && apps::mac(app, clock, &primary.id) {
        app.db
            .nudge_settled(&key, clock.ms)
            .report("remember the look at the Mac");
    }
}

fn settle_look(app: &App, clock: &Clock) {
    if let Some(key) = clock.look() {
        app.db
            .nudge_settled(&key, clock.ms)
            .report("remember the look of the server");
    }
}

/// [`run_seen`] with nothing read by the server.
#[cfg(test)]
fn run(app: &Arc<App>, clock: &Clock, services: &[Service]) {
    let rest = services.to_vec();
    run_seen(
        app,
        clock,
        apps::Seen {
            found: Vec::new(),
            rest,
        },
    );
}

/// Wakes the primary Orbi when there is an occasion that no run had yet.
fn run_seen(app: &Arc<App>, clock: &Clock, seen: apps::Seen) {
    let services = &seen.rest;
    let Some(primary) = awake_and_free(app, clock) else {
        return;
    };
    if may_write(app, clock).is_none() {
        // Only what has a time and cannot wait.
        if app.db.nudge_appointments(clock.day) >= APPOINTMENTS_A_DAY || owes(app, &primary) {
            return;
        }
        let mut due = soon(app, &primary, clock);
        let writing = app.db.last_message(&primary.id, "user");
        if writing.is_some_and(|m| m.created_at >= clock.ms - TALKING) {
            let pressing = format!("soon:{}:", clock.day);
            due.retain(|occasion| {
                occasion
                    .key
                    .strip_prefix(&pressing)
                    .and_then(|rest| minutes(rest.get(..5)?))
                    .is_some_and(|start| start - i64::from(clock.minute) <= PRESSING)
            });
        }
        due.retain(|occasion| !app.db.nudged(&occasion.key) && !investing(&occasion.text));
        due.truncate(MOST);
        if !due.is_empty() {
            wake(app, &primary, clock, &due);
        }
        return;
    }
    let look = clock
        .look()
        .filter(|key| !services.is_empty() && !app.db.nudged(key));
    let mut found = seen.found;
    found.extend(occasions(app, &primary, clock, look.is_some()));
    // A shop may be called "Depot": orders and parcels are never money put into something.
    // Appointments have their cap here too, and never come between the parts of an answer.
    let no_soon = app.db.nudge_appointments(clock.day) >= APPOINTMENTS_A_DAY || owes(app, &primary);
    found.retain(|occasion| !(no_soon && occasion.key.starts_with("soon:")));
    found.retain(|occasion| {
        let goods = occasion.key.starts_with("order:") || occasion.key.starts_with("parcel:");
        !app.db.nudged(&occasion.key) && (goods || !investing(&occasion.text))
    });
    found.truncate(MOST);
    if let Some(key) = look {
        found.push(Occasion {
            key,
            text: look_text(app, clock, services),
        });
    }
    if found.is_empty() {
        return;
    }
    wake(app, &primary, clock, &found);
}

/// Another Orbi still works for an answer of this one.
fn owes(app: &App, primary: &Bot) -> bool {
    let open = app.db.open_delegations();
    open.iter().any(|d| d.from_bot == primary.id)
}

/// Queues the run for these occasions.
fn wake(app: &Arc<App>, primary: &Bot, clock: &Clock, found: &[Occasion]) {
    // The wakes of earlier days are done and silent: they are not kept.
    app.db
        .prune_checkins(now() - DAY)
        .report("prune old check-ins");
    app.db
        .prune_nudges(clock.ms - 90 * DAY)
        .report("prune old occasions");
    let mut text = wake_text(found, &app.db.nudge_texts(clock.ms - 3 * DAY));
    if app.db.nudge_texts(0).is_empty() {
        text.push_str("\n\nDas wäre deine erste Nachricht von selbst: Häng einmal einen kurzen Satz an, dass man das unter „Einstellungen → Allgemein → Proaktiv“ abstellen kann. Danach nie wieder.");
    }
    let keys: Vec<&str> = found.iter().map(|occasion| occasion.key.as_str()).collect();
    let queued = app.db.queue_nudge(&primary.id, &text, &keys, clock);
    if let Some(msg) = queued.report("queue a check-in") {
        app.enqueue(msg);
    }
}

fn wake_text(found: &[Occasion], said: &[String]) -> String {
    let mut text = String::from("Anlässe:");
    for occasion in found {
        text.push_str("\n- ");
        text.push_str(&occasion.text);
    }
    if !said.is_empty() {
        text.push_str(
            "\n\nDaran hast du in den letzten Tagen schon erinnert, das wiederholst du nicht:",
        );
        for line in said {
            text.push_str(&format!("\n- „{}“", clip(line, 200)));
        }
    }
    text
}

fn look_text(app: &App, clock: &Clock, services: &[Service]) -> String {
    let names = |kind: &str| {
        let of_kind: Vec<&str> = services
            .iter()
            .filter(|service| service.kind == kind)
            .map(|service| service.name.as_str())
            .collect();
        of_kind.join(", ")
    };
    let since = app
        .db
        .last_look()
        .filter(|at| clock.ms - at < 2 * DAY)
        .unwrap_or(clock.ms - DAY);
    let mut parts = Vec::new();
    for (kind, what) in [
        ("calendar", "Termine von jetzt bis morgen Abend"),
        ("mail", "neue Mails seit"),
        ("tasks", "Aufgaben, die heute oder morgen fällig sind"),
        ("chat", "unbeantwortete Nachrichten seit"),
    ] {
        let names = names(kind);
        if names.is_empty() {
            continue;
        }
        parts.push(if what.ends_with("seit") {
            format!("{what} {} ({names})", when(since))
        } else {
            format!("{what} ({names})")
        });
    }
    format!(
        "Verbundene Apps, jetzt einmal kurz und nur lesend mit `botctl plugin run`: {}. Es zählt nur, was eine Vorbereitung, eine Antwort oder eine Entscheidung braucht oder bald abläuft. Sieh auch auf Überschneidungen, Überfälliges und ältere Mails von Menschen, die noch auf eine Antwort warten. Hat ein Termin von heute eine Uhrzeit und braucht er etwas, merk dir eine Erinnerung davor vor.",
        parts.join("; ")
    )
}

/// The appointments of today that start in a moment.
fn soon(app: &App, primary: &Bot, clock: &Clock) -> Vec<Occasion> {
    let bots = app.db.bots();
    Finder {
        app,
        primary,
        bots: &bots,
        clock,
    }
    .soon()
}

/// Everything the server knows by itself, the most urgent first. `looks`: the calendar is read in the
/// same run, so an older calendar card says nothing new.
fn occasions(app: &App, primary: &Bot, clock: &Clock, looks: bool) -> Vec<Occasion> {
    let bots = app.db.bots();
    let find = Finder {
        app,
        primary,
        bots: &bots,
        clock,
    };
    let cards = find.open_cards();
    // An open approval is an occasion of its own as well (`Finder::approvals`).
    let approvals: Vec<String> = app
        .db
        .pending_approvals(None)
        .into_iter()
        .filter(|a| find.aged(a.created_at, 0, 7 * DAY))
        .map(|a| a.bot_id)
        .collect();
    let waiting: HashSet<&str> = cards
        .iter()
        .map(|card| card.bot.as_str())
        .chain(approvals.iter().map(String::as_str))
        .collect();
    let mut found = find.soon();
    found.extend(find.conflicts());
    found.extend(find.running_out());
    found.extend(find.approvals());
    found.extend(find.orders());
    found.extend(find.cards(&cards));
    found.extend(find.group_questions());
    found.extend(find.routines());
    found.extend(find.last_words());
    found.extend(find.missions(&waiting));
    found.extend(find.notes(&waiting));
    found.extend(find.limits_that_end());
    found.extend(find.mails());
    found.extend(find.results());
    if !looks {
        found.extend(find.tomorrow());
    }
    found
}

/// A question, a hand-off to the user or a draft that still waits in a chat.
struct OpenCard {
    id: i64,
    bot: String,
    kind: String,
    text: String,
    at: i64,
}

struct Finder<'a> {
    app: &'a App,
    primary: &'a Bot,
    bots: &'a [Bot],
    clock: &'a Clock,
}

impl Finder<'_> {
    /// Between `min` and `max` old.
    fn aged(&self, at: i64, min: i64, max: i64) -> bool {
        (min..=max).contains(&(self.clock.ms - at))
    }

    /// What the primary Orbi may know about the chat of `bot`: everything of its own, of another
    /// Orbi only that something waits there (like `GET /missions` and the approvals).
    fn own(&self, bot: &str) -> bool {
        bot == self.primary.id
    }

    fn name(&self, bot: &str) -> String {
        self.bots
            .iter()
            .find(|b| b.id == bot)
            .map_or_else(|| "einem Orbi".into(), |b| clip(&b.name, 40))
    }

    fn say(&self, bot: &str, own: String, other: &str) -> String {
        if self.own(bot) {
            own
        } else {
            format!("Im Chat von {}: {other}", self.name(bot))
        }
    }

    /// The Orbi works, waits for another one or is held up by something that ends by itself.
    fn moves(&self, bot: &str) -> bool {
        self.app.is_busy(bot)
            || self.app.limited(bot)
            || self
                .app
                .db
                .open_delegations()
                .iter()
                .any(|d| d.from_bot == bot)
    }

    fn open_cards(&self) -> Vec<OpenCard> {
        self.app
            .db
            .cards_since(self.clock.ms - 7 * DAY)
            .into_iter()
            .filter_map(|(id, bot, card, at)| {
                let kind = card["kind"].as_str()?;
                let open = match kind {
                    "draft" => card["status"] == "draft",
                    "question" | "handoff" => {
                        unanswered(&card) && !self.app.db.user_wrote_after(&bot, id)
                    }
                    _ => false,
                };
                // What a check-in itself asked is not asked for again.
                // Nor is the "how do we go on" card: it never reminds anyone.
                (open && card["nudge"].is_null() && card["next"] != true).then(|| OpenCard {
                    id,
                    kind: kind.to_string(),
                    text: ["question", "subject", "text"]
                        .iter()
                        .find_map(|key| card[*key].as_str().filter(|text| !text.is_empty()))
                        .map(|text| clip(text, 160))
                        .unwrap_or_default(),
                    bot,
                    at,
                })
            })
            .collect()
    }

    fn cards(&self, open: &[OpenCard]) -> Vec<Occasion> {
        let (nom, acc) = (self.app.user().nom(), self.app.user().acc());
        let mut found: Vec<Occasion> = Vec::new();
        let mut last: Option<&OpenCard> = None;
        for card in open {
            // The questions of one call are one occasion.
            let same = last.is_some_and(|before| {
                before.bot == card.bot && before.kind == card.kind && card.at - before.at < MINUTE
            });
            last = Some(card);
            if same || !self.aged(card.at, 4 * HOUR, 7 * DAY) {
                continue;
            }
            let since = when(card.at);
            let (own, other) = match card.kind.as_str() {
                "draft" => (
                    format!(
                        "Dein Entwurf von {since} ist noch nicht gesendet: „{}“",
                        card.text
                    ),
                    format!("Seit {since} wartet ein Entwurf darauf, dass {nom} ihn sendet."),
                ),
                "handoff" => (
                    format!(
                        "Seit {since} wartest du darauf, dass {nom} selbst etwas tut: „{}“",
                        card.text
                    ),
                    format!("Seit {since} wartet etwas darauf, dass {nom} es selbst tut."),
                ),
                _ => (
                    format!("Deine Frage von {since} ist noch offen: „{}“", card.text),
                    format!("Seit {since} wartet eine Frage auf {acc}."),
                ),
            };
            found.push(Occasion {
                key: format!("card:{}", card.id),
                text: self.say(&card.bot, own, &other),
            });
        }
        found
    }

    /// Questions in a group. The primary Orbi may not sit in it: it only hears that one waits there.
    fn group_questions(&self) -> Vec<Occasion> {
        let acc = self.app.user().acc();
        let cards = self.app.db.group_cards_since(self.clock.ms - 7 * DAY);
        let mut found: Vec<Occasion> = Vec::new();
        let mut last: Option<(String, i64)> = None;
        for (id, group, name, card, at) in cards {
            if card["kind"] != "question"
                || !card["nudge"].is_null()
                || !unanswered(&card)
                || !self.aged(at, 4 * HOUR, 7 * DAY)
            {
                continue;
            }
            let same = last.is_some_and(|(before, then)| before == group && at - then < MINUTE);
            last = Some((group, at));
            if !same {
                found.push(Occasion {
                    key: format!("group-card:{id}"),
                    text: format!(
                        "In der Gruppe „{}“ wartet seit {} eine Frage auf {acc}.",
                        clip(&name, 60),
                        when(at)
                    ),
                });
            }
        }
        found
    }

    fn approvals(&self) -> Vec<Occasion> {
        let acc = self.app.user().acc();
        let open = self.app.db.pending_approvals(None);
        open.iter()
            .filter(|a| self.aged(a.created_at, 3 * HOUR, 7 * DAY))
            .filter(|a| {
                let card = a.message_id.and_then(|id| self.app.db.message(id));
                card.is_none_or(|m| m.card.is_none_or(|card| card["nudge"].is_null()))
            })
            .map(|a| {
                let since = when(a.created_at);
                Occasion {
                    key: format!("approval:{}", a.id),
                    text: self.say(
                        &a.bot_id,
                        format!(
                            "Deine Freigabe-Karte von {since} ist noch nicht entschieden: „{}“",
                            clip(&a.text, 160)
                        ),
                        &format!("Seit {since} wartet eine Freigabe-Karte auf {acc}."),
                    ),
                }
            })
            .collect()
    }

    /// Orders and parcels: what is unclear, stuck, late or just arrived.
    fn orders(&self) -> Vec<Occasion> {
        let mut found = Vec::new();
        for order in self.app.db.orders_to_follow(self.clock) {
            let shop = clip(&order.shop, 60);
            let moved = when(order.at);
            let late = order
                .deliver_by
                .as_deref()
                .and_then(|by| NaiveDate::parse_from_str(by, "%Y-%m-%d").ok())
                .filter(|by| *by < self.clock.day);
            let by_carrier = order.actor == "dhl" && self.aged(order.at, 0, DAY);
            let old = |days: i64| self.aged(order.at, days * DAY, 14 * DAY);
            let state = match order.status.as_str() {
                "unknown" if !order.confirmed && self.aged(order.at, 12 * HOUR, 14 * DAY) => {
                    format!("Seit {moved} ist unklar, ob sie bezahlt wurde")
                }
                "problem" if by_carrier || self.aged(order.at, 12 * HOUR, 14 * DAY) => {
                    format!("Seit {moved} gibt es ein Problem damit")
                }
                "delivered" if by_carrier => "Der Versender meldet sie als zugestellt".into(),
                "out_for_delivery" if by_carrier && self.clock.ms - order.at < 8 * HOUR => {
                    "Sie kommt laut Versender heute".into()
                }
                "paid" | "shipped" | "out_for_delivery" if late.is_some() => {
                    let by = late.map(|day| day.format("%d.%m.").to_string());
                    format!(
                        "Sie sollte bis {} da sein, zugestellt ist sie nicht gemeldet",
                        by.unwrap_or_default()
                    )
                }
                "paid" if old(5) => format!("Seit {moved} bezahlt, ein Versand ist nicht bekannt"),
                "shipped" if old(6) => {
                    format!("Seit {moved} unterwegs, zugestellt ist sie nicht gemeldet")
                }
                "out_for_delivery" if old(1) => {
                    format!("Sollte am {moved} kommen, zugestellt ist sie nicht gemeldet")
                }
                _ => continue,
            };
            let mark = if late.is_some() { ":late" } else { "" };
            found.push(Occasion {
                key: format!("order:{}:{}{mark}", order.id, order.status),
                text: if self.own(&order.bot) {
                    format!("Bestellung bei „{shop}“: {state}.")
                } else {
                    format!("Eine Bestellung über {}: {state}.", self.name(&order.bot))
                },
            });
        }
        for (id, bot, carrier, status) in self.app.db.loose_parcels(self.clock.ms - 30 * DAY) {
            let state = match status.as_str() {
                "problem" => "Der Versender meldet ein Problem",
                "out_for_delivery" => "Es kommt laut Versender heute",
                _ => continue,
            };
            found.push(Occasion {
                key: format!("parcel:{id}:{status}"),
                text: if self.own(&bot) {
                    format!("Paket mit „{}“: {state}.", clip(&carrier, 30))
                } else {
                    format!("Ein Paket über {}: {state}.", self.name(&bot))
                },
            });
        }
        found
    }

    /// The turn is only the look of a check script: no model ran.
    fn is_look(&self, message_id: Option<i64>) -> bool {
        message_id
            .and_then(|id| self.app.db.message(id))
            .is_some_and(|msg| crate::routine::check::is_look(&msg))
    }

    /// Routines whose newest runs failed, once per series: until a run worked again.
    fn routines(&self) -> Vec<Occasion> {
        let mut found = Vec::new();
        for routine in self.app.db.routines(None) {
            if !routine.enabled && routine.once_at.is_none() {
                continue;
            }
            let runs = self.app.db.routine_runs(&routine.id);
            let ended: Vec<_> = runs
                .iter()
                .filter(|run| matches!(run.status.as_str(), "done" | "quiet" | "error" | "stopped"))
                // A script that fails is told by its own line in the chat, not once more here.
                .filter(|run| run.status != "error" || !self.is_look(run.message_id))
                .collect();
            let failed = ended.iter().take_while(|run| run.status == "error").count();
            let Some(newest) = ended.first().filter(|_| failed > 0) else {
                continue;
            };
            let seen = newest
                .message_id
                .is_some_and(|id| self.app.db.user_wrote_after(&routine.bot_id, id));
            // One that runs every few minutes always has a fresh failure: the first one counts. Only the
            // last 20 runs are kept, so a series that long has no known beginning.
            let kept = 20;
            let began = ended[failed - 1].at;
            if seen
                || !self.aged(newest.at, 0, 2 * DAY)
                || failed < kept && self.clock.ms - began < HOUR
            {
                continue;
            }
            // The last run before the series: it stays the same while the series grows.
            let before = ended.get(failed).map_or(0, |run| run.id);
            let times = match failed {
                1 => String::new(),
                _ if failed < kept => format!(", {failed} Mal nacheinander"),
                _ => format!(", mindestens {kept} Mal nacheinander"),
            };
            found.push(Occasion {
                key: format!("routine:{}:{before}", routine.id),
                text: format!(
                    "Die Routine „{}“ ist zuletzt am {} mit einem Fehler abgebrochen{times}.",
                    clip(&routine.name, 80),
                    when(newest.at)
                ),
            });
        }
        found
    }

    /// The last bubble of a chat is a question nobody answered, or the error a turn ended with.
    fn last_words(&self) -> Vec<Occasion> {
        let acc = self.app.user().acc();
        let mut found = Vec::new();
        for bot in self.bots {
            let Some(last) = self.app.db.last_message(&bot.id, "bot,user") else {
                continue;
            };
            if last.role != "bot" || self.app.db.last_message(&bot.id, "user").is_none() {
                continue;
            }
            let since = when(last.created_at);
            if last.error {
                let fix = last.card.as_ref().map_or(&Value::Null, |card| &card["fix"]);
                // A login or a model that is missing stops the check-in as well.
                if matches!(fix.as_str(), None | Some("retry"))
                    && self.aged(last.created_at, HOUR, 2 * DAY)
                    && self.app.db.failed_for_user(last.card.as_ref())
                {
                    found.push(Occasion {
                        key: format!("error:{}", last.id),
                        text: self.say(
                            &bot.id,
                            format!("Deine letzte Arbeit für {acc} brach am {since} mit einem Fehler ab, seitdem ist nichts passiert."),
                            &format!("Die letzte Arbeit brach am {since} mit einem Fehler ab."),
                        ),
                    });
                }
                continue;
            }
            let from_nudge = last
                .request_id
                .is_some_and(|id| self.app.db.is_nudge_run(id));
            if last.card.is_none()
                && !from_nudge
                // Of another Orbi only a card is surely a question: the primary cannot read the words.
                && self.own(&bot.id)
                && ends_with_question(&last.text)
                && !only_polite(&last.text)
                && self.aged(last.created_at, 6 * HOUR, 3 * DAY)
            {
                found.push(Occasion {
                    key: format!("asked:{}", last.id),
                    text: format!("Auf deine letzte Nachricht von {since} kam keine Antwort, sie endet mit: „{}“", clip_end(&last.text, 200)),
                });
            }
        }
        found
    }

    /// Jobs with a plan on which nothing moved for hours. `waiting`: Orbis whose open card is its own
    /// occasion.
    fn missions(&self, waiting: &HashSet<&str>) -> Vec<Occasion> {
        let on_user = format!("wartet auf {}", self.app.user().acc());
        let mut found = Vec::new();
        for mission in self.app.db.open_missions() {
            // A plain ask is bookkeeping, never a job the user knows of (ADR 22).
            if mission.revision < 1 {
                continue;
            }
            let (min, why) = match mission.status {
                MissionStatus::Planning | MissionStatus::Running | MissionStatus::Verifying => {
                    (6 * HOUR, "steht still")
                }
                MissionStatus::WaitingUser => (6 * HOUR, on_user.as_str()),
                MissionStatus::WaitingMac => {
                    (12 * HOUR, "wartet darauf, dass der Mac erreichbar ist")
                }
                // Goes on by itself, or is over.
                _ => continue,
            };
            if !self.aged(mission.updated_at, min, 14 * DAY)
                || waiting.contains(mission.owner.as_str())
                || self.moves(&mission.owner)
            {
                continue;
            }
            let (total, closed) = self.app.db.mission(mission.id).map_or((0, 0), |m| {
                let closed = m.active_steps().filter(|step| step.status.is_closed());
                (m.active_steps().count(), closed.count())
            });
            let since = when(mission.updated_at);
            found.push(Occasion {
                key: format!("mission:{}:{}:{closed}", mission.id, mission.status.as_str()),
                text: self.say(
                    &mission.owner,
                    format!(
                        "Dein Auftrag „{}“ {why}, zuletzt bewegt {since}, {closed} von {} Schritten erledigt.",
                        clip(&mission.title, 100),
                        total
                    ),
                    &format!("Ein Auftrag {why}, zuletzt bewegt {since}."),
                ),
            });
        }
        found
    }

    /// Work an Orbi wrote down as begun and never finished, without a plan of its own.
    fn notes(&self, waiting: &HashSet<&str>) -> Vec<Occasion> {
        let planned: HashSet<String> = self
            .app
            .db
            .open_missions()
            .into_iter()
            .filter(|mission| mission.revision >= 1)
            .map(|mission| mission.owner)
            .collect();
        let mut found = Vec::new();
        for bot in self.bots {
            let Some(note) = self.app.db.task_note(&bot.id) else {
                continue;
            };
            let wrote = self.app.db.last_message(&bot.id, "user");
            if note.next.trim().is_empty()
                || !self.aged(note.updated_at, 6 * HOUR, 7 * DAY)
                || wrote.is_some_and(|m| m.created_at > note.updated_at)
                || planned.contains(&bot.id)
                || waiting.contains(bot.id.as_str())
                || self.moves(&bot.id)
                // The user stopped it: that is an answer.
                || self.app.was_stopped(&bot.id)
            {
                continue;
            }
            let since = when(note.updated_at);
            found.push(Occasion {
                key: format!("note:{}:{}", bot.id, note.updated_at),
                text: self.say(
                    &bot.id,
                    format!(
                        "Seit {since} angefangen und nicht fertig: „{}“, nächster Schritt „{}“.",
                        clip(&note.goal, 160),
                        clip(&note.next, 160)
                    ),
                    &format!("Eine Arbeit ist seit {since} angefangen und nicht fertig."),
                ),
            });
        }
        found
    }

    /// Purchase limits of routines that run out within three days.
    fn limits_that_end(&self) -> Vec<Occasion> {
        let ending = self
            .app
            .db
            .grants_ending(self.clock.ms, self.clock.ms + 3 * DAY);
        ending
            .into_iter()
            .map(|(id, routine, at)| Occasion {
                key: format!("grant:{id}"),
                text: format!(
                    "Die Kauf-Erlaubnis der Routine „{}“ endet am {}. Danach kauft sie nichts mehr.",
                    clip(&routine, 80),
                    when(at)
                ),
            })
            .collect()
    }

    /// Mails the server fetched for a mail routine that never ran for them (too many at once, or the
    /// server was off).
    fn mails(&self) -> Vec<Occasion> {
        let dropped = self
            .app
            .db
            .mails_left_out(self.clock.ms - DAY, self.clock.ms - 30 * MINUTE);
        dropped
            .into_iter()
            .map(|mail| Occasion {
                key: format!("mails:{}:{}", mail.trigger, mail.newest),
                text: self.say(
                    &mail.bot,
                    format!(
                        "{} neue Mails hat die Routine „{}“ nicht bearbeitet, weil es zu viele auf einmal waren oder der Server aus war. Die neueste ist von „{}“, Betreff „{}“.",
                        mail.count,
                        clip(&mail.routine, 80),
                        clip(&mail.from, 80),
                        clip(&mail.subject, 120)
                    ),
                    &format!("Die Routine „{}“ hat neue Mails nicht bearbeitet.", clip(&mail.routine, 80)),
                ),
            })
            .collect()
    }

    /// The entries of `day` in the newest calendar card of the primary Orbi that names it, or in
    /// what the server read later, with when that was.
    fn calendar(&self, day: NaiveDate) -> Option<(Vec<Event>, i64)> {
        let date = day.format("%Y-%m-%d").to_string();
        let of_day = |items: Vec<&Value>| -> Vec<Event> {
            items
                .into_iter()
                .filter(|item| item["date"] == date.as_str())
                .map(|item| Event {
                    from: clip(item["from"].as_str().unwrap_or("ganztägig"), 12),
                    to: item["to"].as_str().and_then(minutes),
                    title: clip(item["title"].as_str().unwrap_or_default(), 80),
                    repeats: item["repeats"] == true,
                })
                .take(16)
                .collect()
        };
        // What the server read itself: Google and the Mac, each at most a day old.
        let (read, read_at) = self.read(&[apps::EVENTS_KEY, apps::MAC_EVENTS_KEY]);
        let cards = self.app.db.cards_since(self.clock.ms - 14 * DAY);
        let own = cards.iter().rev().filter(|(_, bot, _, _)| self.own(bot));
        for (_, _, card, at) in own {
            if *at < read_at {
                break;
            }
            let items = of_day(
                crate::cards::blocks_of(Some(card))
                    .into_iter()
                    .filter(|block| block["type"] == "calendar")
                    .flat_map(|block| block["items"].as_array().into_iter().flatten())
                    .collect(),
            );
            if !items.is_empty() {
                return Some((items, *at));
            }
        }
        let mut items = of_day(read.iter().collect());
        // The same appointment in both calendars is one.
        let mut seen = HashSet::new();
        items.retain(|e| seen.insert((e.from.clone(), e.title.trim().to_lowercase())));
        (!items.is_empty()).then_some((items, read_at))
    }

    /// The fresh items the server kept under `keys`, and when the newest was read.
    fn read(&self, keys: &[&str]) -> (Vec<Value>, i64) {
        let mut items = Vec::new();
        let mut newest = i64::MIN;
        for key in keys {
            let saved: Value = self
                .app
                .db
                .meta(key)
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default();
            let Some(at) = saved["at"].as_i64().filter(|at| self.aged(*at, 0, DAY)) else {
                continue;
            };
            newest = newest.max(at);
            items.extend(saved["items"].as_array().into_iter().flatten().cloned());
        }
        (items, newest)
    }

    /// Two appointments of today or tomorrow that overlap.
    fn conflicts(&self) -> Vec<Occasion> {
        let mut found = Vec::new();
        for (day, name) in [
            (Some(self.clock.day), "Heute"),
            (self.clock.day.succ_opt(), "Morgen"),
        ] {
            let Some(day) = day else { continue };
            let Some((items, _)) = self.calendar(day) else {
                continue;
            };
            let spans: Vec<(i64, i64, &Event)> = items
                .iter()
                .filter_map(|e| Some((minutes(&e.from)?, e.to?, e)))
                .collect();
            for (at, (from, to, one)) in spans.iter().enumerate() {
                for (other_from, other_to, other) in &spans[at + 1..] {
                    // Two weekly ones overlap every week: the user knows.
                    let known = one.repeats && other.repeats;
                    let over =
                        day == self.clock.day && *to.min(other_to) <= i64::from(self.clock.minute);
                    if from >= other_to
                        || other_from >= to
                        || one.title == other.title
                        || over
                        || known
                    {
                        continue;
                    }
                    found.push(Occasion {
                        key: format!("conflict:{day}:{}|{}", one.title, other.title),
                        text: format!(
                            "{name} überschneiden sich zwei Termine: „{}“ ab {} und „{}“ ab {}.",
                            one.title, one.from, other.title, other.from
                        ),
                    });
                }
            }
        }
        found
    }

    /// An appointment of tomorrow that says something runs out.
    fn running_out(&self) -> Vec<Occasion> {
        let Some(day) = self.clock.day.succ_opt() else {
            return Vec::new();
        };
        let date = day.format("%Y-%m-%d").to_string();
        let (due, _) = self.read(&[apps::MAC_DUE_KEY]);
        let reminders = due
            .iter()
            .filter(|item| item["date"] == date.as_str())
            .map(|item| Event {
                from: clip(item["from"].as_str().unwrap_or("ganztägig"), 12),
                to: None,
                title: clip(item["title"].as_str().unwrap_or_default(), 80),
                repeats: false,
            });
        let mut said = HashSet::new();
        self.calendar(day)
            .map(|(items, _)| items)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| {
                let title = e.title.to_lowercase();
                RUNS_OUT.iter().any(|word| title.contains(word))
            })
            // Every reminder with a due date runs out, whatever it says.
            .chain(reminders)
            .filter(|e| said.insert(e.title.to_lowercase()))
            .map(|e| Occasion {
                key: format!("due:{day}:{}", e.title),
                text: format!(
                    "Morgen läuft laut Kalender oder Erinnerungen etwas ab: „{}“ ({}).",
                    e.title, e.from
                ),
            })
            .collect()
    }

    /// A job that was finished a day or more ago and that nobody has answered.
    fn results(&self) -> Vec<Occasion> {
        self.app
            .db
            .results_unanswered(self.clock.ms - 3 * DAY, self.clock.ms - 20 * HOUR)
            .into_iter()
            .map(|(id, bot, title)| Occasion {
                key: format!("result:{id}"),
                text: self.say(
                    &bot,
                    format!(
                        "Dein Auftrag „{}“ ist fertig, seitdem kam nichts dazu. Nachfassen lohnt nur mit einem konkreten nächsten Schritt.",
                        clip(&title, 100)
                    ),
                    "Ein Auftrag ist fertig, seitdem kam nichts dazu.",
                ),
            })
            .collect()
    }

    /// A one-time routine for this appointment (its words, up to an hour before it): the Orbi
    /// wakes through that one, so it is not said twice.
    fn has_reminder(&self, start: i64, title: &str) -> bool {
        let title = title.to_lowercase();
        let parts = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(String::from)
                .collect()
        };
        let all = parts(&title);
        let words: Vec<&String> = all.iter().filter(|w| w.chars().count() > 3).collect();
        self.app.db.routines(None).iter().any(|r| {
            let text = format!("{} {}", r.name, r.instruction).to_lowercase();
            r.once_at
                .is_some_and(|at| (start - HOUR..=start).contains(&at))
                && if words.is_empty() {
                    // "OP": as whole words, or it would be found inside "Kopie".
                    let text = parts(&text);
                    all.is_empty() || text.windows(all.len()).any(|w| w == all.as_slice())
                } else {
                    words.iter().any(|w| text.contains(w.as_str()))
                }
        })
    }

    /// An appointment that starts in about half an hour.
    fn soon(&self) -> Vec<Occasion> {
        let Some((items, at)) = self.calendar(self.clock.day) else {
            return Vec::new();
        };
        items
            .into_iter()
            // The weekly lesson is no news half an hour before.
            .filter(|e| !e.repeats)
            .filter_map(|Event { from, title, .. }| {
                let start = minutes(&from)?;
                let away = start - i64::from(self.clock.minute);
                (AHEAD.contains(&away)
                    && !self.has_reminder(self.clock.ms + away * MINUTE, &title))
                    .then(|| Occasion {
                        key: format!("soon:{}:{from}:{title}", self.clock.day),
                        text: format!(
                            "Gleich, um {from} Uhr: „{title}“ (laut deinem Kalender, Stand {}). Sag, was man dafür jetzt braucht.",
                            when(at)
                        ),
                    })
            })
            .collect()
    }

    /// The afternoon before: what the newest calendar card with that day says about tomorrow.
    fn tomorrow(&self) -> Vec<Occasion> {
        let Some(day) = self.clock.day.succ_opt().filter(|_| self.clock.hour >= 16) else {
            return Vec::new();
        };
        let Some((items, at)) = self.calendar(day) else {
            return Vec::new();
        };
        // A day with only what repeats needs no word the afternoon before.
        if items.iter().all(|e| e.repeats) {
            return Vec::new();
        }
        let items: Vec<String> = items
            .into_iter()
            .map(|Event { from, title, .. }| format!("{from} „{title}“"))
            .collect();
        let date = day.format("%Y-%m-%d");
        vec![Occasion {
            key: format!("tomorrow:{date}:{}", items.join("|")),
            text: format!(
                "Morgen ({:02}.{:02}.) laut deinem Kalender, Stand {}: {}. Das kann sich geändert haben.",
                day.day(),
                day.month(),
                when(at),
                items.join(", ")
            ),
        }]
    }
}

/// An appointment as the occasions need it. `from` is "HH:MM" or "ganztägig".
struct Event {
    from: String,
    to: Option<i64>,
    title: String,
    /// Weekly lessons and the like.
    repeats: bool,
}

/// "14:05" as minutes since midnight.
fn minutes(time: &str) -> Option<i64> {
    let (hour, minute) = time.split_once(':')?;
    Some(hour.parse::<i64>().ok()? * 60 + minute.parse::<i64>().ok()?)
}

/// Whether a text is about money put into something.
fn investing(text: &str) -> bool {
    // By the start of a word: "Depotauszug" counts, "Gestochen" and "Netflix" do not.
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| INVESTING.iter().any(|part| word.starts_with(part)))
}

/// "23.12., 14:05" in server time.
fn when(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|at| at.format("%d.%m., %H:%M").to_string())
        .unwrap_or_default()
}

/// One line of foreign text that cannot leave its quotes: no line breaks, quotes or tags.
fn clip(text: &str, most: usize) -> String {
    let plain = plain(text);
    if plain.chars().count() <= most {
        return plain;
    }
    let short: String = plain.chars().take(most).collect();
    format!("{} …", short.trim_end())
}

/// The end of a text, where its question stands.
fn clip_end(text: &str, most: usize) -> String {
    let plain = plain(text);
    let skip = plain.chars().count().saturating_sub(most);
    let end: String = plain.chars().skip(skip).collect();
    if skip == 0 {
        end
    } else {
        format!("… {}", end.trim_start())
    }
}

fn plain(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control() || "„“”\"<>`".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

/// Whether the text ends with a question; an emoji or a bracket may follow the mark.
fn ends_with_question(text: &str) -> bool {
    let mut end = text.trim_end().chars().rev();
    end.find(|c| c.is_alphanumeric() || ".!:?".contains(*c)) == Some('?')
}

/// Whether the closing question of a text is only a phrase ("Kann ich sonst noch helfen?"): it holds a
/// word like "noch" and otherwise only words that name nothing.
fn only_polite(text: &str) -> bool {
    const SIGNS: &[&str] = &[
        "noch",
        "sonst",
        "weiterhelfen",
        "behilflich",
        "tag",
        "geht",
        "else",
        "other",
        "more",
        "further",
        "day",
    ];
    const FILLERS: &[&str] = &[
        "kann",
        "ich",
        "dir",
        "ihnen",
        "euch",
        "dich",
        "bei",
        "für",
        "was",
        "etwas",
        "irgendetwas",
        "irgendwas",
        "anderes",
        "anderem",
        "helfen",
        "tun",
        "machen",
        "soll",
        "brauchst",
        "du",
        "sie",
        "ihr",
        "hast",
        "haben",
        "eine",
        "frage",
        "fragen",
        "weitere",
        "gibt",
        "gern",
        "gerne",
        "na",
        "und",
        "oder",
        "wie",
        "war",
        "dein",
        "heute",
        "there",
        "is",
        "anything",
        "something",
        "i",
        "can",
        "could",
        "may",
        "shall",
        "should",
        "help",
        "with",
        "you",
        "need",
        "do",
        "for",
        "any",
        "a",
        "question",
        "questions",
        "let",
        "me",
        "know",
        "how",
        "your",
        "today",
        "have",
        "or",
        "are",
        "want",
        "to",
    ];
    let end = text.trim_end();
    let end = end.rfind('?').map_or(end, |at| &end[..at]);
    let from = end.rfind(|c: char| !(c.is_alphanumeric() || " ,'’-".contains(c)));
    let sentence = from.map_or(end, |at| &end[at..]).to_lowercase();
    // "gibt es" and "geht es" name nothing, "ich es" does.
    let sentence = sentence
        .replace("gibt es", "gibt")
        .replace("geht es", "geht");
    let words: Vec<&str> = sentence
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.iter().any(|word| SIGNS.contains(word))
        && words
            .iter()
            .all(|word| SIGNS.contains(word) || FILLERS.contains(word))
}

/// Whether nobody answered or closed this question card yet.
fn unanswered(card: &Value) -> bool {
    ["picked", "answer", "skipped", "confirmed", "answeredBy"]
        .iter()
        .all(|key| card[*key].is_null())
}

/// An order the user may have to hear about.
struct FollowOrder {
    id: String,
    bot: String,
    shop: String,
    status: String,
    deliver_by: Option<String>,
    confirmed: bool,
    /// When it last moved, and who moved it.
    at: i64,
    actor: String,
}

struct LeftOut {
    trigger: i64,
    /// The newest of these mails.
    newest: i64,
    bot: String,
    routine: String,
    count: i64,
    from: String,
    subject: String,
}

impl Db {
    /// Whether the turn `id` belongs to a check-in: the wake itself, what goes on with it, another
    /// Orbi's work for it and the answer, or a reminder noted in one. Never the user's own words.
    ///
    /// A turn the server starts by itself names the one it goes on with in its card, and has the
    /// rights of that one: whoever queues such a turn has nothing to pass on.
    pub fn in_nudge(&self, id: i64) -> bool {
        // What cannot be read is held back, not let through.
        Self::nudge_turn(&self.conn(), id).unwrap_or(true)
    }

    pub(crate) fn nudge_turn(c: &Connection, id: i64) -> rusqlite::Result<bool> {
        // A link that leads nowhere led to a wake: only those are deleted (`prune_checkins`;
        // `prune_looks` keeps what a card names). The
        // columns of a message stay when its delegation or run moves on to the next turn.
        c.prepare_cached(
            "WITH RECURSIVE turns(id) AS (
               SELECT ?1 UNION
               SELECT link.value FROM turns JOIN messages m ON m.id = turns.id
                 JOIN json_each(json_array(json_extract(m.card, '$.continues'), json_extract(m.card, '$.macOrder'))) link
               WHERE m.role NOT IN ('user', 'bot') AND link.type = 'integer')
             SELECT EXISTS (SELECT 1 FROM turns LEFT JOIN messages m ON m.id = turns.id
               WHERE m.id IS NULL AND turns.id != ?1
                 OR m.role = 'checkin'
                 OR m.role NOT IN ('user', 'bot') AND (
                   json_extract(m.card, '$.nudge') IS NOT NULL
                   OR EXISTS (SELECT 1 FROM delegations d WHERE d.nudge = 1
                              AND (d.id = m.delegation_id OR m.id IN (d.message_id, d.reply_message_id)))
                   OR EXISTS (SELECT 1 FROM routines r WHERE r.nudge = 1
                              AND (r.id = m.routine_id OR r.id IN (SELECT routine_id FROM routine_runs WHERE message_id = m.id)))))",
        )?
        .query_row([id], |r| r.get(0))
    }

    /// How many check-ins were queued on this day, and when the last one was (ms).
    fn nudge_appointments(&self, day: NaiveDate) -> i64 {
        let saved: Value = self
            .meta("nudge_day")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let today = saved["day"] == day.to_string().as_str();
        saved["soon"].as_i64().filter(|_| today).unwrap_or(0)
    }

    fn nudge_runs(&self, day: NaiveDate) -> (i64, i64) {
        let saved: Value = self
            .meta("nudge_day")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let today = saved["day"] == day.to_string().as_str();
        (
            saved["runs"].as_i64().filter(|_| today).unwrap_or(0),
            saved["last"].as_i64().unwrap_or(0),
        )
    }

    /// Whether this occasion had its run: it ended well, still goes on, or the Orbi spoke in it.
    fn nudged(&self, key: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT done = 1
                   OR EXISTS (SELECT 1 FROM messages m WHERE m.id = n.message_id AND m.status IN ('queued', 'running'))
                   OR EXISTS (SELECT 1 FROM messages m WHERE m.id > n.message_id AND m.request_id = n.message_id AND m.role = 'bot')
                 FROM nudges n WHERE key = ?",
                [key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    /// Notes an occasion without a run.
    fn nudge_settled(&self, key: &str, at: i64) -> DbResult<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO nudges (key, message_id, at, done) VALUES (?, 0, ?, 1)",
            params![key, at],
        )?;
        Ok(())
    }

    /// The wake with its occasions and the count of the day, in one write.
    fn queue_nudge(
        &self,
        bot: &str,
        text: &str,
        keys: &[&str],
        clock: &Clock,
    ) -> DbResult<crate::db::Message> {
        let (runs, _) = self.nudge_runs(clock.day);
        let soon = self.nudge_appointments(clock.day);
        let only_appointments = i64::from(keys.iter().all(|key| key.starts_with("soon:")));
        let id = {
            let mut c = self.conn();
            let tx = c.transaction()?;
            let id = Self::next_message_id(&tx)?;
            tx.execute(
                "INSERT INTO messages (id, bot_id, role, text, status, created_at) VALUES (?, ?, 'checkin', ?, 'queued', ?)",
                params![id, bot, text, now()],
            )?;
            for key in keys {
                tx.execute(
                    "INSERT OR REPLACE INTO nudges (key, message_id, at, done) VALUES (?, ?, ?, 0)",
                    params![key, id, clock.ms],
                )?;
            }
            let day = json!({"day": clock.day.to_string(), "runs": runs + 1 - only_appointments,
                             "soon": soon + only_appointments, "last": clock.ms});
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('nudge_day', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
                [day.to_string()],
            )?;
            tx.commit()?;
            id
        };
        crate::db::found(self.message(id))
    }

    /// The check-in ended well: its occasions are dealt with.
    pub fn nudge_done(&self, message_id: i64) -> DbResult<()> {
        self.conn().execute(
            "UPDATE nudges SET done = 1 WHERE message_id = ?",
            [message_id],
        )?;
        Ok(())
    }

    fn prune_nudges(&self, before: i64) -> DbResult<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM nudges WHERE at < ?", [before])?)
    }

    pub(crate) fn is_nudge_run(&self, message_id: i64) -> bool {
        self.conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM nudges WHERE message_id = ?)",
                [message_id],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    /// Jobs finished between `from` and `to` after which the user wrote nothing in their chat.
    fn results_unanswered(&self, from: i64, to: i64) -> Vec<(i64, String, String)> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT x.id, x.owner_bot, x.title FROM missions x
                 WHERE x.status = 'done' AND x.chat_kind = 'direct' AND x.finished_at BETWEEN ? AND ?
                   AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.bot_id = x.chat_id
                     AND m.role = 'user' AND m.created_at >= x.finished_at)
                 ORDER BY x.finished_at DESC LIMIT 2",
            )?
            .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// How many check-ins since `since` said something that was more than an appointment.
    fn said_since(&self, since: i64) -> usize {
        self.conn()
            .query_row(
                "SELECT COUNT(DISTINCT n.message_id) FROM nudges n
                 WHERE n.at >= ? AND n.message_id > 0 AND n.key NOT LIKE 'soon:%'
                   AND EXISTS (SELECT 1 FROM messages m WHERE m.request_id = n.message_id
                     AND m.id > n.message_id AND m.role = 'bot' AND m.text != '')",
                [since],
                |r| r.get::<_, i64>(0),
            )
            .map_or(0, |count| count as usize)
    }

    /// What the check-ins since `since` said to the user.
    fn nudge_texts(&self, since: i64) -> Vec<String> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<String>> {
            c.prepare(
                "SELECT m.text FROM (SELECT DISTINCT message_id AS id FROM nudges WHERE at >= ? AND message_id > 0) n
                 JOIN messages m ON m.request_id = n.id AND m.id > n.id AND m.role = 'bot' AND m.text != ''
                 ORDER BY m.id DESC LIMIT 5",
            )?
            .query_map([since], |r| r.get(0))?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// When the connected apps were last looked at.
    fn last_look(&self) -> Option<i64> {
        self.conn()
            .query_row(
                "SELECT MAX(at) FROM nudges WHERE key LIKE 'look:%' AND message_id > 0 AND done = 1",
                [],
                |r| r.get(0),
            )
            .ok()
            .flatten()
    }

    /// Whether the user wrote in any chat, or the primary Orbi to them, since `since`.
    fn talked_since(&self, primary: &str, since: i64) -> bool {
        let last = |sql: &str, id: &str| -> bool {
            self.conn()
                .query_row(sql, [id], |r| r.get::<_, i64>(0))
                .is_ok_and(|at| at >= since)
        };
        self.bots().iter().any(|bot| {
            last("SELECT created_at FROM messages WHERE bot_id = ? AND role = 'user' ORDER BY id DESC LIMIT 1", &bot.id)
        }) || last("SELECT created_at FROM messages WHERE bot_id = ? AND role = 'bot' ORDER BY id DESC LIMIT 1", primary)
            || self.groups().iter().any(|group| {
                last("SELECT created_at FROM group_messages WHERE group_id = ? AND sender IS NULL AND routine IS NULL ORDER BY id DESC LIMIT 1", &group.id)
            })
    }

    /// Whether the turn an error line belongs to was one of the user.
    fn failed_for_user(&self, card: Option<&Value>) -> bool {
        card.and_then(|card| card["turn"].as_i64())
            .and_then(|turn| self.message(turn))
            .is_some_and(|turn| turn.role == "user")
    }

    /// Every card since `since`, oldest first: message, chat, card, time.
    fn cards_since(&self, since: i64) -> Vec<(i64, String, Value, i64)> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT id, bot_id, card, created_at FROM messages
                 WHERE card IS NOT NULL AND role = 'bot' AND created_at >= ? ORDER BY created_at, id",
            )?
            .query_map([since], |r| {
                let card: String = r.get(2)?;
                let card = serde_json::from_str(&card).unwrap_or_default();
                Ok((r.get(0)?, r.get(1)?, card, r.get(3)?))
            })?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// The question cards in groups since `since` after which the user wrote nothing there, oldest
    /// first: message, group, its name, card, time.
    fn group_cards_since(&self, since: i64) -> Vec<(i64, String, String, Value, i64)> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT m.id, g.id, g.name, m.card, m.created_at FROM group_messages m JOIN groups g ON g.id = m.group_id
                 WHERE m.card IS NOT NULL AND m.sender IS NOT NULL AND m.created_at >= ?
                   AND NOT EXISTS (SELECT 1 FROM group_messages later WHERE later.group_id = m.group_id
                     AND later.id > m.id AND later.sender IS NULL AND later.routine IS NULL)
                 ORDER BY m.id",
            )?
            .query_map([since], |r| {
                let card: String = r.get(3)?;
                let card = serde_json::from_str(&card).unwrap_or_default();
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, card, r.get(4)?))
            })?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// Orders that moved in the last two weeks or whose promised day passed in them, with their last
    /// move.
    fn orders_to_follow(&self, clock: &Clock) -> Vec<FollowOrder> {
        let since = clock.ms - 14 * DAY;
        let from = clock.day - chrono::Days::new(14);
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT o.id, o.bot_id, o.shop_name, o.status, o.deliver_by, o.confirmed_by_user, e.at, e.actor
                 FROM orders o JOIN order_events e ON e.id = (SELECT MAX(id) FROM order_events WHERE order_id = o.id)
                 WHERE o.status IN ('unknown', 'problem', 'paid', 'shipped', 'out_for_delivery', 'delivered')
                   AND (e.at >= ?1 OR o.deliver_by >= ?2 AND o.deliver_by < ?3) ORDER BY e.at",
            )?
            .query_map(params![since, from.to_string(), clock.day.to_string()], |r| {
                Ok(FollowOrder {
                    id: r.get(0)?,
                    bot: r.get(1)?,
                    shop: r.get(2)?,
                    status: r.get(3)?,
                    deliver_by: r.get(4)?,
                    confirmed: r.get(5)?,
                    at: r.get(6)?,
                    actor: r.get(7)?,
                })
            })?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// Parcels without an order that are still on their way: id, chat, carrier, status.
    fn loose_parcels(&self, since: i64) -> Vec<(i64, String, String, String)> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT id, bot_id, carrier, status FROM parcels
                 WHERE order_id IS NULL AND done_at IS NULL AND created_at >= ? ORDER BY id",
            )?
            .query_map([since], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// Purchase limits of active routines that end between `from` and `to`: id, routine, end.
    fn grants_ending(&self, from: i64, to: i64) -> Vec<(String, String, i64)> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT g.id, r.name, g.expires_at FROM purchase_grants g JOIN routines r ON r.id = g.routine_id
                 WHERE r.enabled = 1 AND g.active_at IS NOT NULL AND g.revoked_at IS NULL
                   AND g.expires_at > ?1 AND g.expires_at <= ?2
                   AND NOT EXISTS (SELECT 1 FROM purchase_grants later WHERE later.routine_id = g.routine_id
                     AND later.active_at IS NOT NULL AND later.revoked_at IS NULL AND later.expires_at > ?2)
                 ORDER BY g.expires_at",
            )?
            .query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
        };
        read().unwrap_or_default()
    }

    /// Mails recorded in this time that no routine worked on, one row per mail trigger.
    fn mails_left_out(&self, from: i64, to: i64) -> Vec<LeftOut> {
        let c = self.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare(
                "SELECT t.id, r.bot_id, r.name, COUNT(*), e.from_addr, e.subject, MAX(e.id)
                 FROM mail_events e JOIN mail_triggers t ON t.id = e.trigger_id JOIN routines r ON r.id = t.routine_id
                 WHERE r.enabled = 1 AND e.outcome IN ('dropped_cap', 'dropped_backlog') AND e.created_at BETWEEN ? AND ?
                 GROUP BY t.id ORDER BY t.id",
            )?
            .query_map(params![from, to], |r| {
                Ok(LeftOut {
                    trigger: r.get(0)?,
                    bot: r.get(1)?,
                    routine: r.get(2)?,
                    count: r.get(3)?,
                    from: r.get(4)?,
                    subject: r.get(5)?,
                    newest: r.get(6)?,
                })
            })?
            .collect()
        };
        read().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
