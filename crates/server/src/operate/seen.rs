//! The last looks of each Orbi at windows of the Mac: which element a token names. So a single
//! call (`botctl mac ui`) is judged by the real label and not only by its `--purpose`, and the
//! server need not ask the Mac again which app a process number belongs to.
//!
//! Held in memory only, a few looks per Orbi. An element nobody saw is unknown, and the call goes
//! on as before.

use super::{Element, View};
use crate::approvals::UiElement;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Looks kept per Orbi. An old token is refused by the driver anyway.
const MAX_LOOKS: usize = 6;
const MAX_ORBIS: usize = 32;
const MAX_ITEMS: usize = 5_000;
/// Longest kept label. Both ends stay, so filler cannot push the real words out.
const MAX_NAME: usize = 1_000;
/// How long the app behind a process or window number counts as known.
const APP_FRESH: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Frame {
    fn read(value: &Value) -> Option<Self> {
        let side = |key: &str| value[key].as_f64();
        Some(Self {
            x: side("x")?,
            y: side("y")?,
            w: side("w").or_else(|| side("width"))?,
            h: side("h").or_else(|| side("height"))?,
        })
        .filter(|frame| frame.w > 0.0 && frame.h > 0.0)
    }

    fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    fn area(&self) -> f64 {
        self.w * self.h
    }
}

#[derive(Debug, Clone)]
struct Item {
    element: UiElement,
    /// Its name is what somebody typed into it (`batch::is_content`).
    content: bool,
    /// On the screen, the space of `scope:"desktop"`.
    screen: Option<Frame>,
    /// On the screenshot of the same look, the space of a click with `x` and `y`.
    shot: Option<Frame>,
}

impl Item {
    /// The element without a name that is only its content: a note about "Terminal 2" is no
    /// terminal. To find it again the content does count ([`Target::again`]).
    fn judged(&self) -> UiElement {
        let mut element = self.element.clone();
        if self.content {
            element.names.remove(0);
            element.name = clip(whole_name(&element.names));
        }
        element
    }
}

#[derive(Debug, Clone)]
struct Look {
    snapshot: String,
    pid: Option<i64>,
    window_id: Option<i64>,
    app: String,
    title: String,
    items: HashMap<u64, Item>,
}

/// What the server knows about the element a call names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub element: UiElement,
    pub app: String,
}

/// What a call says about its element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aim {
    /// It names no element and no point.
    Nothing,
    /// It names one the server never saw.
    Unknown,
    Known(Known),
}

#[derive(Debug, Default)]
pub struct Seen {
    /// By Orbi, the newest look last.
    looks: HashMap<String, VecDeque<Look>>,
    /// The apps behind a process or window number, as the Mac listed them.
    apps: HashMap<(&'static str, i64), (Instant, Vec<String>)>,
}

impl Seen {
    /// Keeps the look in `answer`, the answer to a call with `args`. Anything else keeps nothing.
    pub fn remember(&mut self, me: &str, args: &Value, answer: &Value) {
        let state = state_of(answer);
        let Some(look) = self.read_look(me, args, state) else {
            return;
        };
        // The driver just checked that the window belongs to this process: the app is still it.
        for (key, id) in [("pid", look.pid), ("window_id", look.window_id)] {
            if let Some(id) = id
                && let Some((at, names)) = self.apps.get_mut(&(key, id))
                && names.contains(&look.app)
            {
                *at = Instant::now();
            }
        }
        if !self.looks.contains_key(me) && self.looks.len() >= MAX_ORBIS {
            self.looks.clear();
        }
        let looks = self.looks.entry(me.to_string()).or_default();
        // The driver stops when idle and then counts from 1 again: what an older run of it said
        // must not name the tokens of this one. The ids have one length, so text order counts.
        if looks.iter().any(|old| old.snapshot >= look.snapshot) {
            looks.clear();
        }
        looks.push_back(look);
        while looks.len() > MAX_LOOKS {
            looks.pop_front();
        }
    }

    fn read_look(&self, me: &str, args: &Value, state: &Value) -> Option<Look> {
        if state["degraded"] == true {
            return None;
        }
        let text = ["tree_diff", "tree_markdown", "text"]
            .iter()
            .find_map(|key| state[*key].as_str())
            .unwrap_or_default();
        let elements = state["elements"].as_array();
        let snapshot = state["snapshot_id"]
            .as_str()
            .map(String::from)
            .or_else(|| {
                let token = elements?.first()?["element_token"].as_str()?;
                Some(token.split_once(':')?.0.to_string())
            })
            .or_else(|| {
                let (_, rest) = text.split_once("snapshot_id=")?;
                snapshots(rest).next()
            })?;
        let mut items = HashMap::new();
        // Only the changes came back: the other rows keep their number, unless the driver says
        // that numbers moved. Then only what is listed is known.
        if let Some(diff) = state["tree_diff"].as_str()
            && !diff.contains("reindexed:")
            && let Some(base) = self.base(me, args, state, diff, &snapshot)
        {
            items.clone_from(&base.items);
            for line in diff.lines() {
                if let Some((row, _)) = row_of(line) {
                    items.remove(&row);
                }
            }
        }
        let is_diff = state["tree_diff"].is_string();
        for line in text.lines() {
            // A removed row bears the number of the old look.
            if let Some((row, element)) = row_of(line)
                && !(is_diff && line.trim_start().starts_with('-'))
                && items.len() < MAX_ITEMS
            {
                items.insert(
                    row,
                    Item {
                        element,
                        content: false,
                        screen: None,
                        shot: None,
                    },
                );
            }
        }
        for found in elements.into_iter().flatten() {
            let row = found["element_token"]
                .as_str()
                .and_then(|token| token.split_once(':')?.1.parse().ok())
                .or_else(|| found["element_index"].as_u64());
            if let Some(row) = row
                && (items.len() < MAX_ITEMS || items.contains_key(&row))
            {
                items.insert(row, item(found));
            }
        }
        if items.is_empty() {
            return None;
        }
        Some(Look {
            snapshot,
            pid: number(&state["pid"]).or_else(|| target(args, "pid")),
            window_id: number(&state["window_id"]).or_else(|| target(args, "window_id")),
            app: text_of(&state["app_name"]),
            title: text_of(&state["window_title"]),
            items,
        })
    }

