//! `botctl mac steps`: runs several steps in one window of the user's Mac.
//!
//! One driver call per step (`run_steps` with one step and `observe`): its answer holds the result
//! and the window afterwards, which is the look the next step is checked against. A token of the
//! driver only counts in the session that read it, so every call here names the Orbi's own.

use super::ledger::{self, Batch, Entry};
use super::{Element, Ran, Report, State, Step, Target, View, seen};
use crate::Caller;
use crate::approvals::{self, UiAct, UiElement, UiVerdict};
use crate::db::Report as _;
use crate::error::ApiError;
use crate::mac::{self, MacError};
use crate::runner::{App, lock};
use axum::Json;
use axum::extract::{Extension, State as Extract};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::time::Instant;

const MAX_STEPS: usize = 10;
const MAX_TEXT: usize = 2000;
const MAX_NAME: usize = 200;
/// The time of the steps of a batch.
const TOTAL: Duration = Duration::from_secs(60);
/// Everything together, with the wait for another batch, the first look and the last one. Whoever
/// asked gives up after about two minutes and would not get the answer.
const WHOLE: Duration = Duration::from_secs(105);
/// The longest a first look takes, with the wait for a Mac that is just reconnecting.
const LOOK: Duration = Duration::from_secs(30);
/// No step starts with less than this left: a call cut off early is unclear for nothing.
const SPARE: Duration = Duration::from_secs(5);
/// The longest one driver call may take.
const CALL: Duration = Duration::from_secs(20);
/// The same for the lists of windows and apps, which are quick.
const LIST: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(700);
const WAIT_DEFAULT: u32 = 5;
const WAIT_MAX: u32 = 10;
/// How many nodes of a window the driver reads.
const MAX_ELEMENTS: u32 = 1500;

/// Judges a step by the real element, the app and the title of the window (tests bring their own).
#[derive(Clone, Copy)]
struct Check {
    step: fn(UiAct, Option<&UiElement>, &str, &str) -> UiVerdict,
    /// The same for a key, by its name.
    key: fn(&str, Option<&UiElement>, &str, &str) -> UiVerdict,
}

const CHECK: Check = Check {
    step: approvals::ui_step,
    key: approvals::ui_key,
};

/// `POST /api/orbi/mac/steps` with `{app, window?, steps}`, or `{seen: id}` when `botctl` has the
/// answer of that batch.
pub async fn route(
    Extract(app): Extract<Arc<App>>,
    Extension(Caller(me)): Extension<Caller>,
    Json(v): Json<Value>,
) -> Result<Response, ApiError> {
    if let Some(id) = v["seen"].as_str() {
        ledger::delivered(&app.db, &me, id)?;
        return Ok(Json(json!({ "ok": true })).into_response());
    }
    let (target, steps) = parse(&v)?;
    let answer = asked(&app, &me, target, steps, CHECK).await?;
    Ok(Json(answer).into_response())
}

/// Every check a call on the Mac needs before it may look at or use this window (a connected Mac,
/// a relayed order, a private app, OrbitBot's own window, the Mac lease), then one look at it.
///
/// The codes `private`, `mac_busy`, `window` and `ambiguous` say that this window cannot be used
/// now; every other error is one of the Mac or the turn.
pub async fn look(app: &Arc<App>, me: &str, target: &Target) -> Result<View, ApiError> {
    look_within(app, me, target, LOOK).await
}

/// [`look`] for a caller with less time. When `limit` is over it fails like a Mac that does not
/// answer.
pub async fn look_within(
    app: &Arc<App>,
    me: &str,
    target: &Target,
    limit: Duration,
) -> Result<View, ApiError> {
    Ok(first_look(app, me, target, limit).await?.0)
}

/// What the locks need to know about the app of the window.
#[derive(Clone, Copy)]
struct Front {
    browser: bool,
    /// Straight on a Mac: nobody knows whether this app has a terminal in its window.
    strange: bool,
}

async fn first_look(
    app: &Arc<App>,
    me: &str,
    target: &Target,
    limit: Duration,
) -> Result<(View, Front), ApiError> {
    tokio::time::timeout(limit, checked_look(app, me, target))
        .await
        .unwrap_or_else(|_| Err(crate::mac_error(MacError::Timeout)))
}

async fn checked_look(
    app: &Arc<App>,
    me: &str,
    target: &Target,
) -> Result<(View, Front), ApiError> {
    check_target(target)?;
    crate::need_mac(app, me).await?;
    let named = json!({ "app": target.app });
    let ports = mac::own_ports(&app.cfg.mac_socket_dir, app.cfg.port).await;
    crate::refuse_own_app(approvals::ui_reaches_orbitbot(&named, &ports))?;
    refuse_private(&target.app, &[])?;
    // Using covers looking, so a relayed order asks the user once, not twice.
    app.relay_gate(me, "mac_operate", "").await?;
    take_mac(app, me)?;
    let list = json!({ "app": target.app });
    // The driver's window list has no bundle ids; the app list has, and a private app stays
    // private under a name in another language.
    let (windows, apps) = tokio::join!(call(app, "list_windows", &list, LIST), app_list(app));
    let window = pick_window(&windows.map_err(driver_error)?, target)?;
    let names =
        approvals::mac_ui_apps_of(&apps.map_err(driver_error)?, &[("pid", window.pid as i64)]);
    // Without its entry nobody can tell which app this is.
    if names.is_empty() {
        return Err(closed(&window.app, "der Mac nennt die App dahinter nicht"));
    }
    crate::refuse_own_app(approvals::ui_reaches_orbitbot(
        &json!([window.app, names]),
        &ports,
    ))?;
    refuse_private(&window.app, &names)?;
    let mut named = names.clone();
    named.push(window.app.clone());
    // Steps in a row cannot each have their card: with a rule for this app they go one by one.
    if let Some(rule) = app.app_rule(me, &named) {
        return Err(stopped_by(
            "risky",
            format!(
                "Vor jedem Schritt mit „{rule}“ wird gefragt. Nimm `botctl mac ui call`, Schritt für Schritt."
            ),
        ));
    }
    if let Some(why) = names
        .iter()
        .find_map(|name| approvals::ui_bundle_blocked(name))
    {
        return Err(closed(&window.app, why));
    }
    // Straight on a Mac these windows are a way out of the sandbox: each action asks on its own.
    if app.on_mac() && approvals::mac_escape_app(&names).is_some() {
        return Err(closed(
            &window.app,
            "damit lassen sich andere Programme starten",
        ));
    }
    let browser = is_browser(&window.app) || names.iter().any(|name| is_browser(name));
    crate::refuse_own_app(browser && names_orbitbot(&window.title))?;
    let args = read_args(me, window.pid, window.id, None);
    let view = match read_window(app, me, &args, CALL).await {
        Ok(state) => seen::parse_view(&state),
        // The Mac is gone or the driver refused to read: the first is no fault of the window.
        Err(MacError::Bridge(..)) => None,
        Err(error) => return Err(driver_error(error)),
    };
    let view = view
        .filter(|view| view.window_id == window.id)
        .ok_or_else(|| not_here(&target.app, Some(&window)))?;
    // The page may have changed since the list.
    crate::refuse_own_app(browser && names_orbitbot(&view.window))?;
    let strange = app.on_mac() && !approvals::mac_app_only_writes(&names);
    Ok((view, Front { browser, strange }))
}

/// The apps of the Mac. The locks on private apps hang on it, so it is asked twice before the
/// batch gives up.
async fn app_list(app: &App) -> Result<Value, MacError> {
    let none = json!({});
    match call(app, "list_apps", &none, LIST).await {
        Ok(apps) => Ok(apps),
        Err(_) => call(app, "list_apps", &none, LIST).await,
    }
}

