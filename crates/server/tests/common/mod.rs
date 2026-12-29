#![allow(dead_code)]

use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a test waits for the server or a fake harness. Generous on purpose: a loaded CI
/// machine, not a bug, is the usual reason for a slow start.
const WAIT: Duration = Duration::from_secs(30);

/// The login key every test server finds in its data folder (ADR 35). The helpers sign in with it,
/// except against a server with an `AUTH_PASSWORD`: those tests bring their own credentials.
pub const LOGIN_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: Value,
}

pub struct Server {
    child: Child,
    pub port: u16,
    pub root: PathBuf,
    pub control: PathBuf,
    env: Vec<(String, String)>,
    stdout: PathBuf,
    stderr: PathBuf,
    /// "OrbitBot at" lines for the current port before the latest spawn.
    seen: usize,
}

impl Server {
    pub fn start_ready(approval_timeout_minutes: u64) -> Self {
        Self::start_ready_with(approval_timeout_minutes, &[])
    }

    /// Like `start_ready`, with extra environment variables for the server.
    pub fn start_ready_with(approval_timeout_minutes: u64, env: &[(&str, &str)]) -> Self {
        let mut env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        env.push((
            "APPROVAL_TIMEOUT_MINUTES".into(),
            approval_timeout_minutes.to_string(),
        ));
        let server = Self::start(env);
        server.finish_setup();
        let primary = server.primary();
        server.wait_message(primary["id"].as_str().unwrap(), "fake-ready", WAIT);
        server.wait_idle(primary["id"].as_str().unwrap());
        server
    }

    /// A server with extra environment variables and no setup call (for example with an
    /// `AUTH_PASSWORD`, which the helpers below do not send).
    pub fn start_with(env: &[(&str, &str)]) -> Self {
        let mut env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        env.push(("APPROVAL_TIMEOUT_MINUTES".into(), "30".into()));
        Self::start(env)
    }

    /// A brand-new server whose first-run setup is still open (greetings are held).
    pub fn start_fresh() -> Self {
        Self::start(vec![("APPROVAL_TIMEOUT_MINUTES".into(), "30".into())])
    }

    /// Finishes the app's first-run setup, which releases the held [first run] greetings.
    pub fn finish_setup(&self) {
        let r = self.request(
            "PUT",
            "/api/settings",
            Some(json!({"setupDone": true, "language": "de"})),
        );
        assert_eq!(r.status, 200, "{r:?}");
    }

