//! `botctl plan`, `botctl step …`, `botctl finish` and the flags of `botctl ask` (step 6,
//! phase 2). Parsing is pure and tested; the server checks everything again.

use super::{api, delegation};
use serde_json::{Value, json};

const PLAN_USAGE: &str = "Nutzung: plan [\"<Ziel>\"] [--done-when \"<Kriterium>\"] [--step \"<Titel>[ @Orbi][ #art]\"]… [--title \"<Titel>\"] [--revise \"<Grund>\" | --new]. Ohne Angaben zeigt plan den offenen Auftrag.";
const STEP_USAGE: &str = "Nutzung: step add \"<Titel>[ @Orbi][ #art]\" | step start N | step done N [--file PFAD | --url URL | --text TEXT | --command \"BEFEHL → ERGEBNIS\" | --screenshot PFAD] | step fail N \"<Grund>\" | step skip N \"<Grund>\"";
const FINISH_USAGE: &str = "Nutzung: finish [--failed \"<Grund>\" | --cancel \"<Grund>\"]";
const ASK_USAGE: &str = "Nutzung: ask [--new] [--no-wait] [--step N] [--say \"<ein Satz für den Nutzer>\"] \"<Orbi>\" \"<Auftrag>\" | ask --status N";

/// The proof flags of `step done`, in the order the help names them, with their proof kind.
const PROOF_FLAGS: [(&str, &str); 5] = [
    ("--file", "file"),
    ("--url", "url"),
    ("--text", "text"),
    ("--command", "command"),
    ("--screenshot", "screenshot"),
];

#[derive(Debug, PartialEq)]
pub struct PlanArgs {
    goal: Option<String>,
    done_when: Option<String>,
    title: Option<String>,
    steps: Vec<String>,
    revise: Option<String>,
    new: bool,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Start,
    /// The proof as `(kind, value)`.
    Done(Option<(&'static str, String)>),
    Fail(String),
    Skip(String),
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Show,
    Plan(PlanArgs),
    StepAdd(String),
    Step {
        position: i64,
        action: Action,
    },
    Finish {
        outcome: Option<&'static str>,
        reason: Option<String>,
    },
}

#[derive(Debug, PartialEq)]
pub enum AskCommand {
    Status(String),
    Send {
        to: String,
        text: String,
        new: bool,
        /// `--no-wait`: return the delegation number at once, so the next ask starts now.
        no_wait: bool,
        step: Option<i64>,
        say: Option<String>,
    },
}

/// Positionals and `(flag, value)` pairs, in the order they were written.
type Split<'a> = (Vec<&'a str>, Vec<(&'a str, Option<&'a str>)>);

/// Splits `args` into positionals and the known flags. `value_flags` take one value (and may
/// repeat), `switches` none; any other `--flag` is an error. `--` ends the flags.
fn split<'a>(
    args: &'a [String],
    value_flags: &[&str],
    switches: &[&str],
    usage: &str,
) -> Result<Split<'a>, String> {
    let mut positional = Vec::new();
    let mut flags = Vec::new();
    let mut iter = args.iter().map(String::as_str);
    while let Some(arg) = iter.next() {
        if arg == "--" {
            positional.extend(iter.by_ref());
        } else if value_flags.contains(&arg) {
            let value = iter
                .next()
                .ok_or_else(|| format!("{arg} braucht einen Wert. {usage}"))?;
            flags.push((arg, Some(value)));
        } else if switches.contains(&arg) {
            flags.push((arg, None));
        } else if arg.starts_with("--") {
            return Err(format!("Unbekannte Option {arg}. {usage}"));
        } else {
            positional.push(arg);
        }
    }
    Ok((positional, flags))
}

/// The value of the last `name` flag.
fn value<'a>(flags: &[(&str, Option<&'a str>)], name: &str) -> Option<&'a str> {
    flags.iter().rev().find(|f| f.0 == name).and_then(|f| f.1)
}

fn has(flags: &[(&str, Option<&str>)], name: &str) -> bool {
    flags.iter().any(|f| f.0 == name)
}

/// A step number: `2` or `#2`, at least 1.
fn position(text: &str, usage: &str) -> Result<i64, String> {
    text.trim_start_matches('#')
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or_else(|| format!("„{text}“ ist keine Schrittnummer (1, 2, …). {usage}"))
}

/// A text the Orbi must have written: not empty or blank.
fn filled(text: &str, what: &str, usage: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        Err(format!("{what} darf nicht leer sein. {usage}"))
    } else {
        Ok(text.to_string())
    }
}

