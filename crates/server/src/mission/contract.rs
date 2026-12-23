//! Answer contract: parses the "Status / Result / Evidence / Unblock" block of a reply.
//!
//! An Orbi that finished a delegated piece of work ends its reply with lines such as
//! `Status: done`, `Result: ...`, `Evidence: ...` and `Unblock: ...` (German labels work too).
//! Only labels at the start of a line count, and lines inside a code block never do.

use super::ContractStatus;

/// What a reply says about how the work went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub status: ContractStatus,
    /// False when the reply had no status line at all; the status is then a `Partial` guess.
    pub explicit: bool,
    pub result: Option<String>,
    /// One entry per line or bullet point.
    pub evidence: Vec<String>,
    /// What is missing to go on; mostly set together with `Blocked`.
    pub unblock: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Label {
    Status,
    Result,
    Evidence,
    Unblock,
}

impl Label {
    fn from_word(word: &str) -> Option<Self> {
        match word {
            "status" => Some(Self::Status),
            "result" | "ergebnis" => Some(Self::Result),
            "evidence" | "belege" | "beweis" | "nachweis" => Some(Self::Evidence),
            "unblock" | "was fehlt" | "braucht" => Some(Self::Unblock),
            _ => None,
        }
    }
}

fn status_from_word(word: &str) -> ContractStatus {
    match word {
        "done" | "fertig" | "erledigt" => ContractStatus::Done,
        "blocked" | "blockiert" => ContractStatus::Blocked,
        _ => ContractStatus::Partial,
    }
}

/// The status of a `Status:` value. A value that is a list of options (`|`) or names more than
/// one status word, such as a copied template `done | partial | blocked`, is no answer: `Partial`.
fn status_from_value(value: &str) -> ContractStatus {
    let words = value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| is_status_word(&w.to_lowercase()))
        .count();
    if value.contains('|') || words > 1 {
        return ContractStatus::Partial;
    }
    status_from_word(&status_word(value))
}

/// True for the words that really name a status.
fn is_status_word(word: &str) -> bool {
    matches!(
        word,
        "done" | "fertig" | "erledigt" | "blocked" | "blockiert" | "partial" | "teilweise"
    )
}

