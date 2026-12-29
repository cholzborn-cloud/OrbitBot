use crate::host::{self, Host};
use crate::keychain::{Keychain, Keys};
use crate::origin;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The virtual machine on this Mac.
    Local,
    /// The server straight on this Mac (`host.rs`): no SSH, the port is its own.
    Native,
    New,
    #[default]
    Own,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub kind: Kind,
    pub target: String,
    pub remote_port: u16,
    /// SSH port when it is not 22 (servers set up by the app).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_port: Option<u16>,
    /// Use the app's own key and known-hosts file (servers set up by the app).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_key: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phase {
    StartingVm,
    #[default]
    Connecting,
    /// The server on this Mac still ends the work of its last start.
    Ending,
    Waking,
    Ready,
    Slow,
    Offline {
        reason: String,
    },
    UpdateNeeded,
}

pub const NEEDS_UPDATE: &str = "Server aktualisieren";
/// Error of an attempt that "Abbrechen", `close` or a newer connect replaced.
pub const CANCELLED: &str = "Die Verbindung wurde abgebrochen";

/// Boots the private VM; returns early with `CANCELLED` once the check says so.
type StartVm = fn(&dyn Fn() -> bool) -> Result<(), String>;

type Observer = Box<dyn Fn(&Phase) + Send + Sync>;

pub struct Manager {
    shared: Arc<Shared>,
}

impl Settings {
    /// The server straight on this Mac.
    pub fn native(port: u16) -> Self {
        Self {
            kind: Kind::Native,
            target: host::TARGET.into(),
            remote_port: port,
            ssh_port: None,
            app_key: false,
        }
    }
}

impl Settings {
    /// What the user calls this server, for the pages of the server: they only see the tunnel. The address
    /// or SSH name as it was typed, without the account; none for a server on this Mac.
    pub fn shown(&self) -> serde_json::Value {
        match self.kind {
            Kind::Local | Kind::Native => serde_json::json!({"onThisMac": true}),
            Kind::New | Kind::Own => {
                let address = self.target.rsplit('@').next().unwrap_or_default();
                serde_json::json!({"onThisMac": false, "address": address})
            }
        }
    }
}

/// State shared with the watcher thread (`watch`).
struct Shared {
    pending_update: Mutex<Option<Settings>>,
    phase: Mutex<Phase>,
    observer: std::sync::OnceLock<Observer>,
    tunnel: Mutex<Option<Tunnel>>,
    /// Local tunnel port, 0 while disconnected. Shared with the navigation guard.
    port: Arc<AtomicU16>,
    /// The server's login key (ADR 35), looked up with every new tunnel (`find_login`). In memory
    /// and, when the user pasted it, in the keychain: a file here could be read by every command
    /// an Orbi runs on this Mac.
    login: Mutex<Option<String>>,
    keys: Box<dyn Keys>,
    /// Bumped by every new connect, by `close` and by `cancel`. A tunnel that was started
    /// under an older number is dropped instead of stored (see `install`).
    generation: AtomicU64,
    /// Every `ssh` that carries a tunnel holds a clone, also while it starts (see `quit`).
    ssh_alive: Arc<()>,
    /// The `ssh` program; tests put a fake one here.
    ssh: OsString,
    /// The `-R` value for the Mac bridge, if available.
    mac: fn() -> Option<String>,
    /// `lima::start`; tests put a fake one here.
    start_vm: StartVm,
    /// `lima::stop`: another way took over, or the app ends.
    stop_vm: fn(),
    /// The server straight on this Mac.
    host: Result<Host, String>,
}

/// A tunnel whose `ssh`, or the server on this Mac, exited by itself.
struct Lost {
    settings: Settings,
    local_port: u16,
    generation: u64,
    uptime: Duration,
}

/// A server on this Mac that ran this long is not in a crash loop.
const STABLE: Duration = Duration::from_secs(60);
/// The first start of a new version may have to convert a large database.
const HOST_START: Duration = Duration::from_secs(120);

/// `quit` waits this long for an `ssh` that is still starting; the attempt looks every 150 ms.
const QUIT_SSH: Duration = Duration::from_secs(2);

/// The watcher checks the tunnel this often.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// This much more time on the wall than on the clock that stands still in sleep: the Mac slept.
const NAP: Duration = Duration::from_secs(10);
/// How long `/healthz` may take on this Mac.
const NEAR: Duration = Duration::from_millis(500);
/// And through `ssh`: each request takes the way to the server and back twice.
const FAR: Duration = Duration::from_secs(3);
/// Waits before each restart attempt; the last one repeats.
const RESTART_BACKOFF: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];

impl Manager {
    pub fn new() -> Self {
        Self::with_all(
            "ssh".into(),
            mac_forward,
            crate::lima::start,
            Box::new(Keychain),
            Host::bundled(),
        )
    }

    fn with_all(
        ssh: OsString,
        mac: fn() -> Option<String>,
        start_vm: StartVm,
        keys: Box<dyn Keys>,
        host: Result<Host, String>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                pending_update: Mutex::default(),
                phase: Mutex::default(),
                observer: Default::default(),
                tunnel: Mutex::new(None),
                port: Arc::new(AtomicU16::new(0)),
                login: Mutex::default(),
                keys,
                generation: AtomicU64::new(0),
                ssh_alive: Arc::default(),
                ssh,
                mac,
                start_vm,
                stop_vm: crate::lima::stop,
                host,
            }),
        }
    }

    pub fn observe(&self, observer: impl Fn(&Phase) + Send + Sync + 'static) {
        let _ = self.shared.observer.set(Box::new(observer));
    }

    /// Why the server has no Mac access over the current tunnel, if it has none.
    pub fn mac_error(&self) -> Option<String> {
        self.shared.lock().ok()?.as_ref()?.mac_error.clone()
    }

    /// The current tunnel port as seen by the command and navigation guards.
    pub fn port_handle(&self) -> Arc<AtomicU16> {
        self.shared.port.clone()
    }

    pub fn port(&self) -> Option<u16> {
        current_port(&self.shared.port)
    }

    /// The login key of the connected server; `None` for a server that has none or did not let
    /// this SSH user read it. Then its page asks for it, and `adopt` gets what the user pasted.
    pub fn login(&self) -> Option<String> {
        self.shared.login.lock().ok()?.clone()
    }

    /// Takes over the key the window signed in with, when the app does not have it: from now on
    /// and, through the keychain, after the next start.
    pub fn adopt(&self, key: &str) {
        if self.login().as_deref() == Some(key) {
            return;
        }
        let Ok(Some((settings, port))) = self.shared.lock().map(|current| {
            let tunnel = current.as_ref()?;
            Some((tunnel.settings.clone(), tunnel.local_port))
        }) else {
            return;
        };
        if !KeyCheck::ask(port).is_some_and(|check| check.accepts(key)) {
            return;
        }
        {
            let Ok(current) = self.shared.lock() else {
                return;
            };
            // The user may have moved on to another server meanwhile.
            if current.as_ref().is_none_or(|t| t.settings != settings) {
                return;
            }
            if let Ok(mut login) = self.shared.login.lock() {
                *login = Some(key.to_string());
            }
        }
        if let Err(error) = self.shared.keys.write(&account(&settings), key) {
            eprintln!("The app must ask for the key again after the next start: {error}");
        }
    }

    pub fn settings(&self) -> Result<Option<Settings>, String> {
        let path = config_path()?;
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| format!("Die gespeicherte Verbindung ist ungültig: {error}"))
    }

    pub fn connect(&self, target: &str, remote_port: u16) -> Result<String, String> {
        let target = validate_target(target)?;
        // A server set up by the app keeps its SSH port and key when reconnecting, even
        // after another server became the saved connection.
        let saved = self
            .settings()
            .ok()
            .flatten()
            .filter(|saved| saved.target == target)
            .or_else(|| known_server(&load_servers(), &target).cloned());
        if let Some(native) = saved.as_ref().filter(|saved| saved.kind == Kind::Native) {
            return self.connect_with(native.clone());
        }
        self.connect_with(Settings {
            kind: saved.as_ref().map_or(Kind::Own, |s| s.kind),
            target,
            remote_port,
            ssh_port: saved.as_ref().and_then(|saved| saved.ssh_port),
            app_key: saved.is_some_and(|saved| saved.app_key),
        })
    }

    pub fn connect_with(&self, settings: Settings) -> Result<String, String> {
        self.connect_checked(settings, None)
    }

    /// Connects after a server update, unless a cancel or another connect voided `ticket`
    /// (from `update_ticket`) meanwhile. Check and takeover are one step.
    pub fn connect_after_update(&self, settings: Settings, ticket: u64) -> Result<String, String> {
        self.connect_checked(settings, Some(ticket))
    }

    fn connect_checked(&self, settings: Settings, ticket: Option<u64>) -> Result<String, String> {
        if settings.remote_port == 0 {
            return Err("Der Server-Port muss zwischen 1 und 65535 liegen".into());
        }
        let generation = {
            let mut current = self.shared.lock()?;
            if ticket.is_none()
                && let Some(tunnel) = current.as_ref()
                && tunnel.settings == settings
                && tunnel.healthy()
            {
                return Ok(tunnel.url());
            }
            // Under the pending lock, like `cancel`: a cancel lands either before (the
            // ticket no longer matches) or after (it cancels this attempt).
            let mut pending = self.shared.pending_update.lock().unwrap();
            let generation = match ticket {
                // Cancels a connect that is still starting; the newest one wins.
                None => self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1,
                Some(ticket) => {
                    if pending.as_ref() != Some(&settings) {
                        return Err(CANCELLED.into());
                    }
                    self.shared
                        .generation
                        .compare_exchange(ticket, ticket + 1, Ordering::SeqCst, Ordering::SeqCst)
                        .map_err(|_| CANCELLED.to_string())?
                        + 1
                }
            };
            *pending = None;
            drop(pending);
            self.shared.port.store(0, Ordering::SeqCst);
            *current = None;
            generation
        };
        // Started without the lock, so `close` and `cancel` never wait for it.
        if settings.kind == Kind::Local {
            self.shared.transition(generation, Phase::StartingVm);
            (self.shared.start_vm)(&|| !self.shared.is_current(generation)).inspect_err(
                |reason| {
                    self.shared.transition(
                        generation,
                        Phase::Offline {
                            reason: reason.clone(),
                        },
                    )
                },
            )?;
        }
        self.shared.transition(generation, Phase::Connecting);
        let tunnel = Tunnel::start(&self.shared, generation, settings.clone(), wish(&settings))
            .inspect_err(|error| {
                if error == NEEDS_UPDATE {
                    self.shared.request_update(generation, &settings);
                } else {
                    self.shared.transition(
                        generation,
                        Phase::Offline {
                            reason: error.clone(),
                        },
                    );
                }
            })?;
        // Not `settings`: the server on this Mac may have needed another port.
        let started = tunnel.settings.clone();
        self.shared.install(tunnel, generation, Some(&started))
    }

    /// "Auf diesem Mac": checks the Mac, makes the folders and starts the server there. A port it had
    /// before stays, so the window finds what the page kept.
    pub fn setup_native(&self, report: &dyn Fn(serde_json::Value)) -> Result<String, String> {
        self.shared.host()?.setup(report)?;
        let saved = self.settings().ok().flatten();
        let known = saved
            .filter(|saved| saved.kind == Kind::Native)
            .or_else(|| known_server(&load_servers(), host::TARGET).cloned())
            .map_or(host::FIRST_PORT, |saved| saved.remote_port);
        // Whether it is free shows only once a server of an earlier start has ended (`Host::start`).
        self.connect_with(Settings::native(known))
    }

    /// Whether this app brings the server for this Mac; else the setup must not offer that way.
    pub fn brings_native(&self) -> bool {
        self.shared.host().and_then(Host::bundled_server).is_ok()
    }

    /// The folder of a server on this Mac is closed before the bridge answers anybody, also when the
    /// saved server is another one.
    pub fn protect_own_folder(&self) {
        let saved = self.settings().ok().flatten();
        let native = saved.is_some_and(|saved| saved.kind == Kind::Native);
        crate::bridge::trust(0, native, self.shared.own_folder());
    }

    /// `close` for the end of the app: gives an `ssh` that is still starting and a server on this Mac
    /// a moment to end. Without the app, that `ssh` would keep the local port.
    pub fn quit(&self) {
        let _ = self.close();
        (self.shared.stop_vm)();
        let deadline = Instant::now() + QUIT_SSH;
        while Arc::strong_count(&self.shared.ssh_alive) > 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if let Ok(host) = &self.shared.host {
            host.settle(host::QUIT_STOP);
        }
    }

    /// Deletes the server on this Mac with all its data, after the user confirmed it.
    pub fn remove_native(&self) -> Result<(), String> {
        self.close()?;
        self.shared.host()?.remove()
    }

    /// The version the connected server says it has.
    pub fn server_version(&self) -> Option<String> {
        let body = get(self.port()?, "/healthz", FAR, &|| true)?;
        let health: serde_json::Value = serde_json::from_str(&body).ok()?;
        health["version"].as_str().map(str::to_owned)
    }

    pub fn pending_update(&self) -> Option<Settings> {
        self.shared.pending_update.lock().unwrap().clone()
    }

    /// The pending update and the attempt it belongs to. Any cancel or new connect voids
    /// the ticket (see `is_current` and `connect_after_update`).
    pub fn update_ticket(&self) -> Option<(Settings, u64)> {
        let pending = self.shared.pending_update.lock().unwrap();
        let generation = self.shared.generation.load(Ordering::SeqCst);
        pending.clone().map(|settings| (settings, generation))
    }

    pub fn is_current(&self, ticket: u64) -> bool {
        self.shared.is_current(ticket)
    }

    /// Saves the connection, so the app (and the setup window) find it again.
    pub fn remember(&self, settings: &Settings) -> Result<(), String> {
        persist(settings)
    }

    /// The local port of the connected server, and its earlier ones where unsent texts still lie.
    pub fn uncopied(&self) -> Option<(u16, Vec<u16>)> {
        let (server, port) = self.home()?;
        Some((port, origin::uncopied(&ports_path().ok()?, &server)))
    }

    /// The texts of `old` are on the present port.
    pub fn copied(&self, old: u16) {
        if let (Some((server, _)), Ok(path)) = (self.home(), ports_path()) {
            origin::copied(&path, &server, old);
        }
    }

    fn home(&self) -> Option<(String, u16)> {
        let current = self.shared.lock().ok()?;
        let tunnel = current.as_ref()?;
        Some((resident(&tunnel.settings), tunnel.local_port))
    }

    /// Closes the tunnel but keeps the saved settings, so the setup window can prefill them.
    pub fn close(&self) -> Result<(), String> {
        let mut current = self.shared.lock()?;
        self.cancel();
        self.shared.port.store(0, Ordering::SeqCst);
        *current = None;
        Ok(())
    }

    /// "Abbrechen" while connecting: a tunnel that is still starting is dropped, not saved.
    pub fn cancel(&self) {
        let mut pending = self.shared.pending_update.lock().unwrap();
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        *pending = None;
    }

    /// Starts a thread that brings the tunnel back when `ssh` exits by itself (Mac sleep,
    /// Wi-Fi change). `on_url` gets the new address if the local port had to change.
    pub fn watch(&self, on_url: impl Fn(&str) + Send + 'static) {
        let shared = self.shared.clone();
        thread::spawn(move || supervise(&shared, WATCH_INTERVAL, &RESTART_BACKOFF, on_url));
    }
}

