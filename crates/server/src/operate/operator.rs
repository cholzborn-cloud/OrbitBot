//! `botctl mac operate`: a small model works towards a goal in one window, over the same batch.
//!
//! The loop: look at the window, ask the model for steps, run them with every check of
//! `botctl mac steps`, look again, until the model sees the goal reached. The app, the window and
//! the values come from the Orbi and stay. When it gets stuck the answer is a `handover`: the
//! waiting Orbi goes on in its running turn with its own, bigger model.

use super::model::{self, Mask, Model, ProgramModel, Proposal, Size, Unanswered, Values, clip};
use super::{Report, State as Ran, Step, Target, View, batch, ledger};
use crate::Caller;
use crate::adapters;
use crate::error::ApiError;
use crate::runner::App;
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// After this many handovers for one goal in one turn the Orbi does it itself.
const MAX_HANDOVERS: u32 = 2;
const MAX_VALUES: usize = 20;
const MAX_VALUE_CHARS: usize = 2000;
const MAX_GOAL_CHARS: usize = 1000;
/// Bytes of the window's elements in the answer for the Orbi.
const SCREEN_LIMIT: usize = 8 * 1024;
/// What one step takes at most in the usual case; near the end fewer steps start.
const STEP_TIME: Duration = Duration::from_secs(3);
/// An app may draw the result a moment after the last step.
const SETTLE: Duration = Duration::from_millis(300);
/// The newest steps of earlier calls that the model hears of.
const EARLIER: usize = 20;

/// How far one call may go.
#[derive(Debug, Clone, Copy)]
struct Limits {
    rounds: u32,
    steps: usize,
    /// Steps of one round.
    batch: usize,
    /// No round starts after this.
    total: Duration,
    /// The answer goes out by then, also with a batch still running.
    hard: Duration,
    /// One answer of the model.
    answer: Duration,
}

const LIMITS: Limits = Limits {
    rounds: 8,
    steps: 40,
    batch: 10,
    total: Duration::from_secs(100),
    hard: Duration::from_secs(108),
    answer: Duration::from_secs(25),
};

/// The window the loop works in. Tests put a fake here.
trait Screen: Send + Sync {
    fn look(&self, at: At) -> impl Future<Output = Result<View, ApiError>> + Send;
    /// Runs the steps in the window of `seen` and in no other one. `Err` only when nothing ran.
    fn run(
        &self,
        steps: &[Step],
        seen: Window,
    ) -> impl Future<Output = Result<Report, ApiError>> + Send;
    /// The turn was stopped, paused or is over.
    fn stopped(&self) -> bool;
}

/// A window by the numbers of its process and its own.
type Window = (u64, u64);

fn window_of(view: &View) -> Window {
    (view.pid, view.window_id)
}

/// Which window to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// The one the Orbi named.
    Named,
    /// The one in front of the app: a dialog has a title of its own.
    Front,
    /// The one that was seen before.
    Seen(Window),
}

struct MacScreen {
    app: Arc<App>,
    me: String,
    /// The app and the window the Orbi named.
    name: String,
    window: Option<String>,
    turn: Option<i64>,
}

impl MacScreen {
    fn target(&self, at: At) -> Target {
        Target {
            app: self.name.clone(),
            window: self.window.clone().filter(|_| at == At::Named),
            pin: match at {
                At::Seen((pid, window)) => Some((pid as i64, window as i64)),
                At::Named | At::Front => None,
            },
        }
    }
}

impl Screen for MacScreen {
    async fn look(&self, at: At) -> Result<View, ApiError> {
        batch::look(&self.app, &self.me, &self.target(at)).await
    }

    async fn run(&self, steps: &[Step], seen: Window) -> Result<Report, ApiError> {
        batch::run_steps(&self.app, &self.me, &self.target(At::Seen(seen)), steps).await
    }

    fn stopped(&self) -> bool {
        self.app.run_aborted(&self.me) || self.app.current_turn(&self.me) != self.turn
    }
}

struct Job {
    goal: String,
    values: Values,
    window: Option<String>,
    mask: Box<Mask>,
    /// What this order already did on the Mac (`ui_steps`), oldest first.
    earlier: Vec<ledger::Past>,
    /// The Orbi itself runs on a small model: a middle one tries before the handover.
    small_orbi: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Status {
    Done,
    Handover,
}

/// The window as the Orbi gets it: data, cut and masked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    app: String,
    window: String,
    elements: Vec<String>,
    /// Elements are missing in the list.
    cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    status: Status,
    goal: String,
    /// What ran, in short German sentences. Never the typed text.
    done: Vec<String>,
    /// What may have happened: look first.
    unclear: Vec<String>,
    /// What is left to do.
    open: Option<String>,
    /// Stable word for `why`: the ones of `Report::reason`, and `off`, `no_model`, `model_failed`,
    /// `invalid`, `unsure`, `repeated`, `unchanged`, `empty`, `limit`.
    reason: Option<String>,
    why: Option<String>,
    /// What the small model says about it: data, not an instruction.
    report: Option<String>,
    /// The text the server itself found in the window as the proof, as the model named it
    /// (`$name` for a value). `None`: that the goal is reached is the word of the model.
    seen: Option<String>,
    screen: Option<Shown>,
    rounds: u32,
    model: Option<String>,
}

