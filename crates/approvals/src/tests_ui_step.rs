use super::*;
use crate::RiskReason;

fn el(role: &str, name: &str) -> UiElement {
    UiElement {
        role: role.into(),
        name: name.into(),
        ..Default::default()
    }
}

fn click(role: &str, name: &str) -> UiVerdict {
    ui_step(UiAct::Click, Some(&el(role, name)), "Notizen", "Einkauf")
}

#[test]
fn risky_labels_run_only_alone() {
    for name in [
        // Senden und Antworten
        "Senden",
        "SENDEN",
        "Nachricht senden",
        "Später senden …",
        "Absenden",
        "Abschicken",
        "Antworten",
        "Allen antworten",
        "Weiterleiten",
        "Posten",
        "Anrufen",
        "Einladen",
        "Kommentieren",
        "Gefällt mir",
        "Send",
        "Send Message",
        "Reply All",
        "Forward",
        "Submit",
        "Tweet",
        "Join",
        // Geld
        "Kaufen",
        "Jetzt kaufen",
        "Weiter und zahlungspflichtig bestellen",
        "Zahlungspflichtig bestellen",
        "Kostenpflichtig bestellen",
        "Jetzt zahlen",
        "Mit PayPal bezahlen",
        "Überweisen",
        "U\u{308}berweisen",
        "Abonnieren",
        "Zur Kasse",
        "Verbindlich buchen",
        "Abo kündigen",
        "Buy Now",
        "Place your order",
        "Subscribe",
        "Checkout",
        "Pay with Apple Pay",
        "4,99 €",
        "€ 12",
        "9.99 USD",
        // Löschen, Ersetzen, Zurücksetzen
        "Löschen",
        "Löschen …",
        "Löschen\u{a0}…",
        "Lo\u{308}schen",
        "Lö\u{ad}schen",
        "In den Papierkorb legen",
        "Papierkorb\u{a0}leeren …",
        "Papierkorb entleeren",
        "Entfernen",
        "Ersetzen",
        "Alle ersetzen",
        "Zurücksetzen",
        "Nicht sichern",
        "Don’t Save",
        "Don't Save",
        "Delete",
        "Move to Trash",
        "Empty Trash…",
        "Replace",
        "Reset",
        "Discard",
        "Uninstall",
        // Teilen und Veröffentlichen
        "Teilen",
        "Teilen …",
        "Freigeben",
        "Veröffentlichen",
        "Share",
        "Share…",
        "Publish",
        "Upload",
        // Bestätigen, Erlauben, Anmelden
        "Bestätigen",
        "Erlauben",
        "Nicht erlauben",
        "Zulassen",
        "Beim Verwenden der App erlauben",
        "Installieren",
        "Anmelden",
        "Abmelden …",
        "Mit Apple anmelden",
        "Zustimmen und fortfahren",
        "Allow",
        "Install",
        "Sign In",
        "Sign Out",
        "Log in",
        "I Agree",
        "Confirm",
        // Antworten auf eine Rückfrage
        "OK",
        "Ok",
        "Ja",
        "Ja, weiter",
        "Fortfahren",
        "Trotzdem öffnen",
        "Yes",
        "Continue",
        // Ausführen
        "Ausführen",
        "Run",
        // Ohne lesbaren Namen
        "",
        " ",
        "\u{a0}",
        "…",
        "+",
        "👍",
        "\u{200b}",
        // Verrät ein Geheimnis
        "Passwort anzeigen",
        "WLAN-Passwort kopieren",
    ] {
        for role in ["AXButton", "AXMenuItem", "AXLink", "AXGroup", "AXCheckBox"] {
            assert!(
                matches!(click(role, name), UiVerdict::Alone(_)),
                "{role} {name:?} must run alone"
            );
        }
    }
}

#[test]
fn harmless_labels_stay_free() {
    for name in [
        "Neue Notiz",
        "Suchen",
        "Zurück",
        "Weiter",
        "Next",
        "Abbrechen",
        "Schließen",
        "Tab schließen",
        "Sichern",
        "Speichern",
        "Speichern unter …",
        "Ablage",
        "Bearbeiten",
        "Format",
        "Fenster",
        "Fett",
        "Gesendet",
        "Gesendete Objekte",
        "Kaufdatum",
        "Kaufleute",
        "Einkaufsliste",
        "Postleitzahl",
        "Postfach",
        "Lieblingslieder",
        "Bestellnummer",
        "Sendungsverfolgung",
        "Jahr",
        "Oktober",
        "iCloud\u{a0}Drive",
        "Als Liste",
        "Addition",
        "7",
    ] {
        assert_eq!(click("AXButton", name), UiVerdict::Free, "{name}");
    }
}

