use serde_json::{Value, json};

pub const FIGURES: [&str; 25] = [
    "strobi", "freddy", "citrus", "nova", "rundi", "sunee", "kirby", "cloudee", "cubee", "onee",
    "rauti", "trixi", "tropi", "mopsi", "dosi", "erdi", "marsi", "sati", "jupi", "mondi", "veni",
    "nepi", "urani", "pluti", "universi",
];

/// The colours the app offers (light values, `PALETTE` in orbis.js). The last two, brown and grey,
/// are only ever chosen by hand.
pub const COLORS: [&str; 14] = [
    "#d93a3d", "#df6521", "#cf811e", "#8fb82f", "#43a561", "#43a191", "#199ecd", "#3378ec",
    "#4f5ae0", "#8152eb", "#b53acb", "#de3a8e", "#8a6038", "#6b7483",
];

pub fn valid_figure(figure: &str) -> bool {
    FIGURES.contains(&figure)
}

pub fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn color(value: &Value, nullable: bool) -> Result<Option<String>, String> {
    if value.is_null() && nullable {
        return Ok(None);
    }
    let color = value
        .as_str()
        .filter(|color| valid_color(color))
        .ok_or_else(|| "Colour must be #rrggbb".to_string())?;
    Ok(Some(color.to_ascii_lowercase()))
}

pub fn defaults(name: &str) -> Value {
    json!({
        "name": name,
        "occupation": "",
        // null: not chosen yet. The browser fills in its own language (English unless it is German).
        "language": null,
        "replyLength": "medium",
        "theme": "dark",
        "accent": "#f5f5f5",
        "avatarColor": null,
        "avatarFont": null,
        "reduceMotion": "system",
        "sound": true,
        "defaultHarness": null,
        // Where dictation is recognised: "server" or "mac"; null: not chosen yet.
        "dictationOn": null,
        // The approval mode a new Orbi copies (ADR 33): "ask", "auto" or "all".
        "approvalMode": "auto",
        "notifications": {
            "enabled": true,
            "direct": true,
            "group": true,
            "routine": true,
            "approval": true
        },
        "pins": null,
        // Archived chats: chat key -> time of its newest message when it was archived (ms). A newer
        // message brings the chat back into the sidebar; the client compares the two.
        "archived": {},
        // The person's own groups of Orbis in the sidebar, in their order: `{id, name, collapsed, botIds}`.
        "orbiCategories": [],
        "brain": null,
        // How many Orbis may work at once; null: what the server was started with (`run_limit.rs`).
        // Never a number here: the start writes the settings back and would override the server's.
        "maxConcurrentRuns": null,
        "sidebar": {"collapsed": false, "width": 336, "panelWidth": 340},
        "setupDone": false
    })
}

/// Settings have one switch for notices since 0.5.15. Single values from before are made alike, once: anything on
/// switches all kinds and the sound on, off means no sound either.
pub fn unify_notices(settings: &mut Value) {
    let notices = &settings["notifications"];
    let kind = ["direct", "group", "routine", "approval"]
        .iter()
        .any(|key| notices[*key] != json!(false));
    let on = notices["enabled"] != json!(false) && kind;
    for key in ["enabled", "direct", "group", "routine", "approval"] {
        settings["notifications"][key] = json!(on);
    }
    settings["sound"] = json!(on);
}

/// Whether the app language is German. Only `"de"` is: English is the default, also while
/// no language is chosen yet (`null`).
pub fn is_german(settings: &Value) -> bool {
    settings["language"] == "de"
}

/// The language the user chose, as the (German) prompts name it: "Deutsch" or "Englisch".
pub fn language_word(settings: &Value) -> &'static str {
    if is_german(settings) {
        "Deutsch"
    } else {
        "Englisch"
    }
}

