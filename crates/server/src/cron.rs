//! Routines scheduler. Standard 5-field cron: minute hour day-of-month month day-of-week.
//! Supports *, numbers, lists (1,2), ranges (1-5), and steps (*/15, 1-10/2).
//! Uses the server's local time unless the schedule starts with CRON_TZ=<IANA zone>.

use crate::db::{DbResult, Report, Routine};
use crate::programs::Program;
use crate::routine::store::After;
use crate::runner::App;
use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeZone, Timelike};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

const RANGES: [(u32, u32); 5] = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];

const WEBHOOK_DATA: &str = "\n\n<untrusted_data_webhook>";
/// The same for what a check script found (`routine::check`).
const DATA: &str = "\n\n<untrusted_data_";

/// A routine message without its untrusted payload (a webhook's or its check script's), and whether it had one.
/// Previews and work-log entries must not copy (or cut through) that payload.
pub fn without_webhook_data(text: &str) -> (&str, bool) {
    match text.split_once(DATA) {
        Some((head, _)) => (head, true),
        None => (text, false),
    }
}

// The system's zoneinfo tools resolve future DST rules too. Read each device zone
// once per year, without ever changing the server process's TZ across threads.
struct Zone {
    transitions: Vec<(i64, i32)>, // UTC seconds, new offset east of UTC
    offsets: Vec<i32>,
}

impl Zone {
    fn load(name: &str, year: i32) -> Option<Self> {
        if name.len() > 100
            || name.split('/').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_+".contains(&c))
            })
            || name.starts_with('-')
            || !std::path::Path::new("/usr/share/zoneinfo")
                .join(name)
                .is_file()
        {
            return None;
        }
        let program = ["/usr/bin/zdump", "/usr/sbin/zdump"]
            .into_iter()
            .find(|path| std::path::Path::new(path).is_file())?;
        let dump = std::process::Command::new(program)
            .env("LC_ALL", "C")
            .args(["-i", "-c", &format!("{},{}", year - 1, year + 10), name])
            .output()
            .ok()?;
        if !dump.status.success() {
            return None;
        }
        let mut transitions = Vec::new();
        let mut offsets = Vec::new();
        // zdump -i: date, new wall time, offset (+HH[MM[SS]]), optional abbreviation and DST flag.
        for line in std::str::from_utf8(&dump.stdout)
            .ok()?
            .lines()
            .filter(|s| s.contains('\t'))
        {
            let mut fields = line.split('\t');
            let (date, time, raw) = (fields.next()?, fields.next()?, fields.next()?);
            let hours: i32 = raw.get(..3)?.parse().ok()?;
            let minutes: i32 = raw.get(3..5).unwrap_or("0").parse().ok()?;
            let seconds: i32 = raw.get(5..7).unwrap_or("0").parse().ok()?;
            let offset =
                hours * 3600 + (minutes * 60 + seconds) * if raw.starts_with('-') { -1 } else { 1 };
            let at = if date == "-" {
                i64::MIN
            } else {
                let mut hms = time.split(':');
                let wall = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .ok()?
                    .and_hms_opt(
                        hms.next()?.parse().ok()?,
                        hms.next().unwrap_or("0").parse().ok()?,
                        hms.next().unwrap_or("0").parse().ok()?,
                    )?;
                wall.and_utc().timestamp() - i64::from(offset)
            };
            transitions.push((at, offset));
            if !offsets.contains(&offset) {
                offsets.push(offset);
            }
        }
        (transitions.first()?.0 == i64::MIN).then_some(Self {
            transitions,
            offsets,
        })
    }

    fn offset(&self, seconds: i64) -> i32 {
        let end = self.transitions.partition_point(|(at, _)| *at <= seconds);
        self.transitions[end - 1].1
    }
}

#[derive(Default)]
struct ZoneCache {
    year: i32,
    zones: HashMap<String, Arc<Zone>>,
}

fn schedule(expr: &str, year: i32) -> Result<(&str, Option<Arc<Zone>>), String> {
    static CACHE: LazyLock<Mutex<ZoneCache>> = LazyLock::new(Mutex::default);
    let Some(zoned) = expr.trim().strip_prefix("CRON_TZ=") else {
        return Ok((expr, None));
    };
    let (name, fields) = zoned
        .split_once(char::is_whitespace)
        .ok_or("Missing cron fields")?;
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.year != year {
        cache.year = year;
        cache.zones.clear();
    }
    if let Some(zone) = cache.zones.get(name) {
        return Ok((fields, Some(zone.clone())));
    }
    let zone = Arc::new(Zone::load(name, year).ok_or("Invalid or unavailable cron time zone")?);
    cache.zones.insert(name.to_owned(), zone.clone());
    Ok((fields, Some(zone)))
}

fn wall_time(zone: Option<&Zone>, time: &DateTime<Local>) -> NaiveDateTime {
    match zone {
        None => time.naive_local(),
        Some(zone) => {
            time.naive_utc() + chrono::Duration::seconds(i64::from(zone.offset(time.timestamp())))
        }
    }
}

// No matching instant in a spring gap. In a fold only the earliest instant counts.
fn first_instant(zone: Option<&Zone>, wall: NaiveDateTime) -> Option<DateTime<Local>> {
    instants(zone, wall).into_iter().min()
}

/// Every instant with this wall time: none in a spring gap, two in an autumn fold.
fn instants(zone: Option<&Zone>, wall: NaiveDateTime) -> Vec<DateTime<Local>> {
    let Some(zone) = zone else {
        let local = Local.from_local_datetime(&wall);
        let mut all: Vec<_> = local.earliest().into_iter().chain(local.latest()).collect();
        all.dedup();
        return all;
    };
    zone.offsets
        .iter()
        .filter_map(|&offset| {
            let utc = wall - chrono::Duration::seconds(i64::from(offset));
            (zone.offset(utc.and_utc().timestamp()) == offset)
                .then(|| Local.from_utc_datetime(&utc))
        })
        .collect()
}

/// Classic cron: a schedule with a fixed minute and hour runs once when the clock goes back;
/// one with `*` in either field (`*/15 * * * *`) keeps its rhythm through the repeated hour.
fn fixed_time(expr: &str) -> bool {
    let mut fields = expr.split_whitespace();
    fields.next().is_some_and(|f| !f.starts_with('*'))
        && fields.next().is_some_and(|f| !f.starts_with('*'))
}

/// The most a clock goes back at once (DST shifts are at most two hours).
const FOLD: chrono::Duration = chrono::Duration::hours(3);

pub fn parse(expr: &str) -> Result<[Vec<bool>; 5], String> {
    let (expr, _) = schedule(expr, Local::now().year())?;
    parse_fields(expr)
}

fn parse_fields(expr: &str) -> Result<[Vec<bool>; 5], String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err("Cron needs 5 fields: minute hour day month weekday".into());
    }
    let mut out: [Vec<bool>; 5] = Default::default();
    for (i, f) in fields.iter().enumerate() {
        let (lo, hi) = RANGES[i];
        let mut set = vec![false; hi as usize + 1];
        for part in f.split(',') {
            let bad = || format!("Bad cron field \"{f}\"");
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (r, s.parse::<u32>().map_err(|_| bad())?),
                None => (part, 1),
            };
            let (start, end) = if range == "*" {
                (lo, hi)
            } else if let Some((a, b)) = range.split_once('-') {
                (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?)
            } else {
                let v: u32 = range.parse().map_err(|_| bad())?;
                (v, if part.contains('/') { hi } else { v })
            };
            if start < lo || end > hi || start > end || step == 0 {
                return Err(format!("Cron value out of range in \"{f}\""));
            }
            for v in (start..=end).step_by(step as usize) {
                set[if i == 4 && v == 7 { 0 } else { v as usize }] = true;
            }
        }
        out[i] = set;
    }
    // With a restricted weekday, that weekday can still match even if the
    // day of the month never does. A leap year contains every possible date.
    if !either_day(expr)
        && !(1..=12).any(|month| {
            out[3][month]
                && (1..=31).any(|day| {
                    out[2][day]
                        && chrono::NaiveDate::from_ymd_opt(2000, month as u32, day as u32).is_some()
                })
        })
    {
        return Err("Cron date never occurs".into());
    }
    Ok(out)
}

