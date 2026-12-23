//! Memory import (step 7, ADR 29 D15, D22): the user pastes what another assistant knows about
//! them, one fact per line. The parser keeps plain lines, marks the ones `USER.md` already has and
//! the rest is appended to the shared `USER.md` under its lock (temp file plus rename).

use crate::error::ApiError;
use crate::runner::App;

/// The sentence the user sends to the other assistant. Own wording, outside `share/prompts` so it
/// is never copied into an Orbi's folder (D15).
pub const IMPORT_PROMPT: &str = include_str!("../../../share/import/gedaechtnis.md");

pub const MAX_LINES: usize = 200;
pub const MAX_LINE_CHARS: usize = 300;

#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    TooLong(String),
}

impl From<ImportError> for ApiError {
    fn from(error: ImportError) -> Self {
        let ImportError::TooLong(message) = error;
        ApiError::bad("import_too_long", message)
    }
}

/// The text of a list line without its bullet or number: "- a", "* a", "• a", "1. a", "2) a".
fn strip_marker(line: &str) -> &str {
    let line = line.trim();
    for bullet in ["- ", "* ", "• ", "– ", "— ", "+ "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            return rest.trim();
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if (1..=3).contains(&digits)
        && let Some(rest) = line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))
    {
        return rest.trim();
    }
    line
}

/// The facts of a pasted text, in order: fences, headings, bullets, numbers and empty lines are
/// gone; a line that repeats an earlier one (without case) is dropped. At most 200 lines of at
/// most 300 characters, else `import_too_long`.
pub fn parse(text: &str) -> Result<Vec<String>, ImportError> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        let line = strip_marker(trimmed);
        // A marker alone ("-", "1.") is no fact.
        if line.chars().all(|c| !c.is_alphanumeric()) {
            continue;
        }
        if line.chars().count() > MAX_LINE_CHARS {
            return Err(ImportError::TooLong(format!(
                "Eine Zeile ist länger als {MAX_LINE_CHARS} Zeichen. Teile den Text in kurze Zeilen auf."
            )));
        }
        let key = normal(line);
        if !lines.iter().any(|known| normal(known) == key) {
            lines.push(line.to_string());
        }
        if lines.len() > MAX_LINES {
            return Err(ImportError::TooLong(format!(
                "Mehr als {MAX_LINES} Zeilen sind zu viel auf einmal. Schick die wichtigsten."
            )));
        }
    }
    Ok(lines)
}

/// A line for comparing: lower case, one space between words, no end punctuation.
fn normal(line: &str) -> String {
    line.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['.', '!', ';', ','])
        .to_string()
}

/// The facts of `user_md` as `normal` lines (its bullets, without the markers).
fn known_lines(user_md: &str) -> Vec<String> {
    user_md
        .lines()
        .map(|line| normal(strip_marker(line)))
        .filter(|line| !line.is_empty())
        .collect()
}

/// Splits parsed lines into (new, known) against the text of `USER.md`.
pub fn split_known(lines: Vec<String>, user_md: &str) -> (Vec<String>, Vec<String>) {
    let have = known_lines(user_md);
    lines
        .into_iter()
        .partition(|line| !have.contains(&normal(line)))
}

