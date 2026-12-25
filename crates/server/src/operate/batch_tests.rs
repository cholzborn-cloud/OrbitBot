//! The batch against a stand-in for the Mac: a window whose elements a script changes. Every
//! `run_steps` is counted, so a second click cannot hide.

use super::*;
use crate::db::Bot;
use crate::runner::test_app;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

const PID: u64 = 700;
const WINDOW: u64 = 41;

/// What the stand-in does with one `run_steps`.
enum Act {
    /// The driver's answer: this step worked.
    Ok,
    /// The driver says that it refused the step.
    Refused,
    /// The connection breaks after the request arrived.
    Cut,
}

type Script = Box<dyn FnMut(&mut Screen, &str, &Value) -> Act + Send>;

/// The window, as the driver would answer.
struct Screen {
    app: &'static str,
    title: String,
    /// `(role, subrole, name, value)`; the token of an element is its place.
    elements: Vec<Value>,
    windows: Option<Value>,
    gone: bool,
    degraded: bool,
    /// How long the Mac takes for each answer.
    slow: Duration,
    /// So often `list_apps` fails.
    no_apps: usize,
    bundle: &'static str,
    /// The driver looks at this window instead.
    other: Option<u64>,
    snapshot: usize,
    /// The one action of each `run_steps`: tool and arguments.
    acts: Vec<(String, Value)>,
    /// How often the window was read on its own.
    reads: usize,
}

fn el(role: &str, name: &str) -> Value {
    json!({ "role": role, "label": name, "actions": [], "depth": 1 })
}

fn field(name: &str, value: &str) -> Value {
    json!({ "role": "AXTextField", "label": name, "value": value, "enabled": true })
}

impl Screen {
    fn state(&mut self) -> Value {
        if self.degraded {
            return json!({ "app_name": self.app, "degraded": true, "elements": [], "pid": PID, "window_id": WINDOW, "window_title": self.title });
        }
        self.snapshot += 1;
        let snapshot = format!("s{:08x}", self.snapshot);
        let elements: Vec<Value> = self
            .elements
            .iter()
            .enumerate()
            .map(|(i, el)| {
                let mut el = el.clone();
                el["element_token"] = json!(format!("{snapshot}:{i}"));
                el
            })
            .collect();
        json!({
            "app_name": self.app, "pid": PID, "window_id": self.other.unwrap_or(WINDOW),
            "window_title": self.title, "truncated": false, "elements": elements,
            "observations": [{ "role": "AXStaticText", "label": "Hinweis", "value": "Hinweis" }],
        })
    }

    /// The name behind a token of the newest snapshot; a stale token finds nothing.
    fn hit(&self, args: &Value) -> Option<usize> {
        let (snapshot, row) = args["element_token"].as_str()?.split_once(':')?;
        (snapshot == format!("s{:08x}", self.snapshot)).then(|| row.parse().ok())?
    }

    fn set(&mut self, name: &str, value: &str) {
        for el in &mut self.elements {
            if el["label"] == name {
                el["value"] = json!(value);
            }
        }
    }
}

struct Mac {
    screen: Arc<Mutex<Screen>>,
}

impl Mac {
    fn start(app: &App, elements: Vec<Value>, mut script: Script) -> Self {
        let dir = &app.cfg.mac_socket_dir;
        std::fs::create_dir_all(dir).unwrap();
        let listener = UnixListener::bind(dir.join("m.sock")).unwrap();
        let screen = Arc::new(Mutex::new(Screen {
            app: "Probe",
            title: "Brief".into(),
            elements,
            windows: None,
            gone: false,
            degraded: false,
            slow: Duration::ZERO,
            no_apps: 0,
            bundle: "example.probe",
            other: None,
            snapshot: 0,
            acts: Vec::new(),
            reads: 0,
        }));
        let shared = screen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &shared, &mut script);
            }
        });
        Self { screen }
    }

    fn set<T>(&self, change: impl FnOnce(&mut Screen) -> T) -> T {
        change(&mut lock(&self.screen))
    }

    /// The tools that acted, in order.
    fn acts(&self) -> Vec<String> {
        self.set(|s| s.acts.iter().map(|(tool, _)| tool.clone()).collect())
    }
}

fn serve(mut stream: UnixStream, screen: &Mutex<Screen>, script: &mut Script) {
    let mut data = Vec::new();
    let mut chunk = [0u8; 65536];
    let (head, body) = loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
        }
        let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&data[..at]).to_string();
        let length: usize = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: ")?.parse().ok())
            .unwrap_or(0);
        if data.len() >= at + 4 + length {
            break (head, data[at + 4..].to_vec());
        }
    };
    let (status, answer) = if head.starts_with("GET /mac/info") {
        (200, json!({ "name": "Probe-Mac", "uiPort": 7420 }))
    } else {
        let request: Value = serde_json::from_slice(&body).unwrap();
        let slow = lock(screen).slow;
        std::thread::sleep(slow);
        match answer(&request, &mut lock(screen), script) {
            Some(answer) => answer,
            None => return,
        }
    };
    let answer = answer.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    );
}

fn answer(request: &Value, screen: &mut Screen, script: &mut Script) -> Option<(u16, Value)> {
    let args = &request["args"];
    let failed = |body: Value| {
        (
            400,
            json!({ "error": format!("Cua Driver (exit status: 1): {body:#}") }),
        )
    };
    Some(match request["tool"].as_str().unwrap() {
        "list_windows" => (
            200,
            screen.windows.clone().unwrap_or_else(|| {
                json!({ "windows": [{ "app_name": screen.app, "title": screen.title, "pid": PID,
                    "window_id": WINDOW, "z_index": 5, "is_on_screen": true, "on_current_space": true }] })
            }),
        ),
        "list_apps" if screen.no_apps > 0 => {
            screen.no_apps -= 1;
            failed(json!({ "ok": false }))
        }
        "list_apps" => (200, json!({ "apps": [{ "name": screen.app, "pid": PID, "bundle_id": screen.bundle }] })),
        "get_window_state" => {
            assert!(args["session"].as_str().unwrap().starts_with("steps-"));
            screen.reads += 1;
            if screen.gone {
                failed(json!({ "ok": false, "error": "window_id_not_found" }))
            } else {
                (200, screen.state())
            }
        }
        "run_steps" => {
            // One step per call, in the session that read the tokens.
            assert_eq!(args["steps"].as_array().unwrap().len(), 1);
            assert!(args["session"].as_str().unwrap().starts_with("steps-"));
            assert_eq!(args["observe"]["since"], Value::Null);
            let step = &args["steps"][0];
            let (tool, inner) = (step["tool"].as_str().unwrap().to_string(), step["args"].clone());
            if inner.get("element_token").is_some() {
                assert!(screen.hit(&inner).is_some(), "a stale token: {inner}");
            }
            screen.acts.push((tool.clone(), inner.clone()));
            let act = script(screen, &tool, &inner);
            let observation = if screen.gone {
                json!({ "ok": false, "error": "window_id_not_found" })
            } else {
                json!({ "ok": true, "state": screen.state() })
            };
            match act {
                Act::Cut => return None,
                Act::Ok => (200, json!({ "ok": true, "executed": 1, "failed_step": null, "observation": observation,
                    "steps": [{ "index": 0, "ok": true, "tool": tool, "message": "Sent, effect not verified: done." }] })),
                Act::Refused => failed(json!({ "ok": false, "executed": 1, "failed_step": 0, "observation": observation,
                    "steps": [{ "index": 0, "ok": false, "phase": "action", "tool": tool, "message": "element_token is stale; read again" }] })),
            }
        }
        other => panic!("unexpected tool {other}"),
    })
}