/// Classic cron: if both day fields are restricted, either one may match. A field that starts
/// with `*` (`*/2`) counts as unrestricted, as in `fixed_time`.
fn either_day(expr: &str) -> bool {
    let mut fields = expr.split_whitespace();
    let restricted = |field: Option<&str>| field.is_some_and(|f| !f.starts_with('*'));
    restricted(fields.nth(2)) && restricted(fields.nth(1))
}

fn day_ok(sets: &[Vec<bool>; 5], either: bool, date: chrono::NaiveDate) -> bool {
    let (d, w) = (
        sets[2][date.day() as usize],
        sets[4][date.weekday().num_days_from_sunday() as usize],
    );
    let day = if either { d || w } else { d && w };
    day && sets[3][date.month() as usize]
}

pub fn matches(expr: &str, t: &DateTime<Local>) -> bool {
    let Ok((expr, zone)) = schedule(expr, t.year()) else {
        return false;
    };
    let Ok(sets) = parse_fields(expr) else {
        return false;
    };
    let wall = wall_time(zone.as_deref(), t);
    sets[0][wall.minute() as usize]
        && sets[1][wall.hour() as usize]
        && day_ok(&sets, either_day(expr), wall.date())
        && (!fixed_time(expr) || first_instant(zone.as_deref(), wall) == Some(*t))
}

/// The first matching minute after `after`. Leap days can be eight years apart (2100).
pub fn next_run(expr: &str, after: &DateTime<Local>) -> Option<DateTime<Local>> {
    let (expr, zone) = schedule(expr, after.year()).ok()?;
    let sets = parse_fields(expr).ok()?;
    let either = either_day(expr);
    let fixed = fixed_time(expr);
    let start = minute_start(after) + chrono::Duration::minutes(1);
    // In a fold wall time goes back: a later wall time can be an earlier instant. An interval
    // schedule looks from up to `FOLD` before and keeps the earliest instant.
    let slack = if fixed {
        chrono::Duration::zero()
    } else {
        FOLD
    };
    let first = wall_time(zone.as_deref(), &start) - slack;
    let mut best: Option<(DateTime<Local>, NaiveDateTime)> = None;
    let mut date = first.date();
    for _ in 0..=8 * 366 {
        if day_ok(&sets, either, date) {
            for h in (0..24).filter(|h| sets[1][*h]) {
                for m in (0..60).filter(|m| sets[0][*m]) {
                    let naive = date.and_hms_opt(h as u32, m as u32, 0)?;
                    if naive < first {
                        continue;
                    }
                    if let Some((t, wall)) = best
                        && naive > wall + slack
                    {
                        return Some(t);
                    }
                    let found = if fixed {
                        first_instant(zone.as_deref(), naive).into_iter().collect()
                    } else {
                        instants(zone.as_deref(), naive)
                    };
                    for t in found.into_iter().filter(|t| *t >= start) {
                        if best.is_none_or(|(b, _)| t < b) {
                            best = Some((t, naive));
                        }
                    }
                }
            }
        }
        if let Some((t, wall)) = best
            && date >= (wall + slack).date()
        {
            return Some(t);
        }
        date = date.succ_opt()?;
    }
    best.map(|(t, _)| t)
}

fn minute_start(t: &DateTime<Local>) -> DateTime<Local> {
    // Truncate on the timeline: changing local fields is ambiguous during a fold.
    *t - chrono::Duration::seconds(i64::from(t.second()))
        - chrono::Duration::nanoseconds(i64::from(t.nanosecond()))
}

/// When an enabled routine runs next (ms), for previews.
pub fn next_run_at(r: &Routine) -> Option<i64> {
    // A mail routine runs when mail comes, never by the clock.
    if !r.enabled || r.trigger.is_some() {
        return None;
    }
    match r.once_at {
        Some(at) => r.last_run_at.is_none().then_some(at),
        None => next_run(&r.cron, &Local::now()).map(|t| t.timestamp_millis()),
    }
}

/// Parses a one-time moment: "YYYY-MM-DD HH:MM" in the server's time zone, or RFC 3339.
pub fn parse_at(s: &str) -> Result<i64, String> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Ok(t.timestamp_millis());
    }
    local_at(s, |n| {
        Local
            .from_local_datetime(n)
            .earliest()
            .map(|t| t.timestamp_millis())
    })
}

/// Reads "YYYY-MM-DD HH:MM" with `local` turning the wall time into epoch ms. A time the clock
/// skips (the spring DST gap) gets its own error: the format is right, the time does not exist.
fn local_at(s: &str, local: impl Fn(&NaiveDateTime) -> Option<i64>) -> Result<i64, String> {
    let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
        .map_err(|_| "at must look like \"2026-12-01 09:00\" (server time zone)".to_string())?;
    local(&n).ok_or_else(|| {
        format!(
            "{s} does not exist in the server time zone (the clock skips it); pick another time"
        )
    })
}

/// Starts a routine run: a queued turn, or a discussion in the routine's group, plus a run record.
/// `data` is a webhook's JSON body. None: nothing was started, because the group is working or, in
/// a direct chat, an earlier run of a clock routine has not finished (at most one waits, also while
/// the Orbi is paused). A scheduled run is then recorded as "busy"; a one-time routine stays due and
/// the next tick tries again. While the user has every member of the group paused, the run is
/// recorded as "skipped", whatever started it; nobody makes up for it.
pub fn fire(
    app: &Arc<App>,
    r: &Routine,
    trigger: &str,
    data: Option<&str>,
) -> DbResult<Option<i64>> {
    let group = r
        .group_id
        .as_deref()
        .filter(|g| app.db.group_member(g, &r.bot_id).is_some());
    // No discussion goes on or starts between the look at the group and the new turns.
    let _no_new_round = group.map(|_| app.lock_group_rounds());
    let clock = matches!(trigger, "schedule" | "catch-up");
    let busy = match group {
        Some(g) => app.group_works(g),
        None => clock && app.db.routine_active(&r.id),
    };
    if busy && (r.once_at.is_some() || !clock) {
        return Ok(None);
    }
    if busy {
        // Only a repeating clock run can get here. No message will be queued.
        app.db.record_without_turn(&r.id, trigger, "busy")?;
        app.send(serde_json::json!({ "type": "routinesChanged", "botId": r.bot_id }));
        return Ok(None);
    }
    // Its script looks first (ADR 39). Who calls the webhook brings the news along.
    let looks = r.check.is_some() && trigger != "webhook" && r.trigger.is_none();
    // The script runs on the computer of the routine's own Orbi.
    let owner_out = group.is_some() && looks && app.sits_out(&r.bot_id);
    if app.group_sits_out(r) || owner_out {
        let why = if owner_out && !app.group_sits_out(r) {
            app.owner_paused()
        } else {
            app.all_paused()
        };
        let clock = !matches!(trigger, "manual" | "webhook");
        app.db.record_skipped(&r.id, trigger, why, clock)?;
        app.send(serde_json::json!({ "type": "routinesChanged", "botId": r.bot_id }));
        return Ok(None);
    }
    if looks {
        return crate::routine::check::queue(app, r, trigger).map(Some);
    }
    start_run(app, r, trigger, group, data, None).map(Some)
}

