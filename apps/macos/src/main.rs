mod access;
mod bridge;
mod carry;
mod connection;
mod cua;
mod dictation;
mod files;
mod folder;
mod host;
mod keychain;
mod lang;
mod lima;
mod mac_apps;
mod native;
mod origin;
mod prefs;
mod provision;
mod speech_models;
mod speech_worker;
mod system;
mod tray;
mod update;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicU16;
use std::sync::atomic::Ordering::SeqCst;
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{AppHandle, Manager as _, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// Runs in every page of every window: no native right-click menu (it offers "Reload").
const NO_CONTEXT_MENU: &str =
    "document.addEventListener('contextmenu', event => event.preventDefault(), true);";

/// `identifier` in tauri.conf.json.
const APP_ID: &str = "dev.orbitbot.Orbit";

const SETUP_URL: &str = "tauri://localhost/index.html#change-server";

struct AppState {
    setup_work: Mutex<()>,
    connections: connection::Manager,
    prefs: Mutex<prefs::Prefs>,
    files: files::Known,
    updates: update::Updater,
    bridge_error: Option<String>,
    _bridge: Mutex<Option<bridge::Bridge>>,
}

/// Second line of defence after the capabilities: the calling page must be the bundled
/// setup window or the server UI on the current tunnel port (see `access.rs`).
fn guard(webview: &tauri::Webview, state: &AppState, command: &str) -> Result<(), String> {
    let url = webview.url().map_err(|error| error.to_string())?;
    let last = connection::current_port(&bridge::PORT);
    if access::may(&url, state.connections.port(), last, command) {
        Ok(())
    } else {
        Err(format!(
            "Diese Seite darf den App-Befehl {command} nicht nutzen"
        ))
    }
}

#[tauri::command]
fn connection_status(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "connection_status")?;
    let (settings, config_error) = match state.connections.settings() {
        Ok(settings) => (settings, None),
        Err(error) => (None, Some(error)),
    };
    let (screen, input) = native::permission_status();
    Ok(json!({
        "settings": settings,
        "nativeAvailable": state.connections.brings_native(),
        "pendingUpdate": state.connections.pending_update(),
        "suggestedTarget": connection::suggested_target(),
        "bridgeError": state
            .bridge_error
            .clone()
            .or_else(|| state.connections.mac_error())
            .or(config_error),
        "screen": screen,
        "input": input
    }))
}

/// Everything the page of the server at `url` finds when the window goes there. Never on the main thread.
fn prepare(webview: &tauri::Webview, connections: &connection::Manager, url: &str) {
    bring_texts(webview.app_handle(), connections);
    sign_in(webview, connections, url);
}

/// The server has another local port than before: its page finds the unsent texts there, too. What could
/// not be copied is tried again with the next connect.
fn bring_texts(app: &AppHandle, connections: &connection::Manager) {
    let Some((port, earlier)) = connections.uncopied() else {
        return;
    };
    for old in earlier {
        match carry::over(app, old, port) {
            Ok(()) => connections.copied(old),
            Err(error) => eprintln!("Unsent texts stay at the port before: {error}"),
        }
    }
}

/// Signs the window in to the server at `url` before it goes there (ADR 35): the login key as a
/// cookie of the session, which the web view keeps in memory and no page can read. Without a key
/// (no right to read it) the server's page asks for it, see `keep_pasted_key`. Never on the main thread:
/// reading the cookies back is what waits until the cookie is really stored.
fn sign_in(webview: &tauri::Webview, connections: &connection::Manager, url: &str) {
    let Ok(url) = url.parse::<Url>() else {
        return;
    };
    let Some(key) = connections.login() else {
        // The cookie counts for 127.0.0.1 on every port: the key of the server before must not
        // travel to this one.
        return forget_login(webview);
    };
    let cookie = format!(
        "{}={key}; Domain=127.0.0.1; Path=/; HttpOnly; SameSite=Lax",
        files::LOGIN_COOKIE
    );
    let stored = tauri::webview::Cookie::parse(cookie)
        .map_err(|error| error.to_string())
        .and_then(|cookie| webview.set_cookie(cookie).map_err(|e| e.to_string()))
        .and_then(|()| webview.cookies_for_url(url).map_err(|e| e.to_string()));
    if let Err(error) = stored {
        eprintln!("The window could not sign in: {error}");
    }
}

/// Never on the main thread, like `sign_in`.
fn forget_login(webview: &tauri::Webview) {
    let cookies = match webview.cookies() {
        Ok(cookies) => cookies,
        Err(error) => return eprintln!("The window's cookies are not readable: {error}"),
    };
    for cookie in cookies {
        if cookie.name() == files::LOGIN_COOKIE
            && cookie.domain() == Some("127.0.0.1")
            && let Err(error) = webview.delete_cookie(cookie)
        {
            eprintln!("The window kept an old login: {error}");
        }
    }
}

/// The user pasted the key into the page of the server: the app needs it, too, to open files in
/// other apps, and remembers it for the next start. `cookies()`, because `cookies_for_url` finds
/// nothing for an address that is a number. Never on the main thread, like `sign_in`.
fn keep_pasted_key(webview: &tauri::Webview, connections: &connection::Manager) {
    let cookies = match webview.cookies() {
        Ok(cookies) => cookies,
        Err(error) => return eprintln!("The window's cookies are not readable: {error}"),
    };
    let key = cookies.iter().find(|cookie| {
        cookie.name() == files::LOGIN_COOKIE && cookie.domain() == Some("127.0.0.1")
    });
    if let Some(key) = key {
        connections.adopt(key.value());
    }
}

/// Runs off the main thread (`async`): starting the tunnel can take up to 15 seconds and the
/// setup window must stay clickable so "Anderen Server wählen" can cancel.
#[tauri::command(async)]
fn connect(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    target: String,
    remote_port: u16,
) -> Result<String, String> {
    guard(&webview, &state, "connect")?;
    let _operation = state
        .setup_work
        .try_lock()
        .map_err(|_| "Eine Server-Aktion läuft bereits.")?;
    let result = state.connections.connect(&target, remote_port);
    if result
        .as_ref()
        .is_err_and(|reason| reason == connection::NEEDS_UPDATE)
        && let Some(server) = state.connections.pending_update()
        && (server.kind == connection::Kind::Local || clicked_for(&state, &server.target))
    {
        return perform_update(&app, &webview, &state);
    }
    result.inspect(|url| {
        // The click on "Update" has done its part, also when the server was up to date already.
        if state
            .prefs
            .lock()
            .is_ok_and(|prefs| !prefs.update_server.is_empty())
            && let Err(error) = update_prefs(&state, |prefs| prefs.update_server.clear())
        {
            eprintln!("The note about the server stays: {error}");
        }
        update::settle(APP_ID);
        prepare(&webview, &state.connections, url);
    })
}

/// Whether the click that brought this version meant this server, too (`app_update_install`). It counts
/// once: an update that fails shows its error and waits for the next click.
fn clicked_for(state: &AppState, target: &str) -> bool {
    let mut marker = String::new();
    let taken = update_prefs(state, |prefs| {
        marker = std::mem::take(&mut prefs.update_server)
    });
    taken.is_ok() && marker == update::server_marker(env!("CARGO_PKG_VERSION"), target)
}

fn perform_update(
    app: &AppHandle,
    webview: &tauri::Webview,
    state: &AppState,
) -> Result<String, String> {
    let (settings, ticket) = state
        .connections
        .update_ticket()
        .ok_or("Kein ausstehendes Server-Update.")?;
    // "Abbrechen" (`cancel_connect`) voids the ticket: it stops the update before the
    // installer starts and always skips the connect afterwards.
    provision::update(
        &settings,
        app.path().resource_dir().map_err(|e| e.to_string())?,
        &|value| report_setup(webview, value),
        &|| !state.connections.is_current(ticket),
    )?;
    report_setup(
        webview,
        json!({"phase":"connect-app","text":"App mit dem Server verbinden"}),
    );
    state
        .connections
        .connect_after_update(settings, ticket)
        .inspect(|url| {
            update::settle(APP_ID);
            prepare(webview, &state.connections, url);
        })
}

#[tauri::command(async)]
fn update_server(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    guard(&webview, &state, "update_server")?;
    let _operation = state
        .setup_work
        .try_lock()
        .map_err(|_| "Eine Server-Aktion läuft bereits.")?;
    perform_update(&app, &webview, &state)
}

fn report_setup(webview: &tauri::Webview, value: Value) {
    use tauri::Emitter as _;
    if webview
        .url()
        .is_ok_and(|url| access::caller(&url, None) == Some(access::Caller::Local))
    {
        let _ = webview.emit_to(
            tauri::EventTarget::webview_window("main"),
            "server-setup",
            value,
        );
    }
}

