//! Client for the maintainer's Mac. OrbitBot.app on the Mac forwards its bridge socket
//! to `<MAC_SOCKET_DIR>/<mac-id>.sock` over SSH. The bridge speaks HTTP/1.1, one request
//! per connection (`Connection: close`) and always answers with `Content-Length`.
//! Only the server opens this socket; it is never mounted into a container.

use crate::runner::lock;
use axum::body::Bytes;
use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

/// Largest file for `read` and `write`.
pub const MAX_FILE: u64 = 200 * 1024 * 1024;
/// Largest JSON answer or error body we hold in memory.
const MAX_JSON: usize = 16 * 1024 * 1024;
const MAX_HEAD: usize = 64 * 1024;
const CHUNK: usize = 64 * 1024;
const SHORT: Duration = Duration::from_secs(2 * 60);
const FILE: Duration = Duration::from_secs(10 * 60);

#[derive(Debug)]
pub enum MacError {
    NotConnected,
    /// The bridge answered with an error status.
    Bridge(u16, String),
    TooLarge,
    Timeout,
    Io(String),
}

impl MacError {
    pub fn status(&self) -> u16 {
        match self {
            Self::NotConnected => 503,
            Self::Bridge(code, _) if (400..500).contains(code) => *code,
            Self::Bridge(..) | Self::Io(_) => 502,
            Self::TooLarge => 413,
            Self::Timeout => 504,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::NotConnected => "Mac not connected".into(),
            Self::Bridge(_, message) => message.clone(),
            Self::TooLarge => "File is larger than 200 MB".into(),
            Self::Timeout => "The Mac did not answer in time".into(),
            Self::Io(error) => format!("Mac connection failed: {error}"),
        }
    }
}

impl From<io::Error> for MacError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// The bridge's `GET /mac/info` plus when its socket appeared.
pub struct Status {
    pub name: Option<String>,
    /// The version of the Mac app.
    pub version: Option<String>,
    pub since: SystemTime,
    /// The user switched the access off in the menu of the app.
    pub paused: bool,
}

/// How long a Mac has to answer `GET /mac/info` before it counts as gone.
const PROBE: Duration = Duration::from_secs(3);

/// The `*.sock` files and their mtimes, newest first.
fn sockets(dir: &Path) -> Vec<(SystemTime, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut sockets: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sock"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    sockets.sort_by_key(|socket| std::cmp::Reverse(socket.0));
    sockets
}

/// `None` for a stale socket file left by a dead SSH session: it refuses at once.
async fn open(path: &Path) -> Option<UnixStream> {
    tokio::time::timeout(PROBE, UnixStream::connect(path))
        .await
        .ok()?
        .ok()
}

/// A Mac that answered, with the name and the app version it gave.
struct Live {
    path: PathBuf,
    since: SystemTime,
    name: Option<String>,
    version: Option<String>,
    paused: bool,
}

/// The newest socket whose Mac answers `GET /mac/info`. A sleeping or offline Mac keeps its
/// socket accepting until sshd drops the session, so accepting proves nothing: only an answer
/// does (any HTTP status). A paused Mac counts only when no other one works.
async fn live(dir: &Path) -> Option<Live> {
    let mut resting = None;
    for (since, path) in sockets(dir) {
        let Some(mut stream) = open(&path).await else {
            continue;
        };
        let answer = tokio::time::timeout(PROBE, async {
            send_head(&mut stream, "GET", "/mac/info", "application/json", 0).await?;
            let head = read_head(&mut stream).await?;
            let ok = (200..300).contains(&head.status);
            let body = read_body(&mut stream, head).await?;
            let info = serde_json::from_slice::<Value>(&body).unwrap_or_default();
            Ok::<_, MacError>((ok, info))
        })
        .await;
        if let Ok(Ok((ok, info))) = answer {
            // A refusal names no port: this tunnel is asked again.
            if ok {
                remember(Page {
                    dir: dir.to_path_buf(),
                    path: path.clone(),
                    since,
                    port: port_of(&info),
                });
            }
            let text = |key: &str| info[key].as_str().map(String::from);
            let paused = !ok && is_pause(&text("error").unwrap_or_default());
            let mac = Live {
                path,
                since,
                name: text("name"),
                version: text("version"),
                paused,
            };
            if !paused {
                return Some(mac);
            }
            resting.get_or_insert(mac);
        }
    }
    resting
}