/// Removes one list marker (`- `, `* `, `• `) from the start of a line.
fn strip_bullet(line: &str) -> &str {
    for marker in ["- ", "* ", "• "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    line
}

/// Recognises `Label: value`, `**Label:** value` and `**Label**: value`.
/// Returns the label and the text after the colon.
fn match_label(line: &str) -> Option<(Label, &str)> {
    let line = strip_bullet(line.trim_start());
    let (head, rest) = line.split_once(':')?;
    let word = head
        .trim_matches(|c: char| c == '*' || c == '_' || c.is_whitespace())
        .to_lowercase();
    let label = Label::from_word(&word)?;
    // `**Label:** value`: the colon sits inside the bold span, so its closing marker follows.
    let rest = [("**", head), ("__", head)]
        .into_iter()
        .find_map(|(marker, head)| {
            (head.matches(marker).count() % 2 == 1)
                .then(|| rest.trim_start().strip_prefix(marker))
                .flatten()
        })
        .unwrap_or(rest);
    Some((label, rest.trim()))
}

/// The first word of a status value, without markup and punctuation: `**Done.**` becomes `done`.
fn status_word(value: &str) -> String {
    value
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .take_while(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

fn bullet_text(line: &str) -> &str {
    let line = strip_bullet(line.trim());
    // Numbered lists: `1. `, `2) `.
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))
    {
        return rest.trim();
    }
    line.trim()
}

fn join_lines(lines: &[&str]) -> Option<String> {
    let text = lines.join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Reads the contract from the end of a reply. The last status line wins; without one the
/// result is `Partial` with `explicit == false`.
pub fn parse(text: &str) -> Contract {
    let mut status = None;
    let mut result: Vec<&str> = Vec::new();
    let mut evidence: Vec<String> = Vec::new();
    let mut unblock: Vec<&str> = Vec::new();

    let mut current: Option<Label> = None;
    let mut in_code = false;

    for line in text.lines() {
        let is_fence = line.trim_start().starts_with("```");
        if is_fence {
            in_code = !in_code;
        }
        let labelled = if in_code || is_fence {
            None
        } else {
            match_label(line)
        };
        // Inside an evidence or result section, `Status: 200 OK` is content, not a new label.
        let labelled = match (labelled, current) {
            (Some((Label::Status, rest)), Some(Label::Evidence | Label::Result))
                if !is_status_word(&status_word(rest)) =>
            {
                None
            }
            (other, _) => other,
        };

        let content = match labelled {
            Some((label, rest)) => {
                current = Some(label);
                match label {
                    Label::Status => status = Some(status_from_value(rest)),
                    // A repeated label replaces the earlier section; evidence collects.
                    Label::Result => result.clear(),
                    Label::Unblock => unblock.clear(),
                    Label::Evidence => {}
                }
                rest
            }
            None => line,
        };

        match current {
            Some(Label::Result) => result.push(content),
            Some(Label::Unblock) => unblock.push(content),
            Some(Label::Evidence) if !is_fence => {
                let item = if labelled.is_some() {
                    content.trim()
                } else {
                    bullet_text(content)
                };
                if !item.is_empty() {
                    evidence.push(item.to_string());
                }
            }
            _ => {}
        }
    }

    Contract {
        explicit: status.is_some(),
        status: status.unwrap_or(ContractStatus::Partial),
        result: join_lines(&result),
        evidence,
        unblock: join_lines(&unblock),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_block() {
        let c = parse(
            "Done with the work.\n\nStatus: done\nResult: Report written\nEvidence: /tmp/report.md\n",
        );
        assert_eq!(c.status, ContractStatus::Done);
        assert!(c.explicit);
        assert_eq!(c.result.as_deref(), Some("Report written"));
        assert_eq!(c.evidence, ["/tmp/report.md"]);
        assert_eq!(c.unblock, None);
    }

    #[test]
    fn german_block() {
        let c = parse(
            "Status: fertig\nErgebnis: Bericht liegt vor\nBelege: Datei /tmp/b.md\nWas fehlt: nichts",
        );
        assert_eq!(c.status, ContractStatus::Done);
        assert_eq!(c.result.as_deref(), Some("Bericht liegt vor"));
        assert_eq!(c.evidence, ["Datei /tmp/b.md"]);
        assert_eq!(c.unblock.as_deref(), Some("nichts"));
        for word in ["erledigt", "teilweise", "blockiert"] {
            let status = parse(&format!("Status: {word}")).status;
            let expected = match word {
                "erledigt" => ContractStatus::Done,
                "teilweise" => ContractStatus::Partial,
                _ => ContractStatus::Blocked,
            };
            assert_eq!(status, expected, "{word}");
        }
    }

    #[test]
    fn all_label_aliases() {
        assert_eq!(parse("Result: a").result.as_deref(), Some("a"));
        for label in ["Evidence", "Belege", "Beweis", "Nachweis"] {
            assert_eq!(parse(&format!("{label}: x")).evidence, ["x"], "{label}");
        }
        for label in ["Unblock", "Was fehlt", "Braucht"] {
            assert_eq!(
                parse(&format!("{label}: Login")).unblock.as_deref(),
                Some("Login"),
                "{label}"
            );
        }
    }

    #[test]
    fn markdown_variants() {
        for text in [
            "**Status:** done",
            "**Status**: done",
            "- Status: done",
            "* Status: done",
            "- **Status:** done",
            "  STATUS: DONE",
            "status: done.",
            "Status: **Done**.",
            "__Status:__ done",
        ] {
            let c = parse(text);
            assert_eq!(c.status, ContractStatus::Done, "{text:?}");
            assert!(c.explicit, "{text:?}");
        }
        let c = parse("**Result:** all **good**");
        assert_eq!(c.result.as_deref(), Some("all **good**"));
    }

    #[test]
    fn no_status_line_is_implicit_partial() {
        let c = parse("I did a few things.\nResult: something");
        assert_eq!(c.status, ContractStatus::Partial);
        assert!(!c.explicit);
        assert_eq!(c.result.as_deref(), Some("something"));
    }

    #[test]
    fn unknown_status_value_is_partial_but_explicit() {
        for text in ["Status: maybe", "Status:", "Status: -", "Status: ???"] {
            let c = parse(text);
            assert_eq!(c.status, ContractStatus::Partial, "{text:?}");
            assert!(c.explicit, "{text:?}");
        }
    }

    #[test]
    fn a_template_with_several_status_words_is_partial() {
        for text in [
            "Status: fertig | teilweise | blockiert",
            "Status: done | partial | blocked",
            "Status: done|blocked",
            "Status: done / blocked",
            "Status: done or blocked",
            "Status: done |",
        ] {
            let c = parse(text);
            assert_eq!(c.status, ContractStatus::Partial, "{text:?}");
            assert!(c.explicit, "{text:?}");
        }
        assert_eq!(parse("Status: done, thanks").status, ContractStatus::Done);
    }

    #[test]
    fn last_status_line_wins() {
        let c = parse("Status: blocked\nSome text\nStatus: done");
        assert_eq!(c.status, ContractStatus::Done);
        let c = parse("Status: done\nStatus: partial");
        assert_eq!(c.status, ContractStatus::Partial);
    }

    #[test]
    fn multi_line_result_runs_to_the_next_label() {
        let c =
            parse("Status: done\nResult: first line\nsecond line\n\nthird line\nEvidence: proof");
        assert_eq!(
            c.result.as_deref(),
            Some("first line\nsecond line\n\nthird line")
        );
        assert_eq!(c.evidence, ["proof"]);
    }

    #[test]
    fn result_may_start_on_the_next_line() {
        let c = parse("Result:\nthe answer\nStatus: done");
        assert_eq!(c.result.as_deref(), Some("the answer"));
    }

    #[test]
    fn evidence_is_split_per_line_and_bullet() {
        let c = parse(
            "Status: done\nEvidence:\n- /tmp/a.md\n* https://example.com\n1. screenshot taken\n\n- last one\nUnblock: -",
        );
        assert_eq!(
            c.evidence,
            [
                "/tmp/a.md",
                "https://example.com",
                "screenshot taken",
                "last one"
            ]
        );
        let c = parse("Belege: erster\nzweiter");
        assert_eq!(c.evidence, ["erster", "zweiter"]);
    }

    #[test]
    fn blocked_with_and_without_unblock() {
        let c = parse("Status: blocked\nUnblock: I need the login\nfor the shop");
        assert_eq!(c.status, ContractStatus::Blocked);
        assert_eq!(c.unblock.as_deref(), Some("I need the login\nfor the shop"));
        let c = parse("Status: blockiert\nErgebnis: nichts");
        assert_eq!(c.status, ContractStatus::Blocked);
        assert_eq!(c.unblock, None);
    }

    #[test]
    fn empty_text_is_implicit_partial() {
        for text in ["", "   \n\n", "just prose"] {
            assert_eq!(
                parse(text),
                Contract {
                    status: ContractStatus::Partial,
                    explicit: false,
                    result: None,
                    evidence: Vec::new(),
                    unblock: None,
                },
                "{text:?}"
            );
        }
    }

    #[test]
    fn labels_in_running_text_do_not_count() {
        let c = parse("I think Status: done is right here.\nand the Result: is great");
        assert!(!c.explicit);
        assert_eq!(c.result, None);
        assert_eq!(
            parse("He said status: done").status,
            ContractStatus::Partial
        );
    }

    #[test]
    fn labels_inside_code_blocks_do_not_count() {
        let text = "Status: partial\n```\nStatus: done\nResult: fake\n```\nResult: real";
        let c = parse(text);
        assert_eq!(c.status, ContractStatus::Partial);
        assert_eq!(c.result.as_deref(), Some("real"));
        // The code stays part of the section it sits in, the fence marker line of evidence does not.
        let c = parse("Evidence:\n```\nStatus: done\n```");
        assert!(!c.explicit);
        assert_eq!(c.evidence, ["Status: done"]);
    }

    #[test]
    fn status_text_inside_evidence_is_content() {
        let c = parse("Status: done\nEvidence:\n- Status: 200 OK\n- /tmp/a.md\n");
        assert_eq!(c.status, ContractStatus::Done);
        assert_eq!(c.evidence, ["Status: 200 OK", "/tmp/a.md"]);
        let c = parse("Status: done\nResult: fine\nStatus: 200 OK\n");
        assert_eq!(c.status, ContractStatus::Done);
        assert_eq!(c.result.as_deref(), Some("fine\nStatus: 200 OK"));
    }

    #[test]
    fn a_known_status_word_inside_evidence_is_still_a_label() {
        let c = parse("Status: partial\nEvidence: a\nStatus: done\n");
        assert_eq!(c.status, ContractStatus::Done);
        assert_eq!(c.evidence, ["a"]);
    }
}