/// The settings that shape how Orbis talk, sent with each turn.
pub fn preferences(settings: &Value) -> String {
    let language = language_word(settings);
    let length = match settings["replyLength"].as_str() {
        Some("short") => {
            "Antwortlänge: Kürzer. Antworte so knapp wie möglich: ein bis zwei Sätze, höchstens etwa 40 Wörter. Keine Erklärungen, Beispiele, Listen oder Zusatzinfos, außer sie werden ausdrücklich verlangt. Bei Aufgaben nur das Ergebnis und höchstens einen offenen Punkt."
        }
        Some("long") => {
            "Antwortlänge: Länger. Antworte ausführlich: Nenne zuerst das Ergebnis, erkläre dann Begründung, Hintergründe und relevante Details in mehreren Absätzen; lange Teile beginnen mit einem **fetten** Stichwort. Nutze passende Beispiele; Listen sind erlaubt, wenn sie helfen. Lass nichts Wichtiges weg, aber ohne Füllsätze."
        }
        _ => {
            "Antwortlänge: Standard. Nenne zuerst das Ergebnis. Eine kleine Frage bekommt einen Satz, sonst reichen meist 20 bis 80 Wörter. Nur wenn es wirklich nötig ist, etwa bei mehreren Themen oder einer Erklärung, bis zu 300, in kurzen Absätzen. Längeres gehört in eine Datei oder Karte, die Blase nennt das Wichtigste daraus."
        }
    };
    let mut text = format!(
        "\n\n## Einstellungen des Nutzers\nApp-Sprache: {language}. Antworte in der Sprache der Nachricht, auf die du antwortest (ein früherer Auftrag behält seine), auch in Karten. Nur wenn die unklar ist (keine Wörter, nur eine Datei, eine Kartenantwort, eine Routine oder ein Hintergrund-Turn), antworte auf {language}.\n{length} Diese Längenvorgabe gilt für jede Antwort, auch mit botctl say, und hat Vorrang vor allgemeinen Längenhinweisen in deinen Grundregeln. Ein ausdrücklicher Wunsch in der aktuellen Nachricht oder in den eigenen Anweisungen geht vor.\n"
    );
    if let Some(job) = settings["occupation"]
        .as_str()
        .filter(|job| !job.is_empty())
    {
        text.push_str(&format!("Beruf des Nutzers: {job}.\n"));
    }
    text
}

/// Stored settings on top of the defaults, so keys added later get their default.
/// Settings stored without a `language` key come from a version whose default was German:
/// they stay German. A new server stores `"language": null` from its first start (main.rs).
pub fn merged(name: &str, stored: Option<Value>) -> Value {
    let mut out = defaults(name);
    let Some(Value::Object(stored)) = stored else {
        return out;
    };
    if !stored.contains_key("language") {
        out["language"] = json!("de");
    }
    for (key, value) in stored {
        match (out.get_mut(&key), value) {
            (Some(Value::Object(base)), Value::Object(nested)) => base.extend(nested),
            (_, value) => out[key.as_str()] = value,
        }
    }
    out
}

/// A brain folder on the Mac: absolute or `~/…`, no `..` segment, no control characters, not `/`
/// and not the home folder itself.
fn brain_folder(value: &Value) -> Result<String, String> {
    let message = "brain must be a folder path (absolute or starting with ~/) or null";
    let folder = value
        .as_str()
        .map(str::trim)
        .filter(|folder| !folder.is_empty() && folder.chars().count() <= 1024)
        .ok_or(message)?;
    let rooted = folder.starts_with('/') || folder.starts_with("~/");
    let clean =
        !folder.chars().any(char::is_control) && !folder.split('/').any(|part| part == "..");
    // The whole disk or the home folder is no notes folder, also when written with `.`
    // segments (`/.`, `~/./`): `.` is the folder itself.
    let mut parts = folder
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".");
    let whole = match parts.next() {
        None => true,
        Some("~") => parts.next().is_none(),
        Some(_) => false,
    };
    if rooted && clean && !whole {
        Ok(folder.to_string())
    } else {
        Err(message.into())
    }
}

/// A chat key as pins and archived chats use it: `bot:<id>` or `group:<id>`.
pub fn valid_chat_key(key: &str) -> bool {
    key.strip_prefix("bot:")
        .or_else(|| key.strip_prefix("group:"))
        .is_some_and(|id| !id.is_empty() && id.len() <= 100)
}

/// Limits of the sidebar categories.
const MAX_CATEGORIES: usize = 50;
const MAX_CATEGORY_NAME: usize = 60;
const MAX_CATEGORY_BOTS: usize = 500;

