//! Personal data stores on the user's Mac: contacts, messages, mail, calendar, reminders, notes,
//! photos, browser history, passwords and login details (`logins.rs`). A Mac command or file fetch
//! that reads one asks first (`privat`), unless the user's request is about exactly that data.

mod logins;
mod refusal;
mod request;

pub(crate) use logins::carried::opens_file;
pub use logins::carried::{Carried, carried_files};
pub use logins::folders::sent_folders;
pub use logins::packed::{Packed, Source, is_archive, sent_archives};
use serde_json::Value;

use super::{ActionPart, Risk, RiskReason, ask, bash, names_word, normalize_said, said};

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

/// The card for the stores `command` reads when it starts in `cwd`, `Free` when it reads none. A
/// calendar read is also a `kalender` action, so the user's rules for the calendar hold for it.
pub(super) fn private_read(tool: &str, command: &str, cwd: Option<&str>) -> Risk {
    let mut stores = stores_read(command);
    stores.extend(logins::read(command, cwd));
    let mut away = !stores.is_empty() && logins::sends_away(command);
    // `gh release upload v1 .env` reads nothing for anybody to see, and still hands it over.
    for store in logins::leaving::found(command, cwd) {
        away = true;
        if !stores.iter().any(|known| known.key == store.key) {
            stores.push(store);
        }
    }
    let places = logins::places(command, cwd);
    read_card(tool, &stores, &places, command, away)
}

/// Like `private_read` for a script the command writes and starts: it is also read as code.
pub(super) fn code_read(tool: &str, code: &str) -> Risk {
    let mut stores = logins::read_by_code(code);
    let mut away = !stores.is_empty() && logins::sends_away(code);
    if let Some(store) = logins::all_sent_by_code(code) {
        away = true;
        if !stores.iter().any(|known| known.key == store.key) {
            stores.push(store);
        }
    }
    // Where code reads cannot be told.
    read_card(tool, &stores, &["?".into()], code, away)
}

/// The card for a command that reads `stores`. One that also carries them `away` to another
/// computer is a message in the user's name: a request to read them does not cover it, and
/// neither does an earlier card for reading.
fn read_card(tool: &str, stores: &[&Store], places: &[String], command: &str, away: bool) -> Risk {
    let reads = card(tool, stores, places, &format!(": {}", command.trim()));
    if !away {
        return reads;
    }
    super::merge([sending(tool, stores, command, " von deinem Mac"), reads])
}

/// The card for a command on the Mac that packs a login file with a script it writes first: the
/// rest of the Mac's rules read the command without the text of its here-documents.
pub(super) fn packed_on_mac(command: &str) -> Risk {
    match command.contains("<<") && logins::packed::takes_login(command) {
        true => login_card(
            "mac_run",
            "Zugangsdaten",
            " von deinem Mac",
            &logins::leaving::files(command),
            &logins::leaving::addresses(command),
        ),
        false => Risk::Free,
    }
}

/// The card for login details that a command on the Orbi's own computer carries to another one.
/// Reading them there asks nobody; that they go out is a message only the card allows.
pub(super) fn logins_leave(command: &str) -> Risk {
    let _session = bash::Session::start();
    let stores = logins::leaving::found(command, Some("/orbitbot/workspace"));
    if bash::over() {
        return bash::unclear(command);
    }
    if stores.is_empty() {
        return Risk::Free;
    }
    let sends = sending("bash", &stores, command, "");
    let uses = ask(
        RiskReason::Credentials,
        "bash:geheimnis",
        "Liest Zugangsdaten",
        None,
        vec![ActionPart::new(RiskReason::Credentials, vec![])],
    );
    super::merge([sends, uses])
}

/// `risk` of something that goes to the addresses `to`, with the card of its own when `handed` (its
/// text, the names and the content of its files) holds login details.
pub fn with_logins(risk: Risk, handed: &Value, to: &[String]) -> Risk {
    let Risk::Ask { kind, .. } = &risk else {
        return risk;
    };
    let logins = logins_in_call(kind, handed, to);
    super::merge([logins, risk])
}

/// `risk` of a sending `command` whose `files` hold login details under other names.
pub fn with_login_files(risk: Risk, command: &str, files: &[String]) -> Risk {
    // A whole folder that goes out names no file: by itself such a command may ask nothing.
    let tool = match &risk {
        Risk::Ask { kind, .. } => kind.split(':').next().unwrap_or_default().to_string(),
        Risk::Free => "Bash".to_string(),
    };
    let to = logins::leaving::addresses(command);
    let logins = login_card(&tool, "Zugangsdaten", "", files, &to);
    bash::show_command(super::merge([logins, risk]), command)
}

/// The computers and people `command` hands something to, this computer left out: data or a file
/// that goes along with a call. Loading a page or writing links into a file sends nothing.
pub fn sends_to(command: &str) -> Vec<String> {
    logins::sends::hands_out(command)
}