/// "Server einrichten": installs OrbitBot on a fresh server and connects to it. Progress
/// arrives as `server-setup` events. Runs off the main thread; it takes several minutes.
#[tauri::command(async)]
fn setup_server(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    mut request: provision::Request,
) -> Result<String, String> {
    guard(&webview, &state, "setup_server")?;
    let _operation = state
        .setup_work
        .try_lock()
        .map_err(|_| "Eine Server-Aktion läuft bereits.")?;
    let resources = app
        .path()
        .resource_dir()
        .map_err(|error| error.to_string())?;
    let report = |value| report_setup(&webview, value);
    if request.kind == connection::Kind::Native {
        let url = state.connections.setup_native(&report)?;
        report(json!({"phase":"connect-app","text":"App mit dem Server verbinden"}));
        prepare(&webview, &state.connections, &url);
        return Ok(url);
    }
    if request.kind == connection::Kind::Local {
        request.host = "127.0.0.1".into();
        request.ssh_port = lima::setup(&report)?;
        request.user = "root".into();
        request.password.clear();
    }
    let settings = provision::run_setup(request, resources, &report)?;
    // Save at once: if the first connection is slow, the set-up server stays reachable.
    state.connections.remember(&settings)?;
    report(json!({"phase":"connect-app","text":"App mit dem Server verbinden"}));
    state
        .connections
        .connect_with(settings)
        .inspect(|url| prepare(&webview, &state.connections, url))
}

/// "Neu aufgesetzt, alten Eintrag entfernen": the person confirmed that the server changed.
#[tauri::command(async)]
fn forget_server_key(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    host: String,
    ssh_port: u16,
) -> Result<(), String> {
    guard(&webview, &state, "forget_server_key")?;
    provision::forget_host(&host, ssh_port)
}

/// Also close a tunnel that finished while the loader was still visible.
#[tauri::command]
fn cancel_connect(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    guard(&webview, &state, "cancel_connect")?;
    state.connections.close()
}

#[tauri::command]
fn app_status(webview: tauri::Webview, state: tauri::State<'_, AppState>) -> Result<Value, String> {
    guard(&webview, &state, "app_status")?;
    let (screen, input) = native::permission_status();
    let background_work = state
        .prefs
        .lock()
        .map(|p| p.background_work)
        .unwrap_or(false);
    Ok(json!({
        "native": true,
        "accentColor": system::accent_color(),
        "bridgeError": state
            .bridge_error
            .clone()
            .or_else(|| state.connections.mac_error()),
        "server": state.connections.settings().ok().flatten().map(|settings| settings.shown()),
        "overridePane": override_pane(),
        "openAtLogin": system::open_at_login(),
        "backgroundWork": background_work,
        "updates": {"version": env!("CARGO_PKG_VERSION"), "auto": auto_update(&state)},
        "screen": screen,
        "input": input
    }))
}

/// Every call asks macOS afresh, so a switch turned on in System Settings shows without a restart.
/// Off the main thread (`async`): the first notification answer can take a moment.
#[tauri::command(async)]
fn permission_status(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "permission_status")?;
    let (screen, input) = native::permission_status();
    let automation = mac_apps::any_automation(&refresh_automation(&state));
    Ok(json!({
        "screen": screen,
        "input": input,
        "automation": automation,
        "notifications": system::notification_answer(),
        "microphone": system::microphone_answer(),
        "fullDisk": native::full_disk_access(),
        "calendar": system::Personal::Calendar.answer(),
        "contacts": system::Personal::Contacts.answer(),
        "reminders": system::Personal::Reminders.answer()
    }))
}

#[tauri::command]
fn request_permission(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    kind: String,
) -> Result<Value, String> {
    guard(&webview, &state, "request_permission")?;
    let granted = match kind.as_str() {
        "screen" => native::request_screen_permission(),
        "input" => native::request_input_permission(),
        // macOS has no prompt for Full Disk Access: only the list in System Settings.
        "fullDisk" | "full-disk" => native::full_disk_access() == Some(true),
        "microphone" => {
            if let Some(granted) = system::microphone_answer() {
                return Ok(json!({"granted":granted}));
            }
            system::request_microphone()?;
            return Ok(json!({"granted":null,"asked":true}));
        }
        // macOS shows its own prompt once and reports the answer only to the app.
        "notifications" => {
            system::request_notifications()?;
            return Ok(json!({"granted":null,"asked":true}));
        }
        // macOS asks by itself, once for each app an Orbi controls; the switches are in System Settings.
        "automation" => false,
        kind => {
            let personal = system::Personal::named(kind).ok_or("Unbekannte Berechtigung")?;
            if let Some(granted) = personal.answer() {
                return Ok(json!({"granted":granted}));
            }
            personal.request()?;
            return Ok(json!({"granted":null,"asked":true}));
        }
    };
    Ok(json!({"granted":granted}))
}

#[tauri::command]
fn open_permission_settings(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    kind: String,
) -> Result<(), String> {
    guard(&webview, &state, "open_permission_settings")?;
    native::open_permission_settings(&kind)?;
    show_drag_helper(&app, &kind);
    Ok(())
}

/// macOS 27.3 moved app control out of Accessibility into "System & App Protection Override":
/// no switch there, the person picks "Control Your Entire Mac and All Apps" behind the ⓘ.
fn override_pane() -> bool {
    static PANE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PANE.get_or_init(|| {
        let version = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .unwrap_or_default();
        let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (27, 3)
    })
}

/// Small window beside System Settings: drag OrbitBot from it into the privacy list
/// (Bedienungshilfen, Bildschirmaufnahme). It says when the switch is on and leads back.
fn show_drag_helper(app: &AppHandle, kind: &str) {
    // macOS lists no app under Full Disk Access by itself: the icon has to be dragged in too.
    let kind = match kind {
        "screen" | "input" => kind,
        "fullDisk" | "full-disk" => "fullDisk",
        _ => return,
    };
    if let Some(old) = app.get_webview_window("drag-helper") {
        let _ = old.destroy();
    }
    // The .app bundle that macOS lists: …/OrbitBot.app/Contents/MacOS/orbitbot-mac.
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.ancestors().nth(3).map(|p| p.to_path_buf()))
        .filter(|p| p.extension().is_some_and(|e| e == "app"));
    let Some(bundle) = bundle else {
        return; // `cargo run` has no bundle to drag
    };
    let setup = format!(
        "{NO_CONTEXT_MENU} window.DRAG_HELPER = {};",
        json!({
            "kind": kind,
            "app": bundle.to_string_lossy(),
            "override": override_pane(),
            "theme": app.state::<AppState>().prefs.lock().map(|p| p.theme()).unwrap_or(prefs::DEFAULT_THEME),
        })
    );
    let (width, height) = (320.0, 300.0);
    let mut builder = WebviewWindowBuilder::new(
        app,
        "drag-helper",
        WebviewUrl::App("drag-helper.html".into()),
    )
    .title("OrbitBot")
    .inner_size(width, height)
    .resizable(false)
    .decorations(false)
    .transparent(true) // the page draws a rounded card (macOSPrivateApi)
    .shadow(false) // CSS draws the shadow around the rounded card
    .always_on_top(true)
    .skip_taskbar(true)
    .initialization_script(&setup);
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        builder = builder.position(size.width - width - 32.0, (size.height - height) / 2.0);
    }
    if let Err(error) = builder.build() {
        eprintln!("{error}");
    }
}

#[tauri::command]
fn drag_helper_done(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    back: bool,
) -> Result<(), String> {
    guard(&webview, &state, "drag_helper_done")?;
    if back {
        show_main(&app);
    }
    if let Some(helper) = app.get_webview_window("drag-helper") {
        let _ = helper.destroy();
    }
    Ok(())
}

#[tauri::command]
fn set_open_at_login(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<Value, String> {
    guard(&webview, &state, "set_open_at_login")?;
    Ok(json!({"enabled": system::set_open_at_login(enabled)?}))
}

/// Changes one setting: reloads `prefs.json` first so fields this window does not know (the
/// Mac id) are kept, and holds both locks so two writers never lose each other's change.
fn update_prefs(state: &AppState, change: impl FnOnce(&mut prefs::Prefs)) -> Result<(), String> {
    let mut prefs = state
        .prefs
        .lock()
        .map_err(|_| "Die Einstellungen sind gerade belegt")?;
    let _file = prefs::FILE_LOCK
        .lock()
        .map_err(|_| "Die Einstellungen sind gerade belegt")?;
    let mut next = prefs::load();
    change(&mut next);
    prefs::save(&next)?;
    *prefs = next;
    Ok(())
}

#[tauri::command]
fn set_background_work(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<Value, String> {
    guard(&webview, &state, "set_background_work")?;
    update_prefs(&state, |prefs| prefs.background_work = enabled)?;
    Ok(json!({"enabled": enabled}))
}

fn auto_update(state: &AppState) -> bool {
    state.prefs.lock().is_ok_and(|prefs| !prefs.updates_by_hand)
}

/// What is known about a newer version (ADR 42). The page asks again and again: an event would bring the
/// window to the front.
#[tauri::command]
fn app_update_status(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "app_update_status")?;
    Ok(state.updates.status())
}

/// "Nach Updates suchen": also loads what it finds. Answers when that is done.
#[tauri::command(async)]
fn app_update_check(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "app_update_check")?;
    state.updates.check(APP_ID, true)?;
    Ok(state.updates.status())
}