    fn start(env: Vec<(String, String)>) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "orbitbot-integration-{}-{unique}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let control = root.join("control");
        let fake_bin = root.join("bin");
        for dir in [
            &root,
            &control,
            &fake_bin,
            &root.join("data"),
            &root.join("workspace"),
            &root.join("share/prompts"),
            &root.join("home"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(root.join("data/login.key"), LOGIN_KEY).unwrap();
        let fake_claude = fake_bin.join("claude");
        fs::write(&fake_claude, include_str!("../fixtures/fake_claude.sh")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(
            root.join("share/prompts/CORE.md"),
            "Harmless integration test prompt.\n",
        )
        .unwrap();

        no_check_ins(&root.join("data"));

        let port = free_port();
        let stdout = root.join("server.stdout.log");
        let stderr = root.join("server.stderr.log");
        let child = Self::spawn(&root, port, &env, &stdout, &stderr);
        let mut server = Self {
            child,
            port,
            root,
            control,
            env,
            stdout,
            stderr,
            seen: 0,
        };
        server.wait_until_healthy();
        server
    }

    fn spawn(
        root: &std::path::Path,
        port: u16,
        env: &[(String, String)],
        stdout: &PathBuf,
        stderr: &PathBuf,
    ) -> Child {
        Command::new(env!("CARGO_BIN_EXE_orbitbotd"))
            .current_dir(root)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("HOME", root.join("home"))
            .env("HOST", "127.0.0.1")
            .env("PORT", port.to_string())
            .env("DATA_DIR", root.join("data"))
            .env("WORKSPACE_DIR", root.join("workspace"))
            .env("PROMPTS_DIR", root.join("share/prompts"))
            .env("DEFAULT_HARNESS", "claude")
            .env("PRIMARY_BOT_NAME", "Primary")
            .env("USER_NAME", "Test User")
            .env("ORBITBOT_MAC_LOOK", "0")
            .env("COMPUTER", "local")
            .env("BROWSER", "off")
            .env("TZ", "UTC")
            .env("RUN_TIMEOUT_MINUTES", "2")
            .env("FAKE_CLAUDE_CONTROL", root.join("control"))
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::from(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(stdout)
                    .unwrap(),
            ))
            .stderr(Stdio::from(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(stderr)
                    .unwrap(),
            ))
            .spawn()
            .unwrap()
    }

    /// Stops the server (SIGTERM) and starts it again on the same data.
    pub fn restart(&mut self) {
        self.restart_after(|_| {});
    }

    /// Stops the server and starts it again on the same data with these variables on top.
    pub fn restart_with(&mut self, env: &[(&str, &str)]) {
        let more = env.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        self.env.extend(more);
        self.restart();
    }

    /// Stops the server, runs `change` on the stopped data directory, and starts it again.
    pub fn restart_after(&mut self, change: impl FnOnce(&std::path::Path)) {
        self.stop_child();
        change(&self.root.join("data"));
        self.seen = self.bound_lines();
        self.child = Self::spawn(&self.root, self.port, &self.env, &self.stdout, &self.stderr);
        self.wait_until_healthy();
    }

    /// Ends the server without a word (SIGKILL) and starts it again. Its fake programs end, too, as
    /// in a power cut: nobody is left who would do it.
    pub fn crash(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let programs = format!("{}/bin/", self.root.display());
        let _ = Command::new("/usr/bin/pkill")
            .args(["-KILL", "-f", &programs])
            .status();
        self.restart();
    }

    fn wait_until_healthy(&mut self) {
        // Generous under parallel test load; a port taken meanwhile by another test is retried.
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut retries = 0;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                if retries < 5
                    && self
                        .logs()
                        .to_ascii_lowercase()
                        .contains("address already in use")
                {
                    retries += 1;
                    let _ = fs::write(&self.stderr, "");
                    self.port = free_port();
                    self.seen = self.bound_lines();
                    self.child =
                        Self::spawn(&self.root, self.port, &self.env, &self.stdout, &self.stderr);
                    continue;
                }
                panic!("orbitbotd exited with {status}:\n{}", self.logs());
            }
            // Our own child must have bound the port; another test's server could answer otherwise.
            let bound = self.bound_lines() > self.seen;
            if bound
                && raw_request(self.port, "GET", "/healthz", None, None, "")
                    .is_ok_and(|r| r.status == 200 && r.body["ok"] == true)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "server did not start:\n{}",
                self.logs()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn bound_lines(&self) -> usize {
        fs::read_to_string(&self.stdout)
            .unwrap_or_default()
            .matches(&format!("OrbitBot at http://127.0.0.1:{}", self.port))
            .count()
    }

    pub fn logs(&self) -> String {
        format!(
            "stdout:\n{}\nstderr:\n{}",
            fs::read_to_string(&self.stdout).unwrap_or_default(),
            fs::read_to_string(&self.stderr).unwrap_or_default()
        )
    }

    pub fn request(&self, method: &str, path: &str, body: Option<Value>) -> Response {
        raw_request(self.port, method, path, body, None, &self.login()).unwrap()
    }

    pub fn request_with_host(&self, host: &str, path: &str) -> Response {
        raw_request(self.port, "GET", path, None, Some(host), &self.login()).unwrap()
    }

    /// The header line of a signed-in window, or nothing for a server with a password.
    pub fn login(&self) -> String {
        if self.env.iter().any(|(name, _)| name == "AUTH_PASSWORD") {
            return String::new();
        }
        format!("Cookie: orbitbot_login={LOGIN_KEY}\r\n")
    }

    /// Any request with extra header lines (`("Origin", "https://evil.invalid")`) and a raw
    /// body. Returns the status, the lower-cased header block and the parsed body. Signs in unless
    /// the headers hold an `Authorization` or a `Cookie` of their own (an empty one: nobody).
    pub fn with_headers(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        content_type: Option<&str>,
        body: &str,
    ) -> (u16, String, Value) {
        self.send_with_headers(method, path, headers, content_type, body)
            .unwrap()
    }

    /// `with_headers` for a huge body: the server may answer early and reset the socket before
    /// we read anything. That empty answer is retried up to three times; any real answer counts.
    pub fn with_headers_retrying(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        content_type: Option<&str>,
        body: &str,
    ) -> (u16, String, Value) {
        let mut last = None;
        for _ in 0..3 {
            match self.send_with_headers(method, path, headers, content_type, body) {
                Ok(answer) => return answer,
                Err(error) => last = Some(error),
            }
        }
        panic!("no answer after 3 tries: {:?}", last.unwrap());
    }

    fn send_with_headers(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        content_type: Option<&str>,
        body: &str,
    ) -> std::io::Result<(u16, String, Value)> {
        let stream = TcpStream::connect(format!("127.0.0.1:{}", self.port)).unwrap();
        let mut extra: String = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        if !headers
            .iter()
            .any(|(name, _)| ["Authorization", "Cookie"].contains(name))
        {
            extra.push_str(&self.login());
        }
        if !headers.iter().any(|(name, _)| *name == "Host") {
            extra.push_str(&format!("Host: 127.0.0.1:{}\r\n", self.port));
        }
        let kind = content_type
            .map(|kind| format!("Content-Type: {kind}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nConnection: close\r\n{extra}{kind}Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let bytes = try_exchange(stream, &[request.as_bytes()])?;
        let split = bytes
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| invalid_data("response has no header terminator"))?;
        let head = String::from_utf8_lossy(&bytes[..split]).to_lowercase();
        let response = parse_response(&bytes)?;
        Ok((response.status, head, response.body))
    }

    /// POST with a raw body and an optional `Authorization: Bearer` key.
    pub fn post_with_bearer(&self, path: &str, key: Option<&str>, body: &str) -> Response {
        let stream = TcpStream::connect(format!("127.0.0.1:{}", self.port)).unwrap();
        let auth = key
            .map(|k| format!("Authorization: Bearer {k}\r\n"))
            .unwrap_or_else(|| self.login());
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        );
        parse_response(&exchange(stream, &[request.as_bytes()])).unwrap()
    }

    /// Any request with raw bytes; returns status, lower-cased header block and body bytes.
    pub fn raw(
        &self,
        method: &str,
        path: &str,
        content_type: &str,
        body: &[u8],
    ) -> (u16, String, Vec<u8>) {
        let stream = TcpStream::connect(format!("127.0.0.1:{}", self.port)).unwrap();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n{}Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
            self.port,
            self.login(),
            body.len()
        );
        let bytes = exchange(stream, &[head.as_bytes(), body]);
        let split = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&bytes[..split]).to_lowercase();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head, bytes[split + 4..].to_vec())
    }

    pub fn get(&self, path: &str) -> Response {
        self.request("GET", path, None)
    }

    pub fn post(&self, path: &str, body: Value) -> Response {
        self.request("POST", path, Some(body))
    }

    pub fn patch(&self, path: &str, body: Value) -> Response {
        self.request("PATCH", path, Some(body))
    }

    pub fn delete(&self, path: &str) -> Response {
        self.request("DELETE", path, None)
    }

    /// A delete that has real work to do first, such as copying a large folder: the answer may take longer than the usual
    /// few seconds on a busy machine.
    pub fn delete_slow(&self, path: &str) -> Response {
        let limit = Duration::from_secs(120);
        raw_request_within(limit, self.port, "DELETE", path, None, None, &self.login()).unwrap()
    }

    pub fn primary(&self) -> Value {
        self.get("/api/bots")
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|bot| bot["primary"] == true)
            .unwrap()
            .clone()
    }

    pub fn bot(&self, id: &str) -> Value {
        self.get("/api/bots")
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|bot| bot["id"] == id)
            .unwrap()
            .clone()
    }

    pub fn create_bot(&self, name: &str) -> Value {
        let response = self.post(
            "/api/bots",
            json!({"name": name, "job": "Harmless test worker", "harness": "claude"}),
        );
        assert_eq!(response.status, 201, "{:?}", response);
        let bot = response.body;
        self.wait_message(bot["id"].as_str().unwrap(), "fake-ready", WAIT);
        self.wait_idle(bot["id"].as_str().unwrap());
        bot
    }

    pub fn messages(&self, bot_id: &str) -> Vec<Value> {
        self.get(&format!("/api/bots/{bot_id}/messages"))
            .body
            .as_array()
            .unwrap()
            .clone()
    }

    pub fn send_text(&self, bot_id: &str, text: &str) -> Value {
        let response = self.post(
            &format!("/api/bots/{bot_id}/messages"),
            json!({"text": text}),
        );
        assert_eq!(response.status, 202, "{:?}", response);
        response.body
    }

    pub fn wait_message(&self, bot_id: &str, needle: &str, timeout: Duration) -> Value {
        wait_for(format!("message containing {needle:?}"), timeout, || {
            self.messages(bot_id).into_iter().find(|message| {
                // A line card ("Limit erreicht") counts with its title.
                message["role"] == "bot"
                    && [&message["text"], &message["card"]["title"]]
                        .iter()
                        .any(|text| text.as_str().is_some_and(|text| text.contains(needle)))
            })
        })
    }

    pub fn wait_idle(&self, bot_id: &str) {
        let db = rusqlite::Connection::open(self.root.join("data/orbitbot.sqlite")).unwrap();
        // Between two turns of one drain the Orbi looks idle for a moment: the turn is done and
        // its follow-up (a finish reminder, a continuation) is not queued yet. Idle must hold.
        let mut idle_since: Option<Instant> = None;
        wait_for(format!("bot {bot_id} to become idle"), WAIT, || {
            // A queued turn does not show as working until its run starts, so a fast test would
            // see "idle" before its message even began. The database knows about it at once.
            let open: i64 = db
                    .query_row(
                        "SELECT COUNT(*) FROM messages WHERE bot_id = ?1 AND status IN ('queued', 'running')",
                        [bot_id],
                        |row| row.get(0),
                    )
                    .ok()?;
            if open != 0 || self.bot(bot_id)["working"] != false {
                idle_since = None;
                return None;
            }
            let since = *idle_since.get_or_insert_with(Instant::now);
            (since.elapsed() >= Duration::from_millis(250)).then_some(())
        });
    }

    pub fn bots(&self) -> Vec<Value> {
        self.get("/api/bots").body.as_array().unwrap().clone()
    }

    pub fn prompts(&self, bot_id: &str) -> String {
        self.control(&format!("{bot_id}.prompts"))
    }

    pub fn control(&self, name: &str) -> String {
        fs::read_to_string(self.control.join(name)).unwrap_or_default()
    }

    /// Creates a control file the fake harness waits for.
    pub fn write_control(&self, name: &str, text: &str) {
        fs::write(self.control.join(name), text).unwrap();
    }

    pub fn wait_control(&self, name: &str) -> String {
        wait_for(
            format!("control file {name}"),
            WAIT,
            // Only a whole line counts: the fake harness may have created the file but not written it yet.
            || {
                fs::read_to_string(self.control.join(name))
                    .ok()
                    .filter(|text| text.ends_with('\n'))
            },
        )
    }
}

