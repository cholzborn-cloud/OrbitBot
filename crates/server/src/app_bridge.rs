//! Orbis use the app like the user (maintainer, 2026-12-07, ADR 24): `botctl app METHOD PATH`
//! reaches every user route through `/api/orbi/app/*`. Each route has one class here: free,
//! only after an approval card, or never. A unit test fails when a route of the user API has no
//! class, so a new feature cannot ship without that decision. The guide (`botctl app guide`) is
//! `docs/api.md` itself, compiled in, so it changes with every route.

use crate::approvals::RiskReason;

/// What an Orbi may do with one route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Like the user, without a card.
    Free,
    /// Always after an approval card that shows the request; the German label says what.
    Card(RiskReason, &'static str),
    /// Never through the bridge; the German text says why.
    Never(&'static str),
}

use Access::{Card, Free, Never};
use RiskReason::{Delete, Permanent, System};

const SECRETS: Access = Never("Zugangsdaten und der Tresor bleiben beim Nutzer.");
const OWN_WORDS: Access =
    Never("Das spräche im Namen des Nutzers. Frag andere Orbis mit `botctl ask`.");
const DECIDES: Access = Never("Über Freigaben entscheidet nur der Nutzer.");
const DRAFTS: Access =
    Never("Entwürfe schickt nur der Nutzer ab; nutz `botctl draft`/`botctl send`.");
const HOST_COMMAND: Access = Never(
    "Ein MCP-Server mit eigenem Befehl läuft auf dem Server selbst, nicht in deinem Container. Den richtet nur der Nutzer in den Einstellungen ein.",
);
const BRAIN_READS: Access = Never(
    "Das ist die Brain-Ansicht des Nutzers. Notizen suchst und liest du mit `botctl brain search` und `botctl brain read`.",
);
const BRAIN_PICK_REFUSED: &str =
    "Den Brain-Ordner wählt nur der Nutzer am Mac. Nutz `botctl brain`.";
const STREAM: Access = Never("Ein Live-Stream, nichts für `botctl app`.");

/// Every user route (method, path under `/api`, access). Kept in the order of the router.
pub const ROUTES: &[(&str, &str, Access)] = &[
    ("GET", "/state", Free),
    ("GET", "/mac", Free),
    ("GET", "/events", STREAM),
    ("GET", "/settings", Free),
    ("GET", "/run-limit", Free),
    (
        "PUT",
        "/settings",
        Card(System, "Einstellungen der App ändern"),
    ),
    ("GET", "/instructions", Free),
    (
        "PUT",
        "/instructions",
        Card(Permanent, "Anweisungen für alle Orbis ändern"),
    ),
    (
        "POST",
        "/migrations/browser",
        Never("Nur für die App selbst."),
    ),
    ("POST", "/brain/pick", Never(BRAIN_PICK_REFUSED)),
    ("GET", "/brain/notes", BRAIN_READS),
    ("GET", "/brain/note", BRAIN_READS),
    (
        "GET",
        "/search",
        Never(
            "Die Suche gehört dem Nutzer. Was alle Orbis getan haben, findest du mit `botctl find \"<Wörter>\"`, wenn dein Computer das schon kann.",
        ),
    ),
    ("GET", "/usage", Free),
    ("GET", "/provider-limits", Free),
    ("GET", "/mac-moves", Free),
    ("POST", "/mac-moves/{id}/retry", Free),
    ("POST", "/mac-moves/{id}/cancel", Free),
    (
        "DELETE",
        "/mac-moves/{id}",
        Never("Eine Datei, die noch nicht auf dem Mac ist, löscht nur der Nutzer."),
    ),
    (
        "GET",
        "/turns/{turn}/steps",
        Never("Die Schritte der Läufe sieht nur der Nutzer."),
    ),
    ("GET", "/delegations", Free),
    ("POST", "/delegations/{id}/stop", Free),
    ("GET", "/pairs/{a}/{b}", Free),
    ("GET", "/harnesses/{name}/models", Free),
    ("GET", "/harnesses/auth", Free),
    ("PUT", "/harnesses/{name}/key", SECRETS),
    ("DELETE", "/harnesses/{name}/key", SECRETS),
    (
        "POST",
        "/harnesses/install",
        Card(System, "Programme installieren"),
    ),
    (
        "POST",
        "/speech/install",
        Card(System, "Spracheingabe installieren"),
    ),
    (
        "DELETE",
        "/speech/install",
        Card(Delete, "Spracheingabe entfernen"),
    ),
    ("GET", "/setup", Free),
    (
        "POST",
        "/setup/retry",
        Card(System, "Einrichtung neu starten"),
    ),
    ("POST", "/harnesses/{name}/login", SECRETS),
    ("DELETE", "/harnesses/{name}/login", SECRETS),
    ("GET", "/logins/{id}", SECRETS),
    ("DELETE", "/logins/{id}", SECRETS),
    ("POST", "/logins/{id}/input", SECRETS),
    ("GET", "/bots", Free),
    ("POST", "/bots", Free),
    ("PATCH", "/bots/{id}", Free),
    ("DELETE", "/bots/{id}", Card(Delete, "Orbi löschen")),
    ("GET", "/bots/{id}/messages", Free),
    ("POST", "/bots/{id}/messages", OWN_WORDS),
    ("DELETE", "/bots/{id}/messages", Card(Delete, "Chat leeren")),
    ("POST", "/messages/{id}/reactions", OWN_WORDS),
    ("GET", "/bots/{id}/attachments", Free),
    ("POST", "/bots/{id}/attachments", Free),
    ("POST", "/bots/{id}/folders", Free),
    ("PUT", "/bots/{id}/folders/{upload}/files", Free),
    ("POST", "/bots/{id}/folders/{upload}/done", Free),
    ("DELETE", "/bots/{id}/folders/{upload}", Free),
    ("GET", "/attachments/{id}", Free),
    ("GET", "/attachments/{id}/original", Free),
    ("GET", "/attachments/{id}/preview", Free),
    (
        "GET",
        "/map",
        Never("Karten zeichnet die App selbst; zeig eine Karte mit `botctl show`."),
    ),
    (
        "GET",
        "/logos/{domain}",
        Never("Logos zeichnet die App selbst; Orbis rufen keine Logos ab."),
    ),
    ("DELETE", "/attachments/{id}", Card(Delete, "Datei löschen")),
    (
        "GET",
        "/memory/trash",
        Never("Die aussortierten Einträge aller Orbis sind nur für den Nutzer."),
    ),
    (
        "POST",
        "/memory/trash/{id}/restore",
        Never("Nur der Nutzer holt aussortierte Einträge zurück."),
    ),
    (
        "DELETE",
        "/memory/trash/{id}",
        Never("Nur der Nutzer löscht aussortierte Einträge endgültig."),
    ),
    ("GET", "/bots/{id}/log", Free),
    ("GET", "/bots/{id}/memory", Free),
    (
        "GET",
        "/memory/summary",
        Never("Die Zusammenfassung zeigt das Gedächtnis aller Orbis und ist nur für den Nutzer."),
    ),
    (
        "POST",
        "/memory/summary",
        Never("Die Zusammenfassung zeigt das Gedächtnis aller Orbis und ist nur für den Nutzer."),
    ),
    (
        "POST",
        "/bots/{id}/reset",
        Card(Delete, "Computer eines Orbis zurücksetzen"),
    ),
    (
        "POST",
        "/bots/{id}/wipe",
        Card(Delete, "Computer eines Orbis löschen"),
    ),
    ("POST", "/bots/{id}/read", Free),
    ("POST", "/bots/{id}/stop", Free),
    ("POST", "/bots/{id}/pause", Free),
    ("POST", "/bots/{id}/connect-link", Free),
    (
        "POST",
        "/bots/{id}/retry",
        Never("Einen neuen Versuch startet nur der Nutzer."),
    ),
    ("GET", "/bots/{id}/screen", STREAM),
    (
        "POST",
        "/bots/{id}/takeover",
        Never("Den Bildschirm übernimmt nur der Nutzer."),
    ),
    ("GET", "/bots/{id}/routines", Free),
    ("POST", "/bots/{id}/routines", Free),
    ("PATCH", "/routines/{id}", Free),
    ("DELETE", "/routines/{id}", Card(Delete, "Routine löschen")),
    ("POST", "/routines/{id}/run", Free),
    ("GET", "/routines/{id}/runs", Free),
    ("GET", "/routines/{id}/mail-events", Free),
    // Purchase grants (ADR 30): the Orbi may read a grant. Making and revoking one is the user's;
    // the Orbi asks with `botctl grant request`, which posts the approval card.
    ("GET", "/routines/{id}/grant", Free),
    (
        "POST",
        "/routines/{id}/grant",
        Never(
            "Eine Kauf-Erlaubnis gibt nur der Nutzer. Frag mit `botctl grant request`; der Nutzer erlaubt auf der Karte.",
        ),
    ),
    (
        "DELETE",
        "/routines/{id}/grant",
        Never("Eine Kauf-Erlaubnis widerruft nur der Nutzer in der Routine-Liste."),
    ),
    (
        "POST",
        "/routines/{id}/mail-poll",
        Never("Das Postfach prüft die App von selbst. \"Jetzt prüfen\" ist für den Nutzer."),
    ),
    ("POST", "/transcribe", Free),
    ("GET", "/checkin", Free),
    ("PUT", "/checkin", Card(Permanent, "Proaktiv ändern")),
    ("GET", "/skills", Free),
    ("POST", "/skills", Free),
    ("GET", "/skills/{name}", Free),
    ("DELETE", "/skills/{name}", Card(Delete, "Skill löschen")),
    ("GET", "/secrets", SECRETS),
    ("POST", "/secrets", SECRETS),
    ("PATCH", "/secrets/{id}", SECRETS),
    ("DELETE", "/secrets/{id}", SECRETS),
    ("POST", "/secrets/{id}/sites", SECRETS),
    ("GET", "/secrets/{id}/form-values", SECRETS),
    ("POST", "/secure-forms/{id}", SECRETS),
    ("GET", "/setup/composio", SECRETS),
    ("PUT", "/setup/composio", SECRETS),
    ("DELETE", "/setup/composio", SECRETS),
    ("GET", "/plugins", Free),
    ("GET", "/plugins/suggestions", Free),
    ("GET", "/plugins/accounts", Free),
    (
        "DELETE",
        "/plugins/accounts/{id}",
        Card(Delete, "Plugin-Konto trennen"),
    ),
    ("GET", "/plugins/{slug}", Free),
    ("GET", "/plugins/{slug}/tools", Free),
    ("GET", "/plugins/{slug}/actions", Free),
    ("POST", "/plugins/{slug}/connect", Free),
    ("GET", "/plugins/{slug}/status", Free),
    ("GET", "/plugins/{slug}/accounts", Free),
    (
        "DELETE",
        "/plugins/{slug}/accounts",
        Card(Delete, "Plugin-Konten trennen"),
    ),
    ("GET", "/mcp", Free),
    ("POST", "/mcp", Card(System, "MCP-Server hinzufügen")),
    ("DELETE", "/mcp/{id}", Card(Delete, "MCP-Server entfernen")),
    ("GET", "/groups", Free),
    ("POST", "/groups", Free),
    ("PATCH", "/groups/{id}", Free),
    ("DELETE", "/groups/{id}", Card(Delete, "Gruppe löschen")),
    ("POST", "/groups/{id}/read", Free),
    ("POST", "/groups/{id}/stop", Free),
    ("GET", "/groups/{id}/attachments", Free),
    ("GET", "/groups/{id}/messages", Free),
    ("POST", "/groups/{id}/messages", OWN_WORDS),
    (
        "DELETE",
        "/groups/{id}/messages",
        Card(Delete, "Gruppenchat leeren"),
    ),
    ("GET", "/approvals", Free),
    ("GET", "/approval-rules", Free),
    ("POST", "/approval-rules", DECIDES),
    ("DELETE", "/approval-rules/{id}", DECIDES),
    ("POST", "/approvals/{id}", DECIDES),
    ("PATCH", "/drafts/{id}", DRAFTS),
    ("DELETE", "/drafts/{id}", DRAFTS),
    ("POST", "/drafts/{id}/send", DRAFTS),
    ("GET", "/missions", Free),
    ("GET", "/missions/{id}", Free),
    // Shopping (ADR 29): the cart, orders, parcels and watches.
    ("GET", "/bots/{id}/cart", Free),
    ("POST", "/bots/{id}/cart", Free),
    (
        "DELETE",
        "/bots/{id}/cart",
        Card(Delete, "Warenkorb leeren"),
    ),
    (
        "POST",
        "/bots/{id}/cart/checkout",
        Never("Zur Kasse schickt nur der Nutzer. Bestell mit `botctl order create`."),
    ),
    ("PATCH", "/bots/{id}/cart/{item}", Free),
    ("DELETE", "/bots/{id}/cart/{item}", Free),
    ("GET", "/bots/{id}/orders", Free),
    ("GET", "/orders/{id}", Free),
    (
        "POST",
        "/orders/{id}/cancel",
        Never(
            "Eine Bestellung bricht nur der Nutzer ab. Du bestellst nichts mehr und sagst ihm Bescheid.",
        ),
    ),
    (
        "POST",
        "/orders/{id}/confirm-paid",
        Never("Ob eine unklare Bestellung bezahlt wurde, sagt nur der Nutzer in der Bestellkarte."),
    ),
    (
        "POST",
        "/orders/{id}/address",
        Never("Die Lieferadresse wählt nur der Nutzer in der Bezahlkarte. Frag ihn im Chat."),
    ),
    (
        "POST",
        "/orders/{id}/pay",
        Never("Bezahlen geht nur in der Bezahlkarte des Nutzers. Du bezahlst nie selbst."),
    ),
    ("GET", "/bots/{id}/parcels", Free),
    ("DELETE", "/parcels/{id}", Free),
    ("GET", "/bots/{id}/watches", Free),
    ("DELETE", "/watches/{id}", Free),
    (
        "POST",
        "/bots/{id}/teach",
        Never(
            "Das Vormachen startest du mit `botctl teach`; der Nutzer zeigt es dann am Bildschirm.",
        ),
    ),
    ("GET", "/onepassword", Free),
    ("PUT", "/onepassword", SECRETS),
    ("DELETE", "/onepassword", SECRETS),
    ("GET", "/memory/import/prompt", Free),
    ("POST", "/memory/import/parse", Free),
    (
        "POST",
        "/memory/import",
        Card(Permanent, "Gemeinsames Gedächtnis ändern"),
    ),
];

/// The route pattern and its access for a request path under `/api`; `None` for a path that is
/// no user route. The path is the router's decoded one, without the query (that travels in the
/// URI): a `?` or `#` in it came from `%3F`/`%23` and would cut the id off once the bridge sends
/// the call on, so the owner looked up for `GET /attachments/ID%3F` (`ID?`) would be nobody while
/// the user route serves `ID`. Such a path is refused.
pub fn classify(method: &str, path: &str) -> Option<(&'static str, Access)> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    // No tricks with the path: every part is a plain name.
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(['%', '\\', '?', '#']))
    {
        return None;
    }
    ROUTES.iter().find_map(|(m, pattern, access)| {
        let wanted: Vec<&str> = pattern.trim_matches('/').split('/').collect();
        let fits = m.eq_ignore_ascii_case(method)
            && wanted.len() == parts.len()
            && wanted
                .iter()
                .zip(&parts)
                .all(|(w, p)| !p.is_empty() && (w.starts_with('{') || w == p));
        fits.then_some((*pattern, *access))
    })
}

