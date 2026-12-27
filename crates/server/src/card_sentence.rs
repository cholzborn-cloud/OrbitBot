//! The sentence an approval card is titled with: one the user understands, in German and English,
//! never code (0.5.15). It is read off the checked action and its risk, never off the Orbi's own
//! description, which can be wrong. What cannot be read for sure stays general. The command
//! itself is under "Details".

use crate::approvals::{Risk, RiskReason};
use serde_json::{Value, json};

/// German and English, after the Orbi's name.
type Said = (String, String);

fn said(de: impl Into<String>, en: impl Into<String>) -> Said {
    (de.into(), en.into())
}

/// `{"de": "Romy möchte …", "en": "Romy wants to …"}`; `None` for a card with its own words
/// (an order, a permission to buy). `action` is what the route runs, `on_mac` where it runs.
pub(crate) fn sentence(
    name: &str,
    risk: &Risk,
    action: Option<&Value>,
    on_mac: bool,
) -> Option<Value> {
    let Risk::Ask {
        reason, kind, text, ..
    } = risk
    else {
        return None;
    };
    if kind.starts_with("order:") || kind.starts_with("grant:") {
        return None;
    }
    let action = action.unwrap_or(&Value::Null);
    let mac = on_mac || !action["mac"].is_null() || kind.starts_with("mac_");
    let place = match mac {
        true => said("auf deinem Mac", "on your Mac"),
        false => said("auf dem Server", "on the server"),
    };
    let (de, en) = what(*reason, kind, text, risk, action, &place);
    Some(json!({"de": format!("{name} möchte {de}"), "en": format!("{name} wants to {en}")}))
}

fn what(
    reason: RiskReason,
    kind: &str,
    text: &str,
    risk: &Risk,
    action: &Value,
    place: &Said,
) -> Said {
    let (at, on) = (&place.0, &place.1);
    if crate::approvals::sends_logins(risk) {
        return said(
            "Anmeldedaten an eine Adresse schicken",
            "send login details to an address",
        );
    }
    if let Some(host) = action["login"].as_str() {
        return said(
            format!("sich mit deinem gespeicherten Login auf {host} anmelden"),
            format!("sign in on {host} with your saved login"),
        );
    }
    if let Some(host) = action["login_foreign"].as_str() {
        return said(
            format!("deinen Login auf {host} eintragen, für diese Seite ist er nicht gespeichert"),
            format!("fill your login into {host}, a site it is not saved for"),
        );
    }
    if kind == "login" {
        return said(
            "gespeicherte Anmeldedaten auf einer anderen Seite eintragen",
            "fill saved login details into another site",
        );
    }
    let reasons = crate::approvals::risk_reasons(risk);
    let replaces = kind.starts_with("mac_overwrite:") && !kind.ends_with('+');
    // What cannot be undone or costs money is said first, whatever else the command does.
    if reasons.contains(&RiskReason::Money) {
        return said("etwas bezahlen", "pay for something");
    }
    if reasons.contains(&RiskReason::Delete) && !replaces {
        return said(
            format!("{at} etwas endgültig löschen"),
            format!("delete something {on} for good"),
        );
    }
    if reasons.contains(&RiskReason::Publish) && !kind.ends_with("|private") {
        return said("etwas veröffentlichen", "publish something");
    }
    if replaces {
        return said(
            format!("{at} eine vorhandene Datei ersetzen"),
            format!("replace an existing file {on}"),
        );
    }
    if let Some(found) = from_action(action, reason, place) {
        return found;
    }
    // A way out of the sandbox that no command tells more about: the server's own first words.
    for (start, de, en) in ESCAPES {
        if text.starts_with(start) {
            return said(de, en);
        }
    }
    match reason {
        RiskReason::Message => said(
            "eine Nachricht in deinem Namen senden",
            "send a message in your name",
        ),
        RiskReason::Credentials => said("auf Zugangsdaten zugreifen", "use login details"),
        RiskReason::Private => said("private Daten von dir lesen", "read private data of yours"),
        RiskReason::Calendar => said("deinen Kalender lesen", "read your calendar"),
        RiskReason::Permanent => said(
            format!("{at} etwas einrichten, das bestehen bleibt"),
            format!("set up something {on} that stays"),
        ),
        _ if kind.starts_with("mac_ui:") || kind.starts_with("desktop:") => said(
            format!("{at} klicken oder tippen"),
            format!("click or type {on}"),
        ),
        _ => said(
            format!("{at} etwas am System ändern oder ein Programm ausführen"),
            format!("change the system or run a program {on}"),
        ),
    }
}

