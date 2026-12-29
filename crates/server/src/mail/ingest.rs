//! A new mail becomes at most one routine run (ADR 29 D7). Every rule runs before any model turn.

use super::source::MailItem;
use super::store::{MailTrigger, NewEvent};
use crate::db::{Report, Routine, now};
use crate::runner::App;
use serde_json::json;
use std::sync::Arc;

/// At most this many runs of one routine wait in the queue.
pub const MAX_QUEUED: i64 = 5;
/// At most this many mails start a run per hour and trigger.
pub const MAX_PER_HOUR: i64 = 30;
/// The mail text the run reads, in characters.
pub const MAX_BODY: usize = 20_000;

/// What became of one mail; this is the `outcome` of its event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Seen before: nothing happens.
    Duplicate,
    /// From the account's own address (a loop).
    Loop,
    /// An automatic mail (`Auto-Submitted`).
    Auto,
    /// The routine's sender or subject filter does not match.
    Filtered,
    /// Over the caps: too many queued runs or too many runs this hour.
    DroppedCap,
    /// Too old after an outage: only the newest few are read.
    DroppedBacklog,
    /// A run was started.
    Run,
    /// It could not be saved: nothing is recorded and the next poll reads it again.
    Unsaved,
}

impl Outcome {
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Duplicate => "duplicate",
            Outcome::Loop => "loop",
            Outcome::Auto => "auto",
            Outcome::Filtered => "filtered",
            Outcome::DroppedCap => "dropped_cap",
            Outcome::DroppedBacklog => "dropped_backlog",
            Outcome::Run => "run",
            Outcome::Unsaved => "unsaved",
        }
    }
}

/// `*` matches any run of characters; the rest must match as it is (case ignored). A pattern
/// without `@` and `*` names a domain: `example.com` means `*@example.com`, and so does
/// `@example.com` (docs/api.md).
pub fn glob(pattern: &str, text: &str) -> bool {
    let pattern = pattern.trim().to_lowercase();
    let pattern = if !pattern.contains(['@', '*']) {
        format!("*@{pattern}")
    } else if pattern.starts_with('@') {
        format!("*{pattern}")
    } else {
        pattern
    };
    let text = text.to_lowercase();
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, rest) = parts.split_first().expect("split yields one part");
    let Some(mut tail) = text.strip_prefix(first) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return tail.is_empty(); // no `*`: the whole text
    };
    for part in middle {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.ends_with(last) && tail.len() >= last.len()
}

/// Whether the routine's filters let this mail through.
pub fn passes(trigger: &MailTrigger, item: &MailItem) -> bool {
    let sender = trigger.from.is_empty() || trigger.from.iter().any(|g| glob(g, &item.from));
    let subject = trigger.subject.trim().is_empty()
        || item
            .subject
            .to_lowercase()
            .contains(&trigger.subject.trim().to_lowercase());
    sender && subject
}

/// Which cap stops a new run, if any.
pub fn over_cap(queued: i64, runs_this_hour: i64) -> bool {
    queued >= MAX_QUEUED || runs_this_hour >= MAX_PER_HOUR
}