/// What a plain load of `command` takes along in its address or headers that reads like private
/// data, with the computer it goes to.
pub fn loads_with(command: &str) -> Vec<(String, &'static str)> {
    logins::sends::takes_along(command)
}

/// The files `command` writes with a text that can be read, with that text.
pub fn written_scripts(command: &str) -> Vec<(String, String)> {
    super::bash::written_files(command)
}

/// Whether the text of a script goes to another computer.
pub fn goes_online(text: &str) -> bool {
    logins::sends::online(text)
}

/// The risk of starting a script the Orbi wrote, which goes online, after private data was read.
/// The reviewer of "Auto" looks at it, with the script in `detail`.
pub fn private_script(path: &str, detail: String) -> Risk {
    ask(
        RiskReason::Private,
        LOADED,
        format!("Startet nach dem Lesen privater Daten das Skript {path}, das ins Netz geht"),
        Some(detail),
        vec![ActionPart::new(
            RiskReason::Private,
            vec![vec![LOADED.into()]],
        )],
    )
}

/// Marks a `privat` risk about a load that takes something along.
const LOADED: &str = "after_private_load";

/// The risk of loading a page at `host` with `what` in it after private data was read. The
/// reviewer of "Auto" looks at it; it is no message.
pub fn private_load(host: &str, what: &str, detail: String) -> Risk {
    ask(
        RiskReason::Private,
        LOADED,
        format!("Lädt nach dem Lesen privater Daten eine Seite bei {host}, mitgeschickt: {what}"),
        Some(detail),
        vec![ActionPart::new(
            RiskReason::Private,
            vec![vec![LOADED.into()]],
        )],
    )
}

/// Whether `risk` read something private. A `private_load` alone reads nothing.
pub fn reads_private(risk: &Risk) -> bool {
    super::parts_of(risk).iter().any(|part| {
        part.reason == RiskReason::Private
            && !part.targets.iter().flatten().any(|key| key == LOADED)
    })
}

/// Whether `risk` is or holds a `private_load`.
pub fn is_private_load(risk: &Risk) -> bool {
    super::parts_of(risk)
        .iter()
        .any(|part| part.targets.iter().flatten().any(|key| key == LOADED))
}

/// `risk` when `command` sends an archive nobody could look into: a normal card that says so. The
/// user's words name where it goes, not what is in it.
pub fn with_unread_archive(risk: Risk, command: &str, names: &[String]) -> Risk {
    let tool = match &risk {
        Risk::Ask { kind, .. } => kind.split(':').next().unwrap_or_default().to_string(),
        Risk::Free => "Bash".to_string(),
    };
    let some = |all: Vec<String>, none: &str| match all.is_empty() {
        true => none.to_string(),
        false => all.into_iter().take(2).collect::<Vec<_>>().join(", "),
    };
    let named = names.iter().filter(|name| !name.is_empty()).cloned();
    let name = some(named.map(|name| format!(" ({name})")).take(1).collect(), "");
    let archive = format!("ein Archiv{name}");
    let to = some(logins::leaving::addresses(command), "einen anderen Rechner");
    let card = ask(
        RiskReason::Message,
        format!("{tool}:{}", RiskReason::Message.as_str()),
        format!("Schickt {archive} an {to}, Inhalt nicht geprüft"),
        None,
        // One target nobody can name: only the card allows it.
        vec![ActionPart::new(RiskReason::Message, vec![vec![]])],
    );
    bash::show_command(super::merge([card, risk]), command)
}

/// Whether a file with this name and `text` holds login details: it is never shown on a card.
pub fn holds_logins(name: &str, text: &str) -> bool {
    !logins::at(name).is_empty() || logins::leaving::holds_login(text)
}

/// Login details in what a tool hands to somebody: a file with them, or their text.
pub(super) fn logins_in_call(tool: &str, input: &Value, to: &[String]) -> Risk {
    let mut files = Vec::new();
    let mut held = false;
    walk_text(input, &mut |text| {
        let path = !text.contains(char::is_whitespace) && text.len() < 1000;
        if path && !logins::at(text).is_empty() {
            files.extend(logins::leaving::files(text));
        }
        held |= logins::leaving::holds_login(text);
    });
    if files.is_empty() && !held {
        return Risk::Free;
    }
    let to: Vec<String> = to.iter().map(|to| super::cover_words(to)).collect();
    login_card(tool, "Zugangsdaten", "", &files, &to)
}

fn walk_text(value: &Value, visit: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter().for_each(|item| walk_text(item, visit)),
        Value::Object(map) => map.values().for_each(|item| walk_text(item, visit)),
        _ => {}
    }
}

fn sending(tool: &str, stores: &[&Store], command: &str, from: &str) -> Risk {
    let logins = stores.iter().all(|store| logins::is_login(store));
    let what = if logins {
        "Zugangsdaten"
    } else {
        "private Daten"
    };
    let mut names = if logins {
        logins::leaving::files(command)
    } else {
        vec![]
    };
    if names.is_empty() {
        names = logins::keys::sent_elsewhere(command)
            .into_iter()
            .map(str::to_string)
            .collect();
    }
    if names.is_empty() {
        names = stores.iter().map(|store| store.label.to_string()).collect();
    }
    login_card(
        tool,
        what,
        from,
        &names,
        &logins::leaving::addresses(command),
    )
}