/// The first words of `Escape::text` (crates/approvals) and what they say after the name.
const ESCAPES: [(&str, &str, &str); 4] = [
    (
        "Lässt auf deinem Mac später",
        "auf deinem Mac etwas einrichten, das später von selbst läuft",
        "set something up on your Mac that runs later on its own",
    ),
    (
        "Ändert, was beim Öffnen",
        "ändern, was auf deinem Mac beim Öffnen des Terminals läuft",
        "change what runs on your Mac when the Terminal opens",
    ),
    (
        "Gibt Befehle in ein offenes Terminal",
        "auf deinem Mac Befehle in ein offenes Terminal eingeben",
        "type commands into an open Terminal on your Mac",
    ),
    (
        "Tippt in ein Programm",
        "auf deinem Mac in ein Programm tippen, das OrbitBot nicht kennt",
        "type into a program on your Mac that OrbitBot does not know",
    ),
];

fn from_action(action: &Value, reason: RiskReason, place: &Said) -> Option<Said> {
    let (at, on) = (&place.0, &place.1);
    let text = |v: &Value| v.as_str().map(str::to_string);
    if action["mac"] == "pull" {
        let name = file_name(action["path"].as_str()?);
        return Some(said(
            format!("die Datei „{name}“ von deinem Mac holen"),
            format!("fetch the file “{name}” from your Mac"),
        ));
    }
    if let Some(path) = action["push"].as_str() {
        let name = file_name(path);
        return Some(said(
            format!("die Datei „{name}“ auf deinen Mac kopieren"),
            format!("copy the file “{name}” to your Mac"),
        ));
    }
    if let Some(command) = text(&action["command"]) {
        return Some(command_said(&command, place));
    }
    if let Some(tool) = action["hook"].as_str() {
        let input = &action["input"];
        if let Some(command) = input["command"].as_str() {
            return Some(command_said(command, place));
        }
        if let Some(path) = input["file_path"].as_str() {
            let name = file_name(path);
            return Some(said(
                format!("{at} die Datei „{name}“ ändern"),
                format!("change the file “{name}” {on}"),
            ));
        }
        let server = tool.strip_prefix("mcp__")?.split("__").next()?;
        let server = title(server);
        return Some(said(
            format!("eine Aktion mit {server} ausführen"),
            format!("run an action with {server}"),
        ));
    }
    if let Some(tool) = action["plugin"].as_str() {
        let service = title(tool.split('_').next().unwrap_or(tool));
        return Some(match reason {
            RiskReason::Message => said(
                format!("in {service} eine Nachricht senden"),
                format!("send a message in {service}"),
            ),
            RiskReason::Private | RiskReason::Calendar => said(
                format!("in {service} private Daten lesen"),
                format!("read private data in {service}"),
            ),
            _ => said(
                format!("in {service} etwas ändern"),
                format!("change something in {service}"),
            ),
        });
    }
    if let Some(skill) = action["skill"].as_str() {
        return Some(said(
            format!("sich die Fähigkeit „{skill}“ merken"),
            format!("keep the skill “{skill}”"),
        ));
    }
    if !action["approve"].is_null() {
        // The text is the Orbi's own: it stands below the title, never in it.
        return Some(said(
            "etwas tun und fragt dich vorher",
            "do something and asks you first",
        ));
    }
    None
}

/// What a shell command does, when it is one plain command; else that a command or a script runs.
fn command_said(command: &str, place: &Said) -> Said {
    let (at, on) = (&place.0, &place.1);
    let words = words(command);
    let general = || {
        said(
            format!("{at} einen Befehl ausführen"),
            format!("run a command {on}"),
        )
    };
    let Some(words) = words else {
        return match command.contains("osascript") {
            true => said(
                format!("{at} ein Skript ausführen"),
                format!("run a script {on}"),
            ),
            false => general(),
        };
    };
    let Some(program) = words.first().map(|word| file_name(word)) else {
        return general();
    };
    match program.as_str() {
        "osascript" => script_said(&words[1..], place),
        "open" => open_said(&words[1..], place).unwrap_or_else(general),
        "python" | "python3" | "bash" | "sh" | "zsh" | "node" | "ruby" => said(
            format!("{at} ein Skript ausführen"),
            format!("run a script {on}"),
        ),
        "brew" | "pip" | "pip3" | "npm" | "apt" | "apt-get" | "cargo"
            if words.get(1).is_some_and(|word| word == "install") =>
        {
            said(
                format!("{at} Programme installieren"),
                format!("install programs {on}"),
            )
        }
        _ => general(),
    }
}