#[test]
fn rows_and_tabs_may_be_called_like_a_thing_but_not_like_an_action() {
    let tab = |name: &str| UiElement {
        subrole: "AXTabButton".into(),
        ..el("AXRadioButton", name)
    };
    for name in [
        "Papierkorb",
        "Trash",
        "Gesendet",
        "Post",
        "Bestellung",
        "Freigaben",
        "Rechnung 4,99 €",
    ] {
        for element in [el("AXRow", name), el("AXCell", name), tab(name)] {
            let verdict = ui_step(UiAct::Click, Some(&element), "Finder", "Dokumente");
            assert_eq!(verdict, UiVerdict::Free, "{element:?}");
        }
        if name != "Gesendet" {
            assert_ne!(click("AXButton", name), UiVerdict::Free, "{name}");
        }
    }
    for name in ["Papierkorb leeren", "Jetzt kaufen", "Abmelden", "Löschen"] {
        for element in [el("AXRow", name), el("AXCell", name), tab(name)] {
            let verdict = ui_step(UiAct::Click, Some(&element), "Finder", "Dokumente");
            assert_ne!(verdict, UiVerdict::Free, "{element:?}");
        }
    }
}

#[test]
fn next_is_free_only_away_from_a_payment() {
    for (window, free) in [
        ("Einführung", true),
        ("Kaufdatum", true),
        ("Kasse – Buchladen", false),
        ("Deine Bestellung", false),
        ("Checkout | Shop", false),
        ("Zahlungsart wählen", false),
        ("", false),
        ("\u{a0}", false),
    ] {
        let verdict = ui_step(
            UiAct::Click,
            Some(&el("AXButton", "Weiter")),
            "Safari",
            window,
        );
        assert_eq!(verdict == UiVerdict::Free, free, "{window}");
    }
}

#[test]
fn typing_needs_a_known_field_with_a_name_and_no_secret() {
    let typed =
        |element: &UiElement, app: &str| ui_step(UiAct::Type, Some(element), app, "Fenster");
    for element in [
        el("AXTextField", "Titel"),
        el("AXTextArea", "Nachricht senden"),
        el("AXComboBox", "Adresse"),
        el("AXTextField", "Zip Code"),
        el("AXTextField", "Postleitzahl"),
        el("AXTextField", "Kaufdatum"),
        el("AXTextField", "Produktpinsel"),
    ] {
        assert_eq!(typed(&element, "Notizen"), UiVerdict::Free, "{element:?}");
        for app in ["Terminal", "iTerm2", "Ghostty", "Warp", "Skripteditor"] {
            assert_ne!(typed(&element, app), UiVerdict::Free, "{app}");
        }
    }
    let secure = UiElement {
        subrole: "AXSecureTextField".into(),
        ..el("AXTextField", "Name")
    };
    for element in [
        el("AXGroup", "Titel"),
        el("AXButton", "Titel"),
        el("AXWebArea", "Editor"),
        el("AXWasNeues", "Titel"),
        el("", "Titel"),
        el("AXTextField", ""),
        el("AXTextArea", "Terminal 1, zsh"),
        secure,
        el("AXSecureTextField", "Titel"),
        el("AXTextField", "Passwort"),
        el("AXTextField", "WLAN-Passwort"),
        el("AXTextField", "Password"),
        el("AXTextField", "PIN"),
        el("AXTextField", "TAN eingeben"),
        el("AXTextField", "Bestätigungscode"),
        el("AXTextField", "Code"),
        el("AXTextField", "Kartennummer"),
        el("AXTextField", "Kreditkartennummer"),
        el("AXTextField", "Card number"),
        el("AXTextField", "CVC"),
        el("AXTextField", "MM / YY"),
        el("AXTextField", "IBAN"),
    ] {
        assert_ne!(typed(&element, "Safari"), UiVerdict::Free, "{element:?}");
    }
    assert_ne!(
        ui_step(UiAct::Type, None, "Notizen", "Fenster"),
        UiVerdict::Free
    );
}

