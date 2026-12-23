//! Language of the menu bar and the app's own dialogs: German or English, like the server UI.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Only these two names are accepted; anything else is refused.
pub fn parse(language: &str) -> Option<&'static str> {
    match language {
        "de" => Some("de"),
        "en" => Some("en"),
        _ => None,
    }
}

/// The language the server UI reported last, else German on a German Mac and English otherwise
/// (the same rule as the app's pages, `ui/i18n.js`).
pub fn pick(stored: &str, system: &str) -> &'static str {
    parse(stored).unwrap_or(if system.to_ascii_lowercase().starts_with("de") {
        "de"
    } else {
        "en"
    })
}

/// The first of the Mac's preferred languages, for example "de-DE"; empty if it cannot be read.
pub fn system() -> String {
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .map(|output| first_language(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

/// `defaults` prints a list: `(`, then one quoted or bare name per line.
fn first_language(list: &str) -> String {
    list.lines()
        .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
        .find(|line| !line.is_empty() && *line != "(" && *line != ")")
        .unwrap_or_default()
        .into()
}

/// Sets the language; true if it changed.
pub fn set(language: &str) -> bool {
    let english = language == "en";
    ENGLISH.swap(english, Ordering::SeqCst) != english
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::SeqCst)
}

/// The text in the app's language: `t("Abbrechen", "Cancel")`. German until `set` says otherwise.
pub fn t(german: &'static str, english: &'static str) -> &'static str {
    if self::english() { english } else { german }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reported_language_wins_else_the_macs() {
        assert_eq!(pick("en", "de-DE"), "en");
        assert_eq!(pick("de", "en-US"), "de");
        assert_eq!(pick("", "de-AT"), "de");
        assert_eq!(pick("", "fr-FR"), "en");
        assert_eq!(pick("x", ""), "en");
        assert_eq!(
            first_language("(\n    \"de-DE\",\n    \"en-DE\"\n)\n"),
            "de-DE"
        );
        assert_eq!(first_language("(\n    de\n)\n"), "de");
        assert_eq!(first_language(""), "");
    }
}
