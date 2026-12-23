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
pub fn request(request: &Value) -> Result<Value, String> {
    if let Some(describe) = request.get("describe") {
        let mut command = Command::new(binary()?);
        match describe.as_str().filter(|tool| !tool.trim().is_empty()) {
            Some(tool) => command.args(["describe", tool]),
            None => command.arg("list-tools"),
        };
        let output = run(&mut command, &paused)?;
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
    if aimed_at_self(&args, std::process::id(), &crate::native::own_windows())
        || on_the_screen(&args).is_some_and(crate::native::hits_own_window)
    {
        return Err(OWN_WINDOW.into());
    }
    let socket = socket()?;
    let mut command = Command::new(binary()?);
    command
        .args(["call", "--socket"])
        .arg(&socket)
        .arg(tool)
        .arg(args.to_string());
    let output = run(&mut command, &paused);
    touch();
    let output = output?;
    serde_json::from_str(&output).or_else(|_| Ok(json!({ "text": output })))
}

fn paused() -> bool {
    crate::bridge::PAUSED.load(std::sync::atomic::Ordering::SeqCst)
}

/// OrbitBot's own window holds the user's approvals: no Orbi operates it (ADR 35).
pub const OWN_WINDOW: &str = "OrbitBot selbst bedient nur der Nutzer: Freigaben, Chats und Einstellungen gehören ihm. Was du in der App tun darfst, geht mit `botctl app`.";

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

/// Where a call without a target acts: at a point of the screen (`Some(Some(point))`), or
/// wherever the keys go (`Some(None)`). `None` when it names a process, a window or an element.
fn on_the_screen(args: &Value) -> Option<Option<(f64, f64)>> {
    let named = ["pid", "window_id", "element_token", "target"]
        .iter()
        .any(|key| !args[*key].is_null());
    if named {
        return None;
    }
    match (args["x"].as_f64(), args["y"].as_f64()) {
        (Some(x), Some(y)) => Some(Some((x, y))),
        _ => (args["key"].is_string() || args["keys"].is_array() || args["text"].is_string())
            .then_some(None),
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
    let log = std::fs::File::create(dir.join("cua-driver.log")).map_err(|e| e.to_string())?;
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
        assert_eq!(
            on_the_screen(&json!({"x": 1, "y": 2})),
            Some(Some((1.0, 2.0)))
        );
        assert_eq!(on_the_screen(&json!({"key": "return"})), Some(None));
        assert_eq!(on_the_screen(&json!({"pid": 9, "key": "return"})), None);
        assert_eq!(on_the_screen(&json!({})), None);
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
        let result = request(&json!({"tool":"list_apps","args":{}})).unwrap();
        assert_eq!(
            result["argv"],
            "call --socket /tmp/fake-cua.sock list_apps {}"
        );
        assert_eq!(result["telemetry"], "false");
        let tools = request(&json!({"describe":null})).unwrap();
        assert_eq!(tools["text"], "list_apps: List apps\n");
        assert!(request(&json!({"tool":"--help"})).is_err());
        assert!(request(&json!({"tool":"click","args":[1]})).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