    /// The look a diff builds on. The driver's `latest` can be a look of someone else, so only an
    /// id counts, from the call or from the answer.
    fn base(&self, me: &str, args: &Value, state: &Value, diff: &str, own: &str) -> Option<&Look> {
        let named = args["since"].as_str().filter(|since| *since != "latest");
        let answered = state["since"].as_str();
        let id = named
            .or(answered)
            .map(String::from)
            .or_else(|| snapshots(diff).find(|id| id != own))?;
        self.looks.get(me)?.iter().find(|look| look.snapshot == id)
    }

    /// The element a call hits: by token, or by the point of a click.
    pub fn aim(&self, me: &str, args: &Value) -> Aim {
        match self.hit(me, args) {
            Hit::Nothing => Aim::Nothing,
            Hit::Unknown => Aim::Unknown,
            Hit::Item(look, row) => Aim::Known(Known {
                element: look.items[&row].judged(),
                app: look.app.clone(),
            }),
        }
    }

    fn hit(&self, me: &str, args: &Value) -> Hit<'_> {
        let token = match &args["element_token"] {
            Value::Null => number(&args["element_index"]).map(|row| row.to_string()),
            token => token
                .as_str()
                .map(|token| token.trim().to_string())
                .or_else(|| number(token).map(|row| row.to_string())),
        };
        let looks = || self.looks.get(me).into_iter().flatten().rev();
        let window = target(args, "window_id");
        let pid = target(args, "pid");
        let of_window = |look: &&Look| match (window, pid) {
            (Some(_), _) => look.window_id == window,
            (None, Some(_)) => look.pid == pid,
            (None, None) => false,
        };
        if let Some(token) = token {
            // A bare row number counts for the last look at its window.
            let (look, row) = match token.split_once(':') {
                Some((snapshot, row)) => (looks().find(|look| look.snapshot == snapshot), row),
                None => (looks().find(of_window), token.as_str()),
            };
            let row = row.parse().ok();
            return look
                .zip(row)
                .filter(|(look, row)| look.items.contains_key(row))
                .map_or(Hit::Unknown, |(look, row)| Hit::Item(look, row));
        }
        let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) else {
            return Hit::Nothing;
        };
        // A point on a zoomed picture is in no space the server knows.
        if args["from_zoom"] == true {
            return Hit::Unknown;
        }
        let found = if window.is_some() || pid.is_some() {
            looks()
                .filter(of_window)
                .find(|look| look.items.values().any(|item| item.shot.is_some()))
                .and_then(|look| Some((look, look.at(x, y, |item| item.shot)?)))
        } else {
            looks()
                .next()
                .and_then(|look| Some((look, look.at(x, y, |item| item.screen)?)))
        };
        found.map_or(Hit::Unknown, |(look, row)| Hit::Item(look, row))
    }

    /// The element of a call and the window around it as the Orbi saw them, to find it again after
    /// the user took time to answer a card ([`Target::again`]).
    pub fn target(&self, me: &str, args: &Value) -> Option<Target> {
        match self.hit(me, args) {
            Hit::Item(look, row) => Some(Target {
                look: look.clone(),
                row,
            }),
            _ => None,
        }
    }

    /// The apps behind a process or window number, when the Mac named them just now.
    pub fn apps(&self, key: &'static str, id: i64) -> Option<Vec<String>> {
        let (at, names) = self.apps.get(&(key, id))?;
        (at.elapsed() <= APP_FRESH).then(|| names.clone())
    }

    pub fn keep_apps(&mut self, key: &'static str, id: i64, names: &[String]) {
        self.apps.retain(|_, (at, _)| at.elapsed() <= APP_FRESH);
        if !names.is_empty() {
            self.apps
                .insert((key, id), (Instant::now(), names.to_vec()));
        }
    }
}

/// What a call hits: a row of a look.
enum Hit<'a> {
    Nothing,
    Unknown,
    Item(&'a Look, u64),
}

/// The call that reads a window with every element of it.
pub fn read_all(pid: i64, window: i64) -> Value {
    json!({
        "pid": pid, "window_id": window, "tree_format": "both",
        "max_elements": 2000, "timeout_ms": 5000,
    })
}

