//! A model of its own for a routine (ADR 39). It works in a session of its own, so neither the model
//! nor the session of the chat changes, whatever program it runs. When it cannot be used, the run
//! takes the model of the Orbi and says so.

use crate::adapters;
use crate::db::{Db, DbResult, Message, Report, Routine};
use crate::errors::Kind;
use crate::runner::App;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};

/// Adding a column that exists fails harmlessly.
const COLUMNS: [&str; 4] = [
    "harness TEXT",
    "model TEXT",
    "effort TEXT",
    "session_id TEXT",
];

pub fn migrate(c: &Connection) {
    for column in COLUMNS {
        let _ = c.execute(&format!("ALTER TABLE routines ADD COLUMN {column}"), []);
    }
}

/// `model: None` = the program's own default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OwnModel {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub fn row(r: &rusqlite::Row) -> rusqlite::Result<Option<OwnModel>> {
    let harness: Option<String> = r.get("harness")?;
    let (model, effort) = (r.get("model")?, r.get("effort")?);
    Ok(harness.map(|harness| OwnModel {
        harness,
        model,
        effort,
    }))
}

/// Writes the model of a routine; its session belonged to the old one.
pub fn write(c: &Connection, id: &str, own: Option<&OwnModel>) -> DbResult<()> {
    c.execute(
        "UPDATE routines SET harness = ?2, model = ?3, effort = ?4,
         session_id = CASE WHEN harness IS ?2 THEN session_id END WHERE id = ?1",
        params![
            id,
            own.map(|m| &m.harness),
            own.and_then(|m| m.model.as_ref()),
            own.and_then(|m| m.effort.as_ref())
        ],
    )?;
    Ok(())
}

impl Db {
    pub fn routine_session(&self, id: &str) -> Option<String> {
        self.conn()
            .query_row("SELECT session_id FROM routines WHERE id = ?", [id], |r| {
                r.get(0)
            })
            .ok()
            .flatten()
    }

    /// Saved only while the routine still runs this program.
    pub fn set_routine_session(
        &self,
        id: &str,
        harness: &str,
        session: Option<&str>,
    ) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routines SET session_id = ?3 WHERE id = ?1 AND harness = ?2",
            params![id, harness, session],
        )?;
        Ok(())
    }

    /// The Orbi's computer was wiped: the sessions of its routines are gone, too.
    pub fn forget_routine_sessions(&self, bot_id: &str) -> DbResult<()> {
        self.conn().execute(
            "UPDATE routines SET session_id = NULL WHERE bot_id = ?",
            [bot_id],
        )?;
        Ok(())
    }
}

/// `model` of a request: `Some(None)` is the model of the Orbi. Without a program it is that of
/// `old`, what the routine has so far, else of the Orbi (`harness`). For the same program `old` also
/// fills in a model that is not named, and for the same model the effort.
pub fn from_request(
    v: &Value,
    harness: &str,
    old: Option<&OwnModel>,
) -> Result<Option<Option<OwnModel>>, String> {
    let own = match v.get("model") {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(None)),
        Some(own) if own.is_object() => own,
        Some(_) => return Err("model must be {harness, model, effort} or null".into()),
    };
    let word = |key: &str, max: usize| match &own[key] {
        Value::Null => Ok(None),
        Value::String(s) if s.len() <= max && !s.contains(char::is_whitespace) => {
            Ok(Some(s.clone()).filter(|s| !s.is_empty()))
        }
        _ => Err(format!("model.{key} is not valid")),
    };
    let harness =
        word("harness", 40)?.unwrap_or_else(|| old.map_or(harness, |old| &old.harness).to_string());
    if adapters::get(&harness).is_none() {
        return Err(format!("Unbekannter Harness \"{harness}\"."));
    }
    let old = old.filter(|old| old.harness == harness);
    let model = match old {
        Some(old) if own.get("model").is_none() => old.model.clone(),
        _ => word("model", 100)?,
    };
    let effort = match old {
        Some(old) if own.get("effort").is_none() && old.model == model => old.effort.clone(),
        _ => word("effort", 20)?,
    };
    if effort
        .as_ref()
        .is_some_and(|e| !e.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    {
        return Err("model.effort is not valid".into());
    }
    Ok(Some(Some(OwnModel {
        harness,
        model,
        effort,
    })))
}

/// Why a run cannot take the routine's own model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Program,
    SignedOut,
    Model,
    Limit,
    Credit,
}

