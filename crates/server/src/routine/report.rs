//! When a routine writes (ADR 39): always, only when there is news, or as its Orbi sees fit.
//! Silence takes the way of the mail routines: the word STILL (`group::silent`), a hidden start
//! line and an entry in the history. An error is never silent.

use crate::db::{Message, Report, Routine};
use crate::prompt::User;
use crate::runner::App;
use serde_json::{Value, json};
use std::sync::Arc;

/// Asks a run that has to report for the result it did not send, once.
pub const MUST: &str = "routineMust";
const MUST_REPORT: &str = "Der Lauf dieser Routine ist fertig, im Chat ist aber nichts angekommen. Diese Routine meldet sich immer: Schick das Ergebnis jetzt mit `botctl say --final \"<Text>\"`. Gab es nichts Neues, sagst du genau das in einem kurzen Satz. Schweigen gilt hier nicht. Mach nichts noch einmal, was schon erledigt ist.";
/// Asks a run that left something out to really try, once.
const TRY: &str = "routineTry";
const TRY_NOW: &str = "Was in früheren Läufen nicht ging, zählt nicht. Falls du es in diesem Lauf nicht wirklich versucht hast, hol es jetzt nach, jeden fehlenden Teil einzeln, mit deinen Plugins, `botctl mac` oder dem Browser, und schick das ganze Ergebnis mit `botctl say --final`. Schreib nur, was du in diesem Lauf wirklich gelesen oder gezeigt hast. Stimmt das Ergebnis schon und hast du alles versucht, antworte nur STILL. Mach nichts noch einmal, was schon erledigt ist.";

/// More words of an overview for a part it did not get. Not every failure: "Der Versand ist
/// fehlgeschlagen" is the news of a mail.
fn says_unread(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "konnte ich",
        "ich konnte",
        "nicht lesen",
        "nicht erreichbar",
        "nicht verfügbar",
        "i couldn't",
        "i could not",
        "unable to",
        "not reachable",
        "not available",
    ]
    .iter()
    .any(|words| text.contains(words))
}

/// What to ask a run whose result was `text`: what the server saw it leave out. `acts`: what it used
/// (`Run::acts`). On 2026-12-25 a small model wrote "Die Wetterkarte ist da" without showing one, and
/// that nothing could be read without a look.
fn left_out(order: &str, text: &str, acts: &[&str]) -> Option<String> {
    let did = |act: &str| acts.contains(&act);
    let reached = did("mac") || did("plugin");
    // An overview has several parts: having opened one app says nothing about the others.
    let overview = crate::prompt::reads_calendar_or_mail(order);
    let mut seen = Vec::new();
    if gave_up(text) && !reached || overview && (gave_up(text) || says_unread(text)) {
        seen.push("Du hast gemeldet, dass etwas nicht abrufbar war.");
    } else if overview && !reached {
        seen.push("Zum Auftrag dieser Routine gehören Termine oder Mails, in diesem Lauf hast du aber weder `botctl mac` noch ein Plugin benutzt.");
    }
    let lower = text.to_lowercase();
    let told = ["°", "grad", "degrees"].iter().any(|w| lower.contains(w));
    if overview && crate::prompt::wants_weather(order) && !did("show") && !told {
        seen.push("Zum Auftrag gehört das Wetter, in diesem Lauf hast du aber keine Wetterkarte gezeigt (`botctl show`).");
    }
    (!seen.is_empty()).then(|| format!("{} {TRY_NOW}", seen.join(" ")))
}

/// Whether this turn is the one that `left_out` asks for.
pub fn only_tries(msg: &Message) -> bool {
    msg.card.as_ref().is_some_and(|c| c[TRY] == true)
}

/// Whether a result says that something could not be read. Not that a page is down: that is what a
/// routine finds out.
pub fn gave_up(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "nichts abrufen",
        "nicht abrufen",
        "nicht abrufbar",
        "keinen zugriff",
        "couldn't fetch",
        "could not fetch",
        "couldn't retrieve",
        "could not retrieve",
        "no access",
    ]
    .iter()
    .any(|words| text.contains(words))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reports {
    /// A reminder, a briefing: every run ends with a message.
    Always,
    /// "Sag Bescheid, wenn …": without news nothing goes into the chat.
    News,
    /// The Orbi decides, silence is fine.
    Open,
}

