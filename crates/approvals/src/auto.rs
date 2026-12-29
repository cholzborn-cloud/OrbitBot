//! What the approval mode "Auto" makes of a risk (ADR 33). Kept with the rules, so that the table in
//! `tests_auto` measures the verdict the server uses.

use crate::{Risk, RiskReason};

/// What mode `auto` does with an action that would get a card in `ask` (ADR 33, amended 0.5.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auto {
    /// The user decides: nothing but their own words or an earlier card waives it.
    Card,
    /// Ordinary work: no card and no reviewer.
    Free,
    /// The reviewer refuses only what is clearly harmful.
    Review,
}

/// Cards stay for money (`must_ask`), deleting for good, publishing, login details that leave the
/// computer and a saved login on a foreign site; the user's "Erst fragen" rules come before all of
/// this. Sending to others goes to the reviewer, which refuses what the user did not ask for.
pub fn auto_verdict(risk: &Risk) -> Auto {
    // What is replaced without a copy is lost: that keeps its card.
    if crate::cannot_keep(risk) {
        return Auto::Card;
    }
    let verdict = verdict_of_reasons(risk);
    // What shows only when the command runs: the reviewer looks at it.
    match verdict {
        Auto::Free if crate::is_unsure(risk) => Auto::Review,
        _ => verdict,
    }
}

fn verdict_of_reasons(risk: &Risk) -> Auto {
    let Risk::Ask { kind, .. } = risk else {
        return Auto::Free;
    };
    if crate::private::sends_logins(risk) || kind == "login" {
        return Auto::Card;
    }
    let mut reasons = crate::risk_reasons(risk);
    // Replacing one of the user's own files is changing it, not deleting it. A real deletion
    // beside it (`+`) stays one.
    if kind.starts_with("mac_overwrite:") && !kind.ends_with('+') {
        reasons.retain(|reason| *reason != RiskReason::Delete);
    }
    let publishes = reasons.contains(&RiskReason::Publish) && !kind.ends_with("|private");
    if reasons.contains(&RiskReason::Money) || reasons.contains(&RiskReason::Delete) || publishes {
        return Auto::Card;
    }
    let sends = reasons.contains(&RiskReason::Message);
    // A way out of the Mac sandbox that nobody can read ahead and a change to the app itself or to
    // accounts get a quick look. A login from 1Password on its own website is filled like one from
    // the vault (`login_own`): it does not leave for a stranger.
    // Another Orbi's request that a worker carries out is looked at too (the confused deputy).
    let looked_at = kind.starts_with(crate::ESCAPE_KIND)
        || crate::private::is_private_load(risk)
        || kind.starts_with("relay:")
        || kind == "app"
        || kind.starts_with("mac_ui:") && reasons.contains(&RiskReason::System);
    match sends || looked_at {
        true => Auto::Review,
        false => Auto::Free,
    }
}

/// What the things in the names of tools are called, in the user's words.
const THINGS: &[(&[&str], &[&str])] = &[
    (
        &["event", "events", "calendar"],
        &[
            "termin",
            "termine",
            "event",
            "events",
            "meeting",
            "besprechung",
        ],
    ),
    (
        &["task", "tasks", "todo", "item"],
        &[
            "aufgabe", "aufgaben", "task", "tasks", "todo", "to-do", "todos", "eintrag",
        ],
    ),
    (
        &["message", "messages", "email", "emails", "mail", "thread"],
        &[
            "mail",
            "mails",
            "e-mail",
            "e-mails",
            "email",
            "emails",
            "nachricht",
            "nachrichten",
            "message",
            "messages",
        ],
    ),
    (
        &["draft", "drafts"],
        &["entwurf", "entwürfe", "draft", "drafts"],
    ),
    (
        &["file", "files", "document", "folder"],
        &[
            "datei",
            "dateien",
            "dokument",
            "dokumente",
            "ordner",
            "file",
            "files",
            "folder",
            "document",
        ],
    ),
    (
        &["page", "pages", "block", "note", "notes"],
        &[
            "seite",
            "seiten",
            "notiz",
            "notizen",
            "page",
            "note",
            "abschnitt",
        ],
    ),
    (
        &["comment", "comments"],
        &["kommentar", "kommentare", "comment", "comments"],
    ),
    (&["label", "labels"], &["label", "labels"]),
    (
        &["post", "posts", "tweet", "video"],
        &[
            "beitrag",
            "beiträge",
            "post",
            "posts",
            "tweet",
            "tweets",
            "video",
        ],
    ),
];

/// Whether the user's own words order what a connected app deletes or publishes, by the kind of
/// thing: "Lösch den Termin beim Zahnarzt" for `GOOGLECALENDAR_DELETE_EVENT`. The call names only a
/// number, so this waives nothing: in "Auto" the reviewer looks at it instead of a card. Never for a
/// tool that takes many things at once, and never with a "nicht" in the same sentence.
pub fn orders_the_thing(said: &str, risk: &Risk) -> bool {
    let Risk::Ask { reason, kind, .. } = risk else {
        return false;
    };
    let app = kind.starts_with("mcp__") || kind.starts_with("connector:");
    if !app
        || !matches!(reason, RiskReason::Delete | RiskReason::Publish)
        // `DELETE_MESSAGE` only names the message; one that sends as well does more than was ordered.
        || !crate::reasons_within(risk, &[*reason, RiskReason::Message])
    {
        return false;
    }
    let name = kind.rsplit("__").next().unwrap_or(kind);
    let words = crate::connector::name_words(name);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    if has(crate::connector::SENDING_VERBS)
        || has(&[
            "batch", "bulk", "all", "many", "multiple", "clear", "empty", "sql",
        ])
    {
        return false;
    }
    // The thing itself has to be what is ordered: "Kann ich den Termin löschen?" only asks.
    if crate::needs_order(*reason) {
        let orders = crate::ordered(said, *reason);
        let whole = crate::normalize_said(&crate::said::own_lines(said));
        let mut at = 0;
        let ordered = whole.split(' ').any(|word| {
            let here = at;
            at += word.len() + 1;
            word.split(|ch: char| !ch.is_alphanumeric() && ch != '-')
                .any(|word| {
                    THINGS
                        .iter()
                        .any(|(things, names)| has(things) && names.contains(&word))
                })
                && orders.covers(here)
        });
        if !ordered {
            return false;
        }
    }
    let text = crate::said::own_lines(said).to_lowercase();
    text.split(['.', '!', '?', ';', '\n']).any(|sentence| {
        let said_thing = |names: &[&str]| {
            sentence
                .split(|ch: char| !ch.is_alphanumeric() && ch != '-')
                .any(|word| names.contains(&word))
        };
        crate::said_reason(sentence, *reason)
            && !crate::negated(sentence)
            && THINGS
                .iter()
                .any(|(things, names)| has(things) && said_thing(names))
    })
}
