//! Parsing of step specs (`"Title @Orbi #kind"`) and the answer contract of a delegation that is
//! tied to a step. Pure: no database, no clock except what the caller passes in.

use super::{ContractStatus, NewStep, Owner, Proof, ProofKind, Step, contract, text};

/// Longest part of an answer taken over into a note or a reason, in characters.
const REPLY_CHARS: usize = 300;

/// Why a step spec was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    /// No title left.
    Empty,
    /// The `@name` at the end matches no known Orbi.
    UnknownOrbi(String),
    /// The `#kind` is not one a step may require from botctl.
    KindNotAllowed(String),
    /// Two owners or two kinds.
    Twice,
}

/// The kinds a step spec may name. `user_confirmed` is only for the server.
fn kind_from_word(word: &str) -> Option<ProofKind> {
    match word.to_lowercase().as_str() {
        "file" => Some(ProofKind::File),
        "url" => Some(ProofKind::Url),
        "text" => Some(ProofKind::Text),
        "command" => Some(ProofKind::Command),
        "screenshot" => Some(ProofKind::Screenshot),
        "delegation" => Some(ProofKind::Delegation),
        _ => None,
    }
}

/// The word after a `#`, if the token looks like a kind (`#file`, not `#12`).
fn kind_word(token: &str) -> Option<&str> {
    let word = token.strip_prefix('#')?;
    (!word.is_empty() && word.chars().all(|c| c.is_alphabetic() || c == '_')).then_some(word)
}

/// Removes a `#kind` token from the end of `tokens`.
fn take_kind(tokens: &mut Vec<&str>) -> Result<Option<ProofKind>, SpecError> {
    let Some(word) = tokens.last().copied().and_then(kind_word) else {
        return Ok(None);
    };
    let kind = kind_from_word(word).ok_or_else(|| SpecError::KindNotAllowed(word.to_string()))?;
    tokens.pop();
    Ok(Some(kind))
}

/// Looks an owner up: `du`, `user` and `nutzer` mean the user; otherwise an id or a name,
/// without regard to case.
fn find_owner(name: &str, bots: &[(String, String)]) -> Result<Owner, SpecError> {
    let lower = name.to_lowercase();
    if matches!(lower.as_str(), "du" | "user" | "nutzer") {
        return Ok(Owner::User);
    }
    let same = |text: &str| text.trim().to_lowercase() == lower;
    bots.iter()
        .find(|(id, _)| same(id))
        .or_else(|| bots.iter().find(|(_, bot)| same(bot)))
        .map(|(id, _)| Owner::Orbi(id.clone()))
        .ok_or_else(|| SpecError::UnknownOrbi(name.to_string()))
}

/// Parses `"<Title>[ @Orbi][ #kind]"`. `bots` holds `(id, name)` pairs.
///
/// An owner counts only as an `@` at the start of a word near the end; the rest after it is the
/// whole name (it may hold blanks). `a@example.com` stays in the title. The kind may stand before or
/// after the owner.
pub fn parse_step(raw: &str, bots: &[(String, String)]) -> Result<NewStep, SpecError> {
    let mut tokens: Vec<&str> = raw.split_whitespace().collect();
    let mut kind = take_kind(&mut tokens)?;
    let marks: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.len() > 1 && token.starts_with('@'))
        .map(|(at, _)| at)
        .collect();
    if marks.len() > 1 {
        return Err(SpecError::Twice);
    }
    let mut owner = None;
    if let Some(&at) = marks.first() {
        let mut name = tokens.split_off(at);
        name[0] = &name[0][1..];
        owner = Some(find_owner(&name.join(" "), bots)?);
        if let Some(before) = take_kind(&mut tokens)? {
            if kind.is_some() {
                return Err(SpecError::Twice);
            }
            kind = Some(before);
        }
    }
    if tokens.is_empty() {
        return Err(SpecError::Empty);
    }
    Ok(NewStep {
        title: tokens.join(" "),
        owner,
        proof_kind: kind,
    })
}

/// Builds the proof of a `botctl step done` flag. Refuses `delegation`, `user_confirmed` and an
/// empty value: only the server sets those.
pub fn proof_from_flag(kind: ProofKind, value: &str, now: i64) -> Result<Proof, &'static str> {
    if matches!(kind, ProofKind::Delegation | ProofKind::UserConfirmed) {
        return Err("Diese Art Beleg setzt nur der Server.");
    }
    let value = value.trim();
    if value.is_empty() {
        return Err("Der Beleg braucht einen Wert.");
    }
    Ok(Proof {
        kind,
        value: value.to_string(),
        status: None,
        at: now,
    })
}