/// The sidebar categories as they are stored: `[{id, name, collapsed, botIds}]`. Names are trimmed and an Orbi
/// listed twice stays in the first category that names it.
fn orbi_categories(value: &Value) -> Result<Value, String> {
    let message = "orbiCategories must be a list of at most 50 {id, name, collapsed, botIds}";
    let list = value
        .as_array()
        .filter(|list| list.len() <= MAX_CATEGORIES)
        .ok_or(message)?;
    let mut ids = std::collections::HashSet::new();
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let id = item["id"]
            .as_str()
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 64
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            })
            .ok_or(message)?;
        let name = item["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty() && name.chars().count() <= MAX_CATEGORY_NAME)
            .ok_or("A category name has 1 to 60 characters")?;
        let collapsed = match &item["collapsed"] {
            Value::Null => false,
            value => value.as_bool().ok_or(message)?,
        };
        let bots = item["botIds"]
            .as_array()
            .filter(|bots| bots.len() <= MAX_CATEGORY_BOTS)
            .ok_or(message)?;
        let mut members = Vec::with_capacity(bots.len());
        for bot in bots {
            let bot = bot
                .as_str()
                .filter(|bot| !bot.is_empty() && bot.len() <= 100)
                .ok_or(message)?;
            if taken.insert(bot) {
                members.push(bot);
            }
        }
        if !ids.insert(id) {
            return Err("Category ids must differ".into());
        }
        out.push(json!({"id": id, "name": name, "collapsed": collapsed, "botIds": members}));
    }
    Ok(Value::Array(out))
}