#[tauri::command]
fn app_update_auto(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    enabled: bool,
) -> Result<Value, String> {
    guard(&webview, &state, "app_update_auto")?;
    update_prefs(&state, |prefs| prefs.updates_by_hand = !enabled)?;
    Ok(json!({"enabled": enabled}))
}

/// Swaps the app for the loaded version and starts it again. The new app then updates the server, too.
#[tauri::command(async)]
fn app_update_install(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    guard(&webview, &state, "app_update_install")?;
    let _operation = state.setup_work.try_lock().map_err(|_| {
        lang::t(
            "Eine Server-Aktion läuft. Versuche es danach erneut.",
            "A server action is running. Try again afterwards.",
        )
    })?;
    let server = state.connections.settings().ok().flatten();
    let mut marker = String::new();
    if let Some(server) = &server {
        marker = server.target.clone();
    }
    state.updates.install(APP_ID, &|version, staged| {
        let Some(server) = &server else {
            return Ok(());
        };
        // A newer app does not open an older server: one that cannot be updated from here keeps both.
        if !matches!(server.kind, connection::Kind::New | connection::Kind::Own)
            || (state.connections.server_version())
                .is_some_and(|running| !update::newer(version, &running))
        {
            return Ok(());
        }
        provision::can_update(server, &staged.join("Contents/Resources")).map_err(|reason| {
            let what = lang::t(
                "Es wurde nichts installiert, weil sich dein Server von hier nicht aktualisieren lässt.",
                "Nothing was installed, because your server cannot be updated from here. Update it on the server itself first.",
            );
            if lang::t("de", "en") == "de" {
                format!("{what} {reason}")
            } else {
                what.into()
            }
        })
    })?;
    if let Some(version) = state.updates.status()["version"].as_str() {
        let marker = update::server_marker(version, &marker);
        if let Err(error) = update_prefs(&state, |prefs| prefs.update_server = marker) {
            eprintln!("The server will ask for its update: {error}");
        }
    }
    app.exit(0);
    Ok(())
}

/// The app icon is fixed: the light one of the bundle. Both commands stay for server pages that still
/// offer the choice; a stored "dark" is ignored.
const APP_ICON: &str = "light";

#[tauri::command]
fn get_app_icon(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<&'static str, String> {
    guard(&webview, &state, "get_app_icon")?;
    Ok(APP_ICON)
}

#[tauri::command]
fn set_app_icon(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<&'static str, String> {
    guard(&webview, &state, "set_app_icon")?;
    Ok(APP_ICON)
}

/// Keeps what `change` found about "Automation": only its differences, so a second writer loses nothing.
fn with_automation<T>(
    state: &AppState,
    change: impl FnOnce(&mut std::collections::BTreeMap<String, bool>) -> T,
) -> T {
    let before = state
        .prefs
        .lock()
        .map(|prefs| prefs.automation.clone())
        .unwrap_or_default();
    let mut seen = before.clone();
    let result = change(&mut seen);
    if seen != before {
        let saved = update_prefs(state, |prefs| {
            for bundle in before.keys().filter(|bundle| !seen.contains_key(*bundle)) {
                prefs.automation.remove(bundle);
            }
            for (bundle, allowed) in &seen {
                if before.get(bundle) != Some(allowed) {
                    prefs.automation.insert(bundle.clone(), *allowed);
                }
            }
        });
        if let Err(error) = saved {
            eprintln!("What macOS said is not saved: {error}");
        }
    }
    result
}

/// What macOS says now, on top of what was seen before. Never asks.
fn refresh_automation(state: &AppState) -> std::collections::BTreeMap<String, bool> {
    with_automation(state, |seen| {
        for (bundle, now) in mac_apps::look() {
            mac_apps::remember(seen, bundle, now);
        }
        mac_apps::forget_removed(seen);
        seen.clone()
    })
}

/// "Plugins > Mac": the apps of this Mac with their icons and whether OrbitBot may use them.
#[tauri::command(async)]
fn mac_apps(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<mac_apps::Row>, String> {
    guard(&webview, &state, "mac_apps")?;
    with_automation(&state, mac_apps::list)
}

/// "Connect": asks macOS for this one app, or opens System Settings after an earlier no.
#[tauri::command(async)]
fn mac_app_connect(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<mac_apps::Row, String> {
    guard(&webview, &state, "mac_app_connect")?;
    with_automation(&state, |seen| {
        mac_apps::connect(&id, seen, &native::open_permission_settings)
    })
}

fn dictation_removed(state: &AppState) -> bool {
    state.prefs.lock().is_ok_and(|prefs| prefs.dictation_off)
}

/// The app's language, for the state and the error texts.
fn app_language() -> &'static str {
    lang::t("de", "en")
}

#[tauri::command(async)]
fn dictation_state(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "dictation_state")?;
    Ok(dictation_now(&state))
}

#[tauri::command(async)]
fn dictation_install(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "dictation_install")?;
    update_prefs(&state, |prefs| prefs.dictation_off = false)?;
    if let Some(pane) = dictation::install(app_language())? {
        native::open_permission_settings(pane)?;
    }
    Ok(dictation_now(&state))
}

/// Apple's model belongs to macOS: removing means OrbitBot does not use it any more.
#[tauri::command(async)]
fn dictation_remove(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "dictation_remove")?;
    update_prefs(&state, |prefs| prefs.dictation_off = true)?;
    Ok(dictation_now(&state))
}

/// A recording of the chat as text. The audio stays on this Mac.
#[tauri::command(async)]
fn dictation_transcribe(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    audio: String,
    mime: String,
    lang: String,
) -> Result<Value, String> {
    guard(&webview, &state, "dictation_transcribe")?;
    let engine = speech_models::find(&speech_model(&state))
        .and_then(|model| Some((model, speech_store().ok()?.ready(model)?)));
    dictation::transcribe(&audio, &mime, &lang, dictation_removed(&state), engine)
}

fn speech_model(state: &AppState) -> String {
    state
        .prefs
        .lock()
        .map_or_else(|_| String::new(), |prefs| prefs.speech_model.clone())
}

fn speech_store() -> Result<speech_models::Store, String> {
    Ok(speech_models::Store::new(&connection::app_dir()?))
}

fn dictation_now(state: &AppState) -> Value {
    let models = speech_store().map_or(json!([]), |store| store.list(&speech_model(state)));
    dictation::state(dictation_removed(state), app_language(), models)
}

/// The downloadable speech models: `load`, `cancel`, `remove`, and `use` (`apple` is one to use, too).
#[tauri::command(async)]
fn dictation_model(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
    action: String,
) -> Result<Value, String> {
    guard(&webview, &state, "dictation_model")?;
    let store = speech_store()?;
    match (action.as_str(), speech_models::find(&id)) {
        ("use", None) if id == "apple" => {
            update_prefs(&state, |prefs| prefs.speech_model.clear())?;
            speech_worker::stop(None);
        }
        ("use", Some(model)) if store.ready(model).is_some() => {
            update_prefs(&state, |prefs| prefs.speech_model = id)?;
        }
        ("load", Some(model)) => {
            if store.claim(model) {
                std::thread::spawn(move || {
                    // The first model is what the user wanted to dictate with; another one waits for "Use".
                    let state = app.state::<AppState>();
                    if store.load(model) && speech_model(&state).is_empty() {
                        let _ = update_prefs(&state, |prefs| prefs.speech_model = id);
                    }
                });
            }
        }
        ("cancel", Some(model)) => store.cancel(model),
        ("remove", Some(model)) => {
            store.remove(model)?;
            if speech_model(&state) == id {
                update_prefs(&state, |prefs| prefs.speech_model.clear())?;
            }
        }
        _ => return Err("unknown".into()),
    }
    Ok(dictation_now(&state))
}

fn mac_paused() -> bool {
    bridge::PAUSED.load(std::sync::atomic::Ordering::SeqCst)
}