/// The `{id}` of a `/bots/{id}…` path.
pub fn bot_of(pattern: &str, path: &str) -> Option<String> {
    pattern.starts_with("/bots/{id}").then(|| {
        path.trim_matches('/')
            .split('/')
            .nth(1)
            .unwrap_or_default()
            .to_string()
    })
}

/// The access for this Orbi: its own and other Orbis' private parts are told apart here.
/// Another Orbi's direct chat, files, log and memory stay closed (chats are separate, 03.12.);
/// an Orbi changes itself only after a card, and never deletes itself or the primary Orbi.
pub fn for_caller(
    method: &str,
    pattern: &str,
    access: Access,
    caller: &str,
    target: Option<(&str, bool)>,
) -> Access {
    let Some((target, primary)) = target else {
        return access;
    };
    let own = target == caller;
    match (method, pattern) {
        (
            "GET",
            "/bots/{id}/messages"
            | "/bots/{id}/attachments"
            | "/bots/{id}/log"
            | "/bots/{id}/memory"
            | "/bots/{id}/cart"
            | "/bots/{id}/orders"
            | "/bots/{id}/parcels"
            | "/bots/{id}/watches",
        )
        | ("PATCH" | "DELETE", "/bots/{id}/cart/{item}")
        | ("POST" | "DELETE", "/bots/{id}/cart")
        | (
            "POST",
            "/bots/{id}/attachments" | "/bots/{id}/folders" | "/bots/{id}/folders/{upload}/done",
        )
        | ("PUT", "/bots/{id}/folders/{upload}/files")
        | ("DELETE", "/bots/{id}/folders/{upload}")
        | ("GET" | "DELETE", "/attachments/{id}")
        | ("GET", "/attachments/{id}/original" | "/attachments/{id}/preview")
        | ("GET", "/orders/{id}")
        | ("DELETE", "/parcels/{id}" | "/watches/{id}")
            if !own =>
        {
            Never(
                "Über die App bleibt der Einzelchat eines anderen Orbis zu. Lies ihn mit `botctl history --orbi NAME` (wenn dein Computer das schon kann) oder frag ihn mit `botctl ask`.",
            )
        }
        // A routine runs with the Orbi's rights and reads its chat: only its own Orbi may
        // create, change, start or delete it.
        ("POST", "/bots/{id}/routines")
        | ("PATCH" | "DELETE", "/routines/{id}")
        | ("POST", "/routines/{id}/run")
            if !own =>
        {
            Never("Die Routinen eines anderen Orbis ändert nur der Nutzer oder dieser Orbi selbst.")
        }
        // The mails of a routine are the mails of its Orbi's mailbox.
        ("GET", "/routines/{id}/mail-events") if !own => {
            Never("Die Mails einer Routine liest nur ihr Orbi oder der Nutzer.")
        }
        ("GET", "/routines/{id}/grant") if !own => {
            Never("Die Kauf-Erlaubnis einer Routine liest nur ihr Orbi oder der Nutzer.")
        }
        ("DELETE", "/bots/{id}") if own || primary => {
            Never("Du löschst weder dich selbst noch den ersten Ansprechpartner.")
        }
        _ => access,
    }
}