/// An error of the Mac while looking. The bridge passes a failure of the driver on as 400, which
/// here would say that the steps are wrong.
fn driver_error(error: MacError) -> ApiError {
    let mut told = crate::mac_error(error);
    if told.status.is_client_error() {
        told.status = StatusCode::BAD_GATEWAY;
    }
    told
}

/// Runs the steps in order, with every check before every step, and stops at the first that may
/// not run or did not work. `Err` only when nothing ran, with status 400 when the steps are wrong.
///
/// When the caller drops this, the step that is on its way still gets its result in the ledger, and
/// no other one starts.
// used by operate::operator
pub async fn run_steps(
    app: &Arc<App>,
    me: &str,
    target: &Target,
    steps: &[Step],
) -> Result<Report, ApiError> {
    let end = Instant::now() + WHOLE;
    let turn = my_turn(me).await?;
    let (app, me) = (app.clone(), me.to_string());
    let (target, steps) = (target.clone(), steps.to_vec());
    let waits = Arc::new(());
    let caller = Arc::downgrade(&waits);
    // The caller gets the answer in the server itself, so there is nothing to deliver.
    let report = detached(async move {
        let _turn = turn;
        let order = Order {
            check: CHECK,
            hash: "",
            caller: Some(caller),
            end,
        };
        run(&app, &me, &target, &steps, order).await
    })
    .await;
    drop(waits);
    report
}

/// Runs a batch that came over the network, unless the same one ran and its answer got lost.
async fn asked(
    app: &Arc<App>,
    me: &str,
    target: Target,
    steps: Vec<Step>,
    check: Check,
) -> Result<Value, ApiError> {
    let end = Instant::now() + WHOLE;
    check_steps(app, &steps)?;
    let turn = my_turn(me).await?;
    let (app, me) = (app.clone(), me.to_string());
    detached(async move {
        let _turn = turn;
        let hash = fingerprint(&app, &target, &steps);
        if let Some(batch) = batch_of(&app, &me)
            && let Some(old) = ledger::undelivered(&app.db, &batch, &hash)?
        {
            return Ok(again(&app, &me, &target, old).await);
        }
        let order = Order {
            check,
            hash: &hash,
            caller: None,
            end,
        };
        let report = run(&app, &me, &target, &steps, order).await?;
        Ok(json!(report))
    })
    .await
}

/// A begun batch goes on when its caller is gone: a step must not be cut off between the Mac and
/// the ledger. The checks before each step stop it when the turn is over.
async fn detached<T: Send + 'static>(
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::spawn(work).await.unwrap_or_else(|_| {
        Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Der Stapel ist abgebrochen. Sieh dir das Fenster an, bevor du etwas wiederholst.",
        ))
    })
}

/// Two batches of one Orbi never mix: each read makes the tokens of the other stale. The same
/// batch sent twice at once waits here and then finds the first one's result.
async fn one_at_a_time(me: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static TURNS: Mutex<Option<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = Mutex::new(None);
    let mine = lock(&TURNS)
        .get_or_insert_default()
        .entry(me.to_string())
        .or_default()
        .clone();
    mine.lock_owned().await
}

/// [`one_at_a_time`], but only as long as there is time for a look afterwards.
async fn my_turn(me: &str) -> Result<tokio::sync::OwnedMutexGuard<()>, ApiError> {
    tokio::time::timeout(WHOLE - LOOK - SPARE, one_at_a_time(me))
        .await
        .map_err(|_| {
            stopped_by(
                "steps_busy",
                "Nichts lief: Dein letzter Stapel ist noch nicht fertig. Sieh dir gleich das Fenster an und schick dann den Rest.",
            )
        })
}

fn batch_of(app: &App, me: &str) -> Option<Batch> {
    Some(Batch {
        id: crate::hex(&crate::random_bytes(8)),
        me: me.to_string(),
        turn: app.current_turn(me)?,
        order: app.current_order(me)?,
    })
}

/// What makes two batches the same. Keyed, so a short text cannot be guessed from it.
fn fingerprint(app: &App, target: &Target, steps: &[Step]) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(app.cfg.vault_key.as_bytes())
        .expect("HMAC takes any key length");
    mac.update(json!([target, steps]).to_string().as_bytes());
    crate::hex(&mac.finalize().into_bytes())
}

/// The result of a batch that already ran, with a fresh look at the window. Nothing runs.
async fn again(app: &Arc<App>, me: &str, target: &Target, old: ledger::Undelivered) -> Value {
    let mut report = old
        .report
        .as_deref()
        .and_then(|text| serde_json::from_str::<Report>(text).ok())
        .unwrap_or_else(|| cut_off(app, &old));
    report.screen = look(app, me, target)
        .await
        .ok()
        .map(|view| present(app, &view));
    let mut answer = json!(report);
    answer["repeated"] = json!(true);
    answer
}

/// The report of a batch the server never finished.
fn cut_off(app: &App, old: &ledger::Undelivered) -> Report {
    let ran: Vec<Ran> = ledger::batch_steps(&app.db, &old.id)
        .iter()
        .map(|step| Ran {
            n: step.n,
            state: step.state,
        })
        .collect();
    let last = ran.iter().map(|step| step.n).max().unwrap_or(0);
    Report {
        id: old.id.clone(),
        done: false,
        not_run: (last + 1..=old.steps).collect(),
        ran,
        why: Some("Der Server wurde mitten im Stapel beendet.".into()),
        reason: Some("unclear".into()),
        screen: None,
        full: View::default(),
    }
}

// ---- Input ----

fn bad_step(n: usize, what: &str) -> ApiError {
    ApiError::bad("bad_step", format!("Schritt {n}: {what}"))
}

/// The error of the parser would quote what was typed, so the fields are named instead.
fn fields_of(kind: &str) -> &'static str {
    match kind {
        "click" => "click braucht genau role und name",
        "type" => "type braucht role, name und text, dazu wenn nötig replace (true/false)",
        "key" => "key braucht genau key, etwa \"tab\"",
        "scroll" => {
            "scroll braucht direction (up, down, left, right), dazu wenn nötig amount (Zahl)"
        }
        "wait" => "wait braucht text, dazu wenn nötig seconds (Zahl)",
        _ => "do muss click, type, key, scroll oder wait sein",
    }
}

fn parse(v: &Value) -> Result<(Target, Vec<Step>), ApiError> {
    let target = Target {
        app: v["app"].as_str().unwrap_or_default().trim().to_string(),
        window: match &v["window"] {
            Value::Null => None,
            Value::String(title) => Some(title.trim().to_string()).filter(|t| !t.is_empty()),
            _ => return Err(ApiError::bad("bad_window", "window muss ein Text sein")),
        },
        pin: None,
    };
    check_target(&target)?;
    let steps = v["steps"]
        .as_array()
        .ok_or_else(|| ApiError::bad("bad_steps", "steps muss eine Liste sein"))?
        .iter()
        .enumerate()
        .map(|(i, step)| {
            serde_json::from_value(step.clone())
                .map_err(|_| bad_step(i + 1, fields_of(step["do"].as_str().unwrap_or_default())))
        })
        .collect::<Result<_, _>>()?;
    Ok((target, steps))
}

fn check_target(target: &Target) -> Result<(), ApiError> {
    if target.app.trim().is_empty() || target.app.chars().count() > MAX_NAME {
        return Err(ApiError::bad(
            "bad_app",
            "app muss der Name der App sein, wie der Mac ihn zeigt",
        ));
    }
    if target
        .window
        .as_ref()
        .is_some_and(|title| title.chars().count() > MAX_NAME)
    {
        return Err(ApiError::bad("bad_window", "window ist zu lang"));
    }
    Ok(())
}