#[tauri::command]
fn mac_access_paused(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Value, String> {
    guard(&webview, &state, "mac_access_paused")?;
    Ok(json!({"paused": mac_paused()}))
}

/// The pauses so far, and the lock under which the switch changes. A pause counts up, so a "yes" to a
/// question asked before it does not undo it.
static PAUSES: Mutex<u64> = Mutex::new(0);
/// One question at a time, however often a page asks.
static ASKING_TO_RESUME: Mutex<()> = Mutex::new(());

/// Pauses Mac access; nothing can lift it while the returned guard lives.
fn pause(pauses: &Mutex<u64>) -> std::sync::MutexGuard<'_, u64> {
    let mut count = pauses.lock().unwrap_or_else(|e| e.into_inner());
    *count += 1;
    bridge::PAUSED.store(true, SeqCst);
    count
}

fn resume_dialog() -> [&'static str; 4] {
    use lang::t;
    [
        t(
            "Orbis diesen Mac wieder nutzen lassen?",
            "Let Orbis use this Mac again?",
        ),
        t(
            "Danach können deine Orbis wieder Befehle ausführen, Dateien nutzen und Programme auf diesem Mac bedienen.",
            "Your Orbis can then run commands, use files and operate apps on this Mac again.",
        ),
        t("Abbrechen", "Cancel"),
        t("Erlauben", "Allow"),
    ]
}

/// Lifting the pause, only after a "yes" that macOS shows: any script of the page can call the command.
/// `Ok(false)`: stays paused.
fn resume(
    pauses: &Mutex<u64>,
    confirm: impl FnOnce() -> Result<bool, String>,
    lift: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    let count = || pauses.lock().unwrap_or_else(|e| e.into_inner());
    let before = *count();
    // Asked without the lock: a pause must not wait for the answer.
    if !confirm()? {
        return Ok(false);
    }
    let now = count();
    if *now != before {
        return Ok(false);
    }
    lift()?;
    Ok(true)
}

/// The switch "Orbis may use this Mac" in the settings. Switching it off works at once; switching it on asks
/// first. `{paused}` is what holds afterwards, `declined` when the question was not answered with "Allow".
#[tauri::command(async)]
fn set_mac_access_paused(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    paused: bool,
) -> Result<Value, String> {
    guard(&webview, &state, "set_mac_access_paused")?;
    if paused {
        let _switching = pause(&PAUSES);
        // It can wait for the driver for seconds.
        std::thread::spawn(cua::stop);
        // Paused now either way; an error says that a restart would forget it.
        bridge::save_paused(true)?;
    } else if mac_paused() {
        let Ok(_one) = ASKING_TO_RESUME.try_lock() else {
            return Ok(json!({"paused": true, "declined": true}));
        };
        let resumed = resume(
            &PAUSES,
            || confirmed(resume_dialog()),
            || {
                // Saved first: what is not saved as lifted stays paused.
                bridge::save_paused(false)?;
                bridge::PAUSED.store(false, SeqCst);
                Ok(())
            },
        )?;
        return Ok(json!({"paused": !resumed, "declined": !resumed}));
    }
    Ok(json!({"paused": paused}))
}

/// Window colour behind the page, so a theme never flashes the other colour while a page
/// loads. The values are `--flaeche-hintergrund` of the server UI (core/tokens.css).
fn paint_window(window: &tauri::WebviewWindow, theme: &str) {
    let light = match theme {
        "light" => true,
        "dark" => false,
        _ => window
            .theme()
            .is_ok_and(|system| system == tauri::Theme::Light),
    };
    let color = if light {
        tauri::window::Color(245, 245, 245, 255)
    } else {
        tauri::window::Color(6, 6, 8, 255)
    };
    let _ = window.set_background_color(Some(color));
}

#[tauri::command]
fn get_app_theme(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<&'static str, String> {
    guard(&webview, &state, "get_app_theme")?;
    state
        .prefs
        .lock()
        .map(|prefs| prefs.theme())
        .map_err(|_| "Die Einstellungen sind gerade belegt".into())
}

/// The server UI tells the app the language it shows ("de" or "en"), so the menu bar and the
/// app's own dialogs use the same one. Anything else is refused.
#[tauri::command]
fn set_app_language(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    language: String,
) -> Result<&'static str, String> {
    guard(&webview, &state, "set_app_language")?;
    let language = lang::parse(&language).ok_or("Unbekannte Sprache")?;
    update_prefs(&state, |prefs| prefs.language = language.into())?;
    if lang::set(language) {
        let handle = app.clone();
        app.run_on_main_thread(move || {
            if let Err(error) = build_menu(&handle) {
                eprintln!("{error}");
            }
        })
        .map_err(|error| error.to_string())?;
    }
    Ok(language)
}

/// The server UI tells the app which theme its settings use ("dark", "light" or "system"),
/// so the setup window and the permission helper match it. Anything else is refused.
#[tauri::command]
fn set_app_theme(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    theme: String,
) -> Result<&'static str, String> {
    guard(&webview, &state, "set_app_theme")?;
    let theme = prefs::parse_theme(&theme).ok_or("Unbekanntes Design")?;
    update_prefs(&state, |prefs| prefs.theme = theme.into())?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window("main") {
            paint_window(&window, theme);
        }
    })
    .map_err(|error| error.to_string())?;
    Ok(theme)
}

/// Trims and bounds notification text so a page cannot post huge banners.
fn clip(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(limit - 1).collect();
    clipped.push('…');
    clipped
}

#[tauri::command]
fn notify(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    title: String,
    body: String,
    chat: Option<String>,
) -> Result<(), String> {
    guard(&webview, &state, "notify")?;
    let title = clip(&title, 80);
    if title.is_empty() {
        return Err("Eine Mitteilung braucht einen Titel".into());
    }
    system::notify(&title, &clip(&body, 240), chat.as_deref())
}

/// The file of an attachment: the copy already in the cache folder (it may have been edited with "Open with", so it is never
/// fetched over), else fetched through the tunnel. Calls for the same id take turns.
/// The cache folder name of the connected server; without a known server there is no cache (one
/// shared folder would mix the files of different servers).
fn server_key_of(state: &AppState) -> Result<String, String> {
    let settings = state
        .connections
        .settings()
        .ok()
        .flatten()
        .ok_or("Der Server ist nicht bekannt")?;
    Ok(files::server_key(&settings.target))
}

fn fetch_file(state: &AppState, id: &str) -> Result<std::path::PathBuf, String> {
    let root = files::cache_dir(APP_ID)?;
    if state.files.first_sweep() {
        // Before this call takes its own turn: the sweep skips every id whose turn is taken, so it never removes a copy that a call is just handing out.
        files::sweep(&root, files::KEEP, &state.files);
        // Pictures of a run that ended in the middle.
        files::sweep(&files::previews_dir(APP_ID)?, files::KEEP, &state.files);
    }
    let key = server_key_of(state)?;
    let base = root.join(&key);
    let lock = state.files.lock_for(&format!("{key}/{id}"));
    let _turn = lock.lock().map_err(|_| "Interner Fehler".to_string())?;
    if let Some(file) = files::existing(&base, id) {
        files::touch(&base, id); // used again: the copy counts as new for the sweep
        return Ok(file);
    }
    let port = state
        .connections
        .port()
        .ok_or("Der Server ist nicht verbunden")?;
    let login = state.connections.login();
    let (name, bytes) = files::fetch(port, id, login.as_deref())?;
    files::store(&base, id, &name, &bytes)
}

/// "Herunterladen": saves the attachment in the Downloads folder and shows it in Finder.
fn download(app: &AppHandle, id: &str) {
    let fetched = || -> Result<_, String> {
        let connections = &app.state::<AppState>().connections;
        let port = connections.port().ok_or("Der Server ist nicht verbunden")?;
        files::fetch(port, id, connections.login().as_deref())
    };
    // The error for the log and what the user reads about it.
    let saved = || -> Result<PathBuf, (String, String)> {
        let (name, bytes) = fetched().map_err(|error| {
            let reason = files::reason(&error, lang::english());
            (error, reason)
        })?;
        let folder = app.path().download_dir().map_err(|error| error.to_string());
        folder
            .and_then(|folder| files::save_new(&folder, &name, &bytes))
            .map_err(|error| {
                let hint = lang::t(
                    "Prüfe, ob auf deinem Mac noch Speicher frei ist und ob OrbitBot in den Systemeinstellungen unter „Datenschutz & Sicherheit → Dateien & Ordner“ auf „Downloads“ zugreifen darf. Versuche es dann noch einmal.",
                    "Check that your Mac has free storage and that OrbitBot may use “Downloads Folder” in System Settings under “Privacy & Security → Files & Folders”. Then try again.",
                );
                (error, hint.into())
            })
    };
    match saved() {
        Ok(file) => {
            let _ = files::perform(&files::Choice::Finder(file));
        }
        Err((error, reason)) => {
            eprintln!("The download failed: {error}");
            alert(
                lang::t(
                    "Die Datei konnte nicht heruntergeladen werden",
                    "The file could not be downloaded",
                ),
                &reason,
            );
        }
    }
}

