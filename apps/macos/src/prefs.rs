//! App-only preferences that the server does not store.

use crate::connection::{app_dir, save_json};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

/// Held around every load → change → save of `prefs.json`, so two writers never lose
/// each other's change.
pub static FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// Closing the window hides it; the app (and its Mac bridge) keeps running.
    pub background_work: bool,
    /// Stable id of this Mac; names its bridge socket on the server.
    pub mac_id: String,
    /// "dark", "light" or "system": the theme chosen in OrbitBot's settings, mirrored here
    /// so the app's own windows (setup, permission helper) look like the server UI.
    pub theme: String,
    /// "de" or "en": the language the server UI shows, for the menu bar and dialogs;
    /// empty = the Mac's language.
    pub language: String,
    /// The user looks for new versions of the app themselves (ADR 42).
    pub updates_by_hand: bool,
    /// "<version> <server>" of the click on "Update": the new app updates that server without asking again.
    pub update_server: String,
    /// What macOS last said about "Automation" for an app, by bundle id (`mac_apps.rs`).
    pub automation: std::collections::BTreeMap<String, bool>,
    /// The user removed dictation on this Mac (`dictation.rs`).
    pub dictation_off: bool,
    /// The downloaded speech model in use (`speech_models.rs`). Empty: never chosen, Apple's recognition;
    /// [`APPLE`]: Apple chosen on purpose, a new model waits for "Use".
    pub speech_model: String,
    /// The figure of the main Orbi last seen: the menu bar shows it before and without a connection.
    pub menu_figure: String,
}

/// Apple's recognition as a choice of its own, no id of a downloadable model.
pub const APPLE: &str = "apple";

/// The server UI starts dark; so do the app's windows until the settings say otherwise.
pub const DEFAULT_THEME: &str = "dark";

/// Same three values as the theme setting of the server UI; anything else is refused.
pub fn parse_theme(theme: &str) -> Option<&'static str> {
    match theme {
        "dark" => Some("dark"),
        "light" => Some("light"),
        "system" => Some("system"),
        _ => None,
    }
}

impl Prefs {
    /// The mirrored theme; a missing or unknown value means the default.
    pub fn theme(&self) -> &'static str {
        parse_theme(&self.theme).unwrap_or(DEFAULT_THEME)
    }

    /// A speech model is downloaded and checked. The first one is what the user wanted to dictate with; after a
    /// choice, also of Apple, it waits for "Use".
    pub fn speech_model_loaded(&mut self, id: String) {
        if self.speech_model.is_empty() {
            self.speech_model = id;
        }
    }

    /// Apple's recognition is switched off, and with it the choice of Apple: else the next model would wait for
    /// "Use" while nothing dictates.
    pub fn switch_apple_off(&mut self) {
        self.dictation_off = true;
        if self.speech_model == APPLE {
            self.speech_model.clear();
        }
    }
}

fn path() -> Result<PathBuf, String> {
    Ok(app_dir()?.join("prefs.json"))
}

pub fn load() -> Prefs {
    let Ok(text) = path().and_then(|path| fs::read_to_string(path).map_err(|e| e.to_string()))
    else {
        return Prefs::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|error| {
        eprintln!("prefs.json is unreadable, using defaults: {error}");
        Prefs::default()
    })
}

/// This Mac's stable id, created and saved on first use.
pub fn mac_id() -> Result<String, String> {
    let _guard = FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut prefs = load();
    if !valid_id(&prefs.mac_id) {
        let mut bytes = [0u8; 16];
        fs::File::open("/dev/urandom")
            .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
            .map_err(|error| error.to_string())?;
        prefs.mac_id = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        save(&prefs)?;
    }
    Ok(prefs.mac_id)
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn save(prefs: &Prefs) -> Result<(), String> {
    save_json(&path()?, prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let prefs: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, Prefs::default());
        let prefs: Prefs = serde_json::from_str(r#"{"backgroundWork":true}"#).unwrap();
        assert!(prefs.background_work);
        assert!(prefs.mac_id.is_empty());
    }

    /// Older versions let the user choose a dark app icon: the file still loads and the choice is gone.
    #[test]
    fn a_stored_app_icon_is_ignored() {
        let old: Prefs =
            serde_json::from_str(r#"{"appIcon":"dark","backgroundWork":true}"#).unwrap();
        assert!(old.background_work);
        assert!(!serde_json::to_string(&old).unwrap().contains("appIcon"));
    }

    #[test]
    fn only_the_three_settings_themes_are_accepted() {
        for good in ["dark", "light", "system"] {
            assert_eq!(parse_theme(good), Some(good));
        }
        for bad in ["", "Dark", "auto", "dark ", "../light"] {
            assert_eq!(parse_theme(bad), None, "{bad:?}");
        }
        let mut prefs = Prefs::default();
        assert_eq!(prefs.theme(), DEFAULT_THEME);
        prefs.theme = "light".into();
        assert_eq!(prefs.theme(), "light");
        prefs.theme = "garbage".into();
        assert_eq!(prefs.theme(), DEFAULT_THEME);
        let old: Prefs = serde_json::from_str(r#"{"appIcon":"dark"}"#).unwrap();
        assert_eq!(old.theme(), DEFAULT_THEME);
    }

    #[test]
    fn a_new_speech_model_is_used_only_when_none_was_chosen() {
        for (chosen, after) in [
            ("", "canary-180m-flash"),
            (APPLE, APPLE),
            ("parakeet-ultra", "parakeet-ultra"),
        ] {
            // As it comes back from the file.
            let stored = serde_json::json!({ "speechModel": chosen }).to_string();
            let mut prefs: Prefs = serde_json::from_str(&stored).unwrap();
            prefs.speech_model_loaded("canary-180m-flash".into());
            assert_eq!(prefs.speech_model, after);
            let stored = serde_json::to_string(&prefs).unwrap();
            assert_eq!(serde_json::from_str::<Prefs>(&stored).unwrap(), prefs);
        }
        assert!(crate::speech_models::find(APPLE).is_none());
    }

    #[test]
    fn switching_apple_off_forgets_only_the_choice_of_apple() {
        for (chosen, after) in [(APPLE, ""), ("", ""), ("parakeet-ultra", "parakeet-ultra")] {
            let mut prefs = Prefs {
                speech_model: chosen.into(),
                ..Prefs::default()
            };
            prefs.switch_apple_off();
            assert!(prefs.dictation_off);
            assert_eq!(prefs.speech_model, after);
        }
    }

    #[test]
    fn mac_ids_are_hex_only() {
        assert!(valid_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_id(""));
        assert!(!valid_id("../../etc/passwd/0123456789abcdef"));
    }
}