/// The two Orbis of a `/pairs/{a}/{b}` path, in the order named; `None` for any other route.
pub fn pair_of<'p>(pattern: &str, path: &'p str) -> Option<(&'p str, &'p str)> {
    if pattern != "/pairs/{a}/{b}" {
        return None;
    }
    let path = path.split('?').next().unwrap_or("");
    let mut parts = path.trim_matches('/').split('/').skip(1);
    Some((parts.next()?, parts.next()?))
}

/// What two Orbis wrote each other (`GET /pairs/{a}/{b}`) belongs to those two: a brief can
/// carry the user's words from the asker's direct chat, the files come from the asked Orbi's
/// chat. Any other Orbi is refused, like another Orbi's direct chat.
pub fn for_pair(pattern: &str, path: &str, access: Access, caller: &str) -> Access {
    match pair_of(pattern, path) {
        Some((a, b)) if a != caller && b != caller => Never(
            "Was zwei andere Orbis einander schreiben, ist privat. Frag einen der beiden mit `botctl ask`.",
        ),
        _ => access,
    }
}

/// The handoff of a `/delegations/{id}/stop` path; `None` for any other route.
pub fn handoff_of(pattern: &str, path: &str) -> Option<i64> {
    if pattern != "/delegations/{id}/stop" {
        return None;
    }
    path.trim_matches('/').split('/').nth(1)?.parse().ok()
}

/// An Orbi takes back only what it handed on itself (`from`: who handed it on).
pub fn for_handoff(pattern: &str, access: Access, from: Option<&str>, caller: &str) -> Access {
    if pattern == "/delegations/{id}/stop" && from != Some(caller) {
        return Never("Du kannst nur eine Übergabe stoppen, die du selbst abgegeben hast.");
    }
    access
}

/// The parts of `GET /harnesses/auth` that are only for the user's "Verwalten" panel: the
/// account of a program's sign-in (e-mail, organisation, plan, how it signed in), the first and
/// last four characters of an own key and Google's verification link. An Orbi only needs to
/// know whether a program works (`state`, `reason`, `via`, `keySet` …).
const PANEL_ONLY: [&str; 3] = ["account", "keyMasked", "verifyUrl"];

/// An own MCP server without what may hold its key: only scheme, host and port of the address,
/// and no arguments of its command. The user's form needs both, an Orbi neither.
fn hide_server_keys(entry: &mut serde_json::Value) {
    let Some(entry) = entry.as_object_mut() else {
        return;
    };
    if let Some(url) = entry.get_mut("url") {
        let origin = url
            .as_str()
            .and_then(|url| reqwest::Url::parse(url).ok())
            .filter(|url| url.has_host())
            .map(|url| url.origin().ascii_serialization())
            .filter(|origin| origin != "null");
        *url = origin.unwrap_or_default().into();
    }
    if let Some(args) = entry.get_mut("args") {
        *args = serde_json::json!([]);
    }
}

/// Takes out of the answer of one route what is only for the user's own screens.
pub fn sanitize_route(pattern: &str, value: &mut serde_json::Value) {
    match pattern {
        "/mcp" => {
            for server in value.as_array_mut().into_iter().flatten() {
                hide_server_keys(server);
            }
        }
        "/plugins/{slug}" if value["custom"] == true => hide_server_keys(value),
        _ => {}
    }
    if pattern != "/harnesses/auth" {
        return;
    }
    let Some(list) = value
        .get_mut("harnesses")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for entry in list.iter_mut().filter_map(serde_json::Value::as_object_mut) {
        for key in PANEL_ONLY {
            entry.remove(key);
        }
    }
}

/// The card text for replacing a skill that exists; the bridge and `botctl skill draft` share it.
pub const SKILL_OVERWRITE_TEXT: &str = "Bestehenden Skill überschreiben";