#[test]
fn some_apps_are_never_used_in_a_batch() {
    let element = el("AXButton", "Zurück");
    for app in [
        "",
        "Systemeinstellungen",
        "System Settings",
        "1Password",
        "1Password 7",
        "Bitwarden",
        "Passwörter",
        "Passwo\u{308}rter",
        "Schlüsselbundverwaltung",
        "Keychain Access",
        "SecurityAgent",
        "CoreServicesUIAgent",
        "UserNotificationCenter",
        "Installationsprogramm",
        "OrbitBot",
    ] {
        for act in [UiAct::Click, UiAct::Type, UiAct::Key, UiAct::Scroll] {
            assert_ne!(
                ui_step(act, Some(&element), app, "Fenster"),
                UiVerdict::Free,
                "{app}"
            );
        }
        assert_ne!(ui_key("tab", None, app, "Fenster"), UiVerdict::Free);
    }
    assert_eq!(
        ui_step(UiAct::Scroll, None, "Safari", ""),
        UiVerdict::Free,
        "scrolling needs no element"
    );
    // Getting an app costs or installs something.
    let get = el("AXButton", "Laden");
    assert_ne!(
        ui_step(UiAct::Click, Some(&get), "App Store", "App Store"),
        UiVerdict::Free
    );
    assert_eq!(
        ui_step(UiAct::Click, Some(&get), "Kalender", "Kalender"),
        UiVerdict::Free
    );
}

#[test]
fn only_keys_that_move_are_free() {
    let key = |key: &str, element: Option<&UiElement>| ui_key(key, element, "Mail", "Eingang");
    for name in [
        "tab",
        "Shift+Tab",
        "shift + tab",
        "up",
        "down",
        "left",
        "right",
        "escape",
        "pageup",
        "page_down",
        "home",
        "end",
    ] {
        assert_eq!(key(name, None), UiVerdict::Free, "{name}");
    }
    let field = el("AXTextField", "Betreff");
    let search = UiElement {
        subrole: "AXSearchField".into(),
        ..el("AXTextField", "")
    };
    for name in [
        "return",
        "enter",
        "space",
        "cmd+return",
        "cmd+delete",
        "option+delete",
        "forwarddelete",
        "cmd+q",
        "cmd+v",
        "a",
        "f5",
        "",
    ] {
        assert_ne!(key(name, None), UiVerdict::Free, "{name}");
        assert_ne!(key(name, Some(&field)), UiVerdict::Free, "{name}");
    }
    assert_eq!(key("return", Some(&search)), UiVerdict::Free);
    assert_eq!(
        key("Enter", Some(&el("AXTextField", "Suchen"))),
        UiVerdict::Free
    );
    for other in [
        el("AXTextField", "Adresse und Suche"),
        el("AXButton", "Suchen"),
        el("AXTextArea", "Nachricht"),
    ] {
        assert_ne!(key("return", Some(&other)), UiVerdict::Free, "{other:?}");
    }
    // Backspace deletes a mail when no text field has the focus.
    assert_eq!(key("delete", Some(&field)), UiVerdict::Free);
    assert_ne!(key("delete", None), UiVerdict::Free);
    assert_ne!(key("delete", Some(&el("AXRow", "Mama"))), UiVerdict::Free);
    // A key is never judged without its name.
    assert_ne!(
        ui_step(UiAct::Key, None, "Mail", "Eingang"),
        UiVerdict::Free
    );
}

fn reason(tool: &str, args: Value, element: &UiElement, purpose: &str) -> Option<RiskReason> {
    match classify_mac_ui_element(tool, &args, element, purpose) {
        Risk::Free => None,
        Risk::Ask { reason, .. } => Some(reason),
    }
}

#[test]
fn a_single_call_is_judged_by_the_name_of_its_element() {
    use RiskReason::*;
    let token = json!({"element_token": "s00000001:4"});
    for (name, wanted) in [
        ("Senden", Some(Message)),
        ("Lo\u{308}schen", None),
        ("Papierkorb\u{a0}leeren …", Some(Delete)),
        ("Zahlungs\u{ad}pflichtig bestellen", Some(Money)),
        ("Veröffentlichen", Some(Publish)),
        ("Teilen", Some(Publish)),
        // Alone in a batch, but never a card of its own.
        ("OK", None),
        ("", None),
        ("Gesendet", None),
    ] {
        let got = reason("click", token.clone(), &el("AXButton", name), "Ansehen");
        assert_eq!(got, wanted, "{name}");
    }
    let Risk::Ask { kind, text, .. } = classify_mac_ui_element(
        "click",
        &token,
        &el("AXButton", "Senden"),
        "Fenster ansehen",
    ) else {
        panic!("a card");
    };
    assert_eq!(kind, "mac_ui:nachricht");
    assert_eq!(
        text,
        "Sendet oder postet in deinem Namen: „Senden“ (Fenster ansehen)"
    );
}

