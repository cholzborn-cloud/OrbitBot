//! What the server reads itself, without a model, from a connected Google Calendar and Gmail: only
//! listing calls. Every other app, and any answer it cannot read, stays with the Orbi's look.

use super::{Clock, DAY, HOUR, Occasion, clip, when};
use crate::db::Report;
use crate::mail::source::{GMAIL_FETCH, MailItem, find_list, parse_items};
use crate::plugins::Service;
use crate::runner::App;
use chrono::{DateTime, Local, TimeZone};
use serde_json::{Value, json};

pub(super) const EVENTS: &str = "GOOGLECALENDAR_EVENTS_LIST";
/// Where the last read appointments are kept, for the occasions that come from them.
pub(super) const EVENTS_KEY: &str = "nudge_events";
/// How many mails without an answer one run names.
const MAILS: usize = 3;

/// What one look of the server found, and the apps the Orbi still has to look at itself.
#[derive(Default)]
pub(super) struct Seen {
    pub found: Vec<Occasion>,
    pub rest: Vec<Service>,
}

pub(super) fn read(app: &App, clock: &Clock, services: Vec<Service>) -> Seen {
    let mut seen = Seen::default();
    for service in services {
        let found = match service.name.as_str() {
            "googlecalendar" => calendar(app, clock),
            "gmail" => mail(app, clock),
            _ => None,
        };
        match found {
            Some(found) => seen.found.extend(found),
            None => seen.rest.push(service),
        }
    }
    seen
}

/// The data of one listing call, `None` when it failed or holds no list.
fn list(app: &App, tool: &str, arguments: &Value) -> Option<Value> {
    let result = match app.execute_plugin(tool, arguments, None) {
        Ok(result) => result,
        Err(error) => {
            warn!("nudge", "Could not read with {tool}: {}", error.error);
            return None;
        }
    };
    let data = result["data"].clone();
    (result["successful"] != false && find_list(&data, 3).is_some()).then_some(data)
}

fn calendar(app: &App, clock: &Clock) -> Option<Vec<Occasion>> {
    let start = clock.ms - i64::from(clock.minute) * 60_000;
    let at = |ms: i64| {
        Local
            .timestamp_millis_opt(ms)
            .single()
            .map(|t| t.to_rfc3339())
    };
    let arguments = json!({
        "calendarId": "primary", "timeMin": at(start)?, "timeMax": at(start + 3 * DAY)?,
        "singleEvents": true, "orderBy": "startTime", "maxResults": 40,
    });
    let data = list(app, EVENTS, &arguments)?;
    let saved = json!({"at": clock.ms, "items": events(&data)});
    app.db
        .set_meta(EVENTS_KEY, &saved.to_string())
        .report("remember the appointments");
    // The appointments become occasions in the `Finder`, like those of a calendar card.
    Some(Vec::new())
}

/// Google's events as the items of a calendar card. Cancelled and declined ones are no appointment.
pub(super) fn events(data: &Value) -> Vec<Value> {
    let local = |value: &Value| {
        let at = DateTime::parse_from_rfc3339(value["dateTime"].as_str()?).ok()?;
        let at = at.with_timezone(&Local);
        Some((
            at.format("%Y-%m-%d").to_string(),
            at.format("%H:%M").to_string(),
        ))
    };
    find_list(data, 3)
        .into_iter()
        .flatten()
        .filter(|event| event["status"] != "cancelled")
        .filter(|event| {
            !event["attendees"].as_array().is_some_and(|all| {
                all.iter()
                    .any(|a| a["self"] == true && a["responseStatus"] == "declined")
            })
        })
        .filter_map(|event| {
            let title = event["summary"].as_str().unwrap_or("Termin");
            let mut item = match local(&event["start"]) {
                Some((date, from)) => json!({"date": date, "from": from, "title": title}),
                None => json!({"date": event["start"]["date"].as_str()?, "title": title}),
            };
            if let Some((date, to)) = local(&event["end"])
                && item["date"] == date.as_str()
            {
                item["to"] = json!(to);
            }
            Some(item)
        })
        .collect()
}

fn mail(app: &App, clock: &Clock) -> Option<Vec<Occasion>> {
    let ask = |query: &str, most: u32| {
        list(
            app,
            GMAIL_FETCH,
            &json!({"query": query, "max_results": most}),
        )
    };
    let inbox = ask("in:inbox category:primary newer_than:4d", 20)?;
    let sent = ask("in:sent newer_than:4d", 40)?;
    Some(unanswered(
        &parse_items("gmail", &inbox),
        &parse_items("gmail", &sent),
        clock.ms,
    ))
}

/// Mails of people that ask for something and got no answer in their thread.
pub(super) fn unanswered(inbox: &[MailItem], sent: &[MailItem], now: i64) -> Vec<Occasion> {
    const MACHINES: &[&str] = &[
        "noreply",
        "no-reply",
        "no_reply",
        "donotreply",
        "newsletter",
        "news@",
        "mailer",
        "notification",
        "marketing",
        "info@",
        "support@",
    ];
    const ASKS: &[&str] = &[
        "?",
        "bitte",
        "bis zum",
        "bis morgen",
        "frist",
        "rückmeldung",
        "gib bescheid",
        "please",
        "let me know",
        "deadline",
        "rsvp",
    ];
    let mut found: Vec<&MailItem> = inbox
        .iter()
        .filter(|m| !m.auto_submitted)
        // Right after it arrived there was no time to answer.
        .filter(|m| (2 * HOUR..=4 * DAY).contains(&(now - m.received_at)))
        .filter(|m| !MACHINES.iter().any(|part| m.from.contains(part)))
        .filter(|m| {
            let text = format!("{} {}", m.subject, m.body).to_lowercase();
            ASKS.iter().any(|part| text.contains(part))
        })
        .filter(|m| {
            !sent.iter().any(|s| {
                s.thread_id.is_some()
                    && s.thread_id == m.thread_id
                    && s.received_at >= m.received_at
            })
        })
        .collect();
    found.sort_by_key(|m| std::cmp::Reverse(m.received_at));
    found
        .into_iter()
        .take(MAILS)
        .map(|m| Occasion {
            key: format!("unanswered:{}", m.key),
            text: format!(
                "Mail von „{}“ vom {}, noch ohne Antwort. Betreff „{}“, darin: „{}“.",
                clip(&m.from, 80),
                when(m.received_at),
                clip(&m.subject, 100),
                clip(&m.body, 200)
            ),
        })
        .collect()
}