/// Whether the bridge refused because the user paused the access (the texts are in the Mac app).
pub fn is_pause(message: &str) -> bool {
    message.starts_with("Der Mac-Zugriff ist pausiert")
}

/// Whether the bridge ended the request while it ran: at a pause, or because the app quit. A pause that
/// began before says more ("Du kannst ihn …"), and then nothing ran.
pub fn was_cut(message: &str) -> bool {
    message == "Der Mac-Zugriff ist pausiert." || message.starts_with("OrbitBot wurde beendet")
}

fn port_of(info: &Value) -> Option<u16> {
    let port = info["uiPort"].as_u64()?.try_into().ok()?;
    (port != 0).then_some(port)
}

/// A connection for one request. With more than one socket file, only an answering Mac is taken,
/// so a sleeping second Mac does not hide an awake one. A single socket is used as it is: the
/// routes ask `connected` first.
async fn connect(dir: &Path) -> Result<UnixStream, MacError> {
    let found = sockets(dir);
    let stream = match found.as_slice() {
        [(_, path)] => open(path).await,
        [] => None,
        _ => match live(dir).await {
            Some(mac) => open(&mac.path).await,
            None => None,
        },
    };
    stream.ok_or(MacError::NotConnected)
}

struct Head {
    status: u16,
    length: Option<u64>,
    /// Body bytes that arrived together with the head.
    rest: Vec<u8>,
}

async fn send_head(
    stream: &mut UnixStream,
    method: &str,
    path: &str,
    content_type: &str,
    length: u64,
) -> io::Result<()> {
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: mac\r\nContent-Type: {content_type}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await
}

async fn read_head(stream: &mut UnixStream) -> Result<Head, MacError> {
    let mut buf = Vec::new();
    let end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buf.len() > MAX_HEAD {
            return Err(MacError::Io("response head too large".into()));
        }
        let mut chunk = [0u8; 4096];
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(MacError::Io("the Mac closed the connection".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let text = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = text.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| MacError::Io("invalid response from the Mac".into()))?;
    let header = |name: &str| {
        lines.clone().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    };
    Ok(Head {
        status,
        length: header("content-length").and_then(|v| v.parse().ok()),
        rest: buf[end + 4..].to_vec(),
    })
}

/// The whole body, at most `MAX_JSON` bytes.
async fn read_body(stream: &mut UnixStream, head: Head) -> Result<Vec<u8>, MacError> {
    if head.length.is_some_and(|n| n > MAX_JSON as u64) {
        return Err(MacError::TooLarge);
    }
    let mut body = head.rest;
    // On the heap: held across the await it would sit in every future that calls this and overflow
    // the worker's stack.
    let mut chunk = vec![0u8; CHUNK];
    while head.length.is_none_or(|n| (body.len() as u64) < n) {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > MAX_JSON {
            return Err(MacError::TooLarge);
        }
    }
    Ok(body)
}

/// An error answer: `{"error":"…"}` when it is JSON, else the raw text.
async fn failure(stream: &mut UnixStream, head: Head) -> MacError {
    let status = head.status;
    match read_body(stream, head).await {
        Ok(body) => {
            let message = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v["error"].as_str().map(String::from))
                .unwrap_or_else(|| String::from_utf8_lossy(&body).trim().to_string());
            MacError::Bridge(
                status,
                if message.is_empty() {
                    format!("The Mac answered with HTTP {status}")
                } else {
                    message
                },
            )
        }
        Err(error) => error,
    }
}