/// Types for real, everything else changes nothing.
fn typist() -> Script {
    Box::new(|screen, tool, args| {
        if let Some(i) = screen.hit(args) {
            match tool {
                "type_text" => screen.elements[i]["value"] = args["text"].clone(),
                "set_value" => screen.elements[i]["value"] = args["value"].clone(),
                _ => {}
            }
        }
        Act::Ok
    })
}

/// Everything goes but "Senden", and no key in a field "Code".
const TEST: Check = Check {
    step: |_, el, _, _| match el {
        Some(el) if el.names.iter().any(|name| name == "Senden") => {
            UiVerdict::Alone("sendet etwas")
        }
        _ => UiVerdict::Free,
    },
    key: |key, el, app, window| match el {
        Some(el) if el.name == "Code" => UiVerdict::Alone("Feld für einen Code"),
        _ => approvals::ui_key(key, el, app, window),
    },
};

fn orbi(app: &App, name: &str, turn: i64) -> Bot {
    let bot = app.db.create_bot(name, None, "claude", None, None, true);
    app.test_set_run(&bot.id, "user", turn);
    bot
}

fn setup(elements: Vec<Value>, script: Script) -> (Arc<App>, Bot, Mac) {
    let app = test_app();
    let ava = orbi(&app, "Ava", 1);
    let mac = Mac::start(&app, elements, script);
    (app, ava, mac)
}

fn click(name: &str) -> Value {
    json!({ "do": "click", "role": "button", "name": name })
}

fn typing(name: &str, text: &str) -> Value {
    json!({ "do": "type", "role": "textfield", "name": name, "text": text })
}

async fn send(app: &Arc<App>, me: &str, steps: Value) -> Result<Value, ApiError> {
    send_to(app, me, json!({ "app": "probe", "steps": steps })).await
}

async fn send_to(app: &Arc<App>, me: &str, body: Value) -> Result<Value, ApiError> {
    let (target, steps) = parse(&body)?;
    asked(app, me, target, steps, TEST).await
}

/// `[(n, state)]` of the steps that were tried.
fn ran(report: &Value) -> Vec<(u64, &str)> {
    report["ran"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["n"].as_u64().unwrap(), r["state"].as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn four_steps_take_one_driver_call_each() {
    let (app, ava, mac) = setup(
        vec![
            el("AXButton", "Neu\u{a0}anlegen"),
            field("Titel", ""),
            json!({ "role": "AXTextField", "subrole": "AXSearchField", "label": "Suchen", "value": "" }),
        ],
        typist(),
    );
    let report = send(
        &app,
        &ava.id,
        json!([
            click("neu anlegen"),
            typing("Titel", "Mein Brief"),
            { "do": "type", "role": "searchfield", "name": "Suchen", "text": "Rechnung" },
            { "do": "key", "key": "return" },
        ]),
    )
    .await
    .unwrap();
    assert_eq!(report["done"], true, "{report}");
    assert_eq!(
        ran(&report),
        [(1, "done"), (2, "done"), (3, "done"), (4, "done")]
    );
    assert_eq!(report["notRun"], json!([]));
    assert_eq!(mac.acts(), ["click", "type_text", "type_text", "press_key"]);
    // One look before the first step; every later look came with a step.
    assert_eq!(mac.set(|s| s.reads), 1);
    // Return goes to the field that was typed into, not to whatever has the focus.
    assert!(mac.set(|s| s.acts[3].1["element_token"].is_string()));
    let shown = report["screen"].to_string();
    assert!(shown.contains("Mein Brief"), "{shown}");
    assert!(!shown.contains("token"), "{shown}");
    // The ledger knows the steps, never the text.
    let steps = ledger::open_steps(&app.db, &ava.id, 1);
    assert_eq!(steps.len(), 4);
    assert!(steps.iter().all(|step| step.state == State::Done));
    let stored: String = app
        .db
        .conn()
        .query_row(
            "SELECT group_concat(name || role || COALESCE(text_len, '') || (SELECT report FROM ui_batches)) FROM ui_steps",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!stored.contains("Mein Brief") && !stored.contains("Rechnung"));
    assert!(stored.contains("10"), "the length is kept: {stored}");
}

#[tokio::test]
async fn only_exactly_one_whole_name_is_a_target() {
    let elements = vec![
        el("AXButton", "Weiter und zahlungspflichtig bestellen"),
        el("AXButton", "Zurück"),
        el("AXButton", "Zurück"),
        json!({ "role": "AXButton", "label": "Fertig", "enabled": false }),
        el("AXLink", "Hilfe"),
    ];
    let (app, ava, mac) = setup(elements, typist());
    for (name, reason) in [
        ("Weiter", "missing"),
        ("Abbrechen", "missing"),
        ("Zurück", "ambiguous"),
        ("Fertig", "missing"),
        // The role counts, too.
        ("Hilfe", "missing"),
    ] {
        let report = send(&app, &ava.id, json!([click(name), click("Zurück")]))
            .await
            .unwrap();
        assert_eq!(report["reason"], reason, "{name}: {report}");
        assert_eq!(report["ran"], json!([]), "{name}");
        assert_eq!(report["notRun"], json!([1, 2]), "{name}");
        assert!(report["screen"].is_object(), "{name}");
    }
    assert!(mac.acts().is_empty());
}

#[tokio::test]
async fn a_risky_button_stops_the_batch_before_it() {
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter"), el("AXButton", "Senden")],
        typist(),
    );
    let steps = json!([click("Weiter"), click("senden"), click("Weiter")]);
    let report = send(&app, &ava.id, steps).await.unwrap();
    assert_eq!(report["reason"], "risky", "{report}");
    assert_eq!(ran(&report), [(1, "done")]);
    assert_eq!(report["notRun"], json!([2, 3]));
    assert_eq!(mac.acts(), ["click"]);
    // Shortcuts, and Return outside a search field, can do anything.
    for key in ["cmd+s", "return", "space", "backspace"] {
        let report = send(&app, &ava.id, json!([{ "do": "key", "key": key }]))
            .await
            .unwrap();
        assert_eq!(report["reason"], "risky", "{key}: {report}");
    }
    assert_eq!(mac.acts(), ["click"]);
}

#[tokio::test]
async fn a_key_is_judged_by_the_field_it_goes_to() {
    let (app, ava, mac) = setup(vec![field("Titel", ""), field("Code", "")], typist());
    let key = json!({ "do": "key", "key": "backspace" });
    let report = send(&app, &ava.id, json!([typing("Titel", "ab"), key]))
        .await
        .unwrap();
    assert_eq!(report["done"], true, "{report}");
    let report = send(&app, &ava.id, json!([typing("Code", "ab"), key]))
        .await
        .unwrap();
    assert_eq!(report["reason"], "risky", "{report}");
    assert_eq!(mac.acts(), ["type_text", "press_key", "type_text"]);
}

fn probe() -> Target {
    Target {
        app: "Probe".into(),
        window: None,
        pin: None,
    }
}

fn steps_of(steps: Value) -> Vec<Step> {
    serde_json::from_value(steps).unwrap()
}

#[tokio::test]
async fn the_real_check_lets_the_harmless_through_and_nothing_else() {
    let (app, ava, mac) = setup(
        vec![
            el("AXButton", "Senden"),
            field("Titel", ""),
            json!({ "role": "AXTextField", "subrole": "AXSearchField", "label": "Suchen", "value": "" }),
        ],
        typist(),
    );
    let key = |key: &str| json!({ "do": "key", "key": key });
    let search =
        json!({ "do": "type", "role": "searchfield", "name": "Suchen", "text": "Rechnung" });
    for (steps, acts) in [
        (json!([click("Senden")]), 0),
        (json!([typing("Titel", "Brief"), key("return")]), 1),
        (json!([key("backspace")]), 0),
        (json!([key("cmd+s")]), 0),
    ] {
        let steps = steps_of(steps);
        let before = mac.acts().len();
        let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
        assert_eq!(report.reason.as_deref(), Some("risky"), "{steps:?}");
        assert_eq!(mac.acts().len() - before, acts, "{steps:?}");
    }
    let steps = steps_of(json!([
        search,
        key("backspace"),
        key("shift+tab"),
        key("escape")
    ]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert!(report.done, "{report:?}");
    // The field holds the text already, so Return follows without typing again.
    let steps = steps_of(json!([search, key("return")]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert!(report.done, "{report:?}");
}

#[tokio::test]
async fn single_calls_know_the_elements_of_every_look() {
    use crate::operate::seen::Aim;
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|screen, _, _| {
            screen.elements[0]["label"] = json!("Senden");
            Act::Refused
        }),
    );
    let name = || {
        let token = format!("s{:08x}:0", mac.set(|s| s.snapshot));
        match lock(&app.mac_seen).aim(&ava.id, &json!({ "element_token": token })) {
            Aim::Known(known) => known.element.name,
            other => panic!("{other:?}"),
        }
    };
    look(&app, &ava.id, &probe()).await.unwrap();
    assert_eq!(name(), "Weiter");
    // The look that comes with a step counts too, also with one the driver refused.
    let report = send(&app, &ava.id, json!([click("Weiter")])).await.unwrap();
    assert_eq!(ran(&report), [(1, "failed")]);
    assert_eq!(name(), "Senden");
}

#[tokio::test]
async fn a_dropped_run_ends_its_step_and_starts_no_other() {
    for cut in [false, true] {
        let (app, ava, mac) = setup(
            vec![el("AXButton", "Weiter")],
            Box::new(move |_, _, _| {
                std::thread::sleep(Duration::from_millis(400));
                if cut { Act::Cut } else { Act::Ok }
            }),
        );
        let steps = steps_of(json!([click("Weiter"), click("Weiter")]));
        let target = probe();
        let call = run_steps(&app, &ava.id, &target, &steps);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), call)
                .await
                .is_err()
        );
        // On its way it counts as unclear.
        let states = || -> Vec<State> {
            ledger::open_steps(&app.db, &ava.id, 1)
                .iter()
                .map(|step| step.state)
                .collect()
        };
        assert_eq!(states(), [State::Unclear]);
        // The next batch waits until the dropped one is over; it does not hang.
        let free = one_at_a_time(&ava.id);
        drop(
            tokio::time::timeout(Duration::from_secs(5), free)
                .await
                .unwrap(),
        );
        assert_eq!(states(), [if cut { State::Unclear } else { State::Done }]);
        assert_eq!(mac.acts().len(), 1);
    }
}

