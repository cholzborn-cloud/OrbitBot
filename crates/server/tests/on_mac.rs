//! `COMPUTER=mac` (ADR 38) against the real `orbitbotd`, started the way the Mac app starts it: an empty
//! environment, and an input that ends with the app. Orbis run in the real sandbox, with a shell script
//! in the place of Claude Code.
#![cfg(target_os = "macos")]

mod common;

use common::Server;
use serde_json::json;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A server as the app starts it.
struct AppServer {
    child: Child,
    root: PathBuf,
}

fn folder() -> PathBuf {
    let root = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "obm-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    for dir in ["data", "programs/bin", "share/prompts", "mac"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    // Where the server keeps its own programs. With one missing it would load the real ones.
    for name in ["claude", "codex"] {
        program(&root, name, "#!/bin/sh\nexit 1\n");
    }
    fs::create_dir_all(short(&root)).unwrap();
    fs::write(root.join("share/prompts/CORE.md"), "Test prompt.\n").unwrap();
    fs::write(root.join("data/login.key"), common::LOGIN_KEY).unwrap();
    root
}

fn program(root: &Path, name: &str, script: &str) {
    let dir = root.join("programs").join(name).join("1.0.0");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), script).unwrap();
    fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    let link = root.join("programs/bin").join(name);
    let _ = fs::remove_file(&link);
    symlink(format!("../{name}/1.0.0/{name}"), link).unwrap();
}

/// The folder for temporary files of the server in `root`, next to it and with four characters: the
/// sandbox starts nothing when the folder of an Orbi in it has more than 80 (`seatbelt.rs`), and the
/// one of macOS has 56 already.
fn short(root: &Path) -> PathBuf {
    let numbers = root.file_name().unwrap().to_str().unwrap();
    let mut numbers = numbers
        .split('-')
        .skip(1)
        .map(|n| n.parse::<u32>().unwrap());
    let mut left = numbers.next().unwrap() * 16 + numbers.next().unwrap();
    let mut name = String::new();
    for _ in 0..4 {
        name.extend(char::from_digit(left % 36, 36));
        left /= 36;
    }
    root.with_file_name(name)
}

fn remove(root: &Path) {
    let _ = fs::remove_dir_all(short(root));
    let _ = fs::remove_dir_all(root);
}

fn command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_orbitbotd"));
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("COMPUTER", "mac")
        .env("ORBITBOT_MAC_LOOK", "0")
        .env("HOST", "127.0.0.1")
        .env("PORT", "0")
        .env("DATA_DIR", root.join("data"))
        .env("PROMPTS_DIR", root.join("share/prompts"))
        .env("ORBITBOT_PROGRAMS_DIR", root.join("programs"))
        .env("ORBITBOT_TMP_ROOT", short(root))
        .env("MAC_SOCKET_DIR", root.join("mac"))
        .env("TZ", "Europe/Berlin")
        .env("LANG", "de_DE.UTF-8")
        .env("ORBITBOT_EXIT_WITH_STDIN", "1")
        .env("BROWSER", "off") // else a Mac with Google Chrome loads the driver from npm
        .current_dir(root.join("data"))
        .stdin(Stdio::piped())
        .stderr(Stdio::from(fs::File::create(root.join("log")).unwrap()))
        .stdout(Stdio::from(fs::File::create(root.join("out")).unwrap()));
    command
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl AppServer {
    fn start(root: PathBuf) -> Self {
        let command = command(&root);
        Self::run(root, command)
    }

    fn run(root: PathBuf, mut command: Command) -> Self {
        common::no_check_ins(&root.join("data"));
        let child = command.spawn().unwrap();
        let mut server = Self { child, root };
        server.port();
        server
    }

    fn port(&mut self) -> u16 {
        let root = self.root.clone();
        until("the server starts", || {
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!(
                    "ended with {status}: {}",
                    fs::read_to_string(root.join("log")).unwrap()
                );
            }
            let out = fs::read_to_string(root.join("out")).unwrap();
            let line = out.lines().find(|line| line.starts_with("OrbitBot at "))?;
            line.rsplit(':').next()?.parse().ok()
        })
    }

    fn request(&mut self, method: &str, path: &str, body: &str) -> String {
        let port = self.port();
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let login = format!("Cookie: orbitbot_login={}\r\n", common::LOGIN_KEY);
        send(&mut stream, method, path, &login, body)
    }

    fn socket(&self, method: &str, path: &str, headers: &str) -> String {
        let mut stream = UnixStream::connect(self.root.join("data/api/orbitbot.sock")).unwrap();
        send(&mut stream, method, path, headers, "{}")
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            for file in ["out", "log"] {
                eprintln!(
                    "{file}: {}",
                    fs::read_to_string(self.root.join(file)).unwrap_or_default()
                );
            }
        }
        remove(&self.root);
    }
}

