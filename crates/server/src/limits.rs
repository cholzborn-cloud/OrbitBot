//! What the programs report about their usage limits, and the next program to go on with when one
//! is full (maintainer, 2026-12-27). Only what a program says itself is kept: the `rate_limit_event`
//! of Claude Code's stream and the `rate_limits` in Codex's own session file. No login is read for it
//! and no provider is asked. What nobody reported stays unknown (`windows: []`).

use crate::adapters::{self, ModelOption};
use crate::db::{Bot, Report};
use crate::runner::App;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// The programs in the order a suggestion goes round them.
const PROGRAMS: [&str; 4] = ["claude", "codex", "antigravity", "cursor"];
const NAMES: [(&str, &str); 4] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("antigravity", "Antigravity"),
    ("cursor", "Cursor"),
];
/// The end of a Codex session file that holds its latest numbers.
const TAIL: u64 = 256 * 1024;

/// One limit window a program reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// `session`, `week`, `month` or `other`.
    pub kind: String,
    /// The model family a window of its own counts for ("Opus"), else empty.
    #[serde(default)]
    pub scope: String,
    pub used_percent: f64,
    /// Milliseconds since the epoch.
    pub resets_at: Option<i64>,
    /// When the program said so (ms): without `resets_at` the window ends a period later.
    #[serde(default)]
    pub seen_at: i64,
}

impl Window {
    fn ends_at(&self) -> i64 {
        const HOUR: i64 = 3_600_000;
        self.resets_at.unwrap_or(
            self.seen_at
                + match self.kind.as_str() {
                    "session" => 5 * HOUR,
                    "week" => 7 * 24 * HOUR,
                    "month" => 31 * 24 * HOUR,
                    _ => 24 * HOUR,
                },
        )
    }

    fn key(&self) -> String {
        format!("{}:{}", self.kind, self.scope)
    }

    fn label(&self, german: bool) -> String {
        let name = match (self.kind.as_str(), german) {
            ("session", true) => "5 Stunden",
            ("session", false) => "5 hours",
            ("week", true) => "Woche",
            ("week", false) => "Week",
            ("month", true) => "Monat",
            ("month", false) => "Month",
            (_, true) => "Weiteres",
            (_, false) => "Other",
        };
        if self.scope.is_empty() {
            name.into()
        } else {
            format!("{name} ({})", self.scope)
        }
    }
}

/// Claude Code: `rate_limit_info` of a `rate_limit_event`. Without a number only a refusal says
/// anything (100 %).
pub fn claude_window(info: &Value) -> Option<Window> {
    let (kind, scope) = match info["rateLimitType"].as_str()? {
        "five_hour" => ("session", ""),
        "seven_day" | "seven_day_overage_included" => ("week", ""),
        "seven_day_opus" => ("week", "Opus"),
        "seven_day_sonnet" => ("week", "Sonnet"),
        _ => ("other", ""),
    };
    let used = match info["utilization"].as_f64() {
        // The share of the window used (0.42), as the program's own schema says; above one means
        // past the cap.
        Some(share) => share * 100.0,
        None if info["status"] == "rejected" => 100.0,
        None => return None,
    };
    Some(Window {
        kind: kind.into(),
        scope: scope.into(),
        used_percent: used.clamp(0.0, 100.0),
        resets_at: info["resetsAt"].as_i64().map(millis),
        seen_at: 0,
    })
}

/// Seconds or milliseconds since the epoch, as milliseconds.
fn millis(at: i64) -> i64 {
    if at < 100_000_000_000 { at * 1000 } else { at }
}

/// Codex: `rate_limits` of a `token_count` event, `primary` and `secondary`.
pub fn codex_windows(limits: &Value, now: i64) -> Vec<Window> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|name| {
            let w = &limits[name];
            let used = w["used_percent"].as_f64()?;
            let kind = match w["window_minutes"].as_i64() {
                Some(m) if m <= 6 * 60 => "session",
                Some(m) if (6 * 24 * 60..=8 * 24 * 60).contains(&m) => "week",
                Some(m) if m >= 27 * 24 * 60 => "month",
                _ => "other",
            };
            Some(Window {
                seen_at: 0,
                kind: kind.into(),
                scope: String::new(),
                used_percent: used.clamp(0.0, 100.0),
                resets_at: w["resets_at"]
                    .as_i64()
                    .map(millis)
                    .or_else(|| Some(now + w["resets_in_seconds"].as_i64()? * 1000)),
            })
        })
        .collect()
}