/// Everything that can be told without the Mac, so that nothing runs before a wrong step.
fn check_steps(app: &App, steps: &[Step]) -> Result<(), ApiError> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(ApiError::bad(
            "bad_steps",
            format!("steps braucht 1 bis {MAX_STEPS} Schritte"),
        ));
    }
    for (n, step) in (1..).zip(steps) {
        let short = |what: &str, text: &str| {
            if text.trim().is_empty() || text.chars().count() > MAX_NAME {
                return Err(bad_step(
                    n,
                    &format!("{what} braucht 1 bis {MAX_NAME} Zeichen"),
                ));
            }
            Ok(())
        };
        let known = |role: &str| {
            ax_role(role).map(|_| ()).ok_or_else(|| {
                bad_step(
                    n,
                    "unbekannte Rolle; nimm sie aus der Elementliste, etwa AXButton",
                )
            })
        };
        // As long as it is: a field without a title is called like all it holds. For the same
        // reason an empty one has no name at all.
        let called = |role: &str, name: &str| {
            known(role)?;
            if plain(name).is_empty() && !ax_role(role).is_some_and(is_text_role) {
                return Err(bad_step(n, "name fehlt; nur ein Textfeld darf ohne sein"));
            }
            Ok(())
        };
        match step {
            Step::Click { role, name } => called(role, name)?,
            Step::Type {
                role,
                name,
                text,
                replace,
            } => {
                called(role, name)?;
                if text.chars().count() > MAX_TEXT {
                    return Err(bad_step(
                        n,
                        &format!("text darf höchstens {MAX_TEXT} Zeichen haben"),
                    ));
                }
                if text
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                {
                    return Err(bad_step(
                        n,
                        "text darf keinen Zeilenumbruch und keinen Tabulator haben",
                    ));
                }
                if text.is_empty() && !replace {
                    return Err(bad_step(
                        n,
                        "ein leerer text geht nur mit \"replace\":true (leert das Feld)",
                    ));
                }
                if app.vault.mask(text) != *text {
                    return Err(bad_step(
                        n,
                        "text enthält ein gespeichertes Geheimnis. Das tippst du nie selbst; für Webseiten gibt es `botctl browser login`",
                    ));
                }
            }
            Step::Key { key } => short("key", key)?,
            Step::Scroll { direction, amount } => {
                if !["up", "down", "left", "right"].contains(&direction.as_str()) {
                    return Err(bad_step(n, "direction muss up, down, left oder right sein"));
                }
                if amount.is_some_and(|amount| !(1..=50).contains(&amount)) {
                    return Err(bad_step(n, "amount muss 1 bis 50 sein"));
                }
            }
            Step::Wait { text, seconds } => {
                short("text", text)?;
                if seconds.is_some_and(|seconds| !(1..=WAIT_MAX).contains(&seconds)) {
                    return Err(bad_step(n, &format!("seconds muss 1 bis {WAIT_MAX} sein")));
                }
            }
        }
    }
    Ok(())
}

/// The accessibility role a word means. `AX…` is taken as it is.
fn ax_role(role: &str) -> Option<&str> {
    let role = role.trim();
    if let Some(rest) = role.strip_prefix("AX") {
        return (!rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
            .then_some(role);
    }
    let plain: String = role
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    Some(match plain.as_str() {
        "button" => "AXButton",
        "textfield" | "field" | "input" | "textbox" => "AXTextField",
        "textarea" => "AXTextArea",
        "searchfield" | "search" => "AXSearchField",
        "combobox" => "AXComboBox",
        "checkbox" => "AXCheckBox",
        "radio" | "radiobutton" => "AXRadioButton",
        "popup" | "popupbutton" | "select" => "AXPopUpButton",
        "menubutton" => "AXMenuButton",
        "menuitem" => "AXMenuItem",
        "link" => "AXLink",
        "tab" => "AXTabButton",
        "row" => "AXRow",
        "cell" => "AXCell",
        "text" | "statictext" | "label" => "AXStaticText",
        "image" => "AXImage",
        "slider" => "AXSlider",
        "switch" | "toggle" => "AXSwitch",
        "disclosure" | "disclosuretriangle" => "AXDisclosureTriangle",
        _ => return None,
    })
}

fn is_text_role(role: &str) -> bool {
    matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"
    )
}

/// Stands for a name that is really what somebody typed.
const HIDDEN: &str = "…";

/// A text field that is called like what it holds: this name is content, not a label.
pub(super) fn is_content(el: &Element) -> bool {
    let (name, value) = (plain(&el.name), el.value.as_deref().map(plain));
    let start = name.trim_end_matches(['…', '.']);
    is_text_role(&el.role)
        && !name.is_empty()
        && value.is_some_and(|value| {
            value == name || start.chars().count() > 30 && value.starts_with(start)
        })
}

/// Names and titles are compared as a person reads them: every kind of space is one space, case
/// does not count.
fn plain(text: &str) -> String {
    text.split(char::is_whitespace)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// ---- The window ----

struct Window {
    app: String,
    title: String,
    pid: u64,
    id: u64,
    /// On the desktop the user sees, not minimized or hidden.
    here: bool,
    z: Option<i64>,
}

fn stopped_by(code: &'static str, why: impl Into<String>) -> ApiError {
    ApiError::conflict(code, why)
}

fn refuse_private(name: &str, others: &[String]) -> Result<(), ApiError> {
    let risk =
        approvals::classify_mac_ui_private("get_window_state", &json!({ "app": name }), others);
    if risk == approvals::Risk::Free {
        return Ok(());
    }
    Err(ApiError::coded(
        StatusCode::FORBIDDEN,
        "private",
        format!(
            "{name} enthält private Daten und geht nicht im Stapel. Nimm einzelne Aufrufe mit `botctl mac ui call`; dort wird gefragt."
        ),
    ))
}

fn closed(name: &str, why: &str) -> ApiError {
    ApiError::coded(
        StatusCode::FORBIDDEN,
        "private",
        format!(
            "{name} geht nicht im Stapel: {why}. Nimm einzelne Aufrufe mit `botctl mac ui call`."
        ),
    )
}

/// By name or bundle id.
fn is_browser(app: &str) -> bool {
    const NAMES: &[&str] = &[
        "safari",
        "safari technology preview",
        "google chrome",
        "google chrome beta",
        "google chrome canary",
        "chrome",
        "chromium",
        "firefox",
        "firefox developer edition",
        "firefox nightly",
        "microsoft edge",
        "brave browser",
        "arc",
        "dia",
        "opera",
        "opera gx",
        "vivaldi",
        "orion",
        "duckduckgo",
        "zen",
        "zen browser",
        "comet",
        "chatgpt atlas",
        "librewolf",
        "waterfox",
        "tor browser",
    ];
    const BUNDLES: &[&str] = &[
        "com.apple.safari",
        "com.google.chrome",
        "org.chromium.",
        "org.mozilla.",
        "com.microsoft.edgemac",
        "com.brave.browser",
        "company.thebrowser.",
        "com.operasoftware.",
        "com.vivaldi.",
        "com.kagi.kagimacos",
        "com.duckduckgo.",
        "app.zen-browser.",
        "ai.perplexity.comet",
        "com.openai.atlas",
        "org.torproject.",
    ];
    let app = plain(app);
    NAMES.contains(&app.trim_end_matches(".app")) || BUNDLES.iter().any(|id| app.starts_with(id))
}

/// In a browser such a title is OrbitBot's own page, and what the app may do belongs to the user.
/// Elsewhere it is a folder or a document of that name.
fn names_orbitbot(title: &str) -> bool {
    title
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case("orbitbot"))
}

fn take_mac(app: &App, me: &str) -> Result<(), ApiError> {
    app.take_mac_ui(me).map_err(|holder| {
        let name = app.db.bot(&holder).map_or(holder, |bot| bot.name);
        stopped_by(
            "mac_busy",
            format!(
                "Den Mac bedient gerade {name}. Mach Unabhängiges weiter oder versuch es in einer Minute."
            ),
        )
    })
}

