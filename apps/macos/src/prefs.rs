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
    /// "dark" or "light": the Dock icon the person chose; empty = the bundled one.
    pub app_icon: String,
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
}

/// The icon in the app bundle (`icons/icon.png`) is the light one.
pub const DEFAULT_ICON: &str = "light";

/// Only these two names are accepted; anything else is refused.
pub fn parse_icon(variant: &str) -> Option<&'static str> {
    match variant {
        "dark" => Some("dark"),
        "light" => Some("light"),
        _ => None,
    }
}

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

    /// The chosen Dock icon; a missing or unknown value means the bundled default.
    pub fn icon(&self) -> &'static str {
        parse_icon(&self.app_icon).unwrap_or(DEFAULT_ICON)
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

    #[test]
    fn only_dark_and_light_are_icon_choices() {
        assert_eq!(parse_icon("dark"), Some("dark"));
        assert_eq!(parse_icon("light"), Some("light"));
        for bad in ["", "Dark", "../dark", "dark ", "blue"] {
            assert_eq!(parse_icon(bad), None, "{bad:?}");
        }
        let mut prefs = Prefs::default();
        assert_eq!(prefs.icon(), DEFAULT_ICON);
        prefs.app_icon = "dark".into();
        assert_eq!(prefs.icon(), "dark");
        prefs.app_icon = "garbage".into();
        assert_eq!(prefs.icon(), DEFAULT_ICON);
        // Older prefs files without the field still load.
        let old: Prefs = serde_json::from_str(r#"{"backgroundWork":true,"macId":"x"}"#).unwrap();
        assert_eq!(old.icon(), DEFAULT_ICON);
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
    fn mac_ids_are_hex_only() {
        assert!(valid_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_id(""));
        assert!(!valid_id("../../etc/passwd/0123456789abcdef"));
    }
}