/// The newest numbers in the Codex session file of `session` below the Orbi's home.
pub fn codex_from_home(home: &Path, session: &str, now: i64) -> Vec<Window> {
    let wanted = format!("{session}.jsonl");
    let mut folders = vec![home.join(".codex").join("sessions")];
    let mut found = None;
    // Year, month, day: the depth is fixed, links are never followed (the Orbi can write here).
    for _ in 0..4 {
        let mut deeper = Vec::new();
        for folder in &folders {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    deeper.push(entry.path());
                } else if kind.is_file() && entry.file_name().to_string_lossy().ends_with(&wanted) {
                    found = Some(entry.path());
                }
            }
        }
        folders = deeper;
    }
    let Some(path) = found else {
        return Vec::new();
    };
    let tail = || -> std::io::Result<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = crate::attachments::open_plain(&path)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
        let mut bytes = Vec::new();
        file.take(TAIL).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    tail()
        .unwrap_or_default()
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|v| v["payload"]["type"] == "token_count")
        .map(|v| codex_windows(&v["payload"]["rate_limits"], now))
        .find(|windows| !windows.is_empty())
        .unwrap_or_default()
}

/// 1 small, 2 middle, 3 large: how strong a model of any program is.
pub fn tier(model: &str) -> u8 {
    let model = model.to_lowercase();
    if adapters::is_small(&model) {
        1
    } else if ["opus", "fable", "astra", "-pro", "-max"]
        .iter()
        .any(|name| model.contains(name))
    {
        3
    } else {
        2
    }
}

/// The model of a list (newest first) that is as strong as `current`, else the closest one.
pub fn similar_model<'a>(
    current: Option<&str>,
    models: &'a [ModelOption],
) -> Option<&'a ModelOption> {
    let want = current.map_or(2, tier);
    models
        .iter()
        .enumerate()
        .min_by_key(|(at, m)| (tier(&m.id).abs_diff(want), *at))
        .map(|(_, m)| m)
}

/// The programs after `current`, in the order they are offered.
pub fn next_programs(current: &str) -> Vec<&'static str> {
    let at = PROGRAMS.iter().position(|p| *p == current).unwrap_or(0);
    (1..PROGRAMS.len())
        .map(|step| PROGRAMS[(at + step) % PROGRAMS.len()])
        .filter(|p| *p != current)
        .collect()
}

/// The card's offer for a signed-in, not full program.
pub fn offer(bot: &Bot, program: &str, models: &[ModelOption]) -> Option<Value> {
    let model = similar_model(bot.model.as_deref(), models)?;
    let effort = bot
        .effort
        .as_ref()
        .filter(|e| model.efforts.contains(e))
        .or_else(|| {
            model
                .efforts
                .iter()
                .find(|e| *e == "medium")
                .filter(|_| bot.effort.is_some())
        });
    let name = NAMES.iter().find(|(id, _)| *id == program)?.1;
    let label = if model.label.is_empty() {
        model.id.clone()
    } else {
        model.label.clone()
    };
    Some(
        json!({"harness": program, "model": model.id, "effort": effort,
                "label": format!("{name} · {label}")}),
    )
}

impl App {
    fn windows_key(harness: &str) -> String {
        format!("limit_windows:{harness}")
    }

    /// Keeps what a program reported. A window it did not name again stays until it ends.
    pub fn note_limit_windows(&self, harness: &str, windows: &[Window]) {
        if windows.is_empty() {
            return;
        }
        let key = Self::windows_key(harness);
        let mut known: BTreeMap<String, Window> = self
            .db
            .meta(&key)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        for window in windows {
            let mut window = window.clone();
            window.seen_at = crate::db::now();
            known.insert(window.key(), window);
        }
        if let Ok(text) = serde_json::to_string(&known) {
            self.db
                .set_meta(&key, &text)
                .report("remember the limit windows");
        }
    }

    /// The windows of a program that have not ended.
    pub fn limit_windows(&self, harness: &str) -> Vec<Window> {
        let now = crate::db::now();
        let known: BTreeMap<String, Window> = self
            .db
            .meta(&Self::windows_key(harness))
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        known.into_values().filter(|w| w.ends_at() > now).collect()
    }

    /// Another account: what was said about the old one no longer counts.
    pub fn forget_limit_windows(&self, harness: &str) {
        self.db
            .delete_meta(&Self::windows_key(harness), None)
            .report("forget the limit windows");
    }