fn not_here(app: &str, window: Option<&Window>) -> ApiError {
    let how = window.map_or(String::new(), |w| {
        format!(
            " Mach Unabhängiges weiter oder hol es nach vorn (das wechselt bei der Person am Mac den Bildschirm): botctl mac ui call bring_to_front '{{\"pid\":{},\"window_id\":{}}}' --purpose \"Fenster nach vorn holen\".",
            w.pid, w.id
        )
    });
    stopped_by(
        "window",
        format!(
            "Das Fenster von {app} ist gerade nicht bedienbar: Es liegt auf einem anderen Schreibtisch, ist im Dock abgelegt oder der Bildschirm ist gesperrt.{how}"
        ),
    )
}

/// The window the batch is for: the app by its whole name, the title by a part of it. Several fit:
/// the one in front, when the driver can tell which that is.
fn pick_window(list: &Value, target: &Target) -> Result<Window, ApiError> {
    let app = plain(&target.app);
    let all: Vec<Window> = list["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| {
            let flag = |key: &str| w[key].as_bool().unwrap_or(true);
            Some(Window {
                app: w["app_name"].as_str()?.to_string(),
                title: w["title"].as_str().unwrap_or_default().to_string(),
                pid: w["pid"].as_u64()?,
                id: w["window_id"].as_u64()?,
                here: flag("on_current_space") && flag("is_on_screen"),
                z: w["z_index"].as_i64(),
            })
        })
        .filter(|w| plain(&w.app).trim_end_matches(".app") == app.trim_end_matches(".app"))
        .collect();
    if all.is_empty() {
        return Err(stopped_by(
            "window",
            format!(
                "{} hat kein offenes Fenster. Nimm den Namen, wie der Mac ihn zeigt, oder öffne die App mit `botctl mac ui call launch_app`.",
                target.app
            ),
        ));
    }
    if let Some((pid, id)) = target.pin {
        let window = all
            .into_iter()
            .find(|w| w.pid as i64 == pid && w.id as i64 == id)
            .ok_or_else(|| {
                stopped_by(
                    "window",
                    format!("Das Fenster von {} ist nicht mehr da.", target.app),
                )
            })?;
        return if window.here {
            Ok(window)
        } else {
            Err(not_here(&target.app, Some(&window)))
        };
    }
    let titled: Vec<Window> = match &target.window {
        None => all,
        Some(title) => {
            let title = plain(title);
            let (exact, part): (Vec<_>, Vec<_>) = all
                .into_iter()
                .filter(|w| plain(&w.title).contains(&title))
                .partition(|w| plain(&w.title) == title);
            if exact.is_empty() { part } else { exact }
        }
    };
    if titled.is_empty() {
        return Err(stopped_by(
            "window",
            match target.pin {
                Some(_) => format!("Das Fenster von {} ist nicht mehr da.", target.app),
                None => format!("{} hat kein Fenster mit diesem Titel.", target.app),
            },
        ));
    }
    let (mut here, away): (Vec<_>, Vec<_>) = titled.into_iter().partition(|w| w.here);
    if here.is_empty() {
        return Err(not_here(&target.app, away.first()));
    }
    // Without a stacking order nobody can tell which window is in front.
    let front = here.iter().map(|w| w.z).max().flatten();
    let in_front = here.iter().filter(|w| w.z == front).count();
    if here.len() > 1 && (front.is_none() || in_front > 1) {
        let titles: Vec<String> = here
            .iter()
            .take(8)
            .map(|w| format!("„{}“", cut(&w.title, 80)))
            .collect();
        return Err(stopped_by(
            "ambiguous",
            format!(
                "Mehrere Fenster passen: {}. Nenne eines genauer mit \"window\".",
                titles.join(", ")
            ),
        ));
    }
    here.retain(|w| w.z == front);
    here.pop()
        .ok_or_else(|| not_here(&target.app, None::<&Window>))
}

// ---- The driver ----

async fn call(app: &App, tool: &str, args: &Value, limit: Duration) -> Result<Value, MacError> {
    mac::json(
        &app.cfg.mac_socket_dir,
        "POST",
        "/mac/ui",
        Some(&json!({ "tool": tool, "args": args })),
        Some(limit),
    )
    .await
}

/// The driver forgets a token with the call that read it unless both name the same session.
fn session(me: &str) -> String {
    format!("steps-{me}")
}

fn read_args(me: &str, pid: u64, window: u64, query: Option<&str>) -> Value {
    let mut args = json!({
        "pid": pid, "window_id": window, "session": session(me),
        "tree_format": "elements", "include_screenshot": false, "max_elements": MAX_ELEMENTS,
    });
    if let Some(query) = query {
        args["query"] = json!(query);
    }
    args
}

/// One look at a window. Single calls (`botctl mac ui`) know its elements from then on.
async fn read_window(
    app: &App,
    me: &str,
    args: &Value,
    limit: Duration,
) -> Result<Value, MacError> {
    let answer = call(app, "get_window_state", args, limit).await?;
    lock(&app.mac_seen).remember(me, args, &answer);
    Ok(answer)
}

/// A failure the driver reports itself comes as an error with its JSON: that is an answer too.
fn answered(result: Result<Value, MacError>) -> Result<Value, MacError> {
    if let Err(MacError::Bridge(_, text)) = &result
        && text.starts_with("Cua Driver (")
        && let Some(at) = text.find('{')
        && let Some(Ok(answer)) = serde_json::Deserializer::from_str(&text[at..])
            .into_iter::<Value>()
            .next()
    {
        return Ok(answer);
    }
    result
}

/// What became of the one step in a `run_steps` call.
struct Outcome {
    state: State,
    /// What the driver said about a failure; it can quote the typed text.
    said: String,
    view: Option<View>,
}

fn outcome(result: Result<Value, MacError>) -> Outcome {
    let blank = |state, said: &str| Outcome {
        state,
        said: said.to_string(),
        view: None,
    };
    let answer = match result {
        Ok(answer) => answer,
        // Nothing was sent.
        Err(MacError::NotConnected) => return blank(State::Failed, "Der Mac ist nicht verbunden."),
        Err(MacError::Bridge(_, text)) => {
            let never = [
                "could not start",
                "did not start",
                "missing from OrbitBot.app",
                "OrbitBot selbst bedient",
            ]
            .iter()
            .any(|sign| text.contains(sign));
            let state = if never { State::Failed } else { State::Unclear };
            return blank(state, &text);
        }
        // Sent, and then no answer: it may have happened.
        Err(error) => return blank(State::Unclear, &error.message()),
    };
    let view = (answer["observation"]["ok"] != false)
        .then(|| seen::parse_view(&answer))
        .flatten();
    let step = &answer["steps"][0];
    let effect = step["effect"].as_str().unwrap_or_default();
    let state = match step["ok"].as_bool() {
        // Only a part arrived, or the driver itself doubts it.
        Some(true) if matches!(effect, "partial" | "suspected_noop") => State::Unclear,
        // "effect not verified" is the normal answer to keys and clicks.
        Some(true) => State::Done,
        Some(false) if never_ran(step) => State::Failed,
        None if answer["executed"] == 0 => State::Failed,
        _ => State::Unclear,
    };
    Outcome {
        state,
        said: step["message"].as_str().unwrap_or_default().to_string(),
        view,
    }
}

/// Whether the driver says that it did nothing, not just that something went wrong.
fn never_ran(step: &Value) -> bool {
    let phase = step["phase"].as_str().unwrap_or_default();
    if step["effect"] == "refused" || matches!(phase, "find" | "wait_for") {
        return true;
    }
    let said = step["message"].as_str().unwrap_or_default().to_lowercase();
    [
        "is stale",
        "refused",
        "no key dispatched",
        "not dispatched",
        "no key was dispatched",
    ]
    .iter()
    .any(|sign| said.contains(sign))
}

