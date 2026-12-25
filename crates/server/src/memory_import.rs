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

/// The text of a list line without its bullet: "- a", "* a", "• a".
fn strip_bullet(line: &str) -> &str {
    let line = line.trim();
    for bullet in ["- ", "* ", "• ", "– ", "— ", "+ "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            return rest.trim();
        }
    }
    line
}

/// The number a line starts with and the text after it: "1. a", "2) a".
fn numbered(line: &str) -> Option<(u32, &str)> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if !(1..=3).contains(&digits) {
        return None;
    }
    let (number, rest) = line.split_at(digits);
    let rest = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))?;
    Some((number.parse().ok()?, rest.trim()))
}

/// The months as a date names them, German and English, in lower case.
const MONTHS: &[&str] = &[
    "januar",
    "jänner",
    "january",
    "jan",
    "jän",
    "februar",
    "february",
    "feb",
    "märz",
    "march",
    "mär",
    "mrz",
    "mar",
    "april",
    "apr",
    "mai",
    "may",
    "juni",
    "june",
    "jun",
    "juli",
    "july",
    "jul",
    "august",
    "aug",
    "september",
    "sept",
    "sep",
    "oktober",
    "october",
    "okt",
    "oct",
    "november",
    "nov",
    "dezember",
    "december",
    "dez",
    "dec",
];

/// Whether what follows "24. " makes it a day: "Dezember …", "Dez. …", "12. 1990 …".
fn is_month(rest: &str) -> bool {
    let word: String = rest.chars().take_while(|c| c.is_alphabetic()).collect();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    MONTHS.contains(&word.to_lowercase().as_str())
        || ((1..=2).contains(&digits) && rest[digits..].starts_with('.'))
}

/// The lines without the numbers of a list. A number belongs to a list only when it counts on from
/// a line with 1; any other is part of the fact ("2. Kind heißt Mia"), like the day of a date.
fn strip_numbers<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut out = lines.to_vec();
    let found: Vec<(usize, u32, &str)> = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| numbered(line).map(|(number, rest)| (at, number, rest)))
        .collect();
    let mut in_list = false;
    for (i, (at, number, rest)) in found.iter().enumerate() {
        let next = found.get(i + 1).map(|(_, next, _)| *next);
        in_list = if *number == 1 {
            next == Some(2) && !is_month(rest)
        } else {
            in_list && found[i - 1].1 + 1 == *number
        };
        if in_list && !is_month(rest) {
            out[*at] = rest;
        }
    }
    out
}