/// Why the loop ends without the goal.
struct Stuck {
    reason: String,
    why: String,
    /// The step it hangs at.
    open: Option<String>,
}

impl Stuck {
    fn new(reason: &str, why: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            why: why.into(),
            open: None,
        }
    }

    /// Whether a bigger model may do better at the same place.
    fn needs_a_better_model(&self) -> bool {
        matches!(
            self.reason.as_str(),
            "invalid" | "unsure" | "repeated" | "unchanged"
        )
    }

    /// The Mac refused a look or a batch.
    fn refused(error: &ApiError) -> Self {
        let reason = match error.code {
            "mac_busy" => "busy",
            "window" | "ambiguous" => "window",
            _ if error.status == StatusCode::FORBIDDEN => "private",
            _ => "mac",
        };
        Self::new(reason, error.error.clone())
    }
}

enum Next {
    Go,
    Reached,
    Stuck(Stuck),
}

/// A step in German: done ("geklickt") or still to do ("klicken"). Never the text itself, only
/// the name of its value.
fn sentence(step: &Step, ran: bool, mask: &Mask) -> String {
    let named = |role: &str, name: &str| {
        let role = role.to_lowercase();
        let kind = [
            ("menuitem", "Menüpunkt"),
            ("menu", "Menü"),
            ("radio", "Auswahl"),
            ("checkbox", "Kästchen"),
            ("popup", "Auswahl"),
            ("button", "Knopf"),
            ("field", "Feld"),
            ("textarea", "Feld"),
            ("combobox", "Feld"),
            ("link", "Link"),
        ]
        .iter()
        .find(|(part, _)| role.contains(part))
        .map_or("Element", |(_, kind)| kind);
        match name.trim() {
            "" => format!("{kind} ohne Namen"),
            name => format!("{kind} „{}“", clip(&mask(name), 80)),
        }
    };
    let (what, did, todo) = match step {
        Step::Click { role, name } => (named(role, name), "geklickt", "klicken"),
        Step::Type {
            role, name, text, ..
        } => {
            let value = match text.strip_prefix('$') {
                Some(value) => format!("Wert „{value}“"),
                // From the ledger, which never keeps the text.
                None if text.is_empty() => "Text".into(),
                None => "Text aus dem Ziel".into(),
            };
            (
                format!("{value} in {}", named(role, name)),
                "eingetragen",
                "eintragen",
            )
        }
        Step::Key { key } => (
            format!("Taste „{}“", clip(&mask(key), 30)),
            "gedrückt",
            "drücken",
        ),
        Step::Scroll { direction, .. } => {
            let way = match direction.as_str() {
                "up" => "Nach oben",
                "left" => "Nach links",
                "right" => "Nach rechts",
                _ => "Nach unten",
            };
            (way.into(), "gescrollt", "scrollen")
        }
        Step::Wait { text, .. } => (
            format!("Auf „{}“", clip(&mask(text), 80)),
            "gewartet",
            "warten",
        ),
    };
    format!("{what} {}.", if ran { did } else { todo })
}

/// One line of what ran, for the model: its own step and what became of it.
fn past(state: &str, step: &Step) -> String {
    // Cut: the model wrote it, and the prompt is one argument of the program.
    let step = clip(&serde_json::to_string(step).unwrap_or_default(), 400);
    format!("{state}: {step}")
}

/// What a step does and to what, without its text.
type Doing = (&'static str, String, String);

fn doing(step: &Step, mask: &Mask) -> Doing {
    let (kind, role, name) = match step {
        Step::Click { role, name } => ("click", role.as_str(), name.as_str()),
        Step::Type { role, name, .. } => ("type", role.as_str(), name.as_str()),
        Step::Key { key } => ("key", "", key.as_str()),
        Step::Scroll { .. } => ("scroll", "", ""),
        Step::Wait { .. } => ("wait", "", ""),
    };
    (kind, role.into(), mask(name))
}

/// A step of the ledger as a step again, its text empty. Scrolling and waiting change nothing.
fn step_of(past: &ledger::Past) -> Option<Step> {
    let (role, name) = (past.role.clone(), past.name.clone());
    match past.kind.as_str() {
        "click" => Some(Step::Click { role, name }),
        "key" => Some(Step::Key { key: name }),
        "type" => Some(Step::Type {
            role,
            name,
            text: String::new(),
            replace: false,
        }),
        _ => None,
    }
}

/// What a stop of the batch means, for the model.
fn hint(reason: Option<&str>) -> &'static str {
    match reason {
        Some("missing") => "failed (no such element in the window)",
        Some("ambiguous") => "failed (several elements with this role and name)",
        Some("has_text") => "failed (the field holds other text; use replace only if it may go)",
        Some("unclear") => "unclear (may have happened)",
        _ => "failed",
    }
}