impl Server {
    fn stop_child(&mut self) {
        let pid = self.child.id().to_string();
        let _ = Command::new("/bin/kill")
            .args(["-TERM", &pid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop_child();
        // KEEP_TEST_DIR=1 leaves the server's data and logs behind for debugging a failure.
        if std::env::var_os("KEEP_TEST_DIR").is_none() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

/// Before the first start: the main Orbi is not woken on its own. An occasion of a test (an open card, a
/// failed routine) would bring one turn more than it expects.
pub fn no_check_ins(data: &std::path::Path) {
    rusqlite::Connection::open(data.join("orbitbot.sqlite"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('checkin_enabled', '0');",
        )
        .unwrap();
}

pub fn wait_for<T>(
    what: impl AsRef<str>,
    timeout: Duration,
    mut check: impl FnMut() -> Option<T>,
) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {}",
            what.as_ref()
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn raw_request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<Value>,
    host: Option<&str>,
    login: &str,
) -> std::io::Result<Response> {
    let limit = Duration::from_secs(10);
    raw_request_within(limit, port, method, path, body, host, login)
}

fn raw_request_within(
    limit: Duration,
    port: u16,
    method: &str,
    path: &str,
    body: Option<Value>,
    host: Option<&str>,
    login: &str,
) -> std::io::Result<Response> {
    let address = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))?;
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let host = host
        .map(str::to_string)
        .unwrap_or_else(|| format!("127.0.0.1:{port}"));
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{login}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes)?;
    parse_response(&bytes)
}

/// Writes `parts`, then reads the whole answer. The server may answer an oversized body early
/// and close; macOS then resets the socket. Keep whatever answer arrived (read_to_end keeps the
/// bytes read before an error) and fail only when nothing came back.
fn exchange(stream: TcpStream, parts: &[&[u8]]) -> Vec<u8> {
    try_exchange(stream, parts).unwrap()
}

/// Reads one whole HTTP request (head and `Content-Length` body) from a fake Mac bridge's
/// connection. `None` for a bare connect that sends nothing (the server checking for the Mac).
/// A fake must read the body before it answers and closes: the server writes head and body
/// separately, and a close in between is a "Broken pipe" for the server.
pub fn read_http_request(stream: &mut impl Read) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let length: usize = String::from_utf8_lossy(&buf[..head_end])
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .and_then(|value| value.trim().parse().ok())
        })
        .unwrap_or(0);
    while buf.len() < head_end + length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    Some(buf)
}

