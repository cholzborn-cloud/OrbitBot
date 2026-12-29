//! One macOS sandbox per Orbi for a server that runs straight on a Mac (ADR 38): no container, no VM.
//!
//! It is the only wall between an Orbi and the server, the other Orbis and the user. The rules are in
//! `seatbelt/*.sb`, every one measured on a real Mac by the tests in `seatbelt/tests.rs`. A profile that
//! macOS cannot read, or a parameter that is missing, starts nothing.
//!
//! Two rules for the server itself, which is not locked in:
//! - Never resolve a path the Orbi can change and hand it to the sandbox. Only the roots are resolved.
//! - Never trust a process to end because it was asked to: `stop` looks for what is really there.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::adapters::claude::KEY_FILE_ENV;
use crate::computer::{Jail, MacRoots, Profile};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

const BASE: &str = include_str!("seatbelt/base.sb");
const ORBI: &str = include_str!("seatbelt/orbi.sb");
const LOGIN: &str = include_str!("seatbelt/login.sb");
const ONESHOT: &str = include_str!("seatbelt/oneshot.sb");
const BROWSER: &str = include_str!("seatbelt/browser.sb");
const CLAUDE_READ: &str = include_str!("seatbelt/claude-read.sb");
const CLAUDE_KEY: &str = include_str!("seatbelt/claude-key.sb");
const CLAUDE_WRITE: &str = include_str!("seatbelt/claude-write.sb");
const DENIALS: &str = include_str!("seatbelt/denials.sb");

/// Every Orbi has eight TCP ports on this Mac, below the ones macOS hands out itself (49152).
const FIRST_PORT: u16 = 47100;
const LAST_PORT: u16 = 49147;
pub const PORTS: u16 = 8;
/// They are given out to one Orbi at a time.
static PORTS_TURN: Mutex<()> = Mutex::new(());

/// A Unix socket path holds 104 bytes with its closing zero.
const SOCKET_PATH: usize = 103;
/// Leaves programs 23 bytes for the name of a socket in their temporary folder.
const TMP_PATH: usize = 80;

const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// What a run gets to put its things away, like `Sandbox::pause`, and a whole Orbi, like `Sandbox::stop`.
const PAUSE_GRACE: Duration = Duration::from_secs(5);
const STOP_GRACE: Duration = Duration::from_secs(2);
const KILL_TIMEOUT: Duration = Duration::from_secs(10);
const QUIET_LOOKS: u32 = 5;

/// How often the watcher looks at what an Orbi uses, and how long it goes on without any program.
const WATCH_EVERY: Duration = Duration::from_secs(1);
const WATCH_IDLE: Duration = Duration::from_secs(60);
/// The Orbis with a watcher (by their mark) and when a program last started there.
static WATCHED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
/// Why the watcher ended the programs of an Orbi, until `finish` tells the user.
static ENDED: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Where macOS keeps the certificates it trusts, as a file: Codex would ask the keychain service instead,
/// and that one is closed.
const CERTIFICATES: &str = "/etc/ssl/cert.pem";

/// The `nohup` of macOS asks about other processes, which stays closed, and starts nothing then.
const NOHUP: &str = "#!/bin/sh\ntrap '' HUP\nexec \"$@\"\n";

const COMMAND_LINE_TOOLS: &str = "/Library/Developer/CommandLineTools";

/// The names Claude Code's login folder is handed over with (`Computer::claude_login_env`).
const CLAUDE_LOGIN_ENV: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";

/// Values of the server itself. They never go into an environment: the token of a run comes in a file
/// (`ORBITBOT_TOKEN_FILE`), the others are nobody's business.
const SERVER_SECRETS: [&str; 3] = ["ORBITBOT_TOKEN", "AUTH_PASSWORD", "ORBITBOT_VAULT_KEY"];

/// The folders the server makes for an Orbi. The Orbi fills them but can neither move nor delete them: a
/// link in their place would lead the server out. `run` holds the token of a run, only to read.
const FOLDERS: [&str; 7] = [
    "home",
    "home/.claude",
    "home/.codex",
    "workspace",
    "browser",
    "attachments",
    "run",
];