    /// `GET /api/provider-limits`.
    pub fn provider_limits(&self) -> Value {
        let german = self.language() != "Englisch";
        let held = self.limited_programs();
        let providers: Vec<Value> = PROGRAMS
            .iter()
            .map(|harness| {
                let windows: Vec<Value> = self
                    .limit_windows(harness)
                    .iter()
                    .map(|w| {
                        json!({"kind": w.kind, "label": w.label(german),
                               "usedPercent": w.used_percent, "resetsAt": w.resets_at})
                    })
                    .collect();
                json!({"harness": harness, "windows": windows,
                       "limitedUntil": held.get(*harness)})
            })
            .collect();
        json!({ "providers": providers })
    }

    /// The next signed-in program that has room, with a model about as strong. Blocking: it asks
    /// the programs for their sign-in and their models.
    pub fn next_offer(&self, bot: &Bot) -> Option<Value> {
        let mut auth = self.harnesses_auth_known();
        // Unit tests never ask the programs installed on the machine that runs them.
        if auth["cached"] != true && !cfg!(test) {
            auth = self.harnesses_auth();
        }
        self.add_key_state(&mut auth);
        self.offer_from(bot, &auth)
    }

    /// `next_offer` with the sign-in states `auth` (`GET /harnesses/auth`).
    fn offer_from(&self, bot: &Bot, auth: &Value) -> Option<Value> {
        let held = self.limited_programs();
        for program in next_programs(&bot.harness) {
            let signed_in = auth["harnesses"].as_array().is_some_and(|list| {
                list.iter()
                    .any(|a| a["id"] == program && a["state"] == "ok")
            });
            let full: Vec<Window> = self
                .limit_windows(program)
                .into_iter()
                .filter(|w| w.used_percent >= 100.0)
                .collect();
            if !signed_in || held.contains_key(program) || full.iter().any(|w| w.scope.is_empty()) {
                continue;
            }
            let Some(adapter) = adapters::get(program) else {
                continue;
            };
            let home = self.status_home(program);
            let Ok(mut models) = adapter.models(&self.pc, home.as_deref()) else {
                continue;
            };
            // A full window of one model family takes only that family out.
            models.retain(|m| {
                let id = m.id.to_lowercase();
                !full.iter().any(|w| id.contains(&w.scope.to_lowercase()))
            });
            if let Some(offer) = offer(bot, program, &models) {
                return Some(offer);
            }
        }
        None
    }

