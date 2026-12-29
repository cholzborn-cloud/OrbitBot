//! GUI control through the bundled Cua Driver (MIT, ADR 9), like Cloudroom: one
//! `cua-driver serve --embedded` daemon as a child of the app, so it carries OrbitBot's
//! privacy permissions, and one `cua-driver call` per tool call. The daemon stops after
//! two idle minutes and with the app. No telemetry, no update checks.

use serde_json::{Value, json};
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

const IDLE_STOP: Duration = Duration::from_secs(120);
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: usize = 32 * 1024 * 1024;
const BUNDLE_ID: &str = "dev.orbitbot.Orbit";

struct Daemon {
    child: Child,
    /// The driver exits when this closes (`CUA_DRIVER_PARENT_LIVENESS_STDIN`).
    _stdin: Option<ChildStdin>,
    socket: PathBuf,
    last_used: Instant,
}

static DAEMON: Mutex<Option<Daemon>> = Mutex::new(None);

/// `{tool, args}` runs a tool; `{describe: TOOL|null}` returns its schema or the tool list.
/// `gone`: nobody waits for the answer any more, so the call ends like at a pause.
pub fn request(request: &Value, gone: &dyn Fn() -> bool) -> Result<Value, String> {
    let ended = || paused() || gone();
    if let Some(describe) = request.get("describe") {
        let mut command = Command::new(binary()?);
        match describe.as_str().filter(|tool| !tool.trim().is_empty()) {
            Some(tool) => command.args(["describe", tool]),
            None => command.arg("list-tools"),
        };
        let output = run(&mut command, &ended)?;
        return Ok(json!({ "text": output }));
    }
    let tool = request["tool"]
        .as_str()
        .filter(|tool| valid_tool(tool))
        .ok_or("tool is required")?;
    let args = match &request["args"] {
        Value::Null => json!({}),
        Value::Object(_) => request["args"].clone(),
        _ => return Err("args must be a JSON object".into()),
    };
    if aimed_at_self(&args, std::process::id(), &crate::native::own_windows()) {
        return Err(OWN_WINDOW.into());
    }
    match on_the_screen(tool, &args) {
        Some(Screen::Pointer) if crate::native::shows_own_window() => {
            return Err(WHOLE_SCREEN.into());
        }
        Some(Screen::Keys) if crate::native::hits_own_window(None) => {
            return Err(OWN_WINDOW.into());
        }
        _ => {}
    }
    let socket = socket()?;
    // Starting the driver can take seconds: do not act for someone who left meanwhile.
    if ended() {
        return Err(crate::bridge::PAUSED_TEXT.into());
    }
    let mut command = Command::new(binary()?);
    command
        .args(["call", "--socket"])
        .arg(&socket)
        .arg(tool)
        .arg(args.to_string());
    let output = run(&mut command, &ended);
    let looks = tool.starts_with("get_") || tool.starts_with("list_");
    if output.is_err() && !looks && gone() {
        // Only the client of the driver ended; the driver itself would go on typing.
        stop();
    }
    touch();
    let output = output?;
    serde_json::from_str(&output).or_else(|_| Ok(json!({ "text": output })))
}

fn paused() -> bool {
    crate::bridge::PAUSED.load(std::sync::atomic::Ordering::SeqCst)
}

/// OrbitBot's own window holds the user's approvals: no Orbi operates it (ADR 35).
pub const OWN_WINDOW: &str = "OrbitBot selbst bedient nur der Nutzer: Freigaben, Chats und Einstellungen gehören ihm. Was du in der App tun darfst, geht mit `botctl app`.";

/// The same for the mouse on the whole screen while OrbitBot's window is on it.
const WHOLE_SCREEN: &str = "OrbitBot selbst bedient nur der Nutzer, und sein Fenster ist gerade auf dem Bildschirm. Darum geht dort keine Mausaktion ohne Fenster: kein Klicken, Ziehen, Scrollen oder Bewegen des Zeigers. Nenne das Fenster, das du meinst, mit `pid` und `window_id` (aus `list_windows`; bei `move_cursor` in `target`) und nimm die Koordinaten aus `get_window_state`.";