#[tokio::test]
async fn no_reason_and_no_table_quotes_what_was_typed() {
    // A field without a title is named by its value, and the driver quotes it.
    let (app, ava, mac) = setup(
        vec![field("Titel", "")],
        Box::new(|screen, tool, args| {
            if tool != "type_text" {
                return Act::Refused;
            }
            screen.elements[0]["value"] = args["text"].clone();
            screen.elements[0]["label"] = args["text"].clone();
            Act::Ok
        }),
    );
    let typed = typing("Titel", "Geheimer Plan");
    for (next, reason) in [
        (json!({ "do": "key", "key": "tab" }), "mac"),
        (click("Geheimer Plan"), "missing"),
        (typing("Geheimer Plan", "Neu"), "has_text"),
    ] {
        let steps = steps_of(json!([typed, next]));
        mac.set(|s| s.elements = vec![field("Titel", "")]);
        let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
        assert_eq!(report.reason.as_deref(), Some(reason), "{report:?}");
        assert!(!report.why.unwrap().contains("Plan"));
    }
    for step in ledger::open_steps(&app.db, &ava.id, 1) {
        assert!(!format!("{step:?}").contains("Plan"));
    }
}

#[tokio::test]
async fn the_window_must_stay_the_same_but_its_title_may_change() {
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|screen, _, _| {
            screen.title = "Brief 2".into();
            if screen.acts.len() == 2 {
                screen.other = Some(99);
                screen.title = "Wirklich?".into();
            }
            Act::Ok
        }),
    );
    let steps = json!([click("Weiter"), click("Weiter"), click("Weiter")]);
    let report = send(&app, &ava.id, steps).await.unwrap();
    assert_eq!(report["reason"], "window", "{report}");
    assert_eq!(ran(&report), [(1, "done"), (2, "done")]);
    assert_eq!(report["screen"]["window"], "Wirklich?");
    assert_eq!(mac.acts().len(), 2);
}

#[tokio::test]
async fn a_window_that_closes_ends_the_batch_well_only_after_its_last_step() {
    let closes = || -> Script {
        Box::new(|screen, _, _| {
            screen.gone = true;
            Act::Ok
        })
    };
    let (app, ava, _mac) = setup(vec![el("AXButton", "Fertig")], closes());
    let report = send(&app, &ava.id, json!([click("Fertig")])).await.unwrap();
    assert_eq!(report["done"], true, "{report}");
    assert_eq!(report["screen"], Value::Null);

    let (app, ava, mac) = setup(vec![el("AXButton", "Fertig")], closes());
    let report = send(&app, &ava.id, json!([click("Fertig"), click("Fertig")]))
        .await
        .unwrap();
    assert_eq!(report["reason"], "window", "{report}");
    assert_eq!(ran(&report), [(1, "done")]);
    assert_eq!(mac.acts().len(), 1);
}

#[tokio::test]
async fn a_window_out_of_reach_is_said_honestly() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    mac.set(|s| s.degraded = true);
    let report = send(&app, &ava.id, json!([click("Weiter")])).await.unwrap();
    assert_eq!(report["reason"], "window", "{report}");
    let why = report["why"].as_str().unwrap();
    assert!(
        why.contains("anderen Schreibtisch") && why.contains("bring_to_front"),
        "{why}"
    );
    assert!(mac.acts().is_empty());
}