/// The element a card was about, in the window as it was then.
#[derive(Debug, Clone)]
pub struct Target {
    look: Look,
    row: u64,
}

impl Target {
    /// The call that reads its window again. `None`: which window it was is not known.
    pub fn read(&self) -> Option<Value> {
        Some(read_all(self.look.pid?, self.look.window_id?))
    }

    /// Aims `args` at the same element in `answer`, a new look at the window: the same words in a
    /// window with the same title. `false`: it is gone, there are several, or the window shows
    /// something else.
    pub fn again(&self, answer: &Value, args: &mut Value) -> bool {
        let read = json!({ "pid": self.look.pid, "window_id": self.look.window_id });
        let Some(now) = Seen::default().read_look("", &read, state_of(answer)) else {
            return false;
        };
        let (Some(old), true) = (
            self.look.items.get(&self.row),
            title_of(&now.title) == title_of(&self.look.title) && now.app == self.look.app,
        ) else {
            return false;
        };
        let by_token = !args["element_token"].is_null() || !args["element_index"].is_null();
        // It names the picture of the old look.
        if let Some(map) = args.as_object_mut() {
            map.remove("capture_id");
        }
        // The point still lies on it, drawn in the same place at the same scale.
        if !by_token
            && (target(args, "window_id").is_some() || target(args, "pid").is_some())
            && old.shot.is_some()
            && let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64())
            && let Some(row) = now.at(x, y, |item| item.shot)
            && now.items[&row].element == old.element
            && now.items[&row].shot == old.shot
        {
            return true;
        }
        // A page or a group is only what lies around the point.
        if !by_token
            && ["AXWindow", "AXWebArea", "AXScrollArea", "AXGroup"].contains(&&*old.element.role)
        {
            return false;
        }
        let mut same = now
            .items
            .iter()
            .filter(|(_, item)| item.element == old.element)
            .map(|(row, _)| *row);
        let row = match (same.next(), same.next()) {
            (Some(row), None) => row,
            // "Löschen" stands in every row: it is the same one only in an unchanged window.
            (Some(_), Some(_)) if self.unchanged(&now) => self.row,
            _ => return false,
        };
        if let Some(map) = args.as_object_mut() {
            // A desktop target or a zoomed picture and a token do not go together.
            for key in ["x", "y", "element_index", "scope", "from_zoom"] {
                map.remove(key);
            }
            if map
                .get("target")
                .is_some_and(|target| target["kind"] != "window")
            {
                map.remove("target");
            }
            map.insert(
                "element_token".into(),
                json!(format!("{}:{row}", now.snapshot)),
            );
        }
        true
    }

    /// Every row the Orbi saw is still there.
    fn unchanged(&self, now: &Look) -> bool {
        self.look.items.iter().all(|(row, item)| {
            now.items
                .get(row)
                .is_some_and(|same| same.element == item.element)
        })
    }
}

impl Look {
    /// The smallest element at this point: what lies on top is inside of what lies below.
    fn at(&self, x: f64, y: f64, frame: impl Fn(&Item) -> Option<Frame>) -> Option<u64> {
        self.items
            .iter()
            .filter_map(|(row, item)| Some((row, item, frame(item)?)))
            .filter(|(.., frame)| frame.holds(x, y))
            // Of two of the same size the deeper one, which comes later.
            .min_by(|a, b| a.2.area().total_cmp(&b.2.area()).then(b.0.cmp(a.0)))
            .map(|(row, ..)| *row)
    }
}

/// A window title without its counter: "(3) Mama" and "Mama – 2 neue Nachrichten" are the window
/// "Mama" was, only with new messages.
fn title_of(title: &str) -> String {
    let counts = |part: &str| {
        let digits = part.trim_start_matches(|c: char| c.is_ascii_digit() || c == '+');
        digits.len() < part.len() && (digits.starts_with(" new ") || digits.starts_with(" neue"))
    };
    let mut plain = String::new();
    let mut rest = title;
    while let Some((before, after)) = rest.split_once('(') {
        plain.push_str(before);
        match after.split_once(')') {
            Some((inner, after))
                if !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_digit() || "+., ".contains(c)) =>
            {
                rest = after;
            }
            _ => {
                plain.push('(');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    plain
        .split([' ', '\u{a0}'])
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" – ", " - ")
        .trim_start_matches(['*', '•', '●', '!', ' '])
        .split(" - ")
        .filter(|part| !part.is_empty() && !counts(part))
        .collect::<Vec<_>>()
        .join(" - ")
}

/// A window in the driver's `list_windows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub pid: Option<i64>,
    pub id: i64,
    /// Empty for a window without one.
    title: String,
    /// On the desktop the user sees: not minimized, hidden or on another one.
    pub here: bool,
}