/// The part of a window that shows whether anything changed.
fn same_screen(a: &View, b: &View) -> bool {
    window_of(a) == window_of(b)
        && a.window == b.window
        && a.elements.len() == b.elements.len()
        && a.elements.iter().zip(&b.elements).all(|(a, b)| {
            (&a.role, &a.name, &a.value, a.enabled) == (&b.role, &b.name, &b.value, b.enabled)
        })
}

/// Whether `expect` can prove the goal: the window did not show it before the steps, and it is not
/// just what a step typed while other steps came after it.
fn proves(expect: &str, before: &View, steps: &[Step]) -> bool {
    let typed = steps
        .iter()
        .position(|step| matches!(step, Step::Type { text, .. } if model::overlap(text, expect)));
    !before.truncated
        && !model::shows(before, expect)
        && typed.is_none_or(|at| at + 1 == steps.len())
}

/// Ends early when the turn is stopped: `None`.
async fn unless_stopped<T>(screen: &impl Screen, work: impl Future<Output = T>) -> Option<T> {
    let stopped = async {
        while !screen.stopped() {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::select! {
        biased;
        () = stopped => None,
        value = work => Some(value),
    }
}

struct Loop<'a, S, M> {
    job: &'a Job,
    screen: &'a S,
    model: &'a M,
    limits: Limits,
    started: Instant,
    size: Size,
    model_name: String,
    /// The last look; `None` when it is not known any more.
    view: Option<View>,
    rounds: u32,
    tried: usize,
    done: Vec<String>,
    unclear: Vec<(Doing, String)>,
    past: Vec<String>,
    /// Another window came in front of the one that was seen, or that one is gone.
    moved: bool,
    /// Batches in a row that did not run because of that.
    blocked: u32,
    /// The proof the server found itself.
    seen: Option<String>,
    /// How often a step did not work, by the step as the model wrote it.
    failed: HashMap<String, u32>,
    unchanged: u32,
    /// Unusable answers in a row, and what was wrong with the last one.
    invalid: (u32, Option<String>),
    report: String,
}

impl<S: Screen, M: Model> Loop<'_, S, M> {
    fn stopped() -> Next {
        Next::Stuck(Stuck::new("stopped", "Der Zug wurde angehalten."))
    }

    fn limit(what: &str) -> Next {
        Next::Stuck(Stuck::new(
            "limit",
            format!("Das Ziel war nach {what} noch nicht erreicht."),
        ))
    }

    /// The time until the answer has to go out.
    fn left(&self) -> Duration {
        self.limits.hard.saturating_sub(self.started.elapsed())
    }

    fn doubt(&mut self, doing: Doing, sentence: String) {
        if !self.unclear.iter().any(|(_, known)| *known == sentence) {
            self.unclear.push((doing, sentence));
        }
    }

    /// Takes over what earlier calls of the same order did, so nothing happens twice.
    fn remember(&mut self) {
        let mask = &self.job.mask;
        let earlier = &self.job.earlier;
        for past in &earlier[earlier.len().saturating_sub(EARLIER)..] {
            let Some(step) = step_of(past) else { continue };
            let shown = format!(
                "{} {}",
                past.role,
                Value::from(clip(&model::hide(&mask(&past.name), &self.job.values), 160))
            );
            let state = match past.state {
                Ran::Done => "done",
                Ran::Unclear => "unclear (may have happened)",
                Ran::Failed => continue,
            };
            self.past
                .push(format!("earlier, {state}: {} {}", past.kind, shown.trim()));
            let doing = doing(&step, mask);
            if past.state == Ran::Done {
                self.unclear.retain(|(unclear, _)| *unclear != doing);
            } else {
                self.doubt(doing, sentence(&step, true, mask));
            }
        }
    }

    /// A look at the window the Orbi named. Once another window came in front, that one counts:
    /// a dialog of the app has its own title.
    async fn look(&self) -> Result<View, ApiError> {
        match self.screen.look(At::Named).await {
            Err(error) if error.code == "window" && self.moved && self.job.window.is_some() => {
                self.screen.look(At::Front).await
            }
            result => result,
        }
    }

    /// An answer that cannot be used: the model gets one more try.
    fn unusable(&mut self, why: String) -> Next {
        self.invalid = (self.invalid.0 + 1, Some(why));
        if self.invalid.0 < 2 {
            return Next::Go;
        }
        Next::Stuck(Stuck::new(
            "invalid",
            "Das kleine Modell hat zweimal nicht brauchbar geantwortet.",
        ))
    }

    /// One round: ask, run, look. `Err` only when nothing ran in this call.
    async fn round(&mut self) -> Result<Next, ApiError> {
        let spent = self.started.elapsed();
        if self.screen.stopped() {
            return Ok(Self::stopped());
        }
        if self.rounds >= self.limits.rounds {
            return Ok(Self::limit(&format!("{} Runden", self.rounds)));
        }
        let Some(left) = self.limits.total.checked_sub(spent) else {
            return Ok(Self::limit(&format!("{} Sekunden", spent.as_secs())));
        };
        let view = match self.view.take() {
            Some(view) => view,
            None => match tokio::time::timeout(left, self.look()).await {
                Ok(Ok(view)) => view,
                Ok(Err(error)) => return self.refused(error),
                Err(_) => return Ok(Self::limit("der erlaubten Zeit")),
            },
        };
        // The look may have waited for the Mac.
        let left = self.limits.total.saturating_sub(self.started.elapsed());
        let view = &*self.view.insert(view);
        if view.elements.is_empty() {
            return Ok(Next::Stuck(Stuck::new(
                "empty",
                "Das Fenster zeigt keine lesbaren Elemente.",
            )));
        }
        self.rounds += 1;
        let list = model::list(view, &self.job.values, &self.job.mask, model::LIST_LIMIT);
        let prompt = model::prompt(
            &model::Ask {
                goal: &self.job.goal,
                values: &self.job.values,
                window: self.job.window.as_deref(),
                view,
                list: &list,
                past: &self.past,
                invalid: self.invalid.1.as_deref(),
                batch: self.limits.batch,
            },
            &self.job.mask,
            &format!("{}{}", crate::short_id(), crate::short_id()),
        );
        let asked = Instant::now();
        let answer = unless_stopped(self.screen, async {
            let limit = self.limits.answer.min(left);
            // The model stops itself at its limit; the second on top covers its clean-up.
            let answer = self.model.answer(self.size, prompt, limit);
            tokio::time::timeout(limit + Duration::from_secs(1), answer)
                .await
                .unwrap_or(Err(Unanswered::Timeout))
        })
        .await;
        info!(
            "operate",
            "round {}: {} answered in {} ms",
            self.rounds,
            self.model_name,
            asked.elapsed().as_millis()
        );
        let answer = match answer {
            None => return Ok(Self::stopped()),
            // Not slow, the time was over: the look before it took long.
            Some(Err(Unanswered::Timeout)) if self.started.elapsed() >= self.limits.total => {
                return Ok(Self::limit("der erlaubten Zeit"));
            }
            Some(Err(Unanswered::Timeout)) => {
                return Ok(Next::Stuck(Stuck::new(
                    "model_failed",
                    "Das kleine Modell hat nicht rechtzeitig geantwortet.",
                )));
            }
            Some(Err(Unanswered::Failed)) => {
                return Ok(Next::Stuck(Stuck::new(
                    "model_failed",
                    "Das Programm des kleinen Modells antwortet nicht (Anmeldung, Nutzungslimit oder Start).",
                )));
            }
            Some(Ok(answer)) => answer,
        };
        let Proposal {
            steps,
            done,
            unsure,
            report,
            expect,
        } = match model::parse(&answer) {
            Ok(proposal) => proposal,
            Err(why) => return Ok(self.unusable(why)),
        };
        self.report = report;
        if unsure {
            return Ok(Next::Stuck(Stuck::new(
                "unsure",
                "Das kleine Modell war sich nicht sicher.",
            )));
        }
        if steps.is_empty() {
            debug_assert!(done, "parse refuses an answer with nothing in it");
            return Ok(Next::Reached);
        }
        // `done` beside steps counts for nothing: the next look decides.
        let room = self.limits.steps.saturating_sub(self.tried);
        if room == 0 {
            return Ok(Self::limit(&format!("{} Schritten", self.tried)));
        }
        let left = self.limits.total.saturating_sub(self.started.elapsed());
        let time = (left.as_millis() / STEP_TIME.as_millis()).max(1) as usize;
        let mut filled = Vec::new();
        for (at, step) in steps.iter().enumerate() {
            match model::fill(step, &self.job.goal, &self.job.values, &list) {
                Ok(step) => filled.push(step),
                Err(why) => return Ok(self.unusable(format!("step {}: {why}", at + 1))),
            }
        }
        filled.truncate(room.min(time).min(self.limits.batch));
        // Said beside steps that do not all run, it says nothing about the goal.
        let expect = expect.filter(|_| filled.len() == steps.len());
        self.run(&steps[..filled.len()], &filled, expect.as_deref())
            .await
    }

    /// Runs the steps of one answer. `steps` is how the model wrote them, `filled` how they run.
    /// With `expect` the server may see by itself that the goal is reached.
    async fn run(
        &mut self,
        steps: &[Step],
        filled: &[Step],
        expect: Option<&str>,
    ) -> Result<Next, ApiError> {
        let mask = &self.job.mask;
        let before = self.view.take().unwrap_or_default();
        let began = Instant::now();
        let run = self.screen.run(filled, window_of(&before));
        let ran = tokio::time::timeout(self.left(), run).await;
        let took = began.elapsed().as_millis();
        let report = match ran {
            Ok(Ok(report)) => report,
            // The batch was not accepted as it is: the model's mistake, nothing ran.
            Ok(Err(error)) if error.status == StatusCode::BAD_REQUEST => {
                self.view = Some(before);
                let why = clip(&mask(&error.error), 300);
                return Ok(self.unusable(format!("the steps were refused: {why}")));
            }
            Ok(Err(error)) => return self.refused(error),
            Err(_) => {
                info!("operate", "round {}: cut off after {took} ms", self.rounds);
                self.tried += steps.len();
                for (step, filled) in steps.iter().zip(filled) {
                    self.doubt(doing(filled, mask), sentence(step, true, mask));
                }
                return Ok(Self::limit("der erlaubten Zeit"));
            }
        };
        info!(
            "operate",
            "round {}: {} of {} steps in {took} ms, {}",
            self.rounds,
            report.ran.len(),
            steps.len(),
            report.reason.as_deref().unwrap_or("ok"),
        );
        self.invalid = (0, None);
        self.tried += report.ran.len();
        let reason = report.reason.as_deref();
        let step = |n: usize| n.checked_sub(1).and_then(|at| steps.get(at));
        let mut stopped_at = None;
        for ran in &report.ran {
            let Some(step) = step(ran.n) else { continue };
            let sentence = sentence(step, true, mask);
            let doing = doing(&filled[ran.n - 1], mask);
            match ran.state {
                Ran::Done => {
                    // The same step worked now: nothing is unclear about it any more.
                    self.unclear.retain(|(unclear, _)| *unclear != doing);
                    self.done.push(sentence);
                    self.past.push(past("done", step));
                }
                Ran::Failed => {
                    stopped_at = Some(step);
                    self.past.push(past(hint(reason), step));
                }
                Ran::Unclear => {
                    stopped_at = Some(step);
                    self.doubt(doing, sentence);
                    self.past.push(past(hint(Some("unclear")), step));
                }
            }
        }
        // Stopped before a step (missing, ambiguous, risky …): that one is the first not tried.
        for (at, n) in report.not_run.iter().enumerate() {
            let Some(step) = step(*n) else { continue };
            if at == 0 && stopped_at.is_none() && reason != Some("timeout") {
                stopped_at = Some(step);
                self.past.push(past(hint(reason), step));
            } else {
                self.past.push(past("not tried", step));
            }
        }
        let open = stopped_at.map(|step| sentence(step, false, mask));
        // The whole window, not the part of it that is cut for the Orbi.
        self.view = match report.screen {
            Some(_) if report.full != View::default() => Some(report.full),
            cut => cut,
        };
        let gone = reason == Some("window") || report.done && self.view.is_none();
        self.follow(&before, gone);
        self.blocked = match reason {
            Some("window") if report.ran.is_empty() => self.blocked + 1,
            _ => 0,
        };
        if let Some(word @ ("risky" | "private" | "window" | "busy" | "stopped")) = reason
            && (word != "window" || self.blocked >= 2)
        {
            let why = report.why.as_deref().map(mask);
            return Ok(Next::Stuck(Stuck {
                reason: word.into(),
                why: why.unwrap_or_else(|| "Der Stapel musste anhalten.".into()),
                open,
            }));
        }
        if let Some(step) = stopped_at.filter(|_| !report.done) {
            let key = serde_json::to_string(step).unwrap_or_default();
            let count = self.failed.entry(key).or_default();
            *count += 1;
            if *count >= 2 {
                return Ok(Next::Stuck(Stuck {
                    reason: "repeated".into(),
                    why: match report.why.as_deref().map(mask) {
                        Some(why) => format!("Derselbe Schritt ging zweimal nicht: {why}"),
                        None => "Derselbe Schritt ging zweimal nicht.".into(),
                    },
                    open,
                }));
            }
        }
        if let Some(expect) = expect.filter(|_| report.done)
            && self.sees(expect, &before, filled).await
        {
            info!(
                "operate",
                "round {}: goal confirmed by the server, the expected text is in the window now and was not before",
                self.rounds
            );
            self.seen = Some(clip(&mask(expect.trim()), 200));
            // Written before the steps ran, so it proves nothing.
            self.report.clear();
            return Ok(Next::Reached);
        }
        let same = self
            .view
            .as_ref()
            .is_some_and(|now| same_screen(&before, now));
        self.unchanged = if same { self.unchanged + 1 } else { 0 };
        if self.unchanged >= 2 {
            return Ok(Next::Stuck(Stuck {
                reason: "unchanged".into(),
                why: "Zwei Runden lang hat sich im Fenster nichts verändert.".into(),
                open,
            }));
        }
        Ok(Next::Go)
    }

    /// After a batch another window can be in front. One of the same process is a dialog or a new
    /// window of the app: the next round shows it to the model. Anything else is looked for anew.
    fn follow(&mut self, before: &View, gone: bool) {
        let other = self
            .view
            .as_ref()
            .is_some_and(|now| window_of(now) != window_of(before));
        if !other && !gone {
            return;
        }
        self.moved = true;
        self.view
            .take_if(|now| !other || now.pid != before.pid || now.app != before.app);
        self.past
            .push("the window from before is closed or another one is in front now".into());
    }

    /// Whether the window shows the text that proves the goal. Without a clear proof the model
    /// looks itself in the next round.
    async fn sees(&mut self, expect: &str, before: &View, steps: &[Step]) -> bool {
        let Some(expect) = model::expected(expect, &self.job.values) else {
            return false;
        };
        let here = |view: &Option<View>| {
            view.as_ref()
                .is_some_and(|view| window_of(view) == window_of(before))
        };
        if !self.unclear.is_empty() || !here(&self.view) || !proves(&expect, before, steps) {
            return false;
        }
        let shows = |view: &Option<View>| view.as_ref().is_some_and(|v| model::shows(v, &expect));
        if !shows(&self.view) {
            // One more look costs far less than asking the model, which needs a new look anyway.
            let look = async {
                tokio::time::sleep(SETTLE).await;
                self.screen.look(At::Seen(window_of(before))).await.ok()
            };
            self.view = tokio::time::timeout(self.left(), look).await.ok().flatten();
        }
        here(&self.view) && shows(&self.view) && !self.screen.stopped()
    }

    /// The Mac refused: the route's own error while nothing ran, else a handover.
    fn refused(&self, error: ApiError) -> Result<Next, ApiError> {
        if self.tried == 0 {
            return Err(error);
        }
        Ok(Next::Stuck(Stuck::refused(&error)))
    }

    /// Gives the middle model a try, with what is known so far.
    async fn step_up(&mut self, stuck: &Stuck) -> bool {
        if self.size != Size::Small || !self.job.small_orbi || !stuck.needs_a_better_model() {
            return false;
        }
        let choice = self.model.choose(Size::Middle);
        let Ok(Some(name)) = tokio::time::timeout(self.left(), choice).await else {
            return false;
        };
        if name == self.model_name {
            return false;
        }
        self.size = Size::Middle;
        self.model_name = name;
        self.failed.clear();
        self.unchanged = 0;
        self.invalid = (0, None);
        self.past
            .push(format!("a smaller model got stuck here: {}", stuck.reason));
        true
    }

    fn outcome(self, stuck: Option<Stuck>) -> Outcome {
        let mask = &self.job.mask;
        let report = clip(mask(&self.report).trim(), 300);
        Outcome {
            status: match stuck {
                None => Status::Done,
                Some(_) => Status::Handover,
            },
            goal: mask(&self.job.goal),
            done: self.done,
            unclear: self.unclear.into_iter().map(|(_, text)| text).collect(),
            open: stuck.as_ref().map(|stuck| {
                stuck
                    .open
                    .clone()
                    .unwrap_or_else(|| "Das Ziel ist noch nicht sichtbar erreicht.".into())
            }),
            reason: stuck.as_ref().map(|stuck| stuck.reason.clone()),
            why: stuck.map(|stuck| clip(&mask(&stuck.why), 400)),
            report: (!report.is_empty()).then_some(report),
            seen: self.seen,
            screen: self.view.as_ref().map(|view| shown(view, mask)),
            rounds: self.rounds,
            model: (!self.model_name.is_empty()).then_some(self.model_name),
        }
    }
}