/// The facts of a pasted text, in order: fences, headings, bullets, list numbers and empty lines are
/// gone; a line that repeats an earlier one (without case) is dropped. At most 200 lines of at
/// most 300 characters, else `import_too_long`.
pub fn parse(text: &str) -> Result<Vec<String>, ImportError> {
    let mut lines: Vec<String> = Vec::new();
    let raw: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("```") && !line.starts_with('#') && !line.is_empty())
        .collect();
    for line in strip_numbers(&raw) {
        let line = strip_bullet(line);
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
        .map(|line| normal(strip_bullet(line)))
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

/// The section for imported facts in a `USER.md` that has sections of its own.
const IMPORTED: &str = "## Importiert";

/// `USER.md` with the new facts appended as bullets. Below the title it may have sections
/// ("## Allergien"): then the facts get their own one, so none stands under a foreign heading.
fn appended(user_md: &str, added: &[String]) -> String {
    let mut lines: Vec<String> = user_md.lines().map(String::from).collect();
    let heading = |line: &String| line.starts_with('#');
    let mut at = lines.len();
    if let Some(section) = lines.iter().position(|line| line.trim_end() == IMPORTED) {
        let end = lines[section + 1..].iter().position(heading);
        at = end.map_or(lines.len(), |end| section + 1 + end);
        while at > section + 1 && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
    } else if lines.iter().any(|line| line.starts_with("##")) {
        if lines.last().is_some_and(|line| !line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(IMPORTED.into());
        at = lines.len();
    }
    lines.splice(at..at, added.iter().map(|line| format!("- {line}")));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// The outcome of one import.
#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    pub added: Vec<String>,
    pub known: Vec<String>,
}

/// The shared `USER.md` for an import. One that cannot be read is never taken for an empty one.
fn known_text(path: &std::path::Path) -> Result<String, ApiError> {
    App::read_user_md(path).map_err(|error| {
        warn!("memory", "Could not read USER.md: {error}");
        ApiError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "Die Notizen über dich (USER.md) lassen sich nicht lesen. Es wurde nichts geändert.",
        )
    })
}

impl App {
    /// What an import would do, without writing.
    pub fn memory_preview(&self, text: &str) -> Result<Imported, ApiError> {
        let lines = parse(&self.vault.mask(text))?;
        let user_md = self.with_user_md(known_text)?;
        let (added, known) = split_known(lines, &user_md);
        Ok(Imported { added, known })
    }

    /// Imports `text` into the shared `USER.md`: new lines are appended under the `USER.md` lock
    /// with a temp file and a rename, so a merge at the end of an Orbi's turn never sees half a file.
    pub fn memory_import(&self, text: &str) -> Result<Imported, ApiError> {
        let lines = parse(&self.vault.mask(text))?;
        self.with_user_md(|path| {
            let current = known_text(path)?;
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
        // Nor is a day, or an ordinal that counts nothing.
        let facts = [
            "24. Dezember ist sein Geburtstag",
            "3. Oktober 2015: Hochzeitstag",
            "7. Dez. Zahnarzt",
            "24. 12. 1990 geboren",
            "2. Kind heißt Mia",
            "1. FC Köln ist sein Verein",
        ];
        assert_eq!(parse(&facts.join("\n")).unwrap(), facts);
        // A real list loses its numbers, but not the day of a date in it.
        assert_eq!(
            parse("1. Lehrer\n2. Mag Fado\n3. Mai ist Hochzeitstag\n4. Zwei Kinder").unwrap(),
            [
                "Lehrer",
                "Mag Fado",
                "3. Mai ist Hochzeitstag",
                "Zwei Kinder"
            ]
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
    fn imported_facts_never_land_under_a_foreign_heading() {
        let new = ["Trinkt Tee".to_string()];
        let sections = "# A\n\n## Allergien\n- Erdnüsse\n";
        let once = appended(sections, &new);
        assert_eq!(
            once,
            "# A\n\n## Allergien\n- Erdnüsse\n\n## Importiert\n- Trinkt Tee\n"
        );
        // The next import goes into the same section, also when others came behind it.
        assert_eq!(
            appended(&format!("{once}\n## Mag\n- Eis\n"), &["Mag Fado".into()]),
            format!(
                "{}- Mag Fado\n\n## Mag\n- Eis\n",
                "# A\n\n## Allergien\n- Erdnüsse\n\n## Importiert\n- Trinkt Tee\n"
            )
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
        let day = "24. Dezember ist sein Geburtstag\n2. Kind heißt Mia";
        assert_eq!(app.memory_import(day).unwrap().added.len(), 2);
        assert_eq!(app.memory_import(day).unwrap().known.len(), 2);
        let shared = std::fs::read_to_string(app.cfg.data_dir.join("USER.md")).unwrap();
        assert!(shared.contains("- Lehrer in Berlin\n") && shared.contains("- Mag Fado\n"));
        assert!(!shared.contains(".tmp"));
        assert_eq!(shared.matches("Lehrer in Berlin").count(), 1);
    }

    #[test]
    fn a_user_md_that_cannot_be_read_is_never_overwritten() {
        let app = crate::runner::test_app();
        let file = app.cfg.data_dir.join("USER.md");
        let latin1 = b"# Anna\n- wohnt in K\xf6ln\n";
        std::fs::write(&file, latin1).unwrap();
        for done in [app.memory_import("- Mag Fado"), app.memory_preview("- x y")] {
            let error = done.unwrap_err();
            assert!(error.error.contains("nichts geändert"));
        }
        assert_eq!(std::fs::read(&file).unwrap(), latin1);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(app.memory_import("- Mag Fado").unwrap().added.len(), 1);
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