impl Reports {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::News => "news",
            Self::Open => "open",
        }
    }
}

/// How the routine reports: only what is stored, never what its words might mean. `None`: a routine
/// from before this choice existed (or one that a mail or a watched page starts) reports as in 0.5.11
/// and hears no line about silence, until somebody chooses.
pub fn reports(r: &Routine) -> Option<Reports> {
    // Its script says when there is something: a run without news does not even start.
    if r.check.is_some() {
        return Some(Reports::News);
    }
    match r.report.as_deref()? {
        "always" => Some(Reports::Always),
        "news" => Some(Reports::News),
        "open" => Some(Reports::Open),
        _ => None,
    }
}

/// The word for silence next to a text that says what went wrong: that text without the word.
/// Small models end a background turn with STILL whatever they wrote before it.
pub fn failure_beside_silence(text: &str) -> Option<String> {
    if !crate::group::silent(text) {
        return None;
    }
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !crate::group::silent(line))
        .collect();
    let rest = kept.join("\n").trim().to_string();
    crate::runner::chat_run::tells_failure(&rest).then_some(rest)
}

/// The line about reporting for the prompt of a run in the Orbi's own chat.
pub fn line(how: Reports, user: &User, botctl: &str) -> String {
    let result = format!(
        "Ein Ergebnis schickst du {} genau einmal, mit `{botctl} say --final \"<Text>\"`, und schreibst danach keinen Schlusstext.",
        user.dat()
    );
    match how {
        Reports::Always => format!(
            "{result} Diese Routine meldet sich immer: Schick auf jeden Fall etwas. Gibt es nichts Neues, sagst du genau das in einem kurzen Satz."
        ),
        Reports::News => format!(
            "{result} Diese Routine meldet sich nur, wenn es etwas Neues gibt oder etwas nicht geklappt hat. Gibt es nichts Neues, ist deine ganze Antwort das eine Wort STILL, ohne `botctl say` und ohne einen Satz darüber. Hat etwas nicht geklappt, sagst du das, dann ohne STILL."
        ),
        Reports::Open => format!(
            "{result} Soll die Routine etwas liefern (eine Erinnerung, einen Überblick, einen Wert), schickst du es bei jedem Lauf, auch wenn es dasselbe ist wie zuletzt. Nur wenn es nach dem Auftrag wirklich nichts zu melden gibt, ist deine ganze Antwort das eine Wort STILL, ohne `botctl say` und ohne einen Satz darüber. Hat etwas nicht geklappt, sagst du das, dann ohne STILL."
        ),
    }
}

/// The same for a discussion in a group.
pub fn group_line(how: Reports) -> &'static str {
    match how {
        Reports::Always => {
            "\n\nDiese Routine meldet sich immer: Am Ende muss ein Ergebnis im Chat stehen, auch wenn es nichts Neues gibt."
        }
        Reports::News => {
            "\n\nDiese Routine meldet sich nur, wenn es etwas Neues gibt oder etwas nicht geklappt hat. Gibt es nichts Neues, ist deine ganze Antwort das eine Wort STILL."
        }
        Reports::Open => "",
    }
}

/// How a turn that carries a routine run ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    Done,
    /// Nothing reached the chat, and that is right.
    Quiet,
    /// It had to report, or gave up untried: a second turn asks for the result and carries the run on.
    AskedAgain,
    /// It had to report and did not, twice.
    NoResult,
    /// Nothing reached the chat of a routine without a stored choice: as before, nothing follows.
    Unseen,
}

impl Ending {
    /// What the run is recorded with. A run that is asked again stays open: it moved on with that turn.
    pub fn status(self) -> &'static str {
        match self {
            Self::Done | Self::AskedAgain | Self::Unseen => "done",
            Self::Quiet => "quiet",
            Self::NoResult => "error",
        }
    }
}