/// "Öffnen mit" (ADR 25): fetches the attachment, asks macOS which apps open it and remembers that
/// list for `file_open_with`. Only an attachment id comes in.
#[tauri::command(async)]
fn file_open_with_apps(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Value, String> {
    guard(&webview, &state, "file_open_with_apps")?;
    open_with_apps(&state, &id).map_err(|error| files::reason(&error, lang::english()))
}

fn open_with_apps(state: &AppState, id: &str) -> Result<Value, String> {
    if !files::valid_id(id) {
        return Err("Ungültige Datei-ID".into());
    }
    let file = fetch_file(state, id)?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let blocked = files::blocked(name);
    let apps = if blocked {
        Vec::new()
    } else {
        files::apps_for(&file)?
    };
    state
        .files
        .remember(&server_key_of(state)?, id, file, apps.clone(), blocked);
    Ok(json!({ "apps": apps, "blocked": blocked }))
}

/// Opens the file with one app of the list handed out before, or shows it in Finder (`app` = "finder").
#[tauri::command(async)]
fn file_open_with(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
    app: String,
) -> Result<(), String> {
    guard(&webview, &state, "file_open_with")?;
    let open = || {
        let choice = state.files.choose(&server_key_of(&state)?, &id, &app)?;
        files::touch_file(choice.file()); // used again: the copy counts as new for the sweep
        files::perform(&choice)
    };
    open().map_err(|error| files::reason(&error, lang::english()))
}

/// A card of a file that lies on this Mac (ADR 43): opens the original with its usual program, or
/// shows it in Finder. Only an attachment id comes in; the path comes from the server over the
/// tunnel and is checked here.
#[tauri::command(async)]
fn file_original(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
    reveal: bool,
) -> Result<Value, String> {
    guard(&webview, &state, "file_original")?;
    let open = || -> Result<bool, String> {
        let port = state
            .connections
            .port()
            .ok_or("Der Server ist nicht verbunden")?;
        let path = files::original(port, &id, state.connections.login().as_deref())?;
        let home = std::env::var("HOME").map_err(|_| "Interner Fehler")?;
        let file = files::check_original(&path, std::path::Path::new(&home))?;
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let app = if reveal || !files::opens_in_place(name) {
            None
        } else {
            let apps = files::apps_for(&file)?;
            apps.iter().find(|a| a.default).or(apps.first()).cloned()
        };
        let shown = app.is_none();
        files::perform(&match app {
            Some(app) => files::Choice::App {
                app: app.path,
                file,
            },
            None => files::Choice::Finder(file),
        })?;
        Ok(shown)
    };
    open()
        .map(|revealed| json!({ "revealed": revealed }))
        .map_err(|error| files::reason(&error, lang::english()))
}

/// The map apps of this Mac with their icons, for "Karten ▾" on the page of a place. The page opens them by link.
#[tauri::command(async)]
fn map_apps(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<files::MapApp>, String> {
    guard(&webview, &state, "map_apps")?;
    files::map_apps()
}

/// The macOS thumbnail (PNG bytes) of an attachment, for office and iWork files the browser cannot show.
#[tauri::command(async)]
fn file_thumbnail(
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<tauri::ipc::Response, String> {
    guard(&webview, &state, "file_thumbnail")?;
    if !files::valid_id(&id) {
        return Err("Ungültige Datei-ID".into());
    }
    let file = fetch_file(&state, &id)?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !files::thumbnailable(name) {
        return Err("Für diese Datei gibt es kein Vorschaubild".into());
    }
    // A folder of its own per call: two thumbnails of one file never delete each other's folder.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let scratch = files::previews_dir(APP_ID)?.join(format!("{id}-{stamp:x}.thumb"));
    files::thumbnail(&file, &scratch).map(tauri::ipc::Response::new)
}

/// Closes the tunnel and shows the bundled setup window; the SSH target can only be
/// changed there, never by the server UI.
fn show_setup(app: &AppHandle) -> Result<(), String> {
    app.state::<AppState>().connections.close()?;
    let window = app.get_webview_window("main").ok_or("Das Fenster fehlt")?;
    window
        .navigate(SETUP_URL.parse().expect("setup URL"))
        .map_err(|error| error.to_string())?;
    show_main(app);
    Ok(())
}

/// Brings the window back: closed (background work), minimized or behind another app.
fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    look_for_update(app, update::QUIET);
}

/// Looks for a newer version if the user lets it and the last look is `gap` ago. In a thread of its own.
fn look_for_update(app: &AppHandle, gap: std::time::Duration) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !auto_update(&state) || !state.updates.due(gap) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // No network or an own build: nobody asked, so nobody hears about it.
        if let Err(error) = app.state::<AppState>().updates.check(APP_ID, false) {
            eprintln!("No look for updates: {error}");
        }
    });
}

/// Keeps the menu bar current and notices what macOS says about apps that run right now.
fn watch_menu_bar(app: AppHandle) {
    std::thread::spawn(move || {
        for turn in 0u64..=u64::MAX {
            std::thread::sleep(std::time::Duration::from_secs(if turn == 0 {
                2
            } else {
                10
            }));
            let state = app.state::<AppState>();
            if turn % 6 == 0 {
                refresh_automation(&state);
            }
            let now = match state.connections.port() {
                Some(port) => match tray::ask(port, state.connections.login().as_deref()) {
                    Some(now) => now,
                    None => continue,
                },
                None => tray::offline(&tray::current().figure),
            };
            if now.main.is_some()
                && state
                    .prefs
                    .lock()
                    .is_ok_and(|prefs| prefs.menu_figure != now.figure)
                && let Err(error) =
                    update_prefs(&state, |prefs| prefs.menu_figure = now.figure.clone())
            {
                eprintln!("{error}");
            }
            if now != tray::current() {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Err(error) = tray::show(&handle, now) {
                        eprintln!("{error}");
                    }
                });
            }
        }
    });
}

/// The chat of an Orbi, in front; `write`: ready to type.
fn open_chat(app: &AppHandle, id: &str, write: bool) {
    page_event(app, "orbit:open-chat", json!({"chat": format!("bot:{id}")}));
    if write && let Some(window) = app.get_webview_window("main") {
        let _ =
            window.eval("setTimeout(() => document.getElementById('chatInput')?.focus(), 100);");
    }
}

#[tauri::command]
fn change_server(
    app: AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    guard(&webview, &state, "change_server")?;
    show_setup(&app)
}

/// Runs a page action in the open window: the server UI listens for these events.
fn page_event(app: &AppHandle, name: &str, detail: Value) {
    show_main(app);
    if let Some(window) = app.get_webview_window("main") {
        let script = format!(
            "window.dispatchEvent(new CustomEvent({}, {{ detail: {detail}, cancelable: true }}));",
            json!(name)
        );
        let _ = window.eval(script);
    }
}

fn page_key(app: &AppHandle, key: &str) {
    show_main(app);
    if let Some(window) = app.get_webview_window("main") {
        let script = format!(
            "document.dispatchEvent(new KeyboardEvent('keydown', {{ key: {}, metaKey: true, bubbles: true }}));",
            json!(key)
        );
        let _ = window.eval(script);
    }
}

fn open_link(url: &Url) {
    if let Err(error) = native::open_external(url) {
        eprintln!("{error}");
    }
}

/// Builds the menu bar and the menu-bar icon's menu in the app's language; again after a change.
fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    use lang::t;
    let settings = MenuItemBuilder::with_id("settings", t("Einstellungen …", "Settings …"))
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    tray::show(app, tray::current())?;
    let orbit = SubmenuBuilder::new(app, "OrbitBot")
        .about_with_text(t("Über OrbitBot", "About OrbitBot"), None)
        .text(
            "check-updates",
            t("Nach Updates suchen …", "Check for Updates …"),
        )
        .separator()
        .item(&settings)
        .separator()
        .text(
            "screen-permission",
            t("Bildschirmaufnahme erlauben …", "Allow screen recording …"),
        )
        .text(
            "input-permission",
            t("Bedienungshilfen erlauben …", "Allow accessibility …"),
        )
        .separator()
        .text("change-server", t("Server wechseln …", "Change server …"))
        .text(
            "remove-orbitbot",
            t("OrbitBot entfernen …", "Remove OrbitBot …"),
        )
        .separator()
        .hide_with_text(t("OrbitBot ausblenden", "Hide OrbitBot"))
        .hide_others_with_text(t("Andere ausblenden", "Hide Others"))
        .show_all_with_text(t("Alle einblenden", "Show All"))
        .separator()
        .quit_with_text(t("OrbitBot beenden", "Quit OrbitBot"))
        .build()?;
    let file = SubmenuBuilder::new(app, t("Ablage", "File"))
        .text("new-orbi", t("Neuer Orbi", "New Orbi"))
        .text("new-group", t("Neue Gruppe", "New Group"))
        .text("new-routine", t("Neue Routine", "New Routine"))
        .text("new-skill", t("Neuer Skill", "New Skill"))
        .separator()
        .text("search", t("Suchen …", "Search …"))
        .separator()
        .close_window_with_text(t("Fenster schließen", "Close Window"))
        .build()?;
    let edit = SubmenuBuilder::new(app, t("Bearbeiten", "Edit"))
        .undo_with_text(t("Widerrufen", "Undo"))
        .redo_with_text(t("Wiederholen", "Redo"))
        .separator()
        .cut_with_text(t("Ausschneiden", "Cut"))
        .copy_with_text(t("Kopieren", "Copy"))
        .paste_with_text(t("Einsetzen", "Paste"))
        .select_all_with_text(t("Alles auswählen", "Select All"))
        .build()?;
    let view = SubmenuBuilder::new(app, t("Darstellung", "View"))
        .text(
            "toggle-sidebar",
            t("Seitenleiste ein-/ausblenden", "Show/Hide Sidebar"),
        )
        .separator()
        .fullscreen_with_text(t("Vollbild", "Full Screen"))
        .build()?;
    let window = SubmenuBuilder::new(app, t("Fenster", "Window"))
        .minimize_with_text(t("Im Dock ablegen", "Minimize"))
        .maximize_with_text(t("Zoomen", "Zoom"))
        .build()?;
    app.set_menu(
        MenuBuilder::new(app)
            .items(&[&orbit, &file, &edit, &view, &window])
            .build()?,
    )?;
    Ok(())
}