// ---- The run ----

/// Why a batch ends early.
struct Stop {
    reason: &'static str,
    why: String,
    /// The state of the step it ended in; `None` when that step was not tried.
    ran: Option<State>,
}

impl Stop {
    fn before(reason: &'static str, why: impl Into<String>) -> Self {
        Self {
            reason,
            why: why.into(),
            ran: None,
        }
    }

    fn after(state: State, reason: &'static str, why: impl Into<String>) -> Self {
        Self {
            reason,
            why: why.into(),
            ran: Some(state),
        }
    }
}

/// The word of a report for an error of `look` that only means "not in this window, not now".
fn stop_word(code: &str) -> Option<&'static str> {
    Some(match code {
        "private" => "private",
        "mac_busy" => "busy",
        "window" => "window",
        "ambiguous" => "ambiguous",
        _ => return None,
    })
}

struct Run<'a> {
    app: &'a Arc<App>,
    batch: Batch,
    check: Check,
    /// No step starts after this.
    until: Instant,
    /// The answer has to be on its way by then.
    end: Instant,
    pid: u64,
    window: u64,
    app_name: String,
    front: Front,
    /// The last whole look at the window, or at the dialog that took its place.
    view: Option<View>,
    /// The tokens of `view` are the newest ones, so a step may use them.
    fresh: bool,
    /// The field the step before typed into: a key goes there.
    typed: Option<Element>,
    /// What this batch types, as [`plain`] text: no reason and no table may quote it.
    texts: Vec<String>,
    /// Gone when nobody waits for the report any more; `None` when the batch goes on without.
    caller: Option<Weak<()>>,
}

/// How a batch runs, apart from what it does.
struct Order<'a> {
    check: Check,
    /// Empty when the caller sits in the server itself.
    hash: &'a str,
    caller: Option<Weak<()>>,
    end: Instant,
}

async fn run(
    app: &Arc<App>,
    me: &str,
    target: &Target,
    steps: &[Step],
    order: Order<'_>,
) -> Result<Report, ApiError> {
    check_steps(app, steps)?;
    let batch = batch_of(app, me);
    let mut report = Report {
        id: batch
            .as_ref()
            .map(|batch| batch.id.clone())
            .unwrap_or_default(),
        done: false,
        ran: Vec::new(),
        not_run: (1..=steps.len()).collect(),
        why: None,
        reason: None,
        screen: None,
        full: View::default(),
    };
    let left = order.end.saturating_duration_since(Instant::now());
    let (view, front) = match first_look(app, me, target, left.min(LOOK)).await {
        Ok(found) => found,
        Err(error) => match stop_word(error.code) {
            Some(reason) => {
                report.reason = Some(reason.into());
                report.why = Some(error.error);
                return Ok(report);
            }
            None => return Err(error),
        },
    };
    // The look just asked the Mac for its ports, so they are known here.
    let ports = mac::own_ports(&app.cfg.mac_socket_dir, app.cfg.port).await;
    crate::refuse_own_app(approvals::ui_reaches_orbitbot(&json!(steps), &ports))?;
    let batch = batch.ok_or_else(|| stopped_by("no_running_turn", STOPPED))?;
    ledger::open(&app.db, &batch, order.hash, steps.len())?;
    let mut run = Run {
        app,
        batch,
        check: order.check,
        until: (Instant::now() + TOTAL).min(order.end - SPARE),
        end: order.end,
        pid: view.pid,
        window: view.window_id,
        app_name: view.app.clone(),
        front,
        view: Some(view),
        fresh: true,
        typed: None,
        texts: steps
            .iter()
            .filter_map(|step| match step {
                Step::Type { text, .. } => Some(plain(text)).filter(|text| !text.is_empty()),
                _ => None,
            })
            .collect(),
        caller: order.caller,
    };
    let mut stop = None;
    for (n, step) in (1..).zip(steps) {
        let started = Instant::now();
        let result = run.step(n, step).await;
        let state = match &result {
            Ok(()) => Some(State::Done),
            Err(stop) => stop.ran,
        };
        if let Some(state) = state {
            report.ran.push(Ran { n, state });
            report.not_run.retain(|left| *left != n);
        }
        info!(
            "mac",
            "Step {n} of batch {} ({}): {} after {} ms",
            report.id,
            kind(step),
            match state {
                Some(State::Done) => "done",
                Some(State::Failed) => "failed",
                Some(State::Unclear) => "unclear",
                None => "not run",
            },
            started.elapsed().as_millis()
        );
        if let Err(end) = result {
            stop = Some(end);
            break;
        }
    }
    report.done = stop.is_none();
    if let Some(stop) = stop {
        report.reason = Some(stop.reason.into());
        report.why = Some(app.vault.mask(&stop.why));
    }
    // The Mac went away in the middle: the Orbi waits for it as after `need_mac`.
    if matches!(report.reason.as_deref(), Some("unclear" | "mac" | "window"))
        && !mac::connected(&app.cfg.mac_socket_dir).await
        // The next turn does not wait for the steps of this one.
        && app.current_turn(me) == Some(run.batch.turn)
        && let Some(why) = &mut report.why
    {
        why.push_str(&format!(" Mac not connected. {}", crate::mac_wake(app, me)));
    }
    // Without the window: it shows what was typed.
    if let Ok(text) = serde_json::to_string(&report) {
        ledger::close(&app.db, &report.id, &text);
    }
    // After a broken call the Orbi has to look anyway. A window that a finished step closed stays gone.
    if run.view.is_none() && matches!(report.reason.as_deref(), Some("unclear" | "mac")) {
        run.until = run.end;
        run.view = run.read(None).await;
    }
    if let Some(view) = run.view.take().filter(|view| !run.is_own_page(view)) {
        report.screen = Some(present(app, &view));
        report.full = view;
    }
    Ok(report)
}

const STOPPED: &str = "Der Auftrag wurde angehalten.";
const LOOK_FIRST: &str = "Sieh dir das Fenster an, bevor du ihn wiederholst.";

fn kind(step: &Step) -> &'static str {
    match step {
        Step::Click { .. } => "click",
        Step::Type { .. } => "type",
        Step::Key { .. } => "key",
        Step::Scroll { .. } => "scroll",
        Step::Wait { .. } => "wait",
    }
}

