//! Best-effort click guard for the Orbi's browser (step 7, P0-1, ADR 29 D21).
//!
//! A click on the shop's final button (the §312j wording: "zahlungspflichtig bestellen",
//! "jetzt kaufen" …) must go through `botctl order`, the server-built money card. This reads
//! the text of `agent-browser` and `botctl browser` commands for that wording.
//!
//! What it cannot see, on purpose written down here:
//! - `click @e5` and every other `@eN` reference: the number says nothing about the button
//!   and the classifier has no page. They are judged Free.
//! - Raw variants (`agent-browser` called through a script, a different tool, `botctl screen
//!   click X Y` on the X11 screen). The Orbi can bypass the guard; ADR 29 D21 accepts that.
//! - Steps the command text does not hold: `agent-browser batch < steps.json` (a file), a
//!   `focus` in one shell call and `press Enter` in the next, encoded or generated text.
//! - Over-asks, accepted: "Weiter zum Bezahlen" (an intermediate step) asks once, because
//!   "bezahlen" is on the list, and so does any `batch`/`mcp` call whose text carries the wording.
//!
//! The whole command is read too (`buys_whole`): `agent-browser batch` with the steps on stdin
//! (pipe or heredoc), `agent-browser mcp call …`, and `focus`/`hover` of the button followed by
//! `press Enter` in the same command.

use super::{ActionPart, Money, Risk, ask};

/// The Kaufen-Knopf wording, lowercase. Single words are matched at a word start only, so
/// "einkaufen" and "verkaufen" do not count.
const WORDING: &[&str] = &[
    "zahlungspflichtig bestellen",
    "jetzt kaufen",
    "kaufen",
    "bezahlen",
    "kostenpflichtig",
    "place order",
    "buy now",
    "pay now",
    "complete purchase",
    "zahlungspflichtig",
    "jetzt buchen",
    "verbindlich buchen",
    "kostenpflichtig buchen",
    "book now",
    "confirm and pay",
    "kauf abschließen",
    "bestellung abschicken",
    "jetzt zahlen",
    "jetzt bestellen",
    "bestellung aufgeben",
    "bestellung absenden",
    "bestellung abschließen",
    "place your order",
    "complete order",
    "complete payment",
    "submit order",
    "submit payment",
];

/// The `agent-browser` verbs that press something or run code. `find … click` is a `find`; `download`
/// clicks its link.
const ACTIONS: &[&str] = &[
    "click", "dblclick", "tap", "press", "key", "keydown", "keyup", "eval", "evaluate", "find",
    "batch", "submit", "mouse", "download",
];

/// Whether the `agent-browser` arguments click, press or run something that carries the
/// buy-button wording.
pub(super) fn buys(tokens: &[&str]) -> bool {
    let Some(at) = tokens.iter().position(|token| ACTIONS.contains(token)) else {
        return false;
    };
    let rest = &tokens[at + 1..];
    // `find text "Kaufen" hover` only looks: it has to click.
    if tokens[at] == "find" && !rest.contains(&"click") {
        return false;
    }
    let text = rest.join(" ").to_lowercase();
    has_wording(&text)
}

/// The whole shell command, for the forms whose steps are not in the arguments: `batch` read
/// from stdin (pipe or heredoc), `mcp call`, and a focus on the button followed by `press Enter`.
pub(super) fn buys_whole(command: &str) -> bool {
    let lower = command.to_lowercase();
    if !lower.contains("agent-browser") {
        return false;
    }
    let words: Vec<&str> = lower
        .split(|ch: char| ch.is_whitespace() || "|;&'\"".contains(ch))
        .filter(|word| !word.is_empty())
        .collect();
    if (words.contains(&"batch") || words.contains(&"mcp")) && has_wording(&lower) {
        return true;
    }
    let enter = words.windows(2).any(|pair| {
        matches!(pair[0], "press" | "key" | "keydown" | "keyup")
            && matches!(pair[1], "enter" | "return")
    });
    enter
        && lower.split(['&', '|', ';', '\n']).any(|part| {
            part.contains("agent-browser")
                && ["focus", "hover", "scrollintoview", "find", "check"]
                    .iter()
                    .any(|verb| part.split_whitespace().any(|word| word == *verb))
                && has_wording(part)
        })
}

fn has_wording(text: &str) -> bool {
    WORDING.iter().any(|phrase| {
        text.match_indices(phrase)
            .any(|(at, _)| !text[..at].chars().last().is_some_and(char::is_alphabetic))
    })
}

/// The text the card shows, in plain words for the user. The hint for the Orbi (`botctl order`)
/// belongs to the einkaufen prompt module, not to this card.
pub(super) const REFUSAL: &str = "Will im Browser einen Kauf-Knopf drücken";

/// The risk of an `agent-browser` call (the words after `agent-browser` or `botctl browser`).
pub fn classify_browser(tokens: &[&str]) -> Risk {
    if !buys(tokens) {
        return Risk::Free;
    }
    ask(
        Money,
        "browser_buy",
        format!("{REFUSAL}: {}", tokens.join(" ")),
        None,
        vec![ActionPart::new(Money, vec![])],
    )
}