/// Whether a tool call names this app: its process, one of its windows, its bundle id or name, on
/// any level (`run_steps` holds whole calls). In a longer text (`run_script`) the bundle id, the
/// quoted name or the process number count.
fn aimed_at_self(args: &Value, pid: u32, windows: &[u32]) -> bool {
    let is_pid = |text: &str| text.trim().parse() == Ok(pid);
    match args {
        Value::Object(map) => map.iter().any(|(key, value)| {
            let number = value.as_u64().and_then(|number| u32::try_from(number).ok());
            match key.as_str() {
                "pid" if number == Some(pid) || value.as_str().is_some_and(is_pid) => true,
                "window_id" if number.is_some_and(|id| windows.contains(&id)) => true,
                _ => aimed_at_self(value, pid, windows),
            }
        }),
        Value::Array(list) => list.iter().any(|value| aimed_at_self(value, pid, windows)),
        Value::String(text) => {
            let lower = text.to_lowercase();
            let code = lower.contains("pid") && lower.contains(':');
            lower.contains(&BUNDLE_ID.to_lowercase())
                || matches!(lower.trim(), "orbitbot" | "orbitbot.app")
                || ["\"orbitbot\"", "'orbitbot'", "`orbitbot`", "/orbitbot.app"]
                    .iter()
                    .any(|name| lower.contains(name))
                || code && lower.split(|c: char| !c.is_ascii_digit()).any(is_pid)
        }
        _ => false,
    }
}

/// What a call does that names no window and so acts on the whole screen.
#[derive(Debug, PartialEq)]
enum Screen {
    /// Moves or presses the pointer somewhere.
    Pointer,
    /// Types into whatever is in front.
    Keys,
}

/// How a call acts on the whole screen; `None` when it names a process, a window or an element, or
/// does neither. The desktop as the target (`target.kind` or `scope`) is the whole screen, whatever
/// else the call names. The place of the pointer is not looked at: it counts in pixels of the
/// driver's own picture, which depend on the display and on the size asked for.
/// The `browser_*` tools name a tab, and their coordinates and text stay in its page. `move_cursor`
/// without the desktop only paints a pointer.
fn on_the_screen(tool: &str, args: &Value) -> Option<Screen> {
    let names = |value: &Value| {
        ["pid", "window_id", "element_token"]
            .iter()
            .any(|key| !value[*key].is_null())
    };
    let desktop = aims_at_desktop(args);
    let tab = tool.starts_with("browser_")
        && ["target_id", "tab_id"]
            .iter()
            .all(|key| args[*key].as_str().is_some_and(|id| !id.is_empty()));
    let elsewhere = names(args) || names(&args["target"]) || tab || tool == "move_cursor";
    if !desktop && elsewhere {
        return None;
    }
    let pointer = ["x", "y", "from_x", "from_y", "to_x", "to_y"]
        .iter()
        .any(|key| !args[*key].is_null());
    let keys = ["key", "keys", "text"]
        .iter()
        .any(|key| !args[*key].is_null());
    match (pointer, keys) {
        (false, true) => Some(Screen::Keys),
        (true, _) => Some(Screen::Pointer),
        // Also the desktop in a step of `run_steps`, whatever the step does.
        (false, false) => desktop.then_some(Screen::Pointer),
    }
}

/// Whether the desktop is the target, on any level (`run_steps` holds whole calls).
fn aims_at_desktop(args: &Value) -> bool {
    match args {
        Value::Object(map) => map.iter().any(|(key, value)| match key.as_str() {
            "scope" if value == "desktop" => true,
            "target" if value["kind"] == "desktop" => true,
            _ => aims_at_desktop(value),
        }),
        Value::Array(list) => list.iter().any(aims_at_desktop),
        _ => false,
    }
}

