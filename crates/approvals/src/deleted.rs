//! What a tool of a connected app deletes, in the words of the card: "Löscht einen Termin endgültig:
//! Google Calendar". Read from the tool's name only. `core/i18n.js` has the English of every line.

/// The words of a tool's name, one of them, several of them. The last word of a name counts:
/// `delete_repository_secret` deletes the secret.
const DELETED: &[(&[&str], &str, &str)] = &[
    (
        &["event", "meeting", "appointment"],
        "einen Termin",
        "mehrere Termine",
    ),
    (&["calendar"], "einen Kalender", "mehrere Kalender"),
    (&["task", "todo"], "eine Aufgabe", "mehrere Aufgaben"),
    (&["reminder"], "eine Erinnerung", "mehrere Erinnerungen"),
    (&["email", "mail"], "eine Mail", "mehrere Mails"),
    (&["message"], "eine Nachricht", "mehrere Nachrichten"),
    (
        &["thread", "conversation", "chat"],
        "einen Verlauf",
        "mehrere Verläufe",
    ),
    (&["draft"], "einen Entwurf", "mehrere Entwürfe"),
    (
        &["file", "document", "attachment"],
        "eine Datei",
        "mehrere Dateien",
    ),
    (&["folder", "directory"], "einen Ordner", "mehrere Ordner"),
    (&["page"], "eine Seite", "mehrere Seiten"),
    (&["block"], "einen Abschnitt", "mehrere Abschnitte"),
    (&["note"], "eine Notiz", "mehrere Notizen"),
    (&["comment"], "einen Kommentar", "mehrere Kommentare"),
    (&["label", "tag"], "ein Label", "mehrere Labels"),
    (&["post", "tweet"], "einen Beitrag", "mehrere Beiträge"),
    (&["video"], "ein Video", "mehrere Videos"),
    (&["photo", "image"], "ein Bild", "mehrere Bilder"),
    (&["playlist"], "eine Playlist", "mehrere Playlists"),
    (&["contact"], "einen Kontakt", "mehrere Kontakte"),
    (&["list"], "eine Liste", "mehrere Listen"),
    (&["card"], "eine Karte", "mehrere Karten"),
    (&["board"], "ein Board", "mehrere Boards"),
    (&["project"], "ein Projekt", "mehrere Projekte"),
    (&["issue", "ticket"], "ein Ticket", "mehrere Tickets"),
    (&["channel"], "einen Kanal", "mehrere Kanäle"),
    (
        &["repository", "repo"],
        "ein Repository",
        "mehrere Repositorys",
    ),
    (&["branch"], "einen Branch", "mehrere Branches"),
    (&["release"], "ein Release", "mehrere Releases"),
    (&["secret"], "ein Geheimnis", "mehrere Geheimnisse"),
    (&["webhook"], "einen Webhook", "mehrere Webhooks"),
    (&["row"], "eine Zeile", "mehrere Zeilen"),
    (&["column"], "eine Spalte", "mehrere Spalten"),
    (&["table"], "eine Tabelle", "mehrere Tabellen"),
    (
        &["sheet", "spreadsheet"],
        "ein Tabellenblatt",
        "mehrere Tabellenblätter",
    ),
    (&["database"], "eine Datenbank", "mehrere Datenbanken"),
    (
        &["record", "entry", "item"],
        "einen Eintrag",
        "mehrere Einträge",
    ),
    (&["user", "member"], "eine Person", "mehrere Personen"),
];

/// The first word of a Composio name, or the name of the connection.
const APPS: &[(&str, &str)] = &[
    ("googlecalendar", "Google Calendar"),
    ("googledrive", "Google Drive"),
    ("googledocs", "Google Docs"),
    ("googlesheets", "Google Sheets"),
    ("googletasks", "Google Tasks"),
    ("googlephotos", "Google Photos"),
    ("gmail", "Gmail"),
    ("outlook", "Outlook"),
    ("notion", "Notion"),
    ("slack", "Slack"),
    ("discord", "Discord"),
    ("telegram", "Telegram"),
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("linear", "Linear"),
    ("jira", "Jira"),
    ("trello", "Trello"),
    ("asana", "Asana"),
    ("todoist", "Todoist"),
    ("hubspot", "HubSpot"),
    ("airtable", "Airtable"),
    ("dropbox", "Dropbox"),
    ("supabase", "Supabase"),
    ("youtube", "YouTube"),
    ("spotify", "Spotify"),
    ("twitter", "X"),
];

