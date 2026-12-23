//! The screen of `claude setup-token`, the Claude sign-in straight on a Mac (ADR 38). The program prints
//! the token of the account once, for the user to copy. It draws only the characters that change and jumps
//! over those that already stand there, so its raw output can miss parts of the token: this follows the
//! cursor like a terminal and reads the finished screen. `shown` never holds the token.

/// Rows of the terminal (`Computer::interactive`): an absolute position counts from the first visible one.
const ROWS: usize = 50;
/// Far more than one sign-in draws; the oldest rows go first.
const KEPT_ROWS: usize = 500;
/// A jump further right than the terminal is wide is no text.
const COLUMNS: usize = 4000;
const TOKEN: &str = "sk-ant-";

#[derive(Default)]
pub struct Screen {
    rows: Vec<Vec<char>>,
    row: usize,
    column: usize,
    saved: (usize, usize),
}

impl Screen {
    /// Draws a piece of output that ends on a whole character and outside an escape sequence.
    pub fn draw(&mut self, text: &str) {
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\u{1b}' => match chars.next() {
                    Some('[') => {
                        let mut arguments = String::new();
                        for next in chars.by_ref() {
                            if ('@'..='~').contains(&next) {
                                self.control(&arguments, next);
                                break;
                            }
                            arguments.push(next);
                        }
                    }
                    // A title or a link: up to BEL or ESC \.
                    Some(']') => {
                        while let Some(next) = chars.next() {
                            if next == '\u{7}' || (next == '\u{1b}' && chars.next().is_some()) {
                                break;
                            }
                        }
                    }
                    Some('(' | ')') => {
                        chars.next();
                    }
                    Some('7') => self.saved = (self.row, self.column),
                    Some('8') => (self.row, self.column) = self.saved,
                    _ => {}
                },
                '\r' => self.column = 0,
                '\n' => self.row += 1,
                '\u{8}' => self.column = self.column.saturating_sub(1),
                ch if ch.is_control() => {}
                ch => {
                    let column = self.column;
                    let row = self.current();
                    if row.len() <= column {
                        row.resize(column + 1, ' ');
                    }
                    row[column] = ch;
                    self.column = (column + 1).min(COLUMNS);
                }
            }
        }
    }

    fn control(&mut self, arguments: &str, command: char) {
        // Private sequences (`?25h`, `>0q`) switch modes and draw nothing.
        if arguments.starts_with(['?', '>', '<', '=']) {
            return;
        }
        let mut numbers = arguments.split(';').map(|n| n.parse::<usize>().ok());
        let first = numbers.next().flatten();
        let count = first.unwrap_or(1).clamp(1, COLUMNS);
        let top = self.rows.len().saturating_sub(ROWS);
        match command {
            'A' => self.row = self.row.saturating_sub(count).max(top),
            'B' => self.row += count.min(ROWS),
            'C' => self.column = (self.column + count).min(COLUMNS),
            'D' => self.column = self.column.saturating_sub(count),
            'G' => self.column = count - 1,
            'H' | 'f' => {
                self.row = top + count.min(ROWS) - 1;
                self.column = numbers.next().flatten().unwrap_or(1).clamp(1, COLUMNS) - 1;
            }
            'K' => {
                let column = self.column;
                let row = self.current();
                match first.unwrap_or(0) {
                    0 => row.truncate(column),
                    1 => row.iter_mut().take(column + 1).for_each(|c| *c = ' '),
                    _ => row.clear(),
                }
            }
            'J' => match first.unwrap_or(0) {
                0 => {
                    let column = self.column;
                    self.current().truncate(column);
                    self.rows.truncate(self.row + 1);
                }
                1 => {}
                _ => self.rows.iter_mut().skip(top).for_each(Vec::clear),
            },
            _ => {}
        }
    }

    fn current(&mut self) -> &mut Vec<char> {
        if self.rows.len() <= self.row {
            self.rows.resize(self.row + 1, Vec::new());
        }
        let extra = self.rows.len().saturating_sub(KEPT_ROWS);
        if extra > 0 {
            self.rows.drain(..extra);
            self.row = self.row.saturating_sub(extra);
            self.saved.0 = self.saved.0.saturating_sub(extra);
        }
        &mut self.rows[self.row]
    }

    fn lines(&self) -> impl Iterator<Item = String> + '_ {
        self.rows
            .iter()
            .map(|row| row.iter().collect::<String>().trim_end().to_string())
    }

    /// What the user may see: everything before the token.
    pub fn shown(&self) -> String {
        let mut text = self.lines().collect::<Vec<_>>().join("\n");
        if let Some(at) = text.find(TOKEN) {
            text.truncate(at);
        }
        text
    }

    /// The text of the rows that are drawn to their end: the cursor has left them.
    pub fn settled(&self) -> String {
        let mut text = String::new();
        for (at, line) in self.lines().enumerate() {
            if at != self.row {
                text.push_str(&line);
            }
            text.push('\n');
        }
        text
    }

    /// The token of the account once it is complete on the screen. A line break inside it is not part of it.
    pub fn token(&self) -> Option<String> {
        let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let lines: Vec<String> = self.lines().collect();
        let (at, start) = lines
            .iter()
            .enumerate()
            .find_map(|(at, line)| Some((at, line.find("sk-ant-oat")?)))?;
        let first = &lines[at][start..];
        let mut token: String = first.chars().take_while(|c| part(*c)).collect();
        if token.len() == first.len() {
            token.extend(
                lines[at + 1..]
                    .iter()
                    .map(|line| line.trim())
                    .take_while(|line| !line.is_empty() && line.chars().all(part)),
            );
        }
        // 108 characters today. A shorter one was cut off or has a hole.
        (80..=512).contains(&token.len()).then_some(token)
    }
}