/// A turn in the Orbi's own chat ended well. `turn_start` is the newest message id when it began,
/// `started_at` its time: only what came since then counts, and what belongs to the same request
/// (a run that went on after a usage limit). `acts`: what the server saw the turn use (`Run::acts`);
/// a web search or a command of the program itself is not in it.
pub fn ended(
    app: &Arc<App>,
    msg: &Message,
    turn_start: i64,
    started_at: i64,
    acts: &[&str],
) -> Ending {
    let root = app.root_of(msg);
    let Some(routine) = app.routine_behind(&root) else {
        return Ending::Done;
    };
    // The answer of another Orbi comes back to a run that is over: it only has to arrive.
    let carries = app.db.routine_of_message(msg.id).is_some();
    let how = reports(&routine);
    let asked = msg.card.as_ref().is_some_and(|c| c[MUST] == true);
    let must = how == Some(Reports::Always) && (asked || msg.role == "reply");
    // A mail run that did not say STILL is no silent one (`mail::ended`).
    if !carries && !must || app.db.mail_event_of_message(root.id).is_some() {
        return Ending::Done;
    }
    // The run has reported before this turn.
    if only_tries(msg) {
        return Ending::Done;
    }
    let after = turn_start.max(root.id);
    if app.request_goes_on(&msg.bot_id, root.id) || app.request_goes_on(&msg.bot_id, msg.id) {
        return Ending::Done;
    }
    if app.db.shown_after(&msg.bot_id, after, root.id, started_at) {
        let own = msg.role == "routine"
            && !app.after_broken_look(msg)
            && !app.waits_for_user(&msg.bot_id);
        let ask = own.then(|| {
            let written = app.db.written_in_run(&msg.bot_id, root.id, after);
            let order = crate::cron::without_webhook_data(&msg.text).0;
            left_out(order, &written.last()?.text, acts)
        });
        if let Some(ask) = ask.flatten()
            && ask_again(app, msg, &root, TRY, &ask)
        {
            return Ending::AskedAgain;
        }
        return Ending::Done;
    }
    if how.is_none() {
        return Ending::Unseen;
    }
    if how != Some(Reports::Always) {
        hide_start(app, &root, app.db.routine_run_trigger(msg.id).as_deref());
        return Ending::Quiet;
    }
    if !asked && ask_again(app, msg, &root, MUST, MUST_REPORT) {
        return Ending::AskedAgain;
    }
    app.say_no_result(&msg.bot_id, &routine.name, root.id);
    // The button of that line runs the first turn again, with this run.
    app.db
        .fail_run(msg.id, root.id)
        .report("end a routine run without a result");
    app.db
        .note_run(root.id, &app.no_result(&routine.name))
        .report("note why a routine run failed");
    Ending::NoResult
}

/// Queues the turn that asks for the missing result, with `mark` on its card; the open run goes on
/// with it.
fn ask_again(app: &Arc<App>, msg: &Message, root: &Message, mark: &str, body: &str) -> bool {
    let mut card = json!({ "continues": root.id });
    card[mark] = json!(true);
    let Some(again) = app
        .db
        .add_message(
            &msg.bot_id,
            "event",
            body,
            Some(&card),
            false,
            Some("queued"),
        )
        .report("ask a routine for its result")
    else {
        return false;
    };
    app.db
        .move_routine_run(msg.id, again.id)
        .report("carry a routine run on");
    app.push_message(&again);
    app.enqueue(again);
    true
}

/// The line "Routine gestartet" of a run that found nothing goes from the chat. A run by hand keeps
/// it: whoever pressed the button sees that nothing was new.
fn hide_start(app: &App, start: &Message, trigger: Option<&str>) {
    if start.role != "routine" {
        return;
    }
    let shown = if trigger == Some("manual") {
        let mut card = start.card.clone().unwrap_or_else(|| json!({}));
        card["quiet"] = json!(true);
        app.db
            .set_card(start.id, &card)
            .report("mark a routine line as without news");
        app.db.message(start.id)
    } else {
        app.db
            .mark_card_answer(start.id)
            .report("hide the line of a silent routine")
    };
    if let Some(line) = shown {
        // `push_message` skips hidden rows, but an open chat has the line and must drop it.
        let bot = app.db.bot(&line.bot_id).map(|b| app.bot_view(&b));
        app.send(json!({ "type": "message", "message": app.user_message(&line), "bot": bot }));
    }
}