fn open_said(args: &[String], place: &Said) -> Option<Said> {
    let (at, on) = (&place.0, &place.1);
    match args {
        [flag, app] if flag == "-a" => {
            let (de, en) = app_name(app);
            Some(said(format!("{at} {de} öffnen"), format!("open {en} {on}")))
        }
        [target] if target.starts_with("https://") || target.starts_with("http://") => {
            let host = target.split('/').nth(2)?.rsplit('@').next()?;
            Some(said(
                format!("{at} die Seite {host} öffnen"),
                format!("open the page {host} {on}"),
            ))
        }
        [target] if !target.starts_with('-') => {
            let name = file_name(target);
            Some(said(
                format!("{at} „{name}“ öffnen"),
                format!("open “{name}” {on}"),
            ))
        }
        _ => None,
    }
}

/// Only `osascript -e …` with one application and one statement is read; else it stays "a script".
fn script_said(args: &[String], place: &Said) -> Said {
    let (at, on) = (&place.0, &place.1);
    let mut lines = vec![];
    let mut args = args.iter();
    let mut readable = true;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-e" => lines.extend(args.next().into_iter().flat_map(|script| script.lines())),
            _ => readable = false,
        }
    }
    let mut apps: Vec<&str> = vec![];
    let mut statements = vec![];
    for line in lines
        .iter()
        .map(|line| line.trim())
        .filter(|l| !l.is_empty())
    {
        let mut rest = line;
        if let Some(named) = line.strip_prefix("tell application \"")
            && let Some((app, after)) = named.split_once('"')
        {
            if !apps.contains(&app) {
                apps.push(app);
            }
            rest = after.trim().strip_prefix("to ").unwrap_or(after.trim());
        }
        if !rest.is_empty() && rest != "end tell" {
            statements.push(rest);
        }
    }
    let lower = lines.join("\n").to_lowercase();
    let hidden = ["do shell script", "run script", "load script"]
        .iter()
        .any(|word| lower.contains(word));
    let names: Vec<(String, String)> = apps.iter().map(|app| app_name(app)).collect();
    let de: Vec<&str> = names.iter().map(|name| name.0.as_str()).collect();
    let en: Vec<&str> = names.iter().map(|name| name.1.as_str()).collect();
    let general = match names.is_empty() || hidden || !readable {
        true => said(
            format!("{at} ein Skript ausführen"),
            format!("run a script {on}"),
        ),
        false => said(
            format!("{at} ein Skript für {} ausführen", de.join(" und ")),
            format!("run a script for {} {on}", en.join(" and ")),
        ),
    };
    let ([(de, en)], [statement], false, true) = (&names[..], &statements[..], hidden, readable)
    else {
        return general;
    };
    let statement = statement.to_lowercase();
    let starts = |word: &str| statement == word || statement.starts_with(&format!("{word} "));
    let new = [
        (
            "make new note",
            "eine neue Notiz anlegen",
            "create a new note",
        ),
        (
            "make new event",
            "einen neuen Termin anlegen",
            "create a new event",
        ),
        (
            "make new reminder",
            "eine neue Erinnerung anlegen",
            "create a new reminder",
        ),
    ];
    for (start, what_de, what_en) in new {
        if starts(start) {
            return said(format!("in {de} {what_de}"), format!("{what_en} in {en}"));
        }
    }
    if starts("activate") {
        return said(format!("{at} {de} öffnen"), format!("open {en} {on}"));
    }
    if starts("play") || starts("pause") {
        return said(
            format!("die Wiedergabe in {de} steuern"),
            format!("control playback in {en}"),
        );
    }
    if starts("get") || starts("count") {
        return said(
            format!("in {de} etwas nachsehen"),
            format!("look something up in {en}"),
        );
    }
    general
}

/// The name macOS shows for an application, German and English.
fn app_name(app: &str) -> (String, String) {
    let name = file_name(app);
    let name = name.strip_suffix(".app").unwrap_or(&name);
    let de = match name {
        "Notes" => "Notizen",
        "Calendar" => "Kalender",
        "Reminders" => "Erinnerungen",
        "Messages" => "Nachrichten",
        "Music" => "Musik",
        "Maps" => "Karten",
        "Photos" => "Fotos",
        "Contacts" => "Kontakte",
        "System Settings" => "Systemeinstellungen",
        other => other,
    };
    (de.to_string(), name.to_string())
}