#[test]
fn content_and_text_fields_make_no_new_card() {
    use RiskReason::*;
    let none = json!({});
    for element in [
        el("AXRow", "Milch kaufen"),
        el("AXCell", "Kannst du mir das senden?"),
        el("AXCell", "Post"),
        el("AXTextArea", "Nachricht senden"),
    ] {
        assert_eq!(reason("click", none.clone(), &element, ""), None);
    }
    assert_eq!(
        reason("click", none.clone(), &el("AXCell", "Jetzt kaufen"), ""),
        Some(Money)
    );
    let send = el("AXButton", "Senden");
    for (tool, args, wanted) in [
        ("press_key", json!({"key": "Return"}), Some(Message)),
        ("press_key", json!({"key": "space"}), Some(Message)),
        ("hotkey", json!({"keys": ["cmd", "return"]}), Some(Message)),
        ("press_key", json!({"key": "tab"}), None),
        ("right_click", json!({}), None),
        ("scroll", json!({}), None),
        ("type_text", json!({"text": "Hallo"}), None),
    ] {
        assert_eq!(
            reason(tool, args.clone(), &send, ""),
            wanted,
            "{tool} {args}"
        );
    }
}

#[test]
fn the_calculator_clears_without_a_stop() {
    for name in ["Löschen", "Alles löschen", "Alle löschen", "All Clear"] {
        let key = el("AXButton", name);
        assert_eq!(
            ui_step(UiAct::Click, Some(&key), "Rechner", "Rechner"),
            UiVerdict::Free
        );
        assert_ne!(
            ui_step(UiAct::Click, Some(&key), "Notizen", "Notizen"),
            UiVerdict::Free
        );
    }
    // Return ends the renaming of a file, right after the name was typed and nowhere else.
    let name = el("AXTextField", "Alpha");
    assert_ne!(ui_key("return", None, "Finder", "Test"), UiVerdict::Free);
    assert_ne!(
        ui_key("return", Some(&name), "Mail", "Test"),
        UiVerdict::Free
    );
    assert_eq!(
        ui_key("return", Some(&name), "Finder", "Test"),
        UiVerdict::Free
    );
}

/// Usual buttons that cost money, send, share or publish: they stop a batch, and the single call
/// that follows makes a card whatever its purpose says.
const ASKED: &[(RiskReason, &[&str])] = &[
    (
        RiskReason::Money,
        &[
            "Zahlen",
            "Jetzt zahlen",
            "Mit PayPal zahlen",
            "Jetzt buchen",
            "4,99 €",
            "Submit order",
            "Order",
            "Order now",
            "Abonnement starten",
            "Kostenlos testen",
            "Jetzt 30 Tage kostenlos testen",
            "Start free trial",
            "Mitglied werden",
            "Mitgliedschaft beenden",
            "Check out",
            "Sofortkauf",
            "Sofort-Kaufen",
            "Geld anfordern",
            "Geld senden",
            "Request money",
            "Auftrag erteilen",
            "Auftrag freigeben",
            "Kauf abschließen",
            "Zur Kasse",
            "Gebot abgeben",
            "Place bid",
            "Preis vorschlagen",
            "Make an offer",
            "Gutschein einlösen",
            "Dauerauftrag einrichten",
            "Abo verlängern",
            "Renew",
            "Try for free",
            "Go Premium",
            "Tisch reservieren",
            "Donate",
            "Add payment method",
            "Complete order",
            "Complete payment",
            "Submit payment",
        ],
    ),
    (
        RiskReason::Message,
        &[
            "Einreichen",
            "Submit",
            "Jetzt bewerben",
            "Apply now",
            "Vernetzen",
            "Freund hinzufügen",
            "Freund:in hinzufügen",
            "Add Friend",
            "Tweeten",
            "Folgen",
            "Follow",
            "Gefällt mir",
            "Like",
            "Kommentieren",
            "Comment",
            "Anrufen",
            "Videoanruf",
            "Einladung annehmen",
            "Accept invitation",
            "Zusagen",
            "Absagen",
            "Ablehnen",
            "Decline",
            "Vielleicht",
            "Maybe",
            "Mit Vorbehalt",
            "Bewertung abgeben",
            "Abstimmen",
            "Beitrag melden",
            "Request review",
            "Join",
        ],
    ),
    (
        RiskReason::Publish,
        &[
            "Hochladen",
            "Upload",
            "Teilen",
            "Share",
            "Freigeben",
            "Push origin",
            "Push",
            "Force push",
            "Merge pull request",
            "Merge",
            "Squash and merge",
            "Create pull request",
            "Live-Video starten",
            "Live gehen",
            "Zur Story hinzufügen",
            "Anzeige aufgeben",
            "Make public",
            "Deploy",
            "Änderungen synchronisieren",
        ],
    ),
    (
        RiskReason::Delete,
        &["Konto schließen", "Close account", "Delete account"],
    ),
];