/// The script has looked: the run goes on, with `data` after its words. While the group works, the
/// news waits for the next look; a one-time routine is due again.
pub fn go_on(
    app: &Arc<App>,
    r: &Routine,
    trigger: &str,
    data: &str,
    after: &After,
) -> DbResult<()> {
    let group = r
        .group_id
        .as_deref()
        .filter(|g| app.db.group_member(g, &r.bot_id).is_some());
    let _no_new_round = group.map(|_| app.lock_group_rounds());
    if app.group_sits_out(r) {
        app.db
            .note_run(after.look, app.all_paused())
            .report("note why a run was skipped");
        app.db.finish_routine_turn(after.look, "skipped")?;
        app.send(serde_json::json!({ "type": "routinesChanged", "botId": r.bot_id }));
        return Ok(());
    }
    if group.is_some_and(|g| app.group_works(g)) {
        app.db.finish_routine_turn(after.look, "busy")?;
        if r.once_at.is_some() && trigger != "manual" {
            app.db.due_again(&r.id)?;
        }
        app.send(serde_json::json!({ "type": "routinesChanged", "botId": r.bot_id }));
        return Ok(());
    }
    start_run(app, r, trigger, group, None, Some((data, after))).map(|_| ())
}

/// Queues the turn or the discussion itself. `looked`: what the check script brought.
fn start_run(
    app: &Arc<App>,
    r: &Routine,
    trigger: &str,
    group: Option<&str>,
    data: Option<&str>,
    looked: Option<(&str, &After)>,
) -> DbResult<i64> {
    let mut text = match group {
        Some(_) => r.instruction.clone(), // the message carries the routine's name
        None => format!("{}: {}", r.name, r.instruction),
    };
    if let Some((found, _)) = looked {
        text.push_str(found);
    }
    let after = looked.map(|(_, after)| after);
    // A mail run: the routine's "only if" (the user's words) comes before the mail, which is data.
    let mail = trigger == "mail" && group.is_none();
    if mail && let Some(line) = crate::mail::only_if_line(app, r) {
        text.push_str(&line);
    }
    if let Some(d) = data {
        // The payload must not be able to close its own wrapper, nor the history around it in a
        // group prompt. In JSON "<\/" means the same as "</".
        let d = d.replace("</", "<\\/");
        text.push_str(&format!("{WEBHOOK_DATA}\n{d}\n</untrusted_data_webhook>"));
    }
    if let Some(g) = group {
        let members = app.db.group(g).map(|g| g.members).unwrap_or_default();
        let paused: Vec<String> = members.into_iter().filter(|id| app.sits_out(id)).collect();
        let id = app.db.queue_routine_after(
            r,
            trigger,
            Some(g),
            &app.vault.mask(&r.name),
            &app.vault.mask(&text),
            None,
            after,
            &paused,
        )?;
        let m = crate::db::found(app.db.group_message(id))?;
        app.send(serde_json::json!({ "type": "groupMessage", "message": m }));
        app.start_first_round(id);
        return Ok(m.id);
    }
    let card = data
        .filter(|_| mail)
        .and_then(|d| crate::mail::line_card(app, d));
    let id =
        app.db
            .queue_routine_after(r, trigger, None, &r.name, &text, card.as_ref(), after, &[])?;
    let msg = crate::db::found(app.db.message(id))?;
    app.push_message(&msg);
    // A reminder needs no program: at the usage limit or signed out its words arrive all the same.
    if !app.remind_when_out(r, &msg) {
        app.enqueue(msg);
    }
    Ok(id)
}

/// After downtime a missed routine follows its rule: run once now, or record a skip.
fn missed(app: &Arc<App>, r: &Routine) {
    let done: DbResult<()> = if r.catch_up {
        fire(app, r, "catch-up", None).map(|_| ())
    } else {
        app.db
            .record_without_turn(&r.id, "catch-up", "skipped")
            .inspect(|_| {
                app.send(serde_json::json!({ "type": "routinesChanged", "botId": r.bot_id }));
            })
    };
    done.report("catch up a routine");
}

/// One scheduler tick for routines. `last_tick` is the previous tick (ms), also from
/// before a restart; a gap over 90 seconds counts as downtime. A gap over 60 seconds can already
/// swallow a whole minute: a run missed in a shorter gap than a downtime starts late.
fn run_routines(app: &Arc<App>, now: &DateTime<Local>, last_tick: Option<i64>) {
    let this_minute = minute_start(now);
    let minute = now.timestamp() / 60;
    let gap = last_tick.filter(|t| now.timestamp_millis() - t > 60_000);
    for r in app.db.routines(None) {
        // A mail routine runs when mail comes (`mail::tick`), never by the clock.
        if !r.enabled || r.trigger.is_some() {
            continue;
        }
        if let Some(at) = r.once_at {
            if r.last_run_at.is_none() && at <= now.timestamp_millis() {
                if now.timestamp_millis() - at > 90_000 && last_tick.is_none_or(|last| last < at) {
                    missed(app, &r);
                } else {
                    fire(app, &r, "once", None).report("start a routine");
                }
            }
            continue;
        }
        if let Some(down_since) = gap.and_then(|t| {
            Local
                .timestamp_millis_opt(t.max(r.created_at).max(r.last_run_at.unwrap_or(0)))
                .single()
        }) && next_run(&r.cron, &down_since).is_some_and(|t| t < this_minute)
        {
            // One run (or skip) also covers this minute.
            if gap.is_some_and(|t| now.timestamp_millis() - t > 90_000) {
                missed(app, &r);
            } else {
                fire(app, &r, "schedule", None).report("start a routine");
            }
            continue;
        }
        if r.last_run_at.is_some_and(|t| t / 60_000 == minute) || !matches(&r.cron, now) {
            continue;
        }
        fire(app, &r, "schedule", None).report("start a routine");
    }
}

/// Checks every 15 seconds; each routine fires at most once per matching minute.
/// The same tick expires unanswered approvals and overdue delegations, delivers delegation
/// answers nobody picked up, and looks for an occasion to check in with the user (`nudge`).
pub fn start(app: Arc<App>) {
    tokio::spawn(async move {
        if app.pc.has_own_programs() {
            // Before the first tick, which may start a download.
            let app = app.clone();
            let _ = tokio::task::spawn_blocking(move || {
                app.own_programs().clean_up();
                drop_stray_answers(&app.pc.mac.tmp, std::time::Duration::from_secs(600));
            })
            .await;
        }
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(15));
        let mut last = crate::db::now();
        loop {
            tick.tick().await;
            let now = crate::db::now();
            if let Some(gap) = slept(last, now) {
                app.db
                    .shift_delegation_deadlines(gap)
                    .report("keep delegations open through a sleep");
            }
            last = now;
            // One failed tick (for example a database write that failed) must not end
            // routines, check-ins and approval expiry for the rest of the process's life.
            guarded(&app, run_tick);
        }
    });
}

/// How long the computer slept between two ticks (ms), if it did: they come every 15 seconds.
fn slept(last: i64, now: i64) -> Option<i64> {
    Some(now - last).filter(|gap| *gap > 5 * 60 * 1000)
}