impl Run<'_> {
    fn me(&self) -> &str {
        &self.batch.me
    }

    /// The turn still runs and the Mac is still this Orbi's.
    fn may_go_on(&self) -> Result<(), Stop> {
        let me = self.me();
        let alone = |caller: &Weak<()>| caller.strong_count() == 0;
        if self.app.current_turn(me) != Some(self.batch.turn)
            || self.app.run_aborted(me)
            || self.caller.as_ref().is_some_and(alone)
        {
            return Err(Stop::before("stopped", STOPPED));
        }
        take_mac(self.app, me).map_err(|error| Stop::before("busy", error.error))
    }

    fn has_time(&self) -> Result<(), Stop> {
        if self.left() >= SPARE {
            return Ok(());
        }
        Err(Stop::before(
            "timeout",
            "Der Stapel hat eine Minute gebraucht. Schick den Rest als neuen Stapel.",
        ))
    }

    fn left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }

    async fn step(&mut self, n: usize, step: &Step) -> Result<(), Stop> {
        self.may_go_on()?;
        self.has_time()?;
        let mut typed = self.typed.take();
        self.not_covered()?;
        if !self.fresh && !matches!(step, Step::Wait { .. }) {
            self.reread().await?;
            typed = None;
        }
        match step {
            Step::Click { role, name } => {
                let el = self.find(role, name).await?;
                self.judge(UiAct::Click, Some(&el))?;
                let args = json!({ "element_token": el.token });
                self.act(self.entry(n, step, Some(&el)), "click", args)
                    .await
            }
            Step::Type {
                role,
                name,
                text,
                replace,
            } => {
                let el = self.find(role, name).await?;
                if el.secure {
                    return Err(Stop::before(
                        "risky",
                        format!(
                            "{} ist ein Passwortfeld. Das geht nie im Stapel.",
                            self.quote_of(&el)
                        ),
                    ));
                }
                self.known_app()?;
                self.judge(UiAct::Type, Some(&el))?;
                self.type_into(n, step, el, text, *replace).await
            }
            Step::Key { key } => {
                let press = key_of(key).ok_or_else(|| {
                    Stop::before(
                        "risky",
                        format!("Die Taste „{key}“ geht nur einzeln, mit `botctl mac ui call`."),
                    )
                })?;
                self.known_app()?;
                // It goes to the field that was just filled, wherever the focus is.
                let field = typed;
                self.judge_with(
                    field.as_ref().map(without_content),
                    field.as_ref(),
                    |real, app, title| (self.check.key)(key, real, app, title),
                )?;
                // The Finder renamed when the name was typed (the driver checks it on the disk): the
                // Return after it has nothing left to do, and the field is gone.
                let renamed = field
                    .as_ref()
                    .is_some_and(|el| el.role != "AXSearchField" && el.subrole != "AXSearchField");
                if renamed && press.name == "return" && plain(&self.app_name) == "finder" {
                    return Ok(());
                }
                let mut args = json!({ "key": press.name });
                if press.shift {
                    args["modifiers"] = json!(["shift"]);
                }
                if let Some(field) = field {
                    args["element_token"] = json!(field.token);
                }
                self.act(self.entry(n, step, None), "press_key", args).await
            }
            Step::Scroll { direction, amount } => {
                self.judge(UiAct::Scroll, None)?;
                // By line the driver presses arrow keys, which move a selection; by page only the
                // picture moves. There is no page to the side.
                let by = match direction.as_str() {
                    "up" | "down" => "page",
                    _ => "line",
                };
                let args =
                    json!({ "direction": direction, "amount": amount.unwrap_or(1), "by": by });
                self.act(self.entry(n, step, None), "scroll", args).await
            }
            Step::Wait { text, seconds } => {
                let result = self.wait(text, seconds.unwrap_or(WAIT_DEFAULT)).await;
                let state = match &result {
                    Ok(()) => Some(State::Done),
                    Err(stop) => stop.ran,
                };
                if state.is_some() {
                    self.note(&self.entry(n, step, None), state)?;
                }
                result
            }
        }
    }

    /// Whether this holds a text of the batch: a field without a title is named by its value.
    fn is_typed(&self, words: &str) -> bool {
        let words = plain(words);
        self.texts
            .iter()
            .any(|text| words == *text || text.chars().count() > 3 && words.contains(text))
    }

    fn quote(&self, name: &str) -> String {
        if name.trim().is_empty() {
            return "Das Textfeld ohne Namen".into();
        }
        let name = if self.is_typed(name) { HIDDEN } else { name };
        format!("„{}“", cut(name, 80))
    }

    fn quote_of(&self, el: &Element) -> String {
        self.quote(if is_content(el) { HIDDEN } else { &el.name })
    }

    // -- Looking --

    /// One read of the window; `None` when it is gone or cannot be seen.
    async fn read(&self, query: Option<&str>) -> Option<View> {
        let args = read_args(self.me(), self.pid, self.window, query);
        let state = read_window(self.app, self.me(), &args, self.left().min(CALL))
            .await
            .ok()?;
        seen::parse_view(&state).filter(|view| self.is_ours(view))
    }

    /// The title may change, the window and its app may not.
    fn is_ours(&self, view: &View) -> bool {
        view.window_id == self.window && view.pid == self.pid && view.app == self.app_name
    }

    fn is_own_page(&self, view: &View) -> bool {
        self.front.browser && names_orbitbot(&view.window)
    }

    /// The driver looks at another window when that one holds the focus: a dialog, for example.
    fn not_covered(&self) -> Result<(), Stop> {
        if self
            .view
            .as_ref()
            .is_some_and(|view| self.is_own_page(view))
        {
            return Err(Stop::before(
                "private",
                "Das Fenster zeigt jetzt OrbitBot selbst. Das bedient nur der Nutzer; was du in der App tun darfst, geht mit `botctl app`.",
            ));
        }
        match self.view.as_ref().filter(|view| !self.is_ours(view)) {
            None => Ok(()),
            Some(other) => Err(Stop::before(
                "window",
                format!(
                    "Ein anderes Fenster hat sich davor geöffnet: {}.",
                    self.quote(&other.window)
                ),
            )),
        }
    }

    async fn reread(&mut self) -> Result<(), Stop> {
        match self.read(None).await {
            Some(view) => {
                self.view = Some(view);
                self.fresh = true;
                Ok(())
            }
            None => {
                self.view = None;
                Err(Stop::before(
                    "window",
                    "Das Fenster ist nicht mehr da oder nicht mehr zu sehen.",
                ))
            }
        }
    }

    /// The one element with this role and this whole name.
    async fn find(&mut self, role: &str, name: &str) -> Result<Element, Stop> {
        let mut found = hits(self.view.as_ref(), role, name);
        if found.is_empty() {
            // Cut off, or only just drawn: one more look, for this name. The driver compares its
            // spaces strictly, so it gets one word of the name; the last one of a cut name is cut.
            let word = longest_word(match start_of(name) {
                None => name,
                Some(start) => start
                    .rsplit_once(char::is_whitespace)
                    .map_or(start, |(whole, _)| whole),
            });
            let view = self.read(Some(word).filter(|word| !word.is_empty())).await;
            // The tokens of the whole look are stale from here on.
            self.fresh = false;
            found = hits(view.as_ref(), role, name);
        }
        let el = match found.len() {
            0 => {
                return Err(Stop::before(
                    "missing",
                    format!(
                        "{} gibt es im Fenster nicht als {role}. Nimm Rolle und ganzen Namen aus der Elementliste.",
                        self.quote(name)
                    ),
                ));
            }
            1 => found.remove(0),
            _ => {
                return Err(Stop::before(
                    "ambiguous",
                    format!(
                        "{} gibt es im Fenster mehrmals als {role}.",
                        self.quote_of(&found[0])
                    ),
                ));
            }
        };
        if !el.enabled || el.token.is_empty() {
            return Err(Stop::before(
                "missing",
                format!(
                    "{} ist da, lässt sich aber gerade nicht bedienen.",
                    self.quote_of(&el)
                ),
            ));
        }
        Ok(el)
    }

    /// Typing into an app nobody knows needs the user's card, which one step alone gets.
    fn known_app(&self) -> Result<(), Stop> {
        if !self.front.strange {
            return Ok(());
        }
        Err(Stop::before(
            "risky",
            format!(
                "{} kennt OrbitBot nicht, dort könnte ein Terminal offen sein. Tippe einzeln mit `botctl mac ui call`; dann bekommt der Nutzer eine Karte.",
                self.app_name
            ),
        ))
    }

    fn judge(&self, act: UiAct, el: Option<&Element>) -> Result<(), Stop> {
        let real = el.map(|el| {
            let mut real = if self.front.browser {
                real(el)
            } else {
                without_content(el)
            };
            // In an app a field without any label is the page of an editor or the like. On a web
            // page it may be one for a card or a code, so there it stays without a name.
            if real.names.is_empty() && is_text_role(&el.role) && !self.front.browser {
                real.name = "Textfeld".into();
                real.names = vec![real.name.clone()];
            }
            real
        });
        self.judge_with(real, el, |real, app, title| {
            (self.check.step)(act, real, app, title)
        })
    }

    fn judge_with(
        &self,
        real: Option<UiElement>,
        el: Option<&Element>,
        check: impl FnOnce(Option<&UiElement>, &str, &str) -> UiVerdict,
    ) -> Result<(), Stop> {
        let title = self.view.as_ref().map_or("", |view| view.window.as_str());
        match check(real.as_ref(), &self.app_name, title) {
            UiVerdict::Free => Ok(()),
            UiVerdict::Alone(why) => Err(Stop::before(
                "risky",
                format!(
                    "{}{why}. Mach diesen Schritt einzeln mit `botctl mac ui call`.",
                    el.map_or(String::new(), |el| format!("{}: ", self.quote_of(el)))
                ),
            )),
        }
    }

    // -- Acting --

    /// Names are masked, of a text only the length is kept.
    fn entry(&self, n: usize, step: &Step, el: Option<&Element>) -> Entry {
        let (role, name, text_len) = match step {
            Step::Click { role, name } => (role.as_str(), name.as_str(), None),
            Step::Type {
                role, name, text, ..
            } => (role.as_str(), name.as_str(), Some(text.chars().count())),
            Step::Key { key } => ("", key.as_str(), None),
            Step::Scroll { .. } | Step::Wait { .. } => ("", "", None),
        };
        Entry {
            n,
            kind: kind(step),
            role: role.to_string(),
            name: if self.is_typed(name) || el.is_some_and(is_content) {
                HIDDEN.into()
            } else {
                cut(&self.app.vault.mask(name), SHOWN_CHARS)
            },
            text_len,
        }
    }

    /// Without its line in the ledger no step runs: after a restart nobody would know of it.
    fn note(&self, entry: &Entry, state: Option<State>) -> Result<i64, Stop> {
        ledger::write(&self.app.db, &self.batch, entry, state)
            .report("write down a Mac step")
            .ok_or_else(|| {
                Stop::before(
                    "mac",
                    "Der Server konnte den Schritt nicht vermerken, darum lief er nicht.",
                )
            })
    }

    /// The one call that does something. Never repeated.
    async fn send(
        &mut self,
        entry: &Entry,
        tool: &str,
        args: Value,
    ) -> Result<(i64, Outcome), Stop> {
        // Reads may lie between the first check and here.
        self.may_go_on()?;
        self.not_covered()?;
        self.has_time()?;
        let row = self.note(entry, None)?;
        let request = json!({
            "pid": self.pid, "window_id": self.window, "session": session(self.me()),
            "steps": [{ "tool": tool, "args": args }],
            "observe": {
                "since": null, "tree_format": "elements", "include_screenshot": false,
                "max_elements": MAX_ELEMENTS,
            },
        });
        let answer = call(self.app, "run_steps", &request, self.left().min(CALL)).await;
        let answer = answered(answer);
        if let Ok(answer) = &answer {
            lock(&self.app.mac_seen).remember(self.me(), &request, answer);
        }
        let mut out = outcome(answer);
        match out.view.take() {
            Some(view) => {
                self.fresh = self.is_ours(&view);
                self.view = Some(view);
            }
            None => {
                self.fresh = false;
                // Nothing happened, so the last look still shows the window.
                if out.state != State::Failed {
                    self.view = None;
                }
            }
        }
        Ok((row, out))
    }

    async fn act(&mut self, entry: Entry, tool: &str, args: Value) -> Result<(), Stop> {
        let (row, out) = self.send(&entry, tool, args).await?;
        ledger::finish(&self.app.db, row, out.state);
        match out.state {
            State::Done => Ok(()),
            State::Failed => {
                // A key goes to a field, and what the driver says about one can quote its text.
                let why = if entry.kind == "key" || entry.name == HIDDEN || self.is_typed(&out.said)
                {
                    format!("Schritt {} lief nicht.", entry.n)
                } else {
                    format!("Schritt {} lief nicht: {}", entry.n, cut(&out.said, 200))
                };
                Err(Stop::after(State::Failed, "mac", why))
            }
            State::Unclear => Err(Stop::after(
                State::Unclear,
                "unclear",
                format!("Ob Schritt {} geschah, ist unklar. {LOOK_FIRST}", entry.n),
            )),
        }
    }

    async fn type_into(
        &mut self,
        n: usize,
        step: &Step,
        el: Element,
        text: &str,
        replace: bool,
    ) -> Result<(), Stop> {
        let entry = self.entry(n, step, Some(&el));
        let before = el.value.as_deref().map(spaces);
        let wanted = spaces(text);
        if before.clone().unwrap_or_default() == wanted {
            self.note(&entry, Some(State::Done))?;
            self.typed = self.fresh.then_some(el);
            return Ok(());
        }
        if before.as_ref().is_some_and(|value| !value.is_empty()) && !replace {
            return Err(Stop::before(
                "has_text",
                format!(
                    "{}: Dort steht schon etwas anderes. Soll es weg, nimm \"replace\":true.",
                    self.quote_of(&el)
                ),
            ));
        }
        let (tool, args) = if replace {
            (
                "set_value",
                json!({ "element_token": el.token, "value": text }),
            )
        } else {
            (
                "type_text",
                json!({ "element_token": el.token, "text": text }),
            )
        };
        let (row, out) = self.send(&entry, tool, args).await?;
        let mut field = self.filled(&el, &wanted);
        let arrived = |field: &Option<Element>| {
            field
                .as_ref()
                .and_then(|el| el.value.as_deref())
                .is_some_and(|value| spaces(value) == wanted)
        };
        if !arrived(&field) && out.state != State::Failed {
            // Some apps show a new value a moment later. Looking again does nothing twice.
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Some(view) = self.read(None).await {
                self.view = Some(view);
                self.fresh = true;
                field = self.filled(&el, &wanted);
            }
        }
        let now = field
            .as_ref()
            .and_then(|el| el.value.as_deref())
            .map(spaces);
        let state = if arrived(&field) {
            State::Done
        } else if out.state == State::Failed
            // The driver was done and the field is as it was.
            || out.state == State::Done && now.is_some() && now == before
        {
            State::Failed
        } else {
            State::Unclear
        };
        ledger::finish(&self.app.db, row, state);
        // What the driver says can quote the text, so it stays out of the reason.
        match state {
            State::Done => {
                self.typed = field.filter(|_| self.fresh);
                Ok(())
            }
            State::Failed => Err(Stop::after(
                State::Failed,
                "mac",
                format!("Der Text von Schritt {n} kam nicht im Feld an."),
            )),
            State::Unclear => Err(Stop::after(
                State::Unclear,
                "unclear",
                format!(
                    "Ob der Text von Schritt {n} richtig im Feld steht, ist unklar. {LOOK_FIRST}"
                ),
            )),
        }
    }

    /// The field after typing. One without a title is named by its value, so its name changes.
    fn filled(&self, el: &Element, wanted: &str) -> Option<Element> {
        let view = self.view.as_ref().filter(|view| self.is_ours(view))?;
        let alike: Vec<&Element> = view
            .elements
            .iter()
            .filter(|e| e.role == el.role && e.subrole == el.subrole)
            .collect();
        let one = |hits: Vec<&&Element>| (hits.len() == 1).then(|| (*hits[0]).clone());
        one(alike
            .iter()
            .filter(|e| plain(&e.name) == plain(&el.name))
            .collect())
        .or_else(|| {
            one(alike
                .iter()
                .filter(|e| e.value.as_deref().map(spaces).as_deref() == Some(wanted))
                .collect())
        })
    }

    async fn wait(&mut self, text: &str, seconds: u32) -> Result<(), Stop> {
        let end = (Instant::now() + Duration::from_secs(seconds.into())).min(self.until);
        let wanted = plain(text);
        let shows = |view: &View| {
            view.elements.iter().any(|el| {
                plain(&el.name).contains(&wanted)
                    || el
                        .value
                        .as_ref()
                        .is_some_and(|value| plain(value).contains(&wanted))
            })
        };
        // The look after the last step may already show it.
        let mut looked = self.fresh.then(|| self.view.clone()).flatten();
        let mut pause = looked.is_some();
        loop {
            if looked.as_ref().is_some_and(shows) {
                return Ok(());
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if pause {
                tokio::time::sleep(POLL.min(left)).await;
            }
            pause = true;
            self.may_go_on()?;
            // A window that is cut off is searched for the text instead.
            let cut_off = looked.as_ref().is_some_and(|view| view.truncated);
            looked = if cut_off {
                self.fresh = false;
                let mut found = self.read(Some(longest_word(text))).await;
                if let Some(view) = &mut found {
                    view.truncated = true;
                }
                found
            } else {
                let view = self.read(None).await;
                self.fresh = view.is_some();
                self.view = view.clone();
                view
            };
        }
        Err(if looked.is_none() {
            Stop::after(
                State::Failed,
                "window",
                "Das Fenster ist nicht mehr da oder nicht mehr zu sehen.",
            )
        } else {
            Stop::after(
                State::Failed,
                "timeout",
                format!("Der erwartete Text kam in {seconds} Sekunden nicht."),
            )
        })
    }
}