fn parse_plan(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Show);
    }
    let (pos, flags) = split(
        args,
        &["--done-when", "--step", "--title", "--revise"],
        &["--new"],
        PLAN_USAGE,
    )?;
    if pos.len() > 1 {
        return Err(format!(
            "plan nimmt höchstens ein Ziel, in Anführungszeichen. {PLAN_USAGE}"
        ));
    }
    if has(&flags, "--new") && has(&flags, "--revise") {
        return Err(format!(
            "--new und --revise schließen sich aus. {PLAN_USAGE}"
        ));
    }
    let steps = flags
        .iter()
        .filter(|f| f.0 == "--step")
        .map(|f| filled(f.1.unwrap_or_default(), "Ein Schritt", PLAN_USAGE))
        .collect::<Result<Vec<_>, _>>()?;
    let revise = value(&flags, "--revise")
        .map(|reason| filled(reason, "Der Grund von --revise", PLAN_USAGE))
        .transpose()?;
    Ok(Command::Plan(PlanArgs {
        goal: pos.first().map(|g| g.to_string()),
        done_when: value(&flags, "--done-when").map(String::from),
        title: value(&flags, "--title").map(String::from),
        steps,
        revise,
        new: has(&flags, "--new"),
    }))
}

fn parse_step(args: &[String]) -> Result<Command, String> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("add") => match split(rest, &[], &[], STEP_USAGE)?.0[..] {
            [title] => Ok(Command::StepAdd(filled(title, "Der Titel", STEP_USAGE)?)),
            _ => Err(format!(
                "step add braucht genau einen Titel in Anführungszeichen. {STEP_USAGE}"
            )),
        },
        Some("start") => match split(rest, &[], &[], STEP_USAGE)?.0[..] {
            [n] => Ok(Command::Step {
                position: position(n, STEP_USAGE)?,
                action: Action::Start,
            }),
            _ => Err(format!("step start braucht die Nummer. {STEP_USAGE}")),
        },
        Some("done") => {
            let names: Vec<&str> = PROOF_FLAGS.iter().map(|p| p.0).collect();
            let (pos, flags) = split(rest, &names, &[], STEP_USAGE)?;
            let [n] = pos[..] else {
                return Err(format!(
                    "step done braucht die Nummer und höchstens einen Beleg. {STEP_USAGE}"
                ));
            };
            if flags.len() > 1 {
                return Err(format!(
                    "Gib höchstens einen Beleg an: {}. {STEP_USAGE}",
                    names.join(", ")
                ));
            }
            let proof = match flags.first() {
                None => None,
                Some((flag, Some(text))) => {
                    let kind = PROOF_FLAGS.iter().find(|p| p.0 == *flag).map(|p| p.1);
                    kind.map(|kind| filled(text, "Der Beleg", STEP_USAGE).map(|v| (kind, v)))
                        .transpose()?
                }
                Some(_) => None,
            };
            Ok(Command::Step {
                position: position(n, STEP_USAGE)?,
                action: Action::Done(proof),
            })
        }
        Some(word @ ("fail" | "skip")) => {
            let [n, reason] = split(rest, &[], &[], STEP_USAGE)?.0[..] else {
                return Err(format!(
                    "step {word} braucht die Nummer und einen Grund in Anführungszeichen. {STEP_USAGE}"
                ));
            };
            let reason = filled(reason, "Der Grund", STEP_USAGE)?;
            Ok(Command::Step {
                position: position(n, STEP_USAGE)?,
                action: if word == "fail" {
                    Action::Fail(reason)
                } else {
                    Action::Skip(reason)
                },
            })
        }
        _ => Err(STEP_USAGE.into()),
    }
}

fn parse_finish(args: &[String]) -> Result<Command, String> {
    let (pos, flags) = split(args, &["--failed", "--cancel"], &[], FINISH_USAGE)?;
    if !pos.is_empty() {
        return Err(format!(
            "finish nimmt keinen freien Text; den Grund gibst du mit --failed oder --cancel an. {FINISH_USAGE}"
        ));
    }
    if flags.len() > 1 {
        return Err(format!(
            "--failed und --cancel schließen sich aus. {FINISH_USAGE}"
        ));
    }
    let (outcome, reason) = match flags.first() {
        None => (None, None),
        Some((flag, Some(reason))) => (
            Some(if *flag == "--failed" {
                "failed"
            } else {
                "cancelled"
            }),
            Some(filled(reason, "Der Grund", FINISH_USAGE)?),
        ),
        Some(_) => (None, None),
    };
    Ok(Command::Finish { outcome, reason })
}