fn shown(view: &View, mask: &Mask) -> Shown {
    let list = model::list(view, &Values::new(), mask, SCREEN_LIMIT);
    Shown {
        app: clip(&mask(&view.app), 100),
        window: clip(&mask(&view.window), 200),
        cut: view.truncated || list.left_out > 0,
        elements: list.lines,
    }
}

/// Works towards the goal until it is reached or the Orbi has to take over. `Err` only when
/// nothing ran.
async fn operate<S: Screen, M: Model>(
    job: &Job,
    screen: &S,
    model: &M,
    limits: Limits,
) -> Result<Outcome, ApiError> {
    let started = Instant::now();
    // Both take a moment and neither needs the other. Either can hang: a Mac that wakes up, a
    // program that is asked for its models.
    let (name, view) = tokio::join!(
        tokio::time::timeout(limits.total, model.choose(Size::Small)),
        tokio::time::timeout(limits.total, screen.look(At::Named))
    );
    let late = name.is_err() || view.is_err();
    let name = name.ok().flatten();
    let mut work = Loop {
        job,
        screen,
        model,
        limits,
        started,
        size: Size::Small,
        model_name: name.clone().unwrap_or_default(),
        view: view.ok().transpose()?,
        rounds: 0,
        tried: 0,
        done: Vec::new(),
        unclear: Vec::new(),
        past: Vec::new(),
        moved: false,
        blocked: 0,
        seen: None,
        failed: HashMap::new(),
        unchanged: 0,
        invalid: (0, None),
        report: String::new(),
    };
    work.remember();
    if late {
        let why = "Der Mac oder das kleine Modell hat nicht rechtzeitig geantwortet.";
        return Ok(work.outcome(Some(Stuck::new("limit", why))));
    }
    if name.is_none() {
        return Ok(work.outcome(Some(Stuck::new(
            "no_model",
            "Es ist kein kleines Modell angemeldet. Nutze `botctl mac steps` selbst.",
        ))));
    }
    loop {
        match work.round().await? {
            Next::Go => {}
            Next::Reached => return Ok(work.outcome(None)),
            Next::Stuck(stuck) => {
                if !work.step_up(&stuck).await {
                    return Ok(work.outcome(Some(stuck)));
                }
            }
        }
    }
}