const VERBS: &[&str] = &[
    "delete", "remove", "destroy", "trash", "purge", "drop", "erase",
];

/// `words`: those of the tool's name.
pub(super) fn text(server: &str, words: &[String]) -> String {
    let server = server.to_lowercase();
    let known = |word: &str| {
        APPS.iter()
            .find(|(key, _)| *key == word)
            .map(|(_, name)| *name)
    };
    let first = words.first().map(String::as_str).unwrap_or_default();
    let app = known(first).or_else(|| known(&server));
    let after = usize::from(known(first).is_some());
    let words: Vec<&str> = words[after.min(words.len())..]
        .iter()
        .map(String::as_str)
        .collect();
    let thing = object(&words);
    let app = app.map(|app| format!(": {app}")).unwrap_or_default();
    match thing {
        Some(thing) => format!("Löscht {thing} endgültig{app}"),
        // Better the name of the tool than nothing at all.
        None => {
            let joint = if app.is_empty() { ": " } else { ", " };
            format!("Löscht etwas endgültig{app}{joint}{}", words.join(" "))
        }
    }
}

fn object(words: &[&str]) -> Option<&'static str> {
    let verb = words.iter().position(|word| VERBS.contains(word))?;
    // `delete_folder_or_file`, `delete_all_…`: which, or how much, one word does not say.
    if words
        .iter()
        .any(|word| ["or", "and", "all", "everything"].contains(word))
    {
        return None;
    }
    let after = &words[verb + 1..];
    let end = after
        .iter()
        .position(|word| ["from", "in", "of", "by", "on", "with", "for", "to"].contains(word))
        .unwrap_or(after.len());
    // `event_delete` names it before.
    let named = if end == 0 {
        &words[..verb]
    } else {
        &after[..end]
    };
    let mut named = named.to_vec();
    while matches!(named.last(), Some(&("id" | "ids" | "tool" | "permanently"))) {
        named.pop();
    }
    let last = *named.last()?;
    let one = match last {
        "repositories" | "directories" | "entries" => &format!("{}y", &last[..last.len() - 3]),
        "branches" => "branch",
        _ => last.strip_suffix('s').unwrap_or(last),
    };
    let several = one != last
        || words
            .iter()
            .any(|word| ["batch", "bulk", "multiple"].contains(word));
    DELETED
        .iter()
        .find(|(names, ..)| names.contains(&one))
        .map(|(_, single, many)| if several { *many } else { *single })
}

#[test]
fn the_card_says_what_an_app_deletes() {
    for (tool, said) in [
        (
            "mcp__composio__GOOGLECALENDAR_DELETE_EVENT",
            "Löscht einen Termin endgültig: Google Calendar",
        ),
        (
            "mcp__composio__GMAIL_BATCH_DELETE_MESSAGES",
            "Löscht mehrere Nachrichten endgültig: Gmail",
        ),
        (
            "mcp__composio__TODOIST_DELETE_TASK",
            "Löscht eine Aufgabe endgültig: Todoist",
        ),
        (
            "mcp__github__delete_repository_secret",
            "Löscht ein Geheimnis endgültig: GitHub",
        ),
        (
            "mcp__github__delete_file",
            "Löscht eine Datei endgültig: GitHub",
        ),
        (
            "mcp__mein_kram__delete_note_by_id",
            "Löscht eine Notiz endgültig",
        ),
        (
            "mcp__composio__GOOGLEDRIVE_DELETE_FOLDER_OR_FILE",
            "Löscht etwas endgültig: Google Drive, delete folder or file",
        ),
        (
            "mcp__mein_kram__delete_gizmo",
            "Löscht etwas endgültig: delete gizmo",
        ),
    ] {
        let super::Risk::Ask { text, .. } = super::classify_tool(tool, &serde_json::json!({}))
        else {
            panic!("{tool} asks nothing");
        };
        assert_eq!(text, said, "{tool}");
    }
}