/// `args[0]` is `plan`, `step` or `finish`.
fn parse(args: &[String]) -> Result<Command, String> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("plan") => parse_plan(rest),
        Some("step") => parse_step(rest),
        Some("finish") => parse_finish(rest),
        _ => Err(format!("{PLAN_USAGE}\n{STEP_USAGE}\n{FINISH_USAGE}")),
    }
}

/// The arguments after `ask`.
fn parse_ask(args: &[String]) -> Result<AskCommand, String> {
    let (pos, flags) = split(
        args,
        &["--status", "--step", "--say"],
        &["--new", "--no-wait"],
        ASK_USAGE,
    )?;
    if let Some(n) = value(&flags, "--status") {
        if !pos.is_empty() || flags.len() > 1 {
            return Err(format!("--status steht allein. {ASK_USAGE}"));
        }
        return Ok(AskCommand::Status(n.trim_start_matches('#').to_string()));
    }
    let [to, text] = pos[..] else {
        return Err(format!(
            "ask braucht den Orbi und den Auftrag, je in Anführungszeichen. {ASK_USAGE}"
        ));
    };
    Ok(AskCommand::Send {
        to: to.into(),
        text: text.into(),
        new: has(&flags, "--new"),
        no_wait: has(&flags, "--no-wait"),
        step: value(&flags, "--step")
            .map(|n| position(n, ASK_USAGE))
            .transpose()?,
        say: value(&flags, "--say")
            .map(str::trim)
            .filter(|say| !say.is_empty())
            .map(Into::into),
    })
}

/// What the server wrote for the Orbi (`text`), else the raw answer.
fn shown(reply: &Value) -> String {
    match reply["text"].as_str() {
        Some(text) => text.into(),
        None => reply.to_string(),
    }
}

/// A proof file must exist, be a file and not be empty. Checked before the step is done, so a
/// missing file never closes a step.
fn check_proof_file(path: &str) -> Result<(), String> {
    let hint = "Liegt die Datei auf dem Mac, hol sie erst mit `botctl mac pull`, oder gib den Beleg mit --command.";
    let Ok(meta) = std::fs::metadata(path) else {
        return Err(format!(
            "Die Beleg-Datei {path} gibt es hier nicht. Der Schritt bleibt offen. {hint}"
        ));
    };
    if !meta.is_file() {
        return Err(format!(
            "{path} ist keine Datei. Der Schritt bleibt offen. Gib die Datei selbst an."
        ));
    }
    if meta.len() == 0 {
        return Err(format!(
            "Die Beleg-Datei {path} ist leer. Der Schritt bleibt offen. Erzeuge sie neu oder gib den Beleg mit --command."
        ));
    }
    Ok(())
}

/// `plan`, `step` and `finish`.
pub fn run(args: &[String]) -> Result<(String, u8), String> {
    let reply = match parse(args)? {
        Command::Show => api("GET", "/mission", None)?,
        Command::Plan(plan) => {
            let mut body = json!({ "goal": plan.goal.unwrap_or_default(), "steps": plan.steps });
            for (key, text) in [
                ("doneWhen", plan.done_when),
                ("title", plan.title),
                ("revise", plan.revise),
            ] {
                if let Some(text) = text {
                    body[key] = json!(text);
                }
            }
            if plan.new {
                body["new"] = json!(true);
            }
            api("POST", "/mission/plan", Some(body))?
        }
        Command::StepAdd(step) => api("POST", "/mission/steps", Some(json!({ "step": step })))?,
        Command::Step { position, action } => {
            let body = match action {
                Action::Start => json!({ "action": "start" }),
                Action::Done(None) => json!({ "action": "done" }),
                Action::Done(Some((kind, value))) => {
                    if matches!(kind, "file" | "screenshot") {
                        check_proof_file(&value)?;
                    }
                    json!({ "action": "done", "proof": { "kind": kind, "value": value } })
                }
                Action::Fail(reason) => json!({ "action": "fail", "reason": reason }),
                Action::Skip(reason) => json!({ "action": "skip", "reason": reason }),
            };
            api("POST", &format!("/mission/steps/{position}"), Some(body))?
        }
        Command::Finish { outcome, reason } => {
            let mut body = json!({});
            if let Some(outcome) = outcome {
                body["outcome"] = json!(outcome);
            }
            if let Some(reason) = reason {
                body["reason"] = json!(reason);
            }
            api("POST", "/mission/finish", Some(body))?
        }
    };
    Ok((shown(&reply), 0))
}