/// The login file of Claude Code for a token of `claude setup-token`. Measured with 2.1.352: it answers
/// with this file, `refreshToken: null` keeps it from renewing anything, and without `subscriptionType` it
/// works the same.
pub fn login_file(token: &str, until: i64) -> Vec<u8> {
    serde_json::json!({"claudeAiOauth":{
        "accessToken":token, "refreshToken":null, "expiresAt":until, "scopes":["user:inference"],
    }})
    .to_string()
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> String {
        format!("sk-ant-oat01-{}AA", "Ab3_-xYz9".repeat(10))
    }

    #[test]
    fn jumps_between_words_become_spaces() {
        let mut screen = Screen::default();
        screen.draw("\u{1b}[2GPaste\u{1b}[8Gcode\u{1b}[13Ghere\r\r\n\u{1b}[2G> ");
        assert_eq!(screen.shown(), " Paste code here\n >");
    }

    /// Seen with 2.1.352: "Finishing sign-i", then a jump over the "n" that already stood there.
    #[test]
    fn characters_the_program_did_not_draw_again_are_there() {
        let mut screen = Screen::default();
        screen.draw("\r\u{1b}[1CBrowser didn't open?\u{1b}[23GUse the URL\r\r\n");
        screen.draw(
            "\r\u{1b}[1C\u{1b}[1A\u{1b}[38;5;231m✽\u{1b}[39m Finishing sign-i\u{1b}[21G…\u{1b}[23G\u{1b}[K",
        );
        assert_eq!(screen.shown(), " ✽ Finishing sign-in…");

        let token = token();
        let mut screen = Screen::default();
        let old: String = token
            .chars()
            .map(|c| if c == 'z' { c } else { '#' })
            .collect();
        screen.draw(&format!("{old}\r"));
        let mut skipping = false;
        for (at, c) in token.chars().enumerate() {
            if c == 'z' {
                skipping = true;
                continue;
            }
            if std::mem::take(&mut skipping) {
                screen.draw(&format!("\u{1b}[{}G", at + 1));
            }
            screen.draw(&c.to_string());
        }
        assert_eq!(screen.token(), Some(token));
    }

    #[test]
    fn the_token_is_read_across_line_breaks_and_never_shown() {
        let token = token();
        let (a, b) = token.split_at(60);
        let mut screen = Screen::default();
        screen.draw(&format!(
            "Your OAuth token (valid for 1 year):\r\n\r\n \u{1b}[33m{a}\u{1b}[39m\r\n \u{1b}[33m{b}\u{1b}[39m\r\n\r\nStore this token securely."
        ));
        assert_eq!(screen.token(), Some(token));
        assert_eq!(
            screen.shown().trim_end(),
            "Your OAuth token (valid for 1 year):"
        );
    }

    #[test]
    fn a_token_that_is_not_complete_is_none() {
        let mut screen = Screen::default();
        assert_eq!(screen.token(), None);
        screen.draw("sk-ant-oat01-abc");
        assert_eq!(screen.token(), None);
        // A hole ends it, too.
        screen.draw(&format!("\u{1b}[40G{}", "x".repeat(90)));
        assert_eq!(screen.token(), None);
    }

    #[test]
    fn a_long_output_keeps_the_last_rows() {
        let mut screen = Screen::default();
        for line in 0..2000 {
            screen.draw(&format!("{line}\r\n"));
        }
        assert!(screen.rows.len() <= KEPT_ROWS);
        screen.draw("\u{1b}[1A\u{1b}[2Klast");
        assert!(screen.shown().ends_with("1998\nlast"));
    }
}