/// Which processes `pids` looks for. Each one is a service name only the profile of that group allows
/// to look up; nobody offers such a service.
#[derive(Clone, Copy)]
enum Mark<'a> {
    /// Runs and commands of an Orbi
    Run(&'a str),
    /// The browser of an Orbi
    Browser(&'a str),
    Login,
    /// One single answer, by the name of its folder: several run side by side
    Oneshot(&'a str),
    /// One run of a check script, on top of the run of its Orbi
    Check(&'a str),
    /// Everything this server started
    All,
    /// Allowed in no profile: a process that may look it up is not locked in by OrbitBot.
    Nobody,
}

/// What stays the same for all sandboxes of one server. It holds no state: a second one for the same
/// folders finds the same processes and ports.
#[derive(Clone, Debug)]
pub struct Seatbelt {
    roots: MacRoots,
    /// The folder of `orbitbotd` and `botctl`
    bin: PathBuf,
    /// The server's own port, which no Orbi may get
    port: u16,
    /// Tells the processes of this server from those of another one on the same Mac.
    id: String,
    limits: Limits,
}

/// What all programs of one Orbi may use together, its browser included. macOS limits only single
/// processes and whole users, so the watcher adds up and ends them all.
#[derive(Clone, Copy, Debug)]
struct Limits {
    processes: usize,
    /// In bytes, counted like the Activity Monitor does
    memory: u64,
}

impl Limits {
    /// As many processes as a container (`--pids-limit`) and half of the Mac's memory.
    fn of_this_mac() -> Limits {
        Limits {
            processes: 512,
            memory: system::memory_of_this_mac() / 2,
        }
    }

    /// The reason when `pids` use more than that.
    fn exceeded(&self, pids: &[i32]) -> Option<String> {
        let memory: u64 = pids.iter().map(|&pid| system::memory_of(pid)).sum();
        let what = if pids.len() > self.processes {
            format!("{} Programme gleichzeitig", pids.len())
        } else if memory > self.memory {
            format!("{} MB Arbeitsspeicher", memory / 1_000_000)
        } else {
            return None;
        };
        Some(format!(
            "Dieser Orbi hat zu viel von deinem Mac gebraucht ({what}). OrbitBot hat seine Programme \
             beendet, damit der Mac weiter läuft."
        ))
    }
}

/// The parameters and rules of one start.
struct Sandbox {
    rules: String,
    params: Vec<(&'static str, String)>,
    own: PathBuf,
    home: PathBuf,
    tmp: PathBuf,
    ceilings: String,
    /// Folders that can be filled, but not moved, deleted or made anew
    fixed: Vec<PathBuf>,
}

impl Seatbelt {
    /// `bin`: the folder of `orbitbotd` and `botctl`, `port`: where the server listens.
    pub fn new(roots: MacRoots, bin: &Path, port: u16) -> Seatbelt {
        use sha1::Digest;
        let hash = sha1::Sha1::digest(roots.data.as_os_str().as_encoded_bytes());
        Seatbelt {
            bin: bin.canonicalize().unwrap_or_else(|_| bin.into()),
            id: crate::hex(&hash[..8]),
            roots,
            port,
            limits: Limits::of_this_mac(),
        }
    }

    /// The ports of an Orbi on this Mac, given out on the first question. On the first one the server
    /// lets it into its browser.
    pub fn ports(&self, bot: &str) -> Result<std::ops::Range<u16>, String> {
        valid(bot)?;
        let _turn = PORTS_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let base = match self.known_ports(bot) {
            Some(base) => base,
            None => self.new_ports(bot)?,
        };
        Ok(base..base + PORTS)
    }

    fn browser_program(
        &self,
        bot: &str,
        chrome: &Path,
        program: &Path,
        args: &[String],
    ) -> Result<Command, String> {
        self.check()?;
        self.watch(bot)?;
        let own = self.roots.orbi(bot).join("browser");
        let tmp = self.roots.tmp.join(bot);
        let mut sandbox = self.sandbox(BROWSER, &own, &tmp, Mark::Browser(bot));
        // Not the first one: there the Orbi comes in, no page in the browser has any business.
        let ports = self.ports(bot)?;
        sandbox
            .rules
            .push_str(&port_rules(ports.start + 1..ports.end));
        sandbox.param("CHROME", chrome);
        let workspace = self.roots.orbi(bot).join("workspace");
        sandbox.param("WORKSPACE", &workspace);
        sandbox.fixed.push(workspace);
        let mut command = self.start(sandbox, &program.display().to_string(), args, &[])?;
        command.env("MAC_CHROMIUM_TMPDIR", &tmp).current_dir(own);
        Ok(command)
    }

    /// Starts the watcher of this Orbi unless it has one. It ends by itself.
    fn watch(&self, bot: &str) -> Result<(), String> {
        let key = self.mark(Mark::Run(bot));
        let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let watched = watched.get_or_insert_default();
        if let Some(started) = watched.get_mut(&key) {
            *started = Instant::now();
            return Ok(());
        }
        let (jail, bot, name) = (self.clone(), bot.to_string(), key.clone());
        std::thread::Builder::new()
            .name("orbi-watch".into())
            .spawn(move || while jail.look_after(&bot, &name) {})
            .map_err(|e| format!("Orbi watcher: {e}"))?;
        watched.insert(key, Instant::now());
        Ok(())
    }

    /// One look of the watcher. `false`: nothing left to watch.
    fn look_after(&self, bot: &str, key: &str) -> bool {
        std::thread::sleep(WATCH_EVERY);
        let marks = [Mark::Run(bot), Mark::Browser(bot)];
        let pids = self.pids(&marks).unwrap_or_default();
        if pids.is_empty() {
            let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            let watched = watched.get_or_insert_default();
            let idle = watched.get(key).is_none_or(|t| t.elapsed() > WATCH_IDLE);
            if idle {
                watched.remove(key);
            }
            return !idle;
        }
        if let Some(reason) = self.limits.exceeded(&pids) {
            warn!("seatbelt", "Orbi {bot}: {reason}");
            let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
            ended.get_or_insert_default().insert(key.into(), reason);
            drop(ended);
            // Without the friendly request: it would only win time to start more. One that is left is
            // there at the next look.
            if let Err(e) = self.end(&marks, Duration::ZERO) {
                warn!("seatbelt", "Orbi {bot}: {e}");
            }
        }
        true
    }

    /// The places must not lie inside each other in a way that opens one with the other.
    fn check(&self) -> Result<(), String> {
        let MacRoots {
            data,
            programs,
            tmp,
        } = &self.roots;
        for path in [data, programs, tmp, &self.bin] {
            if !path.is_absolute() || path.parent().is_none() {
                return Err(format!("not a folder for OrbitBot: {}", path.display()));
            }
        }
        for open in [programs, tmp, &self.bin] {
            if data.starts_with(open) || open.starts_with(data) {
                return Err(format!(
                    "{} and {} must lie next to each other",
                    open.display(),
                    data.display()
                ));
            }
        }
        if tmp.starts_with(programs) || programs.starts_with(tmp) || self.bin.starts_with(tmp) {
            return Err("the folder for temporary files needs a place of its own".into());
        }
        // An Orbi id has at most 16 characters.
        let too_long = |path: &Path, most: usize| path.as_os_str().len() > most;
        if too_long(&self.roots.api_socket(), SOCKET_PATH)
            || too_long(&tmp.join("0123456789abcdef"), TMP_PATH)
        {
            return Err(format!(
                "{}: {}",
                crate::errors::PATH_TOO_LONG,
                data.display()
            ));
        }
        Ok(())
    }

    fn mark(&self, mark: Mark<'_>) -> String {
        let id = &self.id;
        match mark {
            Mark::Run(bot) => format!("orbitbot.{id}.run.{bot}"),
            Mark::Browser(bot) => format!("orbitbot.{id}.browser.{bot}"),
            Mark::Login => format!("orbitbot.{id}.login"),
            Mark::Oneshot(name) => format!("orbitbot.{id}.oneshot.{name}"),
            Mark::Check(name) => format!("orbitbot.{id}.check.{name}"),
            Mark::All => format!("orbitbot.{id}.all"),
            Mark::Nobody => format!("orbitbot.{id}.nobody"),
        }
    }

    fn sandbox(&self, rules: &str, own: &Path, tmp: &Path, mark: Mark<'_>) -> Sandbox {
        let mut sandbox = Sandbox {
            rules: format!("{BASE}\n{rules}\n"),
            params: vec![
                ("MARK", self.mark(mark)),
                ("MARK_ALL", self.mark(Mark::All)),
            ],
            own: own.into(),
            home: own.into(),
            tmp: tmp.into(),
            ceilings: [own, tmp]
                .iter()
                .filter_map(|folder| Some(folder.parent()?.display().to_string()))
                .collect::<Vec<_>>()
                .join(":"),
            fixed: vec![own.into(), tmp.into()],
        };
        for (name, path) in [
            ("DATA", &*self.roots.data),
            ("TMP_ROOT", &self.roots.tmp),
            ("PROGRAMS", &self.roots.programs),
            ("BIN", &self.bin),
            ("PROMPTS", &self.roots.data.join("prompts")),
            ("OWN", own),
            ("TMP", tmp),
        ] {
            sandbox.param(name, path);
        }
        sandbox
    }

    /// Opens Claude Code's login folder when the program is told where it is.
    fn claude_login(
        &self,
        sandbox: &mut Sandbox,
        rules: &str,
        env: &[(String, String)],
    ) -> Result<(), String> {
        let Some((_, folder)) = env.iter().find(|(name, _)| name == CLAUDE_LOGIN_ENV) else {
            return Ok(());
        };
        let login = self.inside_data(Path::new(folder))?;
        if login != self.roots.data.join("auth/claude/login") {
            return Err(format!("not Claude Code's login folder: {folder}"));
        }
        sandbox.rules.push_str(rules);
        sandbox.param("CLAUDE_LOGIN", &login);
        sandbox.fixed.push(login);
        Ok(())
    }

    /// Opens the file with Claude Code's API key when the program is told where it is
    /// (`App::mac_program_env`): only runs and single answers of Claude Code are.
    fn claude_key(&self, sandbox: &mut Sandbox, env: &[(String, String)]) -> Result<(), String> {
        let Some((_, file)) = env.iter().find(|(name, _)| name == KEY_FILE_ENV) else {
            return Ok(());
        };
        let key = Path::new(file);
        let folder = self.inside_data(key.parent().unwrap_or(key))?;
        if folder != self.roots.data.join("auth/claude/login") || !key.ends_with("api-key") {
            return Err(format!("not Claude Code's key: {file}"));
        }
        sandbox.rules.push_str(CLAUDE_KEY);
        sandbox.param("CLAUDE_KEY", &folder.join("api-key"));
        Ok(())
    }

    /// `path`, a folder in the data folder, with the links above the data folder resolved. A link below
    /// it is refused: an Orbi may have put it there, and the sandbox would open where it leads.
    fn inside_data(&self, path: &Path) -> Result<PathBuf, String> {
        let real = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        match real.strip_prefix(&self.roots.data) {
            Ok(below) if below != Path::new("") && path.ends_with(below) => Ok(real),
            _ => Err(format!("not a folder of OrbitBot: {}", path.display())),
        }
    }

    /// The home of a login, made when it is missing: only a sign-in in the app creates it. With a login that
    /// came another way (a restored backup) every single question failed without it.
    fn login_home(&self, home: &Path) -> Result<PathBuf, String> {
        if let Some(parent) = home.parent()
            && std::fs::symlink_metadata(home).is_err()
        {
            self.inside_data(parent)?;
            make_dir(home)?;
        }
        self.inside_data(home)
    }

    fn start(
        &self,
        mut sandbox: Sandbox,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<Command, String> {
        for (name, _) in env {
            if SERVER_SECRETS.contains(&name.as_str()) {
                return Err(format!("{name} must not go into an environment"));
            }
            // `sandbox-exec` reads its own environment before it locks itself in.
            let loader = ["DYLD_", "Malloc", "malloc", "_"];
            if name.is_empty() || name.contains('=') || loader.iter().any(|l| name.starts_with(l)) {
                return Err(format!("not a variable for a program: {name}"));
            }
        }
        sandbox.rules.push_str(DENIALS);
        let mut command = Command::new(SANDBOX_EXEC);
        for (name, value) in &sandbox.params {
            command.arg("-D").arg(format!("{name}={value}"));
        }
        for (i, folder) in sandbox.fixed.iter().enumerate() {
            command
                .arg("-D")
                .arg(format!("FIXED{i}={}", folder.display()));
            sandbox.rules.push_str(&format!(
                "(deny file-write-unlink file-write-create (literal (param \"FIXED{i}\")))\n"
            ));
        }
        command
            .arg("-p")
            .arg(&sandbox.rules)
            .arg(self.program(bin))
            .args(args);
        command
            .env_clear()
            .env("HOME", &sandbox.home)
            .env("TMPDIR", &sandbox.tmp)
            .env("CLAUDE_CODE_TMPDIR", &sandbox.tmp)
            // zsh keeps a here document there; its default lies in `/tmp`, which is closed.
            .env("TMPPREFIX", sandbox.tmp.join("zsh"))
            .env("PATH", self.path())
            .env("SHELL", "/bin/zsh")
            .env("TERM", "xterm-256color")
            .env("LANG", var("LANG").unwrap_or_else(|| "en_US.UTF-8".into()))
            .env("SSL_CERT_FILE", CERTIFICATES)
            // git looks for a repository in the folders above and gives up where it may not look.
            .env("GIT_CEILING_DIRECTORIES", &sandbox.ceilings)
            .env("DISABLE_AUTOUPDATER", "1");
        if Path::new(COMMAND_LINE_TOOLS).is_dir() {
            // A login shell puts `/usr/bin` first again; its git then finds the tools without Xcode.
            command.env("DEVELOPER_DIR", COMMAND_LINE_TOOLS);
        }
        if let Some(zone) = crate::zone::current() {
            command.env("TZ", zone);
        }
        command.envs(env.iter().map(|(name, value)| (name, value)));
        // The server's own folder is closed in here, and Claude Code does not start in a folder it
        // cannot read. Callers may choose another one.
        command.current_dir(&sandbox.own);
        system::leave_nothing_open(&mut command);
        Ok(command)
    }

    /// Claude Code or Codex by its real path, not by the link that names the version in use: Codex looks
    /// for its helper beside the path it was started with, and an update may switch the link meanwhile.
    fn program(&self, bin: &str) -> PathBuf {
        let programs = &self.roots.programs;
        (!bin.contains('/'))
            .then(|| programs.join("bin").join(bin).canonicalize().ok())
            .flatten()
            .filter(|real| real.starts_with(programs))
            .unwrap_or_else(|| bin.into())
    }

    /// OrbitBot's programs, then the system's. With developer tools on this Mac, git and python3 come
    /// straight from there: the ones in `/usr/bin` ask Xcode first and take seconds.
    fn path(&self) -> String {
        let tools = [
            format!("{COMMAND_LINE_TOOLS}/usr/bin"),
            "/Applications/Xcode.app/Contents/Developer/usr/bin".into(),
        ];
        let tools = tools.into_iter().find(|dir| Path::new(dir).is_dir());
        [
            self.roots.programs.join("bin").display().to_string(),
            self.bin.display().to_string(),
        ]
        .into_iter()
        .chain(tools)
        .chain(["/usr/bin:/bin:/usr/sbin:/sbin".into()])
        .collect::<Vec<_>>()
        .join(":")
    }

    /// Beside the links to the programs, which come first in `PATH`; no Orbi can write there.
    fn write_nohup(&self) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let file = self.roots.programs.join("bin/nohup");
        if std::fs::read_to_string(&file).is_ok_and(|text| text == NOHUP) {
            return Ok(());
        }
        make_dir(&self.roots.programs.join("bin"))?;
        // A name of its own each time: the first runs of two Orbis write it at the same moment.
        let new = file.with_extension(format!("{}.new", crate::short_id()));
        std::fs::write(&new, NOHUP)
            .and_then(|()| std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o700)))
            .and_then(|()| std::fs::rename(&new, &file))
            .map_err(|e| {
                let _ = std::fs::remove_file(&new);
                format!("nohup: {e}")
            })
    }

    fn ports_file(&self, bot: &str) -> PathBuf {
        self.roots.data.join("sandbox").join(format!("{bot}.json"))
    }

    fn known_ports(&self, bot: &str) -> Option<u16> {
        port_base(&self.ports_file(bot))
    }

    /// The first eight ports in a row nobody has: no other Orbi, not the server, no program of the user
    /// (the Orbi could talk to it).
    fn new_ports(&self, bot: &str) -> Result<u16, String> {
        let file = self.ports_file(bot);
        let dir = self.roots.data.join("sandbox");
        let failed = |e: std::io::Error| format!("Orbi ports: {e}");
        make_dir(&dir)?;
        let taken: Vec<u16> = std::fs::read_dir(&dir)
            .map_err(failed)?
            .flatten()
            .filter(|entry| entry.path() != file)
            .filter_map(|entry| port_base(&entry.path()))
            .collect();
        let base = (FIRST_PORT..=LAST_PORT - PORTS + 1)
            .step_by(PORTS.into())
            .find(|base| {
                !taken.contains(base)
                    && !(*base..base + PORTS).contains(&self.port)
                    && !(*base..base + PORTS).any(listens)
            })
            .ok_or("Auf diesem Mac sind keine Anschlüsse für einen weiteren Orbi frei.")?;
        let new = file.with_extension("new");
        std::fs::write(&new, format!("{{\"portBase\":{base}}}"))
            .and_then(|()| std::fs::rename(&new, &file))
            .map_err(failed)?;
        Ok(base)
    }

    /// Ends the processes of `marks`: asks first, then kills until none is left.
    ///
    /// A program that forks and ends all the time has a new number at every look, and the list of macOS can
    /// miss it: its child is not in there yet, it is not any more. So whoever is seen ends at once, a
    /// dead process means looking again, and only several looks in a row without any count.
    fn end(&self, marks: &[Mark<'_>], grace: Duration) -> Result<(), String> {
        let finder = self.finder(marks)?;
        let mut left = finder.pids()?;
        for &pid in &left {
            system::signal(pid, system::SIGTERM);
            system::signal(pid, system::SIGCONT); // one that stands still hears nothing
        }
        let asked = Instant::now();
        while !left.is_empty() && asked.elapsed() < grace {
            std::thread::sleep(Duration::from_millis(50));
            left = finder.pids()?;
        }
        let killing = Instant::now();
        let (mut known, mut quiet) = (HashSet::new(), 0);
        while quiet < QUIET_LOOKS {
            if killing.elapsed() > KILL_TIMEOUT {
                return Err("Ein Programm dieses Orbis endet nicht.".into());
            }
            quiet += 1;
            for pid in system::user_pids()? {
                if known.contains(&pid) {
                    continue;
                }
                match finder.look(pid) {
                    system::Seen::Ours => {
                        // Standing still first, so it starts no other one while it ends.
                        system::signal(pid, system::SIGSTOP);
                        system::signal(pid, system::SIGKILL);
                        quiet = 0;
                    }
                    system::Seen::Dead => {
                        known.insert(pid);
                        quiet = 0;
                    }
                    system::Seen::Other => {
                        known.insert(pid);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// The sandbox of a run or a command of the Orbi.
    fn orbi_sandbox(&self, bot: &str, env: &[(String, String)]) -> Result<Sandbox, String> {
        let ports = self.ports(bot)?; // checks the id
        self.watch(bot)?;
        let (own, tmp) = (self.roots.orbi(bot), self.roots.tmp.join(bot));
        let mut sandbox = self.sandbox(ORBI, &own, &tmp, Mark::Run(bot));
        sandbox.home = own.join("home");
        sandbox.fixed.extend(FOLDERS.map(|folder| own.join(folder)));
        sandbox.param("RUN", &own.join("run"));
        sandbox.param("MEMORY", &own.join("MEMORY.md"));
        sandbox.rules.push_str(&port_rules(ports));
        sandbox.param("API_SOCKET", &self.roots.api_socket());
        self.claude_login(&mut sandbox, CLAUDE_READ, env)?;
        self.claude_key(&mut sandbox, env)?;
        Ok(sandbox)
    }

    /// The processes that run in a sandbox with one of `marks`.
    fn pids(&self, marks: &[Mark<'_>]) -> Result<Vec<i32>, String> {
        self.finder(marks)?.pids()
    }

    fn finder(&self, marks: &[Mark<'_>]) -> Result<system::Finder, String> {
        let marks: Vec<String> = marks.iter().map(|mark| self.mark(*mark)).collect();
        system::Finder::new(&marks, &self.mark(Mark::Nobody))
    }
}

impl Jail for Seatbelt {
    fn command(
        &self,
        profile: Profile<'_>,
        bot: Option<&str>,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<Command, String> {
        self.check()?;
        let sandbox = match (profile, bot) {
            (Profile::Orbi, Some(bot)) => self.orbi_sandbox(bot, env)?,
            (Profile::Login { home }, None) => {
                let home = self.login_home(home)?;
                if home.starts_with(self.roots.data.join("bots")) {
                    return Err("a sign-in never runs in the home of an Orbi".into());
                }
                let tmp = self.roots.tmp.join("login");
                make_dir(&tmp)?;
                let mut sandbox = self.sandbox(LOGIN, &home, &tmp, Mark::Login);
                self.claude_login(&mut sandbox, CLAUDE_WRITE, env)?;
                sandbox
            }
            (Profile::Oneshot { dir, home }, None) => {
                let dir = dir
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                let above = |path: &Path| path.starts_with(&dir);
                if above(&self.roots.data) || above(&self.roots.programs) || above(&self.bin) {
                    return Err(format!("not an empty folder: {}", dir.display()));
                }
                let mark = Mark::Oneshot(oneshot_name(&dir)?);
                let mut sandbox = self.sandbox(ONESHOT, &dir, &dir, mark);
                if let Some(home) = home {
                    sandbox.home = self.login_home(home)?;
                }
                let home = sandbox.home.clone();
                sandbox.param("HOME", &home);
                sandbox.fixed.push(home);
                self.claude_login(&mut sandbox, CLAUDE_READ, env)?;
                self.claude_key(&mut sandbox, env)?;
                sandbox
            }
            _ => return Err("this program needs an Orbi, or must not have one".into()),
        };
        self.start(sandbox, bin, args, env)
    }

    fn check_command(
        &self,
        bot: &str,
        name: &str,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<Command, String> {
        self.check()?;
        let mut sandbox = self.orbi_sandbox(bot, env)?;
        // A name of our own (hexadecimal): it goes into the rules as it is.
        let mark = self.mark(Mark::Check(name));
        sandbox
            .rules
            .push_str(&format!("(allow mach-lookup (global-name \"{mark}\"))\n"));
        self.start(sandbox, bin, args, env)
    }

    fn end_check(&self, name: &str) -> Result<(), String> {
        self.end(&[Mark::Check(name)], Duration::ZERO)
    }

    fn prepare(&self, bot: &str) -> Result<(), String> {
        valid(bot)?;
        self.check()?;
        let own = self.roots.orbi(bot);
        make_dir(&own)?;
        for folder in FOLDERS {
            make_dir(&own.join(folder))?;
        }
        make_dir(&self.roots.tmp.join(bot))?;
        self.write_nohup()?;
        let _ = self.finish(bot); // of an earlier run
        let ports = self.ports(bot)?;
        // A program of the user may have taken a port since: the Orbi must not reach it.
        if self.pids(&[Mark::Run(bot), Mark::Browser(bot)])?.is_empty()
            && ports.into_iter().any(listens)
        {
            let _turn = PORTS_TURN.lock().unwrap_or_else(|e| e.into_inner());
            self.new_ports(bot)?;
        }
        Ok(())
    }

    fn read(&self, bot: &str, path: &str, script: &str) -> Result<Vec<u8>, String> {
        self.read_within(bot, path, script, READ_TIMEOUT)
    }

    fn stop(&self, bot: &str) -> Result<(), String> {
        valid(bot)?;
        self.end(&[Mark::Run(bot), Mark::Browser(bot)], STOP_GRACE)
    }

    fn stop_all(&self) -> Result<(), String> {
        self.end(&[Mark::All], STOP_GRACE)
    }

    fn end_oneshot(&self, dir: &Path) -> Result<(), String> {
        self.end(&[Mark::Oneshot(oneshot_name(dir)?)], Duration::ZERO)
    }

    fn pause(&self, bot: &str, on: bool) -> Result<(), String> {
        valid(bot)?;
        match on {
            true => self.end(&[Mark::Run(bot)], PAUSE_GRACE),
            false => Ok(()), // nothing stands still: the next run starts on its own
        }
    }

    fn browser_port(&self, bot: &str) -> Result<u16, String> {
        Ok(self.ports(bot)?.start)
    }

    /// A website that takes over the browser reaches its profile and the workspace.
    fn browser(&self, bot: &str, chrome: &Path, args: &[String]) -> Result<Command, String> {
        use crate::mac_browser::{PIPES, program};
        let program = program(chrome).display().to_string();
        let start = ["-c", PIPES, &program].map(String::from);
        let args = [&start[..], args].concat();
        self.browser_program(bot, chrome, Path::new("/bin/sh"), &args)
    }

    fn end_browser(&self, bot: &str) -> Result<(), String> {
        valid(bot)?;
        self.end(&[Mark::Browser(bot)], STOP_GRACE)
    }

    /// For the end of a run: the sentence for the user when the watcher ended it.
    fn finish(&self, bot: &str) -> Result<(), String> {
        let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
        let reason = ended
            .get_or_insert_default()
            .remove(&self.mark(Mark::Run(bot)));
        reason.map_or(Ok(()), Err)
    }
}

impl Seatbelt {
    fn read_within(
        &self,
        bot: &str,
        path: &str,
        script: &str,
        limit: Duration,
    ) -> Result<Vec<u8>, String> {
        let most = crate::attachments::MAX_BYTES + 1;
        let args = ["-c", script, "sh", path, &most.to_string()].map(String::from);
        let mut child = self
            .command(Profile::Orbi, Some(bot), "/bin/sh", &args, &[])?
            .current_dir(self.roots.orbi(bot))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + limit;
        let out = collect(child.stdout.take(), most as u64);
        let err = collect(child.stderr.take(), 4096);
        let left = || deadline.saturating_duration_since(Instant::now());
        // The end of the output, not of the shell: a child it left behind may still hold the pipe.
        let bytes = out.recv_timeout(left());
        let text = err.recv_timeout(left().min(Duration::from_secs(1)));
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break Some(status),
                None if bytes.is_err() || left().is_zero() => break None,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        // Whatever is left of this reader, before its number can belong to somebody else.
        let group = child.id() as i32;
        if status.is_none() {
            system::signal(-group, system::SIGKILL);
            let _ = child.wait();
        }
        match (status, bytes) {
            (Some(status), Ok(bytes)) if status.success() => Ok(bytes),
            (Some(_), Ok(_)) => Err(String::from_utf8_lossy(&text.unwrap_or_default())
                .trim()
                .to_string()),
            _ => Err("reading took too long".into()),
        }
    }
}

/// The last part of the folder of a single answer (`sandbox::query_name`).
fn oneshot_name(dir: &Path) -> Result<&str, String> {
    dir.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            name.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .ok_or_else(|| format!("not a folder for an answer: {}", dir.display()))
}

impl Sandbox {
    fn param(&mut self, name: &'static str, path: &Path) {
        self.params.push((name, path.display().to_string()));
    }
}

/// Writes `file` (relative, like `run/<id>.token`) in the Orbi's folder `own` (`Computer::own_root`): whole
/// or not at all, for this user only, never through a link the Orbi put on the way. Missing folders are
/// made.
#[allow(dead_code, reason = "for the server package of ADR 38")]
pub fn write_file(own: &Path, file: &str, bytes: &[u8]) -> Result<(), String> {
    crate::sandbox::write_auth(own, file, bytes).map_err(|e| format!("{file}: {e}"))
}

/// Reads a plain file of at most `most` bytes in the Orbi's folder `own`, never through a link.
#[allow(dead_code, reason = "for the server package of ADR 38")]
pub fn read_file(own: &Path, file: &str, most: u64) -> Result<Vec<u8>, String> {
    use crate::sandbox::at;
    let failed = |e: std::io::Error| format!("{file}: {e}");
    let (dir, name) = at::parent(own, file, false).map_err(failed)?;
    // Not blocking: a pipe in the place of the file would never open.
    let open = at::open(&dir, &name, at::O_RDONLY | at::O_NONBLOCK, 0).map_err(failed)?;
    if !open.metadata().map_err(failed)?.is_file() {
        return Err(format!("{file}: not a plain file"));
    }
    let mut bytes = Vec::new();
    open.take(most + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > most {
        return Err(format!("{file}: too large"));
    }
    Ok(bytes)
}

/// Deletes a file in the Orbi's folder `own`, never through a link. One that is gone already is fine.
#[allow(dead_code, reason = "for the server package of ADR 38")]
pub fn remove_file(own: &Path, file: &str) -> Result<(), String> {
    use crate::sandbox::at;
    match at::parent(own, file, false).and_then(|(dir, name)| at::unlink(&dir, &name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{file}: {e}")),
        _ => Ok(()),
    }
}

/// Reads at most `most` bytes of `pipe` in the background.
fn collect(
    pipe: Option<impl Read + Send + 'static>,
    most: u64,
) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(most).read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}

/// The ports of an Orbi: it may listen there and talk to itself, nothing else on this Mac.
fn port_rules(ports: std::ops::Range<u16>) -> String {
    ports
        .map(|port| {
            format!(
                "(allow network-outbound (remote tcp \"localhost:{port}\"))\n\
                 (allow network-bind network-inbound (local tcp \"localhost:{port}\"))\n"
            )
        })
        .collect()
}

/// The first port in a file of `data/sandbox`; `None` when it holds no ports of ours.
fn port_base(file: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let base = u16::try_from(value["portBase"].as_u64()?).ok()?;
    let ours = (FIRST_PORT..=LAST_PORT - PORTS + 1).contains(&base);
    (ours && (base - FIRST_PORT).is_multiple_of(PORTS)).then_some(base)
}

/// Whether a program on this Mac takes connections on `port`.
fn listens(port: u16) -> bool {
    [
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ]
    .iter()
    .any(|address| TcpStream::connect_timeout(address, Duration::from_millis(300)).is_ok())
}

/// Makes the folder `dir` in a folder that is there or its parent's, for this user only. A link in its
/// place is removed and never followed: an Orbi can write next to its own folders.
fn make_dir(dir: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    if std::fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) {
        std::fs::remove_file(dir).map_err(failed)?;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(failed)
}

fn valid(bot: &str) -> Result<(), String> {
    if bot.is_empty()
        || bot.len() > 16
        || !bot.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        // Capital letters would be the same folder on a Mac, but another Orbi for `stop`.
        return Err("Invalid Orbi id".into());
    }
    Ok(())
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The calls of macOS this module needs.
#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CString, c_char, c_int, c_ulong, c_void};
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    pub const SIGKILL: c_int = 9;
    pub const SIGTERM: c_int = 15;
    pub const SIGSTOP: c_int = 17;
    pub const SIGCONT: c_int = 19;

    const F_GETFD: c_int = 1;
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    const O_RDWR: c_int = 2;
    const TIOCNOTTY: c_ulong = 0x2000_7471;
    const PROC_UID_ONLY: u32 = 4;
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
    const FILTER_GLOBAL_NAME: c_int = 2;
    /// Without a line in the system log for every process that is not ours
    const CHECK_NO_REPORT: c_int = 0x4000_0000;

    unsafe extern "C" {
        fn getuid() -> u32;
        fn getdtablesize() -> c_int;
        fn kill(pid: c_int, signal: c_int) -> c_int;
        fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        fn close(fd: c_int) -> c_int;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn proc_pidinfo(
            pid: c_int,
            flavor: c_int,
            arg: u64,
            buffer: *mut c_void,
            size: c_int,
        ) -> c_int;
        fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_size: *mut usize,
            new: *mut c_void,
            new_size: usize,
        ) -> c_int;
        fn proc_listpids(kind: u32, info: u32, buffer: *mut c_void, size: c_int) -> c_int;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    type SandboxCheck = unsafe extern "C" fn(c_int, *const c_char, c_int, ...) -> c_int;

    /// No such process
    const ESRCH: c_int = 3;

    /// `pid` below zero is a process group.
    pub fn signal(pid: c_int, signal: c_int) {
        // Zero, one and minus one mean "everybody" or the system.
        if !(-1..=1).contains(&pid) {
            // SAFETY: no memory involved. A process that is gone answers with an error.
            unsafe { kill(pid, signal) };
        }
    }

    /// The child gets nothing of the server but its three streams: an open file would pass every rule of
    /// the sandbox, and the terminal of a server started by hand would be the Orbi's too.
    pub fn leave_nothing_open(command: &mut Command) {
        // SAFETY: between fork and exec only plain system calls that are safe there (`fcntl`, `open`,
        // `ioctl`, `close`, `getdtablesize`), no allocation and no lock.
        unsafe {
            command.pre_exec(|| {
                for fd in 3..getdtablesize().clamp(256, 1 << 16) {
                    let flags = fcntl(fd, F_GETFD);
                    if flags >= 0 && flags & FD_CLOEXEC == 0 {
                        fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
                    }
                }
                let terminal = open(c"/dev/tty".as_ptr(), O_RDWR);
                if terminal >= 0 {
                    ioctl(terminal, TIOCNOTTY);
                    close(terminal);
                }
                Ok(())
            });
        }
    }

    /// What `Finder::look` says about a process.
    pub enum Seen {
        Ours,
        Other,
        /// Ended, or about to
        Dead,
    }

    /// Finds the processes whose sandbox allows one of `marks` but not `nobody`. A program without a
    /// sandbox, or with one of its own that is wide open, allows both and is left alone.
    pub struct Finder {
        check: SandboxCheck,
        marks: Vec<CString>,
        nobody: CString,
    }

    impl Finder {
        pub fn new(marks: &[String], nobody: &str) -> Result<Finder, String> {
            // `sandbox_check` is in every macOS but in no documentation. Looked up here, a macOS without it
            // stops the Orbis and not the whole server.
            // SAFETY: a constant name; the answer is null or a function of the C library.
            let found = unsafe { dlsym(RTLD_DEFAULT, c"sandbox_check".as_ptr()) };
            if found.is_null() {
                return Err(
                    "Dieses macOS sagt nicht, welche Programme zu einem Orbi gehören.".into(),
                );
            }
            let name = |text: &str| CString::new(text).map_err(|e| e.to_string());
            Ok(Finder {
                // SAFETY: the signature WebKit and Chromium declare for it.
                check: unsafe { std::mem::transmute::<*mut c_void, SandboxCheck>(found) },
                marks: marks.iter().map(|m| name(m)).collect::<Result<_, _>>()?,
                nobody: name(nobody)?,
            })
        }

        /// 0 is yes, 1 is no or no such process.
        fn may(&self, pid: c_int, service: &CString) -> c_int {
            // SAFETY: valid strings that live through the call; for a name it reads one more argument.
            unsafe {
                (self.check)(
                    pid,
                    c"mach-lookup".as_ptr(),
                    FILTER_GLOBAL_NAME | CHECK_NO_REPORT,
                    service.as_ptr(),
                )
            }
        }

        pub fn look(&self, pid: c_int) -> Seen {
            // Never the system, never the server itself.
            if pid <= 1 || pid == std::process::id() as c_int {
                return Seen::Other;
            }
            if self.marks.iter().any(|mark| self.may(pid, mark) == 0)
                && self.may(pid, &self.nobody) == 1
            {
                return Seen::Ours;
            }
            if alive(pid) { Seen::Other } else { Seen::Dead }
        }

        pub fn pids(&self) -> Result<Vec<c_int>, String> {
            let mut pids = user_pids()?;
            pids.retain(|&pid| matches!(self.look(pid), Seen::Ours));
            Ok(pids)
        }
    }

    /// The bytes of memory a process uses, compressed and swapped ones included; 0 when it is gone.
    pub fn memory_of(pid: c_int) -> u64 {
        const RUSAGE_INFO_V0: c_int = 0;
        // `rusage_info_v0`: an id of 16 bytes and ten numbers, `ri_phys_footprint` is the eighth.
        let mut info = [0u64; 12];
        // SAFETY: the buffer has the size of the structure of this flavor.
        match unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V0, info.as_mut_ptr().cast()) } {
            0 => info[9],
            _ => 0,
        }
    }

    pub fn memory_of_this_mac() -> u64 {
        let (mut bytes, mut size) = (0u64, size_of::<u64>());
        // SAFETY: a constant name and a buffer of the size it says; nothing is set.
        let failed = unsafe {
            sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } != 0;
        // The smallest Mac with Apple silicon has eight.
        if failed || bytes == 0 { 8 << 30 } else { bytes }
    }

    /// Not so for a process that has ended and only waits for its parent; `kill` would still find it.
    fn alive(pid: c_int) -> bool {
        const PROC_PIDTBSDINFO: c_int = 3;
        let mut info = [0u64; 32]; // `proc_bsdinfo` has 136 bytes
        // SAFETY: the buffer is as large as it says and is not read.
        let bytes =
            unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), 256) };
        // A program that runs as another user does not answer, but is there.
        bytes > 0 || std::io::Error::last_os_error().raw_os_error() != Some(ESRCH)
    }

    /// Every process of this user, in one look, also those that have ended.
    pub fn user_pids() -> Result<Vec<c_int>, String> {
        let size = size_of::<c_int>();
        let mut room = 4096;
        loop {
            let mut pids: Vec<c_int> = vec![0; room];
            // SAFETY: the buffer is as large as it says.
            let bytes = unsafe {
                proc_listpids(
                    PROC_UID_ONLY,
                    getuid(),
                    pids.as_mut_ptr().cast(),
                    (room * size) as c_int,
                )
            };
            let count = usize::try_from(bytes).unwrap_or(0) / size;
            if count == 0 {
                return Err("Die Liste der Programme ist leer.".into());
            }
            if count < room {
                pids.truncate(count);
                return Ok(pids);
            }
            room *= 2;
        }
    }
}

/// There is no Seatbelt elsewhere. `main` refuses `COMPUTER=mac` there; `sandbox-exec` is missing too.
#[cfg(not(target_os = "macos"))]
mod system {
    use std::process::Command;

    pub const SIGKILL: i32 = 9;
    pub const SIGTERM: i32 = 15;
    pub const SIGSTOP: i32 = 19;
    pub const SIGCONT: i32 = 18;

    pub fn signal(_: i32, _: i32) {}

    pub fn leave_nothing_open(_: &mut Command) {}

    pub fn memory_of(_: i32) -> u64 {
        0
    }

    pub fn memory_of_this_mac() -> u64 {
        8 << 30
    }

    pub fn user_pids() -> Result<Vec<i32>, String> {
        Err("There is no Seatbelt on this system.".into())
    }

    pub enum Seen {
        Ours,
        Other,
        Dead,
    }

    pub struct Finder;

    impl Finder {
        pub fn new(_: &[String], _: &str) -> Result<Finder, String> {
            Err("There is no Seatbelt on this system.".into())
        }

        pub fn look(&self, _: i32) -> Seen {
            Seen::Other
        }

        pub fn pids(&self) -> Result<Vec<i32>, String> {
            user_pids()
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
