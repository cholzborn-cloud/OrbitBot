//! The apps of this Mac an Orbi can use, and whether macOS lets OrbitBot use each of them: the page
//! "Plugins > Mac". Two kinds of permission: the data of Calendar, Reminders and Contacts (`system::Personal`)
//! and "Automation", one switch per target app.
//!
//! macOS tells the state of Automation only while the target runs (`procNotFound` otherwise). What was last
//! seen is therefore kept (`prefs.automation`), so a granted app stays granted while it is closed.

use crate::files;
use crate::lang::t;
use crate::system::Personal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct App {
    pub id: &'static str,
    bundle: &'static str,
    /// Used when macOS has no name for it.
    name: &'static str,
    /// The data permission that comes on top of Automation.
    personal: Option<&'static str>,
    /// Listed only when installed.
    optional: bool,
}

const fn app(id: &'static str, bundle: &'static str, name: &'static str) -> App {
    App {
        id,
        bundle,
        name,
        personal: None,
        optional: false,
    }
}

const fn data(id: &'static str, bundle: &'static str, name: &'static str) -> App {
    let mut app = app(id, bundle, name);
    app.personal = Some(id);
    app
}

const fn extra(id: &'static str, bundle: &'static str, name: &'static str) -> App {
    let mut app = app(id, bundle, name);
    app.optional = true;
    app
}

pub const APPS: &[App] = &[
    data("calendar", "com.apple.iCal", "Calendar"),
    data("reminders", "com.apple.reminders", "Reminders"),
    data("contacts", "com.apple.AddressBook", "Contacts"),
    app("mail", "com.apple.mail", "Mail"),
    app("notes", "com.apple.Notes", "Notes"),
    app("finder", "com.apple.finder", "Finder"),
    app("messages", "com.apple.MobileSMS", "Messages"),
    app("safari", "com.apple.Safari", "Safari"),
    app("music", "com.apple.Music", "Music"),
    app("photos", "com.apple.Photos", "Photos"),
    app("system-events", "com.apple.systemevents", "System Events"),
    extra("chrome", "com.google.Chrome", "Google Chrome"),
    extra("outlook", "com.microsoft.Outlook", "Microsoft Outlook"),
    extra("word", "com.microsoft.Word", "Microsoft Word"),
    extra("excel", "com.microsoft.Excel", "Microsoft Excel"),
    extra(
        "powerpoint",
        "com.microsoft.Powerpoint",
        "Microsoft PowerPoint",
    ),
    extra("pages", "com.apple.iWork.Pages", "Pages"),
    extra("numbers", "com.apple.iWork.Numbers", "Numbers"),
    extra("keynote", "com.apple.iWork.Keynote", "Keynote"),
    extra("things", "com.culturedcode.ThingsMac", "Things"),
    extra("spotify", "com.spotify.client", "Spotify"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Granted,
    Denied,
    /// macOS has not asked, or nothing is known because the app is closed.
    Ask,
    /// Not installed.
    Missing,
}

/// A row of the page (contract of the server UI).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: &'static str,
    pub name: String,
    pub bundle_id: &'static str,
    pub icon: Option<String>,
    pub status: Status,
    /// The app is closed, so the status is what macOS said the last time it ran.
    pub last_seen: bool,
}

/// What `AEDeterminePermissionToAutomateTarget` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Automation {
    Granted,
    Denied,
    Ask,
    /// The app is closed: nothing to learn, and no "no" either.
    Closed,
    Unknown,
}

fn automation_answer(status: i32) -> Automation {
    match status {
        0 => Automation::Granted,
        -1743 => Automation::Denied, // errAEEventNotPermitted
        -1744 => Automation::Ask,    // errAEEventWouldRequireUserConsent
        -600 => Automation::Closed,  // procNotFound
        _ => Automation::Unknown,
    }
}

/// `AEDesc` of the Apple event manager, which packs it to two bytes.
#[repr(C, packed(2))]
struct AeDesc {
    descriptor_type: u32,
    data_handle: *mut std::ffi::c_void,
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn AECreateDesc(type_code: u32, data: *const u8, size: isize, result: *mut AeDesc) -> i16;
    fn AEDisposeDesc(desc: *mut AeDesc) -> i16;
    fn AEDeterminePermissionToAutomateTarget(
        target: *const AeDesc,
        event_class: u32,
        event_id: u32,
        ask: u8,
    ) -> i32;
}