/// The name the kept SSH key gets in `~/.ssh`, unless another file has it.
const KEPT_KEY: &str = "orbitbot_ed25519";

/// Copies the app's SSH key and its `.pub` to `ssh_dir` without ever replacing a file: it may be
/// the only way into a server whose password login is off. A copy of the same key is reused,
/// else the first free name of `orbitbot_ed25519`, `_2`, `_3`, ….
fn keep_key(key: &Path, ssh_dir: &Path) -> Result<PathBuf, String> {
    let failed = |error: std::io::Error| {
        let what = lang::t(
            "Der SSH-Schlüssel wurde nicht gesichert",
            "The SSH key was not saved",
        );
        format!("{what}: {error}")
    };
    let secret = std::fs::read(key).map_err(failed)?;
    let public = std::fs::read(key.with_extension("pub")).ok();
    std::fs::create_dir_all(ssh_dir).map_err(failed)?;
    // Also a link that leads nowhere takes its name.
    let taken = |path: &Path| path.symlink_metadata().is_ok();
    for number in 1..1000 {
        let name = match number {
            1 => KEPT_KEY.to_string(),
            _ => format!("{KEPT_KEY}_{number}"),
        };
        let keep = ssh_dir.join(&name);
        let keep_pub = ssh_dir.join(format!("{name}.pub"));
        let same = std::fs::read(&keep).is_ok_and(|other| other == secret);
        if !same {
            if taken(&keep) || taken(&keep_pub) {
                continue;
            }
            write_new(&keep, &secret, 0o600).map_err(failed)?;
        }
        if let Some(public) = &public
            && !taken(&keep_pub)
        {
            write_new(&keep_pub, public, 0o644).map_err(failed)?;
        }
        return Ok(keep);
    }
    Err(lang::t(
        "Der SSH-Schlüssel wurde nicht gesichert: in ~/.ssh ist kein Name frei",
        "The SSH key was not saved: no name is free in ~/.ssh",
    )
    .into())
}

fn write_new(path: &Path, content: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

fn alert(title: &str, message: &str) {
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display alert (item 1 of argv) message (item 2 of argv)",
            "-e",
            "end run",
            "--",
            title,
            message,
        ])
        .status();
}

/// The question the settings page asks before "Server wechseln", for the same entry of the menu.
/// `here`: OrbitBot runs on this Mac, so leaving it ends what the Orbis are doing.
fn change_dialog(here: bool) -> [&'static str; 4] {
    use lang::t;
    let text = if here {
        t(
            "Danach wählst du neu, wo OrbitBot läuft. Deine Orbis und Chats bleiben auf diesem Mac. Was sie gerade tun, kann dabei abbrechen.",
            "Then you choose again where OrbitBot runs. Your Orbis and chats stay on this Mac. What they are doing right now may stop.",
        )
    } else {
        t(
            "OrbitBot trennt die App von diesem Server. Deine Orbis und Chats bleiben auf dem Server. Du kannst dich jederzeit wieder verbinden.",
            "OrbitBot disconnects the app from this server. Your Orbis and chats stay on the server. You can reconnect at any time.",
        )
    };
    [
        t("Server wechseln?", "Change server?"),
        text,
        t("Abbrechen", "Cancel"),
        t("Server wechseln", "Change server"),
    ]
}

/// Title, text, "keep" button and "remove" button of the dialog before OrbitBot is removed.
fn remove_dialog() -> [&'static str; 4] {
    use lang::t;
    [
        t("OrbitBot entfernen?", "Remove OrbitBot?"),
        t(
            "OrbitBot auf diesem Mac (auch die lokale Ubuntu-VM), alle darin gespeicherten Orbis, App-Daten, eingefügte Server-Schlüssel im Schlüsselbund und zwischengespeicherte Dateien werden endgültig gelöscht. Externe Server bleiben erhalten, ihr SSH-Schlüssel bleibt im Ordner ~/.ssh (orbitbot_ed25519; eine dort schon vorhandene Datei wird nicht ersetzt).",
            "OrbitBot on this Mac (also the local Ubuntu VM), all Orbis stored in it, app data, pasted server keys in your keychain and cached files are deleted for good. External servers are kept, their SSH key stays in the folder ~/.ssh (orbitbot_ed25519; a file already there is not replaced).",
        ),
        t("Abbrechen", "Cancel"),
        t("Endgültig entfernen", "Remove permanently"),
    ]
}

/// A dialog of macOS whose default is `cancel`; `true` only after a click on `confirm`.
fn confirmed([title, text, cancel, confirm]: [&str; 4]) -> Result<bool, String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display dialog (item 2 of argv) with title (item 1 of argv) buttons {item 3 of argv, item 4 of argv} default button (item 3 of argv) cancel button (item 3 of argv) with icon caution",
            "-e",
            "end run",
            "--",
            title,
            text,
            cancel,
            confirm,
        ])
        .output()
        .map_err(|e| e.to_string())?;
    Ok(output.status.success())
}