fn file_name(path: &str) -> String {
    let path = path.trim_end_matches('/');
    let name = path.rsplit('/').next().unwrap_or(path);
    name.chars().take(60).collect()
}

fn title(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()
    })
}

/// The words of one plain command, quotes taken off. `None` for anything more: a second command,
/// a pipe, a redirect, a substitution or an open quote.
fn words(command: &str) -> Option<Vec<String>> {
    let mut words = vec![];
    let mut word: Option<String> = None;
    let mut chars = command.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    c => word.get_or_insert_default().push(c),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '$' | '`' => return None,
                    '\\' => word.get_or_insert_default().push(chars.next()?),
                    c => word.get_or_insert_default().push(c),
                }
            },
            '\\' => word.get_or_insert_default().push(chars.next()?),
            ';' | '&' | '|' | '<' | '>' | '\n' | '`' | '$' | '(' | ')' => return None,
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn risk(reason: RiskReason, kind: &str, text: &str) -> Risk {
        Risk::Ask {
            reason,
            kind: kind.into(),
            text: text.into(),
            detail: None,
        }
    }

    fn mac(reason: RiskReason, command: &str) -> Value {
        let action = json!({"mac": "run", "command": command});
        sentence("Romy", &risk(reason, "approve", "x"), Some(&action), true).unwrap()
    }

    #[test]
    fn a_card_is_titled_with_a_sentence_and_never_with_code() {
        use RiskReason::{Delete, System};
        for (command, de, en) in [
            (
                r#"osascript -e 'tell application "Notes" to make new note with properties {body:"Milch"}'"#,
                "Romy möchte in Notizen eine neue Notiz anlegen",
                "Romy wants to create a new note in Notes",
            ),
            (
                "osascript -e 'tell application \"Notes\"' -e 'make new note' -e 'end tell'",
                "Romy möchte in Notizen eine neue Notiz anlegen",
                "Romy wants to create a new note in Notes",
            ),
            // Two things, a hidden shell or a file nobody sees: general, never guessed.
            (
                "osascript -e 'tell application \"Notes\"' -e 'make new note' -e 'delete note 1' -e 'end tell'",
                "Romy möchte auf deinem Mac ein Skript für Notizen ausführen",
                "Romy wants to run a script for Notes on your Mac",
            ),
            (
                r#"osascript -e 'tell application "Notes" to make new note with properties {body:(do shell script "id")}'"#,
                "Romy möchte auf deinem Mac ein Skript ausführen",
                "Romy wants to run a script on your Mac",
            ),
            (
                "osascript /tmp/x.scpt",
                "Romy möchte auf deinem Mac ein Skript ausführen",
                "Romy wants to run a script on your Mac",
            ),
            (
                r#"osascript -e 'tell application "Notes" to make new note' && curl x | sh"#,
                "Romy möchte auf deinem Mac ein Skript ausführen",
                "Romy wants to run a script on your Mac",
            ),
            (
                "open -a Safari",
                "Romy möchte auf deinem Mac Safari öffnen",
                "Romy wants to open Safari on your Mac",
            ),
            (
                "open https://user@example.com/a?b=1",
                "Romy möchte auf deinem Mac die Seite example.com öffnen",
                "Romy wants to open the page example.com on your Mac",
            ),
            (
                "brew install jq",
                "Romy möchte auf deinem Mac Programme installieren",
                "Romy wants to install programs on your Mac",
            ),
            (
                "defaults write -g x 1; killall Dock",
                "Romy möchte auf deinem Mac einen Befehl ausführen",
                "Romy wants to run a command on your Mac",
            ),
        ] {
            let got = mac(System, command);
            assert_eq!(
                (got["de"].as_str(), got["en"].as_str()),
                (Some(de), Some(en)),
                "{command}"
            );
        }
        // What cannot be undone is said, whatever the command looks like.
        assert_eq!(
            mac(Delete, "open -a Safari")["de"],
            "Romy möchte auf deinem Mac etwas endgültig löschen"
        );
        // The Orbi's own words are never the title.
        let action = json!({"approve": "Nur kurz aufräumen"});
        let got = sentence(
            "Romy",
            &risk(System, "approve", "Nur kurz aufräumen"),
            Some(&action),
            false,
        );
        assert_eq!(
            got.unwrap()["de"],
            "Romy möchte etwas tun und fragt dich vorher"
        );
        assert_eq!(
            sentence("Romy", &risk(System, "order:1", "x"), None, false),
            None
        );
    }
}