async fn with_timeout<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, MacError>>,
) -> Result<T, MacError> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| MacError::Timeout)?
}

/// One JSON request, one JSON answer.
pub async fn json(
    dir: &Path,
    method: &str,
    path: &str,
    body: Option<&Value>,
    limit: Option<Duration>,
) -> Result<Value, MacError> {
    let stream = connect(dir).await?;
    let body = body.map(Value::to_string).unwrap_or_default();
    exchange(
        stream,
        method,
        path,
        "application/json",
        body.as_bytes(),
        limit.unwrap_or(SHORT),
    )
    .await
}

async fn exchange(
    mut stream: UnixStream,
    method: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
    limit: Duration,
) -> Result<Value, MacError> {
    with_timeout(limit, async {
        send_head(&mut stream, method, path, content_type, body.len() as u64).await?;
        // A refusal can come and close before the body is through: its answer says why.
        let sent = stream.write_all(body).await;
        let head = match read_head(&mut stream).await {
            Ok(head) => head,
            Err(error) => return Err(sent.err().map_or(error, MacError::from)),
        };
        if !(200..300).contains(&head.status) {
            return Err(failure(&mut stream, head).await);
        }
        let bytes = read_body(&mut stream, head).await?;
        serde_json::from_slice(&bytes)
            .map_err(|error| MacError::Io(format!("invalid JSON from the Mac: {error}")))
    })
    .await
}

/// The socket name of the Mac that works now: a transfer in pieces stays with one Mac, also when
/// another one connects meanwhile.
pub async fn current(dir: &Path) -> Option<String> {
    let mac = live(dir).await.filter(|mac| !mac.paused)?;
    Some(mac.path.file_name()?.to_string_lossy().into_owned())
}

/// A request to the Mac with exactly this socket name.
pub async fn pinned(
    dir: &Path,
    socket: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
    limit: Duration,
) -> Result<Value, MacError> {
    let stream = open(&dir.join(socket))
        .await
        .ok_or(MacError::NotConnected)?;
    exchange(stream, "POST", path, content_type, body, limit).await
}

/// `POST /mac/run`. The Mac may take `timeout` seconds, plus time to answer.
pub async fn run(dir: &Path, request: &Value, timeout_secs: u64) -> Result<Value, MacError> {
    json(
        dir,
        "POST",
        "/mac/run",
        Some(request),
        Some(Duration::from_secs(timeout_secs + 30)),
    )
    .await
}

/// Whether a Mac can work for an Orbi now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Ready,
    /// The app is connected, but the user paused the access.
    Paused,
    Gone,
}

pub async fn presence(dir: &Path) -> Presence {
    match live(dir).await {
        Some(mac) if mac.paused => Presence::Paused,
        Some(_) => Presence::Ready,
        None => Presence::Gone,
    }
}

/// Whether a Mac bridge answers and is not paused.
pub async fn connected(dir: &Path) -> bool {
    presence(dir).await == Presence::Ready
}

/// A socket file exists, live or not: the app was connected and may be reconnecting.
pub fn reconnecting(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "sock"))
    })
}

/// `GET /api/mac`: the name and since when the Mac is connected; `None` without an answering one.
pub async fn status(dir: &Path) -> Option<Status> {
    live(dir).await.map(|mac| Status {
        name: mac.name,
        version: mac.version,
        since: mac.since,
        paused: mac.paused,
    })
}

/// Where OrbitBot's own page listens on the Mac: the local end of the app's tunnel. The app takes
/// another port when 7420 is busy, so every tunnel tells it with `/mac/info`. `port` is `None` when
/// the app is older and does not say it.
struct Page {
    dir: PathBuf,
    path: PathBuf,
    since: SystemTime,
    port: Option<u16>,
}