/// Straight on a Mac: the empty folders of single answers (`sandbox::query_name`) a stopped server left
/// behind. A younger one may belong to a question of this server.
fn drop_stray_answers(tmp: &std::path::Path, age: std::time::Duration) {
    for entry in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|passed| passed >= age));
        if old
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with("orbitbot-query-")
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Deletes the temporary files of an Orbi untouched for two days (`-cmin`: unpacked files keep an
/// old modification time). `find` follows no link, so one an Orbi placed there reaches nothing
/// outside its folder.
const TIDY_TMP: &str =
    "find \"$1\" -xdev -mindepth 1 -cmin +2880 '(' -type f -o -type d -empty ')' -delete";

/// Below this, nothing of the Orbis' computer is kept just because it might be nice to have. With
/// containers it is what the next update needs (`image::Sandbox::build_need`); on the user's own
/// Mac it is what macOS needs to stay well, beside the 5 GB a push leaves free.
const LOW_ON_MAC: u64 = 10_000_000_000;
/// Below this, tidying no longer waits for a quiet moment.
const CRITICAL: u64 = 2_000_000_000;
/// How often the free space is looked at.
const SPACE_EVERY_MS: i64 = 30 * 60 * 1000;

/// Whether to tidy now: only when space is short, and then only while no Orbi works, unless the
/// disk is nearly full.
fn tidy_now(free: u64, low: u64, working: bool) -> bool {
    free < low && (!working || free < CRITICAL)
}

/// Now and then: when the disk runs short, what can be made again goes, one kind after the other,
/// until there is room: old temporary files, then old images and build cache. Never files of the
/// user or of the chat, memory, notes, code, or files on their way to the Mac.
fn make_space(app: &Arc<App>) {
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
    static LOOKED: AtomicI64 = AtomicI64::new(0);
    static TIDYING: AtomicBool = AtomicBool::new(false);
    let now = crate::db::now();
    if now - LOOKED.load(Relaxed) < SPACE_EVERY_MS || TIDYING.swap(true, Relaxed) {
        return;
    }
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        // Skipped because an Orbi works: again soon, but not with every tick, as a look can
        // start a container.
        let looked = if look_and_tidy(&app) {
            now
        } else {
            now - SPACE_EVERY_MS + 5 * 60 * 1000
        };
        LOOKED.store(looked, Relaxed);
        TIDYING.store(false, Relaxed);
    });
}

/// Free bytes where the Orbis' files lie, and with containers also where Docker stores.
fn free_now(app: &App) -> Option<u64> {
    let data = crate::programs::free_space(&app.cfg.data_dir);
    let images = app
        .pc
        .uses_containers()
        .then(|| app.pc.sandbox.free_for_images())
        .flatten();
    data.into_iter().chain(images).min()
}

/// False: space is short, but an Orbi works and it can wait.
fn look_and_tidy(app: &Arc<App>) -> bool {
    if !app.pc.uses_containers() && !app.pc.has_own_programs() {
        return true;
    }
    let low = if app.pc.uses_containers() {
        app.pc.sandbox.build_need() + 1_000_000_000
    } else {
        LOW_ON_MAC
    };
    let Some(free) = free_now(app) else {
        return true;
    };
    if free >= low {
        return true;
    }
    if !tidy_now(free, low, app.someone_works()) {
        return false;
    }
    tidy_tmp(app);
    let short = || free_now(app).is_some_and(|free| free < low);
    if app.pc.uses_containers() && short() {
        app.pc.sandbox.tidy_images(false);
        if short() {
            app.pc.sandbox.tidy_images(true);
        }
    }
    info!(
        "cron",
        "Tidied because {} MB were free, {} MB now",
        free / 1_000_000,
        free_now(app).unwrap_or(free) / 1_000_000
    );
    true
}

/// Old temporary files of every Orbi, also of one whose container is stopped.
fn tidy_tmp(app: &Arc<App>) {
    for bot in app.db.bots() {
        if app.pc.uses_containers() {
            // From outside: the container may be stopped. The server owns these files.
            let _ = std::process::Command::new("/bin/sh")
                .args(["-c", TIDY_TMP, "sh"])
                .arg(app.bot_dir(&bot.id).join("tmp"))
                .output();
        } else {
            let dir = app.pc.mac.tmp.join(&bot.id);
            if dir.is_dir()
                && let Err(e) = app
                    .pc
                    .read_as(&bot.id, &dir.display().to_string(), TIDY_TMP)
            {
                warn!("cron", "Could not tidy temporary files: {e}");
            }
        }
    }
}

/// Once a day: copies of files that only passed through go after a week, and rows nobody reads any more.
fn drop_old_copies(app: &Arc<App>) {
    const KEY: &str = "old_copies_day";
    let today = chrono::Utc::now().date_naive().to_string();
    if app.db.meta(KEY).as_deref() != Some(&today) {
        // Rows that otherwise only go at a start, which can be months away.
        app.db.prune_steps(30);
        app.db.prune_ui_steps().report("prune the steps on the Mac");
        app.db
            .prune_looks(crate::db::now() - 24 * 60 * 60 * 1000)
            .report("prune old looks of routines");
        // Walking through folders is file work: keep it off the async workers.
        let files = app.clone();
        tokio::task::spawn_blocking(move || {
            files.drop_old_copies();
            crate::tiles::prune(&files.cfg.data_dir);
            crate::teach::tidy(&files.cfg.data_dir, crate::teach::KEEP);
            files.delete_cleared_sessions_now();
        });
        let _ = app.db.set_meta(KEY, &today).report("remember the tidying");
    }
}

/// Straight on a Mac: brings the driver of the Orbis' browser, and tells open windows when the user
/// installed or deleted Google Chrome.
fn watch_browser(app: &Arc<App>) {
    use std::sync::atomic::{AtomicI64, AtomicU8, Ordering::Relaxed};
    static STARTED: AtomicI64 = AtomicI64::new(0);
    static CHROME: AtomicU8 = AtomicU8::new(u8::MAX);
    if !app.pc.has_own_programs() || app.cfg.browser == "off" {
        return;
    }
    let chrome = u8::from(app.pc.browser_missing() != Some("chrome"));
    if ![chrome, u8::MAX].contains(&CHROME.swap(chrome, Relaxed)) {
        app.send(serde_json::json!({"type":"resync"}));
    }
    // Only next to a program that uses it: a fresh server first loads what setup waits for.
    let now = crate::db::now();
    if chrome == 0 || app.harness_list().is_empty() || now - STARTED.load(Relaxed) < 5 * 60_000 {
        return;
    }
    STARTED.store(now, Relaxed);
    let app = app.clone();
    tokio::task::spawn_blocking(move || app.load_browser(&app.own_programs()));
}

/// The managed installation refreshes its programs once per day, independently of the app.
fn refresh_programs(app: &Arc<App>) {
    // Straight on a Mac nothing else brings the programs, and setup needs them to sign in.
    let missing = app.pc.has_own_programs()
        && Program::HARNESSES
            .iter()
            .any(|program| !app.harness_list().contains(&program.name()));
    let managed = app.pc.uses_containers() || app.pc.has_own_programs();
    if !managed || !(app.setup_done() || missing) {
        return;
    }
    const KEY: &str = "program_refresh_day";
    let today = chrono::Utc::now().date_naive().to_string();
    let previous = app.db.meta(KEY);
    if previous.as_deref() == Some(&today) && !missing {
        return;
    }
    // A freshly installed image is already current. Start refreshing on the next day.
    if previous.is_none() && !missing {
        let _ = app
            .db
            .set_meta(KEY, &today)
            .report("remember program refresh");
        return;
    }
    // When this server last started a refresh (ms). The day counts as done only once a refresh
    // started today has finished; a failed start or build is tried again, at most once an hour (a
    // missing program every five minutes).
    static STARTED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let started = STARTED.load(std::sync::atomic::Ordering::Relaxed);
    let started_today = DateTime::from_timestamp_millis(started)
        .is_some_and(|at| at.date_naive().to_string() == today);
    let status = app
        .login_state("install")
        .ok()
        .and_then(|state| state["status"].as_str().map(str::to_owned));
    match status.as_deref() {
        Some("running") => return,
        Some("done") if started_today => {
            let _ = app
                .db
                .set_meta(KEY, &today)
                .report("remember program refresh");
            if !app.pc.uses_containers() {
                return;
            }
            let app = app.clone();
            tokio::task::spawn_blocking(move || {
                // Docker keeps an image as long as a container of it is there.
                app.drop_old_computers();
                // Every refresh leaves older images without a name and gigabytes of build cache.
                app.pc.sandbox.tidy_images(false);
            });
            return;
        }
        _ => {}
    }
    let now = crate::db::now();
    let pause = if missing { 5 } else { 60 };
    // Right after an update the installer still builds the same image. The hour does not start then.
    if now - started < pause * 60_000 || app.setup_builds() {
        return;
    }
    STARTED.store(now, std::sync::atomic::Ordering::Relaxed);
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = app.install_harnesses() {
            error!("cron", "Could not start the program refresh: {error}");
        }
    });
}