#[test]
fn the_front_window_of_the_whole_app_name_is_taken() {
    let window = |app: &str, title: &str, id: u64, z: Option<i64>, here: bool| json!({ "app_name": app, "title": title, "pid": 1, "window_id": id, "z_index": z, "on_current_space": here, "is_on_screen": here });
    let list = |windows: Vec<Value>| json!({ "windows": windows });
    let target = |app: &str, title: Option<&str>| Target {
        app: app.into(),
        window: title.map(String::from),
        pin: None,
    };
    let many = list(vec![
        window("Notes Helper", "Brief", 1, Some(9), true),
        window("Probe", "Brief", 2, Some(3), true),
        window("Probe", "Brief an Mia", 3, Some(7), true),
        window("Probe", "Fern", 4, None, false),
    ]);
    let pick = |list: &Value, app: &str, title| {
        pick_window(list, &target(app, title))
            .map(|w| w.id)
            .map_err(|e| e.code)
    };
    assert_eq!(pick(&many, "PROBE", None), Ok(3));
    // The whole title wins over a part of another one.
    assert_eq!(pick(&many, "Probe", Some("brief")), Ok(2));
    assert_eq!(pick(&many, "Probe", Some("mia")), Ok(3));
    assert_eq!(pick(&many, "Notes", None), Err("window"));
    assert_eq!(pick(&many, "Probe", Some("Fern")), Err("window"));
    assert_eq!(pick(&many, "Probe", Some("Nichts")), Err("window"));
    let unclear = list(vec![
        window("Probe", "A", 1, None, true),
        window("Probe", "B", 2, None, true),
    ]);
    assert_eq!(pick(&unclear, "Probe", None), Err("ambiguous"));
    // The window that was seen, whatever is in front now and whatever its title says.
    let pinned = |app: &str, pin| {
        let mut target = target(app, Some("Alter Titel"));
        target.pin = Some(pin);
        pick_window(&many, &target)
            .map(|w| w.id)
            .map_err(|e| e.code)
    };
    assert_eq!(pinned("Probe", (1, 2)), Ok(2));
    for (app, pin) in [
        ("Probe", (2, 2)),
        ("Probe", (1, 9)),
        ("Probe", (1, 4)),
        ("Notes Helper", (1, 2)),
    ] {
        assert_eq!(pinned(app, pin), Err("window"), "{app} {pin:?}");
    }
}

#[tokio::test]
async fn a_broken_connection_is_unclear_and_the_same_batch_never_clicks_twice() {
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|screen, _, _| {
            if screen.acts.len() == 2 {
                Act::Cut
            } else {
                Act::Ok
            }
        }),
    );
    let steps = json!([click("Weiter"), click("Weiter"), click("Weiter")]);
    let report = send(&app, &ava.id, steps.clone()).await.unwrap();
    assert_eq!(report["reason"], "unclear", "{report}");
    assert_eq!(ran(&report), [(1, "done"), (2, "unclear")]);
    assert_eq!(report["notRun"], json!([3]));
    // The Orbi has to look: the answer brings the window.
    assert!(report["screen"].is_object());
    assert_eq!(mac.acts().len(), 2);

    // `botctl` never said that it has the answer: the old result, nothing runs.
    let again = send(&app, &ava.id, steps.clone()).await.unwrap();
    assert_eq!(again["repeated"], true);
    assert_eq!(again["id"], report["id"]);
    assert_eq!(again["ran"], report["ran"]);
    assert!(again["screen"].is_object());
    assert_eq!(mac.acts().len(), 2);
    // Another batch is another matter.
    let other = send(&app, &ava.id, json!([click("weiter")])).await.unwrap();
    assert_eq!(other["repeated"], Value::Null);
    assert_eq!(mac.acts().len(), 3);

    // Delivered: the same batch is meant.
    let id = report["id"].as_str().unwrap();
    ledger::delivered(&app.db, "someone else", id).unwrap();
    let kept = send(&app, &ava.id, steps.clone()).await.unwrap();
    assert_eq!(kept["repeated"], true);
    ledger::delivered(&app.db, &ava.id, id).unwrap();
    let anew = send(&app, &ava.id, steps).await.unwrap();
    assert_eq!(anew["done"], true, "{anew}");
    assert_eq!(mac.acts().len(), 6);
}

#[tokio::test]
async fn the_same_batch_twice_at_once_runs_once() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    let steps = json!([click("Weiter")]);
    let (one, two) = tokio::join!(
        send(&app, &ava.id, steps.clone()),
        send(&app, &ava.id, steps)
    );
    let repeated = [one.unwrap(), two.unwrap()]
        .iter()
        .filter(|r| r["repeated"] == true)
        .count();
    assert_eq!(repeated, 1);
    assert_eq!(mac.acts().len(), 1);
}

#[tokio::test]
async fn a_mac_that_leaves_in_the_middle_is_waited_for() {
    let app = test_app();
    let ava = orbi(&app, "Ava", 1);
    let socket = app.cfg.mac_socket_dir.join("m.sock");
    let _mac = Mac::start(
        &app,
        vec![el("AXButton", "Weiter")],
        Box::new(move |_, _, _| {
            let _ = std::fs::remove_file(&socket);
            Act::Ok
        }),
    );
    let report = send(&app, &ava.id, json!([click("Weiter"), click("Weiter")]))
        .await
        .unwrap();
    assert_eq!(report["done"], false, "{report}");
    let why = report["why"].as_str().unwrap();
    assert!(why.contains("weckt dich"), "{why}");
    assert!(app.waits_for_mac(&ava.id));
}

#[tokio::test]
async fn a_batch_of_an_ended_turn_never_makes_the_next_one_wait() {
    let app = test_app();
    let ava = orbi(&app, "Ava", 1);
    let socket = app.cfg.mac_socket_dir.join("m.sock");
    let (later, me) = (app.clone(), ava.id.clone());
    let _mac = Mac::start(
        &app,
        vec![el("AXButton", "Weiter")],
        Box::new(move |_, _, _| {
            // The user stopped it and wrote something else; then the Mac goes away.
            later.test_set_run(&me, "user", 2);
            let _ = std::fs::remove_file(&socket);
            Act::Cut
        }),
    );
    let _ = send(&app, &ava.id, json!([click("Weiter"), click("Weiter")])).await;
    assert!(!app.waits_for_mac(&ava.id));
}