/// What the Mac that answered last said, one entry per socket folder (a server has one).
static PAGES: Mutex<Vec<Page>> = Mutex::new(Vec::new());

fn remember(page: Page) {
    let mut pages = lock(&PAGES);
    pages.retain(|old| old.dir != page.dir);
    pages.push(page);
}

/// The ports under which OrbitBot itself answers, for the check that no command goes there. Asks
/// the app for its port when this tunnel has not told it yet; an unknown port is left out. With
/// several sockets the Mac that answers now counts, the one `connect` takes.
pub async fn own_ports(dir: &Path, server: u16) -> Vec<u16> {
    let known = || {
        lock(&PAGES)
            .iter()
            .find(|page| page.dir == dir)
            .map(|page| (page.path.clone(), page.since, page.port))
    };
    let told = match sockets(dir).as_slice() {
        [(since, path)] => known().filter(|(of, at, _)| of == path && at == since),
        _ => None,
    };
    let port = match told {
        Some((_, _, port)) => port,
        None => match live(dir).await {
            Some(mac) => known()
                .filter(|(of, at, _)| *of == mac.path && *at == mac.since)
                .and_then(|(_, _, port)| port),
            None => None,
        },
    };
    let mut ports = vec![server, 7420];
    ports.extend(port);
    ports
}

/// A Mac file on its way to the caller.
pub struct Download {
    pub length: Option<u64>,
    pub body: ReceiverStream<io::Result<Bytes>>,
}

/// `POST /mac/read`: the file as a stream, so 200 MB never sit in memory.
pub async fn read(dir: &Path, path: &str) -> Result<Download, MacError> {
    let mut stream = connect(dir).await?;
    let body = serde_json::json!({ "path": path }).to_string();
    let head = with_timeout(SHORT, async {
        send_head(
            &mut stream,
            "POST",
            "/mac/read",
            "application/json",
            body.len() as u64,
        )
        .await?;
        stream.write_all(body.as_bytes()).await?;
        let head = read_head(&mut stream).await?;
        if !(200..300).contains(&head.status) {
            return Err(failure(&mut stream, head).await);
        }
        Ok(head)
    })
    .await?;
    if head.length.is_some_and(|n| n > MAX_FILE) {
        return Err(MacError::TooLarge);
    }
    let (tx, rx) = mpsc::channel(4);
    let length = head.length;
    tokio::spawn(async move {
        let copy = async {
            let mut sent = head.rest.len() as u64;
            if !head.rest.is_empty() {
                tx.send(Ok(Bytes::from(head.rest))).await.map_err(|_| ())?;
            }
            while length.is_none_or(|n| sent < n) {
                let mut chunk = vec![0u8; CHUNK];
                let n = match stream.read(&mut chunk).await {
                    Ok(n) => n,
                    Err(error) => {
                        let _ = tx.send(Err(error)).await;
                        return Err(());
                    }
                };
                if n == 0 {
                    break;
                }
                sent += n as u64;
                if sent > MAX_FILE {
                    let _ = tx
                        .send(Err(io::Error::other("file is larger than 200 MB")))
                        .await;
                    return Err(());
                }
                chunk.truncate(n);
                tx.send(Ok(Bytes::from(chunk))).await.map_err(|_| ())?;
            }
            if length.is_some_and(|n| sent < n) {
                let _ = tx
                    .send(Err(io::Error::other("the Mac closed the connection early")))
                    .await;
            }
            Ok::<(), ()>(())
        };
        // A stalled or dropped download frees the socket after the limit.
        let _ = tokio::time::timeout(FILE, copy).await;
    });
    Ok(Download {
        length,
        body: ReceiverStream::new(rx),
    })
}

/// How `write` puts a file on the Mac.
#[derive(Clone, Copy, Default)]
pub struct Write {
    pub overwrite: bool,
    /// The user allowed, on a card, a place whose files start later (`approvals::leaves_sandbox`).
    pub escape: bool,
}

