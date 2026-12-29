//! Which model and effort an order really runs with. An Orbi, a group or a routine without a stored
//! model takes the newest one of its program with its starting effort, wherever the order comes from
//! (chat, handoff, group, routine, mail, API). The app shows the same answer (`engine` of a chat)
//! and never works it out itself. Without a model list nothing is chosen: the program decides.

use crate::adapters::{self, ModelOption};
use crate::db::{Bot, Group};
use crate::runner::App;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a list counts.
const FRESH: Duration = Duration::from_secs(6 * 3600);
/// How long a refused look is not repeated: short, a login may just have come.
const REFUSED: Duration = Duration::from_secs(5);
/// The same after a program that did not answer: every look would hold up an order again.
const SILENT: Duration = Duration::from_secs(5 * 60);
/// A program that does not answer in time holds up no order.
const LOOK: Duration = Duration::from_secs(15);

/// The last model list of each program and until when it counts.
#[derive(Default)]
pub struct Lists(Mutex<HashMap<String, (Vec<ModelOption>, Instant)>>);

/// Words of a model name that are no family (the same list as in `core/models.js`).
const VARIANTS: [&str; 15] = [
    "1m", "max", "fast", "thinking", "none", "no", "zdr", "low", "medium", "high", "xhigh",
    "extra", "current", "default", "latest",
];

/// The family of a model and its version, as `parseModel` in `core/models.js` reads them.
fn family(model: &ModelOption) -> (String, Vec<u32>) {
    let name = if model.label.is_empty() {
        &model.id
    } else {
        &model.label
    };
    let (mut words, mut version) = (Vec::new(), Vec::new());
    for word in name
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || "/_:()[]-".contains(c))
        .filter(|word| !word.is_empty())
    {
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let number = word.strip_prefix('v').unwrap_or(word);
        if number
            .split('.')
            .all(|part| digits(part) && part.len() <= 3)
        {
            version.extend(
                number
                    .split('.')
                    .filter_map(|part| part.parse::<u32>().ok()),
            );
        } else if !digits(word) && !VARIANTS.contains(&word) {
            words.push(word.to_string());
        }
    }
    while version.last() == Some(&0) {
        version.pop(); // "5.0" is "5"
    }
    words.sort();
    (words.join(" "), version)
}

/// The first model of the list that is the newest of its family. "Auto" is no model.
fn newest(models: &[ModelOption]) -> Option<&ModelOption> {
    let all: Vec<_> = models
        .iter()
        .filter(|m| !m.id.eq_ignore_ascii_case("auto"))
        .map(|m| (m, family(m)))
        .collect();
    all.iter()
        .find(|(_, (name, version))| all.iter().all(|(_, (n, v))| n != name || v <= version))
        .map(|(model, _)| *model)
}

/// What runs instead of the stored choice: for none the newest model, for another name of a model
/// ("opus", "…-high") that model with its effort. `None` = the stored choice runs as it is.
fn settled(
    models: &[ModelOption],
    model: Option<&str>,
    effort: Option<&str>,
) -> Option<(String, Option<String>)> {
    let stored = model.filter(|m| !m.is_empty());
    let hit = stored.and_then(|name| {
        models
            .iter()
            .find(|m| m.id == name || m.aliases.iter().any(|a| a == name))
    });
    let model = match (stored, hit) {
        (None, _) => newest(models)?,
        (Some(name), Some(hit)) if hit.id != name => hit,
        _ => return None,
    };
    let has = |wanted: &str| model.efforts.iter().find(|e| *e == wanted);
    let level = stored.and_then(|name| {
        let ends = |e: &&String| name.ends_with(&format!("-{e}"));
        model.efforts.iter().find(ends)
    });
    let effort = level
        .or_else(|| effort.and_then(has))
        .or_else(|| has("medium"))
        .or(model.efforts.first());
    Some((model.id.clone(), effort.cloned()))
}