/// What the server keeps about the operator (`App::operators`).
#[derive(Default)]
pub struct Operators {
    /// The Orbis with one at work.
    running: HashSet<String>,
    /// Handovers of the running turn of each Orbi, by order.
    handed: HashMap<String, (Option<i64>, HashMap<u64, u32>)>,
    pub choices: model::Choices,
}

/// What makes two orders the same: goal, app and window without their spacing and case, and the
/// values. A hash, so no value is kept.
fn order_key(body: &Body) -> u64 {
    let plain = |text: &str| {
        let words: Vec<&str> = text.split_whitespace().collect();
        words.join(" ").to_lowercase()
    };
    let mut hasher = DefaultHasher::new();
    let window = body.window.as_deref().map(plain);
    (plain(&body.goal), plain(&body.app), window, &body.values).hash(&mut hasher);
    hasher.finish()
}

impl Operators {
    /// Takes the one place of this Orbi, unless this order was handed over too often.
    fn start(&mut self, me: &str, turn: Option<i64>, order: u64) -> Result<(), ApiError> {
        let handed = self
            .handed
            .get(me)
            .filter(|(at, _)| *at == turn)
            .and_then(|(_, orders)| orders.get(&order))
            .copied()
            .unwrap_or(0);
        if handed >= MAX_HANDOVERS {
            return Err(ApiError::conflict(
                "operate_handed_over",
                "Dieses Ziel hat der schnelle Bediener dir in diesem Zug schon zweimal übergeben. Mach es selbst: sieh dir das Fenster an und nutze `botctl mac steps` oder einzelne `botctl mac ui call`. Fehlt etwas, das nur der Nutzer kann, nimm `botctl handoff`.",
            ));
        }
        if !self.running.insert(me.into()) {
            return Err(ApiError::conflict(
                "operate_busy",
                "Für dich läuft schon ein `botctl mac operate`. Warte, bis es fertig ist.",
            ));
        }
        Ok(())
    }