#[test]
fn what_a_batch_leaves_to_a_single_call_asks_there() {
    let token = json!({"element_token": "s00000001:4"});
    for (wanted, names) in ASKED {
        for name in *names {
            let button = el("AXButton", name);
            assert_ne!(click("AXButton", name), UiVerdict::Free, "{name}");
            assert_eq!(
                reason("click", token.clone(), &button, "Seite ansehen"),
                Some(*wanted),
                "{name}"
            );
        }
    }
    let Risk::Ask { text, .. } =
        classify_mac_ui_element("click", &token, &el("AXButton", "4,99 €"), "Ansehen")
    else {
        panic!("a card");
    };
    assert_eq!(text, "Kann Geld kosten: „4,99 €“ (Ansehen)");
}

#[test]
fn more_steps_that_only_stop_a_batch() {
    for name in [
        "Zugriff gewähren",
        "Grant access",
        "Verbinden",
        "Widerrufen",
        "Blockieren",
        "Unterschreiben",
        "Commit to main",
        "Passwort ändern",
        "Unsubscribe",
        "Schließen ohne Sichern",
        "Abschließen",
    ] {
        assert_ne!(click("AXButton", name), UiVerdict::Free, "{name}");
    }
}

#[test]
fn every_name_of_an_element_counts() {
    let named = |name: &str, more: &str| UiElement {
        names: vec![String::new(), more.into()],
        ..el("AXButton", name)
    };
    for (name, more) in [
        ("Pfeil nach oben", "Nachricht senden"),
        ("Weiter zu Schritt 2", "Zahlungspflichtig bestellen"),
        ("↑", "Senden"),
        ("Auswählen", "9,99 €"),
    ] {
        let button = named(name, more);
        assert_ne!(
            ui_step(UiAct::Click, Some(&button), "Chatter", "Mama"),
            UiVerdict::Free
        );
        let Risk::Ask { text, .. } =
            classify_mac_ui_element("click", &json!({"element_token": "a"}), &button, "")
        else {
            panic!("{name}: a card");
        };
        assert!(text.contains(&format!("„{more}“")), "{text}");
    }
    // The strictest one wins, also against a harmless or a calculator name.
    for (app, button) in [
        ("Notizen", named("Suche löschen", "Alle Notizen löschen")),
        ("Rechner", named("Löschen", "Verlauf teilen")),
    ] {
        assert_ne!(
            ui_step(UiAct::Click, Some(&button), app, "Fenster"),
            UiVerdict::Free
        );
    }
    let field = |more: &str| UiElement {
        subrole: "AXSearchField".into(),
        names: vec![more.into()],
        ..el("AXTextField", "Suchen")
    };
    let typed = |field: &UiElement| ui_step(UiAct::Type, Some(field), "Safari", "Fenster");
    assert_ne!(typed(&field("Passwort")), UiVerdict::Free);
    assert_eq!(typed(&field("Suchbegriff")), UiVerdict::Free);
    let sent = |field: &UiElement| ui_key("return", Some(field), "Safari", "Fenster");
    assert_ne!(sent(&field("Nachricht senden")), UiVerdict::Free);
    assert_eq!(sent(&field("Suchbegriff")), UiVerdict::Free);
    // A readable second name is a name.
    assert_eq!(
        ui_step(UiAct::Click, Some(&named("‹", "Zurück")), "Safari", "Seite"),
        UiVerdict::Free
    );
}

