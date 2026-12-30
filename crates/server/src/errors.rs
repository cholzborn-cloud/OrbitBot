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
    /// The credit of the user's API key, account or workspace is used up, or their own spending cap
    /// is reached; it does not come back by itself.
    NoCredit,
    /// The computer the Orbi works on could not be prepared or reached.
    Computer,
    /// The Orbi's computer is a container and Docker does not answer.
    DockerOff,
    /// The Orbi's computer is another machine (SSH) and that does not answer.
    MachineOff,
    /// No room left on the disk, so the computer cannot start or write.
    DiskFull,
    /// Straight on a Mac: the app this server came with is no longer where it was.
    AppMoved,
    Unknown,
    /// Straight on a Mac: the path of the data folder is too long for the sandbox.
    PathTooLong,
    /// The program used a tool without its approval hook, so the run was ended.
    Unchecked,
    /// Straight on a Mac: the watcher ended the Orbi because it used too much of the Mac.
    TooMuch,
}

/// The text `on_mac.rs` puts in front of `Kind::AppMoved`.
pub const APP_MOVED: &str = "the OrbitBot app was moved";

/// How `seatbelt.rs` begins when its watcher ended an Orbi that used too much of the Mac.
pub const TOO_MUCH: &str = "Dieser Orbi hat zu viel von deinem Mac gebraucht";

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

/// "Your credit is used up" or "your spending cap is reached", word for word: Codex (and OpenAI's
/// code behind it) and Claude Code. Nothing wider: a quota that comes back by itself is worded
/// almost the same ("You exceeded your current quota, please check your plan and billing details")
/// and is a pause. So are the extra credits of a Claude account when it names their return
/// ("You're out of usage credits · resets 3:36pm").
pub fn out_of_credit(lower: &str) -> bool {
    let refilled_by_hand = any(lower, &["out of usage credits", "monthly spend limit"]);
    if refilled_by_hand && !lower.contains("resets") {
        return true;
    }
    any(
        lower,
        &[
            "quota exceeded. check your plan and billing details",
            "insufficient_quota",
            "credit balance is too low",
            "workspace is out of credits",
            "hit your spend cap",
        ],
    )
}

/// How `seatbelt.rs` begins when the folder of OrbitBot on a Mac has too long a path.
pub const PATH_TOO_LONG: &str = "Der Ordner von OrbitBot hat einen zu langen Namen";

/// Claude Code gave up before its session began, because the settings of the account's
/// organization had not arrived yet (a slow line or a busy Mac). It is ready a moment later.
pub fn not_ready_yet(errors: &[String]) -> bool {
    errors.iter().any(|e| {
        let e = e.to_lowercase();
        e.contains("still loading your organization's settings")
    })
}