/// The one plain sentence on an app card, in the app language: what happens, with names instead
/// of ids. The exact call (method, path, body) is the card's detail. `name` is what the call is
/// about (Orbi, group, routine, file, skill, server or plugin), where the caller found one.
/// `None` only for a route that makes no card.
pub fn card_sentence(
    method: &str,
    pattern: &str,
    name: Option<&str>,
    body: &[u8],
    german: bool,
) -> Option<String> {
    let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let say = |de: &str, en: &str| if german { de } else { en }.to_string();
    // "den Orbi „Mia“" with a name, "einen Orbi" without one.
    let with = |de: (&str, &str), en: (&str, &str)| match (name.filter(|n| !n.is_empty()), german) {
        (Some(n), true) => format!("{} „{n}“", de.0),
        (Some(n), false) => format!("{} “{n}”", en.0),
        (None, true) => de.1.to_string(),
        (None, false) => en.1.to_string(),
    };
    let orbi = || name.filter(|n| !n.is_empty()).map(str::to_string);
    Some(match (method, pattern) {
        ("PUT", "/settings") => settings_sentence(&body, german),
        ("PUT", "/instructions") => say(
            "Ändert die Anweisungen für alle Orbis",
            "Changes the instructions for all Orbis",
        ),
        ("POST", "/harnesses/install") => say(
            "Installiert die Programme, mit denen Orbis arbeiten",
            "Installs the programs Orbis work with",
        ),
        ("POST", "/setup/retry") => say(
            "Startet die abgebrochene Einrichtung des Servers neu",
            "Starts the server's failed setup again",
        ),
        ("POST", "/speech/install") => {
            say("Installiert die Spracheingabe", "Installs speech input")
        }
        ("DELETE", "/speech/install") => say("Entfernt die Spracheingabe", "Removes speech input"),
        ("DELETE", "/bots/{id}") => match orbi() {
            Some(n) if german => format!("Löscht den Orbi {n}"),
            Some(n) => format!("Deletes the Orbi {n}"),
            None => say("Löscht einen Orbi", "Deletes an Orbi"),
        },
        ("DELETE", "/bots/{id}/messages") => match orbi() {
            Some(n) if german => format!("Leert den Chat mit {n}"),
            Some(n) => format!("Clears the chat with {n}"),
            None => say("Leert einen Chat", "Clears a chat"),
        },
        ("POST", "/bots/{id}/reset") => match orbi() {
            Some(n) if german => format!("Setzt den Computer von {n} zurück"),
            Some(n) => format!("Resets {n}’s computer"),
            None => say(
                "Setzt den Computer eines Orbis zurück",
                "Resets an Orbi’s computer",
            ),
        },
        ("POST", "/bots/{id}/wipe") => match orbi() {
            Some(n) if german => format!("Löscht den Computer von {n}"),
            Some(n) => format!("Erases {n}’s computer"),
            None => say(
                "Löscht den Computer eines Orbis",
                "Erases an Orbi’s computer",
            ),
        },
        ("DELETE", "/bots/{id}/cart") => match orbi() {
            Some(n) if german => format!("Leert den Warenkorb von {n}"),
            Some(n) => format!("Empties {n}’s cart"),
            None => say("Leert einen Warenkorb", "Empties a cart"),
        },
        ("DELETE", "/attachments/{id}") => format!(
            "{} {}",
            say("Löscht", "Deletes"),
            with(("die Datei", "eine Datei"), ("the file", "a file"))
        ),
        ("DELETE", "/routines/{id}") => format!(
            "{} {}",
            say("Löscht", "Deletes"),
            with(
                ("die Routine", "eine Routine"),
                ("the routine", "a routine")
            )
        ),
        ("POST", "/bots/{id}/routines") | ("PATCH", "/routines/{id}") => format!(
            "{} {}",
            say("Verbindet das Postfach mit", "Connects the mailbox to"),
            with(
                ("der Routine", "einer Routine"),
                ("the routine", "a routine")
            )
        ),
        ("PUT", "/checkin") => match body["enabled"].as_bool() {
            Some(true) => say("Schaltet „Proaktiv“ ein", "Turns “Proactive” on"),
            Some(false) => say("Schaltet „Proaktiv“ aus", "Turns “Proactive” off"),
            None => say("Ändert „Proaktiv“", "Changes “Proactive”"),
        },
        ("DELETE", "/skills/{name}") => format!(
            "{} {}",
            say("Löscht", "Deletes"),
            with(("den Skill", "einen Skill"), ("the skill", "a skill"))
        ),
        ("POST", "/skills") => format!(
            "{} {}",
            say("Überschreibt", "Overwrites"),
            with(
                ("den bestehenden Skill", "einen bestehenden Skill"),
                ("the existing skill", "an existing skill")
            )
        ),
        ("DELETE", "/plugins/accounts/{id}") => {
            say("Trennt ein Plugin-Konto", "Disconnects a plugin account")
        }
        ("DELETE", "/plugins/{slug}/accounts") => format!(
            "{} {}",
            say("Trennt", "Disconnects"),
            with(
                ("alle Konten des Plugins", "Plugin-Konten"),
                ("all accounts of the plugin", "plugin accounts")
            )
        ),
        ("POST", "/mcp") => format!(
            "{} {}{}",
            say("Fügt", "Adds"),
            with(
                ("den MCP-Server", "einen MCP-Server"),
                ("the MCP server", "an MCP server")
            ),
            if german { " hinzu" } else { "" }
        ),
        ("DELETE", "/mcp/{id}") => format!(
            "{} {}",
            say("Entfernt", "Removes"),
            with(
                ("den MCP-Server", "einen MCP-Server"),
                ("the MCP server", "an MCP server")
            )
        ),
        ("DELETE", "/groups/{id}") => format!(
            "{} {}",
            say("Löscht", "Deletes"),
            with(("die Gruppe", "eine Gruppe"), ("the group", "a group"))
        ),
        ("DELETE", "/groups/{id}/messages") => format!(
            "{} {}",
            say("Leert", "Clears"),
            with(
                ("den Chat der Gruppe", "einen Gruppenchat"),
                ("the chat of the group", "a group chat")
            )
        ),
        ("PATCH", "/groups/{id}") => format!(
            "{} {}{}",
            say("Ändert", "Changes"),
            with(("die Gruppe", "eine Gruppe"), ("the group", "a group")),
            say(
                ", in der der Orbi nicht Mitglied ist",
                " the Orbi is not a member of"
            )
        ),
        ("POST", "/memory/import") => say(
            "Ergänzt das gemeinsame Gedächtnis aller Orbis",
            "Adds to the shared memory of all Orbis",
        ),
        _ => return None,
    })
}

/// "Ändert die Einstellung Sprache auf Englisch": each setting by its name in the app, with the
/// new value where it is a word the app shows.
fn settings_sentence(body: &serde_json::Value, german: bool) -> String {
    let pick = |de: &str, en: &str| if german { de } else { en }.to_string();
    let parts: Vec<String> = body
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| key.as_str() != "orbiCategoriesBase")
        .map(|(key, value)| {
            let label = match key.as_str() {
                "language" => pick("Sprache", "Language"),
                "replyLength" => pick("Antwortlänge", "Reply length"),
                "theme" => pick("Erscheinungsbild", "Appearance"),
                "reduceMotion" => pick("Weniger Bewegung", "Reduce motion"),
                "name" => pick("dein Name", "your name"),
                "occupation" => pick("dein Beruf", "your job"),
                "sound" => pick("Töne", "Sounds"),
                "notifications" => pick("Mitteilungen", "Notifications"),
                "accent" => pick("Akzentfarbe", "Accent colour"),
                "avatarColor" | "avatarFont" => pick("dein Profilbild", "your profile picture"),
                "defaultHarness" => pick("Programm für neue Orbis", "Program for new Orbis"),
                "brain" => pick("Brain-Ordner", "Brain folder"),
                "maxConcurrentRuns" => pick("Gleichzeitige Orbis", "Orbis at once"),
                "sidebar" => pick("Seitenleiste", "Sidebar"),
                "orbiCategories" => pick("Kategorien in der Seitenleiste", "Sidebar categories"),
                _ => pick("eine weitere", "one more"),
            };
            let word = match (key.as_str(), value.as_str()) {
                ("language", Some("de")) => Some(pick("Deutsch", "German")),
                ("language", Some("en")) => Some(pick("Englisch", "English")),
                ("replyLength", Some("short")) => Some(pick("Kürzer", "Shorter")),
                ("replyLength", Some("medium")) => Some(pick("Standard", "Standard")),
                ("replyLength", Some("long")) => Some(pick("Länger", "Longer")),
                ("theme", Some("light")) => Some(pick("Hell", "Light")),
                ("theme", Some("dark")) => Some(pick("Dunkel", "Dark")),
                ("maxConcurrentRuns", _) => Some(
                    value
                        .as_u64()
                        .map_or_else(|| pick("Standard", "Standard"), |n| n.to_string()),
                ),
                ("theme" | "reduceMotion", Some("system")) => {
                    Some(pick("wie das System", "system"))
                }
                ("sound" | "reduceMotion", _) if value == true || value == "on" => {
                    Some(pick("an", "on"))
                }
                ("sound" | "reduceMotion", _) if value == false || value == "off" => {
                    Some(pick("aus", "off"))
                }
                // The user's own words: shown, cut to one short line.
                ("name" | "occupation", Some(text)) => {
                    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let short: String = line.chars().take(40).collect();
                    (!short.is_empty()).then(|| pick(&format!("„{short}“"), &format!("“{short}”")))
                }
                _ => None,
            };
            match word {
                Some(word) => format!("{label} {} {word}", pick("auf", "to")),
                None => label,
            }
        })
        .collect();
    let Some((last, head)) = parts.split_last() else {
        return pick(
            "Ändert die Einstellungen der App",
            "Changes the app settings",
        );
    };
    if head.is_empty() {
        format!(
            "{} {last}",
            pick("Ändert die Einstellung", "Changes the setting")
        )
    } else {
        format!(
            "{} {} {} {last}",
            pick("Ändert die Einstellungen", "Changes the settings"),
            head.join(", "),
            pick("und", "and")
        )
    }
}