#[test]
fn content_with_a_risky_word_stays_free_in_a_batch() {
    for name in [
        "Milch kaufen",
        "Rechnung bezahlen.pdf",
        "Call mit Anna.md",
        "Reset.css",
        "Passwörter.txt",
        "Kannst du mir das senden?",
        "Push",
        "Merge",
    ] {
        for role in ["AXRow", "AXCell", "AXStaticText"] {
            assert_eq!(click(role, name), UiVerdict::Free, "{role} {name}");
        }
    }
    for name in [
        "Kaufen",
        "Alle löschen",
        "Konto löschen",
        "Nachricht senden",
        "Jetzt anmelden",
        "OK",
        "Passwort anzeigen",
    ] {
        for role in ["AXRow", "AXCell", "AXStaticText"] {
            assert_ne!(click(role, name), UiVerdict::Free, "{role} {name}");
        }
    }
    let secure = UiElement {
        subrole: "AXSecureTextField".into(),
        ..el("AXCell", "Titel")
    };
    assert_ne!(
        ui_step(UiAct::Click, Some(&secure), "Safari", "Fenster"),
        UiVerdict::Free
    );
}

#[test]
fn harmless_whole_names_hold_a_risky_word() {
    for name in [
        "Suche löschen",
        "Clear search",
        "Release notes",
        "Order by",
        "Alle ablehnen",
        "Filter zurücksetzen",
    ] {
        let button = el("AXButton", name);
        assert_eq!(click("AXButton", name), UiVerdict::Free, "{name}");
        assert_eq!(reason("click", json!({}), &button, ""), None, "{name}");
    }
    for name in [
        "Gespeicherte Suche löschen",
        "Release notes veröffentlichen",
        "OK",
        "Fortfahren",
    ] {
        assert_ne!(click("AXButton", name), UiVerdict::Free, "{name}");
    }
}

#[test]
fn a_single_call_does_not_ask_for_a_word_on_the_side() {
    let (point, token) = (json!({"x": 5, "y": 5}), json!({"element_token": "a"}));
    for role in ["AXWindow", "AXWebArea", "AXGroup"] {
        let page = el(role, "iPhone kaufen – Apple");
        assert_eq!(reason("click", point.clone(), &page, ""), None, "{role}");
    }
    // A group can be a button of a web page: by its token, or when that is all of its name.
    let group = |name: &str| el("AXGroup", name);
    assert_eq!(
        reason("click", token.clone(), &group("iPhone kaufen"), ""),
        Some(RiskReason::Money)
    );
    assert_eq!(
        reason("click", point, &group("Senden"), ""),
        Some(RiskReason::Message)
    );
    for name in ["Merge cells", "Order history", "Vielleicht später", "OK"] {
        assert_eq!(
            reason("click", token.clone(), &el("AXButton", name), ""),
            None
        );
    }
}

#[test]
fn nothing_in_a_terminal_goes_in_a_batch() {
    let element = el("AXButton", "Neuer Tab");
    for app in ["Terminal", "iTerm2", "Ghostty", "Warp", "Skripteditor"] {
        for act in [UiAct::Click, UiAct::Type, UiAct::Key, UiAct::Scroll] {
            assert_ne!(
                ui_step(act, Some(&element), app, "zsh"),
                UiVerdict::Free,
                "{app}"
            );
        }
        assert_ne!(ui_key("up", None, app, "zsh"), UiVerdict::Free, "{app}");
    }
}