#[tokio::test]
async fn a_batch_goes_on_to_the_ledger_when_its_caller_is_gone() {
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|_, _, _| {
            std::thread::sleep(Duration::from_millis(400));
            Act::Ok
        }),
    );
    let call = send(&app, &ava.id, json!([click("Weiter")]));
    assert!(
        tokio::time::timeout(Duration::from_millis(200), call)
            .await
            .is_err()
    );
    for _ in 0..100 {
        let steps = ledger::open_steps(&app.db, &ava.id, 1);
        if steps.iter().any(|step| step.state == State::Done) {
            assert_eq!(mac.acts().len(), 1);
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the step never ended");
}

#[test]
fn a_restart_makes_a_begun_step_unclear_and_keeps_the_batch() {
    let app = test_app();
    let ava = orbi(&app, "Ava", 5);
    let batch = |turn| Batch {
        id: "b1".into(),
        me: ava.id.clone(),
        turn,
        order: 5,
    };
    ledger::open(&app.db, &batch(5), "h", 3).unwrap();
    let entry = |n, name: &str| Entry {
        n,
        kind: "click",
        role: "button".into(),
        name: name.into(),
        text_len: None,
    };
    ledger::write(&app.db, &batch(5), &entry(1, "Neu"), Some(State::Done)).unwrap();
    ledger::write(&app.db, &batch(5), &entry(2, "Weiter"), None).unwrap();
    ledger::migrate(&app.db.conn()).unwrap();
    let state: String = app
        .db
        .conn()
        .query_row("SELECT state FROM ui_steps WHERE n = 2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "unclear");
    // The turn that goes on is a new message with the same order.
    let old = ledger::undelivered(&app.db, &batch(9), "h")
        .unwrap()
        .unwrap();
    assert_eq!(old.report, None);
    let report = json!(cut_off(&app, &old));
    assert_eq!(ran(&report), [(1, "done"), (2, "unclear")]);
    assert_eq!(report["notRun"], json!([3]));
    assert_eq!(ledger::undelivered(&app.db, &batch(9), "x").unwrap(), None);
    let note = ledger::summary(&app.db, &ava.id, 5).unwrap();
    assert!(
        note.contains("erledigt: Klick auf „Neu“")
            && note.contains("geschehen ist: Klick auf „Weiter“"),
        "{note}"
    );
    assert_eq!(ledger::summary(&app.db, &ava.id, 6), None);
}

#[tokio::test]
async fn a_stopped_turn_ends_the_batch_before_the_next_step() {
    let app = test_app();
    let ava = orbi(&app, "Ava", 1);
    let (stopper, id) = (app.clone(), ava.id.clone());
    let mac = Mac::start(
        &app,
        vec![el("AXButton", "Weiter")],
        Box::new(move |_, _, _| {
            stopper.test_abort_run(&id);
            Act::Ok
        }),
    );
    let report = send(&app, &ava.id, json!([click("Weiter"), click("Weiter")]))
        .await
        .unwrap();
    assert_eq!(report["reason"], "stopped", "{report}");
    assert_eq!(ran(&report), [(1, "done")]);
    assert_eq!(mac.acts().len(), 1);
}

#[tokio::test]
async fn private_apps_orbitbot_and_a_mac_in_use_are_closed() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    let steps = json!([click("Weiter")]);
    for name in ["Nachrichten", "Mail", "Kontakte"] {
        let report = send_to(&app, &ava.id, json!({ "app": name, "steps": steps }))
            .await
            .unwrap();
        assert_eq!(report["reason"], "private", "{name}: {report}");
    }
    let own = send_to(&app, &ava.id, json!({ "app": "OrbitBot", "steps": steps }))
        .await
        .unwrap_err();
    assert_eq!(own.code, "own_app");
    let ben = orbi(&app, "Ben", 2);
    assert_eq!(app.take_mac_ui(&ben.id), Ok(()));
    let report = send(&app, &ava.id, steps.clone()).await.unwrap();
    assert_eq!(report["reason"], "busy", "{report}");
    assert!(report["why"].as_str().unwrap().contains("Ben"));
    // Without a running turn there is nothing to do it for.
    let cleo = app.db.create_bot("Cleo", None, "claude", None, None, true);
    let none = send(&app, &cleo.id, steps).await.unwrap_err();
    assert_eq!(none.code, "no_running_turn");
    assert!(mac.acts().is_empty());
}

#[tokio::test]
async fn text_is_never_typed_twice_or_over_other_text() {
    let (app, ava, mac) = setup(
        vec![field("Titel", "Mein\u{a0}Brief"), field("Ort", "Bonn")],
        typist(),
    );
    let report = send(&app, &ava.id, json!([typing("Titel", "Mein Brief")]))
        .await
        .unwrap();
    assert_eq!(ran(&report), [(1, "done")], "{report}");
    let report = send(&app, &ava.id, json!([typing("Ort", "Köln")]))
        .await
        .unwrap();
    assert_eq!(report["reason"], "has_text", "{report}");
    assert_eq!(report["ran"], json!([]));
    let why = report["why"].as_str().unwrap();
    assert!(!why.contains("Bonn") && !why.contains("Köln"), "{why}");
    assert!(mac.acts().is_empty());
    let mut replace = typing("Ort", "Köln");
    replace["replace"] = json!(true);
    let report = send(&app, &ava.id, json!([replace])).await.unwrap();
    assert_eq!(report["done"], true, "{report}");
    assert_eq!(mac.acts(), ["set_value"]);
}

#[tokio::test]
async fn typed_text_is_checked_in_the_window() {
    // Nothing arrives: it surely failed. Something else arrives: unclear.
    for (arrives, state, reason) in [("", "failed", "mac"), ("Mein Bri", "unclear", "unclear")] {
        let (app, ava, mac) = setup(
            vec![field("Titel", "")],
            Box::new(move |screen, _, _| {
                screen.set("Titel", arrives);
                Act::Ok
            }),
        );
        let report = send(&app, &ava.id, json!([typing("Titel", "Mein Brief")]))
            .await
            .unwrap();
        assert_eq!(ran(&report), [(1, state)], "{report}");
        assert_eq!(report["reason"], reason);
        assert_eq!(mac.acts().len(), 1);
    }
    // The connection breaks, but the text is there.
    let (app, ava, _mac) = setup(
        vec![field("Titel", "")],
        Box::new(|screen, _, _| {
            screen.set("Titel", "Mein Brief");
            Act::Cut
        }),
    );
    let report = send(&app, &ava.id, json!([typing("Titel", "Mein Brief")]))
        .await
        .unwrap();
    assert_eq!(report["done"], true, "{report}");
}

#[tokio::test]
async fn a_field_named_by_its_value_is_found_again() {
    let (app, ava, _mac) = setup(
        vec![field("Alt", "Alt"), field("Ort", "Bonn")],
        Box::new(|screen, _, _| {
            screen.elements[0] = field("Neu", "Neu");
            Act::Ok
        }),
    );
    let mut step = typing("Alt", "Neu");
    step["replace"] = json!(true);
    let report = send(&app, &ava.id, json!([step])).await.unwrap();
    assert_eq!(report["done"], true, "{report}");
}

#[tokio::test]
async fn a_refused_step_did_not_happen() {
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|_, _, _| Act::Refused),
    );
    let report = send(&app, &ava.id, json!([click("Weiter"), click("Weiter")]))
        .await
        .unwrap();
    assert_eq!(ran(&report), [(1, "failed")], "{report}");
    assert_eq!(report["reason"], "mac");
    assert_eq!(mac.acts().len(), 1);
    // Nothing happened, so the same batch may simply run again.
    let again = send(&app, &ava.id, json!([click("Weiter"), click("Weiter")]))
        .await
        .unwrap();
    assert_eq!(again["repeated"], Value::Null);
}