fn send(
    stream: &mut (impl Read + Write),
    method: &str,
    path: &str,
    more: &str,
    body: &str,
) -> String {
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{more}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

#[test]
fn the_server_ends_with_the_app_that_started_it() {
    let mut server = AppServer::start(folder());
    assert!(server.child.try_wait().unwrap().is_none());
    // The app quits, crashes or is killed: the other end of the input is gone.
    drop(server.child.stdin.take());
    let status = until("the server ends", || server.child.try_wait().unwrap());
    assert_eq!(status.code(), Some(0));
    let log = fs::read_to_string(server.root.join("log")).unwrap()
        + &fs::read_to_string(server.root.join("out")).unwrap();
    assert!(log.contains("started this server is gone"), "{log}");
}

#[test]
fn a_server_without_the_switch_runs_on_when_its_input_ends() {
    // Every other test server has no input at all, like a service on a server.
    let server = Server::start_with(&[]);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(server.get("/api/state").status, 200);
}

#[test]
fn a_secret_in_the_environment_keeps_the_server_from_starting() {
    for name in ["AUTH_PASSWORD", "ORBITBOT_VAULT_KEY"] {
        let root = folder();
        let mut child = command(&root).env(name, "test-only-value").spawn().unwrap();
        let status = until("the server refuses", || child.try_wait().unwrap());
        assert!(!status.success());
        let log = fs::read_to_string(root.join("log")).unwrap()
            + &fs::read_to_string(root.join("out")).unwrap();
        assert!(log.contains(name), "{log}");
        assert!(!log.contains("test-only-value"), "{log}");
        assert!(!root.join("data/orbitbot.sqlite").exists());
        remove(&root);
    }
}

#[test]
fn what_a_mac_does_not_have_is_refused_by_the_server() {
    let mut server = AppServer::start(folder());
    let state = server.request("GET", "/api/state", "");
    assert!(state.contains("\"computer\":\"mac\""), "{state}");
    assert!(state.contains("\"pay\":\"self\""), "{state}");
    let bots = server.request("GET", "/api/bots", "");
    let bots: serde_json::Value =
        serde_json::from_str(&bots[bots.find("\r\n\r\n").unwrap()..]).unwrap();
    let bot = bots[0]["id"].as_str().unwrap().to_string();
    let card =
        json!({"name": "K", "kind": "payment_card", "values": {"number": "4242424242424242"}});
    let plugin = json!({"name": "x", "kind": "command", "command": "/usr/bin/true"});
    for (method, path, body, code) in [
        (
            "POST",
            "/api/mcp".to_string(),
            plugin.to_string(),
            "mac_no_command_servers",
        ),
        (
            "POST",
            "/api/secrets".into(),
            card.to_string(),
            "mac_pay_yourself",
        ),
        (
            "POST",
            "/api/transcribe".into(),
            "x".into(),
            "mac_no_speech",
        ),
        (
            "GET",
            format!("/api/bots/{bot}/screen"),
            String::new(),
            "mac_no_screen",
        ),
        (
            "POST",
            format!("/api/bots/{bot}/takeover"),
            "{}".into(),
            "mac_no_screen",
        ),
        (
            "POST",
            "/api/routines/r/grant".into(),
            "{}".into(),
            "mac_no_grants",
        ),
    ] {
        let answer = server.request(method, &path, &body);
        assert!(answer.starts_with("HTTP/1.1 409"), "{path}: {answer}");
        assert!(answer.contains(code), "{path}: {answer}");
    }
}

#[test]
fn the_orbi_socket_opens_no_user_route() {
    let server = AppServer::start(folder());
    let login = format!("Cookie: orbitbot_login={}\r\n", common::LOGIN_KEY);
    // Even with the user's own login: this way is only for `botctl`.
    for path in [
        "/api/state",
        "/api/secrets",
        "/api/settings",
        "/login",
        "/healthz",
        "/",
    ] {
        let answer = server.socket("GET", path, &login);
        assert!(answer.starts_with("HTTP/1.1 403"), "{path}: {answer}");
    }
    // And an Orbi route needs the token of a run.
    for headers in ["", login.as_str(), "Authorization: Bearer x\r\n"] {
        let answer = server.socket("GET", "/api/orbi/bots", headers);
        assert!(answer.starts_with("HTTP/1.1 40"), "{answer}");
    }
}

#[test]
fn a_start_after_a_crash_removes_the_tokens_left_behind() {
    let root = folder();
    let run = root.join("data/bots/ab/run");
    fs::create_dir_all(&run).unwrap();
    fs::write(run.join("alt.token"), "x").unwrap();
    // An Orbi that swapped its folder for a link loses only the link.
    let kept = root.join("kept");
    fs::create_dir_all(&kept).unwrap();
    fs::write(kept.join("mine.token"), "x").unwrap();
    fs::create_dir_all(root.join("data/bots/cd")).unwrap();
    symlink(&kept, root.join("data/bots/cd/run")).unwrap();
    let _server = AppServer::start(root);
    assert!(!run.join("alt.token").exists());
    assert!(kept.join("mine.token").exists());
}

/// Starts a server whose Claude Code is the shell script `script` and waits for the first turn of the
/// first Orbi to write the file `left`. Gives the workspace of that Orbi.
fn first_turn(root: &Path, script: &str) -> (AppServer, PathBuf) {
    // It writes only into its own workspace, which the test reads afterwards.
    let start = "#!/bin/sh\ncd \"$HOME/../workspace\" || exit 1\n";
    program(root, "claude", &format!("{start}{script}"));
    let mut server = AppServer::start(root.into());
    let workspace = turn(&mut server);
    (server, workspace)
}

/// Finishes the setup and waits until the Orbi has written `left` in its first turn.
fn turn(server: &mut AppServer) -> PathBuf {
    let answer = server.request(
        "PUT",
        "/api/settings",
        &json!({"setupDone": true, "language": "de"}).to_string(),
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    until("the first turn runs", || {
        let bots = fs::read_dir(server.root.join("data/bots")).ok()?;
        bots.filter_map(Result::ok)
            .map(|bot| bot.path().join("workspace"))
            .find(|dir| fs::read_to_string(dir.join("left")).is_ok_and(|pid| pid.ends_with('\n')))
    })
}

fn alive(pid: &str) -> bool {
    let answer = Command::new("/bin/kill").args(["-0", pid.trim()]).output();
    answer.unwrap().status.success()
}

/// One whole turn in the real sandbox: the token comes in a file, nothing secret is in the environment,
/// the server's data and its port are out of reach, and nothing of the Orbi outlives the server.
#[test]
fn a_run_in_the_real_sandbox_sees_its_token_and_nothing_of_the_server() {
    let root = folder();
    let script = format!(
        r#"env > env
cat "$ORBITBOT_TOKEN_FILE" > token
cat '{data}/login.key' > key 2> /dev/null
cat '{data}/orbitbot.sqlite' > database 2> /dev/null
port=$(sed -n 's/^OrbitBot at .*:\([0-9]*\)$/\1/p' '{root}/out' 2> /dev/null)
curl -s -m 3 "http://127.0.0.1:${{port:-$(cat port 2> /dev/null)}}/healthz" > tcp 2> /dev/null
sleep 300 > /dev/null 2>&1 &
echo $! > left
printf '%s\n' '{{"type":"result","is_error":false}}'
"#,
        data = root.join("data").display(),
        root = root.display()
    );
    let (mut server, workspace) = first_turn(&root, &script);
    let read = |name: &str| fs::read_to_string(workspace.join(name)).unwrap_or_default();
    let (env, token) = (read("env"), read("token"));
    assert_eq!(token.trim().len(), 48, "{env}");
    assert!(!env.contains(token.trim()), "{env}");
    for closed in ["key", "database", "tcp"] {
        assert_eq!(read(closed), "", "{closed}");
    }
    let left = read("left");
    assert!(alive(&left));
    drop(server.child.stdin.take());
    until("the server ends", || server.child.try_wait().unwrap());
    assert!(!alive(&left), "a program of the Orbi is left");
    assert_eq!(fs::read_dir(workspace.join("../run")).unwrap().count(), 0);
}

/// The check script of a routine (ADR 39) runs in the same sandbox as the Orbi, and "stop" ends it at
/// once.
#[test]
fn a_check_script_runs_in_the_sandbox_of_its_orbi_and_stop_ends_it() {
    let root = folder();
    fs::write(root.join("fremd.txt"), "gehoert-dem-mac").unwrap();
    let script = "echo $$ > left\nprintf '%s\\n' '{\"type\":\"result\",\"is_error\":false}'\n";
    let (mut server, workspace) = first_turn(&root, script);
    let bot = workspace.parent().unwrap().file_name().unwrap();
    let bot = bot.to_str().unwrap().to_string();
    let json_of = |answer: String| -> serde_json::Value {
        let body = answer.split_once("\r\n\r\n").unwrap().1;
        serde_json::from_str(
            &body[body.find(['{', '[']).unwrap()..=body.rfind(['}', ']']).unwrap()],
        )
        .unwrap_or_else(|e| panic!("{e}: {answer}"))
    };
    let start = |server: &mut AppServer, check: &str| {
        let body =
            json!({"name": "Schaut", "cron": "0 0 1 1 *", "instruction": "Sag es", "check": check});
        let path = format!("/api/bots/{bot}/routines");
        let made = json_of(server.request("POST", &path, &body.to_string()));
        let id = made["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{made}"))
            .to_string();
        let path = format!("/api/routines/{id}/run");
        until("the routine starts", || {
            let ran = server.request("POST", &path, "{}");
            ran.starts_with("HTTP/1.1 2").then_some(())
        });
        id
    };
    let look = format!(
        "echo \"fremd=$(cat '{}' 2> /dev/null)\"\ncd \"$HOME/../workspace\" && ls left",
        root.join("fremd.txt").display()
    );
    let id = start(&mut server, &look);
    let path = format!("/api/bots/{bot}/routines");
    let last = until("the script has looked", || {
        let list = json_of(server.request("GET", &path, ""));
        let mine = list.as_array()?.iter().find(|r| r["id"] == id.as_str())?;
        mine["check"]["last"]
            .is_object()
            .then(|| mine["check"]["last"].clone())
    });
    assert_eq!(last["result"], "news", "{last}");
    assert_eq!(last["text"], "fremd=\nleft", "{last}");

    let slow = "cd \"$HOME/../workspace\"\nsleep 40 &\necho $! > look\nwait";
    let id = start(&mut server, slow);
    let pid = until("the slow script runs", || {
        let pid = fs::read_to_string(workspace.join("look")).ok()?;
        pid.ends_with('\n').then_some(pid)
    });
    assert!(alive(&pid));
    let stopped = server.request("POST", &format!("/api/bots/{bot}/stop"), "{}");
    assert!(stopped.starts_with("HTTP/1.1 2"), "{stopped}");
    let since = Instant::now();
    until("the script ends", || (!alive(&pid)).then_some(()));
    assert!(since.elapsed() < Duration::from_secs(10));
    let runs = json_of(server.request("GET", &format!("/api/routines/{id}/runs"), ""));
    assert_eq!(runs[0]["status"], "stopped", "{runs}");
}

/// The whole way of the browser: the server loads its driver, the Orbi opens a page, reads it and
/// shows a picture of it in the chat, and no Chrome is left behind.
#[test]
#[ignore = "needs Google Chrome and loads 9 MB from npm"]
fn an_orbi_opens_a_page_and_shows_it_in_the_chat() {
    let root = folder();
    let script = r#"{
  botctl browser open 'data:text/html,<title>Hallo</title><body style="background:green">' &&
  botctl browser get title > title &&
  botctl browser screenshot shot.png &&
  botctl say --show --file shot.png 'Hier ist die Seite.'
} > log 2>&1
echo "$?" > done
echo $$ > left
printf '%s\n' '{"type":"result","is_error":false}'
"#;
    let start = "#!/bin/sh\ncd \"$HOME/../workspace\" || exit 1\n";
    program(&root, "claude", &format!("{start}{script}"));
    let mut command = command(&root);
    command.env("BROWSER", "auto");
    let mut server = AppServer::run(root, command);
    until("the driver is loaded", || {
        let state = server.request("GET", "/api/state", "");
        std::thread::sleep(Duration::from_millis(500));
        state.contains(r#""browserMissing":null"#).then_some(())
    });
    let workspace = turn(&mut server);
    let bot = workspace.parent().unwrap();
    let read = |name: &str| fs::read_to_string(bot.join("workspace").join(name)).unwrap();
    assert_eq!(read("done").trim(), "0", "{}", read("log"));
    assert_eq!(read("title").trim(), "Hallo");
    let id = bot.file_name().unwrap().to_str().unwrap();
    let chat = server.request("GET", &format!("/api/bots/{id}/messages"), "");
    assert!(
        chat.contains("Hier ist die Seite.") && chat.contains("shot.png"),
        "{chat}"
    );
    drop(server.child.stdin.take());
    until("the server ends", || server.child.try_wait().unwrap());
    let list = Command::new("/bin/ps")
        .args(["-axww", "-o", "command="])
        .output();
    let list = String::from_utf8_lossy(&list.unwrap().stdout).into_owned();
    assert!(
        !list.contains(&bot.display().to_string()),
        "a Chrome is left"
    );
}

/// The new server continues the work the crash cut off, so the old run must not go on beside it.
#[test]
fn a_start_after_a_crash_ends_what_the_orbis_still_have_running() {
    let root = folder();
    let (mut server, workspace) = first_turn(&root, "echo $$ > left\nexec sleep 300\n");
    let left = fs::read_to_string(workspace.join("left")).unwrap();
    // Held on to: `wait` closes it, and a server that still sees its app go ends its runs in time.
    let _input = server.child.stdin.take();
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    assert!(alive(&left), "the crash alone ended it: nothing is proven");
    server.child = command(&root).spawn().unwrap();
    server.port();
    assert!(!alive(&left), "the run of the crashed server goes on");
    // The second server runs the same work again and ends it with itself.
    drop(server.child.stdin.take());
    until("the server ends", || server.child.try_wait().unwrap());
}

/// Started a second time by hand: the port is taken, so it ends before it ends the work of the first.
#[test]
fn a_second_server_on_the_same_port_leaves_the_runs_of_the_first_alone() {
    let root = folder();
    let (mut server, workspace) = first_turn(&root, "echo $$ > left\nexec sleep 300\n");
    let left = fs::read_to_string(workspace.join("left")).unwrap();
    let port = server.port().to_string();
    let second = command(&root)
        .env("PORT", &port)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
        .wait_with_output()
        .unwrap();
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(!second.status.success(), "a second server runs");
    assert!(said.contains(&format!("bind 127.0.0.1:{port}")), "{said}");
    assert!(alive(&left), "the second server ended the first one's run");
}