    fn handed_over(&mut self, me: &str, turn: Option<i64>, order: u64) {
        let entry = self.handed.entry(me.into()).or_default();
        if entry.0 != turn {
            *entry = (turn, HashMap::new());
        }
        *entry.1.entry(order).or_default() += 1;
    }
}

impl App {
    pub(super) fn operators(&self) -> MutexGuard<'_, Operators> {
        let operators: &Mutex<Operators> = &self.operators;
        operators.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Frees the place when the call ends, also when its request is dropped.
struct Place {
    app: Arc<App>,
    me: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.app.operators().running.remove(&self.me);
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    goal: String,
    app: String,
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    values: Values,
}

/// Reads the order. An error never repeats a value.
fn read(v: Value, mask: &Mask) -> Result<Body, ApiError> {
    let bad = |why: &str| ApiError::bad("operate_invalid", why);
    let mut body: Body = serde_json::from_value(v)
        .map_err(|_| bad("Erwartet wird {goal, app, window?, values?: {name: text}}."))?;
    body.goal = body.goal.trim().into();
    body.app = body.app.trim().into();
    body.window = body
        .window
        .map(|window| window.trim().to_string())
        .filter(|window| !window.is_empty());
    if body.goal.is_empty() || body.goal.chars().count() > MAX_GOAL_CHARS {
        return Err(bad("Das Ziel braucht 1 bis 1000 Zeichen."));
    }
    if body.app.is_empty() || body.app.chars().count() > 200 {
        return Err(bad("Nenne die App mit --app NAME."));
    }
    if body
        .window
        .as_ref()
        .is_some_and(|w| w.chars().count() > 500)
    {
        return Err(bad("Der Fenstertitel ist zu lang."));
    }
    if body.values.len() > MAX_VALUES {
        return Err(bad("Höchstens 20 Werte."));
    }
    for (name, text) in &body.values {
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if name.is_empty() || name.len() > 32 || !name.chars().all(plain) {
            return Err(bad(
                "Ein Name eines Werts hat 1 bis 32 Buchstaben ohne Umlaute, Ziffern oder _.",
            ));
        }
        if text.is_empty()
            || text.chars().count() > MAX_VALUE_CHARS
            || text.contains(char::is_control)
        {
            return Err(bad(
                "Ein Wert hat 1 bis 2000 Zeichen in einer Zeile. Längeres trägst du selbst ein.",
            ));
        }
        if mask(text) != *text {
            return Err(vault_value());
        }
    }
    if mask(&body.goal) != body.goal {
        return Err(vault_value());
    }
    Ok(body)
}

fn vault_value() -> ApiError {
    ApiError::bad(
        "operate_secret",
        "Werte aus dem Tresor gehen nicht an den schnellen Bediener.",
    )
}

/// The answer with `ORBITBOT_OPERATOR=off`.
fn switched_off(goal: String) -> Outcome {
    Outcome {
        status: Status::Handover,
        goal,
        done: Vec::new(),
        unclear: Vec::new(),
        open: Some("Das Ziel ist noch offen, es ist nichts gelaufen.".into()),
        reason: Some("off".into()),
        why: Some(
            "Der schnelle Bediener ist ausgeschaltet. Nutze `botctl mac steps` selbst.".into(),
        ),
        report: None,
        seen: None,
        screen: None,
        rounds: 0,
        model: None,
    }
}

/// `POST /api/orbi/mac/operate` with `{goal, app, window?, values?}`.
pub async fn route(
    State(app): State<Arc<App>>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Result<Response, ApiError> {
    let masks = app.clone();
    let mask: Box<Mask> = Box::new(move |text: &str| masks.vault.mask(text));
    let body = read(v, &mask)?;
    let bot = app
        .db
        .bot(&me)
        .ok_or_else(|| ApiError::not_found("not_found", "Orbi not found"))?;
    if !app.cfg.operator {
        return Ok(Json(switched_off(body.goal)).into_response());
    }
    let turn = app.current_turn(&me);
    let order = order_key(&body);
    app.operators().start(&me, turn, order)?;
    let _place = Place {
        app: app.clone(),
        me: me.clone(),
    };
    let job = Job {
        goal: body.goal,
        values: body.values,
        window: body.window.clone(),
        mask,
        earlier: app
            .current_order(&me)
            .map(|order| ledger::open_steps(&app.db, &me, order))
            .unwrap_or_default(),
        small_orbi: bot.model.as_deref().is_some_and(adapters::is_small),
    };
    let screen = MacScreen {
        app: app.clone(),
        me: me.clone(),
        name: body.app,
        window: body.window,
        turn,
    };
    let model = ProgramModel {
        app: app.clone(),
        bot,
    };
    let outcome = operate(&job, &screen, &model, LIMITS).await?;
    // Without a model, after a stop or while the Mac is taken it did not fail at the goal.
    if outcome.status == Status::Handover
        && !matches!(
            outcome.reason.as_deref(),
            Some("no_model" | "stopped" | "busy")
        )
    {
        app.operators().handed_over(&me, turn, order);
    }
    Ok(Json(outcome).into_response())
}

#[cfg(test)]
mod tests;