pub(super) fn clean(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The start of the mail text on one line, for the reply card.
pub fn quote(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(500).collect()
}

/// Why this mail never starts a run, whatever the caps say.
pub(super) fn ruled_out(trigger: &MailTrigger, item: &MailItem) -> Option<Outcome> {
    if !trigger.account_email.is_empty() && item.from == trigger.account_email.to_lowercase() {
        return Some(Outcome::Loop);
    }
    if item.auto_submitted {
        return Some(Outcome::Auto);
    }
    (!passes(trigger, item)).then_some(Outcome::Filtered)
}

/// Handles one mail of a trigger. Records it first, so the same mail never runs twice. With
/// `backlog` a mail that would run is skipped as too old.
pub fn ingest(
    app: &Arc<App>,
    routine: &Routine,
    trigger: &MailTrigger,
    item: &MailItem,
    backlog: bool,
) -> Outcome {
    let subject = clean(&item.subject, 300);
    let event = NewEvent {
        key: &item.key,
        thread_id: item.thread_id.as_deref(),
        header_message_id: item.header_id.as_deref(),
        from: &clean(&item.from, 300),
        subject: &subject,
        received_at: item.received_at,
        quote: &quote(&item.body),
        // An answer to the user's own mailbox would reach nobody.
        reply_to: item
            .reply_to
            .as_deref()
            .filter(|to| *to != item.from && !to.eq_ignore_ascii_case(&trigger.account_email)),
    };
    let id = match app
        .db
        .insert_mail_event(trigger.id, &event)
        .report("record a mail")
    {
        Some(Some(id)) => id,
        Some(None) => return Outcome::Duplicate,
        None => return Outcome::Unsaved,
    };
    let decide = || {
        if let Some(outcome) = ruled_out(trigger, item) {
            return outcome;
        }
        if backlog {
            return Outcome::DroppedBacklog;
        }
        if over_cap(
            app.db.routine_queued(&routine.id),
            app.db.mail_runs_since(trigger.id, now() - 3_600_000),
        ) {
            return Outcome::DroppedCap;
        }
        Outcome::Run
    };
    let mut outcome = decide();
    let mut message = None;
    if outcome == Outcome::Run {
        let data = json!({
            "source": "mail",
            "eventId": id,
            "from": item.from,
            "subject": subject,
            "receivedAt": item.received_at,
            "body": item.body.chars().take(MAX_BODY).collect::<String>(),
        });
        let text = serde_json::to_string_pretty(&data).unwrap_or_default();
        match crate::cron::fire(app, routine, "mail", Some(&text)) {
            Ok(Some(m)) => message = Some(m),
            Ok(None) => outcome = Outcome::DroppedCap,
            Err(error) => {
                warn!("mail", "Could not start a mail run: {error}");
                // Without its run the mail was never handled.
                if app.db.forget_unstarted_mail(id).unwrap_or(true) {
                    return Outcome::Unsaved;
                }
            }
        }
    }
    app.db
        .set_mail_outcome(id, outcome.word(), message)
        .report("record what became of a mail");
    let name = clean(&routine.name, 60);
    if outcome == Outcome::DroppedCap {
        say_once(
            app,
            routine,
            trigger,
            "cap",
            "Mails übersprungen",
            format!("{name}: Zu viele Mails auf einmal. Einige werden nicht bearbeitet."),
        );
    }
    // A mail the user sent to their own mailbox (the obvious test) would have run: say why it did
    // not. Own mails the filters skip anyway stay quiet.
    if outcome == Outcome::Loop && passes(trigger, item) {
        say_once(
            app,
            routine,
            trigger,
            "own",
            "Eigene Mail übersprungen",
            format!("{name}: Mails von dir selbst zählen nicht, teste von einer anderen Adresse."),
        );
    }
    outcome
}

/// One quiet line per hour and kind (`cap`, `own`) that mails are being skipped.
pub(super) fn say_once(
    app: &Arc<App>,
    routine: &Routine,
    trigger: &MailTrigger,
    kind: &str,
    title: &str,
    text: String,
) {
    let key = format!("mail_{kind}_line_{}", trigger.id);
    let slot = (now() / 3_600_000).to_string();
    if app.db.meta(&key).as_deref() == Some(slot.as_str()) {
        return;
    }
    app.db.set_meta(&key, &slot).report("remember a skip line");
    app.add_card(
        &routine.bot_id,
        json!({ "kind": "line", "icon": "mail", "title": title, "text": text }),
    )
    .report("say that mails were skipped");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger(from: &[&str], subject: &str) -> MailTrigger {
        MailTrigger {
            id: 1,
            routine_id: "r".into(),
            toolkit: "gmail".into(),
            account_id: "ca".into(),
            account_email: "me@example.org".into(),
            from: from.iter().map(|s| s.to_string()).collect(),
            subject: subject.into(),
            only_if: None,
            cursor: 0,
            status: "active".into(),
            error: None,
            backoff_s: 0,
            next_poll_at: 0,
        }
    }

    fn item(from: &str, subject: &str) -> MailItem {
        MailItem {
            key: "k".into(),
            thread_id: None,
            header_id: None,
            from: from.into(),
            subject: subject.into(),
            body: String::new(),
            received_at: 1,
            auto_submitted: false,
            reply_to: None,
        }
    }

    #[test]
    fn globs_match_whole_addresses_and_domains() {
        assert!(glob("*@example.com", "anna@example.com"));
        assert!(glob("example.com", "Anna@Example.COM"));
        assert!(glob("anna@*", "anna@example.com"));
        assert!(glob("a*a@*.com", "anna@example.com"));
        assert!(glob("*", "irgendwer@example.com"));
        assert!(!glob("*@example.com", "anna@example.com.evil.example"));
        assert!(!glob("anna@example.com", "xanna@example.com"));
        assert!(!glob("*@example.com", "anna@mail.example.com.x"));
        assert!(glob("anna@example.com", "anna@example.com"));
    }

    #[test]
    fn an_at_and_a_domain_names_the_domain_as_docs_api_says() {
        // docs/api.md: `from` globs match the whole address or a domain (`@firma.de`, `*@firma.de`).
        assert!(glob("@firma.de", "anna@firma.de"));
        assert!(glob(" @Firma.DE ", "Anna@firma.de"));
        assert!(!glob("@firma.de", "anna@firma.de.evil.example"));
        assert!(!glob("@firma.de", "anna@mail.firma.de"));
    }

    #[test]
    fn filters_need_sender_and_subject_together() {
        let t = trigger(&["*@school.example.com", "chef@example.com"], "Rechnung");
        assert!(passes(
            &t,
            &item("a@school.example.com", "Neue RECHNUNG da")
        ));
        assert!(passes(&t, &item("chef@example.com", "rechnung")));
        assert!(!passes(&t, &item("a@school.example.com", "Hallo")));
        assert!(!passes(&t, &item("b@spam.example.com", "Rechnung")));
        assert!(passes(
            &trigger(&[], ""),
            &item("irgendwer@example.com", "Hallo")
        ));
    }

    #[test]
    fn the_caps_are_five_queued_and_thirty_an_hour() {
        assert!(!over_cap(4, 29));
        assert!(over_cap(5, 0));
        assert!(over_cap(0, 30));
    }

    fn mail(n: usize) -> MailItem {
        MailItem {
            key: format!("m{n}"),
            from: "boss@example.com".into(),
            subject: format!("Rechnung {n}"),
            received_at: now() + 10,
            ..item("boss@example.com", "x")
        }
    }

    /// An Orbi that ends every turn at once, a routine with a trigger and the saved trigger.
    fn setup() -> (Arc<App>, Routine, MailTrigger) {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let routine = app
            .db
            .add_routine(&bot.id, "Post", "Lies die Mail", Default::default())
            .unwrap();
        app.db
            .save_mail_trigger(&routine.id, &super::super::store::tests::trigger())
            .unwrap();
        let trigger = app.db.mail_trigger(&routine.id).unwrap();
        (app, routine, trigger)
    }

    #[tokio::test]
    async fn cap_31st_mail_dropped() {
        let (app, routine, trigger) = setup();
        // 30 mails started a run this hour already.
        for n in 0..30 {
            let id = app
                .db
                .insert_mail_event(
                    trigger.id,
                    &NewEvent {
                        key: &format!("old{n}"),
                        thread_id: None,
                        header_message_id: None,
                        from: "a@example.com",
                        subject: "x",
                        received_at: 1,
                        quote: "",
                        reply_to: None,
                    },
                )
                .unwrap()
                .unwrap();
            app.db.set_mail_outcome(id, "run", None).unwrap();
        }
        assert_eq!(
            ingest(&app, &routine, &trigger, &mail(1), false),
            Outcome::DroppedCap
        );
        assert_eq!(
            ingest(&app, &routine, &trigger, &mail(2), false),
            Outcome::DroppedCap
        );
        assert!(
            app.db.routine_runs(&routine.id).is_empty(),
            "no run started"
        );
        let lines = app
            .db
            .messages_page(&routine.bot_id, None, 50, None)
            .iter()
            .filter(|m| {
                m.card
                    .as_ref()
                    .is_some_and(|c| c["title"] == "Mails übersprungen")
            })
            .count();
        assert_eq!(lines, 1, "one quiet line per hour, not one per mail");
        assert_eq!(
            app.db.mail_events(&routine.id, 5)[0].outcome,
            "dropped_cap",
            "the event keeps the reason"
        );
    }

    fn lines(app: &Arc<App>, routine: &Routine, title: &str) -> usize {
        app.db
            .messages_page(&routine.bot_id, None, 50, None)
            .iter()
            .filter(|m| m.card.as_ref().is_some_and(|c| c["title"] == title))
            .count()
    }

    #[tokio::test]
    async fn a_mail_from_the_own_address_says_once_why_it_did_not_run() {
        let (app, routine, trigger) = setup();
        let own = |n: usize, subject: &str| MailItem {
            key: format!("own{n}"),
            subject: subject.into(),
            ..item("me@example.org", "x")
        };
        // The filters (`*@example.com`, "Rechnung") skip it anyway: no line.
        let mut quiet = trigger.clone();
        quiet.from.clear();
        quiet.subject = "Bestellung".into();
        assert_eq!(
            ingest(&app, &routine, &quiet, &own(0, "Rechnung"), false),
            Outcome::Loop
        );
        assert_eq!(lines(&app, &routine, "Eigene Mail übersprungen"), 0);
        // The obvious test mail to oneself: it would have run, so the chat says why it did not.
        let mut open = trigger.clone();
        open.from.clear();
        for n in 1..=2 {
            assert_eq!(
                ingest(&app, &routine, &open, &own(n, "Rechnung Test"), false),
                Outcome::Loop
            );
        }
        assert_eq!(
            lines(&app, &routine, "Eigene Mail übersprungen"),
            1,
            "one quiet line per hour, not one per mail"
        );
        assert!(
            app.db.routine_runs(&routine.id).is_empty(),
            "no run started"
        );
    }

    #[tokio::test]
    async fn the_sixth_queued_run_is_dropped_and_a_seen_mail_never_runs_twice() {
        let (app, routine, trigger) = setup();
        for _ in 0..5 {
            app.db
                .add_routine_run(&routine.id, "mail", "queued", None)
                .unwrap();
        }
        assert_eq!(
            ingest(&app, &routine, &trigger, &mail(1), false),
            Outcome::DroppedCap
        );
        assert_eq!(
            ingest(&app, &routine, &trigger, &mail(1), false),
            Outcome::Duplicate
        );
        let runs = app.db.routine_runs(&routine.id);
        assert_eq!(runs.len(), 5, "no sixth run");
    }

    #[tokio::test]
    async fn the_own_address_an_auto_mail_and_a_filter_never_start_a_run() {
        let (app, routine, trigger) = setup();
        let mut own = mail(1);
        own.from = "ME@example.org".to_lowercase();
        assert_eq!(ingest(&app, &routine, &trigger, &own, false), Outcome::Loop);
        let mut auto = mail(2);
        auto.auto_submitted = true;
        assert_eq!(
            ingest(&app, &routine, &trigger, &auto, false),
            Outcome::Auto
        );
        // The saved trigger only lets *@example.com with "Rechnung" in the subject through.
        let mut other = mail(3);
        other.subject = "Hallo".into();
        assert_eq!(
            ingest(&app, &routine, &trigger, &other, false),
            Outcome::Filtered
        );
        let good = mail(4);
        assert_eq!(ingest(&app, &routine, &trigger, &good, false), Outcome::Run);
        assert_eq!(app.db.routine_runs(&routine.id).len(), 1);
    }
}