/// What the page kept in the web view: also the text of a message that never went out. macOS puts it
/// beside the folders of the app.
fn remove_page_data(library: &Path) -> std::io::Result<()> {
    for folder in ["WebKit", "HTTPStorages"] {
        match std::fs::remove_dir_all(library.join(folder).join(APP_ID)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn remove_orbitbot(app: &AppHandle) -> Result<(), String> {
    if !confirmed(remove_dialog())? {
        return Ok(());
    }
    let state = app.state::<AppState>();
    let _operation = state.setup_work.try_lock().map_err(|_| {
        lang::t(
            "Eine Server-Aktion läuft. Versuche es danach erneut.",
            "A server action is running. Try again afterwards.",
        )
    })?;
    let dir = connection::app_dir()?;
    // Delete the VM first. A failed limactl command leaves its files and keys
    // intact so removal can be retried.
    // The tunnel first: its watch would start the VM again while it is deleted.
    state.connections.close()?;
    lima::remove(&dir)?;
    state.connections.remove_native()?;
    drop(pause(&PAUSES));
    state
        ._bridge
        .lock()
        .map_err(|_| lang::t("Mac-Verbindung belegt", "The Mac connection is busy"))?
        .take();
    // Keep the only key to external servers whose password login the setup may have turned off.
    let key = dir.join("ssh/id_ed25519");
    let mut kept = None;
    if key.is_file() {
        let home = PathBuf::from(
            std::env::var_os("HOME").ok_or(lang::t("HOME fehlt", "HOME is missing"))?,
        );
        kept = Some(keep_key(&key, &home.join(".ssh"))?);
    }
    update::let_go(APP_ID);
    if let Some(cache) = files::cache_dir(APP_ID)?.parent() {
        match std::fs::remove_dir_all(cache) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    // It never stops the removal.
    if let Some(home) = std::env::var_os("HOME")
        && let Err(error) = remove_page_data(&PathBuf::from(home).join("Library"))
    {
        eprintln!("The page data stays: {error}");
    }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    // A key that stays is told, but never stops the removal.
    if let Err(error) = keychain::forget_all() {
        eprintln!("{error}");
        alert(
            lang::t("OrbitBot entfernt", "OrbitBot removed"),
            lang::t(
                "Ein Server-Schlüssel liegt noch im Schlüsselbund. Du kannst ihn in der App „Schlüsselbundverwaltung“ unter „dev.orbitbot.Orbit.login“ löschen.",
                "A server key is still in your keychain. You can delete it in “Keychain Access” under “dev.orbitbot.Orbit.login”.",
            ),
        );
    }
    // Else the app, still in /Applications, starts at the next login and makes its folder again.
    // A problem with the login item never blocks the removal.
    if system::open_at_login()
        && let Err(error) = system::set_open_at_login(false)
    {
        eprintln!("{error}");
    }
    if let Some(name) = kept.as_deref().and_then(Path::file_name)
        && name != KEPT_KEY
    {
        alert(
            lang::t("OrbitBot entfernt", "OrbitBot removed"),
            &format!(
                "{} ~/.ssh/{}.",
                lang::t(
                    "Der SSH-Schlüssel liegt jetzt unter",
                    "The SSH key is now at"
                ),
                name.to_string_lossy()
            ),
        );
    }
    app.exit(0);
    Ok(())
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "remove-orbitbot" => {
            if let Err(message) = remove_orbitbot(app) {
                alert(
                    lang::t("Entfernen fehlgeschlagen", "Removing failed"),
                    &message,
                );
            }
        }
        "tray-open" => show_main(app),
        "tray-message" => {
            if let Some(main) = tray::current().main {
                open_chat(app, &main.id, true);
            }
        }
        "tray-approvals" => {
            if let Some(chat) = tray::current().approval_of {
                page_event(app, "orbit:open-chat", json!({"chat": chat}));
            }
        }
        orbi if orbi.starts_with(tray::ORBI) => open_chat(app, &orbi[tray::ORBI.len()..], false),
        "settings" => page_event(app, "orbit:open-settings", json!({"page":"general"})),
        "check-updates" => page_event(app, "orbit:check-updates", json!({})),
        "new-orbi" => page_event(app, "orbit:open-orbi-editor", json!({})),
        "new-group" => page_event(app, "orbit:open-group-editor", json!({})),
        "new-routine" => page_event(app, "orbit:new", json!({"kind":"routine"})),
        "new-skill" => page_event(app, "orbit:new", json!({"kind":"skill"})),
        "search" => page_event(app, "orbit:open-search", json!({})),
        "toggle-sidebar" => page_key(app, "b"),
        "screen-permission" | "input-permission" => {
            let kind = if id == "screen-permission" {
                "screen"
            } else {
                "input"
            };
            let granted = if kind == "screen" {
                native::request_screen_permission()
            } else {
                native::request_input_permission()
            };
            if !granted {
                match native::open_permission_settings(kind) {
                    Ok(()) => show_drag_helper(app, kind),
                    Err(error) => eprintln!("{error}"),
                }
            }
        }
        "change-server" => {
            // Only a running connection is asked about; without one nothing is cut off.
            let connections = &app.state::<AppState>().connections;
            if connections.port().is_some() {
                let here = connections.settings().ok().flatten().is_some_and(|saved| {
                    matches!(
                        saved.kind,
                        connection::Kind::Local | connection::Kind::Native
                    )
                });
                match confirmed(change_dialog(here)) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => return eprintln!("{error}"),
                }
            }
            if let Err(error) = show_setup(app) {
                eprintln!("{error}");
            }
        }
        _ => {}
    }
}

fn main() {
    // `SSH_ASKPASS` helper for the one password sign-in of "Server einrichten": print the
    // secret the setup passed in this process's environment and exit before any UI starts.
    if let Some(secret) = std::env::var_os(provision::ASKPASS_ENV) {
        use std::io::Write as _;
        let _ = std::io::stdout().write_all(secret.as_encoded_bytes());
        let _ = std::io::stdout().write_all(b"\n");
        return;
    }
    // The helper process of a downloaded speech model: no window, no lock, nothing of the app.
    if let Some(model) = std::env::var_os(speech_worker::MODEL_ENV) {
        speech_worker::serve(std::path::Path::new(&model));
        return;
    }
    // One app at a time: a second copy only brings the running one to the front.
    match connection::app_dir().and_then(|dir| system::claim_instance(&dir.join("instance.lock"))) {
        Ok(true) => {}
        Ok(false) => {
            system::show_running_app(APP_ID);
            return;
        }
        Err(error) => eprintln!("The single-instance lock is not available: {error}"),
    }
    bridge::load_paused();
    dictation::sweep(&std::env::temp_dir());
    let connections = connection::Manager::new();
    connections.protect_own_folder();
    let (bridge, bridge_error) = match bridge::Bridge::start() {
        Ok(bridge) => (Some(bridge), None),
        Err(error) => (None, Some(error)),
    };
    let port = connections.port_handle();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_drag::init())
        .manage(AppState {
            setup_work: Mutex::new(()),
            connections,
            prefs: Mutex::new(prefs::load()),
            files: files::Known::default(),
            updates: update::Updater::default(),
            bridge_error,
            _bridge: Mutex::new(bridge),
        })
        .invoke_handler(tauri::generate_handler![
            connection_status,
            connect,
            cancel_connect,
            forget_server_key,
            setup_server,
            update_server,
            app_status,
            permission_status,
            request_permission,
            open_permission_settings,
            set_open_at_login,
            set_background_work,
            app_update_status,
            app_update_check,
            app_update_auto,
            app_update_install,
            get_app_icon,
            set_app_icon,
            get_app_theme,
            set_app_theme,
            set_app_language,
            notify,
            change_server,
            file_open_with_apps,
            file_open_with,
            file_thumbnail,
            file_original,
            map_apps,
            mac_apps,
            mac_app_connect,
            dictation_state,
            dictation_install,
            dictation_remove,
            dictation_transcribe,
            dictation_model,
            mac_access_paused,
            set_mac_access_paused,
            drag_helper_done
        ])
        .setup(move |app| {
            let stored = app
                .state::<AppState>()
                .prefs
                .lock()
                .map(|prefs| prefs.language.clone())
                .unwrap_or_default();
            lang::set(lang::pick(&stored, &lang::system()));
            // The figure of the last time, so the menu bar does not start with another one.
            let figure = app
                .state::<AppState>()
                .prefs
                .lock()
                .map(|prefs| prefs.menu_figure.clone())
                .unwrap_or_default();
            tray::show(app.handle(), tray::offline(&figure))?;
            build_menu(app.handle())?;
            app.state::<AppState>().updates.look_back(APP_ID);
            let updates = app.handle().clone();
            update::watch(move || look_for_update(&updates, update::EVERY));
            watch_menu_bar(app.handle().clone());
            let clicks = app.handle().clone();
            // A bare binary has no notifications: nothing to watch there.
            let _ = system::watch_notification_clicks(move |chat| {
                let app = clicks.clone();
                let _ = clicks.run_on_main_thread(move || match chat {
                    Some(chat) => page_event(&app, "orbit:open-chat", json!({"chat": chat})),
                    None => show_main(&app),
                });
            });
            let events = app.handle().clone();
            app.state::<AppState>().connections.observe(move |phase| {
                let app = events.clone();
                let phase = phase.clone();
                let _ = events.run_on_main_thread(move || {
                    use tauri::Emitter as _;
                    if let Some(window) = app.get_webview_window("main")
                        && window.url().is_ok_and(|url| {
                            access::caller(&url, None) == Some(access::Caller::Local)
                        })
                    {
                        let _ = app.emit_to(
                            tauri::EventTarget::webview_window("main"),
                            "connection-state",
                            phase,
                        );
                    }
                });
            });
            // Bring the tunnel back after sleep or a network change. If its local port had
            // to change, the server UI moves to the new address.
            let handle = app.handle().clone();
            app.state::<AppState>().connections.watch(move |url| {
                let Some(window) = handle.get_webview_window("main") else {
                    return;
                };
                let on_server = window.url().is_ok_and(|now| now.scheme() == "http");
                if let (true, Ok(target)) = (on_server, url.parse()) {
                    let connections = &handle.state::<AppState>().connections;
                    prepare(window.as_ref(), connections, url);
                    let _ = window.navigate(target);
                }
            });
            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or("The window configuration is missing")?;
            let navigation_port = port.clone();
            let window_port = port.clone();
            let download_port = port.clone();
            let main = WebviewWindowBuilder::from_config(app.handle(), &config)?
                .initialization_script(NO_CONTEXT_MENU)
                // Tauri's own drop handler would swallow every file dropped on the chat (ADR 27);
                // without it the page gets the normal `drop` event with files and folders.
                .disable_drag_drop_handler()
                .on_navigation(move |url| {
                    let last = connection::current_port(&bridge::PORT);
                    match access::navigation(url, connection::current_port(&navigation_port), last)
                    {
                        access::Navigation::Allow => true,
                        access::Navigation::Browser => {
                            open_link(url);
                            false
                        }
                        access::Navigation::Deny => false,
                    }
                })
                .on_new_window(move |url, _features| {
                    let current: &AtomicU16 = &window_port;
                    let last = connection::current_port(&bridge::PORT);
                    if access::navigation(&url, connection::current_port(current), last)
                        != access::Navigation::Deny
                    {
                        open_link(&url);
                    }
                    NewWindowResponse::Deny
                })
                // The app fetches the file itself, like "Open with": the web view's own download
                // carries no quarantine mark and does not say where it ended. Without this handler a
                // click on "Download" does nothing at all.
                .on_download(move |webview, event| {
                    if let DownloadEvent::Requested { url, .. } = event
                        && let Some(id) =
                            files::download_id(&url, connection::current_port(&download_port))
                    {
                        let app = webview.app_handle().clone();
                        std::thread::spawn(move || download(&app, &id));
                    }
                    false
                })
                .build()?;
            let (handle, pdf_port) = (app.handle().clone(), port.clone());
            main.with_webview(move |view| {
                let watching = system::watch_pdf_saves(view.inner(), move |url| {
                    let id = url.parse().ok().and_then(|url| {
                        files::download_id(&url, connection::current_port(&pdf_port))
                    });
                    if let Some(id) = id {
                        let app = handle.clone();
                        std::thread::spawn(move || download(&app, &id));
                    }
                });
                if let Err(error) = watching {
                    eprintln!("{error}");
                }
            })?;
            let theme = app
                .state::<AppState>()
                .prefs
                .lock()
                .map(|prefs| prefs.theme())
                .unwrap_or(prefs::DEFAULT_THEME);
            paint_window(&main, theme);
            Ok(())
        })
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_window_event(|window, event| {
            // Every opening of the app looks for a newer version.
            if matches!(event, WindowEvent::Focused(true)) && window.label() == "main" {
                look_for_update(window.app_handle(), update::QUIET);
            }
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                let state = window.state::<AppState>();
                if state
                    .prefs
                    .lock()
                    .map(|p| p.background_work)
                    .unwrap_or(false)
                {
                    api.prevent_close();
                    let _ = window.hide();
                } else if let Some(helper) = window.get_webview_window("drag-helper") {
                    // The permission helper must not keep the app alive without a window.
                    let _ = helper.destroy();
                }
            }
        })
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished
                && !webview.label().starts_with(carry::LABEL)
            {
                let _ = webview.eval("document.documentElement.dataset.native='mac';");
                update::started(APP_ID);
                let port = webview.state::<AppState>().connections.port();
                if access::caller(payload.url(), port) == Some(access::Caller::Server) {
                    let webview = webview.clone();
                    std::thread::spawn(move || {
                        keep_pasted_key(&webview, &webview.state::<AppState>().connections);
                    });
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("Orbit could not start");
    app.run(|app, event| {
        // Stop what Orbis run on this Mac, close the SSH tunnel on quit, so no orphaned tunnel
        // keeps the local port busy, and end a server on this Mac or the VM.
        if let tauri::RunEvent::Exit = event {
            bridge::quit();
            app.state::<AppState>().connections.quit();
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            show_main(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn removing_takes_what_the_page_kept_and_nothing_else() {
        use crate::{APP_ID, remove_page_data};
        let library = std::env::temp_dir().join(format!("ob-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&library);
        remove_page_data(&library).unwrap();
        let (own, other) = (
            library.join("WebKit").join(APP_ID),
            library.join("WebKit/other"),
        );
        for folder in [&own, &other] {
            std::fs::create_dir_all(folder.join("WebsiteData")).unwrap();
        }
        remove_page_data(&library).unwrap();
        assert!(!own.exists() && other.exists());
        std::fs::remove_dir_all(&library).unwrap();
    }

    #[test]
    fn the_remove_dialog_speaks_the_apps_language() {
        // Only this test switches the language; it switches back.
        crate::lang::set("en");
        let english = super::remove_dialog();
        let change = [super::change_dialog(true), super::change_dialog(false)];
        crate::lang::set("de");
        assert!(change[0][1].contains("stay on this Mac"));
        assert!(change[1][1].contains("stay on the server"));
        assert_eq!(super::change_dialog(true)[0], "Server wechseln?");
        assert_eq!(english[0], "Remove OrbitBot?");
        assert_eq!(english[3], "Remove permanently");
        assert_eq!(super::remove_dialog()[0], "OrbitBot entfernen?");
    }

    use super::{clip, keep_key, resume};
    use std::sync::Mutex;

    #[test]
    fn mac_access_comes_back_only_after_a_yes_and_a_saved_switch() {
        let pauses = Mutex::new(0);
        let lifted = std::cell::Cell::new(0);
        let lift = || {
            lifted.set(lifted.get() + 1);
            Ok(())
        };
        assert_eq!(resume(&pauses, || Ok(false), lift), Ok(false));
        assert!(resume(&pauses, || Err("no dialog".into()), lift).is_err());
        // Paused again while the question was open: the older "yes" does not count.
        let again = || {
            *pauses.lock().unwrap() += 1;
            Ok(true)
        };
        assert_eq!(resume(&pauses, again, lift), Ok(false));
        assert_eq!(lifted.get(), 0);
        assert!(resume(&pauses, || Ok(true), || Err("disk full".into())).is_err());
        // While the pause is lifted, no new pause can slip in between check and lift.
        let held = || {
            assert!(pauses.try_lock().is_err());
            Ok(())
        };
        assert_eq!(resume(&pauses, || Ok(true), held), Ok(true));
        assert_eq!(resume(&pauses, || Ok(true), lift), Ok(true));
        assert_eq!(lifted.get(), 1);
    }

    /// A second "OrbitBot entfernen" meets the key of the first one: the newer key must survive
    /// too, it may be the only way into that server.
    #[test]
    fn a_kept_key_never_replaces_and_never_loses_one() {
        let dir = std::env::temp_dir().join(format!("orbitbot-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ssh = dir.join("ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("orbitbot_ed25519"), "A").unwrap();
        std::fs::write(ssh.join("orbitbot_ed25519.pub"), "A.pub").unwrap();
        let key = dir.join("id_ed25519");
        std::fs::write(&key, "B").unwrap();
        std::fs::write(dir.join("id_ed25519.pub"), "B.pub").unwrap();

        let kept = keep_key(&key, &ssh).unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "B");
        assert_eq!(kept, ssh.join("orbitbot_ed25519_2"));
        assert_eq!(
            std::fs::read_to_string(ssh.join("orbitbot_ed25519_2.pub")).unwrap(),
            "B.pub"
        );
        for (file, content) in [("orbitbot_ed25519", "A"), ("orbitbot_ed25519.pub", "A.pub")] {
            assert_eq!(std::fs::read_to_string(ssh.join(file)).unwrap(), content);
        }
        assert_eq!(
            keep_key(&key, &ssh).unwrap(),
            kept,
            "the same key is reused"
        );

        // A lone public key is somebody's file as well.
        std::fs::write(&key, "C").unwrap();
        std::fs::write(ssh.join("orbitbot_ed25519_3.pub"), "other").unwrap();
        assert_eq!(
            keep_key(&key, &ssh).unwrap(),
            ssh.join("orbitbot_ed25519_4")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Without these keys macOS refuses the access of a `mac run` child without ever asking.
    #[test]
    fn macos_may_ask_for_what_mac_commands_touch() {
        let info = include_str!("../Info.plist");
        for key in [
            "NSMicrophoneUsageDescription",
            "NSAppleEventsUsageDescription",
            "NSCalendarsUsageDescription",
            "NSCalendarsFullAccessUsageDescription",
            "NSRemindersUsageDescription",
            "NSRemindersFullAccessUsageDescription",
            "NSContactsUsageDescription",
            "NSDownloadsFolderUsageDescription",
            "NSSpeechRecognitionUsageDescription",
        ] {
            assert!(info.contains(&format!("<key>{key}</key>")), "{key}");
            let german = include_str!("../de.lproj/InfoPlist.strings");
            assert!(german.contains(&format!("{key} = \"")), "{key}");
        }
        assert!(
            include_str!("../Entitlements.plist")
                .contains("<key>com.apple.security.automation.apple-events</key>")
        );
    }

    #[test]
    fn notification_text_is_trimmed_and_bounded() {
        assert_eq!(clip("  Hallo  ", 10), "Hallo");
        assert_eq!(clip("abcdefghijk", 5), "abcd…");
        assert_eq!(clip("äöüßé", 5), "äöüßé");
    }

    /// The loading screen draws its Orbi with a copy of the server UI's engine.
    #[test]
    fn orbi_engine_copy_matches_the_server() {
        assert!(
            include_bytes!("../ui/orbicore.js")
                == include_bytes!("../../../crates/server/assets/orbicore.js"),
            "copy crates/server/assets/orbicore.js to apps/macos/ui/orbicore.js"
        );
    }
}