impl Missing {
    fn code(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::SignedOut => "login",
            Self::Model => "model",
            Self::Limit => "limit",
            Self::Credit => "credit",
        }
    }

    /// `same`: the Orbi's own model runs in the same program, which then fails just as well. Only a
    /// limit may be one of this model alone (`other_model`): then the Orbi's is worth a try.
    pub fn of(kind: Kind, limit: bool, same: bool, other_model: bool) -> Option<Self> {
        match kind {
            Kind::ModelNotFound => Some(Self::Model),
            _ if limit && (!same || other_model) => Some(Self::Limit),
            _ if same => None,
            Kind::Auth => Some(Self::SignedOut),
            Kind::NoCredit => Some(Self::Credit),
            _ => None,
        }
    }
}

fn told_key(routine: &str) -> String {
    format!("routine_model:{routine}")
}

fn own_runs_key(bot_id: &str) -> String {
    format!("routine_own_runs:{bot_id}")
}

impl App {
    /// What is wrong with the program of a routine's own model before a run is tried.
    pub(crate) fn own_model_missing(&self, own: &OwnModel, same: bool) -> Option<Missing> {
        if same {
            return None;
        }
        if !self.harness_list().contains(&own.harness.as_str()) {
            return Some(Missing::Program);
        }
        self.failed_logins()
            .contains_key(&own.harness)
            .then_some(Missing::SignedOut)
    }

    /// Checks a chosen model against what the program offers. Blocking.
    pub fn check_own_model(&self, own: &OwnModel) -> Result<(), String> {
        let adapter = adapters::get(&own.harness).ok_or("unknown program")?;
        let name = crate::auth::display_name(&own.harness);
        if !self.harness_list().contains(&own.harness.as_str()) {
            return Err(format!("{name} ist nicht installiert."));
        }
        let Some(wanted) = &own.model else {
            return Ok(());
        };
        let home = self.status_home(&own.harness);
        let models = adapter
            .models(&self.pc, home.as_deref())
            .map_err(|e| format!("Die Modelle von {name} lassen sich nicht lesen: {e}"))?;
        if models
            .iter()
            .any(|m| m.id == *wanted || m.aliases.contains(wanted))
        {
            return Ok(());
        }
        let ids: Vec<&str> = models.iter().take(12).map(|m| m.id.as_str()).collect();
        Err(format!(
            "{name} hat kein Modell „{wanted}“. Es gibt: {}",
            ids.join(", ")
        ))
    }

    /// The run takes the Orbi's model instead: a note in the history of every such run, and a line
    /// in the chat once, until the routine's own model worked again.
    pub(crate) fn say_other_model(
        &self,
        bot_id: &str,
        r: &Routine,
        own: &OwnModel,
        why: Missing,
        turn: i64,
    ) {
        let program = crate::auth::display_name(&own.harness);
        let model = own.model.as_deref().unwrap_or(program);
        let why_text = match (why, self.language() == "Englisch") {
            (Missing::Program, false) => format!("{program} ist nicht mehr installiert"),
            (Missing::Program, true) => format!("{program} is no longer installed"),
            (Missing::SignedOut, false) => format!("{program} ist abgemeldet"),
            (Missing::SignedOut, true) => format!("{program} is signed out"),
            (Missing::Model, false) => format!("Das Modell „{model}“ gibt es nicht mehr"),
            (Missing::Model, true) => format!("The model “{model}” is gone"),
            (Missing::Limit, false) => format!("{model} hat gerade sein Limit erreicht"),
            (Missing::Limit, true) => format!("{model} has reached its limit"),
            (Missing::Credit, false) => format!("{program} hat kein Guthaben mehr"),
            (Missing::Credit, true) => format!("{program} is out of credit"),
        };
        let note = format!(
            "{why_text}. {}",
            self.tr(
                "Der Lauf nahm das Modell des Orbis.",
                "The run took the model of the Orbi."
            )
        );
        self.db
            .note_run(turn, &note)
            .report("note the model of a routine run");
        let key = told_key(&r.id);
        if self.db.meta(&key).as_deref() == Some(why.code()) {
            return;
        }
        self.db
            .set_meta(&key, why.code())
            .report("remember that a model is missing");
        let title = self.tr("Anderes Modell", "Another model");
        let text = format!("{}: {note}", r.name);
        self.add_card(
            bot_id,
            json!({ "kind": "line", "icon": "cpu", "title": title, "text": text }),
        )
        .report("say that a routine took another model");
    }

    /// A turn of `root` ran with the routine's own model. The chat's session did not see it.
    pub(crate) fn own_model_ran(&self, r: &Routine, root: &Message, well: bool) {
        if well
            && self
                .db
                .meta(&told_key(&r.id))
                .is_some_and(|m| !m.is_empty())
        {
            self.db
                .set_meta(&told_key(&r.id), "")
                .report("forget that a model was missing");
        }
        let key = own_runs_key(&root.bot_id);
        let mut runs = self.own_runs(&key);
        if !runs.contains(&root.id) {
            runs.push(root.id);
            let from = runs.len().saturating_sub(5);
            self.db
                .set_meta(&key, &json!(runs[from..]).to_string())
                .report("remember a run in another session");
        }
    }