const BUNDLE_ID_TYPE: u32 = u32::from_be_bytes(*b"bund");
const ANY: u32 = u32::from_be_bytes(*b"****");

/// Whether OrbitBot may control the app `bundle`. With `ask` macOS shows its question if it has none yet;
/// that call waits for the user, so never on the main thread.
pub fn automation(bundle: &str, ask: bool) -> Automation {
    let mut target = AeDesc {
        descriptor_type: 0,
        data_handle: std::ptr::null_mut(),
    };
    // SAFETY: the bytes of `bundle` live through the call, `target` is filled by it and freed below.
    unsafe {
        let size = bundle.len() as isize;
        if AECreateDesc(BUNDLE_ID_TYPE, bundle.as_ptr(), size, &mut target) != 0 {
            return Automation::Unknown;
        }
        let status = AEDeterminePermissionToAutomateTarget(&target, ANY, ANY, u8::from(ask));
        AEDisposeDesc(&mut target);
        automation_answer(status)
    }
}

/// The state seen now, else the one seen last.
fn known(now: Automation, last: Option<bool>) -> Status {
    let last = || match last {
        Some(true) => Status::Granted,
        Some(false) => Status::Denied,
        None => Status::Ask,
    };
    match now {
        Automation::Granted => Status::Granted,
        Automation::Denied => Status::Denied,
        Automation::Ask => Status::Ask,
        Automation::Closed | Automation::Unknown => last(),
    }
}

/// Keeps what macOS said; "has to ask" forgets an older answer (the user reset it).
pub fn remember(seen: &mut BTreeMap<String, bool>, bundle: &str, now: Automation) {
    match now {
        Automation::Granted => seen.insert(bundle.into(), true),
        Automation::Denied => seen.insert(bundle.into(), false),
        Automation::Ask => seen.remove(bundle),
        Automation::Closed | Automation::Unknown => None,
    };
}

/// Both permissions of an app that needs two: refused if one is, allowed only when both are.
fn combined(automation: Status, personal: Option<Option<bool>>) -> Status {
    match personal {
        None => automation,
        Some(Some(false)) => Status::Denied,
        Some(Some(true)) => automation,
        Some(None) if automation == Status::Denied => Status::Denied,
        Some(None) => Status::Ask,
    }
}

/// What macOS says about every app right now, without asking and without opening anything.
pub fn look() -> Vec<(&'static str, Automation)> {
    APPS.iter()
        .map(|app| (app.bundle, automation(app.bundle, false)))
        .collect()
}

/// For the line "Automation" of the permissions: allowed once any app is.
pub fn any_automation(seen: &BTreeMap<String, bool>) -> Option<bool> {
    if seen.values().any(|allowed| *allowed) {
        Some(true)
    } else {
        (!seen.is_empty()).then_some(false)
    }
}

/// Fixed text; the bundle ids go in as arguments. Gives the name and icon of each installed one.
const SCRIPT: &str = r#"ObjC.import('AppKit');
function icon(workspace, path) {
  try {
    const bitmap = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(null, 64, 64, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
    $.NSGraphicsContext.saveGraphicsState;
    $.NSGraphicsContext.setCurrentContext($.NSGraphicsContext.graphicsContextWithBitmapImageRep(bitmap));
    workspace.iconForFile(path).drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, 64, 64), $.NSZeroRect, 2, 1);
    $.NSGraphicsContext.restoreGraphicsState;
    return 'data:image/png;base64,' + ObjC.unwrap(bitmap.representationUsingTypeProperties(4, $()).base64EncodedStringWithOptions(0));
  } catch (e) { return null; }
}
function run(bundles) {
  const workspace = $.NSWorkspace.sharedWorkspace, files = $.NSFileManager.defaultManager, out = [];
  for (const bundle of bundles) {
    const app = workspace.URLForApplicationWithBundleIdentifier(bundle);
    if (!app || app.isNil()) continue;
    const path = ObjC.unwrap(app.path);
    out.push({ bundle: bundle, name: ObjC.unwrap(files.displayNameAtPath(path)).replace(/\.app$/, ''), icon: icon(workspace, path) });
  }
  return JSON.stringify(out);
}"#;

