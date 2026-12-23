//! Personal data stores on the user's Mac: contacts, messages, mail, calendar, reminders, notes,
//! photos, browser history and passwords. A Mac command or file fetch that reads one asks first
//! (`privat`), unless the user's request is about exactly that data.

use serde_json::Value;

use super::{ActionPart, Risk, RiskReason, ask, bash, names_word, normalize_said};

struct Store {
    /// The target kept in the card's parts.
    key: &'static str,
    label: &'static str,
    /// Apps an AppleScript or JXA script talks to (lower case).
    apps: &'static [&'static str],
    /// Parts of a path or of a command that reach the store's data (lower case).
    paths: &'static [&'static str],
    /// Programs and framework types that read it (lower case, whole words).
    programs: &'static [&'static str],
    /// Words with which the user's request asks for this data.
    said: &'static [&'static str],
}

const STORES: &[Store] = &[
    Store {
        key: "contacts",
        label: "Kontakte",
        apps: &["contacts", "kontakte", "address book"],
        paths: &["application support/addressbook", ".abcddb", ".abcdp"],
        programs: &["cncontactstore", "abaddressbook"],
        said: &[
            "kontakt",
            "contact",
            "adressbuch",
            "address book",
            "meine adresse",
            "my address",
            "wo wohne ich",
            "nummer von",
            "telefonnummer",
            "nachricht",
            "message",
            "imessage",
            "sms",
            "anruf",
            "mail",
            "email",
        ],
    },
    Store {
        key: "messages",
        label: "Nachrichten",
        apps: &["messages", "nachrichten"],
        paths: &["library/messages", "chat.db"],
        programs: &["imsg"],
        said: &[
            "nachricht",
            "message",
            "imessage",
            "sms",
            "geschrieben",
            "chat mit",
        ],
    },
    Store {
        key: "mail",
        label: "Mails",
        apps: &["mail"],
        paths: &["library/mail/", "library/mail ", ".emlx", "envelope index"],
        programs: &[],
        said: &[
            "mail",
            "email",
            "e-mail",
            "postfach",
            "posteingang",
            "inbox",
        ],
    },
    Store {
        key: "calendar",
        label: "Kalender",
        apps: &["calendar", "kalender", "ical"],
        paths: &[
            "library/calendars",
            "group.com.apple.calendar",
            ".calendar/events",
        ],
        programs: &["icalbuddy", "ekeventstore"],
        said: &[
            "termin",
            "kalender",
            "calendar",
            "appointment",
            "meeting",
            "schedule",
            "agenda",
            "steht an",
            "heute an",
            "morgen an",
            "woche an",
            "vorhabe",
            "zeit habe",
            "zeit hab",
            "frei habe",
            "frei hab",
            "am i free",
            "plans",
        ],
    },
    Store {
        key: "reminders",
        label: "Erinnerungen",
        apps: &["reminders", "erinnerungen"],
        paths: &["library/reminders", "group.com.apple.reminders"],
        programs: &["remindctl", "reminders-cli"],
        said: &[
            "erinner",
            "reminder",
            "remind",
            "aufgabe",
            "todo",
            "to-do",
            "liste",
            "steht an",
            "heute an",
            "morgen an",
            "woche an",
        ],
    },
    Store {
        key: "notes",
        label: "Notizen",
        apps: &["notes", "notizen"],
        paths: &["group.com.apple.notes", "notestore.sqlite"],
        programs: &[],
        said: &["notiz", "note"],
    },
    Store {
        key: "photos",
        label: "Fotos",
        apps: &["photos", "fotos"],
        paths: &[".photoslibrary", "photos.sqlite"],
        programs: &["phasset", "osxphotos"],
        said: &["foto", "photo", "bild", "picture", "aufnahme"],
    },
    Store {
        key: "browser",
        label: "Browserverlauf",
        apps: &[],
        paths: &[
            "library/safari",
            "application support/google/chrome",
            "application support/bravesoftware",
            "application support/microsoft edge",
            "application support/arc/",
            "application support/firefox",
        ],
        programs: &[],
        said: &[
            "verlauf",
            "history",
            "lesezeichen",
            "bookmark",
            "webseite",
            "website",
            "cookie",
        ],
    },
    Store {
        key: "passwords",
        label: "Passwörter",
        apps: &["keychain access", "passwords", "passwörter"],
        paths: &["library/keychains", "login.keychain"],
        programs: &[
            "find-generic-password",
            "find-internet-password",
            "dump-keychain",
        ],
        said: &[
            "passwort",
            "passwörter",
            "password",
            "kennwort",
            "schlüsselbund",
            "keychain",
        ],
    },
];