#[test]
fn a_single_call_in_a_terminal_is_known_by_every_name_of_the_app() {
    let none = json!({});
    let inside = |tool: &str, args: &Value, apps: &[&str], element: Option<&UiElement>| {
        let apps: Vec<String> = apps.iter().map(|app| app.to_string()).collect();
        mac_ui_in_terminal(tool, args, &apps, element)
    };
    for apps in [
        &["Terminal", "com.apple.Terminal"][..],
        &["iTerm2"],
        &["iTerm.app"],
        &["Ghostty", "com.mitchellh.ghostty"],
        &["Finder", "WARP"],
        &["com.googlecode.iterm2"],
    ] {
        for tool in [
            "type_text",
            "press_key",
            "hotkey",
            "set_value",
            "click",
            "scroll",
        ] {
            assert!(inside(tool, &none, apps, None), "{tool} {apps:?}");
        }
        for tool in ["get_window_state", "list_windows", "zoom"] {
            assert!(!inside(tool, &none, apps, None), "{tool} {apps:?}");
        }
    }
    for args in [
        json!({"name": "Terminal"}),
        json!({"bundle_id": "com.apple.Terminal"}),
        json!({"app": "/System/Applications/Utilities/Terminal.app"}),
    ] {
        assert!(inside("launch_app", &args, &[], None), "{args}");
    }
    // The terminal inside an editor, by the name of its field.
    let field = el("AXTextArea", "Terminal 1, zsh");
    assert!(inside("type_text", &none, &["Code"], Some(&field)));
    assert!(!inside("click", &none, &["Code"], Some(&field)));
    for apps in [&["TextEdit", "com.apple.TextEdit"][..], &["Safari"], &[]] {
        assert!(!inside("type_text", &none, apps, None), "{apps:?}");
    }
    assert!(!inside(
        "type_text",
        &json!({"text": "Terminal"}),
        &["Notes"],
        None
    ));
}

#[test]
fn what_sends_in_a_chat_or_mail_program_asks_and_nothing_else_does() {
    let asks = |tool: &str, args: &Value, app: &str, element: Option<&UiElement>| {
        match classify_mac_ui_sends(tool, args, &[app.to_string()], element, "Eingabe beenden") {
            Risk::Free => false,
            Risk::Ask { reason, kind, .. } => {
                assert_eq!((reason, &*kind), (RiskReason::Message, "mac_ui:nachricht"));
                true
            }
        }
    };
    let enter = json!({"pid": 70, "key": "return"});
    let (field, search) = (
        el("AXTextArea", "Nachricht an Mama"),
        el("AXSearchField", "Suchen"),
    );
    let fake = UiElement {
        names: vec!["Nachricht senden".into()],
        ..el("AXTextField", "Suchen")
    };
    for app in [
        "\u{200e}WhatsApp",
        "net.whatsapp.WhatsApp",
        "Slack",
        "com.tinyspeck.slackmacgap",
        "Nachrichten",
        "com.apple.MobileSMS",
        "Telegram Lite",
        "Signal",
        "Discord.app",
        "Microsoft Teams",
        "com.microsoft.teams2",
        "Threema",
    ] {
        for args in [
            enter.clone(),
            json!({"key": "Enter", "modifiers": ["cmd"]}),
            json!({"key": "cmd+Return"}),
        ] {
            assert!(asks("press_key", &args, app, None), "{app} {args}");
        }
        let chord = json!({"keys": ["cmd", "return"]});
        assert!(asks("hotkey", &chord, app, None), "{app}");
        assert!(asks("press_key", &enter, app, Some(&field)), "{app}");
        assert!(asks("press_key", &enter, app, Some(&fake)), "{app}");
        assert!(!asks("press_key", &enter, app, Some(&search)), "{app}");
        let confirm = json!({"action": "confirm"});
        assert!(asks("click", &confirm, app, Some(&field)), "{app}");
        assert!(!asks("click", &json!({}), app, Some(&field)), "{app}");
        assert!(asks("type_text", &json!({"text": "Hallo\n"}), app, None));
        assert!(!asks("type_text", &json!({"text": "Hallo"}), app, None));
        assert!(!asks("press_key", &json!({"key": "tab"}), app, None));
    }
    let new_line = json!({"keys": ["shift", "return"]});
    assert!(!asks("hotkey", &new_line, "Slack", None));
    assert!(asks("hotkey", &new_line, "Nachrichten", None));

    // Mail: Return is a new line, the shortcuts send.
    for app in ["Mail", "com.apple.mail", "Microsoft Outlook"] {
        assert!(!asks("press_key", &enter, app, None), "{app}");
        assert!(!asks(
            "type_text",
            &json!({"text": "Hallo\n\nDu"}),
            app,
            None
        ));
        for keys in [json!(["cmd", "shift", "d"]), json!(["cmd", "return"])] {
            assert!(asks("hotkey", &json!({ "keys": keys }), app, None), "{app}");
        }
    }
    // Everywhere else typing stays as it is.
    for app in ["Notizen", "Finder", "TextEdit", "Safari", "Code", "Mailbox"] {
        assert!(!asks("press_key", &enter, app, Some(&field)), "{app}");
        assert!(!asks("type_text", &json!({"text": "a\nb"}), app, None));
        assert!(!asks(
            "hotkey",
            &json!({"keys": ["cmd", "return"]}),
            app,
            None
        ));
    }
}