/// The element as the approvals judge it.
fn real(el: &Element) -> UiElement {
    UiElement {
        role: el.role.clone(),
        subrole: el.subrole.clone(),
        name: el.name.clone(),
        names: el.names.clone(),
    }
}

/// The element without a name that is only its content: with "Suche" typed into it a chat field
/// would pass for a search field, and a note about "Terminal 2" for a terminal.
fn without_content(el: &Element) -> UiElement {
    let mut real = real(el);
    if is_content(el) {
        real.names.retain(|name| plain(name) != plain(&el.name));
        real.name = real.names.first().cloned().unwrap_or_default();
    }
    real
}

/// The elements with this role (or subrole) and this whole name. Two names are no whole ones:
///
/// - `""` is a text field without a name, in a window that was read to its end;
/// - one that ends in "…" and is as long as the names an Orbi is shown is the start of a name.
fn hits(view: Option<&View>, role: &str, name: &str) -> Vec<Element> {
    let Some(view) = view else {
        return Vec::new();
    };
    let role = ax_role(role).unwrap_or(role);
    let find = |fits: &dyn Fn(&str) -> bool| -> Vec<Element> {
        view.elements
            .iter()
            .filter(|el| (el.role == role || el.subrole == role) && fits(&plain(&el.name)))
            .cloned()
            .collect()
    };
    let wanted = plain(name);
    if wanted.is_empty() && (view.truncated || !is_text_role(role)) {
        return Vec::new();
    }
    let whole = find(&|name| name == wanted);
    match start_of(name).map(plain) {
        Some(start) if whole.is_empty() && start.chars().count() > 30 => {
            find(&|name| name.starts_with(&start))
        }
        _ => whole,
    }
}