/// The stores a command reads, judged by its text as written and as the shell passes it on
/// (quotes and escapes gone).
fn stores_read(command: &str) -> Vec<&'static Store> {
    let written = command.to_lowercase();
    let passed = bash::tokenize(command).join(" ").to_lowercase();
    let texts = [written, passed];
    STORES
        .iter()
        .filter(|store| texts.iter().any(|text| reads(store, text)))
        .collect()
}

fn reads(store: &Store, text: &str) -> bool {
    store.paths.iter().any(|path| {
        let path = path.trim_end_matches([' ', '/']);
        text.match_indices(path).any(|(at, _)| {
            // "library/mail" is no "library/mailmate".
            !path.ends_with("library/mail")
                || !text[at + path.len()..].starts_with(char::is_alphanumeric)
        })
    }) || store.programs.iter().any(|program| {
        text.match_indices(program).any(|(at, _)| {
            !text[..at].ends_with(char::is_alphanumeric)
                && !text[at + program.len()..].starts_with(char::is_alphanumeric)
        })
    }) || store.apps.iter().any(|app| tells(text, app))
}

/// `tell app "X"`, `tell application "X"`, `application("X")`, `Application('X')`, also with the
/// quotes escaped or already removed by the shell.
fn tells(text: &str, app: &str) -> bool {
    text.match_indices(app).any(|(at, _)| {
        if text[at + app.len()..].starts_with(char::is_alphanumeric) {
            return false;
        }
        let before = text[..at].trim_end_matches([' ', '"', '\'', '\\', '(']);
        ["application", "app", "application id"].iter().any(|word| {
            before
                .strip_suffix(word)
                .is_some_and(|rest| !rest.ends_with(char::is_alphanumeric))
        }) && !before.ends_with("-a")
    })
}

/// The card for the stores `command` reads, `Free` when it reads none. A calendar read is also
/// a `kalender` action, so the user's rules for the calendar hold for it.
pub(super) fn private_read(tool: &str, command: &str) -> Risk {
    card(
        tool,
        &stores_read(command),
        &format!(": {}", command.trim()),
    )
}

fn card(tool: &str, stores: &[&Store], how: &str) -> Risk {
    if stores.is_empty() {
        return Risk::Free;
    }
    let labels: Vec<_> = stores.iter().map(|store| store.label).collect();
    let mut parts = vec![ActionPart::new(
        RiskReason::Private,
        stores
            .iter()
            .map(|store| vec![store.key.to_string()])
            .collect(),
    )];
    if stores.iter().any(|store| store.key == "calendar") {
        parts.push(ActionPart::new(RiskReason::Calendar, vec![]));
    }
    ask(
        RiskReason::Private,
        format!("{tool}:{}", RiskReason::Private.as_str()),
        format!(
            "Liest private Daten ({}){}{how}",
            labels.join(", "),
            if how.starts_with(':') { "" } else { " " }
        ),
        None,
        parts,
    )
}

/// The bundle ids of the stores' own apps, as the screen driver names them.
const BUNDLES: [(&str, &str); 9] = [
    ("com.apple.addressbook", "contacts"),
    ("com.apple.mobilesms", "messages"),
    ("com.apple.mail", "mail"),
    ("com.apple.ical", "calendar"),
    ("com.apple.reminders", "reminders"),
    ("com.apple.notes", "notes"),
    ("com.apple.photos", "photos"),
    ("com.apple.keychainaccess", "passwords"),
    ("com.apple.passwords", "passwords"),
];

/// The process and window numbers a screen driver call points at, on any level (`run_steps`
/// holds whole calls). The server asks the driver which app each of them is.
pub fn mac_ui_targets(args: &Value) -> Vec<(&'static str, i64)> {
    let mut out = Vec::new();
    walk(args, &mut |key, value| {
        let key = match key {
            "pid" => "pid",
            "window_id" => "window_id",
            _ => return,
        };
        if let Some(id) = value
            .as_i64()
            .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        {
            out.push((key, id));
        }
    });
    out
}