    fn own_runs(&self, key: &str) -> Vec<i64> {
        self.db
            .meta(key)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(crate) fn routines_told(&self, bot_id: &str) {
        self.db
            .set_meta(&own_runs_key(bot_id), "")
            .report("forget what routines wrote");
    }

    /// For the next turn of the chat's own session: what its routines wrote from theirs. It stays
    /// until a turn that read it went well (`routines_told`).
    pub(crate) fn told_by_routines(&self, bot_id: &str) -> Option<String> {
        let key = own_runs_key(bot_id);
        let runs = self.own_runs(&key);
        let said: Vec<String> = runs
            .iter()
            .flat_map(|root| {
                let routine = self.db.message(*root);
                let name = routine
                    .and_then(|m| self.routine_behind(&m))
                    .map_or_else(|| "Routine".into(), |r| r.name);
                self.db.request_texts(*root).into_iter().map(move |text| {
                    let text: String = text.chars().take(1500).collect();
                    format!("Routine „{name}“: „{text}“")
                })
            })
            .collect();
        (!said.is_empty()).then(|| {
            format!(
                "Das hast du seit deinem letzten Turn hier im Chat schon gesagt, in Läufen deiner Routinen, an die du dich nicht erinnerst:\n{}",
                said.join("\n")
            )
        })
    }
}

/// For a run in the routine's own session.
pub fn session_line(botctl: &str) -> String {
    format!(
        "Diese Routine hat ihr eigenes Modell und ihr eigenes Gespräch: Den Chat siehst du hier nicht. Brauchst du etwas daraus, lies ihn mit `{botctl} history`."
    )
}

/// For the model of the Orbi that takes over in the middle of a run.
pub fn takeover_line(tools: &[String], said: &[String], botctl: &str) -> String {
    let mut line = "Diesen Lauf hat ein anderes Modell angefangen, dann war dessen Nutzungslimit erreicht. Du machst ihn fertig. Sieh zuerst nach, wie weit er kam".to_string();
    line.push_str(&format!(" (`{botctl} log`). Wiederhole nichts Erledigtes: nichts doppelt senden, buchen oder löschen."));
    if !tools.is_empty() {
        let mut names = tools.to_vec();
        names.dedup();
        names.truncate(20);
        line.push_str(&format!(" Benutzt hat es: {}.", names.join(", ")));
    }
    if !said.is_empty() {
        let said: String = said.join(" / ").chars().take(1500).collect();
        line.push_str(&format!(" Schon im Chat steht: „{said}“"));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_of_a_request_names_a_known_program() {
        let own = |v: Value| from_request(&v, "claude", None);
        assert_eq!(own(json!({})), Ok(None));
        assert_eq!(own(json!({"model": null})), Ok(Some(None)));
        let some = own(json!({"model": {"model": "haiku"}})).unwrap().unwrap();
        assert_eq!(some.unwrap().harness, "claude");
        for bad in [
            json!({"model": "haiku"}),
            json!({"model": {"harness": "nope"}}),
            json!({"model": {"model": "a b"}}),
            json!({"model": {"effort": "$(x)"}}),
        ] {
            assert!(own(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_orbis_model_helps_only_where_it_can() {
        assert_eq!(
            Missing::of(Kind::ModelNotFound, false, true, true),
            Some(Missing::Model)
        );
        assert_eq!(Missing::of(Kind::Auth, false, true, true), None);
        assert_eq!(
            Missing::of(Kind::Auth, false, false, true),
            Some(Missing::SignedOut)
        );
        for (same, other_model) in [(false, true), (true, true)] {
            assert_eq!(
                Missing::of(Kind::Unknown, true, same, other_model),
                Some(Missing::Limit)
            );
        }
        assert_eq!(Missing::of(Kind::Unknown, true, true, false), None);
        assert_eq!(Missing::of(Kind::Overloaded, false, false, true), None);
    }

    #[test]
    fn a_model_that_takes_over_hears_how_far_the_run_came() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_string()).collect::<Vec<_>>();
        let line = takeover_line(
            &words(&["Bash", "Bash", "Read"]),
            &words(&["Ich fang an."]),
            "botctl",
        );
        for part in [
            "`botctl log`",
            "Benutzt hat es: Bash, Read.",
            "„Ich fang an.“",
        ] {
            assert!(line.contains(part), "{line}");
        }
        assert!(!takeover_line(&[], &[], "botctl").contains("Benutzt"));
    }
}