#[derive(Clone, Debug, Deserialize)]
struct Installed {
    bundle: String,
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

/// Names and icons change seldom; an app installed meanwhile shows up after this.
const KEEP: Duration = Duration::from_secs(5 * 60);

/// A list macOS did not give is not asked for again at once: the script takes seconds until it fails.
const RETRY: Duration = Duration::from_secs(30);

type Cache = Option<(Instant, Result<Vec<Installed>, String>)>;
static INSTALLED: Mutex<Cache> = Mutex::new(None);

fn still_good(cache: &Cache) -> Option<Result<Vec<Installed>, String>> {
    let (at, list) = cache.as_ref()?;
    let keep = if list.is_ok() { KEEP } else { RETRY };
    (at.elapsed() < keep).then(|| list.clone())
}

fn installed() -> Result<Vec<Installed>, String> {
    let mut cache = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = still_good(&cache) {
        return list;
    }
    let list = ask_installed();
    *cache = Some((Instant::now(), list.clone()));
    list
}

/// The list that is there already, however old. Never asks macOS and never waits for someone who does.
fn known_installed() -> Option<Vec<Installed>> {
    let cache = INSTALLED.try_lock().ok()?;
    cache.as_ref()?.1.as_ref().ok().cloned()
}

fn ask_installed() -> Result<Vec<Installed>, String> {
    let mut command = Command::new("/usr/bin/osascript");
    command
        .args(["-l", "JavaScript", "-e", SCRIPT])
        .args(APPS.iter().map(|app| app.bundle));
    let out = files::run(&mut command, files::TOOL_TIMEOUT)
        .map_err(|_| t("macOS gibt keine App-Liste", "macOS gives no list of apps").to_string())?;
    parse(&String::from_utf8_lossy(&out))
}

fn parse(json: &str) -> Result<Vec<Installed>, String> {
    let mut list: Vec<Installed> = serde_json::from_str(json.trim()).map_err(|_| {
        t(
            "Die App-Liste von macOS ist nicht lesbar",
            "The list of apps from macOS cannot be read",
        )
        .to_string()
    })?;
    for found in &mut list {
        found.name = found.name.chars().take(80).collect();
        found.icon.take_if(|icon| !files::valid_icon(icon));
    }
    Ok(list)
}

/// Whether the status rests on an older answer: macOS says nothing now, something was kept, and the data
/// permission does not decide on its own.
fn from_memory(now: Automation, last: Option<bool>, personal: Option<Option<bool>>) -> bool {
    matches!(now, Automation::Closed | Automation::Unknown)
        && last.is_some()
        && matches!(personal, None | Some(Some(true)))
}

fn row(app: &App, found: Option<&Installed>, seen: &mut BTreeMap<String, bool>) -> Row {
    let (status, last_seen) = match found {
        None => {
            // Removed from the Mac: its old answer counts no more.
            seen.remove(app.bundle);
            (Status::Missing, false)
        }
        Some(_) => {
            let now = automation(app.bundle, false);
            remember(seen, app.bundle, now);
            let last = seen.get(app.bundle).copied();
            let personal = app
                .personal
                .and_then(Personal::named)
                .map(|personal| personal.answer());
            (
                combined(known(now, last), personal),
                from_memory(now, last, personal),
            )
        }
    };
    Row {
        id: app.id,
        name: found.map_or_else(|| app.name.into(), |found| found.name.clone()),
        bundle_id: app.bundle,
        icon: found.and_then(|found| found.icon.clone()),
        status,
        last_seen,
    }
}

/// Drops the answers about apps that are not on this Mac any more. An empty list says nothing.
fn keep_installed(seen: &mut BTreeMap<String, bool>, installed: &[Installed]) {
    if !installed.is_empty() {
        seen.retain(|bundle, _| installed.iter().any(|found| found.bundle == *bundle));
    }
}

/// [`keep_installed`] with the list of apps, if there is one already; else everything stays.
pub fn forget_removed(seen: &mut BTreeMap<String, bool>) {
    if let Some(list) = known_installed() {
        keep_installed(seen, &list);
    }
}

/// Every app of the page. Never asks and never opens an app. `seen` takes what macOS says now.
pub fn list(seen: &mut BTreeMap<String, bool>) -> Result<Vec<Row>, String> {
    let installed = installed()?;
    keep_installed(seen, &installed);
    Ok(APPS
        .iter()
        .filter_map(|app| {
            let found = installed.iter().find(|found| found.bundle == app.bundle);
            (found.is_some() || !app.optional).then(|| row(app, found, seen))
        })
        .collect())
}

/// What the click on "Connect" does next.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Refused before: macOS asks only once, so the page of System Settings.
    Settings(&'static str),
    AskData,
    AskAutomation,
    Done,
}

fn next_step(personal: Option<(&'static str, Option<bool>)>, automation: Automation) -> Step {
    match personal {
        Some((kind, Some(false))) => Step::Settings(kind),
        Some((_, None)) => Step::AskData,
        _ => match automation {
            Automation::Denied => Step::Settings("automation"),
            Automation::Ask => Step::AskAutomation,
            _ => Step::Done,
        },
    }
}

/// The question about data is answered later; this long is waited for the click.
const ANSWER: Duration = Duration::from_secs(120);

/// A closed app says nothing about Automation: opened in the background, without taking the screen.
/// `false`: it did not come up in time.
fn open_hidden(bundle: &str) -> bool {
    let _ = Command::new("/usr/bin/open")
        .args(["-g", "-j", "-b", bundle])
        .status();
    wait_until_open(Duration::from_secs(15), || automation(bundle, false))
}

fn wait_until_open(limit: Duration, ask: impl Fn() -> Automation) -> bool {
    let end = Instant::now() + limit;
    loop {
        if ask() != Automation::Closed {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn too_slow(name: &str) -> String {
    format!(
        "{name} {}",
        t(
            "braucht zu lange zum Starten. Öffne die App und klicke noch einmal auf „Verbinden“.",
            "takes too long to start. Open the app and click “Connect” again.",
        )
    )
}

/// "Connect" for one app: asks exactly what is missing, or opens the right page of System Settings when the
/// user said no before. Waits for the answers, so never on the main thread.
pub fn connect(
    id: &str,
    seen: &mut BTreeMap<String, bool>,
    settings: &dyn Fn(&str) -> Result<(), String>,
) -> Result<Row, String> {
    let app = APPS
        .iter()
        .find(|app| app.id == id)
        .ok_or_else(|| t("Unbekannte App", "Unknown app"))?;
    let installed = installed()?;
    let found = installed.iter().find(|found| found.bundle == app.bundle);
    if found.is_none() {
        return Ok(row(app, None, seen));
    }
    let personal = app
        .personal
        .and_then(|kind| Personal::named(kind).map(|personal| (kind, personal)));
    let data = || personal.map(|(kind, personal)| (kind, personal.answer()));
    if let Some((kind, personal)) = personal
        && personal.answer().is_none()
    {
        personal.request()?;
        let end = Instant::now() + ANSWER;
        while personal.answer().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(300));
        }
        if personal.answer() != Some(true) {
            // Just said no, or not answered: no second window on top.
            eprintln!("No access to {kind}");
            return Ok(row(app, found, seen));
        }
    } else if let Some((kind, Some(false))) = data() {
        settings(kind)?;
        return Ok(row(app, found, seen));
    }
    let mut now = automation(app.bundle, false);
    if now == Automation::Closed {
        if !open_hidden(app.bundle) {
            return Err(too_slow(
                found.map_or(app.name, |found| found.name.as_str()),
            ));
        }
        now = automation(app.bundle, false);
    }
    match next_step(data(), now) {
        Step::Settings(kind) => settings(kind)?,
        Step::AskAutomation => {
            let answer = automation(app.bundle, true);
            remember(seen, app.bundle, answer);
        }
        Step::AskData | Step::Done => {}
    }
    remember(seen, app.bundle, automation(app.bundle, false));
    Ok(row(app, found, seen))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_app_keeps_what_was_last_seen_and_is_never_refused_by_that() {
        assert_eq!(automation_answer(0), Automation::Granted);
        assert_eq!(automation_answer(-1743), Automation::Denied);
        assert_eq!(automation_answer(-1744), Automation::Ask);
        assert_eq!(automation_answer(-600), Automation::Closed);
        assert_eq!(automation_answer(-50), Automation::Unknown);
        assert_eq!(known(Automation::Closed, Some(true)), Status::Granted);
        assert_eq!(known(Automation::Closed, None), Status::Ask);
        assert_eq!(known(Automation::Granted, Some(false)), Status::Granted);
        assert_eq!(known(Automation::Ask, Some(true)), Status::Ask);

        let mut seen = BTreeMap::new();
        remember(&mut seen, "a", Automation::Granted);
        remember(&mut seen, "a", Automation::Closed);
        assert_eq!(seen.get("a"), Some(&true));
        assert_eq!(any_automation(&seen), Some(true));
        remember(&mut seen, "a", Automation::Denied);
        assert_eq!(any_automation(&seen), Some(false));
        remember(&mut seen, "a", Automation::Ask);
        assert_eq!(any_automation(&seen), None);
    }

    #[test]
    fn calendar_and_friends_need_data_and_automation() {
        use Status::{Ask, Denied, Granted};
        assert_eq!(combined(Granted, None), Granted);
        assert_eq!(combined(Granted, Some(Some(true))), Granted);
        assert_eq!(combined(Ask, Some(Some(true))), Ask);
        assert_eq!(combined(Granted, Some(None)), Ask);
        assert_eq!(combined(Granted, Some(Some(false))), Denied);
        assert_eq!(combined(Denied, Some(None)), Denied);
    }

    #[test]
    fn connect_asks_for_what_is_missing_and_opens_settings_after_a_no() {
        let calendar = |answer| Some(("calendar", answer));
        let closed = Automation::Ask;
        assert_eq!(next_step(calendar(None), closed), Step::AskData);
        assert_eq!(
            next_step(calendar(Some(false)), closed),
            Step::Settings("calendar")
        );
        assert_eq!(next_step(calendar(Some(true)), closed), Step::AskAutomation);
        assert_eq!(
            next_step(None, Automation::Denied),
            Step::Settings("automation")
        );
        assert_eq!(next_step(None, Automation::Granted), Step::Done);
        assert_eq!(next_step(None, Automation::Closed), Step::Done);
    }

    #[test]
    fn a_closed_app_is_marked_and_a_removed_one_no_longer_counts() {
        use Automation::{Closed, Granted, Unknown};
        assert!(from_memory(Closed, Some(true), None));
        assert!(from_memory(Unknown, Some(false), Some(Some(true))));
        assert!(!from_memory(Granted, Some(true), None));
        assert!(!from_memory(Closed, None, None));
        assert!(!from_memory(Closed, Some(true), Some(Some(false))));

        let mut seen = BTreeMap::from([("here".to_string(), false), ("gone".to_string(), true)]);
        keep_installed(&mut seen, &[]);
        assert_eq!(seen.len(), 2, "no list says nothing");
        let here = Installed {
            bundle: "here".into(),
            name: "Here".into(),
            icon: None,
        };
        keep_installed(&mut seen, &[here]);
        assert_eq!(any_automation(&seen), Some(false));
        let removed = row(&APPS[3], None, &mut seen);
        assert_eq!(removed.status, Status::Missing);
    }

    #[test]
    fn an_app_that_does_not_start_is_not_passed_over() {
        let short = Duration::from_millis(10);
        assert!(!wait_until_open(short, || Automation::Closed));
        assert!(wait_until_open(short, || Automation::Ask));
    }

    #[test]
    fn a_failed_list_is_remembered_for_a_short_while() {
        let ago = |seconds| Instant::now() - Duration::from_secs(seconds);
        let failed = |at| Some((at, Err::<Vec<Installed>, _>("no".to_string())));
        assert!(still_good(&failed(ago(1))).is_some_and(|list| list.is_err()));
        assert!(still_good(&failed(ago(31))).is_none());
        assert!(still_good(&Some((ago(31), Ok(Vec::new())))).is_some());
        assert!(still_good(&None).is_none());
    }

    #[test]
    fn the_ids_are_unique_and_the_settings_pages_exist() {
        let ids: std::collections::HashSet<_> = APPS.iter().map(|app| app.id).collect();
        assert_eq!(ids.len(), APPS.len());
        for app in APPS {
            if let Some(kind) = app.personal {
                assert!(Personal::named(kind).is_some(), "{kind}");
            }
        }
    }

    #[test]
    fn the_list_of_installed_apps_takes_only_png_icons() {
        let list = parse(
            r#"[{"bundle":"a","name":"A","icon":"data:image/png;base64,iVBORw0KGgo="},{"bundle":"b","name":"B","icon":"javascript:1"}]"#,
        )
        .unwrap();
        assert!(list[0].icon.is_some());
        assert!(list[1].icon.is_none());
    }

    /// Reads only: `ask` is off, so macOS shows nothing. Finder runs on every Mac.
    #[test]
    fn macos_answers_about_a_running_app_and_says_closed_for_a_missing_one() {
        assert_eq!(
            automation("dev.orbitbot.no-such-app", false),
            Automation::Closed
        );
        assert_ne!(automation("com.apple.finder", false), Automation::Closed);
        let installed = installed().unwrap();
        let finder = installed
            .iter()
            .find(|found| found.bundle == "com.apple.finder")
            .unwrap();
        assert!(finder.icon.is_some());
    }
}