/// `report` of a request. `Some(None)` is a routine from before this choice, sent back as it was read.
pub fn from_request(v: &Value) -> Result<Option<Option<String>>, &'static str> {
    match v.get("report") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(how)) if ["always", "news", "open"].contains(&how.as_str()) => {
            Ok(Some(Some(how.clone())))
        }
        Some(_) => Err("report must be \"always\", \"news\", \"open\" or null"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stored_choice_says_how_a_routine_reports() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        let text = "Erinner mich nur, wenn es regnet. Kein Bericht nötig.";
        for (stored, how) in [
            (None, None),
            (Some("always"), Some(Reports::Always)),
            (Some("news"), Some(Reports::News)),
            (Some("open"), Some(Reports::Open)),
        ] {
            let patch = crate::db::RoutinePatch {
                report: Some(stored.map(Into::into)),
                ..Default::default()
            };
            let r = app.db.add_routine(&bot.id, "Briefing", text, patch);
            assert_eq!(reports(&r.unwrap()), how, "{stored:?}");
        }
    }

    #[test]
    fn what_went_wrong_is_kept_without_the_word_for_silence() {
        for (text, kept) in [
            (
                "Die Seite war nicht erreichbar.\n\nSTILL",
                Some("Die Seite war nicht erreichbar."),
            ),
            ("STILL\nThe login expired.", Some("The login expired.")),
            (
                "Ich konnte nichts Neues finden, die Seite lud nicht: Fehler 503.\nSTILL",
                Some("Ich konnte nichts Neues finden, die Seite lud nicht: Fehler 503."),
            ),
            (
                "Ich habe in diesem Lauf nichts abrufen können.\nSTILL",
                Some("Ich habe in diesem Lauf nichts abrufen können."),
            ),
            ("Ich habe nichts Neues abrufen können.\nSTILL", None),
            ("STILL", None),
            ("Der Preis liegt noch über 400 €.\nSTILL", None),
            ("Ich konnte nichts Neues finden.\nSTILL", None),
            ("Keine Fehler, alles läuft.\nSTILL", None),
            ("Die Seite war nicht erreichbar.", None), // no word for silence: it is sent anyway
        ] {
            assert_eq!(failure_beside_silence(text).as_deref(), kept, "{text}");
        }
    }

    const ORDER: &str = "Morgen-Überblick: Fass zusammen: Termine heute (und morgen kurz) aus meinem Kalender, wichtige neue Mails, offene Aufgaben, das Wetter in Köln.";

    /// The words of real runs of 2026-12-25.
    #[test]
    fn an_overview_that_left_a_part_out_is_told_which() {
        let ask = |text: &str, acts: &[&str]| left_out(ORDER, text, acts).unwrap_or_default();
        let card = "keine Wetterkarte gezeigt";
        let missing = "nicht abrufbar war";
        let unread = "weder `botctl mac` noch ein Plugin";

        let one = "Für Köln ist die Wetterkarte da. Outlook lieferte keine brauchbaren Termine für heute oder morgen. Neue wichtige Mails und offene Aufgaben konnte ich hier nicht abrufen; offene Punkte sind daher unklar.";
        let two = "Für Köln ist die Wetterkarte da. Outlooks Kalenderabruf lieferte keine passenden Termine. Aufgaben konnte ich wegen fehlender Aufgabenlisten-ID nicht lesen; Mebis ist nicht erreichbar.";
        for text in [one, two] {
            assert!(ask(text, &["plugin"]).contains(card), "{text}");
            assert!(ask(text, &["plugin"]).contains(missing), "{text}");
            assert!(!ask(text, &["plugin", "show"]).contains(card), "{text}");
        }
        let three = ask("Für Köln ist die aktuelle Wetterkarte da.", &["show"]);
        assert!(three.contains(unread) && !three.contains(card), "{three}");
    }

    #[test]
    fn a_whole_result_and_other_routines_are_not_asked() {
        for whole in [
            "Heute um 9 Uhr Zahnarzt, zwei neue Mails, 4 bis 7 °C.",
            "**Mails:** Ein Versand ist fehlgeschlagen, bei Vinted kannst du ein Problem melden. Heute 8 °C.",
        ] {
            assert_eq!(left_out(ORDER, whole, &["plugin"]), None, "{whole}");
        }
        for text in ["Heute 12 Grad.", "Die Seite war nicht erreichbar."] {
            assert_eq!(left_out("Schau nach dem Preis", text, &[]), None);
        }
        let refused = "Den Preis konnte ich nicht abrufen.";
        assert!(left_out("Schau nach dem Preis", refused, &[]).is_some());
        assert_eq!(left_out("Schau nach dem Preis", refused, &["plugin"]), None);
    }
}