/// `exchange` that reports "nothing came back" instead of panicking.
fn try_exchange(mut stream: TcpStream, parts: &[&[u8]]) -> std::io::Result<Vec<u8>> {
    // A stuck server must fail the test, not hang it for ever.
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let written = parts.iter().try_for_each(|part| stream.write_all(part));
    let mut bytes = Vec::new();
    let read = stream.read_to_end(&mut bytes);
    if bytes.is_empty() {
        written?;
        read?;
        return Err(invalid_data("empty answer"));
    }
    Ok(bytes)
}

fn parse_response(bytes: &[u8]) -> std::io::Result<Response> {
    let split = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| invalid_data("response has no header terminator"))?;
    let head = String::from_utf8_lossy(&bytes[..split]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| invalid_data("response has no valid status"))?;
    let body_bytes = &bytes[split + 4..];
    let body_text = if head
        .lines()
        .any(|line| line.eq_ignore_ascii_case("transfer-encoding: chunked"))
    {
        decode_chunked(body_bytes)?
    } else {
        String::from_utf8_lossy(body_bytes).into_owned()
    };
    let body = serde_json::from_str(&body_text).unwrap_or(Value::String(body_text));
    Ok(Response { status, body })
}

fn decode_chunked(mut bytes: &[u8]) -> std::io::Result<String> {
    let mut out = Vec::new();
    loop {
        let end = bytes
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| invalid_data("chunk has no size terminator"))?;
        let size = usize::from_str_radix(
            std::str::from_utf8(&bytes[..end])
                .map_err(|_| invalid_data("chunk size is not UTF-8"))?
                .split(';')
                .next()
                .unwrap(),
            16,
        )
        .map_err(|_| invalid_data("invalid chunk size"))?;
        bytes = &bytes[end + 2..];
        if size == 0 {
            return Ok(String::from_utf8_lossy(&out).into_owned());
        }
        if bytes.len() < size + 2 {
            return Err(invalid_data("truncated chunk"));
        }
        out.extend_from_slice(&bytes[..size]);
        bytes = &bytes[size + 2..];
    }
}