/// The kind of failure the error texts of a run describe. The first match wins, from the most
/// specific to the least.
pub fn classify(errors: &[String]) -> Kind {
    // OrbitBot ended the run itself: what the program says after that does not matter.
    if errors.iter().any(|e| e == crate::adapters::UNCHECKED) {
        return Kind::Unchecked;
    }
    // Also ended by OrbitBot: the killed program only reports the signal.
    if errors.iter().any(|e| e.contains(TOO_MUCH)) {
        return Kind::TooMuch;
    }
    if auth::looks_like_auth_failure(errors.iter().map(String::as_str)) {
        return Kind::Auth;
    }
    let texts: Vec<String> = errors.iter().map(|e| e.to_lowercase()).collect();
    let is = |check: &dyn Fn(&str) -> bool| texts.iter().any(|t| check(t));
    if is(&|t| t.contains(&APP_MOVED.to_lowercase())) {
        return Kind::AppMoved;
    }
    // For good, so never "try again in a minute": the sandbox of a Mac cannot use so long a path.
    if is(&|t| t.contains(&PATH_TOO_LONG.to_lowercase())) {
        return Kind::PathTooLong;
    }
    // Before the next: "couldn't prepare the computer: ... no space left on device".
    if texts.iter().any(|t| crate::image::says_disk_full(t)) {
        return Kind::DiskFull;
    }
    // Docker and SSH say themselves why the computer is not there.
    if is(&|t| {
        any(
            t,
            &[
                "cannot connect to the docker daemon",
                "trying to connect to the docker",
            ],
        )
    }) {
        return Kind::DockerOff;
    }
    if is(&|t| any(t, &["ssh: connect to host", "ssh: could not resolve"])) {
        return Kind::MachineOff;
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
    } else if is(&out_of_credit) {
        Kind::NoCredit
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
                    // Claude Code, Codex with a ChatGPT account, Cursor.
                    "issue with the selected model",
                    "model is not supported",
                    "cannot use this model",
                    // Claude Code: this account has the long context only for extra money.
                    "credits required for 1m context",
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
                // Claude Code and Codex without internet.
                "unable to connect to api. check your internet",
                "error sending request for url",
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
/// another model) or `retry` (try again). No raw text from the harness is ever part of it.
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
            format!("Das gewählte Modell gibt es bei {name} nicht (mehr). Wähl unten im Chat ein anderes."),
            format!("The chosen model does not exist (any more) at {name}. Choose another one at the bottom of the chat."),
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
            "Der Computer, auf dem ich arbeite, ist gerade nicht erreichbar. Versuch es in einer Minute noch einmal.".to_string(),
            "The computer I work on cannot be reached right now. Try again in a minute.".to_string(),
            "retry",
        ),
        Kind::DockerOff => (
            "Docker läuft nicht, deshalb komme ich nicht an meinen Computer. Starte Docker und versuch es noch einmal.".to_string(),
            "Docker is not running, so I cannot reach my computer. Start Docker, then try again.".to_string(),
            "retry",
        ),
        Kind::MachineOff => (
            "Der Arbeitsrechner ist nicht erreichbar. Prüf, ob er eingeschaltet und im Netz ist, und versuch es noch einmal.".to_string(),
            "The work computer cannot be reached. Check that it is switched on and online, then try again.".to_string(),
            "retry",
        ),
        Kind::DiskFull => (
            "Auf dem Server ist kein Platz mehr, deshalb komme ich nicht an meinen Computer. Lösche große Dateien oder gib dem Server mehr Speicher und versuch es noch einmal.".to_string(),
            "There is no room left on the server, so I cannot reach my computer. Delete large files or give the server more storage, then try again.".to_string(),
            "retry",
        ),
        Kind::NoCredit => (
            format!("Das Guthaben für {name} ist aufgebraucht. Lade es beim Anbieter auf und versuch es noch einmal."),
            format!("The credit for {name} is used up. Top it up at the provider and try again."),
            "retry",
        ),
        Kind::AppMoved => (
            "OrbitBot wurde verschoben. Beende es und öffne es neu, dann mache ich weiter.".to_string(),
            "OrbitBot was moved. Quit it and open it again, then I can go on.".to_string(),
            "retry",
        ),
        Kind::PathTooLong => (
            "Auf diesem Mac kann ich nicht arbeiten: Der Ordner von OrbitBot liegt zu tief, sein Pfad ist zu lang. Warten hilft nicht. Nötig ist ein kürzerer Ort oder ein Benutzer mit kürzerem Namen, oder du nutzt einen eigenen Server.".to_string(),
            "I cannot work on this Mac: the folder of OrbitBot lies too deep, its path is too long. Waiting does not help. It needs a shorter place or a user with a shorter name, or use a server of your own.".to_string(),
            "retry",
        ),
        Kind::Unchecked => (
            format!("Ich habe zur Sicherheit angehalten: {name} hat einen Schritt ausgeführt, ohne dass OrbitBot ihn vorher prüfen konnte. Schau kurz nach, was schon geschehen ist. Aktualisiere {name} oder wähl unten im Chat ein anderes Programm."),
            format!("I stopped to be safe: {name} took a step before OrbitBot could check it. Have a quick look at what already happened. Update {name} or choose another program at the bottom of the chat."),
            "model",
        ),
        Kind::TooMuch => (
            "Ich habe zu viel von deinem Mac gebraucht, deshalb hat OrbitBot meine Programme beendet. Teil den Auftrag in kleinere Schritte.".to_string(),
            "I used too much of your Mac, so OrbitBot ended my programs. Split the task into smaller steps.".to_string(),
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

/// `Kind::Auth` for a program that runs with the user's own API key: signing in again would not help.
pub fn key_rejected(harness: &str, english: bool) -> (String, &'static str) {
    let name = auth::display_name(harness);
    let line = if english {
        format!(
            "The API key for {name} was rejected. Enter a new one under Settings → Programs, then try again."
        )
    } else {
        format!(
            "Der API-Schlüssel für {name} wurde abgelehnt. Trag unter Einstellungen → Programme einen neuen ein und versuch es dann noch einmal."
        )
    };
    (line, "key")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> Kind {
        classify(&[text.to_string()])
    }

    #[test]
    fn a_path_too_long_for_the_mac_is_named_and_not_told_to_wait() {
        let text = "Der Computer ist nicht erreichbar: Der Ordner von OrbitBot hat einen zu langen Namen: /Users/x/y";
        let (line, _) = shown(kind(text), "claude", false);
        assert!(line.contains("Pfad ist zu lang"), "{line}");
        assert!(!line.contains("in einer Minute"), "{line}");
    }

    #[test]
    fn a_full_disk_is_named_also_when_the_computer_could_not_be_prepared() {
        let text = "couldn't prepare the computer: docker: failed to extract layer: write /x: no space left on device";
        assert_eq!(kind(text), Kind::DiskFull);
        let (line, _) = shown(Kind::DiskFull, "claude", false);
        assert!(
            line.starts_with("Auf dem Server ist kein Platz mehr"),
            "{line}"
        );
    }

    #[test]
    fn real_harness_texts_map_to_their_kind() {
        let table = [
            ("Invalid API key", Kind::Auth),
            ("OAuth session expired", Kind::Auth),
            // Codex 0.177.4: a deleted key, and a login that was signed out or revoked elsewhere.
            (
                "unexpected status 401 Unauthorized: Incorrect API key provided: sk-x., url: https://api.openai.com/v1/responses",
                Kind::Auth,
            ),
            (
                "Your access token could not be refreshed because your refresh token was revoked. Please log out and sign in again.",
                Kind::Auth,
            ),
            (
                "Your access token could not be refreshed. Please log out and sign in again.",
                Kind::Auth,
            ),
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
            (
                "There's an issue with the selected model (claude-sonnet-4-6). It may not exist or you may not have access to it. Run --model to pick a different model.",
                Kind::ModelNotFound,
            ),
            (
                "The 'gpt-6.2-sol' model is not supported when using Codex with a ChatGPT account.",
                Kind::ModelNotFound,
            ),
            (
                "Cannot use this model: x. Available models: auto, gpt-6.2",
                Kind::ModelNotFound,
            ),
            // The model is there, it only cannot do this.
            ("image input is not supported by this model", Kind::Unknown),
            (
                "Quota exceeded. Check your plan and billing details.",
                Kind::NoCredit,
            ),
            ("Credit balance is too low", Kind::NoCredit),
            // Claude Code 2.1.347.
            ("You're out of usage credits", Kind::NoCredit),
            ("Your organization is out of usage credits.", Kind::NoCredit),
            ("You've hit your monthly spend limit", Kind::NoCredit),
            (
                "API Error: Usage credits required for 1M context · turn on usage credits at https://claude.ai/settings/usage (they take effect in a new session), or use --model to switch to standard context",
                Kind::ModelNotFound,
            ),
            // Codex 0.177.4 in a ChatGPT workspace.
            (
                "Your workspace is out of credits. Add credits to continue.",
                Kind::NoCredit,
            ),
            (
                "Your workspace is out of credits. Ask your workspace owner to refill in order to continue.",
                Kind::NoCredit,
            ),
            (
                "You hit your spend cap set in your workspace. Increase your spend cap to continue.",
                Kind::NoCredit,
            ),
            (
                "You hit your spend cap set by the owner of your workspace.",
                Kind::NoCredit,
            ),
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

    /// "Try again in a minute" helps with none of these: Docker is off, the work computer is off,
    /// there is no internet. The error says so itself.
    #[test]
    fn a_known_reason_is_named_instead_of_cannot_be_reached() {
        let line = |error: &str| shown(kind(error), "claude", false).0;
        for error in [
            "Der Computer ist nicht erreichbar: Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?",
            "couldn't prepare the computer: error during connect: trying to connect to the docker daemon socket",
        ] {
            assert!(
                line(error).starts_with("Docker läuft nicht"),
                "{}",
                line(error)
            );
        }
        for error in [
            "Der Computer ist nicht erreichbar: ssh: connect to host box port 22: Operation timed out",
            "Der Computer ist nicht erreichbar: ssh: Could not resolve hostname x",
        ] {
            assert!(
                line(error).starts_with("Der Arbeitsrechner ist nicht erreichbar"),
                "{}",
                line(error)
            );
        }
        for error in [
            "API Error: Unable to connect to API. Check your internet connection",
            "stream disconnected before completion: error sending request for url (https://api.openai.com/v1/responses)",
        ] {
            assert_eq!(kind(error), Kind::Network, "{error}");
        }
        // Without such a sign nothing is claimed.
        assert_eq!(
            kind("Der Computer ist nicht erreichbar: ssh failed"),
            Kind::Computer
        );
    }

    #[test]
    fn own_prefixes_win_over_quoted_provider_texts() {
        assert_eq!(
            kind("Der Computer ist nicht erreichbar: ssh: Could not resolve hostname x"),
            Kind::MachineOff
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
            Kind::NoCredit,
            Kind::Computer,
            Kind::DockerOff,
            Kind::MachineOff,
            Kind::AppMoved,
            Kind::TooMuch,
            Kind::Unknown,
        ] {
            let (german, fix) = shown(kind, "claude", false);
            let (english, same_fix) = shown(kind, "claude", true);
            assert!(!german.is_empty() && !english.is_empty());
            assert_ne!(german, english, "{kind:?}");
            assert_eq!(fix, same_fix);
            assert!(["login", "model", "retry"].contains(&fix));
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
                // The only place in the settings a line may name is the page with the programs.
                assert!(
                    kind == Kind::Auth
                        || !text.contains("Einstellungen")
                            && !text.to_lowercase().contains("settings"),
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