pub fn patch(current: &Value, patch: &Value) -> Result<Value, String> {
    if !patch.is_object() {
        return Err("Settings must be a JSON object".into());
    }
    let mut out = current.clone();
    if let Some(value) = patch.get("name") {
        let name = value
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty() && name.chars().count() <= 100)
            .ok_or_else(|| "name must have 1 to 100 characters".to_string())?;
        out["name"] = json!(name);
    }
    if let Some(value) = patch.get("orbiCategories") {
        out["orbiCategories"] = orbi_categories(value)?;
    }
    if let Some(value) = patch.get("occupation") {
        let occupation = value
            .as_str()
            .map(str::trim)
            .filter(|occupation| occupation.chars().count() <= 120)
            .ok_or_else(|| "occupation must be text with at most 120 characters".to_string())?;
        out["occupation"] = json!(occupation);
    }
    for (key, choices) in [
        ("language", &["de", "en"][..]),
        ("replyLength", &["short", "medium", "long"][..]),
        ("theme", &["system", "dark", "light"][..]),
        ("reduceMotion", &["system", "on", "off"][..]),
        ("approvalMode", &["ask", "auto", "all"][..]),
        ("dictationOn", &["server", "mac"][..]),
    ] {
        if let Some(value) = patch.get(key) {
            let choice = value
                .as_str()
                .filter(|choice| choices.contains(choice))
                .ok_or_else(|| format!("{key} has an invalid value"))?;
            out[key] = json!(choice);
        }
    }
    // Profile avatar (Figma 05.01): initials in one of five colours and three fonts; null = default.
    for (key, choices) in [
        (
            "avatarColor",
            &["blau", "gruen", "rosa", "violett", "sand"][..],
        ),
        ("avatarFont", &["schlicht", "serifen", "mono"][..]),
    ] {
        if let Some(value) = patch.get(key) {
            if value.is_null() {
                out[key] = Value::Null;
            } else {
                let choice = value
                    .as_str()
                    .filter(|choice| choices.contains(choice))
                    .ok_or_else(|| format!("{key} has an invalid value"))?;
                out[key] = json!(choice);
            }
        }
    }
    // The program new Orbis start with; null = the server's own default.
    if let Some(value) = patch.get("defaultHarness") {
        if value.is_null() {
            out["defaultHarness"] = Value::Null;
        } else {
            let program = value
                .as_str()
                .filter(|program| crate::adapters::NAMES.contains(program))
                .ok_or("defaultHarness must be a known program or null")?;
            out["defaultHarness"] = json!(program);
        }
    }
    // No upper bound: the app only warns (`run_limit.rs`).
    if let Some(value) = patch.get("maxConcurrentRuns") {
        if !value.is_null() && value.as_u64().is_none_or(|n| n == 0) {
            return Err("maxConcurrentRuns must be a whole number from 1, or null".into());
        }
        out["maxConcurrentRuns"] = value.clone();
    }
    if let Some(value) = patch.get("accent") {
        out["accent"] = json!(color(value, false)?.expect("non-null colour"));
    }
    if let Some(value) = patch.get("sound") {
        out["sound"] = json!(value.as_bool().ok_or("sound must be boolean")?);
    }
    if let Some(value) = patch.get("notifications") {
        let notifications = value.as_object().ok_or("notifications must be an object")?;
        for (key, value) in notifications {
            if !["enabled", "direct", "group", "routine", "approval"].contains(&key.as_str()) {
                continue;
            }
            out["notifications"][key] = json!(
                value
                    .as_bool()
                    .ok_or_else(|| format!("notifications.{key} must be boolean"))?
            );
        }
    }
    // The Mac folder that is the Orbis' brain; null = no folder, they use their memory.
    if let Some(value) = patch.get("brain") {
        out["brain"] = if value.is_null() {
            Value::Null
        } else {
            json!(brain_folder(value)?)
        };
    }
    if let Some(value) = patch.get("setupDone") {
        out["setupDone"] = json!(value.as_bool().ok_or("setupDone must be boolean")?);
    }
    if let Some(value) = patch.get("pins").filter(|value| value.is_null()) {
        // null = the default pin (the main Orbi).
        out["pins"] = value.clone();
    } else if let Some(value) = patch.get("pins") {
        let pins = value.as_array().ok_or("pins must be a list or null")?;
        if pins.len() > 100 {
            return Err("pins may contain at most 100 chats".into());
        }
        let mut normalized = Vec::new();
        for pin in pins {
            let pin = pin.as_str().ok_or("pins must contain chat keys")?;
            if !valid_chat_key(pin) {
                return Err("pins must contain bot:<id> or group:<id>".into());
            }
            if normalized.contains(&pin) {
                return Err("pins must not contain duplicates".into());
            }
            normalized.push(pin);
        }
        out["pins"] = json!(normalized);
    }
    // The whole list of archived chats; `{}` restores every chat.
    if let Some(value) = patch.get("archived") {
        let archived = value.as_object().ok_or("archived must be an object")?;
        if archived.len() > 200 {
            return Err("archived may contain at most 200 chats".into());
        }
        let mut normalized = serde_json::Map::new();
        for (key, at) in archived {
            if !valid_chat_key(key) {
                return Err("archived keys must be bot:<id> or group:<id>".into());
            }
            let at = at
                .as_i64()
                .filter(|at| *at >= 0)
                .ok_or("archived values must be times in milliseconds")?;
            normalized.insert(key.clone(), json!(at));
        }
        out["archived"] = Value::Object(normalized);
    }
    if let Some(value) = patch.get("sidebar") {
        let sidebar = value.as_object().ok_or("sidebar must be an object")?;
        for (key, value) in sidebar {
            match key.as_str() {
                "collapsed" => {
                    out["sidebar"][key] =
                        json!(value.as_bool().ok_or("sidebar.collapsed must be boolean")?);
                }
                "width" | "panelWidth" => {
                    let (min, max) = if key == "width" {
                        (260, 440)
                    } else {
                        // Same limits as `LEISTE` in core/app.js (the right panel may reach 520).
                        (300, 520)
                    };
                    let width = value
                        .as_i64()
                        .filter(|width| (min..=max).contains(width))
                        .ok_or_else(|| format!("sidebar.{key} must be between {min} and {max}"))?;
                    out["sidebar"][key] = json!(width);
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    #[test]
    fn avatar_colour_and_font_are_validated() {
        let current = defaults("Anna");
        assert_eq!(current["avatarColor"], Value::Null);
        let changed = patch(
            &current,
            &json!({"avatarColor":"rosa","avatarFont":"serifen"}),
        )
        .unwrap();
        assert_eq!(changed["avatarColor"], "rosa");
        assert_eq!(changed["avatarFont"], "serifen");
        let reset = patch(&changed, &json!({"avatarColor":null})).unwrap();
        assert_eq!(reset["avatarColor"], Value::Null);
        assert!(patch(&current, &json!({"avatarColor":"#ff0000"})).is_err());
        assert!(patch(&current, &json!({"avatarFont":"comic"})).is_err());
    }

    use super::*;

    #[test]
    fn patch_keeps_omitted_and_nested_settings() {
        let current = defaults("Anna");
        let changed = patch(
            &current,
            &json!({"name":" Anna B ","theme":"light","notifications":{"direct":false},"sidebar":{"width":300}}),
        )
        .unwrap();
        assert_eq!(changed["name"], "Anna B");
        assert_eq!(changed["occupation"], "");
        assert_eq!(changed["notifications"]["direct"], false);
        assert_eq!(changed["notifications"]["group"], true);
        assert_eq!(changed["sidebar"]["width"], 300);
        assert_eq!(changed["sidebar"]["panelWidth"], 340);
    }

    #[test]
    fn panel_width_accepts_what_the_window_allows() {
        let current = defaults("Anna");
        // 300..520 is what the right panel can be dragged to (LEISTE.rechts in core/app.js).
        for width in [300, 500, 520] {
            let changed = patch(&current, &json!({"sidebar":{"panelWidth":width}})).unwrap();
            assert_eq!(changed["sidebar"]["panelWidth"], width);
        }
    }

    #[test]
    fn preferences_follow_language_length_and_occupation() {
        let mut settings = patch(&defaults("Anna"), &json!({"language":"de"})).unwrap();
        let text = preferences(&settings);
        assert!(
            text.contains("Deutsch")
                && text.contains("Antwortlänge: Standard")
                && !text.contains("Beruf")
        );
        settings = patch(
            &settings,
            &json!({"language":"en","replyLength":"short","occupation":"Designerin"}),
        )
        .unwrap();
        let text = preferences(&settings);
        assert!(text.contains("Englisch") && text.contains("ein bis zwei Sätze"));
        // The setting is the app language; the reply follows the user's latest message.
        assert!(text.contains("App-Sprache: Englisch."));
        assert!(text.contains("Antworte in der Sprache der Nachricht, auf die du antwortest"));
        assert!(text.contains("antworte auf Englisch."));
        assert!(!text.contains("Sprache: Antworte auf"));
        assert!(text.contains("Beruf des Nutzers: Designerin."));
        let long = preferences(&patch(&settings, &json!({"replyLength":"long"})).unwrap());
        assert!(
            long.contains("Antwortlänge: Länger")
                && long.contains("mehreren Absätzen")
                && long.contains("Vorrang")
                && long.contains("botctl say")
        );
    }

    #[test]
    fn validation_rejects_bad_values() {
        let current = defaults("Anna");
        for bad in [
            json!({"name":""}),
            json!({"language":"fr"}),
            json!({"replyLength":"standard"}),
            json!({"accent":"red"}),
            json!({"sidebar":{"width":259}}),
            json!({"sidebar":{"panelWidth":521}}),
            json!({"pins":["bad"]}),
            json!({"archived":["bot:a"]}),
            json!({"archived":{"bad":1}}),
            json!({"archived":{"bot:a":-1}}),
            json!({"archived":{"bot:a":"today"}}),
            json!({"sound":"yes"}),
            json!({"defaultHarness":"word"}),
        ] {
            assert!(patch(&current, &bad).is_err(), "accepted {bad}");
        }
        let program = patch(&current, &json!({"defaultHarness":"claude"})).unwrap();
        assert_eq!(program["defaultHarness"], "claude");
        let reset = patch(&program, &json!({"defaultHarness":null})).unwrap();
        assert!(reset["defaultHarness"].is_null());
        assert!(valid_figure("erdi") && valid_figure("strobi"));
        assert!(!valid_figure("unknown"));
        assert!(valid_color("#Aa00fF") && !valid_color("#12345"));
    }

    #[test]
    fn archived_chats_are_a_map_of_chat_keys_to_times() {
        let current = defaults("Anna");
        assert_eq!(current["archived"], json!({}));
        let archived = patch(&current, &json!({"archived":{"bot:a":5,"group:b":0}})).unwrap();
        assert_eq!(archived["archived"], json!({"bot:a":5,"group:b":0}));
        // The patch is the whole list: what it leaves out is restored.
        let restored = patch(&archived, &json!({"archived":{"group:b":0}})).unwrap();
        assert_eq!(restored["archived"], json!({"group:b":0}));
        // Settings stored before archiving existed get the empty list.
        assert_eq!(
            merged("X", Some(json!({"name":"A"})))["archived"],
            json!({})
        );
    }

    #[test]
    fn old_single_notice_values_become_one_switch() {
        for (stored, on) in [
            (
                json!({"sound":false,"notifications":{"direct":false}}),
                true,
            ),
            (
                json!({"sound":true,"notifications":{"enabled":false}}),
                false,
            ),
            (
                json!({"notifications":{"direct":false,"group":false,"routine":false,"approval":false}}),
                false,
            ),
        ] {
            let mut settings = merged("X", Some(stored));
            unify_notices(&mut settings);
            assert_eq!(settings["sound"], on);
            for key in ["enabled", "direct", "group", "routine", "approval"] {
                assert_eq!(settings["notifications"][key], on, "{key}");
            }
        }
        assert_eq!(merged("X", None)["sound"], true);
    }

    #[test]
    fn merged_adds_new_defaults_and_null_pins_mean_default() {
        let stored = json!({"name":"Anna","pins":["bot:a"],"sidebar":{"width":300}});
        let settings = merged("Fallback", Some(stored));
        assert_eq!(settings["name"], "Anna");
        assert_eq!(settings["pins"], json!(["bot:a"]));
        assert_eq!(settings["sidebar"]["width"], 300);
        assert_eq!(settings["sidebar"]["panelWidth"], 340);
        assert_eq!(settings["setupDone"], false);
        assert!(merged("X", None)["pins"].is_null());
        let reset = patch(&settings, &json!({"pins":null,"setupDone":true})).unwrap();
        assert!(reset["pins"].is_null());
        assert_eq!(reset["setupDone"], true);
        assert!(patch(&settings, &json!({"setupDone":"yes"})).is_err());
    }

    #[test]
    fn language_is_unset_on_a_new_server_and_german_for_older_settings() {
        // A new server: nothing stored yet, or the blob its first start wrote with null.
        assert!(merged("X", None)["language"].is_null());
        assert!(merged("X", Some(json!({"language":null})))["language"].is_null());
        // Settings from before the default changed carry no key: they stay German.
        assert_eq!(merged("X", Some(json!({"name":"A"})))["language"], "de");
        assert_eq!(
            merged("X", Some(json!({"language":"en"})))["language"],
            "en"
        );
        assert_eq!(
            merged("X", Some(json!({"language":"de"})))["language"],
            "de"
        );
        // Only "de" is German: unset means English.
        assert_eq!(language_word(&merged("X", None)), "Englisch");
        assert_eq!(language_word(&json!({"language":"de"})), "Deutsch");
        assert_eq!(language_word(&json!({"language":"en"})), "Englisch");
        // The setting can be chosen, never cleared again.
        assert!(patch(&defaults("X"), &json!({"language":null})).is_err());
    }

    #[test]
    fn brain_folder_defaults_to_null_and_is_validated() {
        let current = defaults("Anna");
        assert!(current["brain"].is_null());
        let set = patch(&current, &json!({"brain":" ~/Brain "})).unwrap();
        assert_eq!(set["brain"], "~/Brain");
        let abs = patch(&set, &json!({"brain":"/Users/a/Brain Ordner"})).unwrap();
        assert_eq!(abs["brain"], "/Users/a/Brain Ordner");
        // A hidden folder or a `.` inside the path is still a real folder.
        for good in ["~/.brain", "~/./Brain", "/Users/a/.notes"] {
            assert_eq!(
                patch(&current, &json!({"brain":good})).unwrap()["brain"],
                good
            );
        }
        assert!(patch(&abs, &json!({"brain":null})).unwrap()["brain"].is_null());
        assert_eq!(
            patch(&abs, &json!({"theme":"light"})).unwrap()["brain"],
            abs["brain"]
        );
        for bad in [
            json!({"brain":""}),
            json!({"brain":"  "}),
            json!({"brain":"Brain"}),
            json!({"brain":"~"}),
            json!({"brain":"~/"}),
            json!({"brain":"~//"}),
            json!({"brain":"/"}),
            json!({"brain":"//"}),
            // `.` is the folder itself: still the whole disk or the home folder.
            json!({"brain":"/."}),
            json!({"brain":"/./"}),
            json!({"brain":"/./."}),
            json!({"brain":"~/."}),
            json!({"brain":"~/./"}),
            json!({"brain":"~/.//."}),
            json!({"brain":"~/a/../b"}),
            json!({"brain":"/a/../b"}),
            json!({"brain":"/a\nb"}),
            json!({"brain":"/a\u{0}b"}),
            json!({"brain":5}),
            json!({"brain":format!("/{}", "a".repeat(1024))}),
        ] {
            assert!(patch(&current, &bad).is_err(), "accepted {bad}");
        }
        assert_eq!(merged("X", Some(json!({"name":"A"})))["brain"], Value::Null);
    }
}