fn valid_tool(tool: &str) -> bool {
    !tool.is_empty()
        && tool.len() <= 64
        && tool
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The bundled driver, or `ORBITBOT_CUA_DRIVER` (tests).
fn binary() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("ORBITBOT_CUA_DRIVER") {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let path = exe
        .parent()
        .and_then(|dir| dir.parent())
        .map(|contents| contents.join("Resources/resources/cua-driver"))
        .ok_or("The app bundle is incomplete")?;
    if path.is_file() {
        Ok(path)
    } else {
        Err(crate::host::or_moved(
            "Cua Driver is missing from OrbitBot.app; rebuild the app",
        ))
    }
}

fn home() -> Result<PathBuf, String> {
    let home = crate::connection::app_dir()?.join("cua-driver");
    std::fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    Ok(home)
}

fn env(command: &mut Command) -> Result<&mut Command, String> {
    Ok(command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", home()?)
        .env("TMPDIR", std::env::temp_dir())
        .env("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false")
        .env("CUA_DRIVER_RS_UPDATE_CHECK", "false")
        .env("DO_NOT_TRACK", "1"))
}

/// Keeps the first `limit` bytes. The rest is still read and thrown away, so the driver
/// never blocks on a full pipe; the flag says that something was cut off.
fn read_capped(reader: &mut impl std::io::Read, limit: usize) -> (Vec<u8>, bool) {
    let mut data = Vec::new();
    let _ = reader.take(limit as u64).read_to_end(&mut data);
    let rest = std::io::copy(reader, &mut std::io::sink()).unwrap_or(0);
    (data, rest > 0)
}

fn run(command: &mut Command, paused: &dyn Fn() -> bool) -> Result<String, String> {
    let mut child = env(command)?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Cua Driver could not start: {error}"))?;
    let mut stdout = child.stdout.take().ok_or("stdout is missing")?;
    let mut stderr = child.stderr.take().ok_or("stderr is missing")?;
    let out = thread::spawn(move || read_capped(&mut stdout, MAX_OUTPUT));
    let err = thread::spawn(move || read_capped(&mut stderr, 64 * 1024));
    let deadline = Instant::now() + CALL_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if paused() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(crate::bridge::PAUSED_TEXT.into());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cua Driver did not answer within 2 minutes".into());
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, too_large) = out.join().unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&err.join().unwrap_or_default().0).into_owned();
    if too_large {
        return Err("Cua Driver output is larger than 32 MB".into());
    }
    if status.success() {
        Ok(stdout)
    } else {
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        Err(format!("Cua Driver ({status}): {detail}"))
    }
}

fn reachable(socket: &PathBuf) -> bool {
    UnixStream::connect(socket).is_ok()
}

/// The running daemon's socket; starts the daemon on first use.
/// `ORBITBOT_CUA_SOCKET` names an already running driver (tests).
fn socket() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("ORBITBOT_CUA_SOCKET") {
        return Ok(PathBuf::from(path));
    }
    let mut daemon = DAEMON.lock().map_err(|_| "Cua Driver is busy")?;
    if let Some(running) = daemon.as_mut() {
        if running.child.try_wait().ok().flatten().is_none() && reachable(&running.socket) {
            running.last_used = Instant::now();
            return Ok(running.socket.clone());
        }
        let _ = running.child.kill();
        let _ = running.child.wait();
        *daemon = None;
    }
    let dir = crate::connection::app_dir()?;
    let socket = dir.join("cua.sock");
    let _ = std::fs::remove_file(&socket);
    let log = crate::folder::fresh(&dir.join("cua-driver.log")).map_err(|e| e.to_string())?;
    let mut child = env(&mut Command::new(binary()?))?
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .args(["--embedded", "--host-bundle-id", BUNDLE_ID])
        .env("CUA_DRIVER_PARENT_LIVENESS_STDIN", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|error| format!("Cua Driver could not start: {error}"))?;
    let stdin = child.stdin.take();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !reachable(&socket) {
        if child.try_wait().ok().flatten().is_some() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let tail = std::fs::read_to_string(dir.join("cua-driver.log")).unwrap_or_default();
            let tail: String = tail
                .chars()
                .rev()
                .take(1000)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            return Err(format!("Cua Driver did not start. {}", tail.trim()));
        }
        thread::sleep(Duration::from_millis(100));
    }
    *daemon = Some(Daemon {
        child,
        _stdin: stdin,
        socket: socket.clone(),
        last_used: Instant::now(),
    });
    watch_idle();
    Ok(socket)
}

fn touch() {
    if let Ok(mut daemon) = DAEMON.lock()
        && let Some(daemon) = daemon.as_mut()
    {
        daemon.last_used = Instant::now();
    }
}

fn watch_idle() {
    thread::spawn(|| {
        loop {
            thread::sleep(Duration::from_secs(30));
            let Ok(mut daemon) = DAEMON.lock() else {
                return;
            };
            match daemon.as_ref() {
                None => return,
                Some(running) if running.last_used.elapsed() >= IDLE_STOP => {
                    stop_locked(&mut daemon);
                    return;
                }
                Some(_) => {}
            }
        }
    });
}