/// `POST /mac/write`: streams `len` bytes of `body` to the Mac.
pub async fn write(
    dir: &Path,
    path: &str,
    how: Write,
    len: u64,
    mut body: impl tokio_stream::Stream<Item = Result<Bytes, axum::Error>> + Unpin,
) -> Result<Value, MacError> {
    if len > MAX_FILE {
        return Err(MacError::TooLarge);
    }
    let mut stream = connect(dir).await?;
    let target = format!(
        "/mac/write?path={}&overwrite={}{}",
        crate::text::percent_encode(path),
        u8::from(how.overwrite),
        if how.escape { "&escape=1" } else { "" }
    );
    with_timeout(FILE, async {
        send_head(
            &mut stream,
            "POST",
            &target,
            "application/octet-stream",
            len,
        )
        .await?;
        let mut sent = 0u64;
        let mut broken = None;
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|error| MacError::Io(error.to_string()))?;
            sent += chunk.len() as u64;
            if sent > len {
                return Err(MacError::Io("body is longer than Content-Length".into()));
            }
            if let Err(error) = stream.write_all(&chunk).await {
                broken = Some(error);
                break;
            }
        }
        // The bridge refuses (exists, no folder, paused) before it reads the body and closes,
        // so the write of a larger file breaks: its answer, already here, says why.
        if let Some(error) = broken {
            return Err(
                match tokio::time::timeout(PROBE, read_head(&mut stream)).await {
                    Ok(Ok(head)) if !(200..300).contains(&head.status) => {
                        failure(&mut stream, head).await
                    }
                    _ => error.into(),
                },
            );
        }
        if sent != len {
            return Err(MacError::Io("body is shorter than Content-Length".into()));
        }
        let head = read_head(&mut stream).await?;
        if !(200..300).contains(&head.status) {
            return Err(failure(&mut stream, head).await);
        }
        let bytes = read_body(&mut stream, head).await?;
        serde_json::from_slice(&bytes)
            .map_err(|error| MacError::Io(format!("invalid JSON from the Mac: {error}")))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_encoding_keeps_paths_in_one_parameter() {
        assert_eq!(
            crate::text::percent_encode("~/a b&c/ü.txt"),
            "~%2Fa%20b%26c%2F%C3%BC.txt"
        );
    }

    #[tokio::test]
    async fn only_a_socket_somebody_answers_on_is_a_connection() {
        let dir = std::env::temp_dir().join(format!("ob-mac-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!connected(&dir).await, "empty folder");
        // A file left by a dead SSH session: it exists, but nobody answers.
        std::fs::write(dir.join("old.sock"), b"").unwrap();
        assert!(reconnecting(&dir));
        assert!(!connected(&dir).await, "plain file");
        let live = tokio::spawn(answering(dir.join("live.sock"), "200 OK", "Mac"));
        while !dir.join("live.sock").exists() {
            tokio::task::yield_now().await;
        }
        assert!(connected(&dir).await, "live socket");
        live.abort();
        let _ = live.await;
        // The listener is gone but its socket file stays: refused. A test that forks at this moment
        // may hold the listener until its child execs, so look again for a short while.
        let mut dead = false;
        for _ in 0..20 {
            if !connected(&dir).await {
                dead = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(dead, "dead socket file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A bridge that answers every request with this status and name.
    async fn answering(path: PathBuf, status: &'static str, name: &'static str) {
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let body = format!(r#"{{"name":"{name}","version":"1.2.3"}}"#);
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    }

    #[tokio::test]
    async fn a_silent_newest_socket_does_not_hide_an_answering_mac() {
        let dir = std::env::temp_dir().join(format!("ob-mac-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A refusal is an answer, too.
        let awake = tokio::spawn(answering(dir.join("awake.sock"), "403 Forbidden", "Awake"));
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Bound later, so it is the newer file; it accepts and never answers.
        let asleep = tokio::net::UnixListener::bind(dir.join("asleep.sock")).unwrap();
        let mac = status(&dir).await.expect("the awake one");
        assert_eq!(mac.name.as_deref(), Some("Awake"));
        assert_eq!(mac.version.as_deref(), Some("1.2.3"));
        assert!(
            matches!(
                json(&dir, "POST", "/mac/ui", None, None).await,
                Err(MacError::Bridge(403, _))
            ),
            "the request goes to the Mac that answers"
        );
        awake.abort();
        let _ = awake.await;
        assert!(!connected(&dir).await, "only the silent one is left");
        drop(asleep);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The bridge refuses (exists, no folder, paused) before it reads the body and closes: the
    /// write of a larger file breaks, and the answer that already came says why.
    #[tokio::test]
    async fn a_refusal_before_the_body_is_reported_not_the_broken_pipe() {
        let dir = std::env::temp_dir().join(format!("ob-mac-early-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let listener = tokio::net::UnixListener::bind(dir.join("mac.sock")).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 409 X\r\nContent-Length: 26\r\n\r\n{\"error\":\"already exists\"}",
                )
                .await;
        });
        let chunks = (0..320).map(|_| Ok(Bytes::from(vec![0u8; CHUNK])));
        let error = write(
            &dir,
            "~/a",
            Write::default(),
            320 * CHUNK as u64,
            tokio_stream::iter(chunks),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&error, MacError::Bridge(409, message) if message == "already exists"),
            "{error:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The app may come back on another port: a new tunnel is asked again, the same one is not.
    #[tokio::test]
    async fn every_tunnel_tells_its_own_port_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = std::env::temp_dir().join(format!("ob-mac-port-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(own_ports(&dir, 7421).await, [7421, 7420], "no Mac");
        let mut asked = Vec::new();
        let answers = [
            r#"{"uiPort":53124}"#,
            r#"{"uiPort":null}"#,
            r#"{"uiPort":53999}"#,
        ];
        for (at, body) in answers.into_iter().enumerate() {
            let socket = dir.join(format!("{at}.sock"));
            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            let count = std::sync::Arc::new(AtomicUsize::new(0));
            asked.push(count.clone());
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mut head = [0u8; 1024];
                    // A bare connect only looks whether somebody is there.
                    if stream.read(&mut head).await.is_ok_and(|n| n > 0) {
                        count.fetch_add(1, Ordering::SeqCst);
                        let answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(answer.as_bytes()).await;
                    }
                }
            });
            let wanted: &[u16] = match at {
                0 => &[7421, 7420, 53124],
                1 => &[7421, 7420],
                _ => &[7421, 7420, 53999],
            };
            for _ in 0..2 {
                assert_eq!(own_ports(&dir, 7421).await, wanted, "{body}");
            }
            // sshd replaces the socket file of a Mac that connects again.
            std::fs::remove_file(&socket).unwrap();
        }
        for count in asked {
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn errors_map_to_http_statuses() {
        assert_eq!(MacError::NotConnected.status(), 503);
        assert_eq!(MacError::Bridge(409, "x".into()).status(), 409);
        assert_eq!(MacError::Bridge(500, "x".into()).status(), 502);
        assert_eq!(MacError::Timeout.status(), 504);
        assert_eq!(MacError::NotConnected.message(), "Mac not connected");
    }

    #[tokio::test]
    async fn a_missing_or_empty_folder_means_not_connected() {
        let missing = std::env::temp_dir().join("orbitbot-no-such-mac-dir");
        assert!(status(&missing).await.is_none());
        let empty = std::env::temp_dir().join(format!("orbitbot-mac-empty-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(empty.join("stale.sock"), b"").unwrap();
        assert!(matches!(
            json(&empty, "GET", "/mac/info", None, None).await,
            Err(MacError::NotConnected)
        ));
        std::fs::remove_dir_all(&empty).unwrap();
    }
}