/// The start of a name that was cut for the list ([`cut`]).
fn start_of(name: &str) -> Option<&str> {
    let start = name.trim().strip_suffix('…')?;
    (name.trim().chars().count() >= SHOWN_CHARS).then_some(start)
}

fn longest_word(text: &str) -> &str {
    text.split(char::is_whitespace)
        .max_by_key(|word| word.chars().count())
        .unwrap_or(text)
}

/// Fixed spaces count as spaces; everything else must be exactly what was typed.
fn spaces(text: &str) -> String {
    text.replace(['\u{a0}', '\u{202f}'], " ")
}

struct Press {
    name: &'static str,
    shift: bool,
}

/// The keys a batch knows; `approvals::ui_key` decides where they may go. Every other key and every
/// shortcut can do anything, so it runs alone.
fn key_of(key: &str) -> Option<Press> {
    let key: String = key
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .collect();
    let name = match key.as_str() {
        "shift+tab" => {
            return Some(Press {
                name: "tab",
                shift: true,
            });
        }
        "tab" => "tab",
        "escape" | "esc" => "escape",
        "up" | "arrowup" => "up",
        "down" | "arrowdown" => "down",
        "left" | "arrowleft" => "left",
        "right" | "arrowright" => "right",
        "pageup" => "pageup",
        "pagedown" => "pagedown",
        "home" => "home",
        "end" => "end",
        "backspace" | "delete" => "delete",
        "return" | "enter" => "return",
        _ => return None,
    };
    Some(Press { name, shift: false })
}

// ---- What the Orbi sees ----

const SHOWN: usize = 60;
const SHOWN_CONTROLS: usize = 40;
const SHOWN_CHARS: usize = 120;

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut short: String = text.chars().take(max - 1).collect();
    short.push('…');
    short
}

/// The window for the answer: at most 60 elements that say or do something, controls first, in
/// the order of the window. `truncated` says when one of them or a part of a name is missing. Stored secrets are masked, passwords never shown.
pub(crate) fn present(app: &App, view: &View) -> View {
    /// 0 a control, 1 a text, 2 the rest; `None` never.
    fn class(el: &Element) -> Option<u8> {
        let window_part = matches!(
            el.subrole.as_str(),
            "AXCloseButton"
                | "AXMinimizeButton"
                | "AXFullScreenButton"
                | "AXZoomButton"
                | "AXIncrementArrow"
                | "AXDecrementArrow"
                | "AXIncrementPage"
                | "AXDecrementPage"
        );
        let menu_bar = matches!(el.role.as_str(), "AXMenuBar" | "AXMenuBarItem" | "AXWindow");
        let empty = el.name.trim().is_empty()
            && el
                .value
                .as_ref()
                .is_none_or(|value| value.trim().is_empty());
        if window_part || menu_bar {
            return None;
        }
        Some(match el.role.as_str() {
            // An empty field without a name is still worth knowing of.
            "AXTextField" | "AXTextArea" | "AXComboBox" => 0,
            _ if empty => return None,
            "AXButton"
            | "AXLink"
            | "AXCheckBox"
            | "AXRadioButton"
            | "AXPopUpButton"
            | "AXMenuButton"
            | "AXMenuItem"
            | "AXSwitch"
            | "AXSlider"
            | "AXDisclosureTriangle" => 0,
            "AXStaticText" | "AXHeading" => 1,
            _ => 2,
        })
    }
    let classes: Vec<Option<u8>> = view.elements.iter().map(class).collect();
    let of = |wanted: u8| {
        classes
            .iter()
            .enumerate()
            .filter(move |(_, class)| **class == Some(wanted))
            .map(|(i, _)| i)
    };
    let controls = of(0).count().min(SHOWN_CONTROLS);
    let mut picked: Vec<usize> = of(0)
        .take(controls)
        .chain(of(1).take(SHOWN - SHOWN_CONTROLS))
        .chain(of(0).skip(controls))
        .chain(of(1).skip(SHOWN - SHOWN_CONTROLS))
        .chain(of(2))
        .take(SHOWN)
        .collect();
    picked.sort_unstable();
    let left_out = classes.iter().flatten().count() > picked.len();
    let text = |text: &str| cut(&app.vault.mask(text), SHOWN_CHARS);
    let elements: Vec<Element> = picked
        .into_iter()
        .map(|i| &view.elements[i])
        .map(|el| Element {
            token: String::new(),
            name: text(&el.name),
            names: Vec::new(),
            value: el.value.as_deref().filter(|_| !el.secure).map(text),
            ..el.clone()
        })
        .collect();
    let cut_name = |el: &Element| el.name.ends_with('…') && el.name.chars().count() == SHOWN_CHARS;
    View {
        app: view.app.clone(),
        window: text(&view.window),
        truncated: view.truncated || left_out || elements.iter().any(cut_name),
        elements,
        ..view.clone()
    }
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