    /// Puts the offer on the limit line `line`, unless the wait is over by then.
    pub(crate) fn offer_next(self: &Arc<Self>, bot: Bot, line: i64, until: i64) {
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let Some(next) = app.next_offer(&bot) else {
                return;
            };
            // Its own limit: another Orbi may wait longer for the same program.
            if !app.limit_ends_at(&bot.id, until) {
                return;
            }
            app.update_card(line, |card| {
                card["next"] = next.clone();
                true
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, efforts: &[&str]) -> ModelOption {
        ModelOption {
            id: id.into(),
            label: String::new(),
            efforts: efforts.iter().map(|e| (*e).into()).collect(),
            aliases: vec![],
        }
    }

    #[test]
    fn claude_reports_a_window_only_with_a_number_or_a_refusal() {
        let info = json!({"status":"allowed","rateLimitType":"five_hour","utilization":0.42,"resetsAt":1_800_000_000});
        let w = claude_window(&info).unwrap();
        assert_eq!((w.kind.as_str(), w.used_percent), ("session", 42.0));
        assert_eq!(w.resets_at, Some(1_800_000_000_000));
        let over = json!({"rateLimitType":"five_hour","utilization":1.02});
        assert_eq!(claude_window(&over).unwrap().used_percent, 100.0);
        let info = json!({"status":"allowed","rateLimitType":"seven_day"});
        assert_eq!(claude_window(&info), None);
        let info = json!({"status":"rejected","rateLimitType":"seven_day_opus"});
        let w = claude_window(&info).unwrap();
        assert_eq!((w.scope.as_str(), w.used_percent), ("Opus", 100.0));
    }

    #[test]
    fn codex_reports_both_windows_from_its_session_file() {
        let home = std::env::temp_dir().join(format!("orbit-limits-{}", crate::short_id()));
        let day = home.join(".codex/sessions/2026/12/27");
        std::fs::create_dir_all(&day).unwrap();
        let line = json!({"type":"event_msg","payload":{"type":"token_count","rate_limits":{
            "primary":{"used_percent":45.0,"window_minutes":300,"resets_at":1_900_000_000},
            "secondary":{"used_percent":8.0,"window_minutes":10080,"resets_at":1_900_500_000}}}});
        std::fs::write(
            day.join("rollout-2026-12-27T10-00-00-abc.jsonl"),
            format!("{line}\n{{\"type\":\"other\"}}\n"),
        )
        .unwrap();
        let windows = codex_from_home(&home, "abc", 0);
        assert_eq!(
            windows.iter().map(|w| w.kind.as_str()).collect::<Vec<_>>(),
            ["session", "week"]
        );
        assert_eq!(windows[0].used_percent, 45.0);
        assert!(codex_from_home(&home, "xyz", 0).is_empty());
        std::fs::remove_dir_all(home).ok();
    }

    #[test]
    fn the_next_model_is_about_as_strong() {
        let codex = [
            model("gpt-6.2-astra", &[]),
            model("gpt-6.2-sol", &[]),
            model("gpt-6-luna", &[]),
        ];
        let pick = |current| similar_model(Some(current), &codex).unwrap().id.clone();
        assert_eq!(pick("claude-opus-5-6[1m]"), "gpt-6.2-astra");
        assert_eq!(pick("claude-sonnet-5-6"), "gpt-6.2-sol");
        assert_eq!(pick("claude-haiku-5-5"), "gpt-6-luna");
        assert_eq!(next_programs("claude"), ["codex", "antigravity", "cursor"]);
        assert_eq!(next_programs("cursor"), ["claude", "codex", "antigravity"]);
    }

    #[tokio::test]
    async fn only_a_signed_in_program_with_room_is_offered() {
        let app = crate::runner::test_app();
        let mut bot = app.db.create_bot("Orbi", None, "codex", None, None, true);
        bot.model = Some("gpt-6.2-astra".into());
        let auth = |state: &str| json!({"harnesses":[{"id":"claude","state":state}]});
        assert_eq!(app.offer_from(&bot, &auth("login")), None);
        let offer = app.offer_from(&bot, &auth("ok")).unwrap();
        assert_eq!(offer["harness"], "claude");
        assert_eq!(tier(offer["model"].as_str().unwrap()), 3);
        assert!(
            offer["label"]
                .as_str()
                .unwrap()
                .starts_with("Claude Code · ")
        );
        app.note_limit_windows(
            "claude",
            &[Window {
                kind: "session".into(),
                scope: String::new(),
                used_percent: 100.0,
                resets_at: None,
                seen_at: 0,
            }],
        );
        assert_eq!(app.offer_from(&bot, &auth("ok")), None, "claude is full");
    }

    #[tokio::test]
    async fn old_windows_end_and_a_full_family_only_takes_its_models() {
        let app = crate::runner::test_app();
        let window = |kind: &str, scope: &str| Window {
            kind: kind.into(),
            scope: scope.into(),
            used_percent: 100.0,
            resets_at: None,
            seen_at: 0,
        };
        app.note_limit_windows("claude", &[window("week", "Opus")]);
        let mut bot = app.db.create_bot("Orbi", None, "codex", None, None, true);
        bot.model = Some("gpt-6.2-astra".into());
        let auth = json!({"harnesses":[{"id":"claude","state":"ok"}]});
        let offer = app.offer_from(&bot, &auth).unwrap();
        assert!(
            !offer["model"].as_str().unwrap().contains("opus"),
            "{offer}"
        );
        // A new sign-in forgets what the old account said.
        app.after_login("claude");
        assert!(app.limit_windows("claude").is_empty());
        // Without a reset time a window ends a period after it was seen.
        let old = Window {
            seen_at: crate::db::now() - 6 * 3_600_000,
            ..window("session", "")
        };
        app.db
            .set_meta(
                "limit_windows:claude",
                &json!({"session:": old}).to_string(),
            )
            .unwrap();
        assert!(app.limit_windows("claude").is_empty());
    }

    #[tokio::test]
    async fn windows_of_an_ended_period_are_forgotten() {
        let app = crate::runner::test_app();
        let window = |resets_at| Window {
            kind: "session".into(),
            scope: String::new(),
            used_percent: 80.0,
            resets_at: Some(resets_at),
            seen_at: 0,
        };
        app.note_limit_windows("codex", &[window(1)]);
        assert!(app.limit_windows("codex").is_empty());
        app.note_limit_windows("codex", &[window(crate::db::now() + 60_000)]);
        let all = app.provider_limits();
        let codex = &all["providers"][1];
        assert_eq!(codex["windows"][0]["usedPercent"], 80.0);
        assert_eq!(all["providers"][0]["windows"], json!([]));
    }
}