fn invalid_data(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

pub fn assert_message_order(messages: &[Value], expected: &[&str]) {
    let actual: Vec<&str> = messages
        .iter()
        .filter(|message| message["role"] == "bot")
        .map(|message| message["text"].as_str().unwrap())
        .collect();
    let positions: Vec<usize> = expected
        .iter()
        .map(|needle| {
            actual
                .iter()
                .position(|text| text.contains(needle))
                .unwrap_or_else(|| panic!("missing {needle:?} in {actual:?}"))
        })
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "wrong order: {actual:?}"
    );
}

/// Every event the server still remembers, read until `until` shows up (a replay from id 0).
pub fn replayed_events(server: &Server, until: &str) -> Vec<Value> {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{}", server.port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAccept: text/event-stream\r\n{}Last-Event-ID: 0\r\n\r\n",
        server.port,
        server.login()
    )
    .unwrap();
    let mut seen = String::new();
    let mut chunk = [0u8; 8192];
    // Up to the end of that event: a read may end in the middle of its line.
    while seen.find(until).is_none_or(|at| !seen[at..].contains('\n')) {
        let n = stream.read(&mut chunk).unwrap();
        assert!(n > 0, "the event stream ended before {until:?}: {seen}");
        seen.push_str(&String::from_utf8_lossy(&chunk[..n]));
    }
    seen.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str(data).ok())
        .collect()
}