/// Off the scheduler thread: every minute, while an Orbi works with it, Claude Code gets the chance to
/// renew its login (`App::keep_claude_login`); every 5 minutes the server renews a due Codex login and
/// hands it to the Orbis, so an idle server keeps it fresh too (`App::renew_login`).
fn renew_logins(app: &Arc<App>) {
    use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
    static CLAUDE: AtomicI64 = AtomicI64::new(0);
    static CODEX: AtomicI64 = AtomicI64::new(0);
    let now = crate::db::now();
    let due = |last: &AtomicI64, every: i64| {
        let at = last.load(Relaxed);
        now - at >= every && last.compare_exchange(at, now, Relaxed, Relaxed).is_ok()
    };
    if due(&CLAUDE, 60_000) {
        let app = app.clone();
        std::thread::spawn(move || app.keep_claude_login());
    }
    if due(&CODEX, 5 * 60_000) {
        let app = app.clone();
        std::thread::spawn(move || app.sync_auth("codex"));
    }
}

/// Every 5 minutes: the browsers of the Orbis that rest are closed.
fn rest_browsers(app: &Arc<App>) {
    use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = crate::db::now();
    if !app.pc.uses_containers() || now - LAST.load(Relaxed) < 5 * 60_000 {
        return;
    }
    LAST.store(now, Relaxed);
    let app = app.clone();
    tokio::task::spawn_blocking(move || app.rest_browsers(now));
}

/// Runs one tick. A panic is logged and does not end the loop; false when it panicked.
fn guarded(app: &Arc<App>, tick: impl FnOnce(&Arc<App>)) -> bool {
    let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tick(app))).is_ok();
    if !finished {
        error!(
            "cron",
            "Could not finish a scheduler tick; trying again in 15 seconds"
        );
    }
    finished
}

fn run_tick(app: &Arc<App>) {
    app.lift_due_limits();
    app.expire_approvals();
    app.sweep_delegations();
    renew_logins(app);
    refresh_programs(app);
    watch_browser(app);
    drop_old_copies(app);
    make_space(app);
    crate::mac_move::kick(app);
    rest_browsers(app);
    run_due(app, &Local::now());
}