/// `USER.md` with the new facts appended as bullets.
fn appended(user_md: &str, added: &[String]) -> String {
    let mut text = user_md.to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in added {
        text.push_str("- ");
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// The outcome of one import.
#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub added: Vec<String>,
    pub known: Vec<String>,
}

impl App {
    /// What an import would do, without writing.
    pub fn memory_preview(&self, text: &str) -> Result<Imported, ApiError> {
        let lines = parse(&self.vault.mask(text))?;
        let user_md = self.with_user_md(|path| std::fs::read_to_string(path).unwrap_or_default());
        let (added, known) = split_known(lines, &user_md);
        Ok(Imported { added, known })
    }

    /// Imports `text` into the shared `USER.md`: new lines are appended under the `USER.md` lock
    /// with a temp file and a rename, so a merge at the end of an Orbi's turn never sees half a file.
    pub fn memory_import(&self, text: &str) -> Result<Imported, ApiError> {
        let lines = parse(&self.vault.mask(text))?;
        self.with_user_md(|path| {
            let current = std::fs::read_to_string(path).unwrap_or_default();
            let (added, known) = split_known(lines, &current);
            if !added.is_empty() {
                let temp = path.with_extension(format!("md.import-{}.tmp", crate::short_id()));
                std::fs::write(&temp, appended(&current, &added))
                    .and_then(|()| std::fs::rename(&temp, path))
                    .map_err(|error| {
                        ApiError::new(
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            format!("USER.md: {error}"),
                        )
                    })?;
            }
            Ok(Imported { added, known })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_parser_cases() {
        let text = "```\n- Lehrer in Berlin\n* Trinkt Kaffee schwarz\n• Fliegt lieber früh\n1. Plant Lissabon\n2) Mag Fado\n```\n\n## Überschrift\n-\nLehrer in Berlin.\nSchlicht ohne Marker";
        assert_eq!(
            parse(text).unwrap(),
            [
                "Lehrer in Berlin",
                "Trinkt Kaffee schwarz",
                "Fliegt lieber früh",
                "Plant Lissabon",
                "Mag Fado",
                "Schlicht ohne Marker"
            ]
        );
        assert!(parse("").unwrap().is_empty());
        assert!(parse("```\n```\n\n   \n").unwrap().is_empty());
        // A year at the start of a line is no number marker.
        assert_eq!(
            parse("2026 reist er nach Rom").unwrap(),
            ["2026 reist er nach Rom"]
        );
    }

    #[test]
    fn import_dedup_against_user_md() {
        let user_md =
            "# Über Alex\n\n- Name: Alex\n- Lehrer in Berlin\n* Trinkt  Kaffee schwarz.\n";
        let (new, known) = split_known(
            parse("- Lehrer in Berlin\n- trinkt kaffee schwarz\n- Fliegt lieber früh").unwrap(),
            user_md,
        );
        assert_eq!(new, ["Fliegt lieber früh"]);
        assert_eq!(known, ["Lehrer in Berlin", "trinkt kaffee schwarz"]);
        assert_eq!(
            appended("# A\n- x", &new),
            "# A\n- x\n- Fliegt lieber früh\n"
        );
    }

    #[test]
    fn import_too_long() {
        let many = (0..=MAX_LINES)
            .map(|n| format!("- Fakt Nummer {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(matches!(parse(&many), Err(ImportError::TooLong(_))));
        let ok = (0..MAX_LINES)
            .map(|n| format!("- Fakt Nummer {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(parse(&ok).unwrap().len(), MAX_LINES);
        let long = format!("- {}", "a".repeat(MAX_LINE_CHARS + 1));
        assert!(matches!(parse(&long), Err(ImportError::TooLong(_))));
        assert!(parse(&format!("- {}", "a".repeat(MAX_LINE_CHARS))).is_ok());
        let error: ApiError = parse(&long).unwrap_err().into();
        assert_eq!(error.code, "import_too_long");
    }

    #[test]
    fn the_import_writes_user_md_once_per_line() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.init_bot_files(&bot);
        let first = app
            .memory_import("- Lehrer in Berlin\n- Fliegt lieber früh")
            .unwrap();
        assert_eq!(first.added.len(), 2);
        let again = app.memory_import("- lehrer in berlin\n- Mag Fado").unwrap();
        assert_eq!((again.added.len(), again.known.len()), (1, 1));
        let shared = std::fs::read_to_string(app.cfg.data_dir.join("USER.md")).unwrap();
        assert!(shared.contains("- Lehrer in Berlin\n") && shared.contains("- Mag Fado\n"));
        assert!(!shared.contains(".tmp"));
        assert_eq!(shared.matches("Lehrer in Berlin").count(), 1);
    }

    #[test]
    fn a_vault_value_in_the_pasted_text_never_reaches_user_md() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.init_bot_files(&bot);
        app.vault
            .save(
                &app.db,
                None,
                "Probe",
                "api_key",
                &serde_json::json!({"value": "geheimwert-4711"}),
            )
            .unwrap();
        let done = app
            .memory_import("- Mein Schlüssel ist geheimwert-4711")
            .unwrap();
        assert_eq!(done.added.len(), 1);
        let shared = std::fs::read_to_string(app.cfg.data_dir.join("USER.md")).unwrap();
        assert!(!shared.contains("geheimwert-4711"), "{shared}");
    }
}