impl App {
    /// `settled` with the list that is known by now.
    fn engine(
        &self,
        harness: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Option<(String, Option<String>)> {
        let lists = self.model_lists.0.lock().unwrap_or_else(|e| e.into_inner());
        settled(&lists.get(harness)?.0, model, effort)
    }

    /// The `engine` of a chat for the app: what runs in place of the stored model, else null.
    pub(crate) fn engine_view(
        &self,
        harness: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Value {
        self.engine(harness, model, effort).map_or(
            Value::Null,
            |(model, effort)| json!({ "model": model, "effort": effort }),
        )
    }

    /// A group as the app gets it.
    pub fn group_view(&self, group: &Group) -> Value {
        let mut view = json!(group);
        let m = &group.model;
        view["engine"] = self.engine_view(&m.harness, m.model.as_deref(), m.effort.as_deref());
        view
    }

    /// A new list of `harness`. The chats that show another model now are sent again.
    pub fn remember_models(&self, harness: &str, models: Vec<ModelOption>) {
        if models.is_empty() {
            return;
        }
        let bots: Vec<Bot> = self.db.bots();
        let groups = self.db.groups();
        let seen = || -> (Vec<_>, Vec<_>) {
            (
                bots.iter()
                    .map(|b| self.engine(&b.harness, b.model.as_deref(), b.effort.as_deref()))
                    .collect(),
                groups
                    .iter()
                    .map(|g| &g.model)
                    .map(|m| self.engine(&m.harness, m.model.as_deref(), m.effort.as_deref()))
                    .collect(),
            )
        };
        let before = seen();
        self.model_lists
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(harness.into(), (models, Instant::now() + FRESH));
        let after = seen();
        for (i, bot) in bots.iter().enumerate() {
            if before.0[i] != after.0[i] {
                self.push_bot(&bot.id);
            }
        }
        for (i, group) in groups.iter().enumerate() {
            if before.1[i] != after.1[i]
                && let Some(group) = self.db.group(&group.id)
            {
                self.send(json!({ "type": "group", "group": self.group_view(&group) }));
            }
        }
    }

    /// The models of a program: the known list while it is fresh, else asked for again. A look that
    /// fails or takes too long leaves the old list, or an empty one.
    pub(crate) async fn models_of(&self, harness: &str) -> Vec<ModelOption> {
        let known = {
            let lists = self.model_lists.0.lock().unwrap_or_else(|e| e.into_inner());
            lists.get(harness).cloned()
        };
        if let Some((models, until)) = &known
            && Instant::now() < *until
        {
            return models.clone();
        }
        let Some(adapter) = adapters::get(harness) else {
            return Vec::new();
        };
        let (pc, home) = (self.pc.clone(), self.status_home(harness));
        let look = tokio::task::spawn_blocking(move || adapter.models(&pc, home.as_deref()));
        let (why, pause) = match tokio::time::timeout(LOOK, look).await {
            Ok(Ok(Ok(models))) if !models.is_empty() => {
                self.remember_models(harness, models.clone());
                return models;
            }
            Ok(Ok(Ok(_))) => ("the list is empty".to_string(), REFUSED),
            Ok(Ok(Err(e))) => (e, REFUSED),
            Ok(Err(e)) => (e.to_string(), REFUSED),
            Err(_) => ("no answer in time".to_string(), SILENT),
        };
        warn!("runner", "No model list of {harness}: {why}");
        let models = known.map(|(models, _)| models).unwrap_or_default();
        self.model_lists
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(harness.into(), (models.clone(), Instant::now() + pause));
        models
    }

    /// Fills in what an order runs with when nothing (or only another name) is stored.
    pub(crate) async fn settle_engine(&self, bot: &mut Bot) {
        let models = self.models_of(&bot.harness).await;
        if let Some(found) = settled(&models, bot.model.as_deref(), bot.effort.as_deref()) {
            (bot.model, bot.effort) = (Some(found.0), found.1);
        }
    }

    /// Right after a start: the lists of the programs in use, so that chats show their model and
    /// the first order does not wait for it.
    pub(crate) async fn load_models(&self) {
        self.programs_ready().await;
        let mut programs: Vec<String> = self.db.bots().into_iter().map(|b| b.harness).collect();
        programs.extend(self.db.groups().into_iter().map(|g| g.model.harness));
        programs.sort();
        programs.dedup();
        for program in programs {
            self.models_of(&program).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, label: &str, efforts: &[&str], aliases: &[&str]) -> ModelOption {
        ModelOption {
            id: id.into(),
            label: label.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            aliases: aliases.iter().map(|a| a.to_string()).collect(),
        }
    }

    fn some(id: &str, effort: Option<&str>) -> Option<(String, Option<String>)> {
        Some((id.into(), effort.map(String::from)))
    }

    #[test]
    fn no_choice_takes_the_newest_model_with_its_starting_effort() {
        let list = [
            model("auto", "Auto", &[], &[]),
            model("opus-5-5", "Opus 5.5 1M", &["low", "medium", "high"], &[]),
            model(
                "opus-5-10",
                "Opus 5.10",
                &["low", "medium", "high"],
                &["opus"],
            ),
            model("haiku", "Haiku 5", &[], &[]),
        ];
        assert_eq!(
            settled(&list, None, None),
            some("opus-5-10", Some("medium"))
        );
        assert_eq!(
            settled(&list, Some(""), Some("high")),
            some("opus-5-10", Some("high"))
        );
        assert_eq!(
            settled(&list, None, Some("max")),
            some("opus-5-10", Some("medium"))
        );
        // Without "medium" the first one, without efforts none.
        let odd = [model("m", "M 1", &["low", "high"], &[])];
        assert_eq!(settled(&odd, None, None), some("m", Some("low")));
        assert_eq!(settled(&list[3..], None, Some("high")), some("haiku", None));
        // Nothing to choose from: the program decides, as before.
        assert_eq!(settled(&[], None, None), None);
        assert_eq!(settled(&list[..1], None, None), None);
    }

    #[test]
    fn a_stored_model_stays_and_another_name_becomes_the_model() {
        let list = [
            model(
                "gpt-6",
                "GPT-6",
                &["low", "medium", "high"],
                &["gpt-6-high"],
            ),
            model("gpt-5", "GPT-5", &["low", "medium"], &[]),
        ];
        assert_eq!(settled(&list, Some("gpt-5"), None), None);
        assert_eq!(settled(&list, Some("unknown"), None), None);
        assert_eq!(
            settled(&list, Some("gpt-6-high"), None),
            some("gpt-6", Some("high"))
        );
    }
}