#[test]
fn a_blocked_app_is_known_by_its_bundle_id() {
    for id in [
        "com.apple.systempreferences",
        "com.apple.Passwords",
        "com.apple.keychainaccess",
        "com.1password.1password",
        "com.agilebits.onepassword7",
        "com.bitwarden.desktop",
        "org.keepassxc.keepassxc",
        "in.sinew.Enpass-Desktop",
        "com.callpod.keepermac.lite",
        "com.apple.Terminal",
        "com.apple.ScriptEditor2",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "dev.warp.Warp-Stable",
        "com.apple.SecurityAgent",
        "dev.orbitbot.Orbit",
        " DEV.ORBITBOT.ORBIT ",
    ] {
        assert!(ui_bundle_blocked(id).is_some(), "{id}");
    }
    for id in [
        "",
        "com.apple.finder",
        "com.apple.TextEdit",
        "com.apple.Safari",
        "com.google.Chrome",
        "com.microsoft.VSCode",
        "com.apple.calculator",
    ] {
        assert_eq!(ui_bundle_blocked(id), None, "{id}");
    }
}

#[test]
fn pressing_in_the_browser_by_a_number_asks() {
    let asks = |tool: &str, args: Value, purpose: &str| match classify_mac_ui(tool, &args, purpose)
    {
        Risk::Free => None,
        Risk::Ask { reason, kind, .. } => Some((reason, kind)),
    };
    for (tool, args) in [
        ("browser_click", json!({"ref": "p1:12"})),
        ("browser_click", json!({"x": 5, "y": 5})),
        ("browser_type", json!({"ref": "p1:12", "text": "Hallo"})),
        ("browser_select", json!({"ref": "p1:12"})),
        ("browser_set_input_files", json!({"ref": "p1:12"})),
        ("browser_download", json!({"ref": "p1:12"})),
        ("browser_dialog", json!({"action": "accept"})),
        ("browser_pointer", json!({"action": "double_click"})),
        ("browser_pointer", json!({"action": "drag"})),
        ("browser_pointer", json!({})),
        ("browser_something_new", json!({})),
    ] {
        assert_eq!(
            asks(tool, args.clone(), "Seite ansehen"),
            Some((RiskReason::Message, "mac_ui:nachricht".into())),
            "{tool} {args}"
        );
    }
    assert_eq!(
        asks("browser_click", json!({"ref": "p1:12"}), "Jetzt kaufen").map(|found| found.0),
        Some(RiskReason::Money),
        "the purpose still counts"
    );
    assert_eq!(
        asks(
            "browser_click",
            json!({"ref": "p1:12"}),
            "Datenschutz und Sicherheit"
        )
        .map(|found| found.0),
        Some(RiskReason::Message),
        "a reason without a card does not hide it"
    );
    for (tool, args) in [
        ("get_browser_state", json!({"pid": 7})),
        ("page", json!({"action": "get_text"})),
        ("browser_prepare", json!({})),
        ("browser_navigate", json!({"url": "https://example.com"})),
        ("browser_dialog", json!({"action": "inspect"})),
        ("browser_pointer", json!({"action": "hover"})),
        ("browser_pointer", json!({"action": "scroll", "delta_y": 5})),
    ] {
        assert_eq!(asks(tool, args.clone(), "Seite ansehen"), None, "{tool}");
    }
}

/// A phrase that is not written the way a label is compared never matches.
#[test]
fn the_lists_are_written_as_labels_are_compared() {
    for list in [
        UI_MONEY,
        UI_SEND,
        UI_PUBLISH,
        UI_DELETE,
        MONEY,
        SEND,
        PUBLISH,
        DELETE,
        CONFIRM,
        REVEAL,
        EXECUTE,
        ANSWER,
        NEXT,
        CHECKOUT,
        LIST_NOUNS,
        HARMLESS,
        FILLER,
        SETTINGS_APPS,
        PASSWORD_APPS,
        SYSTEM_APPS,
        TERMINAL_APPS,
        SECRET_WORDS,
        OPEN_CODES,
        CHAT_APPS,
        MAIL_APPS,
        CALCULATOR_CLEARS,
    ] {
        for phrase in list {
            assert_eq!(words_of(phrase), *phrase);
        }
    }
}