/// How a delegation tied to a step ended.
#[derive(Debug, Clone, Copy)]
pub struct DelegationEnd<'a> {
    pub id: i64,
    /// `answered`, `failed`, `cancelled` or `expired`.
    pub status: &'a str,
    pub reply: &'a str,
    pub to_name: &'a str,
    /// Other open delegations tied to the same step.
    pub open_siblings: usize,
    pub now: i64,
}

/// What the end of a delegation does to its step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepEffect {
    /// Finish the step with this proof.
    Finish(Proof),
    /// Block the step with this reason.
    Block(String),
    /// Leave the step as it is and only write this note.
    Note(String),
}

/// At most `max` characters, cut with "…", on one line.
fn short(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        return one_line;
    }
    let kept: String = one_line.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// Decides the effect of a delegation end on its step (the answer contract, E5). The caller
/// starts a failed step before it applies `Finish`, and turns a refused move into a note.
pub fn answer_effect(step: &Step, end: &DelegationEnd<'_>) -> StepEffect {
    let to = end.to_name;
    let id = end.id;
    let reply = end.reply.trim();
    if end.status != "answered" {
        let what = match end.status {
            "cancelled" => "abgebrochen",
            "expired" => "abgelaufen",
            _ => "fehlgeschlagen",
        };
        let why = if reply.is_empty() {
            String::new()
        } else {
            format!(": {}", short(reply, REPLY_CHARS))
        };
        return StepEffect::Block(format!("Übergabe #{id} an {to} ist {what}{why}"));
    }
    if reply.is_empty() {
        return StepEffect::Block(format!("{to} hat Übergabe #{id} ohne Ergebnis beendet."));
    }
    let parsed = contract::parse(reply);
    let result = || {
        parsed
            .result
            .as_deref()
            .map_or_else(|| short(reply, REPLY_CHARS), |r| short(r, REPLY_CHARS))
    };
    match parsed.status {
        ContractStatus::Blocked => {
            let why = parsed
                .unblock
                .as_deref()
                .or(parsed.result.as_deref())
                .map_or_else(
                    || format!("{to} meldet Übergabe #{id} als blockiert."),
                    |why| short(why, REPLY_CHARS),
                );
            StepEffect::Block(why)
        }
        ContractStatus::Done if parsed.explicit => {
            if end.open_siblings > 0 {
                return StepEffect::Note(format!(
                    "{to} meldet Übergabe #{id} als fertig, aber für diesen Schritt laufen noch andere Übergaben: {}",
                    result()
                ));
            }
            match step.proof_kind {
                None | Some(ProofKind::Delegation) => StepEffect::Finish(Proof {
                    kind: ProofKind::Delegation,
                    value: id.to_string(),
                    status: Some(ContractStatus::Done),
                    at: end.now,
                }),
                Some(kind) => StepEffect::Note(format!(
                    "{to} meldet Übergabe #{id} als fertig, der Schritt braucht noch einen Beleg ({}): {}",
                    text::kind_de(kind),
                    result()
                )),
            }
        }
        // Partial, or no status line at all.
        _ => StepEffect::Note(format!(
            "{to} meldet Übergabe #{id} nur teilweise erledigt: {}",
            result()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::StepStatus;

    fn bots() -> Vec<(String, String)> {
        vec![
            ("ava".into(), "Ava".into()),
            ("bea".into(), "Bea Müller".into()),
            ("cy".into(), "Cy".into()),
        ]
    }

    fn parse(raw: &str) -> Result<NewStep, SpecError> {
        parse_step(raw, &bots())
    }

    #[test]
    fn a_plain_title_has_no_owner_and_no_kind() {
        let step = parse("  Daten   sammeln ").unwrap();
        assert_eq!(step.title, "Daten sammeln");
        assert_eq!((step.owner, step.proof_kind), (None, None));
        assert_eq!(parse("   "), Err(SpecError::Empty));
        assert_eq!(parse(""), Err(SpecError::Empty));
        assert_eq!(parse("@Ava"), Err(SpecError::Empty));
        assert_eq!(parse("#file"), Err(SpecError::Empty));
    }

    #[test]
    fn the_owner_is_found_by_id_or_name_in_any_case() {
        let step = parse("Teil schreiben @AVA").unwrap();
        assert_eq!(step.owner, Some(Owner::Orbi("ava".into())));
        let step = parse("Teil schreiben @cy").unwrap();
        assert_eq!(step.owner, Some(Owner::Orbi("cy".into())));
        assert_eq!(step.title, "Teil schreiben");
    }

    #[test]
    fn an_owner_name_may_hold_blanks() {
        let step = parse("Zusammenfassen @bea müller").unwrap();
        assert_eq!(step.owner, Some(Owner::Orbi("bea".into())));
        assert_eq!(step.title, "Zusammenfassen");
        assert_eq!(
            parse("Zusammenfassen @Müller"),
            Err(SpecError::UnknownOrbi("Müller".into()))
        );
    }

    #[test]
    fn du_user_and_nutzer_mean_the_user() {
        for word in ["@du", "@User", "@NUTZER"] {
            let step = parse(&format!("Freigeben {word}")).unwrap();
            assert_eq!(step.owner, Some(Owner::User), "{word}");
        }
    }

    #[test]
    fn an_unknown_owner_is_refused() {
        assert_eq!(
            parse("Teil @Zoe"),
            Err(SpecError::UnknownOrbi("Zoe".into()))
        );
    }

    #[test]
    fn an_email_address_stays_in_the_title() {
        let step = parse("Mail an a@example.com schicken").unwrap();
        assert_eq!(step.title, "Mail an a@example.com schicken");
        assert_eq!(step.owner, None);
        let step = parse("Mail an a@example.com @ava").unwrap();
        assert_eq!(step.title, "Mail an a@example.com");
        assert_eq!(step.owner, Some(Owner::Orbi("ava".into())));
    }

    #[test]
    fn a_second_at_sign_is_refused() {
        assert_eq!(parse("Teil @ava @cy"), Err(SpecError::Twice));
        assert_eq!(parse("@ava Teil @cy"), Err(SpecError::Twice));
    }

    #[test]
    fn the_kind_may_stand_before_or_after_the_owner() {
        let after = parse("Bericht @ava #file").unwrap();
        let before = parse("Bericht #file @ava").unwrap();
        assert_eq!(after, before);
        assert_eq!(after.title, "Bericht");
        assert_eq!(after.owner, Some(Owner::Orbi("ava".into())));
        assert_eq!(after.proof_kind, Some(ProofKind::File));
        let only = parse("Bericht #URL").unwrap();
        assert_eq!(only.proof_kind, Some(ProofKind::Url));
        assert_eq!(only.owner, None);
    }

    #[test]
    fn two_kinds_are_refused() {
        assert_eq!(parse("Bericht #file @ava #text"), Err(SpecError::Twice));
    }

    #[test]
    fn user_confirmed_and_unknown_kinds_are_refused() {
        assert_eq!(
            parse("Bericht #user_confirmed"),
            Err(SpecError::KindNotAllowed("user_confirmed".into()))
        );
        assert_eq!(
            parse("Bericht @ava #nope"),
            Err(SpecError::KindNotAllowed("nope".into()))
        );
        assert_eq!(
            parse("Bericht #user_confirmed @ava"),
            Err(SpecError::KindNotAllowed("user_confirmed".into()))
        );
    }

    #[test]
    fn every_allowed_kind_parses() {
        for (word, kind) in [
            ("file", ProofKind::File),
            ("url", ProofKind::Url),
            ("text", ProofKind::Text),
            ("command", ProofKind::Command),
            ("screenshot", ProofKind::Screenshot),
            ("delegation", ProofKind::Delegation),
        ] {
            let step = parse(&format!("Schritt #{word}")).unwrap();
            assert_eq!(step.proof_kind, Some(kind), "{word}");
        }
    }

    #[test]
    fn a_number_sign_with_a_number_is_part_of_the_title() {
        let step = parse("Fehler #12 beheben").unwrap();
        assert_eq!(step.title, "Fehler #12 beheben");
        let step = parse("Fehler beheben #12").unwrap();
        assert_eq!(step.title, "Fehler beheben #12");
        assert_eq!(step.proof_kind, None);
    }

    #[test]
    fn proof_flags_for_every_kind() {
        for kind in [
            ProofKind::File,
            ProofKind::Url,
            ProofKind::Text,
            ProofKind::Screenshot,
            ProofKind::Command,
        ] {
            let proof = proof_from_flag(kind, "  wert ", 5).unwrap();
            assert_eq!(proof.kind, kind);
            assert_eq!(proof.value, "wert");
            assert_eq!((proof.status, proof.at), (None, 5));
        }
        for kind in [ProofKind::Delegation, ProofKind::UserConfirmed] {
            assert_eq!(
                proof_from_flag(kind, "x", 1),
                Err("Diese Art Beleg setzt nur der Server.")
            );
        }
        assert_eq!(
            proof_from_flag(ProofKind::Text, "  ", 1),
            Err("Der Beleg braucht einen Wert.")
        );
    }

    fn step(kind: Option<ProofKind>, status: StepStatus) -> Step {
        Step {
            id: 1,
            mission_id: 1,
            position: 1,
            title: "Teil".into(),
            owner: None,
            status,
            proof_kind: kind,
            proof: None,
            note: None,
            attempts: 0,
            revised_out: None,
            started_at: None,
            finished_at: None,
            updated_at: 0,
        }
    }

    fn end<'a>(status: &'a str, reply: &'a str, open_siblings: usize) -> DelegationEnd<'a> {
        DelegationEnd {
            id: 7,
            status,
            reply,
            to_name: "Bea",
            open_siblings,
            now: 99,
        }
    }

    fn effect(kind: Option<ProofKind>, status: &str, reply: &str, siblings: usize) -> StepEffect {
        answer_effect(
            &step(kind, StepStatus::Running),
            &end(status, reply, siblings),
        )
    }

    #[test]
    fn an_empty_answer_blocks_the_step() {
        assert_eq!(
            effect(None, "answered", "  \n", 0),
            StepEffect::Block("Bea hat Übergabe #7 ohne Ergebnis beendet.".into())
        );
    }

    #[test]
    fn a_done_answer_finishes_a_step_without_a_kind() {
        let reply = "Alles gemacht.\nStatus: fertig\nErgebnis: Bericht ist da";
        let expected = StepEffect::Finish(Proof {
            kind: ProofKind::Delegation,
            value: "7".into(),
            status: Some(ContractStatus::Done),
            at: 99,
        });
        assert_eq!(effect(None, "answered", reply, 0), expected);
        assert_eq!(
            effect(Some(ProofKind::Delegation), "answered", reply, 0),
            expected
        );
    }

    #[test]
    fn a_done_answer_with_siblings_only_writes_a_note() {
        let reply = "Status: fertig\nErgebnis: Teil A";
        match effect(None, "answered", reply, 2) {
            StepEffect::Note(note) => {
                assert!(note.contains("noch andere Übergaben"), "{note}");
                assert!(note.contains("Teil A"), "{note}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_done_answer_for_another_proof_kind_asks_for_the_proof() {
        let reply = "Status: fertig\nErgebnis: ok";
        match effect(Some(ProofKind::File), "answered", reply, 0) {
            StepEffect::Note(note) => assert!(note.contains("braucht noch einen Beleg (Datei)")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_partial_answer_or_one_without_a_status_line_is_a_note() {
        for reply in [
            "Status: teilweise\nErgebnis: die Hälfte",
            "Ich habe angefangen, bin aber nicht fertig.",
        ] {
            match effect(None, "answered", reply, 0) {
                StepEffect::Note(note) => assert!(note.contains("teilweise"), "{note}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_done_word_without_an_explicit_status_does_not_finish() {
        match effect(None, "answered", "Das ist fertig und erledigt.", 0) {
            StepEffect::Note(note) => assert!(note.contains("teilweise")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_blocked_answer_blocks_with_what_is_missing() {
        let reply = "Status: blockiert\nErgebnis: nichts getan\nWas fehlt: Zugang zum Postfach";
        assert_eq!(
            effect(None, "answered", reply, 0),
            StepEffect::Block("Zugang zum Postfach".into())
        );
        let reply = "Status: blockiert\nErgebnis: Server nicht erreichbar";
        assert_eq!(
            effect(None, "answered", reply, 0),
            StepEffect::Block("Server nicht erreichbar".into())
        );
        match effect(None, "answered", "Status: blockiert", 0) {
            StepEffect::Block(why) => assert!(why.contains("blockiert")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_blocked_answer_blocks_even_with_siblings() {
        let reply = "Status: blockiert\nWas fehlt: Passwort";
        assert_eq!(
            effect(None, "answered", reply, 3),
            StepEffect::Block("Passwort".into())
        );
    }

    #[test]
    fn failed_cancelled_and_expired_block_with_a_reason() {
        assert_eq!(
            effect(None, "failed", "Zeitlimit erreicht.", 0),
            StepEffect::Block("Übergabe #7 an Bea ist fehlgeschlagen: Zeitlimit erreicht.".into())
        );
        assert_eq!(
            effect(None, "cancelled", "", 0),
            StepEffect::Block("Übergabe #7 an Bea ist abgebrochen".into())
        );
        assert_eq!(
            effect(
                None,
                "expired",
                "Darauf hat niemand rechtzeitig geantwortet.",
                0
            ),
            StepEffect::Block(
                "Übergabe #7 an Bea ist abgelaufen: Darauf hat niemand rechtzeitig geantwortet."
                    .into()
            )
        );
    }

    #[test]
    fn a_failed_step_gets_the_same_effect_as_a_running_one() {
        let reply = "Status: fertig\nErgebnis: jetzt klappt es";
        let failed = answer_effect(&step(None, StepStatus::Failed), &end("answered", reply, 0));
        assert!(matches!(failed, StepEffect::Finish(_)));
    }

    #[test]
    fn long_replies_are_cut() {
        let reply = format!("Status: blockiert\nWas fehlt: {}", "x".repeat(1000));
        match effect(None, "answered", &reply, 0) {
            StepEffect::Block(why) => assert!(why.chars().count() <= REPLY_CHARS),
            other => panic!("{other:?}"),
        }
    }
}