#[tokio::test]
async fn waiting_looks_until_the_text_is_there() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    let shared = mac.screen.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        lock(&shared)
            .elements
            .push(el("AXStaticText", "Alles gespeichert"));
    });
    let steps = json!([{ "do": "wait", "text": "gespeichert" }, click("Weiter")]);
    let report = send(&app, &ava.id, steps).await.unwrap();
    assert_eq!(report["done"], true, "{report}");
    let steps = json!([{ "do": "wait", "text": "Nie", "seconds": 1 }, click("Weiter")]);
    let report = send(&app, &ava.id, steps).await.unwrap();
    assert_eq!(report["reason"], "timeout", "{report}");
    assert_eq!(ran(&report), [(1, "failed")]);
    assert_eq!(mac.acts(), ["click"]);
}

#[tokio::test]
async fn wrong_input_names_the_step_and_never_the_text() {
    let (app, ava, mac) = setup(vec![field("Titel", "")], typist());
    app.vault
        .save(
            &app.db,
            None,
            "BANK",
            "api_key",
            &json!({ "value": "geheim-1234" }),
        )
        .unwrap();
    let mut many = vec![click("Weiter"); 11];
    let bad = [
        (json!([]), "1 bis 10"),
        (json!(many.split_off(0)), "1 bis 10"),
        (json!([click("Titel"), { "do": "tap" }]), "Schritt 2"),
        (
            json!([{ "do": "type", "role": "field", "name": "Titel", "text": "Gurke", "x": 1 }]),
            "Schritt 1",
        ),
        (json!([typing("Titel", "a\nb")]), "Zeilenumbruch"),
        (json!([typing("Titel", &"x".repeat(2001))]), "2000"),
        (json!([click(" ")]), "name"),
        (
            json!([{ "do": "click", "role": "dings", "name": "A" }]),
            "Rolle",
        ),
        (
            json!([{ "do": "wait", "text": "A", "seconds": 11 }]),
            "seconds",
        ),
        (
            json!([{ "do": "scroll", "direction": "quer" }]),
            "direction",
        ),
        (
            json!([click("Titel"), typing("Titel", "Code geheim-1234")]),
            "Schritt 2: text enthält",
        ),
    ];
    for (steps, part) in bad {
        let error = send(&app, &ava.id, steps).await.unwrap_err();
        assert_eq!(error.status, StatusCode::BAD_REQUEST, "{part}");
        assert!(error.error.contains(part), "{part}: {}", error.error);
        assert!(
            !error.error.contains("Gurke") && !error.error.contains("geheim-1234"),
            "{}",
            error.error
        );
    }
    assert!(mac.acts().is_empty());
}

#[test]
fn the_answer_shows_little_and_no_secrets() {
    let app = test_app();
    let mut elements = vec![
        json!({ "role": "AXButton", "subrole": "AXCloseButton", "label": "Schließen" }),
        json!({ "role": "AXTextField", "subrole": "AXSecureTextField", "label": "Kennwort", "value": "hunter2" }),
        el("AXRow", &"z".repeat(300)),
    ];
    elements.extend((0..80).map(|i| el("AXStaticText", &format!("Text {i}"))));
    elements.extend((0..80).map(|i| el("AXButton", &format!("Knopf {i}"))));
    let view = seen::parse_view(&json!({ "app_name": "Probe", "window_title": "Brief", "pid": 1, "window_id": 2, "elements": elements }))
        .unwrap();
    let shown = present(&app, &view);
    assert_eq!(shown.elements.len(), 60);
    // It says that something is missing, also when only a name is cut.
    assert!(shown.truncated && !view.truncated);
    let text = json!(shown).to_string();
    assert!(text.contains("Kennwort") && text.contains("Knopf 0") && text.contains("Text 0"));
    assert!(!text.contains("hunter2") && !text.contains("Schließen"));
    let row = view.elements[2].clone();
    let all = view.elements.clone();
    let one = present(
        &app,
        &View {
            elements: vec![row],
            ..view
        },
    );
    assert_eq!(one.elements[0].name.chars().count(), 120);
    assert!(one.truncated);
    // What only decorates the window is not missing.
    let small = View {
        elements: all[..2].to_vec(),
        ..one
    };
    let shown = present(
        &app,
        &View {
            truncated: false,
            ..small
        },
    );
    assert_eq!((shown.elements.len(), shown.truncated), (1, false));
}

/// Without a title the driver names a field by what it holds.
fn untitled(text: &str) -> Value {
    json!({ "role": "AXTextArea", "label": text, "value": text })
}

fn into(name: &str, text: &str) -> Value {
    json!({ "do": "type", "role": "textarea", "name": name, "text": text })
}

#[tokio::test]
async fn a_button_is_judged_by_all_its_labels() {
    let arrow = json!({ "role": "AXButton", "label": "Pfeil nach oben", "description": "Senden" });
    let (app, ava, mac) = setup(vec![arrow], typist());
    let report = send(&app, &ava.id, json!([click("Pfeil nach oben")]))
        .await
        .unwrap();
    assert_eq!(report["reason"], "risky", "{report}");
    assert!(mac.acts().is_empty());
}

#[tokio::test]
async fn a_pinned_window_is_the_only_one() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    let window = |id: u64, z: i64, title: &str| json!({ "app_name": "Probe", "title": title, "pid": PID, "window_id": id, "z_index": z });
    let steps = steps_of(json!([click("Weiter")]));
    let view = look(&app, &ava.id, &probe()).await.unwrap();
    let target = Target {
        window: Some("Brief".into()),
        pin: Some((view.pid as i64, view.window_id as i64)),
        ..probe()
    };
    // Another window came to the front, and the title is a new one.
    let chat = window(42, 9, "Brief an den Chef");
    mac.set(|s| s.windows = Some(json!({ "windows": [chat, window(WINDOW, 5, "Neu")] })));
    let report = run_steps(&app, &ava.id, &target, &steps).await.unwrap();
    assert!(report.done, "{report:?}");
    assert_eq!(report.full.window_id, WINDOW);
    // Only the other one is left.
    mac.set(|s| s.windows = Some(json!({ "windows": [chat] })));
    let report = run_steps(&app, &ava.id, &target, &steps).await.unwrap();
    assert_eq!(report.reason.as_deref(), Some("window"), "{report:?}");
    assert_eq!(mac.acts().len(), 1);
    // Nobody can set it from outside.
    let body = json!({ "app": "Probe", "pin": [1, 2], "steps": [click("Weiter")] });
    assert_eq!(parse(&body).unwrap().0.pin, None);
}

