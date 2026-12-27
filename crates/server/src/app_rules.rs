//! "Bei diesen Apps immer fragen": an "Erst fragen" rule with a text of its own names an app (or a
//! person, a tool). It holds for every step that touches it, whatever the step's reason is.

use serde_json::Value;

use crate::App;
use crate::approvals::{self, Risk, RiskReason};

/// One name in each language an app shows, and the one its commands use.
const ALIASES: [(&str, &str); 11] = [
    ("notizen", "notes"),
    ("kalender", "calendar"),
    ("erinnerungen", "reminders"),
    ("nachrichten", "messages"),
    ("musik", "music"),
    ("karten", "maps"),
    ("fotos", "photos"),
    ("kontakte", "contacts"),
    ("systemeinstellungen", "systemsettings"),
    ("googlemail", "gmail"),
    ("googlekalender", "googlecalendar"),
];

/// Letters and digits only: "Google Calendar" is GOOGLECALENDAR_….
pub(crate) fn key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `haystack` (a card's words, a tool's name, an app's name) is about what the rule names.
pub(crate) fn names_app(haystack: &str, rule: &str) -> bool {
    let rule = rule.trim().to_lowercase();
    if rule.is_empty() {
        return false;
    }
    if haystack.to_lowercase().contains(&rule) {
        return true;
    }
    // A path or an address is meant as written.
    let name = key(&rule);
    if name.chars().count() < 3 || rule.contains(['/', '.', '@']) {
        return false;
    }
    let haystack = key(haystack);
    haystack.contains(&name)
        || ALIASES.iter().any(|(one, other)| {
            (name == *one && haystack.contains(other)) || (name == *other && haystack.contains(one))
        })
}

/// The apps a call names, as far as they can be told: the tool itself, `application "Mail"`,
/// `open -a Mail`, `Mail.app`.
pub(crate) fn apps_of(tool: &str, input: &Value) -> Vec<String> {
    if tool.starts_with("mcp__") {
        return vec![tool.to_string()];
    }
    input["command"].as_str().map(apps_in).unwrap_or_default()
}

pub(crate) fn apps_in(command: &str) -> Vec<String> {
    let mut apps = Vec::new();
    // AppleScript has many ways to say which app, and ignores case: a script or an `open` counts
    // as a whole too. One card too many is the safe side.
    let lower = command.to_lowercase();
    if lower.contains("osascript")
        || lower
            .split(&[' ', ';', '&', '|', '/'][..])
            .any(|w| w == "open")
    {
        apps.push(command.to_string());
    }
    for before in ["application ", "app id ", "process ", "app "] {
        for rest in command.split(before).skip(1) {
            let rest = rest.trim_start().trim_start_matches("id ");
            if let Some(quoted) = rest.trim_start_matches('\\').strip_prefix('"')
                && let Some(name) = quoted.split('"').next()
            {
                apps.push(name.trim_end_matches('\\').to_string());
            }
        }
    }
    for flag in ["open -a ", "open -b ", "open -na "] {
        for rest in command.split(flag).skip(1) {
            let rest = rest.trim_start();
            let name = match rest.chars().next() {
                Some(quote @ ('"' | '\'')) => rest[1..].split(quote).next(),
                _ => rest.split([' ', ';', '&', '|']).next(),
            };
            apps.extend(name.map(str::to_string));
        }
    }
    // Every piece before a ".app" ends in the app's name.
    let mut pieces: Vec<_> = command.split(".app").collect();
    pieces.pop();
    for before in pieces {
        apps.extend(before.rsplit(['/', '"', '\'']).next().map(str::to_string));
    }
    apps.retain(|app| !app.trim().is_empty());
    apps
}

impl App {
    /// The text of an "Erst fragen" rule that names one of `apps`.
    pub(crate) fn app_rule(&self, bot_id: &str, apps: &[String]) -> Option<String> {
        let mut rules = self.db.approval_rules();
        rules.retain(|rule| rule.bot_id.as_deref().is_none_or(|bot| bot == bot_id));
        rules
            .iter()
            .filter(|rule| rule.mode == "ask" && !crate::runner::lifted(rule, &rules))
            .filter_map(|rule| rule.contains.clone())
            .find(|text| apps.iter().any(|app| names_app(app, text)))
    }

    /// Whether an "Erst fragen" rule with a text of its own holds for this card: "Immer erlauben"
    /// cannot lift it, so it is not offered.
    pub(crate) fn named_ask_rule(&self, bot_id: &str, card: &str) -> bool {
        self.app_rule(bot_id, &[card.to_string()]).is_some()
    }

    /// `risk` with the card a rule for one of these apps asks for, also for a step that would ask
    /// nobody by itself. `step` says what is about to happen. `ui`: a click or a key, whose yes
    /// counts for that one call only.
    pub(crate) fn named_app_risk(
        &self,
        bot_id: &str,
        apps: &[String],
        risk: Risk,
        step: &str,
        ui: bool,
    ) -> Risk {
        let Some(rule) = self.app_rule(bot_id, apps) else {
            return risk;
        };
        // The card may already name it.
        if self.ask_rule_at(bot_id, &risk).is_some() {
            return risk;
        }
        let step = self.vault.mask(step.trim());
        let short: String = step.chars().take(200).collect();
        let kind = match ui {
            true => format!("mac_ui:app_rule:{rule}"),
            false => format!("app_rule:{rule}"),
        };
        approvals::merge([
            risk,
            Risk::Ask {
                reason: RiskReason::Permanent,
                kind,
                text: format!("Schritt mit {rule}: {short}"),
                detail: Some(step),
            },
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_name_is_found_however_it_is_written() {
        for (haystack, rule) in [
            (
                "mcp__composio__GOOGLECALENDAR_DELETE_EVENT",
                "Google Calendar",
            ),
            ("mcp__composio__GMAIL_SEND_EMAIL", "gmail"),
            ("mcp__composio__GMAIL_SEND_EMAIL", "Google Mail"),
            ("Messages", "Nachrichten"),
            ("Notizen", "Notes"),
        ] {
            assert!(names_app(haystack, rule), "{haystack} {rule}");
        }
        assert!(!names_app("mcp__composio__SLACK_SEND_MESSAGE", "Gmail"));
        assert!(!names_app("/home/a/x", "~/"));
        assert_eq!(
            apps_in(r#"osascript -e 'tell application "Notes" to get name of notes'"#),
            [
                r#"osascript -e 'tell application "Notes" to get name of notes'"#,
                "Notes"
            ]
        );
        for command in [
            r#"osascript -e 'tell app "Notes" to count notes'"#,
            r#"osascript -e "tell app \"Notes\" to count notes""#,
            r#"osascript -l JavaScript -e 'Application("Notes").notes.length'"#,
            r#"osascript -e 'Tell Application "notes" to count notes'"#,
            "open -g -a Notes",
        ] {
            assert!(
                apps_in(command).iter().any(|app| names_app(app, "Notizen")),
                "{command}"
            );
        }
        assert!(apps_in("cat release_notes.md").is_empty());
        assert!(apps_in("open -a 'Google Chrome' x").contains(&"Google Chrome".to_string()));
        assert_eq!(
            apps_in("/Applications/Mail.app/Contents/MacOS/Mail"),
            ["Mail"]
        );
    }

    /// The setting says "every step with this app is asked first": in every mode, for sending,
    /// deleting and publishing too, and no "Immer erlauben" undoes it.
    #[tokio::test]
    async fn an_app_rule_holds_for_every_step_in_every_mode() {
        use crate::approval_review::ApprovalMode;
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        for name in ["Gmail", "Google Calendar", "Notizen"] {
            app.db
                .add_approval_rule("dauerhaft", "ask", None, Some(name))
                .unwrap();
        }
        // What an "Immer erlauben" on some card stores.
        for reason in ["dauerhaft", "system"] {
            app.db
                .add_approval_rule(reason, "allow", None, None)
                .unwrap();
        }
        let send = app.plugin_risk(&bot.id, "GMAIL_SEND_EMAIL", &json!({"to": "a@example.com"}));
        let delete = app.plugin_risk(&bot.id, "GOOGLECALENDAR_DELETE_EVENT", &json!({"id": "1"}));
        let read = app.plugin_risk(&bot.id, "GMAIL_FETCH_EMAILS", &json!({}));
        let command = r#"osascript -e 'tell application "Notes" to get name of every note'"#;
        let script = app.named_app_risk(&bot.id, &apps_in(command), Risk::Free, command, false);
        for mode in [ApprovalMode::Ask, ApprovalMode::Auto, ApprovalMode::All] {
            app.db.set_new_approval_mode(&bot.id, mode).unwrap();
            for risk in [&send, &delete, &read, &script] {
                assert!(
                    app.ask_rule_at(&bot.id, risk).is_some(),
                    "{mode:?} {risk:?}"
                );
                assert!(
                    app.allowed_without_card(&bot.id, risk, "Schick die Mail")
                        .is_none(),
                    "{mode:?} {risk:?}"
                );
                assert!(
                    !app.mode_allows_showing(&bot.id, risk, "").await,
                    "{mode:?}"
                );
            }
        }
        // A click: its yes is never taken up by the next one.
        let click = app.named_app_risk(&bot.id, &["Notes".into()], Risk::Free, "click", true);
        assert!(matches!(&click, Risk::Ask { kind, .. } if crate::runner::acts_on_screen(kind)));
        let slack = app.plugin_risk(&bot.id, "SLACK_SEND_MESSAGE", &json!({"text": "hi"}));
        assert!(app.ask_rule_at(&bot.id, &slack).is_none());
    }
}