/// `ask`: a status query or a new job, optionally for one step of the open mission.
pub fn run_ask(args: &[String]) -> Result<(String, u8), String> {
    match parse_ask(args)? {
        AskCommand::Status(n) => delegation(api("GET", &format!("/delegations/{n}"), None)?),
        AskCommand::Send {
            to,
            text,
            new,
            no_wait,
            step,
            say,
        } => {
            let mut body = json!({ "to": to, "text": text });
            if new {
                body["new"] = json!(true);
            }
            if no_wait {
                body["wait"] = json!(false);
            }
            if let Some(step) = step {
                body["step"] = json!(step);
            }
            if let Some(say) = say {
                body["say"] = json!(say);
            }
            delegation(api("POST", "/ask", Some(body))?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proof_scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("botctl-proof-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn proof_files_must_exist_be_files_and_not_be_empty() {
        let dir = proof_scratch("check");
        let missing = dir.join("fehlt.png");
        let err = check_proof_file(missing.to_str().unwrap()).unwrap_err();
        assert!(
            err.contains("gibt es hier nicht") && err.contains("botctl mac pull"),
            "{err}"
        );
        let empty = dir.join("leer.txt");
        std::fs::write(&empty, "").unwrap();
        assert!(
            check_proof_file(empty.to_str().unwrap())
                .unwrap_err()
                .contains("leer")
        );
        assert!(
            check_proof_file(dir.to_str().unwrap())
                .unwrap_err()
                .contains("keine Datei")
        );
        let ok = dir.join("ok.txt");
        std::fs::write(&ok, "x").unwrap();
        assert_eq!(check_proof_file(ok.to_str().unwrap()), Ok(()));
        std::fs::remove_dir_all(&dir).ok();
    }

    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|w| w.to_string()).collect()
    }

    fn command(line: &[&str]) -> Command {
        parse(&words(line)).unwrap_or_else(|e| panic!("{line:?}: {e}"))
    }

    fn error(line: &[&str]) -> String {
        parse(&words(line)).expect_err("must fail")
    }

    #[test]
    fn plan_without_arguments_shows_the_mission() {
        assert_eq!(command(&["plan"]), Command::Show);
    }

    #[test]
    fn plan_takes_goal_criterion_steps_and_title() {
        assert_eq!(
            command(&[
                "plan",
                "Mail prüfen",
                "--done-when",
                "Antwort liegt vor",
                "--step",
                "Teil @Bea #file",
                "--step",
                "Zusammenfassen",
                "--title",
                "Postfach",
            ]),
            Command::Plan(PlanArgs {
                goal: Some("Mail prüfen".into()),
                done_when: Some("Antwort liegt vor".into()),
                title: Some("Postfach".into()),
                steps: vec!["Teil @Bea #file".into(), "Zusammenfassen".into()],
                revise: None,
                new: false,
            })
        );
    }

    #[test]
    fn plan_revise_and_new_exclude_each_other() {
        assert!(matches!(
            command(&["plan", "Ziel", "--revise", "Neuer Weg"]),
            Command::Plan(PlanArgs { revise: Some(r), new: false, .. }) if r == "Neuer Weg"
        ));
        assert!(matches!(
            command(&["plan", "Ziel", "--new"]),
            Command::Plan(PlanArgs { new: true, .. })
        ));
        assert!(error(&["plan", "Ziel", "--new", "--revise", "x"]).contains("schließen sich aus"));
        // A revision may leave the goal out: the old one stays.
        assert!(matches!(
            command(&["plan", "--revise", "x", "--step", "A"]),
            Command::Plan(PlanArgs { goal: None, .. })
        ));
    }

    #[test]
    fn plan_errors_name_the_usage() {
        for line in [
            &["plan", "a", "b"][..],
            &["plan", "Ziel", "--step"],
            &["plan", "Ziel", "--step", "  "],
            &["plan", "Ziel", "--frob", "x"],
            &["plan", "Ziel", "--revise", ""],
        ] {
            assert!(error(line).contains("Nutzung: plan"), "{line:?}");
        }
    }

    #[test]
    fn step_commands() {
        assert_eq!(
            command(&["step", "add", "Prüfen @Bea"]),
            Command::StepAdd("Prüfen @Bea".into())
        );
        assert_eq!(
            command(&["step", "start", "2"]),
            Command::Step {
                position: 2,
                action: Action::Start
            }
        );
        assert_eq!(
            command(&["step", "done", "#1"]),
            Command::Step {
                position: 1,
                action: Action::Done(None)
            }
        );
        assert_eq!(
            command(&["step", "fail", "3", "kein Zugang"]),
            Command::Step {
                position: 3,
                action: Action::Fail("kein Zugang".into())
            }
        );
        assert_eq!(
            command(&["step", "skip", "3", "nicht nötig"]),
            Command::Step {
                position: 3,
                action: Action::Skip("nicht nötig".into())
            }
        );
    }

    #[test]
    fn step_done_takes_one_proof_of_each_kind() {
        for (flag, kind) in PROOF_FLAGS {
            assert_eq!(
                command(&["step", "done", "1", flag, "wert"]),
                Command::Step {
                    position: 1,
                    action: Action::Done(Some((kind, "wert".into())))
                },
                "{flag}"
            );
        }
        assert!(
            error(&["step", "done", "1", "--text", "a", "--url", "b"])
                .contains("höchstens einen Beleg")
        );
        assert!(error(&["step", "done", "1", "--text", " "]).contains("nicht leer"));
        assert!(error(&["step", "done", "1", "--delegation", "5"]).contains("Unbekannte Option"));
    }

    #[test]
    fn step_errors_name_the_usage() {
        for line in [
            &["step"][..],
            &["step", "frob"],
            &["step", "add"],
            &["step", "add", "a", "b"],
            &["step", "start"],
            &["step", "start", "0"],
            &["step", "start", "x"],
            &["step", "done"],
            &["step", "fail", "1"],
            &["step", "fail", "1", ""],
            &["step", "skip", "1"],
        ] {
            assert!(error(line).contains("Nutzung: step"), "{line:?}");
        }
    }

    #[test]
    fn finish_variants() {
        assert_eq!(
            command(&["finish"]),
            Command::Finish {
                outcome: None,
                reason: None
            }
        );
        assert_eq!(
            command(&["finish", "--failed", "Zugang fehlt"]),
            Command::Finish {
                outcome: Some("failed"),
                reason: Some("Zugang fehlt".into())
            }
        );
        assert_eq!(
            command(&["finish", "--cancel", "nicht mehr nötig"]),
            Command::Finish {
                outcome: Some("cancelled"),
                reason: Some("nicht mehr nötig".into())
            }
        );
        for line in [
            &["finish", "--failed", "a", "--cancel", "b"][..],
            &["finish", "--failed"],
            &["finish", "--failed", ""],
            &["finish", "fertig"],
        ] {
            assert!(error(line).contains("Nutzung: finish"), "{line:?}");
        }
    }

    #[test]
    fn ask_flags_in_any_order() {
        let ask = |line: &[&str]| parse_ask(&words(line));
        assert_eq!(
            ask(&["Bea", "Mach das"]).unwrap(),
            AskCommand::Send {
                to: "Bea".into(),
                text: "Mach das".into(),
                new: false,
                no_wait: false,
                step: None,
                say: None
            }
        );
        assert_eq!(
            ask(&["--new", "--step", "2", "Bea", "Mach das"]).unwrap(),
            AskCommand::Send {
                to: "Bea".into(),
                text: "Mach das".into(),
                new: true,
                no_wait: false,
                step: Some(2),
                say: None
            }
        );
        assert_eq!(
            ask(&["Bea", "Mach das", "--step", "#3"]).unwrap(),
            AskCommand::Send {
                to: "Bea".into(),
                text: "Mach das".into(),
                new: false,
                no_wait: false,
                step: Some(3),
                say: None
            }
        );
        assert_eq!(
            ask(&["--say", " Ich frage Bea. ", "Bea", "Mach das"]).unwrap(),
            AskCommand::Send {
                to: "Bea".into(),
                text: "Mach das".into(),
                new: false,
                no_wait: false,
                step: None,
                say: Some("Ich frage Bea.".into())
            }
        );
        assert_eq!(
            ask(&["--no-wait", "--say", "Ich frage Bea.", "Bea", "Mach das"]).unwrap(),
            AskCommand::Send {
                to: "Bea".into(),
                text: "Mach das".into(),
                new: false,
                no_wait: true,
                step: None,
                say: Some("Ich frage Bea.".into())
            }
        );
        assert_eq!(
            ask(&["--status", "#7"]).unwrap(),
            AskCommand::Status("7".into())
        );
    }

    #[test]
    fn ask_errors_name_the_usage() {
        let ask = |line: &[&str]| parse_ask(&words(line)).expect_err("must fail");
        for line in [
            &[][..],
            &["Bea"],
            &["Bea", "a", "b"],
            &["--step", "0", "Bea", "a"],
            &["--step", "x", "Bea", "a"],
            &["--step"],
            &["--say"],
            &["--status", "3", "Bea", "a"],
            &["--frob", "Bea", "a"],
        ] {
            assert!(ask(line).contains("Nutzung: ask"), "{line:?}");
        }
    }
}