#[tokio::test]
async fn the_server_itself_gets_the_whole_window() {
    let mut elements: Vec<Value> = (0..90)
        .map(|i| el("AXButton", &format!("Knopf {i}")))
        .collect();
    elements.push(el("AXRow", &"z".repeat(300)));
    let (app, ava, _mac) = setup(elements, typist());
    let steps = steps_of(json!([click("Knopf 89")]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    let screen = report.screen.as_ref().unwrap();
    assert_eq!((screen.elements.len(), screen.truncated), (60, true));
    assert!(report.full.elements.len() > 90 && !report.full.truncated);
    let longest = report.full.elements.iter().map(|el| el.name.len()).max();
    assert_eq!(longest, Some(300));
    assert_eq!(json!(report).get("full"), None);
}

#[tokio::test]
async fn orbitbot_in_a_browser_is_closed_but_not_a_folder_of_that_name() {
    let steps = json!([click("Weiter"), click("Weiter")]);
    let to = |app: &str| json!({ "app": app, "steps": steps });
    for (name, title, closed) in [
        ("Safari", "(3) OrbitBot · Dein Team aus Orbis", true),
        ("Google Chrome", "Chats – orbitbot – Google Chrome", true),
        ("Safari", "OrbitBots Welt", false),
        ("Finder", "OrbitBot", false),
        ("TextEdit", "OrbitBot.txt", false),
    ] {
        let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
        mac.set(|s| (s.app, s.title) = (name, title.into()));
        let result = send_to(&app, &ava.id, to(name)).await;
        if closed {
            assert_eq!(result.unwrap_err().code, "own_app", "{title}");
            assert!(mac.acts().is_empty());
        } else {
            assert_eq!(result.unwrap()["done"], true, "{title}");
        }
    }
    // A click inside the batch opens it.
    let (app, ava, mac) = setup(
        vec![el("AXButton", "Weiter")],
        Box::new(|screen, _, _| {
            screen.title = "OrbitBot".into();
            Act::Ok
        }),
    );
    mac.set(|s| (s.app, s.bundle) = ("Surfer", "org.mozilla.surfer"));
    let report = send_to(&app, &ava.id, to("Surfer")).await.unwrap();
    assert_eq!(report["reason"], "private", "{report}");
    assert_eq!(ran(&report), [(1, "done")]);
    assert_eq!(report["screen"], Value::Null);
    assert_eq!(mac.acts().len(), 1);
}

#[tokio::test]
async fn an_app_is_known_by_its_bundle_or_not_used() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    let steps = json!([click("Weiter")]);
    // One failure is asked again, two end it.
    mac.set(|s| s.no_apps = 1);
    let report = send(&app, &ava.id, steps.clone()).await.unwrap();
    assert_eq!(report["done"], true, "{report}");
    mac.set(|s| s.no_apps = 2);
    let error = run_steps(&app, &ava.id, &probe(), &steps_of(steps.clone()))
        .await
        .unwrap_err();
    // Not 400: that would blame the steps.
    assert_eq!(error.status, StatusCode::BAD_GATEWAY);
    // The settings under a name in another language.
    mac.set(|s| {
        (s.app, s.bundle) = ("Réglages Système", "com.apple.systempreferences");
    });
    let body = json!({ "app": "Réglages Système", "steps": steps });
    let report = send_to(&app, &ava.id, body.clone()).await.unwrap();
    assert_eq!(report["reason"], "private", "{report}");
    // A process the Mac does not list.
    mac.set(|s| {
        s.windows = Some(json!({ "windows": [{ "app_name": s.app, "title": "A", "pid": 1, "window_id": 2, "z_index": 1 }] }));
    });
    let report = send_to(&app, &ava.id, body).await.unwrap();
    assert_eq!(report["reason"], "private", "{report}");
    assert_eq!(mac.acts().len(), 1);
}

#[tokio::test]
async fn a_look_ends_with_its_time() {
    let (app, ava, mac) = setup(vec![el("AXButton", "Weiter")], typist());
    mac.set(|s| s.slow = Duration::from_millis(700));
    let started = Instant::now();
    let limit = Duration::from_millis(300);
    let late = look_within(&app, &ava.id, &probe(), limit).await;
    assert_eq!(late.unwrap_err().status, StatusCode::GATEWAY_TIMEOUT);
    assert!(started.elapsed() < Duration::from_millis(650));
    // Waiting for another batch, looking and the steps fit into the whole.
    assert!(WHOLE < Duration::from_secs(110));
    assert!(LOOK + TOTAL + SPARE < WHOLE);
}

#[tokio::test]
async fn a_field_without_a_title_is_found_by_nothing_or_by_its_start() {
    let long = "Das ist ein langer Text in einem Feld ohne Titel. ".repeat(10);
    let shown = cut(&long, SHOWN_CHARS);
    let (app, ava, mac) = setup(vec![untitled(""), untitled(&long)], typist());
    let mut other = into(&shown, "Neu");
    other["replace"] = json!(true);
    let steps = steps_of(json!([into("", "Hallo"), other]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert!(report.done, "{report:?}");
    let value = |i: usize| mac.set(|s| s.elements[i]["value"].clone());
    assert_eq!((value(0), value(1)), (json!("Hallo"), json!("Neu")));
    // Two fit, or the name is only a few words: nothing is typed.
    let acts = mac.acts().len();
    for (elements, name, reason) in [
        (vec![untitled(""), untitled("")], "", "ambiguous"),
        (
            vec![untitled(&long), untitled(&format!("{long}!"))],
            shown.as_str(),
            "ambiguous",
        ),
        (vec![untitled(&long)], "Das ist ein…", "missing"),
        (vec![field("Titel", "")], "", "missing"),
    ] {
        mac.set(|s| s.elements = elements);
        let steps = steps_of(json!([into(name, "Hallo")]));
        let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
        assert_eq!(report.reason.as_deref(), Some(reason), "{name}: {report:?}");
        assert!(!report.why.unwrap().contains("langer"));
    }
    assert_eq!(mac.acts().len(), acts);
    // A button always needs its name.
    let error = send(&app, &ava.id, json!([click("")])).await.unwrap_err();
    assert_eq!(error.code, "bad_step");
    // On a web page such a field may be one for a card.
    mac.set(|s| {
        (s.app, s.elements) = ("Safari", vec![untitled("")]);
    });
    let target = Target {
        app: "Safari".into(),
        ..probe()
    };
    let steps = steps_of(json!([into("", "Hallo")]));
    let report = run_steps(&app, &ava.id, &target, &steps).await.unwrap();
    assert_eq!(report.reason.as_deref(), Some("risky"), "{report:?}");
}

#[tokio::test]
async fn content_is_no_name() {
    // A chat field that holds "Suche" is no search field: Return would send it.
    let (app, ava, mac) = setup(
        vec![untitled("")],
        Box::new(|screen, _, args| {
            screen.elements[0] = untitled(args["text"].as_str().unwrap_or("Suche"));
            Act::Ok
        }),
    );
    let steps = steps_of(json!([into("", "Suche"), { "do": "key", "key": "return" }]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert_eq!(report.reason.as_deref(), Some("risky"), "{report:?}");
    assert_eq!(mac.acts(), ["type_text"]);
    // In the Finder it ends the renaming.
    mac.set(|s| (s.app, s.elements) = ("Finder", vec![untitled("")]));
    let finder = Target {
        app: "Finder".into(),
        ..probe()
    };
    let report = run_steps(&app, &ava.id, &finder, &steps).await.unwrap();
    assert!(report.done, "{report:?}");
    // A click on such a field, or a refused one, never tells what it holds.
    let secret = "Meine Diagnose ist geheim";
    mac.set(|s| (s.app, s.elements) = ("Probe", vec![untitled(secret)]));
    let steps = steps_of(
        json!([{ "do": "click", "role": "textarea", "name": secret }, into(secret, "Neu")]),
    );
    mac.set(|s| s.windows = None);
    let report = run_steps(&app, &ava.id, &probe(), &steps[1..])
        .await
        .unwrap();
    assert_eq!(report.reason.as_deref(), Some("has_text"), "{report:?}");
    assert!(!report.why.unwrap().contains("Diagnose"));
    run_steps(&app, &ava.id, &probe(), &steps[..1])
        .await
        .unwrap();
    let note = ledger::summary(&app.db, &ava.id, 1).unwrap();
    assert!(
        note.contains("Klick auf „…“") && !note.contains("Diagnose"),
        "{note}"
    );
}

#[tokio::test]
async fn a_text_about_a_terminal_is_no_terminal() {
    let text = "Treffpunkt am Flughafen, Terminal 2";
    let (app, ava, mac) = setup(vec![untitled(text)], typist());
    let mut step = into(text, "Neu");
    step["replace"] = json!(true);
    let steps = steps_of(json!([step]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert!(report.done, "{report:?}");
    // A field that is really called so still is one.
    let zsh = json!({ "role": "AXTextArea", "label": "Terminal 1, zsh", "value": "" });
    mac.set(|s| s.elements = vec![zsh]);
    let steps = steps_of(json!([into("Terminal 1, zsh", "ls")]));
    let report = run_steps(&app, &ava.id, &probe(), &steps).await.unwrap();
    assert_eq!(report.reason.as_deref(), Some("risky"), "{report:?}");
}

#[tokio::test]
async fn the_route_takes_the_word_that_the_answer_arrived() {
    let (app, ava, mac) = setup(vec![field("Titel", "Brief")], typist());
    let post = |body: Value| {
        route(
            Extract(app.clone()),
            Extension(Caller(ava.id.clone())),
            Json(body),
        )
    };
    assert_eq!(post(json!({})).await.unwrap_err().code, "bad_app");
    let steps = json!([{ "do": "wait", "text": "Brief" }]);
    let answer = post(json!({ "app": "Probe", "steps": steps }))
        .await
        .unwrap();
    let body = axum::body::to_bytes(answer.into_body(), 100_000)
        .await
        .unwrap();
    let report: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(report["done"], true, "{report}");
    post(json!({ "seen": report["id"] })).await.unwrap();
    let delivered: Option<i64> = app
        .db
        .conn()
        .query_row("SELECT delivered_at FROM ui_batches", [], |r| r.get(0))
        .unwrap();
    assert!(delivered.is_some());
    assert!(mac.acts().is_empty());
}

/// Straight on a Mac, in the mode "allow everything": what leaves the sandbox reaches the Mac only
/// after the user's own yes, on each of the three routes.
#[tokio::test(flavor = "multi_thread")]
async fn a_way_out_of_the_sandbox_waits_for_the_user_on_every_route() {
    use axum::extract::{Query, State};
    use axum::http::{HeaderMap, header};
    let (app, dir, _) = crate::on_mac::test_jail::mac_app();
    let ava = orbi(&app, "Ava", 1);
    app.db
        .set_new_approval_mode(&ava.id, crate::approval_review::ApprovalMode::All)
        .unwrap();
    let mac = Mac::start(&app, vec![el("AXButton", "Weiter")], typist());
    mac.set(|s| (s.app, s.bundle) = ("Finder", "com.apple.finder"));
    for route in ["run", "push", "ui"] {
        let (app2, me) = (app.clone(), Caller(ava.id.clone()));
        let answer = tokio::spawn(async move {
            let (state, me) = (State(app2), Extension(me));
            match route {
                "run" => {
                    let body = json!({ "command": "open /tmp/x.command" });
                    crate::orbi_mac_run(state, me, Json(body)).await
                }
                "push" => {
                    let path = "~/Library/LaunchAgents/x.plist";
                    let query = Query([("path".to_string(), path.to_string())].into());
                    let mut headers = HeaderMap::new();
                    headers.insert(header::CONTENT_LENGTH, "1".parse().unwrap());
                    crate::orbi_mac_push(state, me, query, headers, "x".into()).await
                }
                _ => {
                    let args = json!({ "pid": PID, "window_id": WINDOW, "x": 1, "y": 1 });
                    let body = json!({ "tool": "double_click", "args": args });
                    crate::orbi_mac_ui(state, me, Json(body)).await
                }
            }
        });
        let asked = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(asked) = app.db.pending_approvals(Some(&ava.id)).pop() {
                    return asked;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{route}: no card"));
        assert!(
            asked.kind.starts_with("mac_escape:"),
            "{route}: {}",
            asked.kind
        );
        assert!(!asked.always_allow, "{route}");
        app.decide(asked.id, "denied").unwrap();
        let answer = answer.await.unwrap().unwrap();
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{route}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn windows_that_start_programs_are_closed_for_steps_on_a_mac_only() {
    let (mac_app, dir, _) = crate::on_mac::test_jail::mac_app();
    for (app, closed) in [(mac_app, true), (test_app(), false)] {
        let ava = orbi(&app, "Ava", 1);
        let mac = Mac::start(&app, vec![el("AXButton", "Weiter")], typist());
        mac.set(|s| (s.app, s.bundle) = ("Finder", "com.apple.finder"));
        let body = json!({ "app": "Finder", "steps": [click("Weiter")] });
        let report = send_to(&app, &ava.id, body).await.unwrap();
        assert_eq!(report["reason"] == "private", closed, "{report}");
        assert_eq!(mac.acts().is_empty(), closed, "{report}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn steps_type_only_into_known_apps_straight_on_a_mac() {
    let (mac_app, dir, _) = crate::on_mac::test_jail::mac_app();
    let ava = orbi(&mac_app, "Ava", 1);
    let mac = Mac::start(
        &mac_app,
        vec![el("AXTextArea", "Text"), el("AXButton", "Weiter")],
        typist(),
    );
    let batch = |steps: Value| json!({ "app": "Probe", "steps": steps });
    let write = json!({ "do": "type", "role": "textarea", "name": "Text", "text": "Hallo" });
    // Clicking in it stays possible.
    let report = send_to(&mac_app, &ava.id, batch(json!([click("Weiter")])))
        .await
        .unwrap();
    assert_eq!(report["done"], true, "{report}");
    let before = mac.acts().len();
    let report = send_to(&mac_app, &ava.id, batch(json!([write])))
        .await
        .unwrap();
    assert_eq!(report["reason"], "risky", "{report}");
    assert_eq!(mac.acts().len(), before);
    mac.set(|s| s.bundle = "com.apple.TextEdit");
    let report = send_to(&mac_app, &ava.id, batch(json!([write])))
        .await
        .unwrap();
    assert_eq!(report["done"], true, "{report}");
    let _ = std::fs::remove_dir_all(&dir);
}