/// The app names and bundle ids that `list` (the driver's `list_apps` or `list_windows`) gives for
/// these numbers.
pub fn mac_ui_apps_of(list: &Value, targets: &[(&str, i64)]) -> Vec<String> {
    fn find(value: &Value, targets: &[(&str, i64)], out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                let hit = targets
                    .iter()
                    .any(|(key, id)| map.get(*key).and_then(Value::as_i64) == Some(*id));
                if hit {
                    for key in ["name", "app_name", "app", "bundle_id"] {
                        out.extend(map.get(key).and_then(Value::as_str).map(String::from));
                    }
                }
                map.values().for_each(|v| find(v, targets, out));
            }
            Value::Array(items) => items.iter().for_each(|v| find(v, targets, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    find(list, targets, &mut out);
    out
}

fn walk(value: &Value, visit: &mut impl FnMut(&str, &Value)) {
    match value {
        Value::Object(map) => map.iter().for_each(|(key, value)| {
            visit(key, value);
            walk(value, visit);
        }),
        Value::Array(items) => items.iter().for_each(|value| walk(value, visit)),
        _ => {}
    }
}

/// Opening, reading or using an app that holds personal data by screen control asks like reading
/// it with a command. `resolved` are the apps behind the call's process and window numbers. Listing
/// apps and windows is free, and so is every other app.
pub fn classify_mac_ui_private(tool: &str, args: &Value, resolved: &[String]) -> Risk {
    if matches!(tool, "list_apps" | "list_windows") {
        return Risk::Free;
    }
    let mut named: Vec<String> = resolved.to_vec();
    let mut scripts = String::new();
    walk(args, &mut |key, value| match (key, value.as_str()) {
        ("name" | "app" | "app_name" | "application" | "bundle_id", Some(text)) => {
            named.push(text.to_string());
        }
        ("script" | "code", Some(text)) => scripts.push_str(&text.to_lowercase()),
        _ => {}
    });
    let named: Vec<String> = named
        .iter()
        .map(|n| n.trim().to_lowercase().trim_end_matches(".app").to_string())
        .collect();
    let in_script = |word: &str| {
        ['\'', '"', '`']
            .iter()
            .any(|q| scripts.contains(&format!("{q}{word}{q}")))
    };
    let stores: Vec<&Store> = STORES
        .iter()
        .filter(|store| {
            let bundles = || {
                BUNDLES
                    .iter()
                    .filter(|(_, key)| *key == store.key)
                    .map(|(bundle, _)| *bundle)
            };
            store
                .apps
                .iter()
                .copied()
                .chain(bundles())
                .any(|app| named.iter().any(|n| n == app) || in_script(app))
        })
        .collect();
    card("mac_ui_private", &stores, "über die Bildschirmsteuerung")
}

/// A Mac file fetched with `botctl mac pull`: asks when it belongs to a personal data store.
pub fn classify_mac_pull(path: &str) -> Risk {
    // Quoted as one word, so a path with spaces is read as one.
    private_read("mac_pull", &format!("'{}'", path.replace('\'', "")))
}

/// "schau nicht in meine Kontakte": a "no" before the word in the same clause asks for nothing.
fn negated(said: &str, at: usize) -> bool {
    said[..at]
        .rsplit(['.', '!', '?', ',', ';'])
        .next()
        .unwrap_or_default()
        .split(' ')
        .any(|word| ["nicht", "kein", "keine", "not", "dont", "never", "ohne"].contains(&word))
}

/// Whether `request` (the user's own words) asks for the data of the store `key`.
pub(super) fn said_store(request: &str, key: &str) -> bool {
    let said = normalize_said(request);
    STORES
        .iter()
        .find(|store| store.key == key)
        .is_some_and(|store| {
            store.said.iter().any(|word| {
                // "steht morgen an" holds "morgen an"; a negated clause asks for nothing.
                names_word(&said, word) && said.find(word).is_some_and(|at| !negated(&said, at))
            })
        })
}