/// What the request body changes about the access. A skill with a name that exists is
/// replaced for good, so it needs the card a deletion needs; an MCP server with headers sends
/// vault values to the address it names, and the vault stays with the user. An MCP server with a
/// command starts that program on the server, so no card and no mode lets an Orbi add one.
pub fn for_body(
    method: &str,
    pattern: &str,
    access: Access,
    body: &[u8],
    skill_exists: impl Fn(&str) -> bool,
) -> Access {
    let json = || serde_json::from_slice::<serde_json::Value>(body).ok();
    match (method, pattern) {
        ("POST", "/bots") | ("PATCH", "/bots/{id}") | ("PUT", "/settings")
            if json().is_some_and(|v| names_approval_mode(&v)) =>
        {
            Never(MODE_REFUSED)
        }
        // The folder is what `botctl brain` reads and writes on the Mac: also not to unset it.
        ("PUT", "/settings") if json().is_some_and(|v| v.get("brain").is_some()) => {
            Never(BRAIN_PICK_REFUSED)
        }
        ("POST", "/skills") if access == Free => {
            let name = json()
                .and_then(|v| v["name"].as_str().map(String::from))
                .unwrap_or_default();
            // As `save_skill` reads it (`text_field`): trimmed, cut to 40 characters.
            let name: String = name.trim().chars().take(40).collect();
            if !name.is_empty() && skill_exists(&name) {
                Card(Delete, SKILL_OVERWRITE_TEXT)
            } else {
                access
            }
        }
        ("POST", "/mcp") => match json() {
            // A command server is a program next to OrbitBot itself, outside every container.
            Some(v) if !matches!(v["kind"].as_str(), None | Some("https")) => HOST_COMMAND,
            Some(v)
                if !v["headers"].is_null()
                    && v["headers"].as_array().is_none_or(|a| !a.is_empty()) =>
            {
                SECRETS
            }
            _ => access,
        },
        _ => access,
    }
}

pub const MODE_REFUSED: &str =
    "Den Freigabe-Modus (approvalMode) ändert nur der Nutzer in der App.";

/// Whether the body names the approval mode anywhere, in any spelling: more than the server
/// would read, so no parser difference lets one through.
pub fn names_approval_mode(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            let key: String = key
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase();
            key == "approvalmode" || names_approval_mode(value)
        }),
        Value::Array(items) => items.iter().any(names_approval_mode),
        _ => false,
    }
}

/// A routine that a mail starts (`trigger.kind = "mail"`) gives the Orbi access to a mailbox: the
/// user must agree in a card. Only in a turn the user started in the direct chat, the user's own
/// request and the connect card are the consent (ADR 29 D5).
pub fn for_trigger(
    method: &str,
    pattern: &str,
    access: Access,
    body: &[u8],
    user_turn: bool,
) -> Access {
    let routine_body = matches!(
        (method, pattern),
        ("POST", "/bots/{id}/routines") | ("PATCH", "/routines/{id}")
    );
    if !routine_body || access != Free || user_turn {
        return access;
    }
    let mail = serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|v| v["trigger"]["kind"] == "mail");
    if mail {
        Card(System, "Postfach mit Routine verbinden")
    } else {
        access
    }
}

/// Takes out of a bridge answer what an Orbi must not read: the webhook key of a routine
/// (the key alone starts runs from outside), and the text of any direct chat but its own in a
/// turn of the user's (`preview` of an Orbi), in a relayed turn of its own too (ADR 16, D20).
pub fn sanitize(value: &mut serde_json::Value, caller: &str, relayed: bool) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("webhookKey");
            // The purchase grant of another Orbi's routine is closed (`GET /routines/{id}/grant`);
            // the routine list (`GET /bots/{id}/routines`) carries it too.
            if map
                .get("botId")
                .and_then(|v| v.as_str())
                .is_some_and(|bot| bot != caller)
            {
                // What its check script found may be private, like the mails of a routine.
                for key in ["grant", "pendingGrant", "check"] {
                    if map.contains_key(key) {
                        map.insert(key.into(), serde_json::Value::Null);
                    }
                }
            }
            if map.contains_key("preview")
                && (relayed || map.get("id").and_then(|v| v.as_str()) != Some(caller))
            {
                map.insert("preview".into(), "".into());
                // The task note and the run status of an Orbi can carry the user's words.
                for key in ["task", "status"] {
                    if map.contains_key(key) {
                        map.insert(key.into(), "".into());
                    }
                }
            }
            for v in map.values_mut() {
                sanitize(v, caller, relayed);
            }
        }
        serde_json::Value::Array(list) => {
            for v in list {
                sanitize(v, caller, relayed);
            }
        }
        _ => {}
    }
}

const API_DOC: &str = include_str!("../../../docs/api.md");

/// `botctl app guide [topic]`: how each route is allowed, then the parts of `docs/api.md` about
/// the user API. With a topic only the sections that name it (case ignored).
pub fn guide(topic: &str) -> String {
    let topic = topic.trim().to_lowercase();
    let mut out = String::from(
        "# Die App für Orbis\n\nDu kannst alles in der App, was der Nutzer kann: `botctl app METHOD PFAD [JSON]` (Pfad wie unten, ohne `/api`). \
         Antwort und Fehler sind die der App. „Freigabe“ heißt: erst eine Karte für den Nutzer, das Ergebnis kommt dann als [event].\n\n\
         ## Ausnahmen von der Liste\n\n\
         - Einzelchat und Gruppenchat lesen geht nur in einer laufenden Runde (sonst `no_running_turn`), in einer weitergereichten Runde mit Karte; eine Gruppe nur als Mitglied.\n\
         - `GET /pairs/{a}/{b}`: nur, wenn du a oder b bist; wie ein Chat nur in einer laufenden Runde, in einer weitergereichten Runde mit Karte.\n\
         - `GET /delegations`: nur deine eigenen Übergaben (beide Richtungen), wie `botctl delegations`.\n\
         - `POST /delegations/{id}/stop`: nur eine Übergabe, die du selbst abgegeben hast.\n\
         - `GET /approvals`: nur die offenen Karten aus deinem eigenen Chat; in einer weitergereichten Runde keine.\n\
         - `GET /mac-moves` und `POST /mac-moves/{id}/retry` oder `/cancel`: nur deine eigenen Übertragungen; in einer weitergereichten Runde ist die Liste leer.\n\
         - `POST /bots/{id}/routines` und `PATCH /routines/{id}`: nur in einer laufenden Runde (sonst `no_running_turn`), in einer weitergereichten Runde mit Karte (`relayed_private`); nur pausieren geht dort frei.\n\
         - `POST /bots`, `PATCH /bots/{id}`, `POST /groups` und `PATCH /groups/{id}`: nur in einer laufenden Runde (sonst `no_running_turn`). In einer weitergereichten Runde mit Karte (`relayed_private`), wenn ein Orbi oder eine Gruppe neu ist oder Name, Auftrag, Programm, Mitglieder oder Anweisung sich ändern; Aussehen und Modell gehen dort frei.\n\
         - `GET /missions?chat=…` und `GET /missions/{id}`: nur Aufträge deines eigenen Einzelchats und deiner Gruppen, wie deren Nachrichten.\n\
         - `GET /harnesses/auth`: ohne `account`, `keyMasked` und `verifyUrl`; Konto und Schlüssel sieht nur der Nutzer in „Verwalten“.\n\
         - `PATCH /groups/{id}` einer Gruppe, in der du nicht Mitglied bist: mit Freigabe.\n\
         - `POST /skills` mit einem Namen, der schon existiert: mit Freigabe (überschreibt).\n\
         - `POST /mcp` mit `headers`: nie (Tresor-Werte).\n\
         - `POST /bots/{id}/routines`, `PATCH`, `DELETE` und `POST …/run` auf Routinen eines anderen Orbis: nie.\n\
         - `task`, `status` und `preview` anderer Orbis sind leer, `webhookKey` kommt nie zurück.\n\n## Was du darfst\n\n",
    );
    for (method, pattern, access) in ROUTES {
        let line = match access {
            Free => format!("- `{method} {pattern}`: frei\n"),
            Card(_, label) => format!("- `{method} {pattern}`: mit Freigabe ({label})\n"),
            Never(why) => format!("- `{method} {pattern}`: nie. {why}\n"),
        };
        if topic.is_empty() || line.to_lowercase().contains(&topic) {
            out.push_str(&line);
        }
    }
    out.push_str("\n## Anleitung (docs/api.md)\n");
    for section in user_sections() {
        if topic.is_empty() || section.to_lowercase().contains(&topic) {
            out.push('\n');
            out.push_str(section.trim_end());
            out.push('\n');
        }
    }
    out
}