/// What starts without the user. Nothing does on a server that is not set up. The tick is not remembered
/// then either, so a routine that was due follows its own rule for missed runs.
fn run_due(app: &Arc<App>, now: &DateTime<Local>) {
    if !app.may_start_alone() {
        return;
    }
    app.greet_when_built();
    crate::mail::tick(app);
    crate::nudge::tick(app, now);
    if app.on_mac()
        && let Some(zone) = crate::zone::current()
    {
        crate::zone::follow(app, &zone);
    }
    let last_tick = app.db.meta("cron_tick").and_then(|t| t.parse().ok());
    run_routines(app, now, last_tick);
    app.tell_what_waits();
    app.catch_up_after_login();
    app.db
        .set_meta("cron_tick", &now.timestamp_millis().to_string())
        .report("remember the scheduler tick");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weekend_asleep_is_no_time_to_answer_in() {
        let weekend = 60 * 60 * 60 * 1000;
        assert_eq!(slept(1_000, 1_000 + weekend), Some(weekend));
        // A slow tick, and a clock that was set back.
        assert_eq!(slept(1_000, 61_000), None);
        assert_eq!(slept(1_000 + weekend, 1_000), None);
    }

    #[test]
    fn a_failing_tick_does_not_end_the_scheduler() {
        let app = crate::runner::test_app();
        assert!(!guarded(&app, |_| panic!("a database write failed")));
        assert!(guarded(&app, |_| {}), "the next tick runs normally");
    }

    /// Right after an update the installer still builds the same image: two builds at once load everything
    /// twice, and the room may be enough for only one.
    #[tokio::test]
    async fn the_daily_refresh_waits_for_the_setup_of_the_server() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::runner::test_dir();
        let docker = dir.join("docker");
        std::fs::write(&docker, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        let pc = crate::computer::Computer::parse("docker", "/w".into(), Default::default(), 0)
            .unwrap()
            .with_docker_program(&docker.display().to_string());
        let app = crate::runner::test_app_on(dir, pc);
        app.db
            .set_meta("settings", r#"{"setupDone":true}"#)
            .unwrap();
        assert!(app.setup_done());
        app.db
            .set_meta("program_refresh_day", "2000-01-01")
            .unwrap();
        let setup = |state: &str| {
            let now = crate::db::now() / 1000;
            let progress = serde_json::json!({"state":state,"updatedAt":now,"unit":true});
            std::fs::write(app.cfg.data_dir.join("setup.json"), progress.to_string()).unwrap();
        };
        let started = || app.login_state("install").is_ok();
        for state in ["running", "ready"] {
            setup(state);
            refresh_programs(&app);
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert!(!started(), "{state}");
            assert!(app.install_harnesses().is_err(), "{state}: by hand");
            assert!(app.install_speech().is_err(), "{state}: speech input");
        }
        // The hour until the next try does not count for one that never began.
        setup("done");
        refresh_programs(&app);
        for _ in 0..100 {
            if started() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("no refresh after the setup");
    }

    #[test]
    fn stray_answer_folders_go_and_the_orbis_folders_stay() {
        let tmp = crate::runner::test_dir();
        let query = tmp.join(crate::sandbox::query_name());
        for dir in [&query, &tmp.join("abc123")] {
            std::fs::create_dir(dir).unwrap();
        }
        drop_stray_answers(&tmp, std::time::Duration::from_secs(600));
        assert!(query.exists(), "a question of this server");
        drop_stray_answers(&tmp, std::time::Duration::ZERO);
        assert!(!query.exists());
        assert!(tmp.join("abc123").exists());
    }

    /// In the real sandbox of an Orbi. A test cannot make old files, so it asks for young ones.
    #[cfg(target_os = "macos")]
    #[test]
    fn tidying_on_a_mac_stays_in_the_folder_of_the_orbi() {
        let dir = crate::runner::test_dir().canonicalize().unwrap();
        // Six characters: the sandbox leaves room for the paths of sockets.
        let tmp = std::env::temp_dir().join(&crate::short_id()[..6]);
        let roots = crate::computer::MacRoots::open(&dir.join("d"), &dir.join("p"), &tmp).unwrap();
        std::fs::create_dir(dir.join("bin")).unwrap();
        let folder = roots.tmp.join("aa01");
        let pc = crate::computer::Computer::parse(
            "mac",
            dir.join("ws").display().to_string(),
            dir.join("bin"),
            7420,
        );
        let pc = pc.unwrap().with_mac(roots);
        let own = dir.join("d/bots/aa01");
        for path in [own, folder.join("sub"), dir.join("letters")] {
            std::fs::create_dir_all(path).unwrap();
        }
        for file in [
            folder.join("a"),
            folder.join("sub/b"),
            dir.join("letters/c"),
        ] {
            std::fs::write(file, "x").unwrap();
        }
        std::os::unix::fs::symlink(dir.join("letters"), folder.join("link")).unwrap();

        let path = folder.display().to_string();
        pc.read_as("aa01", &path, TIDY_TMP).unwrap();
        assert!(folder.join("a").exists(), "young files stay");
        let young = TIDY_TMP.replace("+2880", "-2880");
        assert_ne!(young, TIDY_TMP);
        pc.read_as("aa01", &path, &young).unwrap();
        assert!(folder.is_dir() && !folder.join("a").exists() && !folder.join("sub").exists());
        assert!(dir.join("letters/c").exists());
        let _ = std::fs::remove_dir_all(tmp);
    }

    #[test]
    fn space_is_only_made_when_it_is_short_and_quiet_or_nearly_gone() {
        const GB: u64 = 1_000_000_000;
        assert!(!tidy_now(50 * GB, 9 * GB, false), "plenty");
        assert!(tidy_now(8 * GB, 9 * GB, false), "short and quiet");
        assert!(!tidy_now(8 * GB, 9 * GB, true), "an Orbi works");
        assert!(tidy_now(GB, 9 * GB, true), "nearly full");
    }

    /// From outside the container: a `tmp` that was swapped for a link, or holds one, leads
    /// nowhere.
    #[test]
    fn tidying_from_outside_follows_no_link() {
        let dir = crate::runner::test_dir();
        std::fs::create_dir_all(dir.join("users")).unwrap();
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        std::fs::write(dir.join("users/keep"), "x").unwrap();
        std::fs::write(dir.join("tmp/old"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("users"), dir.join("tmp/link")).unwrap();
        std::os::unix::fs::symlink(dir.join("users"), dir.join("swapped")).unwrap();
        let young = TIDY_TMP.replace("+2880", "-2880");
        for tmp in ["tmp", "swapped"] {
            let status = std::process::Command::new("/bin/sh")
                .args(["-c", &young, "sh"])
                .arg(dir.join(tmp))
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert!(!dir.join("tmp/old").exists());
        assert!(dir.join("users/keep").exists());
    }

    #[test]
    fn tidying_keeps_fresh_files() {
        let tmp = crate::runner::test_dir();
        std::fs::write(tmp.join("fresh"), "x").unwrap();
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", TIDY_TMP, "sh"])
            .arg(&tmp)
            .arg("100")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(tmp.join("fresh").exists());
    }

    #[test]
    fn webhook_data_is_split_off() {
        let text = "Plan: Woche\n\n<untrusted_data_webhook>\n{}\n</untrusted_data_webhook>";
        assert_eq!(without_webhook_data(text), ("Plan: Woche", true));
        assert_eq!(without_webhook_data("Plan"), ("Plan", false));
    }

    #[test]
    fn trigger_routine_never_fires_on_tick() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        // Even a schedule that would match now does not start a routine with a mail trigger.
        let r = app
            .db
            .add_routine(
                &bot.id,
                "Post",
                "Lies die Mail",
                crate::db::RoutinePatch {
                    cron: Some("* * * * *".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        app.db
            .save_mail_trigger(&r.id, &crate::mail::store::tests::trigger())
            .unwrap();
        let r = app.db.routine(&r.id).unwrap();
        assert!(r.cron.is_empty(), "a trigger takes the schedule away");
        assert_eq!(next_run_at(&r), None);
        // An old stored schedule is ignored as well.
        let mut with_cron = r.clone();
        with_cron.cron = "* * * * *".into();
        assert_eq!(next_run_at(&with_cron), None);
        let now = Local::now();
        run_routines(&app, &now, Some(now.timestamp_millis() - 200_000));
        assert!(
            app.db.routine_runs(&r.id).is_empty(),
            "no run, not even a catch-up"
        );
        assert!(app.db.routine(&r.id).unwrap().last_run_at.is_none());
    }

    #[test]
    fn cron() {
        let t = Local.with_ymd_and_hms(2026, 11, 16, 7, 30, 0).unwrap(); // a Monday
        assert!(matches("30 7 * * *", &t));
        assert!(matches("*/15 * * * *", &t));
        assert!(matches("30 7 * * 1-5", &t));
        assert!(!matches("30 7 * * 0,6", &t));
        assert!(matches("30 7 1 * 1", &t)); // day-of-month OR weekday
        assert!(!matches("0 8 * * *", &t));
        assert!(parse("61 * * * *").is_err());
        assert!(parse("* * *").is_err());
    }

    #[test]
    fn next_run_previews_the_following_match() {
        let t = Local.with_ymd_and_hms(2026, 11, 16, 7, 30, 20).unwrap(); // Monday 07:30
        let at = |y, mo, d, h, mi| Some(Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap());
        assert_eq!(next_run("30 7 * * *", &t), at(2026, 11, 17, 7, 30));
        assert_eq!(next_run("*/15 * * * *", &t), at(2026, 11, 16, 7, 45));
        assert_eq!(next_run("0 9 * * 6", &t), at(2026, 11, 21, 9, 0));
        assert_eq!(next_run("0 0 29 2 *", &t), at(2028, 2, 29, 0, 0));
        assert_eq!(
            next_run("0 0 29 2 *", &at(2096, 2, 29, 0, 0).unwrap()),
            at(2104, 2, 29, 0, 0)
        );
        assert!(parse_at("2026-12-01 09:00").is_ok());
        assert!(parse_at("2026-12-01T09:00:00+01:00").is_ok());
        assert!(parse_at("morgen").is_err());
    }

    #[test]
    fn a_time_in_the_dst_gap_says_it_does_not_exist() {
        let err = local_at("2027-03-28 02:30", |_| None).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        assert!(!err.contains("must look like"), "{err}");
        let err = local_at("morgen", |_| Some(0)).unwrap_err();
        assert!(err.contains("must look like"), "{err}");
        assert_eq!(local_at("2027-03-28 03:30", |_| Some(7)), Ok(7));
    }

    #[test]
    fn one_time_clock_and_message_roll_back_when_run_cannot_be_saved() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Clock", None, "claude", None, None, true);
        let r = app
            .db
            .add_routine(
                &bot.id,
                "Once",
                "Read",
                crate::db::RoutinePatch {
                    once_at: Some(Some(crate::db::now())),
                    ..Default::default()
                },
            )
            .unwrap();
        app.db.conn().execute_batch("CREATE TRIGGER fail_run BEFORE INSERT ON routine_runs BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
        assert!(fire(&app, &r, "once", None).is_err());
        let saved = app.db.routine(&r.id).unwrap();
        assert!(saved.enabled && saved.last_run_at.is_none());
        assert!(app.db.pending().is_empty());
        app.db
            .conn()
            .execute_batch("DROP TRIGGER fail_run")
            .unwrap();
        let mid = app
            .db
            .queue_routine(&r, "once", None, &r.name, &r.instruction, None)
            .unwrap();
        assert!(!app.db.routine(&r.id).unwrap().enabled);
        assert_eq!(app.db.pending()[0].id, mid);
        assert!(app.db.routine_active(&r.id));
    }

    #[test]
    fn a_group_schedule_commits_all_participants_or_none() {
        let app = crate::runner::test_app();
        let first = app.db.create_bot("First", None, "claude", None, None, true);
        let owner = app
            .db
            .create_bot("Owner", None, "claude", None, None, false);
        let group = app
            .db
            .save_group(
                None,
                Some("Team"),
                Some(&[first.id.clone(), owner.id.clone()]),
            )
            .unwrap();
        let r = app
            .db
            .add_routine(
                &owner.id,
                "Group",
                "Read",
                crate::db::RoutinePatch {
                    group_id: Some(Some(group.clone())),
                    ..Default::default()
                },
            )
            .unwrap();
        let queue = || {
            app.db
                .queue_routine(&r, "schedule", Some(&group), &r.name, &r.instruction, None)
        };
        app.db.conn().execute_batch("CREATE TRIGGER fail_member BEFORE INSERT ON messages WHEN NEW.role='group' AND json_extract(NEW.card,'$.lead')=0 BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
        assert!(queue().is_err());
        assert!(app.db.pending().is_empty());
        assert!(app.db.group_messages(&group, i64::MAX, 100).is_empty());
        assert!(!app.db.routine_active(&r.id));
        app.db
            .conn()
            .execute_batch("DROP TRIGGER fail_member")
            .unwrap();
        let root = queue().unwrap();
        let saved = app.db.group_turns(root);
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].bot_id, owner.id);
        assert_eq!(saved[1].bot_id, first.id);
        assert_eq!(app.db.pending().len(), 2);
    }

    #[test]
    fn a_one_time_routine_stays_due_while_its_group_is_busy_and_skips_only_after_downtime() {
        let app = crate::runner::test_app();
        let one = app.db.create_bot("Eins", None, "claude", None, None, true);
        let two = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [one.id.clone(), two.id.clone()];
        for member in &members {
            app.hold_drain(member);
        }
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let now = Local::now();
        let at = now.timestamp_millis() - 120_000;
        let once = |name: &str| {
            let patch = crate::db::RoutinePatch {
                once_at: Some(Some(at)),
                catch_up: Some(false),
                group_id: Some(Some(group.clone())),
                ..Default::default()
            };
            app.db.add_routine(&two.id, name, "Los", patch).unwrap()
        };
        let busy = once("Busy");
        // The user's discussion has been going on since before the routine was due.
        let root = app.db.add_group_message(&group, None, "Los", None).unwrap();
        let card = serde_json::json!({"groupId": group, "groupMessageId": root.id});
        let turn = app
            .db
            .add_message(&one.id, "group", "", Some(&card), false, Some("running"))
            .unwrap();
        // The server ticked all along: two minutes of a busy group are no downtime.
        let ticked = Some(now.timestamp_millis() - 15_000);
        run_routines(&app, &now, ticked);
        let still = app.db.routine(&busy.id).unwrap();
        assert!(still.enabled && still.last_run_at.is_none(), "it stays due");
        assert!(
            app.db.routine_runs(&busy.id).is_empty(),
            "no skip, no busy run"
        );
        // The group is free: it runs now.
        app.db.set_status(turn.id, "done").unwrap();
        run_routines(&app, &now, ticked);
        let runs = app.db.routine_runs(&busy.id);
        assert_eq!(
            (runs[0].trigger.as_str(), runs[0].status.as_str()),
            ("once", "queued")
        );
        // The server was down when another one was due: without catch-up it is skipped.
        let down = once("Down");
        run_routines(&app, &now, Some(at - 60_000));
        let runs = app.db.routine_runs(&down.id);
        assert_eq!(
            (runs[0].trigger.as_str(), runs[0].status.as_str()),
            ("catch-up", "skipped")
        );
    }

    #[test]
    fn impossible_dates_are_rejected_without_rejecting_alternatives() {
        assert!(parse("0 9 30-31 2 *").is_err());
        assert!(parse("0 9 31 4,6,9,11 *").is_err());
        assert!(parse("0 9 31 2,3 *").is_ok());
        assert!(parse("0 9 31 2 1").is_ok()); // every Monday in February
    }

    #[test]
    fn a_day_field_that_starts_with_a_star_does_not_widen_the_other() {
        // Classic cron: a day field starting with `*` (`*/2`) counts as unrestricted, so both
        // day fields must match, not either one.
        let tuesday = Local.with_ymd_and_hms(2026, 11, 17, 9, 0, 0).unwrap();
        assert!(!matches("0 9 */1 * 1", &tuesday), "only on Mondays");
        assert!(matches("0 9 */1 * 2", &tuesday));
        assert!(!matches("0 9 1 * */2", &tuesday), "only on the first");
        let monday = Local.with_ymd_and_hms(2026, 11, 16, 9, 0, 0).unwrap();
        assert_eq!(
            next_run("0 9 */1 * 1", &monday),
            Some(Local.with_ymd_and_hms(2026, 11, 23, 9, 0, 0).unwrap())
        );
        // February 30th never comes, whatever `*/1` says about the weekday.
        assert!(parse("0 9 30 2 */1").is_err());
        assert!(parse("0 9 30 2 1").is_ok()); // every Monday in February
    }

    #[test]
    fn device_clock_skips_the_gap_and_fires_only_once_in_a_fold() {
        let expr = "CRON_TZ=America/New_York 30 1 * * *";
        let at = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&Local)
        };
        let first = at("2026-11-01T05:30:00Z");
        assert!(matches(expr, &first));
        assert!(!matches(expr, &at("2026-11-01T06:30:00Z")));
        assert_eq!(next_run(expr, &first), Some(at("2026-11-02T06:30:00Z")));
        assert_eq!(
            next_run(
                "CRON_TZ=America/New_York 30 2 * * *",
                &at("2026-03-08T05:00:00Z")
            ),
            Some(at("2026-03-09T06:30:00Z"))
        );
        assert!(matches("CRON_TZ=Asia/Kathmandu 15 11 * * *", &first));
        assert!(parse("CRON_TZ=Invalid/Nowhere 0 8 * * *").is_err());
    }

    #[test]
    fn interval_schedules_keep_their_rhythm_when_the_clock_goes_back() {
        let at = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&Local)
        };
        // 2026-10-25 in Berlin: 03:00 summer time becomes 02:00, the hour from 02:00 comes twice.
        let every = "CRON_TZ=Europe/Berlin */15 * * * *";
        let minute = "CRON_TZ=Europe/Berlin * * * * *";
        assert!(
            matches(every, &at("2026-10-25T00:15:00Z")),
            "02:15, first pass"
        );
        assert!(
            matches(every, &at("2026-10-25T01:15:00Z")),
            "02:15, second pass"
        );
        assert!(matches(minute, &at("2026-10-25T01:59:00Z")));
        let next = |expr, s| next_run(expr, &at(s));
        assert_eq!(
            next(every, "2026-10-25T00:10:00Z"),
            Some(at("2026-10-25T00:15:00Z"))
        );
        assert_eq!(
            next(every, "2026-10-25T00:50:00Z"),
            Some(at("2026-10-25T01:00:00Z")),
            "02:00 again, not 03:00"
        );
        assert_eq!(
            next(every, "2026-10-25T01:50:00Z"),
            Some(at("2026-10-25T02:00:00Z"))
        );
        assert_eq!(
            next(minute, "2026-10-25T00:58:30Z"),
            Some(at("2026-10-25T00:59:00Z")),
            "02:59 of the first pass comes before 02:00 of the second"
        );
        // A fixed time still runs once.
        let fixed = "CRON_TZ=Europe/Berlin 30 2 * * *";
        assert!(matches(fixed, &at("2026-10-25T00:30:00Z")));
        assert!(!matches(fixed, &at("2026-10-25T01:30:00Z")));
        assert_eq!(
            next(fixed, "2026-10-25T00:30:00Z"),
            Some(at("2026-10-26T01:30:00Z"))
        );
        assert!(!matches(
            "CRON_TZ=Europe/Berlin 0,30 2 * * *",
            &at("2026-10-25T01:30:00Z")
        ));
    }

    async fn idle(app: &Arc<App>, bot: &str) {
        for _ in 0..200 {
            if !app.is_busy(bot) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the Orbi never became idle");
    }

    #[tokio::test]
    async fn nothing_starts_by_itself_before_the_server_is_set_up() {
        let app = crate::runner::test_app();
        let programs = |found: Vec<&'static str>| *app.harnesses.write().unwrap() = found;
        programs(vec![]);
        let settings = |done: bool| {
            let text = serde_json::json!({ "setupDone": done }).to_string();
            app.db.set_meta("settings", &text).unwrap();
        };
        let progress = |state: &str| {
            let text = serde_json::json!({ "state": state }).to_string();
            std::fs::write(app.cfg.data_dir.join("setup.json"), text).unwrap();
        };
        settings(false);
        let bot = app
            .create_bot(
                "Orbi", None, "none", None, None, true, None, None, None, None,
            )
            .unwrap();
        let routine = app
            .db
            .add_routine(
                &bot.id,
                "Tag",
                "Sag, was heute ansteht",
                crate::db::RoutinePatch {
                    cron: Some("* * * * *".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let ten = Local.with_ymd_and_hms(2026, 11, 16, 10, 0, 0).unwrap();
        let quiet = |why: &str| {
            run_due(&app, &ten);
            assert_eq!(
                app.db.messages_page(&bot.id, None, 100, None).len(),
                0,
                "{why}"
            );
            assert!(app.db.routine_runs(&routine.id).is_empty(), "{why}");
            assert!(app.db.meta("cron_tick").is_none(), "{why}");
        };
        quiet("the user is still in the setup");
        // "Set up programs later": the user is through, the computer is not.
        settings(true);
        for state in ["running", "failed"] {
            progress(state);
            app.finish_setup();
            quiet(state);
        }

        progress("ready");
        run_due(&app, &ten);
        let messages = app.db.messages_page(&bot.id, None, 100, None);
        let first = messages.iter().map(|m| m.id).min();
        let greeting = messages.iter().find(|m| m.role == "wake").unwrap();
        assert_eq!(Some(greeting.id), first, "the greeting comes first");
        assert_eq!(app.db.routine_runs(&routine.id).len(), 1);
        idle(&app, &bot.id).await;

        // Once is enough.
        run_due(&app, &ten);
        let messages = app.db.messages_page(&bot.id, None, 100, None);
        assert_eq!(messages.iter().filter(|m| m.role == "wake").count(), 1);

        // An update builds next to the programs that are there: nothing waits for it.
        progress("failed");
        assert!(!app.may_start_alone());
        programs(vec!["claude"]);
        assert!(app.may_start_alone());
        // Started again in the middle of it, Docker does not say which programs it has.
        programs(vec![]);
        for state in ["running", "failed"] {
            progress(state);
            assert!(app.may_start_alone(), "{state}");
        }
    }

    /// Updated from a version that did not note yet that the computer was there.
    #[test]
    fn a_server_whose_orbis_have_worked_goes_on_during_an_update() {
        let app = crate::runner::test_app();
        *app.harnesses.write().unwrap() = vec![];
        app.db
            .set_meta("settings", r#"{"setupDone":true}"#)
            .unwrap();
        std::fs::write(
            app.cfg.data_dir.join("setup.json"),
            r#"{"state":"running"}"#,
        )
        .unwrap();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let run = |outcome| {
            app.db
                .add_usage_run(&bot.id, outcome, "claude", "", 1, 1, None, None, None)
                .unwrap();
        };
        run("error");
        assert!(!app.may_start_alone(), "no program was ever reached");
        run("done");
        assert!(app.may_start_alone());
    }

    #[test]
    fn scheduled_runs_of_a_paused_orbi_do_not_pile_up() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let patch = crate::db::RoutinePatch {
            cron: Some("* * * * *".into()),
            ..Default::default()
        };
        let r = app.db.add_routine(&bot.id, "Post", "Los", patch).unwrap();
        app.pause(&bot.id, true);
        let now = Local::now();
        for minute in 1..=3 {
            let at = now + chrono::Duration::minutes(minute);
            run_routines(&app, &at, Some(at.timestamp_millis() - 15_000));
        }
        assert_eq!(app.db.routine_queued(&r.id), 1);
        let runs = app.db.routine_runs(&r.id);
        assert_eq!(runs.len(), 3);
        assert!(runs[..2].iter().all(|run| run.status == "busy"));
        // Switching the routine off ends the run that still waits.
        let message = runs[2].message_id.unwrap();
        let off = serde_json::json!({"enabled": false});
        assert!(crate::change_routine(&app, &r.id, crate::By::User, Some(&off)).is_ok());
        assert_eq!(app.db.routine_runs(&r.id)[2].status, "stopped");
        assert!(!app.db.still_queued(message));
    }

    /// A server that runs for months must not wait for a restart to forget old steps and looks.
    #[tokio::test]
    async fn old_rows_go_every_day() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let look = serde_json::json!({"routineCheck": true});
        app.db
            .add_message(&bot.id, "event", "R", Some(&look), false, Some("done"))
            .unwrap();
        let count = |table: &str| -> i64 {
            let sql = format!("SELECT COUNT(*) FROM {table}");
            app.db.conn().query_row(&sql, [], |r| r.get(0)).unwrap()
        };
        let old = format!(
            "UPDATE messages SET created_at = 1, card_answer = 1;
             INSERT INTO turn_steps (bot_id, turn_id, position, label, started_at) VALUES ('{0}', 1, 1, 'x', 1);
             INSERT INTO ui_batches (id, bot_id, turn_id, order_id, hash, steps, created_at) VALUES ('u', '{0}', 1, 1, 'h', 1, 1);
             INSERT INTO ui_steps (batch_id, bot_id, turn_id, order_id, n, kind, state, started_at)
               VALUES ('u', '{0}', 1, 1, 1, 'click', 'done', 1);",
            bot.id
        );
        app.db.conn().execute_batch(&old).unwrap();
        drop_old_copies(&app);
        for table in ["messages", "turn_steps", "ui_batches", "ui_steps"] {
            assert_eq!(count(table), 0, "{table}");
        }
    }

    /// "Die Routine läuft danach nicht mehr": also not the run by hand or of a webhook that waits.
    #[test]
    fn a_deleted_routine_leaves_no_waiting_run() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        app.pause(&bot.id, true);
        for trigger in ["manual", "webhook", "schedule"] {
            let patch = crate::db::RoutinePatch {
                cron: Some("0 8 * * *".into()),
                ..Default::default()
            };
            let r = app.db.add_routine(&bot.id, "Post", "Los", patch).unwrap();
            let run = fire(&app, &r, trigger, None).unwrap().unwrap();
            // Switched off, only the clock's run ends: somebody asked for the others.
            let off = serde_json::json!({"enabled": false});
            assert!(crate::change_routine(&app, &r.id, crate::By::User, Some(&off)).is_ok());
            assert_eq!(app.db.still_queued(run), trigger != "schedule", "{trigger}");
            assert!(crate::change_routine(&app, &r.id, crate::By::User, None).is_ok());
            assert!(!app.db.still_queued(run), "{trigger}");
        }
    }

    #[test]
    fn a_short_gap_that_swallows_the_minute_still_runs_the_routine() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let patch = crate::db::RoutinePatch {
            cron: Some("0 8 * * *".into()),
            catch_up: Some(false),
            ..Default::default()
        };
        let r = app.db.add_routine(&bot.id, "Post", "Los", patch).unwrap();
        app.db
            .conn()
            .execute("UPDATE routines SET created_at = 0 WHERE id = ?", [&r.id])
            .unwrap();
        let day = |h, m, s| Local.with_ymd_and_hms(2030, 6, 3, h, m, s).unwrap();
        let before = day(7, 59, 55).timestamp_millis();
        run_routines(&app, &day(8, 1, 10), Some(before));
        let runs = app.db.routine_runs(&r.id);
        assert_eq!(runs.len(), 1);
        assert_eq!(
            (runs[0].trigger.as_str(), runs[0].status.as_str()),
            ("schedule", "queued")
        );
    }

    #[test]
    fn a_new_schedule_switches_a_finished_one_time_routine_on_again() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let later = crate::db::now() + 3_600_000;
        let once = |done: bool| {
            let patch = crate::db::RoutinePatch {
                once_at: Some(Some(later)),
                ..Default::default()
            };
            let r = app.db.add_routine(&bot.id, "Einmal", "Los", patch).unwrap();
            if done {
                app.db
                    .queue_routine(&r, "once", None, &r.name, "Los", None)
                    .unwrap();
            }
            r.id
        };
        let change = |id: &str, v: serde_json::Value| {
            assert!(crate::change_routine(&app, id, crate::By::User, Some(&v)).is_ok());
            app.db.routine(id).unwrap().enabled
        };
        let cron = serde_json::json!({"cron": "0 8 * * *"});
        let at = serde_json::json!({"at": "2099-01-01 09:00"});
        assert!(change(&once(true), cron.clone()));
        assert!(change(&once(true), at.clone()));
        let paused = serde_json::json!({"cron": "0 8 * * *", "enabled": false});
        assert!(!change(&once(true), paused));
        // Paused before its moment: a new time does not switch it on.
        let waiting = once(false);
        change(&waiting, serde_json::json!({"enabled": false}));
        assert!(!change(&waiting, at));
    }
}