fn stop_locked(daemon: &mut Option<Daemon>) {
    if let Some(mut running) = daemon.take() {
        drop(running._stdin.take());
        let deadline = Instant::now() + Duration::from_secs(3);
        while running.child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = running.child.kill();
        let _ = running.child.wait();
        let _ = std::fs::remove_file(&running.socket);
    }
}

/// Stops the daemon (app quit).
pub fn stop() {
    if let Ok(mut daemon) = DAEMON.lock() {
        stop_locked(&mut daemon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn output_over_the_cap_is_drained_and_flagged() {
        let (data, cut) = read_capped(&mut std::io::Cursor::new(vec![7u8; 10]), 4);
        assert_eq!((data.len(), cut), (4, true));
        let (data, cut) = read_capped(&mut std::io::Cursor::new(vec![7u8; 4]), 4);
        assert_eq!((data.len(), cut), (4, false));
    }

    #[test]
    fn tool_names_are_plain_words() {
        assert!(valid_tool("list_apps"));
        assert!(!valid_tool(""));
        assert!(!valid_tool("--socket"));
        assert!(!valid_tool("a b"));
    }

    #[test]
    fn pausing_ends_a_running_driver_call() {
        let started = Instant::now();
        let result = run(Command::new("/bin/sleep").arg("30"), &|| {
            started.elapsed() >= Duration::from_millis(300)
        });
        assert!(result.is_err_and(|e| e.contains("pausiert")));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_apps_own_window_is_not_operated() {
        let own = |args: Value| aimed_at_self(&args, 4321, &[77]);
        for args in [
            json!({"pid": 4321, "element_token": "s1:3"}),
            json!({"pid": "4321"}),
            json!({"window_id": 77, "x": 10, "y": 10}),
            json!({"bundle_id": "dev.orbitbot.orbit"}),
            json!({"name": "OrbitBot"}),
            json!({"steps": [{"tool": "click", "args": {"pid": 4321}}]}),
            json!({"script": "await click({pid: 4321, x: 1, y: 2})"}),
            json!({"script": "const a = apps.find(a => a.name === 'OrbitBot')"}),
        ] {
            assert!(own(args.clone()), "{args}");
        }
        for args in [
            json!({"pid": 99, "window_id": 5}),
            json!({"text": "Schreib mir zu OrbitBot"}),
            json!({"text": "Bestellung 4321"}),
            json!({"bundle_id": "com.apple.Safari", "urls": ["https://example.com"]}),
            json!({}),
        ] {
            assert!(!own(args.clone()), "{args}");
        }
    }

    #[test]
    fn the_whole_screen_is_a_target_of_its_own() {
        let desktop = json!({"kind": "desktop", "display_id": "primary"});
        for args in [
            json!({"x": 1, "y": 2}),
            json!({"target": desktop, "x": 2200, "y": 1400}),
            json!({"scope": "desktop", "x": 2200, "y": 1400}),
            json!({"scope": "desktop", "pid": 99, "window_id": 5, "x": 1, "y": 2}),
            json!({"scope": "desktop", "from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4}),
            json!({"target": desktop, "from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4}),
            json!({"target": desktop, "x": 1, "y": 2, "text": "a"}),
            json!({"pid": 99, "steps": [{"tool": "click", "args": {"target": desktop, "x": 1, "y": 2}}]}),
            json!({"steps": [{"press_key": {"scope": "desktop", "key": "return"}}]}),
        ] {
            assert_eq!(
                on_the_screen("click", &args),
                Some(Screen::Pointer),
                "{args}"
            );
        }
        for args in [
            json!({"key": "return"}),
            json!({"target": desktop, "key": "return"}),
            json!({"scope": "desktop", "keys": ["cmd", "return"]}),
            json!({"target": desktop, "text": "ja"}),
        ] {
            assert_eq!(on_the_screen("hotkey", &args), Some(Screen::Keys), "{args}");
        }
        for args in [
            json!({"pid": 9, "key": "return"}),
            json!({"target": {"kind": "window", "pid": 99, "window_id": 5}, "x": 1, "y": 2}),
            json!({"element_token": "s0000002a:11"}),
            json!({"pid": 9, "window_id": 5, "from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4}),
            json!({"pid": 9, "window_id": 5, "text": "scope desktop"}),
            json!({"max_image_dimension": 1000}),
            json!({}),
        ] {
            assert_eq!(on_the_screen("click", &args), None, "{args}");
        }
    }

    #[test]
    fn a_browser_tab_and_the_painted_pointer_are_not_the_screen() {
        for (tool, args) in [
            (
                "browser_click",
                json!({"target_id": "b1", "tab_id": "t1", "x": 5, "y": 5}),
            ),
            (
                "browser_pointer",
                json!({"target_id": "b1", "tab_id": "t1", "action": "drag", "x": 1, "y": 2, "to_x": 3, "to_y": 4}),
            ),
            (
                "browser_type",
                json!({"target_id": "b1", "tab_id": "t1", "ref": "p1:2", "text": "a"}),
            ),
            ("move_cursor", json!({"x": 5, "y": 5})),
            ("move_cursor", json!({"scope": "window", "x": 5, "y": 5})),
            ("scroll", json!({"pid": 9, "direction": "down"})),
        ] {
            assert_eq!(on_the_screen(tool, &args), None, "{tool} {args}");
        }
        let desktop = json!({"kind": "desktop", "display_id": "primary"});
        for (tool, args) in [
            // The ids of a tab count only for the tools that have a tab, and only both of them.
            (
                "click",
                json!({"target_id": "b1", "tab_id": "t1", "x": 5, "y": 5}),
            ),
            ("browser_click", json!({"tab_id": "t1", "x": 5, "y": 5})),
            (
                "browser_click",
                json!({"target_id": "b1", "tab_id": "", "x": 5, "y": 5}),
            ),
            (
                "browser_click",
                json!({"target_id": "b1", "tab_id": "t1", "scope": "desktop", "x": 5, "y": 5}),
            ),
            // The real pointer.
            ("move_cursor", json!({"scope": "desktop", "x": 5, "y": 5})),
            ("move_cursor", json!({"target": desktop, "x": 5, "y": 5})),
            ("scroll", json!({"scope": "desktop", "direction": "down"})),
            ("scroll", json!({"direction": "down", "x": 5, "y": 5})),
        ] {
            assert_eq!(
                on_the_screen(tool, &args),
                Some(Screen::Pointer),
                "{tool} {args}"
            );
        }
        // Naming OrbitBot itself stays refused, also in a call for a tab.
        let own = json!({"target_id": "b1", "tab_id": "t1", "pid": 4321, "x": 5, "y": 5});
        assert!(aimed_at_self(&own, 4321, &[]));
    }

    /// One test, because it sets process-wide variables.
    #[test]
    fn ui_passes_a_list_apps_call_to_the_driver() {
        let dir = std::env::temp_dir().join(format!("orbitbot-cua-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("cua-driver");
        std::fs::write(
            &fake,
            "#!/bin/sh\nif [ \"$1\" = list-tools ]; then echo 'list_apps: List apps'; exit 0; fi\n\
             printf '{\"argv\":\"%s %s %s %s %s\",\"telemetry\":\"%s\"}' \"$1\" \"$2\" \"$3\" \"$4\" \"$5\" \"$CUA_DRIVER_RS_TELEMETRY_ENABLED\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: only this test reads these variables.
        unsafe {
            std::env::set_var("ORBITBOT_CUA_DRIVER", &fake);
            std::env::set_var("ORBITBOT_CUA_SOCKET", "/tmp/fake-cua.sock");
        }
        let result = request(&json!({"tool":"list_apps","args":{}}), &|| false).unwrap();
        assert_eq!(
            result["argv"],
            "call --socket /tmp/fake-cua.sock list_apps {}"
        );
        assert_eq!(result["telemetry"], "false");
        let tools = request(&json!({"describe":null}), &|| false).unwrap();
        assert_eq!(tools["text"], "list_apps: List apps\n");
        assert!(request(&json!({"tool":"--help"}), &|| false).is_err());
        assert!(request(&json!({"tool":"click","args":[1]}), &|| false).is_err());
        // Stop in the chat: the server hangs up, and the call does not go on.
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\ntouch {0}/started; sleep 3; touch {0}/late\n",
                dir.display()
            ),
        )
        .unwrap();
        let begin = Instant::now();
        let started = dir.join("started");
        let gone = || started.exists();
        assert!(request(&json!({"tool":"list_apps"}), &gone).is_err());
        assert!(begin.elapsed() < Duration::from_secs(2));
        // Gone before the driver was ready: nothing starts.
        std::fs::remove_file(&started).unwrap();
        assert!(request(&json!({"tool":"list_apps"}), &|| true).is_err());
        assert!(!started.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
