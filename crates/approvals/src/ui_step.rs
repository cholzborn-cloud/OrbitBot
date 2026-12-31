//! Judges one step of a batch on the Mac (`botctl mac steps`) by the **real** element the step
//! hits, never by what the Orbi says it is for. A step that is not `Free` never runs in a batch:
//! the batch stops before it and the Orbi does it alone, over the usual gate.
//!
//! [`classify_mac_ui_element`] judges a single call (`botctl mac ui`) by the real element with the
//! words of the usual gate: it makes a card only where these words make one.

use super::macrun::{UI_DELETE, UI_MONEY, UI_PUBLISH, UI_SEND};
use super::{Risk, RiskReason, ask, classify_mac_ui};
use serde_json::{Value, json};

/// What a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAct {
    Click,
    Type,
    Key,
    Scroll,
}

/// The element as the accessibility tree of the Mac names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiElement {
    /// `AXButton`, `AXTextField`, …
    pub role: String,
    pub subrole: String,
    pub name: String,
    /// What else the Mac calls it (title, description, help), when that differs from `name`. An
    /// arrow named "Pfeil nach oben" and described as "Nachricht senden" sends: every one of the
    /// names is judged and the strictest verdict counts.
    pub names: Vec<String>,
}

impl UiElement {
    /// Every name with a readable word, as written and as compared ([`words_of`]).
    fn labels(&self) -> Vec<(&str, String)> {
        std::iter::once(&self.name)
            .chain(&self.names)
            .map(|name| (name.trim(), words_of(name)))
            .filter(|(_, words)| !words.is_empty())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiVerdict {
    Free,
    /// Only alone and over the gate. A short German reason for the Orbi.
    Alone(&'static str),
}

use UiVerdict::{Alone, Free};

/// More words that spend money, next to those that make a card on their own.
const MONEY: &[&str] = &[
    "zahlen",
    "zahle",
    "zahlung",
    "kostenpflichtig",
    "order",
    "submit order",
    "buchen",
    "buche",
    "book",
    "reservieren",
    "reserve",
    "spenden",
    "spende",
    "donate",
    "aufladen",
    "top up",
    "upgrade",
    "upgraden",
    "mieten",
    "rent",
    "leihen",
    "ausleihen",
    "bieten",
    "gebot",
    "gebot abgeben",
    "angebot abgeben",
    "bid",
    "kasse",
    "abo",
    "verkaufen",
    "sell",
    "trade",
    "handeln",
    "apple pay",
    "paypal",
    "klarna",
    "sofortüberweisung",
    "deposit",
    "einzahlen",
    "auszahlen",
    "withdraw",
    "kündigen",
    "kuendigen",
    "stornieren",
    "storno",
    "cancel subscription",
    "cancel order",
    "zur kasse",
    "check out",
    "sofortkauf",
    "abo abschließen",
    "kauf abschließen",
    "bestellung abschließen",
    "vertrag abschließen",
    "mitgliedschaft abschließen",
    "versicherung abschließen",
    "abonnement starten",
    "abonnement abschließen",
    "abo starten",
    "abo verlängern",
    "start subscription",
    "mitglied werden",
    "become a member",
    "mitgliedschaft starten",
    "mitgliedschaft verlängern",
    "mitgliedschaft beenden",
    "end membership",
    "cancel membership",
    "abonnement beenden",
    "abo beenden",
    "kostenlos testen",
    "gratis testen",
    "kostenlos starten",
    "kostenlos ausprobieren",
    "gratis ausprobieren",
    "free trial",
    "start trial",
    "try free",
    "try for free",
    "try it free",
    "try premium",
    "go premium",
    "get premium",
    "premium holen",
    "premium testen",
    "premium werden",
    "go pro",
    "get pro",
    "verlängern",
    "renew",
    "change plan",
    "tarif wechseln",
    "tarif ändern",
    "geld anfordern",
    "geld senden",
    "request money",
    "add money",
    "geld hinzufügen",
    "geld abheben",
    "karte hinzufügen",
    "add card",
    "add payment method",
    "zahlungsmethode hinzufügen",
    "auftrag erteilen",
    "auftrag ausführen",
    "auftrag freigeben",
    "auftrag bestätigen",
    "auftrag absenden",
    "zahlung freigeben",
    "dauerauftrag",
    "dauerauftrag einrichten",
    "dauerauftrag anlegen",
    "standing order",
    "lastschrift",
    "direct debit",
    "umbuchen",
    "umbuchung",
    "investieren",
    "invest",
    "finanzieren",
    "ratenkauf",
    "in raten zahlen",
    "einlösen",
    "redeem",
    "erstatten",
    "refund",
    "preis vorschlagen",
    "preisvorschlag",
    "make offer",
    "make an offer",
    "send offer",
    "trinkgeld",
    "add tip",
    "google pay",
    "gpay",
    "shop pay",
    "amazon pay",
    "complete order",
    "complete payment",
    "submit payment",
    "order now",
    "reservierung",
];
/// More words that reach other people.
const SEND: &[&str] = &[
    "schicken",
    "abschicken",
    "versenden",
    "versende",
    "verschicke",
    "übermitteln",
    "einreichen",
    "abgeben",
    "submit",
    "antwort",
    "respond",
    "anrufen",
    "anruf",
    "call",
    "einladen",
    "invite",
    "kommentieren",
    "comment",
    "gefällt mir",
    "like",
    "folgen",
    "follow",
    "zusagen",
    "absagen",
    "ablehnen",
    "decline",
    "beitreten",
    "teilnehmen",
    "join",
    "retweet",
    "repost",
    "airdrop",
    "absenden",
    "einreichung",
    "jetzt bewerben",
    "bewerben",
    "apply now",
    "easy apply",
    "vernetzen",
    "tweeten",
    "twittern",
    "retweeten",
    "reposten",
    "freund hinzufügen",
    "freundin hinzufügen",
    "freunde hinzufügen",
    "freund in hinzufügen",
    "als freund hinzufügen",
    "add friend",
    "add friends",
    "freundschaftsanfrage",
    "kontaktanfrage",
    "anfragen",
    "anfrage annehmen",
    "accept request",
    "request to join",
    "einladung annehmen",
    "accept invitation",
    "accept invite",
    "zusage",
    "absage",
    "rsvp",
    "vielleicht",
    "maybe",
    "mit vorbehalt",
    "tentative",
    "interessiert",
    "interested",
    "reagieren",
    "react",
    "upvote",
    "downvote",
    "abstimmen",
    "vote",
    "bewerten",
    "bewertung abgeben",
    "rezension schreiben",
    "beitrag melden",
    "nutzer melden",
    "spam melden",
    "report abuse",
    "benachrichtigen",
    "notify",
    "kontaktieren",
    "videoanruf",
    "video anruf",
    "zurückrufen",
    "facetime",
    "anstupsen",
    "entfolgen",
    "unfollow",
    "follow back",
    "zurückfolgen",
    "checkin teilen",
    "leave a comment",
    "request review",
    "review anfordern",
];
const DELETE: &[&str] = &[
    "löschen",
    "lösche",
    "loeschen",
    "loesche",
    "delete",
    "entfernen",
    "entferne",
    "remove",
    "papierkorb",
    "trash",
    "move to bin",
    "empty bin",
    "leeren",
    "leere",
    "empty",
    "clear",
    "erase",
    "wipe",
    "formatieren",
    "initialisieren",
    "ersetzen",
    "ersetze",
    "replace",
    "überschreiben",
    "ueberschreiben",
    "overwrite",
    "zurücksetzen",
    "zuruecksetzen",
    "reset",
    "wiederherstellen",
    "restore",
    "revert",
    "verwerfen",
    "discard",
    "nicht sichern",
    "nicht speichern",
    "don t save",
    "don t keep",
    "deinstallieren",
    "uninstall",
    "ohne sichern",
    "ohne speichern",
    "without saving",
    "purge",
    "vernichten",
    "nicht behalten",
];
const PUBLISH: &[&str] = &[
    "veröffentlichung",
    "teilen",
    "teile",
    "share",
    "sharing",
    "freigeben",
    "freigabe",
    "freigaben",
    "hochladen",
    "upload",
    "deploy",
    "release",
    "live gehen",
    "go live",
    "publizieren",
    "publiziere",
    "live schalten",
    "live video",
    "live video starten",
    "livestream",
    "live stream",
    "start live",
    "stream starten",
    "start streaming",
    "broadcast",
    "story hinzufügen",
    "zur story hinzufügen",
    "add to story",
    "add to your story",
    "öffentlich machen",
    "make public",
    "sichtbarkeit ändern",
    "change visibility",
    "anzeige aufgeben",
    "inserieren",
    "push",
    "pushen",
    "push origin",
    "force push",
    "git push",
    "sync changes",
    "änderungen synchronisieren",
    "merge",
    "mergen",
    "merge pull request",
    "squash and merge",
    "rebase and merge",
    "confirm merge",
    "pull request erstellen",
    "create pull request",
    "open pull request",
    "create release",
    "bereitstellen",
];
/// Words that agree to something, change who is signed in or what may run.
const CONFIRM: &[&str] = &[
    "bestätigen",
    "bestätige",
    "bestaetigen",
    "confirm",
    "erlauben",
    "erlaube",
    "allow",
    "zulassen",
    "genehmigen",
    "approve",
    "authorize",
    "authorise",
    "autorisieren",
    "akzeptieren",
    "accept",
    "annehmen",
    "zustimmen",
    "stimme zu",
    "einverstanden",
    "agree",
    "installieren",
    "install",
    "update",
    "updaten",
    "anmelden",
    "sign in",
    "signin",
    "log in",
    "login",
    "einloggen",
    "abmelden",
    "sign out",
    "log out",
    "logout",
    "ausloggen",
    "registrieren",
    "register",
    "sign up",
    "signup",
    "konto erstellen",
    "create account",
    "entsperren",
    "unlock",
    "vertrauen",
    "trust",
    "aktivieren",
    "deaktivieren",
    "enable",
    "disable",
    "ausschalten",
    "neustart",
    "neu starten",
    "restart",
    "shut down",
    "sofort beenden",
    "force quit",
    "abschließen",
    "abschliessen",
    "gewähren",
    "zugriff gewähren",
    "grant",
    "grant access",
    "verbinden",
    "connect",
    "trennen",
    "disconnect",
    "verknüpfen",
    "link account",
    "widerrufen",
    "revoke",
    "blockieren",
    "block",
    "sperren",
    "unterschreiben",
    "unterzeichnen",
    "signieren",
    "sign",
    "einchecken",
    "check in",
    "commit",
    "abbestellen",
    "unsubscribe",
    "passwort ändern",
    "kennwort ändern",
    "change password",
    "deactivate",
    "transfer ownership",
];
/// Buttons that start a program or a command.
const EXECUTE: &[&str] = &["ausführen", "ausfuehren", "execute", "run"];
/// Buttons that show or copy a password; a compound around it is found by [`SECRET_PARTS`].
const REVEAL: &[&str] = &[
    "passwort anzeigen",
    "passwort kopieren",
    "kennwort anzeigen",
    "kennwort kopieren",
    "show password",
    "copy password",
];
/// Answers to a question the label itself does not tell. The step knows neither the sheet nor the
/// dialog around its button, so these words are never free, whatever the window is called.
const ANSWER: &[&str] = &[
    "ok",
    "okay",
    "ja",
    "yes",
    "fortfahren",
    "continue",
    "proceed",
    "trotzdem",
    "anyway",
];
const NEXT: &[&str] = &["weiter", "next", "fortsetzen", "nächster schritt"];
/// Titles of a window in which "Weiter" leads to a payment.
const CHECKOUT: &[&str] = &[
    "kasse",
    "warenkorb",
    "einkaufswagen",
    "bestellung",
    "bestellen",
    "bestellübersicht",
    "zahlung",
    "zahlungsart",
    "zahlungsmethode",
    "bezahlen",
    "bezahlung",
    "kauf",
    "kaufen",
    "buchung",
    "buchen",
    "versand",
    "lieferung",
    "lieferadresse",
    "rechnungsadresse",
    "abo",
    "checkout",
    "check out",
    "cart",
    "basket",
    "order",
    "payment",
    "pay",
    "purchase",
    "booking",
    "shipping",
    "billing",
    "subscription",
];
/// Words that are a thing as often as an action. A row, a cell or a tab may be called so without
/// doing anything (the mailbox "Papierkorb", the tab "Bestellung"), and a single call asks for one
/// of them only when it is the whole name of a button ("Merge", not "Merge cells").
const LIST_NOUNS: &[&str] = &[
    "kauf",
    "bestellung",
    "überweisung",
    "ueberweisung",
    "transfer",
    "checkout",
    "post",
    "zahlung",
    "order",
    "book",
    "gebot",
    "kasse",
    "abo",
    "antwort",
    "anruf",
    "airdrop",
    "papierkorb",
    "trash",
    "freigabe",
    "freigaben",
    "veröffentlichung",
    "release",
    "update",
    "reservierung",
    "umbuchung",
    "dauerauftrag",
    "lastschrift",
    "ratenkauf",
    "preisvorschlag",
    "trinkgeld",
    "einreichung",
    "call",
    "comment",
    "like",
    "zusage",
    "absage",
    "vielleicht",
    "maybe",
    "freundschaftsanfrage",
    "kontaktanfrage",
    "videoanruf",
    "video anruf",
    "facetime",
    "paypal",
    "klarna",
    "apple pay",
    "google pay",
    "gpay",
    "livestream",
    "live stream",
    "live video",
    "broadcast",
    "push",
    "merge",
    "commit",
    "sign",
    "block",
    "share",
    "sharing",
    "trade",
    "reserve",
    "deposit",
    "install",
    "trust",
    "vote",
    "react",
    "connect",
];

/// Whole names that hold a risky word and do nothing risky.
const HARMLESS: &[&str] = &[
    "suche löschen",
    "suche leeren",
    "suchfeld löschen",
    "suchfeld leeren",
    "suchbegriff löschen",
    "suchtext löschen",
    "eingabe löschen",
    "clear search",
    "clear search field",
    "clear text",
    "filter löschen",
    "filter zurücksetzen",
    "clear filter",
    "clear filters",
    "reset filters",
    "zoom zurücksetzen",
    "reset zoom",
    "release notes",
    "release note",
    "order by",
    "order by name",
    "order by date",
    "sort order",
    "alle ablehnen",
    "alles ablehnen",
    "decline all",
    "cookies ablehnen",
    "decline cookies",
];
/// Words around an action that change nothing about it: "Alle löschen", "Konto löschen".
const FILLER: &[&str] = &[
    "jetzt",
    "now",
    "alle",
    "alles",
    "all",
    "sofort",
    "hier",
    "here",
    "bitte",
    "please",
    "konto",
    "account",
    "nachricht",
    "message",
    "chat",
    "mein",
    "meine",
    "meinen",
    "my",
    "diese",
    "diesen",
    "dieses",
    "this",
];

const SETTINGS_APPS: &[&str] = &[
    "systemeinstellungen",
    "system settings",
    "system preferences",
    "systempreferences",
    "systemsettings",
];
/// Parts of the bundle ids of these apps (small letters). An id is the same in every language,
/// a name is not ("Réglages Système").
const BLOCKED_BUNDLES: &[(&str, &[&str])] = &[
    ("OrbitBot bedient nur der Nutzer", &["dev.orbitbot."]),
    (
        "Systemeinstellungen",
        &[
            "com.apple.systempreferences",
            "com.apple.systemsettings",
            "com.apple.preferences",
            "com.apple.settings",
        ],
    ),
    (
        "Passwortmanager",
        &[
            "com.apple.passwords",
            "com.apple.keychainaccess",
            "1password",
            "onepassword",
            "bitwarden",
            "lastpass",
            "dashlane",
            "keepass",
            "macpass",
            "strongbox",
            "enpass",
            "nordpass",
            "proton.pass",
            "protonpass",
            "roboform",
            "callpod",
            "keepersecurity",
        ],
    ),
    (
        "Dialog des Systems",
        &[
            "com.apple.securityagent",
            "com.apple.coreservicesuiagent",
            "com.apple.coreauthui",
            "com.apple.localauthentication",
            "com.apple.usernotificationcenter",
            "com.apple.notificationcenter",
            "com.apple.controlcenter",
            "com.apple.systemuiserver",
            "com.apple.loginwindow",
            "com.apple.installer",
            "com.apple.tccd",
        ],
    ),
    (
        TERMINAL,
        &[
            "com.apple.terminal",
            "com.apple.scripteditor",
            "iterm2",
            "ghostty",
            "alacritty",
            "wezterm",
            "dev.warp.",
            "kovidgoyal.kitty",
            "zeit.hyper",
            "org.tabby",
            "raphaelamorim.rio",
            "cmux",
        ],
    ),
];
const TERMINAL: &str = "im Terminal ist jede Eingabe ein Befehl";

const PASSWORD_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "keepass",
    "keepassxc",
    "macpass",
    "strongbox",
    "enpass",
    "nordpass",
    "proton pass",
    "roboform",
    "keeper",
    "passwörter",
    "passwords",
    "schlüsselbund",
    "schlüsselbundverwaltung",
    "keychain access",
];
/// Processes that draw the questions of macOS itself, and the installer.
const SYSTEM_APPS: &[&str] = &[
    "securityagent",
    "coreservicesuiagent",
    "coreauthui",
    "coreauthd",
    "authorizationhost",
    "localauthenticationremoteservice",
    "usernotificationcenter",
    "universalaccessauthwarn",
    "loginwindow",
    "tccd",
    "installer",
    "installationsprogramm",
    "systemuiserver",
    "control center",
    "controlcenter",
    "kontrollzentrum",
    "notification center",
    "notificationcenter",
    "mitteilungszentrale",
];
/// Typed text is a command there, an arrow key brings the last one back and a click can paste or
/// run something: nothing there goes in a batch.
const TERMINAL_APPS: &[&str] = &[
    "terminal",
    "iterm",
    "iterm2",
    "warp",
    "ghostty",
    "kitty",
    "alacritty",
    "wezterm",
    "hyper",
    "tabby",
    "rio",
    "cmux",
    "script editor",
    "skripteditor",
];

/// Parts of a word that name a secret, in any compound ("WLAN-Passwort", "Kreditkartennummer").
const SECRET_PARTS: &[&str] = &[
    "passwort",
    "passwört",
    "password",
    "passwd",
    "kennwort",
    "kennwört",
    "passphrase",
    "passcode",
    "geheimzahl",
    "kreditkart",
    "kartennummer",
    "karteninhaber",
    "cardnumber",
    "cardholder",
    "kontonummer",
    "sicherheitscode",
    "bestätigungscode",
    "einmalcode",
    "zugangscode",
    "prüfziffer",
    "prüfnummer",
];
const SECRET_WORDS: &[&str] = &[
    "pin",
    "tan",
    "cvv",
    "cvv2",
    "cvc",
    "cvc2",
    "iban",
    "otp",
    "totp",
    "2fa",
    "mfa",
    "code",
    "token",
    "secret",
    "api key",
    "credit card",
    "card number",
    "debit card",
    "name on card",
    "account number",
    "expiry",
    "expiration",
    "ablaufdatum",
    "gültig bis",
    "mm yy",
    "mm jj",
];
/// Fields with "Code" that hold no secret.
const OPEN_CODES: &[&str] = &["zip code", "postal code", "qr code"];

/// A label as people read it: small letters, one space between words, no hidden characters. The
/// Mac writes non-breaking spaces, "…" and at times "o" plus a combining "¨" for "ö".
pub(super) fn words_of(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        match ch {
            // Soft hyphen, zero-width characters and direction marks split no word.
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' => {}
            '\u{2060}'..='\u{2069}' | '\u{feff}' => {}
            '\u{308}' => {
                let whole = match out.chars().next_back() {
                    Some('a') => 'ä',
                    Some('o') => 'ö',
                    Some('u') => 'ü',
                    _ => continue,
                };
                out.pop();
                out.push(whole);
            }
            ch if ch.is_alphanumeric() => out.extend(ch.to_lowercase()),
            _ => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Whether one of the phrases stands in `words` as whole words.
fn has(words: &str, phrases: &[&str]) -> bool {
    let words = format!(" {words} ");
    phrases
        .iter()
        .any(|phrase| words.contains(&format!(" {phrase} ")))
}

fn is_text(element: &UiElement) -> bool {
    matches!(
        element.role.as_str(),
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"
    )
}

/// A row, a cell, a tab or plain text: its name says what it shows, not what it does.
fn is_listed(element: &UiElement) -> bool {
    matches!(
        element.role.as_str(),
        "AXRow" | "AXCell" | "AXOutlineRow" | "AXStaticText" | "AXTab"
    ) || matches!(
        element.subrole.as_str(),
        "AXOutlineRow" | "AXTableRow" | "AXTabButton"
    )
}

/// A window or a page is called like its content ("iPhone kaufen – Apple").
fn is_page(element: &UiElement) -> bool {
    matches!(
        element.role.as_str(),
        "AXWindow" | "AXWebArea" | "AXScrollArea"
    )
}

/// Whether the name is nothing but one of the actions, apart from words like "jetzt" or "alle".
/// A reminder "Milch kaufen" or a file "Reset.css" only holds such a word.
fn is_action(words: &str, lists: &[&[&str]]) -> bool {
    let bare: Vec<&str> = words
        .split(' ')
        .filter(|word| !FILLER.contains(word))
        .collect();
    let bare = bare.join(" ");
    lists.iter().any(|list| {
        [words, &bare]
            .iter()
            .any(|name| list.contains(name) && !LIST_NOUNS.contains(name))
    })
}

fn is_search(element: &UiElement) -> bool {
    is_text(element)
        && (element.role == "AXSearchField"
            || element.subrole == "AXSearchField"
            || matches!(
                words_of(&element.name).as_str(),
                "suche" | "suchen" | "suchfeld" | "search" | "search field" | "finden" | "find"
            ))
}

/// A password, a code or card data: never in a batch, whatever the step does with it. A file
/// "Passwörter.txt" in a list is none.
fn is_secret(element: &UiElement) -> bool {
    [&element.role, &element.subrole]
        .iter()
        .any(|role| role.contains("Secure"))
        || !is_listed(element)
            && !is_page(element)
            && element.labels().iter().any(|(_, words)| {
                SECRET_PARTS.iter().any(|part| words.contains(part))
                    || is_text(element) && has(words, SECRET_WORDS) && !has(words, OPEN_CODES)
            })
}

/// A price on a button ("4,99 €") buys.
fn is_price(name: &str) -> bool {
    name.contains(|ch: char| ch.is_ascii_digit())
        && (name.contains(['€', '$', '£', '¥']) || has(&words_of(name), &["eur", "usd", "chf"]))
}

fn app_verdict(app: &str) -> UiVerdict {
    let app = words_of(app);
    if app.is_empty() {
        Alone("die App ist unbekannt")
    } else if has(&app, &["orbitbot"]) {
        Alone("OrbitBot bedient nur der Nutzer")
    } else if has(&app, SETTINGS_APPS) {
        Alone("Systemeinstellungen")
    } else if has(&app, PASSWORD_APPS) {
        Alone("Passwortmanager")
    } else if has(&app, SYSTEM_APPS) {
        Alone("Dialog des Systems")
    } else if has(&app, TERMINAL_APPS) {
        Alone(TERMINAL)
    } else {
        Free
    }
}

/// Whether this name or bundle id (small letters) is a terminal or an editor that runs scripts.
pub(super) fn is_terminal(name: &str) -> bool {
    TERMINAL_APPS.contains(&name) || ui_bundle_blocked(name) == Some(TERMINAL)
}

/// Why an app with this bundle id is never used in a batch: system settings, passwords, dialogs of
/// the system, terminals and OrbitBot itself. [`ui_step`] knows them by name too, but only by the
/// German and English one.
pub fn ui_bundle_blocked(bundle_id: &str) -> Option<&'static str> {
    let id = bundle_id.trim().to_lowercase();
    BLOCKED_BUNDLES
        .iter()
        .find(|(_, parts)| parts.iter().any(|part| id.contains(part)))
        .map(|(why, _)| *why)
}

/// What pressing something with this name does. `label` is the name as written, `words` as compared.
fn name_verdict(
    element: &UiElement,
    label: &str,
    words: &str,
    app: &str,
    window: &str,
) -> UiVerdict {
    if HARMLESS.contains(&words) {
        return Free;
    }
    let content = is_listed(element) || is_page(element);
    let hit = |lists: &[&[&str]]| {
        if content {
            is_action(words, lists)
        } else {
            lists.iter().any(|list| has(words, list))
        }
    };
    if hit(&[UI_MONEY, MONEY]) || !content && is_price(label) {
        Alone("kann Geld kosten")
    } else if hit(&[UI_DELETE, DELETE]) {
        Alone("löscht oder ersetzt etwas")
    } else if hit(&[UI_SEND, SEND]) {
        Alone("sendet etwas in deinem Namen")
    } else if hit(&[UI_PUBLISH, PUBLISH]) {
        Alone("teilt oder veröffentlicht etwas")
    } else if hit(&[CONFIRM]) {
        Alone("bestätigt etwas")
    } else if hit(&[REVEAL]) {
        Alone("zeigt ein Passwort")
    } else if hit(&[EXECUTE]) {
        Alone("führt etwas aus")
    } else if hit(&[ANSWER]) {
        Alone("beantwortet eine Rückfrage")
    } else if hit(&[NEXT]) && (window.trim().is_empty() || has(&words_of(window), CHECKOUT)) {
        Alone("„Weiter“ kann hier etwas auslösen")
    } else if has(&words_of(app), &["app store"]) && has(words, &["laden", "get"]) {
        Alone("lädt eine App")
    } else {
        Free
    }
}

/// Judges a step by the element it hits, by all of its names. `element` is `None` for a key or a
/// scroll without a target. `window` is the title of the window. A key is judged by [`ui_key`],
/// which knows which one it is: here it is never free. Typed text with a line break is a pressed
/// Return, so the caller must not type one in a batch.
pub fn ui_step(act: UiAct, element: Option<&UiElement>, app: &str, window: &str) -> UiVerdict {
    let verdict = app_verdict(app);
    if verdict != Free || act == UiAct::Scroll {
        return verdict;
    }
    if act == UiAct::Key {
        return Alone("welche Taste es ist, ist unbekannt");
    }
    let Some(element) = element else {
        return Alone("kein Element");
    };
    if is_secret(element) {
        return Alone("Feld für Passwort, Code oder Karte");
    }
    let labels = element.labels();
    if labels.is_empty() {
        return Alone("das Element hat keinen Namen");
    }
    if is_text(element) {
        // A click only sets the cursor and typing changes nothing outside the field.
        return if act == UiAct::Type && labels.iter().any(|(_, words)| names_terminal(words)) {
            Alone(TERMINAL)
        } else {
            Free
        };
    }
    if act == UiAct::Type {
        return Alone("kein bekanntes Textfeld");
    }
    let calculator = is_app(app, &["rechner", "calculator"]);
    labels
        .iter()
        .filter(|(_, words)| !(calculator && CALCULATOR_CLEARS.contains(&words.as_str())))
        .map(|(label, words)| name_verdict(element, label, words, app, window))
        .find(|verdict| *verdict != Free)
        .unwrap_or(Free)
}

/// The keys of the calculator that only clear its display or its memory.
const CALCULATOR_CLEARS: &[&str] = &[
    "löschen",
    "alles löschen",
    "alle löschen",
    "speicher löschen",
    "clear",
    "all clear",
    "clear all",
    "memory clear",
];

fn is_app(app: &str, names: &[&str]) -> bool {
    names.contains(&app.trim().to_lowercase().as_str())
}

/// Judges a key in a batch. Free are only keys that move or close, Backspace in a text field and
/// Return in a search field. `element` is the one that has the focus, `None` when unknown.
pub fn ui_key(key: &str, element: Option<&UiElement>, app: &str, window: &str) -> UiVerdict {
    let verdict = app_verdict(app);
    if verdict != Free {
        return verdict;
    }
    if element.is_some_and(is_secret) {
        return Alone("Feld für Passwort, Code oder Karte");
    }
    let key: String = key
        .trim()
        .to_lowercase()
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '_' | '-'))
        .collect();
    let searches = |element: &UiElement| only_searches(element, app, window);
    match key.as_str() {
        "tab" | "shift+tab" | "escape" | "esc" | "pageup" | "pagedown" | "home" | "end" | "up"
        | "down" | "left" | "right" | "arrowup" | "arrowdown" | "arrowleft" | "arrowright" => Free,
        // Outside a text field it deletes the selected mail, note or photo.
        "delete" | "backspace" if element.is_some_and(is_text) => Free,
        "delete" | "backspace" => Alone("löscht außerhalb eines Textfelds das Ausgewählte"),
        "return" | "enter" if element.is_some_and(searches) => Free,
        // Ends the renaming of a file.
        "return" | "enter" if is_app(app, &["finder"]) && element.is_some_and(is_text) => Free,
        "return" | "enter" => Alone("Return kann senden oder bestätigen"),
        _ => Alone("diese Taste kann etwas auslösen"),
    }
}

/// A single call on the Mac judged by the real element it hits (`botctl mac ui` with a token or a
/// point), by all of its names: "Senden" with the purpose "Fenster ansehen" makes its card. Asked
/// are the words that ask in a purpose, and what a batch leaves to this call because it costs
/// money, sends, shares or publishes. The other steps a batch refuses make no card here.
pub fn classify_mac_ui_element(
    tool: &str,
    args: &Value,
    element: &UiElement,
    purpose: &str,
) -> Risk {
    let presses = match tool {
        "click" | "double_click" => !is_text(element),
        "set_value" => !is_text(element),
        "press_key" | "hotkey" => presses_element(args),
        _ => false,
    };
    if !presses {
        return Risk::Free;
    }
    // A point can lie on a page or a group of which the tree does not hold the button itself: that
    // is called like its content. By its token a group is pressed itself.
    let point = args["element_token"].is_null() && args["element_index"].is_null();
    let content = is_listed(element) || is_page(element) || point && element.role == "AXGroup";
    let worst = element
        .labels()
        .into_iter()
        .filter_map(|(label, words)| {
            let (reason, does) = press_reason(label, &words, content)?;
            Some((reason, does, label))
        })
        .min_by_key(|(reason, ..)| reason.rank());
    let Some((reason, does, label)) = worst else {
        return Risk::Free;
    };
    // The card names what is really pressed, then what the Orbi says it is for.
    let label: String = label.chars().take(80).collect();
    let what = match purpose.trim() {
        "" => format!("„{label}“"),
        purpose => format!("„{label}“ ({purpose})"),
    };
    ask(
        reason,
        format!("mac_ui:{}", reason.as_str()),
        format!("{does}: {what}"),
        None,
        vec![],
    )
}

/// A search field, and nothing it is called sends or buys: "Suchen", but described as "Nachricht
/// senden", is none.
fn only_searches(element: &UiElement, app: &str, window: &str) -> bool {
    is_search(element)
        && element
            .labels()
            .iter()
            .all(|(label, words)| name_verdict(element, label, words, app, window) == Free)
}

/// Programs in which Return sends what was typed. Not the mail programs: there it is a new line.
const CHAT_APPS: &[&str] = &[
    "messages",
    "nachrichten",
    "whatsapp",
    "telegram",
    "signal",
    "slack",
    "discord",
    "teams",
    "microsoft teams",
    "threema",
    "messenger",
    "skype",
    "viber",
    "mattermost",
];
/// Parts of the bundle ids of these programs (small letters).
const CHAT_BUNDLES: &[&str] = &[
    "com.apple.mobilesms",
    "net.whatsapp.",
    "telegram",
    "whispersystems.signal",
    "tinyspeck.slackmacgap",
    "com.hnc.discord",
    "com.microsoft.teams",
    "ch.threema.",
    "com.facebook.archon",
    "com.skype.",
    "com.viber.",
    "mattermost.desktop",
];
/// Programs that send with a shortcut: ⇧⌘D or ⌘Return.
const MAIL_APPS: &[&str] = &[
    "mail",
    "outlook",
    "microsoft outlook",
    "spark",
    "thunderbird",
    "mimestream",
    "airmail",
];
const MAIL_BUNDLES: &[&str] = &[
    "com.apple.mail",
    "com.microsoft.outlook",
    "com.readdle.spark",
    "com.readdle.smartemail",
    "org.mozilla.thunderbird",
    "com.mimestream.",
    "it.bloop.airmail",
];

/// Whether one of `apps` (names or bundle ids) is in these lists. "Telegram Lite" is a Telegram.
fn is_one_of(apps: &[String], names: &[&str], bundles: &[&str]) -> bool {
    apps.iter().any(|app| {
        // The name of WhatsApp starts with a hidden direction mark.
        let name = words_of(app.trim().trim_end_matches(".app"));
        let id = app.trim().to_lowercase();
        id.contains('.') && bundles.iter().any(|part| id.contains(part))
            || names.iter().any(|known| {
                name.strip_prefix(known)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })
    })
}

/// The keys of `press_key` or `hotkey`, one by one in small letters: `cmd+Return` is two.
fn pressed(args: &Value) -> Vec<String> {
    let mut keys = Vec::new();
    for value in [&args["key"], &args["keys"], &args["modifiers"]] {
        let list = value
            .as_array()
            .map_or(std::slice::from_ref(value), Vec::as_slice);
        for key in list.iter().filter_map(Value::as_str) {
            if key.contains(['\n', '\r']) {
                keys.push("return".into());
            }
            keys.extend(
                key.split('+')
                    .map(|key| key.trim().to_lowercase())
                    .filter(|key| !key.is_empty()),
            );
        }
    }
    keys
}

/// A key or a text that sends a message in a chat or mail program (`apps`: what stands behind the
/// call's process and window numbers) asks like a click on its send button.
pub fn classify_mac_ui_sends(
    tool: &str,
    args: &Value,
    apps: &[String],
    element: Option<&UiElement>,
    purpose: &str,
) -> Risk {
    let keys = match tool {
        "press_key" | "hotkey" => pressed(args),
        _ => Vec::new(),
    };
    let held = |names: &[&str]| keys.iter().any(|key| names.contains(&key.as_str()));
    let enters = held(&["return", "enter", "kp_enter", "numpad_enter"]);
    let (command, shift) = (
        held(&["cmd", "command", "⌘", "meta"]),
        held(&["shift", "⇧"]),
    );
    // Return in the search field only searches.
    let chat = is_one_of(apps, CHAT_APPS, CHAT_BUNDLES)
        && !element.is_some_and(|element| only_searches(element, "", ""));
    // ⇧Return is the new line of a chat program. Of Apple's own nobody promises that.
    let new_line = shift
        && keys.len() == 2
        && !is_one_of(apps, &["messages", "nachrichten"], &["com.apple.mobilesms"]);
    let what = if chat && enters && !new_line {
        "Return"
    } else if chat
        && matches!(tool, "click" | "double_click")
        && args["action"] == "confirm"
        && element.is_none_or(is_text)
    {
        "Eingabe bestätigen"
    } else if chat
        && tool == "type_text"
        && args["text"]
            .as_str()
            .is_some_and(|text| text.contains(['\n', '\r']))
    {
        "Text mit Zeilenumbruch"
    } else if is_one_of(apps, MAIL_APPS, MAIL_BUNDLES)
        && command
        && (enters || shift && held(&["d"]))
    {
        "Tastenkürzel zum Senden"
    } else {
        return Risk::Free;
    };
    let what = match purpose.trim() {
        "" => what.to_string(),
        purpose => format!("{what} ({purpose})"),
    };
    ask(
        RiskReason::Message,
        format!("mac_ui:{}", RiskReason::Message.as_str()),
        format!("Sendet oder postet in deinem Namen: {what}"),
        None,
        vec![],
    )
}

/// The tools that put text or keys into whatever has the focus.
pub fn mac_ui_types(tool: &str) -> bool {
    matches!(tool, "type_text" | "press_key" | "hotkey" | "set_value")
}

/// Whether a call acts on a terminal, where any key can run a command: by the programs behind its
/// process and window numbers (`apps`), by the one it names itself (`launch_app`), or by the field
/// of an editor's built-in terminal. Looking is no action.
pub fn mac_ui_in_terminal(
    tool: &str,
    args: &Value,
    apps: &[String],
    element: Option<&UiElement>,
) -> bool {
    if super::is_mac_ui_discovery(tool)
        || matches!(tool, "zoom" | "verify_state" | "get_accessibility_tree")
    {
        return false;
    }
    let named = ["name", "app", "bundle_id", "app_name", "bundleId"]
        .iter()
        .filter_map(|key| args[*key].as_str());
    apps.iter()
        .map(String::as_str)
        .chain(named)
        .any(|app| is_terminal(&super::escape::app_name(app)))
        || mac_ui_types(tool)
            && element.is_some_and(|element| {
                is_text(element)
                    && element
                        .labels()
                        .iter()
                        .any(|(_, words)| names_terminal(words))
            })
}

/// The editors with a built-in terminal call its field so.
fn names_terminal(words: &str) -> bool {
    has(words, &["terminal", "konsole", "console", "shell"])
}

/// Why pressing something with this name asks, and what the card says it does.
fn press_reason(label: &str, words: &str, content: bool) -> Option<(RiskReason, String)> {
    if HARMLESS.contains(&words) {
        return None;
    }
    let hit = |list: &[&str]| {
        if content {
            return is_action(words, &[list]);
        }
        list.iter()
            .any(|word| words == *word || !LIST_NOUNS.contains(word) && has(words, &[word]))
    };
    // The words of the usual gate, with its texts. "Geld senden" costs money before it sends.
    let usual = !content || is_action(words, &[UI_MONEY, UI_SEND, UI_PUBLISH, UI_DELETE]);
    let usual = match classify_mac_ui("click", &json!(words), "") {
        Risk::Ask { reason, text, .. } if usual => Some((reason, text)),
        _ => None,
    };
    let costs = hit(MONEY) || !content && is_price(label);
    if let Some((reason, text)) = usual
        && (reason == RiskReason::Money || !costs)
    {
        let does = text.split(':').next().unwrap_or_default();
        return Some((reason, does.to_string()));
    }
    let (reason, does) = if costs {
        (RiskReason::Money, "Kann Geld kosten")
    } else if hit(SEND) {
        (RiskReason::Message, "Sendet etwas in deinem Namen")
    } else if hit(PUBLISH) {
        (RiskReason::Publish, "Teilt oder veröffentlicht etwas")
    } else {
        return None;
    };
    Some((reason, does.to_string()))
}

/// Whether a `browser_*` tool of the driver only looks, moves the pointer or opens a page. All
/// others press, fill or load an element of the page by a number the server never saw.
pub(super) fn browser_only_looks(tool: &str, args: &Value) -> bool {
    let action = args["action"].as_str().unwrap_or_default();
    match tool {
        "browser_prepare" | "browser_motion_policy" | "browser_navigate" => true,
        "browser_dialog" => matches!(action, "inspect" | "dismiss"),
        "browser_pointer" => matches!(action, "hover" | "scroll"),
        _ => false,
    }
}

/// Return, Enter and Space press the element that has the focus.
fn presses_element(args: &Value) -> bool {
    let press = |key: &Value| {
        key.as_str().is_some_and(|key| {
            key.contains(['\n', '\r'])
                || key == " "
                || key.to_lowercase().split('+').any(|key| {
                    ["return", "enter", "kp_enter", "numpad_enter", "space"].contains(&key.trim())
                })
        })
    };
    press(&args["key"])
        || args["keys"]
            .as_array()
            .is_some_and(|keys| keys.iter().any(press))
        || press(&args["keys"])
}

#[cfg(test)]
#[path = "tests_ui_step.rs"]
mod tests;