/// The windows behind the process and window numbers of a call: what a key without an element goes
/// to. A window number means only that window, a process number all of its windows.
pub fn windows_of(list: &Value, targets: &[(&'static str, i64)]) -> Vec<Window> {
    let by_window = targets.iter().any(|(key, _)| *key == "window_id");
    state_of(list)["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|window| {
            targets.iter().any(|(key, id)| {
                (*key == "window_id") == by_window && number(&window[*key]) == Some(*id)
            })
        })
        .filter_map(|window| {
            Some(Window {
                pid: number(&window["pid"]),
                id: number(&window["window_id"])?,
                title: title_of(&text_of(&window["title"])),
                here: window["is_on_screen"] != false,
            })
        })
        .collect()
}

/// Whether the windows of a call show what they showed `before`: none is gone, has another title or
/// came along. That one is on another desktop now does not count, and neither do the windows without
/// a title an app makes beside its real ones.
pub fn same_windows(before: &[Window], now: &[Window]) -> bool {
    let stays = |window: &Window| {
        now.iter()
            .any(|other| other.id == window.id && other.title == window.title)
    };
    let titled = |window: &&Window| !window.title.is_empty();
    let here = before.iter().any(|window| window.here);
    let kept = if before.iter().any(|window| titled(&window)) {
        before.iter().filter(titled).all(stays)
    } else {
        !before.is_empty()
            && before
                .iter()
                .filter(|window| window.here || !here)
                .all(stays)
    };
    kept && now
        .iter()
        .filter(titled)
        .filter(|window| window.here)
        .all(|window| {
            before
                .iter()
                .any(|old| old.id == window.id && old.title == window.title)
        })
}

/// What stands in the one filled text field of a window: the message a card asks to send. `None`
/// when no field or more than one is filled. Kept in memory only.
pub fn draft_in(answer: &Value) -> Option<String> {
    let mut found = drafts(answer);
    found.pop().filter(|_| found.is_empty())
}

pub fn has_draft(answer: &Value, text: &str) -> bool {
    drafts(answer).iter().any(|draft| draft == text)
}

fn drafts(answer: &Value) -> Vec<String> {
    parse_view(answer)
        .into_iter()
        .flat_map(|view| view.elements)
        .filter(|el| {
            matches!(&*el.role, "AXTextArea" | "AXTextField") && el.subrole != "AXSearchField"
        })
        .filter_map(|el| el.value)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

/// `get_window_state` returns its tree as Markdown unless told otherwise, and the server reads
/// only the structured form. So it asks for both; [`narrow`] then gives the Orbi what it asked for.
/// `true` when `args` changed.
pub fn widen(tool: &str, args: &mut Value) -> bool {
    let plain = tool == "get_window_state"
        && args["full_output"] != true
        && args["include_accessibility_tree"] != false
        && matches!(args["tree_format"].as_str(), None | Some("markdown"))
        && matches!(args["tree_format"], Value::Null | Value::String(_));
    if plain {
        args["tree_format"] = json!("both");
    }
    plain
}

/// Takes out what only the server asked for ([`widen`]).
pub fn narrow(answer: &mut Value) {
    // Without the Markdown tree the structured one is all the Orbi has.
    if answer["tree_markdown"].is_null() && answer["tree_diff"].is_null() {
        return;
    }
    if let Some(map) = answer.as_object_mut() {
        map.retain(|key, _| key != "elements" && !key.starts_with("observations"));
        if let Some(format) = map.get_mut("tree_format") {
            *format = json!("markdown");
        }
    }
}

/// One look at a window, from the answer of `get_window_state` or of `run_steps` with
/// `observe` and `tree_format:"elements"`. `None` when the driver could not read the window.
pub fn parse_view(state: &Value) -> Option<View> {
    let state = state_of(state);
    if state["degraded"] == true {
        return None;
    }
    let texts = state["observations"].as_array().into_iter().flatten();
    // A text follows the element it belongs to, so the list reads like the window.
    let mut found: Vec<(u64, u8, Element)> = state["elements"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(at, raw)| {
            let row = raw["element_index"].as_u64().unwrap_or(at as u64);
            (row, 0, element(raw, text_of(&raw["element_token"])))
        })
        .chain(texts.map(|raw| {
            let row = raw["parent_index"].as_u64().unwrap_or(0);
            (row, 1, element(raw, String::new()))
        }))
        .collect();
    found.sort_by_key(|(row, kind, _)| (*row, *kind));
    Some(View {
        app: text_of(&state["app_name"]),
        window: text_of(&state["window_title"]),
        pid: state["pid"].as_u64()?,
        window_id: state["window_id"].as_u64()?,
        elements: found.into_iter().map(|(.., element)| element).collect(),
        truncated: state["truncated"] == true,
    })
}

fn element(raw: &Value, token: String) -> Element {
    let (role, subrole) = (text_of(&raw["role"]), text_of(&raw["subrole"]));
    let secure = [&role, &subrole]
        .iter()
        .any(|role| role.contains("SecureTextField"));
    let value = match &raw["value"] {
        Value::Null | Value::Array(_) | Value::Object(_) => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    };
    let mut names = labels(raw);
    // The driver takes the value as the label of a field without one.
    if secure {
        names.retain(|name| value.as_deref().map(str::trim) != Some(name.trim()));
    }
    Element {
        token,
        role,
        subrole,
        name: names.first().cloned().unwrap_or_default(),
        names,
        value: value.filter(|_| !secure),
        secure,
        // Rows and groups do not say it: only an explicit "no" counts.
        enabled: raw["enabled"] != false,
    }
}

/// The state inside the answer of `run_steps`, or the answer itself.
fn state_of(answer: &Value) -> &Value {
    let inner = &answer["observation"]["state"];
    if inner.is_object() { inner } else { answer }
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn number(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// `pid` or `window_id` of a call, beside its arguments or in its `target`.
fn target(args: &Value, key: &str) -> Option<i64> {
    number(&args[key]).or_else(|| number(&args["target"][key]))
}

/// The snapshot ids (`s0000002a`) in a text.
fn snapshots(text: &str) -> impl Iterator<Item = String> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| {
            word.len() == 9
                && word.starts_with('s')
                && word[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        .map(String::from)
}

/// Everything an element is called, each name once.
fn labels(raw: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for key in ["label", "title", "description", "help"] {
        let name = text_of(&raw[key]);
        let small = name.trim().to_lowercase();
        if !small.is_empty() && !names.iter().any(|n| n.trim().to_lowercase() == small) {
            names.push(name);
        }
    }
    names
}

/// An arrow that is described as "Nachricht senden" sends.
fn whole_name(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first, more @ ..] => format!("{first} ({})", more.join(", ")),
    }
}

fn item(raw: &Value) -> Item {
    let names: Vec<String> = labels(raw)
        .into_iter()
        .map(|name| name.trim().to_string())
        .collect();
    let name = whole_name(&names);
    Item {
        content: super::batch::is_content(&element(raw, String::new())),
        element: UiElement {
            role: text_of(&raw["role"]),
            subrole: text_of(&raw["subrole"]),
            name: clip(name),
            names: names.into_iter().map(clip).collect(),
        },
        screen: Frame::read(&raw["frame"]),
        shot: Frame::read(&raw["screenshot_frame"]),
    }
}

fn clip(name: String) -> String {
    let count = name.chars().count();
    if count <= MAX_NAME {
        return name;
    }
    let half = MAX_NAME / 2;
    name.chars()
        .take(half)
        .chain([' '])
        .chain(name.chars().skip(count - half))
        .collect()
}

/// A row of the Markdown tree, `[4] AXButton "Senden" …`, as far as it can be read.
fn row_of(line: &str) -> Option<(u64, UiElement)> {
    let (_, rest) = line.split_once('[')?;
    let (row, rest) = rest.split_once(']')?;
    let row = row.parse().ok()?;
    let rest = rest.trim_start();
    let end = rest
        .find(|ch: char| !ch.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    let (role, rest) = rest.split_at(end);
    // The name can hold quotes itself: it ends before the value, else at the last quote.
    let rest = rest.split(" value=\"").next().unwrap_or_default();
    let name = rest
        .trim_start()
        .strip_prefix('"')
        .and_then(|name| Some(name.rsplit_once('"')?.0))
        .unwrap_or_default();
    role.starts_with("AX").then(|| {
        (
            row,
            UiElement {
                role: role.to_string(),
                subrole: String::new(),
                name: clip(name.to_string()),
                names: vec![clip(name.to_string())],
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(snapshot: &str) -> Value {
        json!({
            "app_name": "Mail", "window_title": "Neue Nachricht", "pid": 70, "window_id": 9,
            "snapshot_id": snapshot, "tree_format": "both", "truncated": true,
            "tree_markdown": "[0] AXWindow \"Neue Nachricht\"",
            "elements": [
                {"element_index": 0, "element_token": format!("{snapshot}:0"), "role": "AXWindow",
                 "label": "Neue Nachricht", "actions": ["AXRaise"], "depth": 0,
                 "frame": {"x": 100.0, "y": 50.0, "w": 400.0, "h": 300.0},
                 "screenshot_frame": {"x": 0.0, "y": 0.0, "w": 800.0, "h": 600.0}},
                {"element_index": 1, "element_token": format!("{snapshot}:1"), "role": "AXButton",
                 "label": "Senden", "description": "senden", "enabled": true, "parent_index": 0,
                 "frame": {"x": 110.0, "y": 60.0, "w": 30.0, "h": 20.0},
                 "screenshot_frame": {"x": 20.0, "y": 20.0, "w": 60.0, "h": 40.0}},
                {"element_index": 2, "element_token": format!("{snapshot}:2"),
                 "role": "AXTextField", "subrole": "AXSecureTextField", "label": "geheim",
                 "value": "geheim", "title": "Passwort", "parent_index": 0},
                {"element_index": 3, "element_token": format!("{snapshot}:3"), "role": "AXRow",
                 "subrole": "AXOutlineRow", "parent_index": 0, "enabled": false},
                {"element_index": 4, "element_token": format!("{snapshot}:4"), "role": "AXButton",
                 "label": "↑", "description": "Nachricht senden", "parent_index": 0},
            ],
            "observations": [
                {"role": "AXStaticText", "label": "An:", "value": "An:", "parent_index": 1},
            ],
        })
    }

    fn name(seen: &Seen, me: &str, args: Value) -> Option<String> {
        match seen.aim(me, &args) {
            Aim::Known(known) => Some(known.element.name),
            _ => None,
        }
    }

    #[test]
    fn a_token_names_its_element_for_the_orbi_that_looked() {
        let mut seen = Seen::default();
        seen.remember("ava", &json!({}), &look("s00000001"));
        let args = json!({"element_token": "s00000001:1"});
        assert_eq!(name(&seen, "ava", args.clone()).unwrap(), "Senden");
        assert_eq!(seen.aim("ben", &args), Aim::Unknown);
        assert_eq!(
            name(&seen, "ava", json!({"element_token": "s00000001:4"})).unwrap(),
            "↑ (Nachricht senden)"
        );
        // A bare row number counts for the last look at the window.
        for args in [
            json!({"element_token": "1", "window_id": 9}),
            json!({"element_index": 1, "target": {"kind": "window", "window_id": 9}}),
        ] {
            assert_eq!(name(&seen, "ava", args).unwrap(), "Senden");
        }
        for args in [
            json!({"element_token": "s00000001:99"}),
            json!({"element_token": "s00000002:1"}),
            json!({"element_token": "1"}),
            json!({"element_token": "1", "window_id": 10}),
        ] {
            assert_eq!(seen.aim("ava", &args), Aim::Unknown, "{args}");
        }
        assert_eq!(
            seen.aim("ava", &json!({"pid": 70, "key": "tab"})),
            Aim::Nothing
        );
    }

    #[test]
    fn a_counter_in_the_title_is_no_other_window() {
        for (title, plain) in [
            ("(3) Mama", "Mama"),
            ("WhatsApp (12)", "WhatsApp"),
            (
                "* Mama (DM) - Firma - 2 new items - Slack",
                "Mama (DM) - Firma - Slack",
            ),
            ("Mama – 1 neue Nachricht", "Mama"),
            ("Bestellung 124", "Bestellung 124"),
            ("Bericht (Entwurf", "Bericht (Entwurf"),
            ("2024 - Steuer", "2024 - Steuer"),
        ] {
            assert_eq!(title_of(title), plain);
        }
    }

    #[test]
    fn a_window_on_another_desktop_is_still_the_same_one() {
        let slack = |id: i64, title: &str, here: bool| json!({"pid": 84, "window_id": id, "title": title, "is_on_screen": here});
        let list = |windows: &[Value], target: (&'static str, i64)| {
            windows_of(&json!({"windows": windows}), &[target])
        };
        let app = ("pid", 84);
        let mama = || slack(10, "Mama - Slack", true);
        let helper = || slack(11, "", true);
        for (before, now, same, why) in [
            (
                vec![mama()],
                vec![slack(10, "(1) Mama - Slack", false)],
                true,
                "hidden now",
            ),
            (
                vec![mama(), helper()],
                vec![mama()],
                true,
                "a helper window went",
            ),
            (
                vec![slack(10, "Mama - Slack", false)],
                vec![mama()],
                true,
                "was hidden",
            ),
            (
                vec![slack(10, "Mama - Slack", false)],
                vec![slack(10, "Papa - Slack", false)],
                false,
                "hidden, other chat",
            ),
            (
                vec![mama()],
                vec![mama(), slack(12, "Papa - Slack", true)],
                false,
                "a new one",
            ),
            (
                vec![mama()],
                vec![mama(), slack(12, "Papa - Slack", false)],
                true,
                "a new hidden one",
            ),
            (vec![mama()], vec![], false, "gone"),
            (vec![], vec![mama()], false, "nothing known before"),
            (vec![], vec![], false, "nothing known at all"),
            (vec![helper()], vec![helper()], true, "never a title"),
            (
                vec![helper()],
                vec![slack(12, "", true)],
                false,
                "never a title, another one",
            ),
        ] {
            assert_eq!(
                same_windows(&list(&before, app), &list(&now, app)),
                same,
                "{why}"
            );
        }
        // A window number means that window, whatever else the app shows.
        let one = ("window_id", 10);
        let both = [mama(), slack(12, "Papa - Slack", true)];
        assert!(same_windows(&list(&[mama()], one), &list(&both, one)));
        let targets = [("pid", 84), ("window_id", 10)];
        assert_eq!(windows_of(&json!({"windows": both}), &targets).len(), 1);
    }

    fn note(snapshot: &str, label: &str, text: &str) -> Value {
        json!({
            "app_name": "TextEdit", "window_title": "Notiz", "pid": 83, "window_id": 9,
            "snapshot_id": snapshot,
            "elements": [{"element_index": 0, "element_token": format!("{snapshot}:0"),
                "role": "AXTextArea", "label": label, "value": text}],
        })
    }

    /// The driver names a field without a title by what it holds: that is no name to judge.
    #[test]
    fn a_field_is_not_judged_by_what_it_holds() {
        use crate::approvals::{Risk, classify_mac_ui_element, mac_ui_in_terminal};
        let terminal = |label: &str, text: &str| {
            let mut seen = Seen::default();
            seen.remember("ava", &json!({}), &note("s00000001", label, text));
            let args = json!({"element_token": "s00000001:0", "text": "x"});
            let Aim::Known(known) = seen.aim("ava", &args) else {
                panic!("not seen");
            };
            let apps = ["TextEdit".to_string()];
            let key = json!({"element_token": "s00000001:0", "key": "return"});
            (
                mac_ui_in_terminal("type_text", &args, &apps, Some(&known.element)),
                classify_mac_ui_element("press_key", &key, &known.element, "neue Zeile"),
            )
        };
        for text in ["Treffpunkt am Flughafen, Terminal 2", "Milch kaufen"] {
            assert_eq!(terminal(text, text), (false, Risk::Free), "{text}");
        }
        assert!(terminal("Terminal 1, zsh", "ls").0);
        assert_ne!(terminal("Jetzt kaufen", "").1, Risk::Free);
    }

    #[test]
    fn a_field_with_another_text_is_not_the_same_one() {
        let mut seen = Seen::default();
        seen.remember("ava", &json!({}), &note("s00000001", "Hallo", "Hallo"));
        let args = json!({"element_token": "s00000001:0"});
        let target = seen.target("ava", &args).unwrap();
        let again = |text: &str| target.again(&note("s00000002", text, text), &mut args.clone());
        assert!(again("Hallo"));
        assert!(!again("Kündigung"));
    }

    #[test]
    fn the_draft_is_the_one_filled_field() {
        let window = |fields: &[(&str, &str)]| {
            let elements: Vec<Value> = fields
                .iter()
                .map(|(subrole, text)| json!({"role": "AXTextArea", "subrole": subrole, "value": text}))
                .collect();
            json!({"pid": 1, "window_id": 2, "elements": elements})
        };
        let filled = window(&[("AXSearchField", "Suche"), ("", " Hallo "), ("", "")]);
        assert_eq!(draft_in(&filled).unwrap(), "Hallo");
        assert!(has_draft(&filled, "Hallo") && !has_draft(&filled, "Suche"));
        assert_eq!(draft_in(&window(&[("", "a"), ("", "b")])), None);
        assert_eq!(draft_in(&window(&[("", "")])), None);
        assert_eq!(draft_in(&json!({"degraded": true})), None);
    }

    #[test]
    fn a_point_names_the_smallest_element_under_it() {
        let mut seen = Seen::default();
        seen.remember("ava", &json!({}), &look("s00000001"));
        let at = |args: Value| name(&seen, "ava", args);
        assert_eq!(
            at(json!({"window_id": 9, "x": 25, "y": 25})).unwrap(),
            "Senden"
        );
        assert_eq!(
            at(json!({"pid": 70, "x": 500, "y": 500})).unwrap(),
            "Neue Nachricht"
        );
        // Without a window the point is on the screen.
        assert_eq!(at(json!({"x": 115.0, "y": 65.0})).unwrap(), "Senden");
        assert_eq!(at(json!({"x": 1, "y": 1})), None);
        assert_eq!(
            at(json!({"window_id": 9, "x": 25, "y": 25, "from_zoom": true})),
            None
        );
        // A later look without a screenshot keeps the points of the one before.
        let mut plain = look("s00000002");
        for element in plain["elements"].as_array_mut().unwrap() {
            element.as_object_mut().unwrap().remove("screenshot_frame");
        }
        seen.remember("ava", &json!({}), &plain);
        assert_eq!(
            name(&seen, "ava", json!({"window_id": 9, "x": 25, "y": 25})).unwrap(),
            "Senden"
        );
    }

    #[test]
    fn a_diff_keeps_the_rows_it_does_not_list() {
        let mut seen = Seen::default();
        seen.remember("ava", &json!({}), &look("s00000001"));
        let diff = |id: &str, text: &str| {
            json!({"app_name": "Mail", "pid": 70, "window_id": 9, "snapshot_id": id,
                   "tree_diff": text})
        };
        let since = json!({"since": "latest"});
        seen.remember(
            "ava",
            &since,
            &diff(
                "s00000002",
                "since=s00000001\n~ [1] AXButton \"Jetzt \"kaufen\"\" value=\"x\"\n- [4] AXButton \"↑\"\n+ [7] AXButton \"Neu\"",
            ),
        );
        let row = |row: u8| {
            name(
                &seen,
                "ava",
                json!({"element_token": format!("s00000002:{row}")}),
            )
        };
        assert_eq!(row(0).unwrap(), "Neue Nachricht", "not listed: unchanged");
        assert_eq!(row(1).unwrap(), "Jetzt \"kaufen\"");
        assert_eq!(row(4), None);
        assert_eq!(row(7).unwrap(), "Neu");

        // Numbers moved, or nobody knows since when: only the listed rows are known.
        for (id, args, text) in [
            (
                "s00000003",
                json!({"since": "s00000002"}),
                "reindexed: [1-4] -> [2-5]\n+ [1] AXButton \"Neu\"",
            ),
            ("s00000004", since, "+ [1] AXButton \"Neu\""),
        ] {
            seen.remember("ava", &args, &diff(id, text));
            let row = |row: u8| {
                name(
                    &seen,
                    "ava",
                    json!({"element_token": format!("{id}:{row}")}),
                )
            };
            assert_eq!(row(1).unwrap(), "Neu");
            assert_eq!(row(0), None);
        }
    }

    #[test]
    fn the_answer_of_run_steps_and_plain_text_count_too() {
        let mut seen = Seen::default();
        let steps = json!({"ok": true, "observation": {"ok": true, "state": look("s0000000a")}});
        seen.remember("ava", &json!({}), &steps);
        assert!(name(&seen, "ava", json!({"element_token": "s0000000a:1"})).is_some());
        let text = json!({"text": "Mail snapshot_id=s0000000b\n  - [3] AXButton \"Senden\""});
        seen.remember("ava", &json!({"window_id": 9}), &text);
        let bare = json!({"element_token": "3", "window_id": 9});
        assert_eq!(name(&seen, "ava", bare).unwrap(), "Senden");
        // An empty tree, an error or another answer keeps nothing.
        for answer in [
            json!({"degraded": true, "snapshot_id": "s0000000d", "elements": []}),
            json!({"apps": ["Finder"]}),
            json!(null),
        ] {
            seen.remember("ava", &json!({}), &answer);
        }
        assert_eq!(seen.looks["ava"].len(), 2);
    }

    #[test]
    fn old_looks_and_apps_fall_away() {
        let mut seen = Seen::default();
        for n in 0..20 {
            seen.remember("ava", &json!({}), &look(&format!("s000000{n:02}")));
        }
        assert_eq!(seen.looks["ava"].len(), MAX_LOOKS);
        assert!(name(&seen, "ava", json!({"element_token": "s00000019:1"})).is_some());
        assert!(name(&seen, "ava", json!({"element_token": "s00000002:1"})).is_none());
        // The driver started anew: its numbers begin again and the old looks count no more.
        seen.remember("ava", &json!({}), &look("s00000003"));
        assert_eq!(seen.looks["ava"].len(), 1);
        for n in 0..100 {
            seen.remember(&format!("orbi-{n}"), &json!({}), &look("s00000001"));
        }
        assert!(seen.looks.len() <= MAX_ORBIS);

        let names = ["Mail".to_string(), "com.apple.mail".to_string()];
        seen.keep_apps("pid", 70, &names);
        assert_eq!(seen.apps("pid", 70).unwrap(), names);
        assert_eq!(seen.apps("window_id", 70), None);
        let age = |seen: &mut Seen, by: Duration| {
            seen.apps.get_mut(&("pid", 70)).unwrap().0 = Instant::now().checked_sub(by).unwrap();
        };
        age(&mut seen, APP_FRESH + Duration::from_secs(1));
        assert_eq!(seen.apps("pid", 70), None);
        // A new look at a window of this app proves the number again.
        seen.remember("ava", &json!({}), &look("s00000001"));
        assert!(seen.apps("pid", 70).is_some());
        // An app without a name in the list is never kept as "no app".
        seen.keep_apps("pid", 71, &[]);
        assert_eq!(seen.apps("pid", 71), None);
    }

    #[test]
    fn a_view_holds_the_window_in_its_order_and_no_password() {
        let view = parse_view(&look("s00000001")).unwrap();
        assert_eq!(
            (view.app.as_str(), view.window.as_str()),
            ("Mail", "Neue Nachricht")
        );
        assert_eq!((view.pid, view.window_id, view.truncated), (70, 9, true));
        let names: Vec<_> = view.elements.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["Neue Nachricht", "Senden", "An:", "Passwort", "", "↑"]
        );
        let text = &view.elements[2];
        assert_eq!(
            (text.token.as_str(), text.role.as_str()),
            ("", "AXStaticText")
        );
        let password = &view.elements[3];
        assert!(password.secure && password.value.is_none());
        assert!(!format!("{view:?}").contains("geheim"));
        assert!(view.elements[1].enabled && !view.elements[4].enabled);
        assert_eq!(view.elements[1].token, "s00000001:1");
        let arrow = json!({ "elements": [{ "role": "AXButton", "label": "↑", "title": "↑", "help": "Nachricht senden" }], "pid": 1, "window_id": 1 });
        let arrow = parse_view(&arrow).unwrap().elements.remove(0);
        assert_eq!(arrow.name, "↑");
        assert_eq!(arrow.names, ["↑", "Nachricht senden"]);

        let steps = json!({"observation": {"state": look("s00000001")}});
        assert_eq!(parse_view(&steps).unwrap(), view);
        assert_eq!(
            parse_view(&json!({"degraded": true, "elements": [], "pid": 1, "window_id": 1})),
            None
        );
        assert_eq!(parse_view(&json!({"error": "x"})), None);
    }

    #[test]
    fn the_orbi_gets_only_the_tree_it_asked_for() {
        for args in [json!({"pid": 1}), json!({"tree_format": "markdown"})] {
            let mut args = args;
            assert!(widen("get_window_state", &mut args));
            assert_eq!(args["tree_format"], "both");
        }
        for (tool, args) in [
            ("get_window_state", json!({"tree_format": "elements"})),
            ("get_window_state", json!({"tree_format": "both"})),
            ("get_window_state", json!({"full_output": true})),
            (
                "get_window_state",
                json!({"include_accessibility_tree": false}),
            ),
            ("list_windows", json!({})),
        ] {
            let mut after = args.clone();
            assert!(!widen(tool, &mut after));
            assert_eq!(after, args);
        }
        let mut answer = look("s00000001");
        narrow(&mut answer);
        assert_eq!(answer["tree_format"], "markdown");
        assert!(answer["tree_markdown"].is_string());
        assert!(answer.get("elements").is_none() && answer.get("observations").is_none());
        // No Markdown came back: nothing is taken away.
        let mut answer = json!({"elements": [1], "tree_format": "elements"});
        narrow(&mut answer);
        assert_eq!(answer, json!({"elements": [1], "tree_format": "elements"}));
    }
}
