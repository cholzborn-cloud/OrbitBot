//! What a failed run means in plain words. The harnesses report raw texts ("overloaded_error",
//! "ECONNRESET", "exited with exit status: 1"); the chat gets one calm line and a hint at the
//! fix, the raw text goes into the work log. Usage limits are not here: they are a pause
//! (`adapters::failure`).

use crate::auth;

/// What kind of trouble the error texts of one run describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The program has to sign in again.
    Auth,
    /// The provider is overloaded; it passes.
    Overloaded,
    /// The chosen model does not exist (any more) at the provider.
    ModelNotFound,
    /// The conversation no longer fits into the model's window.
    ContextTooLong,
    /// The connection to the provider broke off.
    Network,
    /// The computer the Orbi works on could not be prepared or reached.
    Computer,
    /// Straight on a Mac: the app this server came with is no longer where it was.
    AppMoved,
    Unknown,
}

/// The text `on_mac.rs` puts in front of `Kind::AppMoved`.
pub const APP_MOVED: &str = "the OrbitBot app was moved";

/// A status code as a word of its own ("529", not "15291" or "a529bc").
fn has_code(text: &str, code: &str) -> bool {
    text.match_indices(code).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + code.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

/// The kind of failure the error texts of a run describe. The first match wins, from the most
/// specific to the least.
pub fn classify(errors: &[String]) -> Kind {
    if auth::looks_like_auth_failure(errors.iter().map(String::as_str)) {
        return Kind::Auth;
    }
    let texts: Vec<String> = errors.iter().map(|e| e.to_lowercase()).collect();
    let is = |check: &dyn Fn(&str) -> bool| texts.iter().any(|t| check(t));
    if is(&|t| t.contains(&APP_MOVED.to_lowercase())) {
        return Kind::AppMoved;
    }
    // OrbitBot's own words win: their detail may quote a provider text ("503", "model not found").
    if is(&|t| {
        any(
            t,
            &[
                "couldn't prepare",
                "couldn't start",
                "der computer ist nicht erreichbar",
            ],
        )
    }) {
        Kind::Computer
    } else if is(&|t| {
        any(
            t,
            &[
                "context limit",
                "context window",
                "token limit",
                "prompt is too long",
                "context_length_exceeded",
            ],
        )
    }) {
        Kind::ContextTooLong
    } else if is(&|t| {
        t.contains("model")
            && any(
                t,
                &[
                    "not_found",
                    "not found",
                    "does not exist",
                    "unknown model",
                    "invalid model",
                ],
            )
    }) {
        Kind::ModelNotFound
    } else if is(&|t| {
        any(
            t,
            &[
                "overloaded",
                "service unavailable",
                "temporarily unavailable",
            ],
        ) || has_code(t, "529")
            || has_code(t, "503")
    }) {
        Kind::Overloaded
    } else if is(&|t| {
        any(
            t,
            &[
                "econnreset",
                "etimedout",
                "enotfound",
                "econnrefused",
                "fetch failed",
                "could not resolve host",
                "socket hang up",
                "connection reset",
                "network error",
            ],
        )
    }) {
        Kind::Network
    } else if is(&|t| t.contains("exited with")) {
        // The program itself ended badly: the least specific sign.
        Kind::Computer
    } else {
        Kind::Unknown
    }
}

/// The plain line for the chat and what fixes it: `login` (sign in again), `model` (choose
/// another model), `computer` (check the work environment) or `retry` (try again). No raw
/// text from the harness is ever part of it.
pub fn shown(kind: Kind, harness: &str, english: bool) -> (String, &'static str) {
    let name = auth::display_name(harness);
    let (german, en, fix) = match kind {
        Kind::Auth => (
            "Ich bin gerade abgemeldet. Melde mich unter Einstellungen → Programme kurz neu an.".to_string(),
            "I am signed out right now. Sign me in again briefly under Settings → Programs.".to_string(),
            "login",
        ),
        Kind::Overloaded => (
            format!("{name} ist gerade überlastet. Das liegt beim Anbieter und geht vorbei. Versuch es gleich noch einmal."),
            format!("{name} is overloaded right now. That is on the provider's side and it passes. Try again in a moment."),
            "retry",
        ),
        Kind::ModelNotFound => (
            format!("Das gewählte Modell gibt es bei {name} nicht (mehr). Wähl in den Einstellungen ein anderes."),
            format!("The chosen model does not exist (any more) at {name}. Choose another one in the settings."),
            "model",
        ),
        Kind::ContextTooLong => (
            "Das Gespräch ist für das Modell zu lang geworden. Schreib mir den Auftrag noch einmal, ich fange frisch an.".to_string(),
            "The conversation got too long for the model. Send me the order again and I will start fresh.".to_string(),
            "retry",
        ),
        Kind::Network => (
            format!("Die Verbindung zu {name} ist abgebrochen. Prüf kurz das Netz und versuch es noch einmal."),
            format!("The connection to {name} broke off. Check the network briefly and try again."),
            "retry",
        ),
        Kind::Computer => (
            "Der Computer, auf dem ich arbeite, ist gerade nicht erreichbar. Prüf unter Einstellungen → Arbeitsumgebung, ob er läuft.".to_string(),
            "The computer I work on cannot be reached right now. Check under Settings → Work environment that it is running.".to_string(),
            "computer",
        ),
        Kind::AppMoved => (
            "OrbitBot wurde verschoben. Beende es und öffne es neu, dann mache ich weiter.".to_string(),
            "OrbitBot was moved. Quit it and open it again, then I can go on.".to_string(),
            "retry",
        ),
        Kind::Unknown => (
            // The raw text is in the Orbi's work log (`botctl log`), which the app does not show:
            // the user asks the Orbi instead of looking for a place that is not there.
            "Das hat gerade nicht geklappt. Versuch es noch einmal. Klappt es wieder nicht, frag mich, woran es lag.".to_string(),
            "That did not work just now. Try again. If it fails again, ask me what went wrong.".to_string(),
            "retry",
        ),
    };
    (if english { en } else { german }, fix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> Kind {
        classify(&[text.to_string()])
    }

    #[test]
    fn real_harness_texts_map_to_their_kind() {
        let table = [
            ("Invalid API key", Kind::Auth),
            ("OAuth session expired", Kind::Auth),
            (
                "API Error: 529 {\"type\":\"overloaded_error\"}",
                Kind::Overloaded,
            ),
            ("503 Service Unavailable", Kind::Overloaded),
            (
                "{\"type\":\"not_found_error\",\"message\":\"model: claude-x\"}",
                Kind::ModelNotFound,
            ),
            ("The model `gpt-9` does not exist", Kind::ModelNotFound),
            ("Prompt is too long", Kind::ContextTooLong),
            ("context_length_exceeded", Kind::ContextTooLong),
            ("Context window limit reached", Kind::ContextTooLong),
            ("request to https://api failed: ECONNRESET", Kind::Network),
            ("TypeError: fetch failed", Kind::Network),
            ("getaddrinfo: Could not resolve host", Kind::Network),
            ("Couldn't prepare Claude Code: disk full", Kind::Computer),
            ("Couldn't start claude", Kind::Computer),
            ("claude exited with exit status: 1", Kind::Computer),
            (
                "Der Computer ist nicht erreichbar: ssh failed",
                Kind::Computer,
            ),
            (
                "Der Computer ist nicht erreichbar: the OrbitBot app was moved",
                Kind::AppMoved,
            ),
            ("something nobody has seen", Kind::Unknown),
        ];
        for (text, expected) in table {
            assert_eq!(kind(text), expected, "{text}");
        }
    }

    #[test]
    fn a_status_code_is_a_word_of_its_own() {
        assert_eq!(kind("took 15291 ms"), Kind::Unknown);
        assert_eq!(kind("HTTP 529"), Kind::Overloaded);
        assert_eq!(kind("session a529bc failed"), Kind::Unknown);
        assert_eq!(
            kind("id 3f503a1c-0000-4000-8000-529000000503"),
            Kind::Unknown
        );
        assert_eq!(kind("status=503."), Kind::Overloaded);
    }

    #[test]
    fn own_prefixes_win_over_quoted_provider_texts() {
        assert_eq!(
            kind("Der Computer ist nicht erreichbar: ssh: Could not resolve hostname x"),
            Kind::Computer
        );
        assert_eq!(
            kind("Couldn't start docker run: 503 Service Unavailable, model not found"),
            Kind::Computer
        );
    }

    #[test]
    fn every_kind_has_a_plain_line_in_both_languages_without_raw_text() {
        let raw = "RAW-DETAIL-9f3";
        for kind in [
            Kind::Auth,
            Kind::Overloaded,
            Kind::ModelNotFound,
            Kind::ContextTooLong,
            Kind::Network,
            Kind::Computer,
            Kind::AppMoved,
            Kind::Unknown,
        ] {
            let (german, fix) = shown(kind, "claude", false);
            let (english, same_fix) = shown(kind, "claude", true);
            assert!(!german.is_empty() && !english.is_empty());
            assert_ne!(german, english, "{kind:?}");
            assert_eq!(fix, same_fix);
            assert!(["login", "model", "computer", "retry"].contains(&fix));
            for text in [&german, &english] {
                assert!(
                    !text.contains(raw) && !text.contains("exited with"),
                    "{text}"
                );
                assert!(!text.contains("overloaded_error") && !text.contains("ECONN"));
                // The app has no work log view: no line may send the user looking for one.
                assert!(
                    !text.contains("Arbeitslog") && !text.contains("work log"),
                    "{text}"
                );
            }
        }
        assert!(
            shown(Kind::Auth, "codex", false)
                .0
                .starts_with("Ich bin gerade abgemeldet")
        );
        assert!(
            shown(Kind::Auth, "codex", true)
                .0
                .starts_with("I am signed out right now")
        );
    }

    #[test]
    fn usage_limits_are_a_pause_and_not_classified_here() {
        // `adapters::failure` turns them into `AgentEvent::Limit` before any error text exists.
        let text = "Claude AI usage limit reached|1796577182";
        let limit = crate::adapters::failure(text);
        assert!(matches!(limit, crate::adapters::AgentEvent::Limit { .. }));
        // Were the text ever to reach `classify`, it must not pass for anything but unknown.
        assert_eq!(kind(text), Kind::Unknown);
    }
}