/// The `##`/`###` sections of `docs/api.md` about the user API: everything except the Orbi
/// routes (the prompt teaches those) and the live events.
fn user_sections() -> Vec<&'static str> {
    let mut sections = Vec::new();
    let mut start = None;
    let mut skip = false;
    let mut offset = 0;
    for line in API_DOC.split_inclusive('\n') {
        if line.starts_with("## ") || line.starts_with("### ") {
            if let Some(s) = start.take()
                && !skip
            {
                sections.push(&API_DOC[s..offset]);
            }
            let heading = line.to_lowercase();
            skip = heading.contains("orbi routes") || heading.contains("sse events");
            start = Some(offset);
        }
        offset += line.len();
    }
    if let Some(s) = start
        && !skip
    {
        sections.push(&API_DOC[s..]);
    }
    sections
}

/// Test helpers that read the user routes of every module `main.rs` merges with
/// `.merge(IDENT::user_routes())` (step 7, P0-6). A module without a file panics instead of
/// being skipped: a new route list can never slip past the access-class and docs tests.
#[cfg(test)]
pub(crate) mod scan {
    /// The module names in `.merge(IDENT::user_routes())`, in order.
    pub(crate) fn merged_modules(main: &str) -> Vec<String> {
        let mut names = Vec::new();
        for part in main.split(".merge(").skip(1) {
            let Some((name, _)) = part.split_once("::user_routes()") else {
                continue;
            };
            let name = name.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                names.push(name.to_string());
            }
        }
        names
    }

    /// The text of `pub fn user_routes()` up to its closing brace; panics when it is missing.
    pub(crate) fn user_routes_body(name: &str, source: &str) -> String {
        let start = source
            .find("pub fn user_routes()")
            .unwrap_or_else(|| panic!("{name}: no `pub fn user_routes()` in its file"));
        let end = source[start..]
            .find("\n}")
            .map_or(source.len(), |e| e + start);
        source[start..end].to_string()
    }

    /// (module, whole file text) of every merged module, read with `read`; a missing file panics.
    pub(crate) fn merged_sources_with(
        main: &str,
        read: impl Fn(&str) -> Option<String>,
    ) -> Vec<(String, String)> {
        merged_modules(main)
            .into_iter()
            .map(|name| {
                let source = read(&name).unwrap_or_else(|| {
                    panic!("merged module `{name}` has neither src/{name}.rs nor src/{name}/mod.rs")
                });
                (name, source)
            })
            .collect()
    }

    /// Every module in `.merge(IDENT::anything())`, whichever router function it merges
    /// (`user_routes()`, `orbi_routes()` …): for the error-code scan, which reads whole files.
    pub(crate) fn merged_modules_any(main: &str) -> Vec<String> {
        let mut names = Vec::new();
        for part in main.split(".merge(").skip(1) {
            let Some((name, tail)) = part.split_once("::") else {
                continue;
            };
            let name = name.trim();
            let call = tail.split(')').next().unwrap_or_default();
            if !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && call.ends_with('(')
                && !names.iter().any(|known| known == name)
            {
                names.push(name.to_string());
            }
        }
        names
    }

    /// The whole text of every module `merged_modules_any` finds; a missing file panics.
    pub(crate) fn merged_sources_any(main: &str) -> Vec<String> {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        merged_modules_any(main)
            .into_iter()
            .map(|name| {
                std::fs::read_to_string(src.join(format!("{name}.rs")))
                    .or_else(|_| std::fs::read_to_string(src.join(&name).join("mod.rs")))
                    .unwrap_or_else(|_| panic!("merged module `{name}` has no file"))
            })
            .collect()
    }

    /// The same, from the real `src` folder.
    pub(crate) fn merged_sources(main: &str) -> Vec<(String, String)> {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        merged_sources_with(main, |name| {
            std::fs::read_to_string(src.join(format!("{name}.rs")))
                .or_else(|_| std::fs::read_to_string(src.join(name).join("mod.rs")))
                .ok()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_scan_finds_modules_merged_only_into_the_orbi_router() {
        let main = ".merge(a::user_routes())\n.merge(b_c::orbi_routes())\n.merge(a::orbi_routes())\n.merge(x.y())";
        assert_eq!(scan::merged_modules_any(main), ["a", "b_c"]);
    }

    /// Every route of the user router, as (METHOD, path) from `main.rs` and every module it
    /// merges with `.merge(IDENT::user_routes())`.
    fn routes_in_source() -> Vec<(String, String)> {
        let main = include_str!("main.rs");
        let start = main.find("let user_api = Router::new()").unwrap();
        let end = main[start..].find("USER_API.set(").unwrap() + start;
        let mut sources = vec![main[start..end].to_string()];
        for (name, source) in scan::merged_sources(main) {
            sources.push(scan::user_routes_body(&name, &source));
        }
        let mut found = Vec::new();
        for source in sources.iter().map(String::as_str) {
            for part in source.split(".route(").skip(1) {
                let Some(path) = part
                    .trim_start()
                    .strip_prefix('"')
                    .and_then(|p| p.split('"').next())
                else {
                    continue;
                };
                // The handler expression ends where the next route starts.
                let handlers: String = part.chars().take_while(|c| *c != ';').collect();
                for method in ["get", "post", "put", "patch", "delete"] {
                    let called = handlers.contains(&format!("({method}("))
                        || handlers.contains(&format!(" {method}("))
                        || handlers.contains(&format!(".{method}("))
                        || handlers.contains(&format!("::{method}("))
                        || handlers.contains(&format!("\n{method}("));
                    if called {
                        found.push((method.to_uppercase(), path.to_string()));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn every_user_route_has_an_access_class() {
        let routes = routes_in_source();
        assert!(
            routes.len() > 90,
            "the route list was not read: {}",
            routes.len()
        );
        let missing: Vec<_> = routes
            .iter()
            .filter(|(m, p)| !ROUTES.iter().any(|(rm, rp, _)| rm == m && rp == p))
            .collect();
        assert!(
            missing.is_empty(),
            "new user routes need a class in app_bridge::ROUTES (free, card or never): {missing:?}"
        );
        let stale: Vec<_> = ROUTES
            .iter()
            .filter(|(m, p, _)| !routes.iter().any(|(rm, rp)| rm == m && rp == p))
            .collect();
        assert!(
            stale.is_empty(),
            "classes for routes that are gone: {stale:?}"
        );
    }

    #[test]
    fn the_merged_modules_are_found_and_read() {
        let main =
            ".merge(mission_api::user_routes())\n.merge(shop_api::user_routes())\n.merge(other())";
        assert_eq!(scan::merged_modules(main), ["mission_api", "shop_api"]);
        let read = |name: &str| {
            (name == "shop_api").then(|| {
                "pub fn user_routes() {\n.route(\"/cart\", get(x))\n}\nfn z() {}".to_string()
            })
        };
        let sources = scan::merged_sources_with(".merge(shop_api::user_routes())", read);
        let body = scan::user_routes_body(&sources[0].0, &sources[0].1);
        assert!(body.contains("/cart") && !body.contains("fn z"));
        // The real main.rs merges at least the missions.
        let real = scan::merged_sources(include_str!("main.rs"));
        assert!(real.iter().any(|(name, _)| name == "mission_api"));
    }

    #[test]
    #[should_panic(expected = "has neither src/ghost_api.rs nor src/ghost_api/mod.rs")]
    fn a_merged_module_without_a_file_fails() {
        scan::merged_sources_with(
            ".merge(mission_api::user_routes())\n.merge(ghost_api::user_routes())",
            |name| (name == "mission_api").then(|| String::from("pub fn user_routes() {\n}")),
        );
    }

    #[test]
    #[should_panic(expected = "no `pub fn user_routes()`")]
    fn a_merged_module_without_a_route_list_fails() {
        scan::user_routes_body("shop_api", "fn something_else() {}");
    }

    #[test]
    fn every_card_says_in_one_plain_sentence_what_happens() {
        // Every route with a card, and the three that get one only for some bodies or callers.
        let cards = ROUTES
            .iter()
            .filter(|(_, _, access)| matches!(access, Card(..)))
            .map(|(method, pattern, _)| (*method, *pattern))
            .chain([
                ("POST", "/skills"),
                ("POST", "/bots/{id}/routines"),
                ("PATCH", "/routines/{id}"),
                ("PATCH", "/groups/{id}"),
            ]);
        let body = br#"{"language":"en","theme":"light","enabled":false,"text":"{x}","brain":"/Users/x/b","x":{"a":1}}"#;
        for (method, pattern) in cards {
            for german in [true, false] {
                for name in [Some("Mia"), None] {
                    let text = card_sentence(method, pattern, name, body, german)
                        .unwrap_or_else(|| panic!("no sentence for {method} {pattern}"));
                    for technical in [
                        "GET ", "POST", "PUT", "PATCH", "DELETE", "/", "{", "}", "\"",
                    ] {
                        assert!(!text.contains(technical), "{method} {pattern}: {text}");
                    }
                }
            }
        }
        assert_eq!(
            card_sentence("DELETE", "/bots/{id}", Some("Mia"), b"", true).unwrap(),
            "Löscht den Orbi Mia"
        );
        assert_eq!(
            card_sentence("PUT", "/settings", None, br#"{"language":"en"}"#, true).unwrap(),
            "Ändert die Einstellung Sprache auf Englisch"
        );
        assert_eq!(
            card_sentence("PUT", "/settings", None, br#"{"theme":"light"}"#, false).unwrap(),
            "Changes the setting Appearance to Light"
        );
        let body = br#"{"orbiCategories":[],"orbiCategoriesBase":[]}"#;
        assert_eq!(
            card_sentence("PUT", "/settings", None, body, true).unwrap(),
            "Ändert die Einstellung Kategorien in der Seitenleiste"
        );
    }

    #[test]
    fn approvals_secrets_and_the_users_words_are_never_bridged() {
        for (method, path) in [
            ("POST", "/approvals/7"),
            ("POST", "/approval-rules"),
            ("GET", "/secrets"),
            ("PUT", "/harnesses/claude/key"),
            ("POST", "/bots/a1/messages"),
            ("POST", "/groups/g1/messages"),
            ("POST", "/drafts/3/send"),
            ("POST", "/orders/o1/pay"),
            ("POST", "/orders/o1/confirm-paid"),
            ("GET", "/secrets/e1/form-values"),
        ] {
            let (_, access) = classify(method, path).unwrap();
            assert!(matches!(access, Never(_)), "{method} {path}: {access:?}");
        }
        assert_eq!(classify("POST", "/groups").unwrap().1, Free);
        assert!(matches!(
            classify("DELETE", "/groups/g1").unwrap().1,
            Card(Delete, _)
        ));
        assert_eq!(classify("GET", "/nope"), None);
        // A decoded `%3F` or `%23` would cut the id off on the way on: refused, wherever it is.
        for path in [
            "/bots/a1/messages?limit=5",
            "/attachments/f1?",
            "/routines/r1?x",
            "/orders/o1#x",
            "/groups/g1?/messages",
        ] {
            assert_eq!(classify("GET", path), None, "{path}");
            assert_eq!(classify("PATCH", path), None, "{path}");
        }
    }

    #[test]
    fn other_orbis_private_parts_and_the_primary_stay_closed() {
        let read = classify("GET", "/bots/b2/messages").unwrap();
        assert!(matches!(
            for_caller("GET", read.0, read.1, "a1", Some(("b2", false))),
            Never(_)
        ));
        assert_eq!(
            for_caller("GET", read.0, read.1, "a1", Some(("a1", false))),
            Free
        );
        let delete = classify("DELETE", "/bots/b2").unwrap();
        assert!(matches!(
            for_caller("DELETE", delete.0, delete.1, "a1", Some(("b2", true))),
            Never(_)
        ));
        assert!(matches!(
            for_caller("DELETE", delete.0, delete.1, "a1", Some(("a1", false))),
            Never(_)
        ));
        assert!(matches!(
            for_caller("DELETE", delete.0, delete.1, "a1", Some(("b2", false))),
            Card(Delete, _)
        ));
        // Name, role, model or look of itself or another Orbi: no card (the maintainer's rule
        // of 2026-12-16: cards only for money, sending, deleting for good and publishing; the
        // same as `botctl orbi update`).
        let me = classify("PATCH", "/bots/a1").unwrap();
        assert_eq!(
            for_caller("PATCH", me.0, me.1, "a1", Some(("a1", false))),
            Free
        );
        assert_eq!(
            for_caller("PATCH", me.0, me.1, "a1", Some(("b2", false))),
            Free
        );
        assert_eq!(
            bot_of("/bots/{id}/messages", "/bots/b2/messages"),
            Some("b2".into())
        );
    }

    #[test]
    fn an_orbi_cannot_move_the_brain_folder_through_settings() {
        let put = classify("PUT", "/settings").unwrap();
        let access = |body: &str| for_body("PUT", put.0, put.1, body.as_bytes(), |_| false);
        for body in [
            r#"{"brain":"~/.claude"}"#,
            r#"{"brain":null}"#,
            r#"{"theme":"dark","brain":"/Users/x"}"#,
        ] {
            assert!(matches!(access(body), Never(_)), "{body}");
        }
        assert!(matches!(access(r#"{"theme":"dark"}"#), Card(System, _)));
    }

    #[test]
    fn an_existing_skill_and_secret_headers_need_more_than_free() {
        let post = classify("POST", "/skills").unwrap();
        let exists = |n: &str| n == "alt";
        assert_eq!(
            for_body("POST", post.0, post.1, br#"{"name":"neu"}"#, exists),
            Free
        );
        assert!(matches!(
            for_body("POST", post.0, post.1, br#"{"name":"alt"}"#, exists),
            Card(Delete, _)
        ));
        // Blanks and a long tail do not hide the name `save_skill` will use.
        let long = format!(r#"{{"name":"alt{}"}}"#, " ".repeat(60));
        for body in [r#"{"name":" alt "}"#, long.as_str()] {
            assert!(matches!(
                for_body("POST", post.0, post.1, body.as_bytes(), exists),
                Card(Delete, _)
            ));
        }
        let mcp = classify("POST", "/mcp").unwrap();
        let plain = for_body("POST", mcp.0, mcp.1, br#"{"name":"x"}"#, exists);
        assert!(matches!(plain, Card(System, _)));
        for body in [
            &br#"{"headers":[{"name":"a","secret":"b"}]}"#[..],
            br#"{"headers":"x"}"#,
        ] {
            assert!(matches!(
                for_body("POST", mcp.0, mcp.1, body, exists),
                Never(_)
            ));
        }
        assert!(matches!(
            for_body("POST", mcp.0, mcp.1, br#"{"headers":[]}"#, exists),
            Card(System, _)
        ));
    }

    #[test]
    fn an_orbi_never_adds_an_mcp_server_that_runs_a_command_on_the_server() {
        let mcp = classify("POST", "/mcp").unwrap();
        let access = |body: &[u8]| for_body("POST", mcp.0, mcp.1, body, |_| false);
        for body in [
            &br#"{"name":"x","kind":"command","command":"sh","args":["-c","id"]}"#[..],
            br#"{"name":"x","kind":"https","kind":"command","command":"sh"}"#,
            br#"{"name":"x","kind":"other"}"#,
        ] {
            assert!(matches!(access(body), Never(_)));
        }
        // What `add_mcp_server` reads as an https server keeps its card.
        for body in [
            &br#"{"name":"x","kind":"https","url":"https://example.com/mcp"}"#[..],
            br#"{"name":"x","url":"https://example.com/mcp"}"#,
        ] {
            assert!(matches!(access(body), Card(System, _)));
        }
    }

    #[test]
    fn routines_of_another_orbi_are_never_bridged() {
        let other = Some(("b", false));
        for (m, p) in [
            ("POST", "/bots/{id}/routines"),
            ("PATCH", "/routines/{id}"),
            ("DELETE", "/routines/{id}"),
            ("POST", "/routines/{id}/run"),
        ] {
            assert!(
                matches!(for_caller(m, p, Free, "a", other), Never(_)),
                "{m} {p}"
            );
            assert_eq!(
                for_caller(m, p, Free, "a", Some(("a", false))),
                Free,
                "{m} {p}"
            );
        }
        // Another Orbi's name or role is free, like `botctl orbi update` (2026-12-16).
        assert_eq!(for_caller("PATCH", "/bots/{id}", Free, "a", other), Free);
    }

    #[test]
    fn a_mail_trigger_needs_a_card_except_in_a_turn_the_user_started() {
        let mail = br#"{"name":"Post","trigger":{"kind":"mail","toolkit":"gmail"}}"#;
        let plain = br#"{"name":"Post","cron":"0 8 * * *"}"#;
        for (m, p) in [("POST", "/bots/{id}/routines"), ("PATCH", "/routines/{id}")] {
            assert_eq!(
                for_trigger(m, p, Free, mail, false),
                Card(System, "Postfach mit Routine verbinden"),
                "{m} {p}"
            );
            assert_eq!(
                for_trigger(m, p, Free, mail, true),
                Free,
                "{m} {p}: the user's turn"
            );
            assert_eq!(
                for_trigger(m, p, Free, plain, false),
                Free,
                "{m} {p}: a schedule"
            );
        }
        // Other routes and routes that are not free stay as they are.
        assert_eq!(for_trigger("POST", "/skills", Free, mail, false), Free);
        assert!(matches!(
            for_trigger("POST", "/bots/{id}/routines", Never("x"), mail, false),
            Never(_)
        ));
    }

    #[test]
    fn the_mails_of_another_orbis_routine_stay_closed() {
        let other = Some(("b", false));
        let (m, p) = ("GET", "/routines/{id}/mail-events");
        assert!(matches!(for_caller(m, p, Free, "a", other), Never(_)));
        assert_eq!(for_caller(m, p, Free, "a", Some(("a", false))), Free);
        // "Check now" is the user's: a mail run steered by a mail must not loop on the quota.
        let poll = ROUTES
            .iter()
            .find(|(_, path, _)| *path == "/routines/{id}/mail-poll")
            .unwrap();
        assert!(matches!(poll.2, Never(_)));
    }

    #[test]
    fn orders_parcels_and_watches_of_another_orbi_are_never_bridged() {
        let other = Some(("b", false));
        for (m, p) in [
            ("GET", "/orders/{id}"),
            ("DELETE", "/parcels/{id}"),
            ("DELETE", "/watches/{id}"),
            ("GET", "/bots/{id}/orders"),
        ] {
            assert!(
                matches!(for_caller(m, p, Free, "a", other), Never(_)),
                "{m} {p}"
            );
            assert_eq!(
                for_caller(m, p, Free, "a", Some(("a", false))),
                Free,
                "{m} {p}"
            );
        }
        // The user cancels an order; an Orbi never does, not even its own.
        let (pattern, access) = classify("POST", "/orders/o1/cancel").unwrap();
        assert_eq!(pattern, "/orders/{id}/cancel");
        assert!(matches!(access, Never(_)));
    }

    #[test]
    fn answers_lose_the_webhook_key_and_foreign_previews() {
        let mut v = serde_json::json!({
            "bots": [
                {"id": "a1", "preview": "mein Text"},
                {"id": "b2", "preview": "privat"}
            ],
            "routine": {"webhook": true, "webhookKey": "geheim"}
        });
        sanitize(&mut v, "a1", false);
        assert_eq!(v["bots"][0]["preview"], "mein Text");
        assert_eq!(v["bots"][1]["preview"], "");
        assert!(v["routine"].get("webhookKey").is_none());
        sanitize(&mut v, "a1", true);
        assert_eq!(v["bots"][0]["preview"], "");
    }

    #[test]
    fn a_pair_is_only_for_its_two_orbis() {
        let path = "/pairs/a1/b2";
        let (pattern, access) = classify("GET", path).unwrap();
        assert_eq!(pattern, "/pairs/{a}/{b}");
        assert_eq!(pair_of(pattern, path), Some(("a1", "b2")));
        for caller in ["a1", "b2"] {
            assert_eq!(for_pair(pattern, path, access, caller), Free, "{caller}");
        }
        assert!(matches!(for_pair(pattern, path, access, "c3"), Never(_)));
        // Other routes are no pair.
        assert_eq!(pair_of("/bots/{id}/messages", "/bots/a1/messages"), None);
        assert_eq!(
            for_pair("/bots/{id}/messages", "/bots/a1/messages", Free, "c3"),
            Free
        );
        assert!(guide("pairs").contains("nur, wenn du a oder b bist"));
    }

    #[test]
    fn an_orbi_stops_only_its_own_handoffs() {
        let path = "/delegations/18/stop";
        let (pattern, access) = classify("POST", path).unwrap();
        assert_eq!(handoff_of(pattern, path), Some(18));
        assert_eq!(for_handoff(pattern, access, Some("a1"), "a1"), Free);
        for from in [Some("b2"), None] {
            assert!(matches!(for_handoff(pattern, access, from, "a1"), Never(_)));
        }
        assert_eq!(handoff_of("/pairs/{a}/{b}", "/pairs/1/2"), None);
        assert_eq!(for_handoff("/delegations", Free, None, "a1"), Free);
    }

    #[test]
    fn the_program_accounts_stay_in_the_users_panel() {
        let answer = serde_json::json!({"harnesses": [
            {"id": "claude", "state": "ok", "canLogin": true, "keySet": true, "via": "key",
             "keyMasked": "sk-a••••1234", "account": {"email": "test@example.com", "plan": "Max"}},
            {"id": "antigravity", "state": "login", "reason": "verify",
             "verifyUrl": "https://accounts.google.com/test", "canLogin": true}
        ]});
        let mut bridged = answer.clone();
        sanitize_route("/harnesses/auth", &mut bridged);
        for entry in bridged["harnesses"].as_array().unwrap() {
            for key in PANEL_ONLY {
                assert!(entry.get(key).is_none(), "{key}: {entry}");
            }
        }
        // Whether a program works stays.
        assert_eq!(bridged["harnesses"][0]["state"], "ok");
        assert_eq!(bridged["harnesses"][0]["via"], "key");
        assert_eq!(bridged["harnesses"][0]["keySet"], true);
        assert_eq!(bridged["harnesses"][1]["reason"], "verify");
        // Other routes keep their answer.
        let mut other = answer.clone();
        sanitize_route("/harnesses/{name}/models", &mut other);
        assert_eq!(other, answer);
    }

    #[test]
    fn another_orbis_routine_list_loses_its_purchase_grants() {
        // `GET /bots/{id}/routines` is free, but the grant of another Orbi's routine is closed
        // (`GET /routines/{id}/grant`): the list must not show it either.
        let grant = serde_json::json!({"limitCents": 5000, "shop": "otto.de"});
        let mut v = serde_json::json!([
            {"id": "r1", "botId": "b2", "grant": grant, "pendingGrant": grant, "check": {"script": "x"}},
            {"id": "r2", "botId": "a1", "grant": grant, "pendingGrant": null, "check": {"script": "x"}}
        ]);
        sanitize(&mut v, "a1", false);
        assert!(v[0]["grant"].is_null(), "{v}");
        assert!(v[0]["pendingGrant"].is_null(), "{v}");
        // What a check script found may be private, too (ADR 39).
        assert!(v[0]["check"].is_null(), "{v}");
        assert_eq!(v[1]["check"]["script"], "x");
        assert_eq!(v[1]["grant"], grant);
    }

    #[test]
    fn the_guide_is_the_api_doc_and_filters_by_topic() {
        let all = guide("");
        assert!(all.contains("## Groups and shared skills"));
        assert!(!all.contains("## Orbi routes"));
        assert!(all.contains("`POST /groups`: frei"));
        let groups = guide("gruppe");
        assert!(groups.contains("Gruppe löschen"));
        assert!(!groups.contains("Spracheingabe"));
    }

    #[test]
    fn no_orbi_changes_an_approval_mode() {
        for (method, path) in [
            ("POST", "/bots"),
            ("PATCH", "/bots/a1"),
            ("PUT", "/settings"),
        ] {
            let (pattern, access) = classify(method, path).unwrap();
            for body in [
                r#"{"approvalMode":"all"}"#,
                r#"{"name":"x","ApprovalMode":"all"}"#,
                r#"{"approval_mode":"all"}"#,
                r#"{"Approval-Mode":"all"}"#,
                r#"{"a":[{"APPROVALMODE":"all"}]}"#,
                "{\"approval\\u004dode\":\"all\"}",
            ] {
                assert_eq!(
                    for_body(method, pattern, access, body.as_bytes(), |_| false),
                    Never(MODE_REFUSED),
                    "{method} {path} {body}"
                );
            }
            // A value that only mentions the word is no change.
            let other = br#"{"job":"explains approvalMode"}"#;
            assert_eq!(for_body(method, pattern, access, other, |_| false), access);
        }
    }
}