impl Shared {
    fn host(&self) -> Result<&Host, String> {
        self.host.as_ref().map_err(String::clone)
    }

    /// Where the server on this Mac keeps its data, whether this app uses it or not.
    fn own_folder(&self) -> Option<PathBuf> {
        Some(self.host.as_ref().ok()?.root().to_path_buf())
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    /// Keep the exact target for the setup page, including after a watcher reconnect.
    fn request_update(&self, generation: u64, settings: &Settings) -> bool {
        let mut pending = self.pending_update.lock().unwrap();
        if self.generation.load(Ordering::SeqCst) != generation {
            return false;
        }
        *pending = Some(settings.clone());
        drop(pending);
        self.transition(generation, Phase::UpdateNeeded);
        self.generation.load(Ordering::SeqCst) == generation
    }

    fn transition(&self, generation: u64, next: Phase) {
        let mut current = self.phase.lock().unwrap();
        if self.generation.load(Ordering::SeqCst) != generation || *current == next {
            return;
        }
        *current = next;
        if let Some(observer) = self.observer.get() {
            observer(&current);
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Tunnel>>, String> {
        self.tunnel
            .lock()
            .map_err(|_| "Die Verbindung ist gerade belegt".to_string())
    }

    /// Stores a started tunnel and its port, unless `close`, `cancel` or a newer connect
    /// happened meanwhile; then the tunnel is dropped and nothing is saved.
    fn install(
        &self,
        tunnel: Tunnel,
        generation: u64,
        save: Option<&Settings>,
    ) -> Result<String, String> {
        let mut current = self.lock()?;
        if self.generation.load(Ordering::SeqCst) != generation {
            return Err(CANCELLED.into());
        }
        note_port(&tunnel);
        if let Some(settings) = save {
            persist(settings)?;
        }
        // OrbitBot runs somewhere else now: the Orbis in the VM stop.
        if tunnel.settings.kind != Kind::Local {
            (self.stop_vm)();
        }
        let url = tunnel.url();
        if let Ok(mut login) = self.login.lock() {
            login.clone_from(&tunnel.login);
        }
        self.port.store(tunnel.local_port, Ordering::SeqCst);
        crate::bridge::PORT.store(tunnel.local_port, Ordering::SeqCst);
        *current = Some(tunnel);
        self.transition(generation, Phase::Ready);
        Ok(url)
    }

    /// After a sleep `ssh` may hold a connection that is long dead and notices it only much later. Ends
    /// it when nothing comes through any more, and the watcher starts it anew. A Mac that just woke up
    /// gets a few tries: its network takes a moment.
    fn end_if_silent(&self, wait: Duration) {
        let current = || {
            let tunnel = self.tunnel.lock().ok()?;
            let tunnel = tunnel.as_ref()?;
            matches!(tunnel.link, Link::Ssh { .. }).then(|| (tunnel.link.id(), tunnel.local_port))
        };
        let Some((id, port)) = current() else {
            return;
        };
        for _ in 0..3 {
            let still = || current() == Some((id, port));
            if health(port, wait, &still).is_some() || !still() {
                return;
            }
            // The server refused at once, which says nothing about the line: it may just start.
            thread::sleep(wait / 2);
        }
        if let Ok(mut tunnel) = self.tunnel.lock()
            && let Some(Tunnel {
                link: Link::Ssh { child, .. },
                ..
            }) = tunnel.as_mut()
            && child.id() == id
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Takes a tunnel whose `ssh` has exited and clears its port, so a dead port never
    /// stays authorized for app commands and navigation.
    fn take_dead(&self) -> Option<Lost> {
        let mut current = self.tunnel.lock().ok()?;
        let exited = current.as_mut()?.link.exited();
        if !exited {
            return None;
        }
        let tunnel = current.take()?;
        self.port.store(0, Ordering::SeqCst);
        Some(Lost {
            settings: tunnel.settings.clone(),
            local_port: tunnel.local_port,
            generation: self.generation.load(Ordering::SeqCst),
            uptime: tunnel.since.elapsed(),
        })
    }
}

/// Whether the Mac slept meanwhile: `Instant` stands still then, the wall clock does not. A clock that
/// was only set also counts, which costs one look at the server.
fn slept(wall: Duration, awake: Duration) -> bool {
    wall.saturating_sub(awake) >= NAP
}

fn supervise(shared: &Shared, interval: Duration, backoff: &[Duration], on_url: impl Fn(&str)) {
    let mut step = 0;
    let mut last = (SystemTime::now(), Instant::now());
    loop {
        thread::sleep(interval);
        let nap = slept(last.0.elapsed().unwrap_or_default(), last.1.elapsed());
        last = (SystemTime::now(), Instant::now());
        if nap {
            shared.end_if_silent(FAR);
        }
        let Some(lost) = shared.take_dead() else {
            continue;
        };
        let native = lost.settings.kind == Kind::Native;
        let reason = if native {
            crate::lang::t(
                "OrbitBot wurde unerwartet beendet und startet gleich neu.",
                "OrbitBot ended unexpectedly and restarts in a moment.",
            )
        } else {
            "SSH-Verbindung unterbrochen"
        };
        shared.transition(
            lost.generation,
            Phase::Offline {
                reason: reason.into(),
            },
        );
        // A server on this Mac that keeps falling over right after its start waits longer each time.
        if !native || lost.uptime >= STABLE {
            step = 0;
        }
        loop {
            thread::sleep(backoff[step.min(backoff.len() - 1)]);
            step += 1;
            // Someone closed, cancelled or connected elsewhere: not our tunnel any more.
            if shared.generation.load(Ordering::SeqCst) != lost.generation {
                break;
            }
            // The VM may have ended with its `ssh`: a crash, or out of memory.
            if lost.settings.kind == Kind::Local {
                shared.transition(lost.generation, Phase::StartingVm);
                if let Err(reason) = (shared.start_vm)(&|| !shared.is_current(lost.generation)) {
                    shared.transition(lost.generation, Phase::Offline { reason });
                    continue;
                }
            }
            // The same local port first, so the open server UI reconnects by itself.
            shared.transition(lost.generation, Phase::Connecting);
            match Tunnel::start(
                shared,
                lost.generation,
                lost.settings.clone(),
                lost.local_port,
            ) {
                Ok(tunnel) => {
                    let moved = tunnel.local_port != lost.local_port;
                    // The port of the server on this Mac stays the same over restarts of the app.
                    let save = (native && moved).then(|| tunnel.settings.clone());
                    if let Ok(url) = shared.install(tunnel, lost.generation, save.as_ref())
                        && moved
                    {
                        on_url(&url);
                    }
                    break;
                }
                Err(reason) if reason == NEEDS_UPDATE => {
                    if shared.request_update(lost.generation, &lost.settings) {
                        on_url("tauri://localhost/index.html");
                    }
                    break;
                }
                Err(reason) => shared.transition(lost.generation, Phase::Offline { reason }),
            }
        }
    }
}

/// Saves the connection and remembers servers set up by the app (their SSH port and key, or the
/// port on this Mac).
fn persist(settings: &Settings) -> Result<(), String> {
    save_json(&config_path()?, settings)?;
    if settings.app_key || settings.kind == Kind::Native {
        let mut servers = saved_servers();
        remember_server(&mut servers, settings)?;
        save_json(&servers_path()?, &servers)?;
    }
    Ok(())
}

fn ports_path() -> Result<PathBuf, String> {
    Ok(app_dir()?.join(origin::FILE))
}

/// Which server a port was given to. On this Mac there is one of each kind, and its ports may change.
fn resident(settings: &Settings) -> String {
    match settings.kind {
        Kind::Native => "native".into(),
        Kind::Local => "local".into(),
        Kind::New | Kind::Own => account(settings),
    }
}

/// The local port to try first: the one the server had last, so the page finds what it kept. The server
/// straight on this Mac has its port in its settings.
fn wish(settings: &Settings) -> u16 {
    let last = || origin::last(&ports_path().ok()?, &resident(settings));
    match settings.kind {
        Kind::Native => settings.remote_port,
        _ => last().unwrap_or(settings.remote_port),
    }
}

/// Writes down the port of a new tunnel, before its settings replace the saved ones.
fn note_port(tunnel: &Tunnel) {
    let settings = &tunnel.settings;
    let before = match settings.kind {
        Kind::Native => known_server(&load_servers(), host::TARGET).map(|saved| saved.remote_port),
        _ => Some(settings.remote_port),
    };
    match ports_path() {
        Ok(path) => origin::moved_in(&path, &resident(settings), tunnel.local_port, before),
        Err(error) => eprintln!("The local port is not written down: {error}"),
    }
}

fn servers_path() -> Result<PathBuf, String> {
    Ok(app_dir()?.join("app-servers.json"))
}

/// The entries as they are in the file. An app of another version may have written some that this
/// one does not know; they stay.
fn saved_servers() -> Vec<serde_json::Value> {
    servers_path()
        .and_then(|path| fs::read_to_string(path).map_err(|error| error.to_string()))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn readable(servers: &[serde_json::Value]) -> Vec<Settings> {
    servers
        .iter()
        .filter_map(|server| Settings::deserialize(server).ok())
        .collect()
}

fn load_servers() -> Vec<Settings> {
    readable(&saved_servers())
}

fn remember_server(
    servers: &mut Vec<serde_json::Value>,
    settings: &Settings,
) -> Result<(), String> {
    servers.retain(|server| server["target"] != settings.target.as_str());
    servers.push(serde_json::to_value(settings).map_err(|error| error.to_string())?);
    Ok(())
}

fn known_server<'a>(servers: &'a [Settings], target: &str) -> Option<&'a Settings> {
    servers.iter().find(|server| server.target == target)
}

pub fn current_port(port: &AtomicU16) -> Option<u16> {
    match port.load(Ordering::SeqCst) {
        0 => None,
        port => Some(port),
    }
}

/// The process that carries the connection.
enum Link {
    /// With its mark in `Shared::ssh_alive`, which goes after the process.
    Ssh { child: Child, _alive: Arc<()> },
    /// The server on this Mac itself. It ends by its own `Drop`.
    Host(host::Server),
}

impl Link {
    fn id(&self) -> u32 {
        match self {
            Self::Ssh { child, .. } => child.id(),
            Self::Host(server) => server.id(),
        }
    }

    fn exited(&mut self) -> bool {
        match self {
            Self::Ssh { child, .. } => child.try_wait().ok().flatten().is_some(),
            Self::Host(server) => server.exited(),
        }
    }
}

struct Tunnel {
    link: Link,
    since: Instant,
    local_port: u16,
    settings: Settings,
    /// Why this tunnel carries no Mac access, as one sentence for the settings.
    mac_error: Option<String>,
    login: Option<String>,
}

/// What the server at the other end of the tunnel says about its login key (`prove` in the server's
/// `login.rs`): which file holds it there, and a proof that tells the right key from a wrong one.
/// Several OrbitBots may run on one server, each with its own data folder and key.
struct KeyCheck {
    file: String,
    challenge: String,
    proof: String,
}

impl KeyCheck {
    /// `None` for a server from before the login key.
    fn ask(port: u16) -> Option<Self> {
        let mut bytes = [0u8; 16];
        fs::File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .ok()?;
        let challenge: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = format!("/login?challenge={challenge}");
        let body = get(port, &path, Duration::from_secs(10), &|| true)?;
        let answer: serde_json::Value = serde_json::from_str(&body).ok()?;
        Some(Self {
            file: answer["keyFile"].as_str()?.to_string(),
            proof: answer["proof"].as_str()?.to_string(),
            challenge,
        })
    }

    /// The key goes into a header and a cookie, so only the exact form counts.
    fn accepts(&self, key: &str) -> bool {
        key.len() == 64
            && key.bytes().all(|byte| byte.is_ascii_hexdigit())
            && key_proof(key, &self.challenge) == self.proof
    }

    /// The remote command that prints the key: the service user owns the file, root may read it,
    /// and an own server may allow `sudo` without a password. `None` for a path that is none.
    fn read_command(&self) -> Option<String> {
        let file = &self.file;
        let plain = file.starts_with('/')
            && file.ends_with("/login.key")
            && !file.contains(['\'', '\\'])
            && !file.chars().any(char::is_control);
        plain.then(|| format!("cat '{file}' 2>/dev/null || sudo -n cat '{file}' 2>/dev/null"))
    }
}

/// HMAC-SHA1 in hex, by macOS itself.
fn key_proof(key: &str, challenge: &str) -> String {
    #[link(name = "System")]
    unsafe extern "C" {
        fn CCHmac(
            algorithm: u32,
            key: *const u8,
            key_length: usize,
            data: *const u8,
            data_length: usize,
            mac: *mut u8,
        );
    }
    const SHA1: u32 = 0;
    let text = format!("orbitbot-login:{challenge}");
    let mut mac = [0u8; 20];
    // SAFETY: SHA-1 writes 20 bytes; both inputs come with their length.
    unsafe {
        CCHmac(
            SHA1,
            key.as_ptr(),
            key.len(),
            text.as_ptr(),
            text.len(),
            mac.as_mut_ptr(),
        )
    };
    mac.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The keychain entry of a server: two OrbitBots on one computer have two keys.
fn account(settings: &Settings) -> String {
    let ssh_port = settings.ssh_port.unwrap_or(22);
    format!("{}:{ssh_port}/{}", settings.target, settings.remote_port)
}

/// The login key of the server on `port`, once it answers: the one the app has, the one the user
/// pasted earlier, or the file on the server. Only a key the server proves is ever used.
fn find_login(shared: &Shared, generation: u64, settings: &Settings, port: u16) -> Option<String> {
    let check = KeyCheck::ask(port)?;
    let known = shared.login.lock().ok().and_then(|login| login.clone());
    let key = known
        .filter(|key| check.accepts(key))
        .or_else(|| {
            let kept = shared.keys.read(&account(settings));
            kept.filter(|key| check.accepts(key))
        })
        .or_else(|| read_login(shared, generation, settings, &check));
    if key.is_none() {
        eprintln!("The app cannot read the login key of the server; its page asks for it");
    }
    key
}

/// Reads the login key with a second SSH call. A shell that greets prints more lines around it.
fn read_login(
    shared: &Shared,
    generation: u64,
    settings: &Settings,
    check: &KeyCheck,
) -> Option<String> {
    let options = crate::provision::ssh_options(settings.ssh_port, settings.app_key).ok()?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let output = crate::provision::output_unless(
        Command::new(&shared.ssh)
            .args(options)
            .args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"])
            .args([&settings.target, &check.read_command()?])
            .stdin(Stdio::null()),
        &|| !shared.is_current(generation) || Instant::now() >= deadline,
    )
    .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| check.accepts(line))
        .map(String::from)
}

/// Root or the service account may create the socket; an older server has no folder for it.
const MAC_REFUSED: &str = "Der Server nimmt den Mac-Zugriff nicht an. Verbinde dich als root oder aktualisiere den Server.";
const NO_MAC_ID: &str =
    "Der Mac-Zugriff ließ sich nicht einrichten. Beende OrbitBot und öffne es erneut.";

impl Tunnel {
    /// Try `preferred_port` locally first and offer this Mac to the server (ADR 9).
    fn start(
        shared: &Shared,
        generation: u64,
        settings: Settings,
        preferred_port: u16,
    ) -> Result<Self, String> {
        if settings.kind == Kind::Native {
            return Self::start_host(shared, generation, preferred_port);
        }
        let mac = (shared.mac)();
        // An older server without the socket folder refuses the reverse forward; then
        // connect without it rather than not at all.
        match Self::spawn(
            shared,
            generation,
            settings.clone(),
            preferred_port,
            mac.as_deref(),
        ) {
            Err(error) if mac.is_some() && error.contains("forwarding failed") => {
                eprintln!("Mac access unavailable on this server: {error}");
                let mut tunnel = Self::spawn(shared, generation, settings, preferred_port, None)?;
                tunnel.mac_error = Some(MAC_REFUSED.into());
                Ok(tunnel)
            }
            result => result.map(|mut tunnel| {
                if mac.is_none() {
                    tunnel.mac_error = Some(NO_MAC_ID.into());
                }
                tunnel
            }),
        }
    }

    /// The server on this Mac: no SSH, the page is on its own port.
    fn start_host(shared: &Shared, generation: u64, wish: u16) -> Result<Self, String> {
        let host = shared.host()?;
        let cancelled = || !shared.is_current(generation);
        let mut wish = Some(wish);
        for _ in 0..3 {
            let server = host.start(wish, &cancelled, &|| {
                shared.transition(generation, Phase::Ending);
            })?;
            let port = server.port();
            shared.transition(generation, Phase::Connecting);
            // Before it can ask for anything: its first request must already pass.
            crate::bridge::trust(server.id(), true, shared.own_folder());
            let mut tunnel = Self {
                link: Link::Host(server),
                since: Instant::now(),
                local_port: port,
                settings: Settings::native(port),
                mac_error: None,
                login: None,
            };
            if tunnel.wait_for_host(shared, host, generation)? {
                return Ok(tunnel);
            }
            // Another program took the port in between.
            wish = None;
        }
        Err(not_started(""))
    }

    /// True once the server answers and proves with its login key that it is this one, false if it
    /// ended because its port was taken.
    fn wait_for_host(
        &mut self,
        shared: &Shared,
        host: &Host,
        generation: u64,
    ) -> Result<bool, String> {
        while self.since.elapsed() < HOST_START {
            if !shared.is_current(generation) {
                return Err(CANCELLED.into());
            }
            if self.link.exited() {
                if TcpListener::bind(("127.0.0.1", self.local_port)).is_err() {
                    return Ok(false);
                }
                let Link::Host(server) = &self.link else {
                    return Err(not_started(""));
                };
                return Err(not_started(&server.last_words()));
            }
            if let Some(phase) = health(self.local_port, NEAR, &|| true)
                && let Some(key) = host.login()
                && KeyCheck::ask(self.local_port).is_some_and(|check| check.accepts(&key))
            {
                if phase == Phase::UpdateNeeded {
                    // Both come in one app, so only a broken bundle gets here.
                    return Err(not_started(crate::lang::t(
                        "Lade die App neu herunter",
                        "Download the app again",
                    )));
                }
                self.login = Some(key);
                return Ok(true);
            }
            let waited = self.since.elapsed();
            if waited >= Duration::from_secs(15) {
                shared.transition(generation, Phase::Slow);
            } else if waited >= Duration::from_secs(5) {
                shared.transition(generation, Phase::Waking);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err(not_started(""))
    }

    fn spawn(
        shared: &Shared,
        generation: u64,
        settings: Settings,
        preferred_port: u16,
        mac: Option<&str>,
    ) -> Result<Self, String> {
        // Before the check: `quit` either sees this attempt or has already cancelled it.
        let alive = shared.ssh_alive.clone();
        if shared.generation.load(Ordering::SeqCst) != generation {
            return Err(CANCELLED.into());
        }
        let ports = ports_path();
        if let Ok(ports) = &ports {
            origin::end_left_behind(ports);
        }
        let local_port = available_port(preferred_port)?;
        let forward = format!("127.0.0.1:{local_port}:127.0.0.1:{}", settings.remote_port);
        let mut reverse = Vec::new();
        if let Some(mac) = mac {
            reverse.extend(["-R", mac]);
        }
        let mut child = Command::new(&shared.ssh)
            .args(crate::provision::ssh_options(
                settings.ssh_port,
                settings.app_key,
            )?)
            .args(reverse)
            .args([
                "-NT",
                "-L",
                &forward,
                "-o",
                "BatchMode=yes",
                "-o",
                "ExitOnForwardFailure=yes",
                "-o",
                "ConnectTimeout=10",
                "-o",
                // Another Wi-Fi without a sleep in between: noticed after half a minute.
                "ServerAliveInterval=10",
                "-o",
                "ServerAliveCountMax=3",
                &settings.target,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("SSH konnte nicht gestartet werden: {error}"))?;
        // Before the forward is up: the first request of the server must already pass.
        crate::bridge::trust(child.id(), false, shared.own_folder());
        if let Ok(ports) = &ports {
            origin::started(ports, child.id());
        }
        let started = Instant::now();
        let deadline = started + Duration::from_secs(30);
        loop {
            // Release the setup operation promptly so the user can retry immediately.
            if shared.generation.load(Ordering::SeqCst) != generation {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CANCELLED.into());
            }
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                let mut message = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut message);
                }
                let message = message.trim();
                return Err(if message.is_empty() {
                    format!("SSH-Verbindung fehlgeschlagen ({status})")
                } else {
                    format!("SSH-Verbindung fehlgeschlagen: {message}")
                });
            }
            let status = health(local_port, FAR, &|| shared.is_current(generation));
            if status == Some(Phase::UpdateNeeded) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(NEEDS_UPDATE.into());
            }
            if status == Some(Phase::Ready) {
                if let Some(mut stderr) = child.stderr.take() {
                    thread::spawn(move || {
                        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
                    });
                }
                let mut tunnel = Self {
                    link: Link::Ssh {
                        child,
                        _alive: alive,
                    },
                    since: Instant::now(),
                    local_port,
                    settings,
                    mac_error: None,
                    login: None,
                };
                tunnel.login = find_login(shared, generation, &tunnel.settings, local_port);
                return Ok(tunnel);
            }
            if started.elapsed() >= Duration::from_secs(15) {
                shared.transition(generation, Phase::Slow);
            } else if started.elapsed() >= Duration::from_secs(5) {
                shared.transition(generation, Phase::Waking);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Der Server antwortet nicht auf dem angegebenen Port".into());
            }
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn healthy(&self) -> bool {
        let wait = match self.link {
            Link::Ssh { .. } => FAR,
            Link::Host(_) => NEAR,
        };
        health(self.local_port, wait, &|| true) == Some(Phase::Ready)
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.local_port)
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // The process number may be given out again; a newer tunnel keeps its own.
        crate::bridge::distrust(self.link.id());
        if let Link::Ssh { child, .. } = &mut self.link {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Why the server on this Mac did not start. `detail` may be empty.
fn not_started(detail: &str) -> String {
    let what = crate::lang::t(
        "OrbitBot konnte auf diesem Mac nicht starten",
        "OrbitBot could not start on this Mac",
    );
    if detail.is_empty() {
        format!("{what}.")
    } else {
        format!("{what} ({detail}).")
    }
}

fn health(port: u16, timeout: Duration, wanted: &dyn Fn() -> bool) -> Option<Phase> {
    health_phase(&get(port, "/healthz", timeout, wanted)?)
}

/// The body of a small answer with status 200 through the tunnel. It has `timeout` to come, as long as
/// it is `wanted`: "Cancel" does not wait for a slow line.
fn get(port: u16, path: &str, timeout: Duration, wanted: &dyn Fn() -> bool) -> Option<String> {
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = stream.set_write_timeout(Some(timeout));
    let request =
        format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    let mut piece = [0u8; 1024];
    loop {
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => response.extend_from_slice(&piece[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => return None,
        }
        if response.len() > 8192 || Instant::now() >= deadline || !wanted() {
            return None;
        }
    }
    let response = String::from_utf8_lossy(&response);
    let (headers, body) = response.split_once("\r\n\r\n")?;
    (headers.split_whitespace().nth(1)? == "200").then(|| body.to_string())
}

fn health_phase(body: &str) -> Option<Phase> {
    let json: serde_json::Value = serde_json::from_str(body).ok()?;
    if json["ok"].as_bool() != Some(true) {
        return None;
    }
    // Legacy servers only returned {"ok":true}. An explicit fresh setup must
    // still open its own onboarding page even when no version was reported.
    let needs_update = match json.get("version") {
        None => json["setupDone"] != false,
        Some(value) => value
            .as_str()
            .and_then(version)
            .is_some_and(|server| Some(server) < version(env!("CARGO_PKG_VERSION"))),
    };
    if needs_update {
        return Some(Phase::UpdateNeeded);
    }
    Some(Phase::Ready)
}

// The health contract uses three numeric release components (x.y.z).
pub fn version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.');
    let result = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(result)
}

/// `port` if it is free locally, otherwise any free port.
fn available_port(port: u16) -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .map_err(|error| format!("Kein freier lokaler Port für den SSH-Tunnel: {error}"))?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

fn validate_target(target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty()
        || target.starts_with('-')
        || target.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Gib ein SSH-Ziel ein, zum Beispiel einen Host aus ~/.ssh/config".into());
    }
    Ok(target.to_string())
}

/// Server folder that holds the reverse-forwarded Mac bridge sockets.
pub const MAC_SOCKET_DIR: &str = "/run/orbitbot/mac";

/// `-R` value that forwards this Mac's bridge socket to the server, if the id is available.
fn mac_forward() -> Option<String> {
    let id = crate::prefs::mac_id()
        .map_err(|error| eprintln!("Mac id: {error}"))
        .ok()?;
    let bridge = app_dir().ok()?.join("bridge.sock");
    Some(reverse_spec(&id, &bridge))
}

fn reverse_spec(id: &str, bridge: &Path) -> String {
    format!("{MAC_SOCKET_DIR}/{id}.sock:{}", bridge.display())
}

/// The app's private folder: connection, SSH key, settings, sockets.
pub fn app_dir() -> Result<PathBuf, String> {
    app_dir_in(&app_home()?)
}

#[cfg(not(test))]
fn app_home() -> Result<PathBuf, String> {
    Ok(std::env::var_os("HOME")
        .ok_or("HOME is not available")?
        .into())
}

/// No test ever reaches the data of an app installed on this Mac, whatever it calls.
#[cfg(test)]
fn app_home() -> Result<PathBuf, String> {
    Ok(std::env::temp_dir().join(format!("orbitbot-home-{}", std::process::id())))
}

fn app_dir_in(home: &Path) -> Result<PathBuf, String> {
    let path = home.join("Library/Application Support/OrbitBot");
    fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    if fs::symlink_metadata(&path)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("Der App-Datenordner darf keine Verknüpfung sein.".into());
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
        .map_err(|error| error.to_string())?;
    Ok(path)
}

fn config_path() -> Result<PathBuf, String> {
    Ok(app_dir()?.join("connection.json"))
}

/// Writes a mode-0600 JSON file atomically.
pub fn save_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let mut file = crate::folder::fresh(&temporary).map_err(|error| error.to_string())?;
    serde_json::to_writer(&mut file, value).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    fs::rename(temporary, path).map_err(|error| error.to_string())
}

pub fn suggested_target() -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let text = fs::read_to_string(Path::new(&home).join(".ssh/config")).ok()?;
    let targets = ssh_targets(&text);
    targets
        .iter()
        .find(|host| host.to_lowercase().contains("orbitbot"))
        .cloned()
        .or_else(|| (targets.len() == 1).then(|| targets[0].clone()))
}

fn ssh_targets(text: &str) -> Vec<String> {
    let mut targets = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Host ") else {
            continue;
        };
        for host in rest.split_whitespace() {
            if !host.contains(['*', '?', '!']) && !targets.iter().any(|item| item == host) {
                targets.push(host.to_string());
            }
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Stands in for the keychain; clones share it, like two starts of the app.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<HashMap<String, String>>>);

    impl Keys for Kept {
        fn read(&self, account: &str) -> Option<String> {
            self.0.lock().unwrap().get(account).cloned()
        }

        fn write(&self, account: &str, key: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(account.into(), key.into());
            Ok(())
        }
    }

    fn no_host() -> Result<Host, String> {
        Err("no server on this Mac in this test".into())
    }

    impl Manager {
        fn with(ssh: OsString, mac: fn() -> Option<String>) -> Self {
            Self::with_vm(ssh, mac, crate::lima::start)
        }

        fn with_vm(ssh: OsString, mac: fn() -> Option<String>, start_vm: StartVm) -> Self {
            Self::with_all(ssh, mac, start_vm, Box::new(Kept::default()), no_host())
        }
    }

    #[test]
    fn a_test_never_gets_the_folder_of_the_installed_app() {
        let real = PathBuf::from(std::env::var_os("HOME").unwrap()).join("Library");
        let dir = app_dir().unwrap();
        assert!(!dir.starts_with(real), "{}", dir.display());
        assert!(dir.starts_with(std::env::temp_dir()));
        assert_eq!(config_path().unwrap().parent(), Some(dir.as_path()));
    }

    #[test]
    fn release_comparison() {
        assert!(version("2.10.0") > version("2.9.9"));
        assert_eq!(version("unknown"), None);
        assert_eq!(
            health_phase(r#"{"ok":true,"setupDone":true,"version":"0.0.1"}"#),
            Some(Phase::UpdateNeeded)
        );
    }

    #[test]
    fn legacy_servers_need_an_update_but_fresh_onboarding_can_open() {
        for body in [r#"{"ok":true}"#, r#"{"ok":true,"setupDone":true}"#] {
            assert_eq!(health_phase(body), Some(Phase::UpdateNeeded));
        }
        assert_eq!(
            health_phase(r#"{"ok":true,"setupDone":false}"#),
            Some(Phase::Ready)
        );
        for release in [env!("CARGO_PKG_VERSION"), "100.0.0"] {
            let body =
                serde_json::json!({"ok":true,"version":release,"setupDone":false,"ready":false});
            assert_eq!(health_phase(&body.to_string()), Some(Phase::Ready));
        }
        assert_eq!(health_phase(r#"{"ok":false,"setupDone":true}"#), None);
    }

    #[test]
    fn an_update_ticket_is_void_after_cancel_and_cannot_connect() {
        // `false` stands in for ssh: a connect that gets past the check fails at once.
        let manager = Manager::with("false".into(), || None);
        let target = server("root@a", 22);
        let generation = manager.shared.generation.load(Ordering::SeqCst);
        assert!(manager.shared.request_update(generation, &target));
        let (settings, ticket) = manager.update_ticket().unwrap();
        assert_eq!((&settings, ticket), (&target, generation));
        manager.cancel();
        assert!(!manager.is_current(ticket));
        assert_eq!(
            manager
                .connect_after_update(settings, ticket)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );
        assert_eq!(manager.shared.generation.load(Ordering::SeqCst), ticket + 1);

        // A valid ticket for another target does not connect either.
        let generation = ticket + 1;
        assert!(manager.shared.request_update(generation, &target));
        let (_, ticket) = manager.update_ticket().unwrap();
        assert_eq!(
            manager
                .connect_after_update(server("root@b", 22), ticket)
                .err()
                .as_deref(),
            Some(CANCELLED)
        );

        // A valid ticket takes over: one generation further, no pending update left.
        let error = manager.connect_after_update(target, ticket).unwrap_err();
        assert!(
            error.starts_with("SSH-Verbindung fehlgeschlagen"),
            "{error}"
        );
        assert_eq!(manager.shared.generation.load(Ordering::SeqCst), ticket + 1);
        assert_eq!(manager.pending_update(), None);
    }

    #[test]
    fn cancelling_stops_a_vm_start_and_returns_at_once() {
        fn slow_vm(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !cancelled() {
                if Instant::now() >= deadline {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(CANCELLED.into())
        }
        let manager = Manager::with_vm("false".into(), || None, slow_vm);
        let local = Settings {
            kind: Kind::Local,
            ..server("root@127.0.0.1", 2222)
        };
        let started = Instant::now();
        let result = thread::scope(|scope| {
            let attempt = scope.spawn(|| manager.connect_with(local));
            while *manager.shared.phase.lock().unwrap() != Phase::StartingVm {
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "VM never started"
                );
                thread::sleep(Duration::from_millis(10));
            }
            manager.close().unwrap();
            attempt.join().unwrap()
        });
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_reconnect_starts_the_vm_again() {
        static STARTS: AtomicU64 = AtomicU64::new(0);
        fn count(_: &dyn Fn() -> bool) -> Result<(), String> {
            STARTS.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        let local = Settings {
            kind: Kind::Local,
            ..server("root@127.0.0.1", 2222)
        };
        let (manager, ..) = watch_reconnect_as(CURRENT_HEALTH, "vm", local, count);
        assert!(STARTS.load(Ordering::SeqCst) >= 1);
        manager.close().unwrap();
    }

    #[test]
    fn quitting_shuts_the_vm_down() {
        static STOPS: AtomicU64 = AtomicU64::new(0);
        let mut manager = idle();
        Arc::get_mut(&mut manager.shared).unwrap().stop_vm = || {
            STOPS.fetch_add(1, Ordering::SeqCst);
        };
        manager.quit();
        assert_eq!(STOPS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cancelled_attempts_cannot_offer_an_update_or_change_the_phase() {
        let manager = idle();
        manager.shared.transition(0, Phase::Slow);
        manager.cancel();
        assert!(!manager.shared.request_update(0, &server("root@a", 22)));
        assert_eq!(manager.pending_update(), None);
        manager.shared.transition(0, Phase::Ready);
        assert_eq!(*manager.shared.phase.lock().unwrap(), Phase::Slow);
    }

    #[test]
    fn validates_ssh_targets() {
        assert_eq!(validate_target(" my-vps ").unwrap(), "my-vps");
        assert!(validate_target("").is_err());
        assert!(validate_target("-oProxyCommand=bad").is_err());
        assert!(validate_target("host other").is_err());
    }

    #[test]
    fn app_servers_store_port_and_key() {
        let settings = Settings {
            kind: Kind::Own,
            target: "root@203.0.113.5".into(),
            remote_port: 7420,
            ssh_port: Some(2222),
            app_key: true,
        };
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(value["sshPort"], 2222);
        assert_eq!(value["appKey"], true);
        let old: Settings = serde_json::from_str(r#"{"target":"vps","remotePort":7420}"#).unwrap();
        assert_eq!(old.ssh_port, None);
        assert!(!old.app_key);
    }

    #[test]
    fn the_mac_bridge_is_forwarded_to_the_server_socket_folder() {
        let spec = reverse_spec(
            "0123456789abcdef0123456789abcdef",
            Path::new("/Users/c/Library/Application Support/OrbitBot/bridge.sock"),
        );
        assert_eq!(
            spec,
            "/run/orbitbot/mac/0123456789abcdef0123456789abcdef.sock:/Users/c/Library/Application Support/OrbitBot/bridge.sock"
        );
    }

    #[test]
    fn a_busy_port_falls_back_to_a_free_one() {
        let busy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        let chosen = available_port(port).unwrap();
        assert_ne!(chosen, port);
    }

    #[test]
    fn reads_only_literal_ssh_host_names() {
        let targets = ssh_targets("Host one my-vps\n  Host *\nHost two-*\nHost one\n");
        assert_eq!(targets, ["one", "my-vps"]);
    }

    #[test]
    fn a_server_is_shown_the_way_the_user_knows_it() {
        let shown = |kind, target: &str| {
            let settings = Settings {
                kind,
                target: target.into(),
                ..Settings::native(7420)
            };
            settings.shown()
        };
        let address = |address| serde_json::json!({"onThisMac": false, "address": address});
        assert_eq!(
            shown(Kind::New, "root@203.0.113.10"),
            address("203.0.113.10")
        );
        assert_eq!(shown(Kind::Own, "my-server"), address("my-server"));
        let here = serde_json::json!({"onThisMac": true});
        assert_eq!(shown(Kind::Local, "orbit@127.0.0.1"), here);
        assert_eq!(Settings::native(7420).shown(), here);
    }

    #[test]
    fn settings_use_the_web_ui_field_names() {
        let value = serde_json::to_value(Settings {
            kind: Kind::Own,
            target: "server".into(),
            remote_port: 7420,
            ssh_port: None,
            app_key: false,
        })
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({"target":"server","remotePort":7420,"kind":"own"})
        );
    }

    fn server(target: &str, ssh_port: u16) -> Settings {
        Settings {
            kind: Kind::New,
            target: target.into(),
            remote_port: 7420,
            ssh_port: Some(ssh_port),
            app_key: true,
        }
    }

    #[test]
    fn every_app_server_keeps_its_own_port_and_key() {
        let mut servers = Vec::new();
        remember_server(&mut servers, &server("root@a", 22)).unwrap();
        remember_server(&mut servers, &server("root@b", 2222)).unwrap();
        remember_server(&mut servers, &server("root@a", 2200)).unwrap();
        let servers = readable(&servers);
        assert_eq!(servers.len(), 2);
        assert_eq!(
            known_server(&servers, "root@a").unwrap().ssh_port,
            Some(2200)
        );
        assert_eq!(
            known_server(&servers, "root@b").unwrap().ssh_port,
            Some(2222)
        );
        assert!(known_server(&servers, "root@c").is_none());
    }

    fn sleeping_tunnel(local_port: u16) -> Tunnel {
        Tunnel {
            link: Link::Ssh {
                child: Command::new("sleep").arg("30").spawn().unwrap(),
                _alive: Arc::default(),
            },
            since: Instant::now(),
            local_port,
            settings: server("root@a", 22),
            mac_error: None,
            login: None,
        }
    }

    fn idle() -> Manager {
        Manager::with("ssh".into(), || None)
    }

    #[test]
    fn cancelling_stops_the_health_wait_before_the_ssh_timeout() {
        let dir = std::env::temp_dir().join(format!("orbitbot-cancel-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("ssh");
        let started = dir.join("started");
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\nexec sleep 10\n", started.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let manager = Manager::with(script.into_os_string(), || None);
        let shared = manager.shared.clone();
        let attempt = thread::spawn(move || Tunnel::start(&shared, 0, server("root@a", 22), 0));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !started.exists() {
            assert!(Instant::now() < deadline, "fake ssh did not start");
            thread::sleep(Duration::from_millis(10));
        }
        manager.close().unwrap();
        let result = attempt.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
    }

    /// The app ends right after `quit`: an `ssh` that was just starting must be gone by then, or it
    /// keeps the local port.
    #[test]
    fn quitting_also_ends_an_ssh_that_is_still_starting() {
        let dir = std::env::temp_dir().join(format!("orbitbot-quit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("ssh");
        let started = dir.join("pid");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\necho $$ > '{0}.new'\nmv '{0}.new' '{0}'\nexec sleep 10\n",
                started.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let manager = Manager::with(script.into_os_string(), || None);
        let shared = manager.shared.clone();
        let attempt = thread::spawn(move || Tunnel::start(&shared, 0, server("root@a", 22), 0));
        wait_until("not started", || started.exists());
        let pid = fs::read_to_string(&started).unwrap();
        manager.quit();
        let alive = Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "still running after quit");
        assert_eq!(attempt.join().unwrap().err().as_deref(), Some(CANCELLED));
        fs::remove_dir_all(dir).unwrap();
    }

    /// The same numbers stand in the server's `login.rs`.
    #[test]
    fn a_key_is_told_from_another_by_the_proof_of_the_server() {
        let check = KeyCheck {
            file: "/x/login.key".into(),
            challenge: "0123456789abcdef0123456789abcdef".into(),
            proof: "d90d5273976b9eeb09c6ca30e011be45dcde1b5f".into(),
        };
        assert!(check.accepts(LOGIN));
        for bad in [OTHER, "", &LOGIN[1..], &format!("{LOGIN}\r\nX: y")] {
            assert!(!check.accepts(bad), "{bad}");
        }
        // No server gets another command into the shell of its own SSH account through the path.
        for bad in [
            "login.key",
            "/x/other",
            "/x'; id; '/login.key",
            "/x\n/login.key",
        ] {
            let check = KeyCheck {
                file: bad.into(),
                challenge: String::new(),
                proof: String::new(),
            };
            assert_eq!(check.read_command(), None, "{bad}");
        }
    }

    /// An app connected to a server that keeps `LOGIN` in `/srv/orbit two/login.key`. `ssh` stays up
    /// as the tunnel; every other call runs `body` with the remote command in `$*`.
    fn connected(name: &str, body: &str, keys: &Kept) -> Manager {
        connected_to(name, body, keys, |port| serve_health(port, CURRENT_HEALTH))
    }

    fn connected_to(
        name: &str,
        body: &str,
        keys: &Kept,
        serve: impl FnOnce(u16) + Send + 'static,
    ) -> Manager {
        connected_as(name, body, keys, (server("root@a", 22), 0), serve)
    }

    /// `to` is the server and the local port to try first.
    fn connected_as(
        name: &str,
        body: &str,
        keys: &Kept,
        to: (Settings, u16),
        serve: impl FnOnce(u16) + Send + 'static,
    ) -> Manager {
        let dir = std::env::temp_dir().join(format!("orbitbot-key-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("ssh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\ncase \"$*\" in *' -L '*) ;; *) {body}\nexit 1;; esac\n\
                 while [ \"$1\" != -L ]; do shift; done\n\
                 echo \"$2\" | cut -d: -f2 > '{dir}/port.tmp'; mv '{dir}/port.tmp' '{dir}/port'\n\
                 exec sleep 30\n",
                dir = dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let manager = Manager::with_all(
            script.into_os_string(),
            || None,
            crate::lima::start,
            Box::new(keys.clone()),
            no_host(),
        );
        let port_file = dir.join("port");
        let server_side = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !port_file.exists() {
                assert!(Instant::now() < deadline, "fake ssh did not start");
                thread::sleep(Duration::from_millis(5));
            }
            let port = fs::read_to_string(port_file).unwrap();
            serve(port.trim().parse().unwrap());
        });
        // `connect_with` saves the connection, so use `install` like it does.
        let tunnel = Tunnel::start(&manager.shared, 0, to.0, to.1).unwrap();
        manager.shared.install(tunnel, 0, None).unwrap();
        server_side.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
        manager
    }

    /// Its page keeps unsent texts under this port.
    #[test]
    fn a_server_keeps_the_local_port_it_got_over_a_restart_of_the_app() {
        // Another program has the port of the server.
        let busy = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let settings = Settings {
            remote_port: busy.local_addr().unwrap().port(),
            ..server("root@keeps", 22)
        };
        let start = |name: &str| {
            let stop = Arc::new(AtomicU64::new(0));
            let stopped = stop.clone();
            let to = (settings.clone(), wish(&settings));
            let manager = connected_as(name, "exit 1", &Kept::default(), to, move |port| {
                let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
                thread::spawn(move || {
                    for mut stream in listener.incoming().flatten() {
                        if stopped.load(Ordering::SeqCst) == 1 {
                            break;
                        }
                        let _ = stream.read(&mut [0u8; 512]);
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{CURRENT_HEALTH}");
                    }
                });
            });
            let port = manager.port().unwrap();
            assert_eq!(manager.uncopied(), Some((port, vec![settings.remote_port])));
            manager.close().unwrap();
            stop.store(1, Ordering::SeqCst);
            wait_until("the port stays taken", || {
                let _ = TcpStream::connect(("127.0.0.1", port));
                TcpListener::bind(("127.0.0.1", port)).is_ok()
            });
            port
        };
        let first = start("keeps-1");
        assert_ne!(first, settings.remote_port);
        assert_eq!(start("keeps-2"), first);
    }

    #[test]
    fn the_key_of_the_connected_server_is_read_wherever_it_lies() {
        // Another OrbitBot at the usual place has another key, and the shell greets.
        let two = format!(
            "case \"$*\" in *\"cat '/srv/orbit two/login.key'\"*) echo Willkommen; echo {LOGIN};; \
             */opt/orbitbot/data/login.key*) echo {OTHER};; esac; exit 0"
        );
        let manager = connected("two", &two, &Kept::default());
        assert_eq!(manager.login().as_deref(), Some(LOGIN));
        // A key that is not the one of this server is none, wherever it comes from.
        let kept = Kept::default();
        kept.write("root@a:22/7420", OTHER).unwrap();
        let wrong = connected("wrong", &format!("echo {OTHER}; exit 0"), &kept);
        assert_eq!(wrong.login(), None);
    }

    /// `sudo` asks for a password there: the user pastes the key once, not at every start.
    #[test]
    fn a_pasted_key_is_kept_when_the_app_cannot_read_it() {
        let kept = Kept::default();
        let manager = connected("paste", "exit 1", &kept);
        assert_eq!(manager.login(), None);
        // A cookie of something else on 127.0.0.1 is not taken.
        manager.adopt(OTHER);
        assert_eq!(manager.login(), None);
        assert!(kept.0.lock().unwrap().is_empty());
        manager.adopt(LOGIN);
        assert_eq!(manager.login().as_deref(), Some(LOGIN));
        manager.close().unwrap();
        // The next start of the app.
        let next = connected("again", "exit 1", &kept);
        assert_eq!(next.login().as_deref(), Some(LOGIN));
    }

    #[test]
    fn a_cancelled_tunnel_is_dropped_and_not_stored() {
        let manager = idle();
        let generation = manager.shared.generation.load(Ordering::SeqCst);
        manager.cancel();
        let result = manager
            .shared
            .install(sleeping_tunnel(40001), generation, None);
        assert!(result.is_err());
        assert_eq!(manager.port(), None);
        assert!(manager.shared.lock().unwrap().is_none());
    }

    #[test]
    fn close_after_a_started_tunnel_clears_the_port() {
        let manager = idle();
        let generation = manager.shared.generation.load(Ordering::SeqCst);
        manager
            .shared
            .install(sleeping_tunnel(40002), generation, None)
            .unwrap();
        assert_eq!(manager.port(), Some(40002));
        manager.close().unwrap();
        assert_eq!(manager.port(), None);
        // A start that began before `close` finishes later and must not come back.
        assert!(
            manager
                .shared
                .install(sleeping_tunnel(40003), generation, None)
                .is_err()
        );
        assert_eq!(manager.port(), None);
    }

    #[test]
    fn a_tunnel_that_exited_loses_its_port() {
        let manager = idle();
        let generation = manager.shared.generation.load(Ordering::SeqCst);
        let mut tunnel = sleeping_tunnel(40004);
        let Link::Ssh { child, .. } = &mut tunnel.link else {
            unreachable!("made by `sleeping_tunnel`");
        };
        child.kill().unwrap();
        child.wait().unwrap();
        manager.shared.install(tunnel, generation, None).unwrap();
        assert_eq!(manager.port(), Some(40004));
        let lost = manager.shared.take_dead().expect("the exit is noticed");
        assert_eq!(lost.local_port, 40004);
        assert_eq!(manager.port(), None);
        assert!(manager.shared.take_dead().is_none());
    }

    /// Answers every request on `port` after `wait` milliseconds; from 60000 on it never answers.
    fn serve_after(port: u16, wait: Arc<AtomicU64>) {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        thread::spawn(move || {
            let mut silent = Vec::new();
            for mut stream in listener.incoming().flatten() {
                let wait = wait.load(Ordering::SeqCst);
                if wait >= 60_000 {
                    silent.push(stream);
                    continue;
                }
                let _ = stream.read(&mut [0u8; 512]);
                thread::sleep(Duration::from_millis(wait));
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{CURRENT_HEALTH}");
            }
        });
    }

    #[test]
    fn a_line_with_a_long_way_still_connects() {
        let begin = Instant::now();
        let manager = connected_to("slow", "exit 1", &Kept::default(), |port| {
            serve_after(port, Arc::new(AtomicU64::new(900)));
        });
        assert!(manager.port().is_some());
        assert!(begin.elapsed() < Duration::from_secs(15));
        manager.close().unwrap();
    }

    #[test]
    fn a_connection_that_died_while_the_mac_slept_starts_anew() {
        let wait = Arc::new(AtomicU64::new(0));
        let serve = wait.clone();
        let manager = connected_to("nap", "exit 1", &Kept::default(), move |port| {
            serve_after(port, serve);
        });
        let port = manager.port();
        manager.shared.end_if_silent(Duration::from_millis(300));
        assert!(manager.shared.take_dead().is_none(), "it answers");
        assert_eq!(manager.port(), port);
        // `ssh` still runs, and nothing comes through any more.
        wait.store(60_000, Ordering::SeqCst);
        assert!(manager.shared.take_dead().is_none());
        manager.shared.end_if_silent(Duration::from_millis(300));
        assert!(manager.shared.take_dead().is_some());
        assert_eq!(manager.port(), None);
    }

    #[test]
    fn only_a_gap_of_the_wall_clock_is_a_sleep() {
        let second = Duration::from_secs(1);
        assert!(!slept(second, second));
        // The watcher waited for a server, or the Mac was busy: both clocks went on.
        assert!(!slept(second * 90, second * 90));
        assert!(!slept(second * 3, second));
        assert!(slept(second * 60, second));
    }

    /// Answers `/healthz` and proves `LOGIN` on `port` like the server does.
    fn serve_health(port: u16, health: &'static str) {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buffer = [0u8; 512];
                let size = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..size]).into_owned();
                let challenge = request
                    .strip_prefix("GET /login?challenge=")
                    .and_then(|rest| rest.split(' ').next());
                let body = challenge.map_or(health.to_string(), |challenge| {
                    let proof = key_proof(LOGIN, challenge);
                    serde_json::json!({"keyFile": "/srv/orbit two/login.key", "proof": proof})
                        .to_string()
                });
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
    }

    #[test]
    fn the_watcher_starts_ssh_again_after_it_exits() {
        let (manager, url, second) = watch_reconnect(CURRENT_HEALTH, "current");
        assert_eq!(manager.port(), Some(second));
        assert_eq!(url, format!("http://127.0.0.1:{second}/"));
        assert_eq!(manager.login().as_deref(), Some(LOGIN));
        manager.close().unwrap();
        assert_eq!(manager.port(), None);
    }

    #[test]
    fn watcher_keeps_the_update_target_until_the_user_changes_servers() {
        let (manager, url, _) = watch_reconnect(r#"{"ok":true}"#, "legacy");
        assert_eq!(url, "tauri://localhost/index.html");
        assert_eq!(manager.port(), None);
        assert_eq!(manager.pending_update(), Some(server("root@a", 2200)));
        assert_eq!(*manager.shared.phase.lock().unwrap(), Phase::UpdateNeeded);
        manager.close().unwrap();
        assert_eq!(manager.pending_update(), None);
    }

    #[test]
    fn a_refused_mac_forward_keeps_its_reason_with_the_tunnel() {
        let dir = std::env::temp_dir().join(format!("orbitbot-mac-fw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Fake `ssh`: the server refuses `-R` while the file `refuse` exists.
        let script = dir.join("ssh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = -R ] && [ -e '{dir}/refuse' ]; then\n\
                 echo 'Error: remote port forwarding failed for listen path /x.sock' >&2; exit 255; fi; done\n\
                 while [ \"$1\" != -L ]; do shift; done\necho \"$2\" | cut -d: -f2 > '{dir}/port'\nexec sleep 30\n",
                dir = dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let manager = Manager::with(script.into_os_string(), || Some("/x.sock:/y.sock".into()));
        let port_file = dir.join("port");
        for refused in [true, false] {
            let _ = fs::remove_file(&port_file);
            if refused {
                fs::write(dir.join("refuse"), "").unwrap();
            } else {
                fs::remove_file(dir.join("refuse")).unwrap();
            }
            let shared = manager.shared.clone();
            let generation = shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
            let attempt =
                thread::spawn(move || Tunnel::start(&shared, generation, server("root@a", 22), 0));
            let deadline = Instant::now() + Duration::from_secs(10);
            let port = loop {
                if let Ok(Ok(port)) = fs::read_to_string(&port_file).map(|t| t.trim().parse()) {
                    break port;
                }
                assert!(Instant::now() < deadline, "no tunnel");
                thread::sleep(Duration::from_millis(5));
            };
            serve_health(port, CURRENT_HEALTH);
            let tunnel = attempt.join().unwrap().unwrap();
            manager.shared.install(tunnel, generation, None).unwrap();
            assert_eq!(
                manager.mac_error().is_some(),
                refused,
                "{:?}",
                manager.mac_error()
            );
        }
        manager.close().unwrap();
        assert_eq!(manager.mac_error(), None);
        fs::remove_dir_all(dir).unwrap();
    }

    const CURRENT_HEALTH: &str = concat!(
        r#"{"ok":true,"version":""#,
        env!("CARGO_PKG_VERSION"),
        r#""}"#
    );

    const LOGIN: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const OTHER: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

    fn watch_reconnect(second_health: &'static str, name: &str) -> (Manager, String, u16) {
        watch_reconnect_as(
            second_health,
            name,
            server("root@a", 2200),
            crate::lima::start,
        )
    }

    fn watch_reconnect_as(
        second_health: &'static str,
        name: &str,
        settings: Settings,
        start_vm: StartVm,
    ) -> (Manager, String, u16) {
        let dir =
            std::env::temp_dir().join(format!("orbitbot-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Fake `ssh`: records the local port of `-L`, the first run ends after a moment,
        // later runs stay up.
        let script = dir.join("ssh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\ncase \"$*\" in *login.key*) echo '{key}'; exit 0;; esac\n\
                 while [ \"$1\" != -L ]; do shift; done\n\
                 echo \"$2\" | cut -d: -f2 >> '{dir}/runs'\n\
                 if [ \"$(wc -l < '{dir}/runs')\" -le 1 ]; then sleep 1; exit 0; fi\n\
                 exec sleep 30\n",
                key = LOGIN,
                dir = dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

        let manager = Manager::with_vm(script.into_os_string(), || None, start_vm);
        let runs = dir.join("runs");
        let ports = move || -> Vec<u16> {
            fs::read_to_string(&runs)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect()
        };
        // The "server" listens on each port the fake ssh reports.
        let serve_new_ports = {
            let ports = ports.clone();
            thread::spawn(move || {
                let mut served = 0;
                while served < 2 {
                    let all = ports();
                    if all.len() > served {
                        serve_health(
                            all[served],
                            if served == 0 {
                                CURRENT_HEALTH
                            } else {
                                second_health
                            },
                        );
                        served += 1;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            })
        };
        let moved = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = moved.clone();
        let shared = manager.shared.clone();
        thread::spawn(move || {
            supervise(
                &shared,
                Duration::from_millis(20),
                &[Duration::from_millis(50)],
                move |url| seen.lock().unwrap().push(url.to_string()),
            )
        });

        // `connect_with` saves the connection, so use `install` like it does.
        let generation = manager.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let tunnel = Tunnel::start(&manager.shared, generation, settings, 0).unwrap();
        let first = tunnel.local_port;
        manager.shared.install(tunnel, generation, None).unwrap();
        assert_eq!(manager.port(), Some(first));

        let deadline = Instant::now() + Duration::from_secs(10);
        while moved.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "no second tunnel: {:?}", ports());
            thread::sleep(Duration::from_millis(20));
        }
        serve_new_ports.join().unwrap();
        let second = ports()[1];
        let url = moved.lock().unwrap().pop().unwrap();
        let _ = fs::remove_dir_all(&dir);
        (manager, url, second)
    }

    /// A server for `host.rs` in Perl, which every Mac has: `/healthz` and the proof of its key.
    const SERVER: &str = r#"
use strict; use IO::Socket::INET; use Digest::SHA qw(hmac_sha1_hex);
my ($data, $key) = ($ENV{DATA_DIR}, "KEY");
open(my $file, ">", "$data/login.key") or die; print $file "$key\n"; close $file;
open(my $starts, ">>", "$data/starts") or die; print $starts "$$\n"; close $starts;
my $listener = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => $ENV{PORT},
    Listen => 5, ReuseAddr => 1) or die "bind: $!";
$SIG{TERM} = sub { open(my $end, ">", "$data/clean"); exit 0 };
my $answers = 0;
while (my $client = $listener->accept) {
    my $line = <$client>;
    my $body = '{"ok":true,"version":"VERSION"}';
    if ($line =~ /challenge=(\w+)/) {
        $body = sprintf '{"keyFile":"%s/login.key","proof":"%s"}', $data,
            hmac_sha1_hex("orbitbot-login:$1", $key);
        $answers++;
    }
    print $client "HTTP/1.1 200 OK\r\n\r\n$body"; close $client;
    exit 1 if -e "$data/fall" && $answers;
}
"#;

    /// An app whose server on this Mac is `SERVER`; `before` runs first, in the shell.
    fn native(name: &str, before: &str) -> (PathBuf, Manager) {
        let body = format!("{before}\nexec /usr/bin/perl \"$0.pl\"");
        let (dir, host) = host::tests::fake(name, &body);
        let script = SERVER
            .replace("KEY", LOGIN)
            .replace("VERSION", env!("CARGO_PKG_VERSION"));
        fs::write(dir.join("bin/orbitbotd.pl"), script).unwrap();
        let manager = Manager::with_all(
            "false".into(),
            || None,
            crate::lima::start,
            Box::new(Kept::default()),
            Ok(host),
        );
        (dir, manager)
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Not `free_port`: tests side by side would all get the same one.
    fn any_port() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    /// `connect_with` saves the connection, so use `install` like it does.
    fn start_native(manager: &Manager) -> u16 {
        let port = any_port();
        let tunnel = Tunnel::start(&manager.shared, 0, Settings::native(port), port).unwrap();
        let port = tunnel.local_port;
        manager.shared.install(tunnel, 0, None).unwrap();
        port
    }

    fn watch_native(manager: &Manager, backoff: Vec<Duration>) {
        let shared = manager.shared.clone();
        thread::spawn(move || supervise(&shared, Duration::from_millis(10), &backoff, |_| ()));
    }

    #[test]
    fn the_server_on_this_mac_starts_comes_back_after_a_crash_and_ends_cleanly() {
        let (dir, manager) = native("native", "");
        let data = dir.join("home/.orbitbot-mac/data");
        let port = start_native(&manager);
        assert_eq!(manager.port(), Some(port));
        assert_eq!(manager.login().as_deref(), Some(LOGIN));
        assert_eq!(manager.mac_error(), None);
        let starts = || -> Vec<String> {
            let text = fs::read_to_string(data.join("starts")).unwrap_or_default();
            text.lines().map(String::from).collect()
        };
        watch_native(&manager, vec![Duration::from_millis(20)]);
        let crash = Command::new("/bin/kill")
            .args(["-9", &starts()[0]])
            .status();
        assert!(crash.unwrap().success());
        wait_until("not started again", || {
            starts().len() == 2 && manager.port().is_some()
        });
        assert_eq!(manager.port(), Some(port), "the page stays where it is");
        assert!(!data.join("clean").exists());
        manager.quit();
        assert_eq!(manager.port(), None);
        assert!(
            data.join("clean").exists(),
            "quitting asks the server to end"
        );
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_that_keeps_falling_over_waits_longer_each_time() {
        let (dir, manager) = native("loop", "touch \"$DATA_DIR/fall\"");
        start_native(&manager);
        let backoff = vec![
            Duration::from_millis(10),
            Duration::from_millis(20),
            Duration::from_secs(60),
        ];
        watch_native(&manager, backoff);
        let starts = || {
            fs::read_to_string(dir.join("home/.orbitbot-mac/data/starts"))
                .unwrap()
                .lines()
                .count()
        };
        wait_until("not started again", || starts() == 3);
        thread::sleep(Duration::from_secs(2));
        assert_eq!(starts(), 3, "the pause did not grow");
        manager.quit();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Between the look for a free port and the start another program can take it.
    #[test]
    fn another_program_on_the_port_is_not_mistaken_for_the_server() {
        let (dir, manager) = native(
            "port",
            "if [ ! -e \"$DATA_DIR/first\" ]; then echo $PORT > \"$DATA_DIR/part\"; mv \"$DATA_DIR/part\" \"$DATA_DIR/first\"\n\
             while [ ! -e \"$DATA_DIR/taken\" ]; do sleep 0.02; done; sleep 0.3; exit 1; fi",
        );
        let data = dir.join("home/.orbitbot-mac/data");
        let other = {
            let data = data.clone();
            thread::spawn(move || {
                wait_until("no first start", || data.join("first").exists());
                let port = fs::read_to_string(data.join("first")).unwrap();
                let port = port.trim().parse().unwrap();
                // It even looks healthy, and an old key lies in the folder.
                fs::write(data.join("login.key"), OTHER).unwrap();
                serve_health(port, CURRENT_HEALTH);
                fs::write(data.join("taken"), "").unwrap();
                port
            })
        };
        let port = start_native(&manager);
        assert_ne!(port, other.join().unwrap());
        assert_eq!(manager.login().as_deref(), Some(LOGIN));
        // The new port is what gets saved for the next start.
        let tunnel = manager.shared.lock().unwrap();
        assert_eq!(tunnel.as_ref().unwrap().settings, Settings::native(port));
        drop(tunnel);
        manager.quit();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_or_cancelled_start_on_this_mac_ends_at_once() {
        let (dir, manager) = native("fails", "echo 'database: broken' >&2; exit 1");
        let port = any_port();
        let error = Tunnel::start(&manager.shared, 0, Settings::native(port), port).err();
        assert!(
            error.as_ref().unwrap().contains("database: broken"),
            "{error:?}"
        );
        fs::remove_dir_all(dir).unwrap();

        let (dir, manager) = native("slow", "touch \"$DATA_DIR/up\"; sleep 20");
        let shared = manager.shared.clone();
        let attempt =
            thread::spawn(move || Tunnel::start(&shared, 0, Settings::native(port), port).err());
        let up = dir.join("home/.orbitbot-mac/data/up");
        wait_until("not started", || up.exists());
        let started = Instant::now();
        manager.close().unwrap();
        assert_eq!(attempt.join().unwrap().as_deref(), Some(CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(2));
        manager.quit();
        fs::remove_dir_all(dir).unwrap();
    }

    /// The app ends right after `quit`: a server that was just starting must be gone by then.
    #[test]
    fn quitting_also_ends_a_server_that_is_still_starting() {
        let (dir, manager) = native(
            "early",
            "trap 'touch \"$DATA_DIR/clean\"; exit' TERM; touch \"$DATA_DIR/up\"\n\
             while :; do sleep 0.02; done",
        );
        let shared = manager.shared.clone();
        let port = any_port();
        let attempt =
            thread::spawn(move || Tunnel::start(&shared, 0, Settings::native(port), port).err());
        let data = dir.join("home/.orbitbot-mac/data");
        wait_until("not started", || data.join("up").exists());
        manager.quit();
        assert!(data.join("clean").exists(), "still running after quit");
        assert_eq!(attempt.join().unwrap().as_deref(), Some(CANCELLED));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_connection_on_this_mac_is_saved_with_its_port() {
        let native = Settings::native(7431);
        let value = serde_json::to_value(&native).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"target": "this-mac", "remotePort": 7431, "kind": "native"})
        );
        assert_eq!(serde_json::from_value::<Settings>(value).unwrap(), native);
        assert!(validate_target(host::TARGET).is_ok());
        // Another server in between does not cost it its port.
        let mut servers = vec![serde_json::to_value(server("root@a", 22)).unwrap()];
        remember_server(&mut servers, &native).unwrap();
        assert_eq!(
            known_server(&readable(&servers), host::TARGET),
            Some(&native)
        );
    }

    /// By hand, with the real program:
    /// `ORBITBOTD=…/orbitbotd cargo test real_server -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a built orbitbotd"]
    fn the_real_server_runs_on_this_mac() {
        let program = std::env::var_os("ORBITBOTD").expect("ORBITBOTD");
        let (dir, _) = host::tests::fake("real", "");
        fs::remove_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("bin/share")).unwrap();
        let program = PathBuf::from(program);
        for name in ["orbitbotd", "botctl"] {
            fs::copy(program.with_file_name(name), dir.join("bin").join(name)).unwrap();
        }
        let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/prompts");
        std::os::unix::fs::symlink(prompts, dir.join("bin/share/prompts")).unwrap();
        let computer = if std::env::var_os("COMPUTER_MAC").is_some() {
            "mac"
        } else {
            "local"
        };
        let root = dir.join("home/.orbitbot-mac");
        let host = Host::new(root.clone(), dir.join("bin"), dir.clone(), computer);
        let manager = Manager::with_all(
            "false".into(),
            || None,
            crate::lima::start,
            Box::new(Kept::default()),
            Ok(host),
        );
        // The real bridge in the test's folder: the server has to pass its check of the process.
        let listener = std::os::unix::net::UnixListener::bind(dir.join("bridge.sock")).unwrap();
        let log = dir.clone();
        thread::spawn(move || crate::bridge::serve(&listener, &log));

        let started = Instant::now();
        let port = start_native(&manager);
        println!("ready after {:?} on port {port}", started.elapsed());
        let login = manager.login().unwrap();
        let ask = |path: &str, key: Option<&str>| {
            let mut curl = Command::new("/usr/bin/curl");
            curl.args(["-s", "-m", "10", "-w", " %{http_code}"]);
            if let Some(key) = key {
                curl.args(["-b", &format!("orbitbot_login={key}")]);
            }
            let output = curl.arg(format!("http://127.0.0.1:{port}{path}")).output();
            String::from_utf8(output.unwrap().stdout).unwrap()
        };
        println!("healthz: {}", ask("/healthz", None));
        // The same way in as with every other server: without the key nothing, with it the page.
        assert!(ask("/api/state", None).ends_with(" 401"));
        assert!(ask("/api/state", Some(&login)).ends_with(" 200"));
        assert!(ask("/", Some(&login)).contains("<html"));
        let mac = ask("/api/mac", Some(&login));
        println!("mac: {mac}");
        assert!(mac.contains("\"connected\":true"), "{mac}");

        let pid = manager.shared.lock().unwrap().as_ref().unwrap().link.id();
        let environment = Command::new("/bin/ps")
            .args(["eww", "-o", "command=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let environment = String::from_utf8_lossy(&environment.stdout).into_owned();
        assert!(environment.contains("DATA_DIR="), "{environment}");
        assert!(!environment.contains(&login));

        watch_native(&manager, vec![Duration::from_millis(100)]);
        let killed = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status();
        assert!(killed.unwrap().success());
        wait_until("no port lost", || manager.port().is_none());
        wait_until("not started again", || manager.port() == Some(port));
        assert_eq!(manager.login(), Some(login), "the key stays");
        assert!(ask("/api/mac", manager.login().as_deref()).contains("\"connected\":true"));

        let ended = Instant::now();
        manager.quit();
        println!("ended after {:?}", ended.elapsed());
        assert!(ended.elapsed() < host::SHORT_STOP);
        let kept: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        println!("folder: {kept:?}");
        manager.remove_native().unwrap();
        assert!(!root.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_on_this_mac_keeps_its_port_while_the_last_one_still_ends() {
        let (dir, manager) = native("drain", "");
        // Like the real one it keeps its port while it waits for running work.
        let script = dir.join("bin/orbitbotd.pl");
        let slow = fs::read_to_string(&script).unwrap().replace(
            "$SIG{TERM} = sub {",
            "$SIG{TERM} = sub { $SIG{ALRM} = sub { exit 0 }; alarm 2 }; sub quick {",
        );
        let slow = slow.replace(
            "while (my $client = $listener->accept) {",
            "while (1) { my $client = $listener->accept or next;",
        );
        assert!(slow.contains("alarm 2") && slow.contains("or next"));
        fs::write(&script, slow).unwrap();
        let port = start_native(&manager);
        let phases = Arc::new(Mutex::new(Vec::new()));
        let seen = phases.clone();
        manager.observe(move |phase| seen.lock().unwrap().push(phase.clone()));
        manager.close().unwrap();

        let generation = manager.shared.generation.load(Ordering::SeqCst);
        let settings = Settings::native(port);
        let tunnel = Tunnel::start(&manager.shared, generation, settings, port).unwrap();
        assert_eq!(tunnel.local_port, port, "the page moved");
        // The user is told why it takes a moment, and that it goes on.
        assert_eq!(
            phases.lock().unwrap()[..2],
            [Phase::Ending, Phase::Connecting]
        );
        drop(tunnel);
        manager
            .shared
            .host()
            .unwrap()
            .settle(Duration::from_secs(10));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_app_that_was_moved_says_so_when_its_server_has_to_start_again() {
        let (dir, manager) = native("gone", "");
        start_native(&manager);
        fs::rename(dir.join("bin"), dir.join("Applications")).unwrap();
        watch_native(&manager, vec![Duration::from_millis(20)]);
        let pid = manager.shared.lock().unwrap().as_ref().unwrap().link.id();
        let killed = Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .status();
        assert!(killed.unwrap().success());
        let moved = manager.shared.host().unwrap().bundled_server().unwrap_err();
        assert!(moved.contains("verschoben") || moved.contains("moved"));
        wait_until("nothing said", || {
            *manager.shared.phase.lock().unwrap()
                == Phase::Offline {
                    reason: moved.clone(),
                }
        });
        // Back at its place it goes on by itself.
        fs::rename(dir.join("Applications"), dir.join("bin")).unwrap();
        wait_until("not started again", || manager.port().is_some());
        manager.quit();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_saved_server_of_a_newer_app_does_not_cost_the_others() {
        let newer = serde_json::json!({"kind": "cloud", "target": "x", "remotePort": 1});
        let mut entries = vec![
            newer.clone(),
            serde_json::to_value(server("root@a", 22)).unwrap(),
        ];
        assert_eq!(readable(&entries), [server("root@a", 22)]);
        remember_server(&mut entries, &server("root@a", 2200)).unwrap();
        assert_eq!(entries[0], newer);
        assert_eq!(readable(&entries), [server("root@a", 2200)]);
    }

    #[test]
    fn a_server_elsewhere_does_not_open_the_folder_of_the_one_on_this_mac() {
        let (dir, manager) = native("switch", "");
        start_native(&manager);
        let root = dir.join("home/.orbitbot-mac");
        // What the bridge closes is one value for the whole program, and other tests set theirs side by
        // side: once is enough, and it would be never without the folder.
        let closed = (0..100).any(|_| {
            // `false` stands in for `ssh` and ends at once.
            assert!(manager.connect_with(server("root@vps", 22)).is_err());
            crate::bridge::closed_folder() == Some((false, root.clone()))
        });
        assert!(closed);
        // The same at the start of the app, before anything is connected.
        assert_eq!(manager.shared.own_folder(), Some(root));
        manager.quit();
        fs::remove_dir_all(dir).unwrap();
    }
}