/// "Schickt Zugangsdaten (shop/.env) an fremd.example": which file goes where, never a value.
fn login_card(tool: &str, what: &str, from: &str, names: &[String], to: &[String]) -> Risk {
    let some = |all: &[String]| {
        let mut text = all.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
        if all.len() > 2 {
            text.push_str(&format!(" +{}", all.len() - 2));
        }
        text
    };
    let names = if names.is_empty() {
        String::new()
    } else {
        format!(" ({})", some(names))
    };
    let to = if to.is_empty() {
        "einen anderen Rechner".to_string()
    } else {
        some(to)
    };
    ask(
        RiskReason::Message,
        format!("{tool}:{}", RiskReason::Message.as_str()),
        format!("Schickt {what}{from}{names} an {to}"),
        None,
        // One target nobody can name: only the card allows it.
        vec![
            ActionPart::new(RiskReason::Message, vec![vec![]]),
            ActionPart::new(RiskReason::Credentials, vec![]),
        ],
    )
}

/// Whether `risk` is about login details that leave the computer (`login_card`): neither the user's
/// words nor an earlier card nor the reviewer of the Auto mode stands in for the card.
pub fn sends_logins(risk: &Risk) -> bool {
    let parts = super::parts_of(risk);
    let has = |test: &dyn Fn(&ActionPart) -> bool| parts.iter().any(test);
    has(&|part| {
        part.reason == RiskReason::Message && part.targets.iter().any(|names| names.is_empty())
    }) && (has(&|part| part.reason == RiskReason::Credentials)
        || has(&|part| {
            part.reason == RiskReason::Private
                && part.targets.iter().flatten().any(|key| logins::is_key(key))
        }))
}

/// `places`: where login details are read from (`logins::places`), for a request naming a folder.
fn card(tool: &str, stores: &[&Store], places: &[String], how: &str) -> Risk {
    if stores.is_empty() {
        return Risk::Free;
    }
    let labels: Vec<_> = stores.iter().map(|store| store.label).collect();
    let mut parts = vec![ActionPart::new(
        RiskReason::Private,
        stores
            .iter()
            .map(|store| {
                let key = store.key;
                let wheres = places.iter().filter(|_| logins::is_login(store));
                let wheres = wheres.map(|place| match format!("{key}@{place}") {
                    // What looks like a secret is left out of a card's parts: not the doubt.
                    target if crate::looks_like_secret(&target) => format!("{key}@?"),
                    target => target,
                });
                [key.to_string()].into_iter().chain(wheres).collect()
            })
            .collect(),
    )];
    if stores.iter().any(|store| store.key == "calendar") {
        parts.push(ActionPart::new(RiskReason::Calendar, vec![]));
    }
    let labels = labels.join(", ");
    let text = if stores.iter().all(|store| logins::is_login(store)) {
        format!("Liest Zugangsdaten auf deinem Mac ({labels}){how}")
    } else {
        format!(
            "Liest private Daten ({}){}{how}",
            labels,
            if how.starts_with(':') { "" } else { " " }
        )
    };
    ask(
        RiskReason::Private,
        format!("{tool}:{}", RiskReason::Private.as_str()),
        text,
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
    card(
        "mac_ui_private",
        &stores,
        &[],
        "über die Bildschirmsteuerung",
    )
}

/// A Mac file fetched with `botctl mac pull`: asks when it belongs to a personal data store.
pub fn classify_mac_pull(path: &str) -> Risk {
    // Quoted as one word, so a path with spaces is read as one.
    let quoted = format!("'{}'", path.replace('\'', ""));
    let mut stores = stores_read(&quoted);
    stores.extend(logins::at(path));
    let places = logins::places(&format!("cat {quoted}"), None);
    card("mac_pull", &stores, &places, &format!(": {quoted}"))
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
    // "env_files@f:~/app/.env": where, for a request that names a folder.
    if let Some((_, place)) = key.split_once('@') {
        return logins::is_asked_place(request, place);
    }
    let store = STORES.iter().find(|store| store.key == key);
    let things = store.map_or_else(|| logins::words(key), |store| store.said);
    if refusal::forbids(request, key, things) {
        return false;
    }
    // What a mail or somebody else says in the message asks for nothing.
    if logins::is_key(key) {
        return request::asks(request, key);
    }
    let said = normalize_said(&said::own_lines(request));
    store.is_some_and(|store| {
        store.said.iter().any(|word| {
            // "steht morgen an" holds "morgen an"; a negated clause asks for nothing.
            names_word(&said, word) && said.find(word).is_some_and(|at| !negated(&said, at))
        })
    })
}
