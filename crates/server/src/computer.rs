//! Where harness CLIs and `botctl` run: locally, over SSH, in one Docker sandbox per Orbi, or straight
//! on a Mac in one macOS sandbox per Orbi (ADR 38). Every harness command is built here. Callers ask what
//! a computer can do (`is_isolated`, `has_live_screen` …), not which kind it is.

use crate::mac_browser::Browsers;
use crate::sandbox::Sandbox;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What `Computer::read_as` says about a file or folder over `attachments::MAX_BYTES`.
pub const TOO_LARGE: &str = "larger than 25 MB";

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Local,
    Ssh {
        target: String,
        port: Option<u16>,
    },
    Docker,
    /// The Mac the server itself runs on, every Orbi in its own macOS sandbox (ADR 38).
    Mac,
}

/// What a program of the kind `Mac` may touch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Profile<'a> {
    /// A run or a command of the Orbi: its own folder, its temporary folder, the internet, the Orbi API.
    Orbi,
    /// The sign-in of a program and the one place that renews Claude Code's login: `home` and the login
    /// folder are writable, no Orbi folder is reachable. Never with the home of an Orbi.
    Login { home: &'a Path },
    /// One answer that belongs to no Orbi (memory summary, model list, status), in the empty folder
    /// `dir`. `home` is the program's HOME when it has a login there, else `dir` is.
    Oneshot {
        dir: &'a Path,
        home: Option<&'a Path>,
    },
}

/// The macOS sandbox around everything the server starts on a computer of the kind `Mac`. Built in
/// `seatbelt.rs`; `Computer` never starts a program there without it. `bot` is an Orbi id
/// (hexadecimal), folders follow from it.
pub trait Jail:
    std::fmt::Debug + Send + Sync + std::panic::UnwindSafe + std::panic::RefUnwindSafe
{
    /// The command that starts `bin` in the sandbox. The environment starts empty: `HOME`, `TMPDIR` and
    /// `PATH` come from the jail, `env` on top. `bot` is set for `Profile::Orbi` only. The caller sets the
    /// working directory and the standard streams.
    fn command(
        &self,
        profile: Profile<'_>,
        bot: Option<&str>,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<Command, String>;
    /// Like `command` for `Profile::Orbi`, marked on top, so `end_check(name)` ends exactly what this
    /// command started. For the check script of a routine: nothing of it may stay behind.
    fn check_command(
        &self,
        bot: &str,
        _name: &str,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<Command, String> {
        self.command(Profile::Orbi, Some(bot), bin, args, env)
    }
    /// Ends every process of `check_command(.., name, ..)`, also one that left its process group.
    fn end_check(&self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    /// Makes the Orbi's folders (home, workspace, browser, temporary) and ports ready for a run.
    fn prepare(&self, bot: &str) -> Result<(), String>;
    /// What the shell `script` prints for `path` (`$1`) with the size limit `$2`, read as the Orbi. Ends
    /// after 30 seconds: a pipe named like a picture would never end.
    fn read(&self, bot: &str, path: &str, script: &str) -> Result<Vec<u8>, String>;
    /// Ends every process of the Orbi, also one that left its process group.
    fn stop(&self, bot: &str) -> Result<(), String>;
    /// Ends every process this server or an earlier one for the same folders ever started in the sandbox:
    /// also a sign-in, a single answer and what is left of an Orbi that was deleted.
    fn stop_all(&self) -> Result<(), String>;
    /// Ends every process of the single answer that ran in `dir` (`Profile::Oneshot`), also one that left
    /// its process group. The others go on.
    fn end_oneshot(&self, dir: &Path) -> Result<(), String>;
    /// `on`: ends the current run and leaves the Orbi's browser open, like `Sandbox::pause`. The next
    /// `prepare` is the way back, so nothing calls it with `false` today.
    fn pause(&self, bot: &str, on: bool) -> Result<(), String>;
    /// The port of the Orbi on which the server lets it into its browser (`mac_browser.rs`).
    fn browser_port(&self, _bot: &str) -> Result<u16, String> {
        Err(NOT_BUILT.into())
    }
    /// The command that starts Google Chrome (`chrome`: the resolved app folder) in a sandbox of its own.
    /// It is driven over its standard input and output.
    fn browser(&self, _bot: &str, _chrome: &Path, _args: &[String]) -> Result<Command, String> {
        Err(NOT_BUILT.into())
    }
    /// Ends only the browser of the Orbi.
    fn end_browser(&self, _bot: &str) -> Result<(), String> {
        Ok(())
    }
    /// Asked once after a run: the sentence for the user when the jail itself ended it.
    fn finish(&self, _bot: &str) -> Result<(), String> {
        Ok(())
    }
}

/// The answer of a part of ADR 38 that is not built yet.
pub const NOT_BUILT: &str = "Direkt auf dem Mac: Dieser Teil ist noch nicht eingebaut.";

/// Stands in until `seatbelt.rs` has the real one: nothing starts, instead of starting unprotected.
#[derive(Debug)]
struct NotBuilt;

impl Jail for NotBuilt {
    fn command(
        &self,
        _: Profile<'_>,
        _: Option<&str>,
        _: &str,
        _: &[String],
        _: &[(String, String)],
    ) -> Result<Command, String> {
        Err(NOT_BUILT.into())
    }
    fn prepare(&self, _: &str) -> Result<(), String> {
        Err(NOT_BUILT.into())
    }
    fn read(&self, _: &str, _: &str, _: &str) -> Result<Vec<u8>, String> {
        Err(NOT_BUILT.into())
    }
    fn stop(&self, _: &str) -> Result<(), String> {
        Err(NOT_BUILT.into())
    }
    fn stop_all(&self) -> Result<(), String> {
        Err(NOT_BUILT.into())
    }
    fn end_oneshot(&self, _: &Path) -> Result<(), String> {
        Err(NOT_BUILT.into())
    }
    fn pause(&self, _: &str, _: bool) -> Result<(), String> {
        Err(NOT_BUILT.into())
    }
}

/// The folders of a server straight on a Mac, with every link resolved: sandbox rules compare real
/// paths (`/private/tmp`, not `/tmp`).
#[derive(Clone, Debug, Default)]
pub struct MacRoots {
    /// `DATA_DIR`
    pub data: PathBuf,
    /// `ORBITBOT_PROGRAMS_DIR`: `<name>/<version>/` and the links `bin/<name>`
    pub programs: PathBuf,
    /// `ORBITBOT_TMP_ROOT`: `<orbi id>/`, short because a Unix socket path holds 104 bytes
    pub tmp: PathBuf,
}

impl MacRoots {
    /// Makes missing folders, readable by this user only.
    pub fn open(data: &Path, programs: &Path, tmp: &Path) -> Result<MacRoots, String> {
        use std::os::unix::fs::DirBuilderExt;
        let real = |path: &Path| {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(path)
                .and_then(|()| path.canonicalize())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        Ok(MacRoots {
            data: real(data)?,
            programs: real(programs)?,
            tmp: real(tmp)?,
        })
    }

    /// The folder that is the Orbi's own computer.
    pub fn orbi(&self, bot_id: &str) -> PathBuf {
        self.data.join("bots").join(bot_id)
    }

    /// The socket of the Orbi API, the only way from an Orbi to the server.
    pub fn api_socket(&self) -> PathBuf {
        self.data.join("api/orbitbot.sock")
    }
}

#[derive(Clone, Debug)]
pub struct Computer {
    pub kind: Kind,
    pub workspace: String,
    pub bin_dir: PathBuf,
    pub port: u16,
    pub sandbox: Sandbox,
    pub mac: MacRoots,
    jail: Arc<dyn Jail>,
    /// The browsers of the Orbis, only for the kind `Mac`
    browsers: Option<Arc<Browsers>>,
    /// The `ssh` program; tests point it at a stand-in.
    ssh_program: String,
    /// By Orbi: held while its computer is made ready (`prepare_alone`).
    preparing: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl Computer {
    /// Makes the Orbi's computer ready with `work`, never twice at a time: a turn that was ended does not
    /// wait for its own preparation, which may still start the container when the next turn comes.
    /// `ended`: the turn is over, so its preparation must not begin any more. Blocks.
    pub(crate) fn prepare_alone<T>(
        &self,
        bot_id: &str,
        ended: impl FnOnce() -> bool,
        work: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let one = crate::runner::lock(&self.preparing)
            .entry(bot_id.to_owned())
            .or_default()
            .clone();
        let _alone = crate::runner::lock(&one);
        if ended() {
            return Err("the run was ended".into());
        }
        work()
    }

    pub fn parse(
        spec: &str,
        workspace: String,
        bin_dir: PathBuf,
        port: u16,
    ) -> Result<Computer, String> {
        let kind = if spec == "local" {
            Kind::Local
        } else if spec == "docker" {
            Kind::Docker
        } else if spec == "mac" {
            Kind::Mac
        } else {
            let rest = spec
                .strip_prefix("ssh://")
                .ok_or("COMPUTER must be `local`, `docker`, `mac` or `ssh://user@host[:port]`")?;
            let (target, port) = match rest.rsplit_once(':') {
                Some((t, p)) => (
                    t,
                    Some(
                        p.parse::<u16>()
                            .map_err(|_| "COMPUTER has a bad SSH port")?,
                    ),
                ),
                None => (rest, None),
            };
            let ok = |s: &str| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            };
            match target.split_once('@') {
                Some((user, host)) if ok(user) && ok(host) => {}
                _ => return Err("COMPUTER needs ssh://user@host[:port]".into()),
            }
            if !workspace.starts_with('/') {
                return Err(
                    "COMPUTER_WORKSPACE must be an absolute path on the SSH computer".into(),
                );
            }
            Kind::Ssh {
                target: target.into(),
                port,
            }
        };
        Ok(Computer {
            kind,
            workspace,
            bin_dir,
            port,
            sandbox: Sandbox::default(),
            mac: MacRoots::default(),
            jail: Arc::new(NotBuilt),
            browsers: None,
            ssh_program: "ssh".into(),
            preparing: Arc::default(),
        })
    }

    pub fn with_sandbox(
        mut self,
        image: String,
        memory: String,
        cpus: String,
        socket_dir: PathBuf,
    ) -> Self {
        self.sandbox = Sandbox {
            image,
            memory,
            cpus,
            socket_dir,
            ..Sandbox::default()
        };
        self
    }

    /// Tests: use a stand-in for the `docker` program.
    #[cfg(test)]
    pub fn with_docker_program(mut self, program: &str) -> Self {
        self.sandbox.program = program.into();
        self
    }

    /// The folders and the sandbox of the kind `Mac`.
    pub fn with_mac(mut self, roots: MacRoots) -> Self {
        self.jail = Arc::new(crate::seatbelt::Seatbelt::new(
            roots.clone(),
            &self.bin_dir,
            self.port,
        ));
        self.browsers = Some(Arc::new(Browsers::new(roots.clone(), self.jail.clone())));
        self.mac = roots;
        self
    }

    #[cfg(test)]
    pub fn with_jail(mut self, jail: Arc<dyn Jail>) -> Self {
        self.browsers = Some(Arc::new(Browsers::new(self.mac.clone(), jail.clone())));
        self.jail = jail;
        self
    }

    #[cfg(test)]
    pub fn set_browsers(&mut self, idle: Duration, find: fn() -> Option<PathBuf>) {
        self.browsers = Some(Arc::new(
            Browsers::new(self.mac.clone(), self.jail.clone()).with(idle, find),
        ));
    }

    #[cfg(test)]
    pub fn browsers(&self) -> &Browsers {
        self.browsers.as_deref().expect("a Mac has browsers")
    }

    /// The name in `GET /api/state`.
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Local => "local",
            Kind::Ssh { .. } => "ssh",
            Kind::Docker => "docker",
            Kind::Mac => "mac",
        }
    }

    /// Every Orbi is locked into its own area: what it deletes there is its own, and the server reads
    /// and starts things for it only inside (`read_as`, `command` with an Orbi).
    pub fn is_isolated(&self) -> bool {
        matches!(self.kind, Kind::Docker | Kind::Mac)
    }

    /// The user can watch and use a screen of this computer in the app.
    pub fn has_live_screen(&self) -> bool {
        matches!(self.kind, Kind::Docker | Kind::Ssh { .. })
    }

    /// The Orbi's own browser is on that screen, so the user can show it a task there.
    pub fn can_teach(&self) -> bool {
        self.kind == Kind::Docker
    }

    /// The server can type the user's card into a shop's checkout (ADR 31).
    pub fn can_pay_in_browser(&self) -> bool {
        self.kind == Kind::Docker
    }

    /// An Orbi can have a browser of its own here. On a Mac that takes Google Chrome and `agent-browser`,
    /// looked up each time: the user may install or delete Chrome while the server runs.
    pub fn can_browse(&self) -> bool {
        self.kind != Kind::Mac || self.ready_browsers().is_some()
    }

    /// What is missing for the browser on a Mac: `chrome` the user installs himself, `loading` comes on
    /// its own.
    pub fn browser_missing(&self) -> Option<&'static str> {
        let browsers = self.browsers.as_ref()?;
        if !browsers.has_chrome() {
            Some("chrome")
        } else if !browsers.has_driver() {
            Some("loading")
        } else {
            None
        }
    }

    fn ready_browsers(&self) -> Option<&Browsers> {
        self.browsers.as_deref().filter(|b| b.ready())
    }

    /// Speech input can be installed or configured.
    pub fn has_speech(&self) -> bool {
        self.kind != Kind::Mac
    }

    /// Plugins may start a program next to the server.
    pub fn has_command_servers(&self) -> bool {
        self.kind != Kind::Mac
    }

    /// Docker runs the Orbis: images, containers and their tidying exist.
    pub fn uses_containers(&self) -> bool {
        self.kind == Kind::Docker
    }

    /// The programs are OrbitBot's own copies in `MacRoots::programs`, never the user's.
    pub fn has_own_programs(&self) -> bool {
        self.kind == Kind::Mac
    }

    /// A command of an Orbi runs where OrbitBot itself could be in reach, so one that aims at it is
    /// refused (ADR 35). Only a container keeps the server out of reach without that.
    pub fn guards_own_app(&self) -> bool {
        self.kind != Kind::Docker
    }

    /// The Orbi's commands run in the home of the user the server runs as.
    pub fn shares_home(&self) -> bool {
        self.kind == Kind::Local
    }

    /// Orbis reach the server through the Unix socket of the Orbi API.
    pub fn uses_api_socket(&self) -> bool {
        self.kind != Kind::Local
    }

    /// The folder that counts as the Orbi's own computer, as the Orbi sees it. None: it shares one.
    pub fn own_root(&self, bot_id: &str) -> Option<String> {
        match self.kind {
            Kind::Docker => Some(self.sandbox.bot_dir().into()),
            Kind::Mac => Some(self.mac.orbi(bot_id).display().to_string()),
            Kind::Local | Kind::Ssh { .. } => None,
        }
    }

    /// `ORBITBOT_SCREEN_MODE` for `botctl screen`.
    pub fn screen_mode(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Docker => Some("x11"),
            Kind::Ssh { .. } => Some("mac"),
            Kind::Mac => Some("none"),
            Kind::Local => None,
        }
    }

    pub fn is_ssh(&self) -> bool {
        matches!(self.kind, Kind::Ssh { .. })
    }

    /// The environment that makes Claude Code keep its login in the folder `login` (ADR 37), as the
    /// program on this computer sees it. The user's connectors on claude.ai stay out: an Orbi has only
    /// the apps OrbitBot gives it.
    pub fn claude_login_env(&self, login: &Path) -> Vec<(String, String)> {
        let folder = if self.uses_containers() {
            crate::sandbox::CLAUDE_LOGIN.into()
        } else {
            login.display().to_string()
        };
        vec![
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR".into(), folder),
            ("ENABLE_CLAUDEAI_MCP_SERVERS".into(), "false".into()),
        ]
    }

    /// A command of Claude Code that may write its login folder: it reports, renews or ends the login.
    /// Not for SSH computers.
    pub fn claude_keeper(
        &self,
        args: &[&str],
        home: &Path,
        login: &Path,
    ) -> Result<String, String> {
        let mut env = self.claude_login_env(login);
        // Asked every few minutes: no statistics and nothing else on the side.
        env.push((
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
            "1".into(),
        ));
        if self.uses_containers() {
            return self.sandbox.claude_keeper(args, &env, Some(home), login);
        }
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let command = if self.kind == Kind::Mac {
            let mut c = self
                .jail
                .command(Profile::Login { home }, None, "claude", &args, &env)?;
            c.current_dir(home);
            c
        } else {
            env.push(("HOME".into(), home.display().to_string()));
            self.command("claude", &args, &env, None)
        };
        let out = limited_output(command).map_err(|e| format!("claude: {e}"))?;
        command_result("claude", out)
    }

    /// A login command under a pseudo terminal (`script`), with `home` as HOME and, for Claude Code,
    /// its login folder. SSH computers sign in on that computer.
    pub fn interactive(
        &self,
        bin: &str,
        args: &[&str],
        home: &Path,
        env: &[(&str, &str)],
        claude_login: Option<&Path>,
        name: &str,
    ) -> Result<Command, String> {
        let login_env = claude_login.map_or_else(Vec::new, |dir| self.claude_login_env(dir));
        let env: Vec<(&str, &str)> = env
            .iter()
            .copied()
            .chain(login_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .collect();
        // A very wide terminal keeps long sign-in links on one line.
        let line = format!(
            "stty cols 4000 rows 50 2>/dev/null; exec {}",
            std::iter::once(bin)
                .chain(args.iter().copied())
                .map(quote)
                .collect::<Vec<_>>()
                .join(" ")
        );
        match self.kind {
            Kind::Docker => self
                .sandbox
                .interactive(&line, home, &env, claude_login, name),
            Kind::Local => {
                let mut c = Command::new("script");
                let path = std::env::var("PATH").unwrap_or_default();
                c.args(["-qfec", &line, "/dev/null"])
                    .env("HOME", home)
                    .env("NO_OPEN_BROWSER", "1")
                    .env("BROWSER", "true")
                    .env("PATH", format!("{}:{path}", self.bin_dir.display()))
                    .envs(env)
                    .env_remove("AUTH_PASSWORD")
                    .env_remove("ORBITBOT_VAULT_KEY");
                Ok(c)
            }
            Kind::Mac => {
                let env: Vec<(String, String)> = [("NO_OPEN_BROWSER", "1"), ("BROWSER", "true")]
                    .into_iter()
                    .chain(env)
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect();
                // The `script` of macOS takes the command as words, after the file it records to.
                let args = ["-q", "/dev/null", "/bin/sh", "-c", &line].map(String::from);
                let profile = Profile::Login { home };
                let mut c = self
                    .jail
                    .command(profile, None, "/usr/bin/script", &args, &env)?;
                // The sandbox cannot look into the folder of the server, and Claude Code ends without one.
                c.current_dir(home);
                Ok(c)
            }
            Kind::Ssh { .. } => Err("Login on SSH computers runs there".into()),
        }
    }

    pub fn botctl(&self) -> String {
        match self.kind {
            Kind::Local | Kind::Mac => self.bin_dir.join("botctl").display().to_string(),
            Kind::Ssh { .. } => "botctl".into(),
            Kind::Docker => "/usr/local/bin/botctl".into(),
        }
    }

    pub fn bot_dir(&self, local: &Path, bot_id: &str) -> String {
        match self.kind {
            Kind::Local => local.display().to_string(),
            Kind::Ssh { .. } => format!("{}/.orbitbot/bots/{bot_id}", self.workspace),
            Kind::Docker => self.sandbox.bot_dir().into(),
            Kind::Mac => self.mac.orbi(bot_id).display().to_string(),
        }
    }

    /// The harness working directory as seen by the harness.
    pub fn run_workspace(&self, bot_id: &str) -> String {
        match self.own_root(bot_id) {
            Some(root) => format!("{root}/workspace"),
            None => self.workspace.clone(),
        }
    }

    pub fn prompts_dir(&self, local: &Path) -> String {
        match self.kind {
            Kind::Local | Kind::Mac => local.display().to_string(),
            Kind::Ssh { .. } => format!("{}/.orbitbot/prompts", self.workspace),
            Kind::Docker => self.sandbox.prompts_dir().into(),
        }
    }

    pub fn memory_file(&self, local: &Path, bot_id: &str) -> String {
        match self.kind {
            Kind::Local | Kind::Mac => local.display().to_string(),
            Kind::Ssh { .. } => format!("{}/MEMORY.md", self.bot_dir(local, bot_id)),
            Kind::Docker => "/orbitbot/MEMORY.md".into(),
        }
    }

    pub fn user_file(&self, local: &Path, bot_id: &str) -> String {
        match self.kind {
            Kind::Local | Kind::Mac => local.display().to_string(),
            Kind::Ssh { .. } => format!("{}/.orbitbot/bots/{bot_id}/USER.md", self.workspace),
            Kind::Docker => "/orbitbot/USER.md".into(),
        }
    }

    pub fn api_url(&self, bot_id: &str) -> String {
        match self.kind {
            Kind::Local => format!("http://127.0.0.1:{}", self.port),
            Kind::Ssh { .. } => format!("unix:{}", socket(bot_id)),
            Kind::Docker => self.sandbox.api_url(),
            Kind::Mac => format!("unix:{}", self.mac.api_socket().display()),
        }
    }

    pub fn harness_command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        bot_id: &str,
    ) -> Command {
        match self.kind {
            Kind::Docker => self.sandbox.harness_command(bin, args, env, bot_id),
            _ => self.command(bin, args, env, Some(bot_id)),
        }
    }

    /// One plain harness answer that belongs to no Orbi (the memory summary), started in an
    /// empty folder: `dir` here, a fresh temporary folder over SSH, a throwaway container named
    /// `name` with `home` and, for Claude Code, its login folder in Docker. End it with `end_oneshot`.
    #[allow(clippy::too_many_arguments)]
    pub fn oneshot_command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        home: Option<&Path>,
        claude_login: Option<&Path>,
        dir: &Path,
        name: &str,
    ) -> Result<Command, String> {
        match self.kind {
            Kind::Local => {
                let mut c = self.command(bin, args, env, None);
                c.current_dir(dir);
                Ok(c)
            }
            Kind::Mac => {
                let mut c =
                    self.jail
                        .command(Profile::Oneshot { dir, home }, None, bin, args, env)?;
                c.current_dir(dir);
                Ok(c)
            }
            Kind::Docker => self
                .sandbox
                .oneshot_command(bin, args, env, home, claude_login, name),
            Kind::Ssh { .. } => {
                let script = "d=$(mktemp -d) || exit 1; cd \"$d\" || exit 1; \"$@\"; s=$?; cd /; rm -rf \"$d\"; exit \"$s\"";
                let mut wrapped: Vec<String> = ["-c", script, "sh", bin].map(String::from).into();
                wrapped.extend(args.iter().cloned());
                Ok(self.command("sh", &wrapped, env, None))
            }
        }
    }

    /// Cleans up after `oneshot_command`: a container that outlived its stopped client; straight on a Mac
    /// whatever the program left running and its folder.
    pub fn end_oneshot(&self, name: &str) {
        match self.kind {
            Kind::Docker => self.sandbox.remove_throwaway(name),
            Kind::Mac => {
                let dir = self.mac.tmp.join(name);
                if let Err(e) = self.jail.end_oneshot(&dir) {
                    warn!("computer", "Could not end the programs of an answer: {e}");
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
            _ => {}
        }
    }

    pub fn command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        run_for: Option<&str>,
    ) -> Command {
        self.command_marked(bin, args, env, run_for, None)
    }

    /// The command of a check script. On a Mac `end_check(name)` ends what it left behind; elsewhere
    /// the script looks after that itself (`routine/check.rs`).
    pub fn check_command(
        &self,
        name: &str,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        run_for: Option<&str>,
    ) -> Command {
        self.command_marked(bin, args, env, run_for, Some(name))
    }

    pub fn end_check(&self, name: &str) -> Result<(), String> {
        match self.kind {
            Kind::Mac => self.jail.end_check(name),
            _ => Ok(()),
        }
    }

    fn command_marked(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        run_for: Option<&str>,
        check: Option<&str>,
    ) -> Command {
        match &self.kind {
            Kind::Local => {
                let mut c = Command::new(bin);
                let path = std::env::var("PATH").unwrap_or_default();
                c.args(args)
                    .current_dir(&self.workspace)
                    .env_remove("AUTH_PASSWORD")
                    .env_remove("ORBITBOT_VAULT_KEY")
                    .env("PATH", format!("{}:{path}", self.bin_dir.display()))
                    .envs(env.iter().map(|(k, v)| (k, v)));
                c
            }
            Kind::Docker => self.sandbox.command(
                bin,
                args,
                env,
                run_for.expect("Docker harness commands need an Orbi id"),
            ),
            Kind::Mac => {
                // Without an Orbi there is no folder the command may touch: it does not start.
                let Some(bot) = run_for else {
                    return failing("a command on this Mac needs an Orbi");
                };
                let mut env = env.to_vec();
                if let Some(browsers) = self.ready_browsers() {
                    // The server itself uses the browser too, also without a run (`browser_form.rs`).
                    // In a run the way is there. Its ports must not change: the sandbox of the run
                    // knows only those.
                    if bin == crate::mac_browser::COMMAND
                        && !browsers.is_open(bot)
                        && let Err(error) = self.open_browser(browsers, bot)
                    {
                        return failing(&format!("browser: {error}"));
                    }
                    env.extend(browsers.env(bot));
                }
                let command = match check {
                    Some(name) => self.jail.check_command(bot, name, bin, args, &env),
                    None => self.jail.command(Profile::Orbi, Some(bot), bin, args, &env),
                };
                match command {
                    Ok(mut c) => {
                        c.current_dir(self.run_workspace(bot));
                        c
                    }
                    Err(error) => failing(&error),
                }
            }
            Kind::Ssh { .. } => {
                // Values (API keys, secrets, the Orbi token) never go into the ssh argument
                // list: every process on both computers can read it with `ps`.
                let env_file = match self.stage_env(env) {
                    Ok(file) => file,
                    Err(error) => return failing(&error),
                };
                let remote = ssh_remote(&self.workspace, bin, args, env_file.as_deref(), run_for);
                let tunnel = match run_for {
                    Some(id) => vec![
                        "-o".into(),
                        "ExitOnForwardFailure=yes".into(),
                        "-R".into(),
                        format!(
                            "{}:{}",
                            socket(id),
                            self.sandbox.socket_dir.join("orbitbot.sock").display()
                        ),
                    ],
                    None => vec![],
                };
                let mut c = self.ssh(&tunnel);
                c.args(["--", &remote]);
                c
            }
        }
    }

    /// Writes `env` to a private (mode 0600) file on the SSH computer, sent over ssh's standard
    /// input, and returns its path. The command sources the file and deletes it right away.
    fn stage_env(&self, env: &[(String, String)]) -> Result<Option<String>, String> {
        if env.is_empty() {
            return Ok(None);
        }
        let body = env_file_body(env)?;
        let mut child = self
            .ssh(&[])
            .args([
                "--",
                "umask 077; f=$(mktemp \"${TMPDIR:-/tmp}/orbitbot-env.XXXXXXXX\") || exit 1; \
                 cat > \"$f\" || { rm -f \"$f\"; exit 1; }; printf %s \"$f\"",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                format!("Die Umgebung für den Befehl konnte nicht übertragen werden: {error}")
            })?;
        let written = child
            .stdin
            .take()
            .map(|mut stdin| stdin.write_all(body.as_bytes()))
            .transpose();
        let output = child.wait_with_output();
        let path = output
            .ok()
            .filter(|output| output.status.success() && written.is_ok())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|path| path.starts_with('/'));
        path.map(Some).ok_or_else(|| {
            "Die Umgebung für den Befehl konnte nicht auf den Computer übertragen werden."
                .to_string()
        })
    }

    /// `keep`: see `Sandbox::prepare`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_run(
        &self,
        bot_id: &str,
        harness: &str,
        prompts: &Path,
        data_dir: &Path,
        claude_login: Option<&Path>,
        keep: Duration,
        files: &[crate::db::Attachment],
    ) -> Result<(), String> {
        match self.kind {
            Kind::Local => Ok(()),
            Kind::Docker => {
                self.sandbox
                    .prepare(bot_id, harness, prompts, data_dir, claude_login, keep)
            }
            Kind::Mac => {
                valid_id(bot_id)?;
                let Some(browsers) = self.ready_browsers() else {
                    return self.jail.prepare(bot_id);
                };
                browsers.end_outdated(bot_id);
                self.open_browser(browsers, bot_id)
                    .map(|()| browsers.run_started(bot_id))
                    .or_else(|error| {
                        // The Orbi can do everything else; `botctl browser` says that it does not answer.
                        warn!("browser", "No browser for {bot_id}: {error}");
                        self.jail.prepare(bot_id)
                    })
            }
            Kind::Ssh { .. } => {
                self.prepare_ssh(bot_id, prompts, data_dir)?;
                self.push_attachments(bot_id, data_dir, files)
            }
        }
    }

    /// `prepare_run` for the server's own call on a session (`compaction.rs`): no browser opens, and a
    /// container the Orbi has stays as it is.
    pub fn prepare_quiet(
        &self,
        bot_id: &str,
        harness: &str,
        prompts: &Path,
        data_dir: &Path,
        claude_login: Option<&Path>,
    ) -> Result<(), String> {
        if self.kind == Kind::Mac {
            valid_id(bot_id)?;
            return self.jail.prepare(bot_id);
        }
        let keep = Duration::MAX;
        self.prepare_run(bot_id, harness, prompts, data_dir, claude_login, keep, &[])
    }

    /// The end of such a call. `ended`: it was cut off; in a container or over SSH only its client is
    /// gone then, the program there is ended here.
    pub fn finish_quiet(&self, bot_id: &str, data_dir: &Path, ended: bool) -> Result<(), String> {
        if ended && matches!(self.kind, Kind::Docker | Kind::Ssh { .. }) {
            self.pause_run(bot_id)?;
        }
        if self.kind == Kind::Mac {
            return self.jail.finish(bot_id);
        }
        self.finish_run(bot_id, data_dir)
    }

    /// Makes the Orbi's folders and the way to its browser ready.
    fn open_browser(&self, browsers: &Browsers, bot_id: &str) -> Result<(), String> {
        browsers.before_run(bot_id);
        self.jail.prepare(bot_id)?;
        browsers.open(bot_id)
    }

    /// The Orbi stopped working; its browser may go when nobody needs it.
    fn rest_browser(&self, bot_id: &str) {
        if let Some(browsers) = &self.browsers {
            browsers.run_ended(bot_id);
        }
    }

    /// The page in the Orbi's browser waits for a code or a tap on the user's phone. Only a browser
    /// straight on a Mac ends soon after the run and has to be told.
    pub(crate) fn wait_for_user(&self, bot_id: &str) {
        if let Some(browsers) = &self.browsers {
            browsers.wait_for_user(bot_id);
        }
    }

    fn close_browser(&self, bot_id: &str) {
        if let Some(browsers) = &self.browsers {
            browsers.close(bot_id);
        }
    }

    pub fn finish_run(&self, bot_id: &str, data_dir: &Path) -> Result<(), String> {
        self.rest_browser(bot_id);
        if self.kind == Kind::Mac {
            return self.jail.finish(bot_id);
        }
        if !matches!(self.kind, Kind::Ssh { .. }) {
            return Ok(());
        }
        let bot_dir = format!("{}/.orbitbot/bots/{bot_id}", self.workspace);
        for (name, target) in [
            (
                "MEMORY.md",
                data_dir.join("bots").join(bot_id).join("MEMORY.md"),
            ),
            (
                "USER.md",
                data_dir.join("bots").join(bot_id).join("USER.md"),
            ),
        ] {
            let file = quote(&format!("{bot_dir}/{name}"));
            let original = quote(&format!("{bot_dir}/{name}.before-run"));
            let remote = format!(
                "if cmp -s {original} {file}; then exit 3; fi; test -f {file} && cat -- {file}"
            );
            let output = self
                .ssh(&[])
                .args(["--", &remote])
                .output()
                .map_err(|e| format!("SSH memory read: {e}"))?;
            match output.status.code() {
                Some(3) => continue,
                Some(0) => {}
                _ => return Err(format!("Could not copy {name} back from the SSH computer")),
            }
            save_memory(&target, bot_id, &output.stdout)
                .map_err(|e| format!("Save SSH memory {name}: {e}"))?;
            // Saved here: the next turn has nothing to bring back. Without this it would look again
            // and find it all here already.
            let _ = self
                .ssh(&[])
                .args(["--", &format!("cp -- {file} {original}")])
                .output();
        }
        Ok(())
    }

    /// Brings back what an earlier turn wrote into its memory files and `finish_run` could not
    /// fetch (the line was down, the server stopped): the copies from here would overwrite it.
    fn rescue_memory(&self, bot_id: &str, bot_dir: &str, home: &Path) -> Result<(), String> {
        let remote = |script: String| -> Result<String, String> {
            let out = self
                .ssh(&[])
                .args(["--", &script])
                .output()
                .map_err(|e| format!("SSH memory read: {e}"))?;
            if !out.status.success() {
                return Err(
                    "Could not bring back what the last turn saved on the SSH computer".into(),
                );
            }
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let dir = quote(bot_dir);
        let changed = remote(format!(
            "cd {dir} && for f in MEMORY.md USER.md; do if test -f $f && test -f $f.before-run && ! cmp -s $f.before-run $f; then echo $f; fi; done"
        ))?;
        for name in ["MEMORY.md", "USER.md"] {
            if !changed.lines().any(|line| line.trim() == name) {
                continue;
            }
            let base = remote(format!("cat -- {dir}/{name}.before-run"))?;
            let mine = remote(format!("cat -- {dir}/{name}"))?;
            let target = home.join(name);
            let here = match std::fs::read(&target) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(format!("Read {name}: {e}")),
            };
            let merged = merge_again(&base, &mine, &here);
            if merged != here {
                save_memory(&target, bot_id, merged.as_bytes())
                    .map_err(|e| format!("Save SSH memory {name}: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn pause_run(&self, bot_id: &str) -> Result<(), String> {
        match self.kind {
            Kind::Local => Ok(()),
            Kind::Docker => self.sandbox.pause(bot_id),
            Kind::Mac => {
                self.rest_browser(bot_id);
                self.jail.pause(bot_id, true)
            }
            Kind::Ssh { .. } => {
                let pid = quote(&pid_file(bot_id));
                let remote = format!(
                    "if [ -r {pid} ]; then read -r p < {pid}; \
                     case \"$p\" in ''|0*|*[!0-9]*) exit 0;; esac; \
                     /bin/kill -TERM -- \"-$p\" 2>/dev/null || true; \
                     n=0; while /bin/kill -0 \"$p\" 2>/dev/null && [ \"$n\" -lt 50 ]; do sleep 0.1; n=$((n+1)); done; \
                     /bin/kill -KILL -- \"-$p\" 2>/dev/null || true; fi"
                );
                let mut end = self.ssh(&[]);
                end.args(["--", &remote]);
                let out = limited_output(end).map_err(|e| format!("SSH pause: {e}"))?;
                if out.status.success() {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().into())
                }
            }
        }
    }

    /// Ends whatever the Orbis and the programs of the server left running straight on a Mac. For the start
    /// and the end of the server; on every other computer nothing of it is next to the server.
    pub fn stop_all(&self) -> Result<(), String> {
        match self.kind {
            Kind::Mac => {
                if let Some(browsers) = &self.browsers {
                    browsers.close_all();
                }
                self.jail.stop_all()
            }
            _ => Ok(()),
        }
    }

    pub fn stop_run(&self, bot_id: &str, data_dir: &Path) -> Result<(), String> {
        match self.kind {
            Kind::Local => Ok(()),
            Kind::Docker => self.sandbox.stop(bot_id, data_dir),
            Kind::Mac => {
                self.close_browser(bot_id);
                self.jail.stop(bot_id)
            }
            Kind::Ssh { .. } => {
                let bot_dir = format!("{}/.orbitbot/bots/{bot_id}", self.workspace);
                let pid = pid_file(bot_id);
                let remote = format!(
                    "mkdir -p {bot_dir} && touch {stop}; \
                     p=; if [ -r {pid} ]; then read -r p < {pid}; fi; \
                     case \"$p\" in ''|0*|*[!0-9]*) ;; *) \
                     /bin/kill -TERM -- \"-$p\" 2>/dev/null || true; \
                     n=0; while /bin/kill -0 \"$p\" 2>/dev/null && [ \"$n\" -lt 50 ]; do sleep 0.1; n=$((n+1)); done; \
                     /bin/kill -KILL -- \"-$p\" 2>/dev/null || true;; esac; \
                     if command -v agent-browser >/dev/null; then \
                     timeout 5 agent-browser --session {browser_session} close >/dev/null 2>&1 || true; fi",
                    bot_dir = quote(&bot_dir),
                    stop = quote(&format!("{bot_dir}/run.stop")),
                    pid = quote(&pid),
                    browser_session = quote(&format!("orbitbot-{bot_id}")),
                );
                let mut end = self.ssh(&[]);
                end.args(["--", &remote]);
                let out = limited_output(end).map_err(|e| format!("SSH stop: {e}"))?;
                if out.status.success() {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().into())
                }
            }
        }
    }

    /// What the shell `script` prints for `path` (`$1`, with the size limit as `$2`), run inside the
    /// Orbi's own area, as the Orbi: it can pass on only what it can read. Blocking.
    pub fn read_as(&self, bot_id: &str, path: &str, script: &str) -> Result<Vec<u8>, String> {
        const MAX: usize = crate::attachments::MAX_BYTES;
        let bytes = match self.kind {
            Kind::Docker => {
                let name = crate::sandbox::container_name(bot_id);
                let most = (MAX + 1).to_string();
                // `timeout`: a pipe named like a picture would never end.
                let read: [&str; 10] = [
                    "exec", &name, "timeout", "30", "sh", "-c", script, "sh", path, &most,
                ];
                let output = self.sandbox.docker_within(Duration::from_secs(60), &read)?;
                if !output.status.success() {
                    return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
                }
                output.stdout
            }
            Kind::Mac => self.jail.read(bot_id, path, script)?,
            Kind::Local | Kind::Ssh { .. } => return Err("the Orbis share this computer".into()),
        };
        if bytes.len() > MAX {
            return Err(TOO_LARGE.into());
        }
        Ok(bytes)
    }

    /// Reset recreates a Docker sandbox while keeping its state. Wipe also clears the
    /// workspace, browser and logins, but never memory, chats or routines.
    pub fn reset_bot(&self, bot_id: &str, data_dir: &Path, wipe: bool) -> Result<(), String> {
        valid_id(bot_id)?;
        match self.kind {
            Kind::Docker => self.sandbox.remove_container(bot_id)?,
            Kind::Mac => self.stop_run(bot_id, data_dir)?,
            Kind::Local | Kind::Ssh { .. } => {}
        }
        if !wipe {
            return Ok(());
        }
        if let Kind::Ssh { .. } = self.kind {
            let dir = quote(&format!("{}/.orbitbot/bots/{bot_id}", self.workspace));
            let remote = format!(
                "if [ -d {dir} ]; then {}find {dir} -mindepth 1 -maxdepth 1 ! -name MEMORY.md -exec rm -rf -- {{}} +; fi",
                open_folders_line(&dir)
            );
            let out = self
                .ssh(&[])
                .args(["--", &remote])
                .output()
                .map_err(|e| format!("SSH wipe: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "SSH wipe: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
        if self.kind == Kind::Mac {
            remove_dir(&self.mac.tmp.join(bot_id))?;
        }
        wipe_dir(&data_dir.join("bots").join(bot_id))
    }

    /// Removes everything the server and the computer keep for a deleted Orbi.
    pub fn cleanup_bot(&self, bot_id: &str, data_dir: &Path) -> Result<(), String> {
        valid_id(bot_id)?;
        match self.kind {
            Kind::Docker => return self.sandbox.cleanup(bot_id, data_dir),
            Kind::Ssh { .. } => {
                let dir = quote(&format!("{}/.orbitbot/bots/{bot_id}", self.workspace));
                let remote = format!(
                    "{}rm -rf -- {dir} {} {}",
                    open_folders_line(&dir),
                    quote(&socket(bot_id)),
                    quote(&pid_file(bot_id)),
                );
                let out = self
                    .ssh(&[])
                    .args(["--", &remote])
                    .output()
                    .map_err(|e| format!("SSH cleanup: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "SSH cleanup: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
            Kind::Mac => {
                self.stop_run(bot_id, data_dir)?;
                remove_dir(&self.mac.tmp.join(bot_id))?;
                let ports = data_dir.join("sandbox").join(format!("{bot_id}.json"));
                match std::fs::remove_file(ports) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(format!("Orbi ports: {e}"));
                    }
                    _ => {}
                }
            }
            Kind::Local => {}
        }
        remove_dir(&data_dir.join("bots").join(bot_id))
    }

    /// Asking for the programs goes through docker or SSH, which can take long or hang.
    pub fn answers_slowly(&self) -> bool {
        matches!(self.kind, Kind::Docker | Kind::Ssh { .. })
    }

    /// Which of these programs the computer has. An error is no "none": the computer did not answer.
    pub fn installed(&self, bins: &[&str], limit: Duration) -> Result<Vec<String>, String> {
        let list: Vec<String> = bins.iter().map(|bin| quote(bin)).collect();
        let script = format!(
            "for bin in {}; do command -v \"$bin\" >/dev/null 2>&1 && echo \"$bin\"; done; true",
            list.join(" ")
        );
        let said = match self.kind {
            Kind::Docker => self.sandbox.ask(&script, limit)?,
            // Only OrbitBot's own copy counts, never a program of the user.
            Kind::Mac => {
                let own = self.mac.programs.join("bin");
                let found = bins.iter().filter(|bin| own.join(bin).is_file());
                return Ok(found.map(|bin| bin.to_string()).collect());
            }
            Kind::Local => {
                let mut c = Command::new("sh");
                c.args(["-c", &script]);
                command_result("sh", output_within(c, limit)?)?
            }
            Kind::Ssh { .. } => {
                let mut c = self.ssh(&[]);
                // Whatever the login shell there is, `sh` reads the loop.
                c.args(["--", &format!("sh -c {}", quote(&script))]);
                command_result("ssh", output_within(c, limit)?)?
            }
        };
        Ok(said.lines().map(|line| line.trim().to_string()).collect())
    }

    /// Cores and bytes of memory of the computer the Orbis run on: with Docker what Docker has (a
    /// server, or its VM), over SSH the other machine, else this one. Blocking.
    pub fn resources(&self, limit: Duration) -> Result<(u32, u64), String> {
        const SCRIPT: &str = "getconf _NPROCESSORS_ONLN; if [ -r /proc/meminfo ]; then awk '/^MemTotal:/{printf \"%.0f\\n\", $2 * 1024}' /proc/meminfo; else PATH=\"$PATH:/usr/sbin\" sysctl -n hw.memsize; fi";
        let said = match self.kind {
            Kind::Docker => {
                let mut c = Command::new(&self.sandbox.program);
                c.args(["info", "--format", "{{.NCPU}} {{.MemTotal}}"]);
                command_result("docker", output_within(c, limit)?)?
            }
            Kind::Local | Kind::Mac => {
                let mut c = Command::new("sh");
                c.args(["-c", SCRIPT]);
                command_result("sh", output_within(c, limit)?)?
            }
            Kind::Ssh { .. } => {
                let mut c = self.ssh(&[]);
                c.args(["--", &format!("sh -c {}", quote(SCRIPT))]);
                command_result("ssh", output_within(c, limit)?)?
            }
        };
        let mut words = said.split_whitespace();
        let cores = words.next().and_then(|n| n.parse().ok());
        let memory = words.next().and_then(|n| n.parse().ok());
        match (cores, memory) {
            (Some(cores @ 1..), Some(memory @ 1..)) => Ok((cores, memory)),
            _ => Err("the computer did not say what it has".into()),
        }
    }

    /// Runs a short command on the computer and returns its stdout, or why it failed.
    pub fn output(&self, bin: &str, args: &[&str], home: Option<&Path>) -> Result<String, String> {
        if self.kind == Kind::Docker {
            return self.sandbox.output(bin, args, home);
        }
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let out = if self.kind == Kind::Mac {
            let name = crate::sandbox::query_name();
            let dir = self.mac.tmp.join(&name);
            std::fs::create_dir(&dir).map_err(|e| format!("{bin}: {e}"))?;
            let out = self
                .oneshot_command(bin, &args, &[], home, None, &dir, &name)
                .and_then(limited_output);
            self.end_oneshot(&name);
            out
        } else {
            limited_output(self.command(bin, &args, &[], None))
        }
        .map_err(|e| format!("{bin}: {e}"))?;
        command_result(bin, out)
    }

    fn prepare_ssh(&self, bot_id: &str, prompts: &Path, data_dir: &Path) -> Result<(), String> {
        let prompt_dir = self.prompts_dir(prompts);
        let bot_dir = self.bot_dir(&data_dir.join("bots").join(bot_id), bot_id);
        let root = format!("{}/.orbitbot", self.workspace);
        let setup = format!(
            "rm -f {} {}; rm -f {}; mkdir -p {} {} {}",
            quote(&socket(bot_id)),
            quote(&pid_file(bot_id)),
            quote(&format!("{bot_dir}/run.stop")),
            quote(&prompt_dir),
            quote(&bot_dir),
            quote(&root),
        );
        let out = self
            .ssh(&[])
            .args(["--", &setup])
            .output()
            .map_err(|e| format!("ssh: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().into());
        }
        // `USER.md` here is this turn's copy of the shared one: the end of the turn merges it back.
        self.rescue_memory(bot_id, &bot_dir, &data_dir.join("bots").join(bot_id))?;
        self.push_tar(prompts, &prompt_dir, ".")?;
        self.push_tar(data_dir, &root, &format!("bots/{bot_id}/MEMORY.md"))?;
        let snapshot = format!(
            "cd {} && rm -f USER.md && cat > USER.md && cp MEMORY.md MEMORY.md.before-run && cp USER.md USER.md.before-run",
            quote(&bot_dir),
        );
        let user = std::fs::File::open(data_dir.join("bots").join(bot_id).join("USER.md"))
            .map_err(|e| format!("Read shared memory: {e}"))?;
        let status = self
            .ssh(&[])
            .args(["--", &snapshot])
            .stdin(user)
            .status()
            .map_err(|e| format!("SSH shared memory: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err("Could not prepare shared memory on the SSH computer".into())
        }
    }

    /// Send only the plain files referenced by this turn. Snapshot them away from the
    /// worker before invoking tar, using the same bounds as group attachment copies.
    fn push_attachments(
        &self,
        bot_id: &str,
        data: &Path,
        files: &[crate::db::Attachment],
    ) -> Result<(), String> {
        use crate::attachments as a;
        if files.is_empty() {
            return Ok(());
        }
        let home = data.join("bots").join(bot_id);
        let scratch = data.join("uploads");
        let stage = scratch.join(crate::short_id());
        std::fs::create_dir_all(&scratch)
            .and_then(|()| std::fs::create_dir(&stage))
            .map_err(|e| e.to_string())?;
        let snapshot = (|| -> std::io::Result<()> {
            for file in files {
                let name = a::stored_entry(file);
                if stage.join(&name).exists() {
                    continue;
                }
                let copied = if a::is_folder(&file.media_type) {
                    a::copy_tree_plain(
                        &a::TreeRef {
                            base: &home,
                            rel: &["attachments", &name],
                        },
                        &a::TreeRef {
                            base: &stage,
                            rel: &[&name],
                        },
                        &scratch,
                        a::MAX_FOLDER_FILES,
                        a::MAX_FOLDER_BYTES,
                    )
                } else {
                    a::read_plain(&home.join("attachments"), &name)
                        .and_then(|bytes| a::write_new(&stage, &name, &bytes).map(drop))
                };
                // Deleted since the prompt named it: the turn goes on without it.
                match copied {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        warn!("computer", "Attachment {} is gone, not sent", file.id);
                    }
                    other => other?,
                }
            }
            Ok(())
        })();
        let result = snapshot
            .map_err(|e| format!("Read attachments: {e}"))
            .and_then(|()| {
                let target = format!("{}/attachments", self.bot_dir(&home, bot_id));
                let dir = quote(&target);
                let command = format!("test ! -L {dir} && mkdir -p {dir}");
                if !self
                    .ssh(&[])
                    .args(["--", &command])
                    .status()
                    .map_err(|e| e.to_string())?
                    .success()
                {
                    return Err("Could not prepare the remote attachment folder".into());
                }
                self.push_tar(&stage, &target, ".")
            });
        if let Err(e) = std::fs::remove_dir_all(stage) {
            warn!("computer", "Could not remove attachment snapshot: {e}");
        }
        result
    }

    fn push_tar(&self, source: &Path, target: &str, files: &str) -> Result<(), String> {
        let remote = format!("tar -C {} -xf -", quote(target));
        let mut command = Command::new("tar");
        let tar = command.arg("-C").arg(source).arg("-cf").arg("-");
        if files == "." {
            tar.arg(".");
        } else {
            tar.args(files.split_whitespace());
        }
        let mut tar = tar
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("tar: {e}"))?;
        let out = self
            .ssh(&[])
            .args(["--", &remote])
            .stdin(tar.stdout.take().unwrap())
            .output()
            .map_err(|e| format!("ssh: {e}"))?;
        let archived = tar.wait().map_err(|e| format!("tar: {e}"))?;
        if out.status.success() && archived.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().into())
        }
    }

    /// Tests: use a stand-in for the `ssh` program (for example one that is slow).
    #[cfg(test)]
    pub fn with_ssh_program(mut self, program: &str) -> Self {
        self.ssh_program = program.into();
        self
    }

    pub(crate) fn ssh(&self, options: &[String]) -> Command {
        let mut c = Command::new(&self.ssh_program);
        // A computer that is gone must not hang a call for ever (a stop holds the Orbi's queue
        // while it ends the run): give up connecting after 15 s and a dead link after 45 s.
        c.args(["-o", "BatchMode=yes"])
            .args(["-o", "ConnectTimeout=15"])
            .args([
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=3",
            ])
            .args(options);
        if let Kind::Ssh { target, port } = &self.kind {
            if let Some(p) = port {
                c.args(["-p", &p.to_string()]);
            }
            c.arg(target);
        }
        c
    }
}

fn valid_id(bot_id: &str) -> Result<(), String> {
    if bot_id.is_empty() || !bot_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid Orbi id".into());
    }
    Ok(())
}

/// `remove_dir_all` for a folder an Orbi filled: it can hold folders nobody may write, such as the module
/// cache of Go, and what lies in them only goes once they may be written.
pub(crate) fn remove_tree(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            open_folders(dir);
            std::fs::remove_dir_all(dir)
        }
        done => done,
    }
}

/// Gives the owner every right on `dir` and the folders in it, never through a link.
fn open_folders(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    let mode = meta.permissions().mode();
    if mode & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode | 0o700));
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        open_folders(&entry.path());
    }
}

/// `open_folders` for the SSH computer, as a shell line in front of the `rm` of this quoted folder.
fn open_folders_line(dir: &str) -> String {
    format!("find {dir} -type d ! -perm -700 -exec chmod u+rwx {{}} + 2>/dev/null; ")
}

/// Removes a folder of an Orbi; one that is gone already is fine.
fn remove_dir(dir: &Path) -> Result<(), String> {
    match remove_tree(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Orbi data: {e}")),
        _ => Ok(()),
    }
}

fn wipe_dir(dir: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        // `attachments` holds what the chats and groups show, not the computer's own state.
        // Only a real folder: a link in its place goes.
        if entry.file_name() == "MEMORY.md" || (entry.file_name() == "attachments" && is_dir) {
            continue;
        }
        let removed = if is_dir {
            remove_tree(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(|e| format!("wipe {}: {e}", path.display()))?;
    }
    Ok(())
}

/// How long a status or model query may take.
#[cfg(not(test))]
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(test)]
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(3);

/// `Command::output` with a time limit. After it, the whole process group is killed; a child that
/// left the group and keeps the output open does not hold up the answer either.
pub fn limited_output(command: Command) -> Result<std::process::Output, String> {
    output_within(command, QUERY_TIMEOUT)
}

/// Ends a child that was started with `process_group(0)`, with everything it started in its group.
pub(crate) fn kill_group(child: &mut std::process::Child) {
    // Before `wait`: until then the number of the group cannot belong to another program.
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// `limited_output` with another limit.
pub fn output_within(
    mut command: Command,
    limit: Duration,
) -> Result<std::process::Output, String> {
    use std::os::unix::process::CommandExt;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + limit;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = sender.send(bytes);
        });
        receiver
    };
    let out = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let err = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let left = || deadline.saturating_duration_since(Instant::now());
    // The pipes close when the program ends, so this waits without polling.
    let result = out.recv_timeout(left()).and_then(|stdout| {
        let stderr = err.recv_timeout(left())?;
        Ok((stdout, stderr))
    });
    while !left().is_zero() && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(5));
    }
    match (result, child.try_wait()) {
        (Ok((stdout, stderr)), Ok(Some(status))) => Ok(std::process::Output {
            status,
            stdout,
            stderr,
        }),
        _ => {
            kill_group(&mut child);
            Err(format!("no answer within {} s", limit.as_secs()))
        }
    }
}

/// stdout of a successful command; otherwise the last stderr lines or the exit status.
/// Whether `Computer::output` failed before the program itself could say anything: it did not start or
/// did not answer in time, or Docker or SSH did not reach it.
pub fn did_not_run(error: &str) -> bool {
    error.starts_with("docker run: ")
        || [
            "no answer within ",
            "(os error ",
            "Cannot connect to the Docker daemon",
            "Error response from daemon",
            "trying to connect to the docker",
            "Unable to find image",
            "ssh: connect to host",
            "ssh: Could not resolve",
        ]
        .iter()
        .any(|sign| error.contains(sign))
}

pub fn command_result(bin: &str, out: std::process::Output) -> Result<String, String> {
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    // `claude auth status` answers "signed out" with exit code 1: still an answer, not a failure.
    if let Ok(answer) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        && answer["loggedIn"].is_boolean()
    {
        return Ok(answer.to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = err.trim().lines().rev().take(3).collect();
    let tail: Vec<&str> = tail.into_iter().rev().collect();
    Err(if tail.is_empty() {
        format!("{bin} exited with {}", out.status)
    } else {
        tail.join("\n")
    })
}

fn socket(bot_id: &str) -> String {
    format!("/tmp/orbitbot-{bot_id}.sock")
}

fn pid_file(bot_id: &str) -> String {
    format!("/tmp/orbitbot-{bot_id}.pid")
}

/// The shell script that `ssh` runs on the remote computer. `env_file` holds `export` lines
/// that are sourced and deleted before anything else starts.
fn ssh_remote(
    workspace: &str,
    bin: &str,
    args: &[String],
    env_file: Option<&str>,
    run_for: Option<&str>,
) -> String {
    let ws = quote(workspace);
    let mut remote = String::new();
    if let Some(file) = env_file {
        let file = quote(file);
        remote.push_str(&format!(
            "[ -r {file} ] || exit 97; . {file}; rm -f {file}; "
        ));
    }
    remote.push_str(&format!("mkdir -p {ws} && cd {ws} && "));
    if let Some(id) = run_for {
        let pid = quote(&pid_file(id));
        let stop = quote(&format!("{workspace}/.orbitbot/bots/{id}/run.stop"));
        remote.push_str(&format!("if [ -e {stop} ]; then exit 0; fi; rm -f {pid}; "));
    }
    remote.push_str(if run_for.is_some() { "setsid" } else { "exec" });
    for a in std::iter::once(bin).chain(args.iter().map(String::as_str)) {
        remote.push(' ');
        remote.push_str(&quote(a));
    }
    if let Some(id) = run_for {
        let pid = quote(&pid_file(id));
        remote.push_str(&format!(
            " & child=$!; echo \"$child\" > {pid}; \
             term() {{ /bin/kill -TERM -- \"-$child\" 2>/dev/null || true; }}; \
             trap term HUP TERM INT; wait \"$child\"; status=$?; rm -f {pid}; \
             trap - HUP TERM INT; exit \"$status\""
        ));
    }
    remote
}

/// `export NAME='value'` per line. Only plain variable names are accepted: the file is sourced.
fn env_file_body(env: &[(String, String)]) -> Result<String, String> {
    let mut body = String::new();
    for (key, value) in env {
        let plain = key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !plain {
            return Err(format!("Ungültiger Name einer Umgebungsvariable: {key}"));
        }
        body.push_str(&format!("export {key}={}\n", quote(value)));
    }
    Ok(body)
}

/// A command that only reports `message` and fails, for when a run cannot be set up safely.
fn failing(message: &str) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", "printf '%s\\n' \"$1\" >&2; exit 1", "sh", message]);
    c
}

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Writes a memory file as a whole or not at all.
fn save_memory(target: &Path, bot_id: &str, text: &[u8]) -> std::io::Result<()> {
    let temp = target.with_extension(format!("md.{bot_id}.tmp"));
    std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, target))
}

/// The changes from `base` to `mine` put into `current`. Lines that are in `current` already do
/// not come a second time: the same changes may have been fetched before.
pub(crate) fn merge_again(base: &str, mine: &str, current: &str) -> String {
    let known: Vec<&str> = current.lines().collect();
    let own = crate::runner::under_headings(mine);
    let mut old = crate::runner::under_headings(base);
    let mut left = old.clone();
    for line in &own {
        if let Some(i) = left.iter().position(|l| l == line) {
            left.remove(i);
        } else if known.contains(&line.1) {
            old.push(*line);
        }
    }
    if old == own {
        return current.into();
    }
    crate::runner::merge_under_headings(&old, &own, crate::runner::under_headings(current))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(c: &Command) -> Vec<String> {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// The preparation of a turn that was ended still works: the next turn's waits for it, and one that
    /// was ended while it waited never begins.
    #[test]
    fn an_orbi_is_made_ready_by_one_turn_at_a_time() {
        let pc = Computer::parse("docker", "/w".into(), PathBuf::new(), 0).unwrap();
        let steps = Mutex::new(Vec::new());
        let note = &|step: &'static str| steps.lock().unwrap().push(step);
        let (begun, begins) = std::sync::mpsc::channel();
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let first = pc.clone();
            scope.spawn(move || {
                first.prepare_alone(
                    "ab",
                    || false,
                    || {
                        note("first begins");
                        begun.send(()).unwrap();
                        let _ = may_go.recv_timeout(Duration::from_secs(20));
                        std::thread::sleep(Duration::from_millis(300));
                        note("first ends");
                        Ok(())
                    },
                )
            });
            begins.recv().unwrap();
            // Another Orbi does not wait.
            let other = pc.prepare_alone(
                "cd",
                || false,
                || {
                    note("another Orbi");
                    Ok(())
                },
            );
            other.unwrap();
            go.send(()).unwrap();
            let next = pc.prepare_alone(
                "ab",
                || false,
                || {
                    note("next");
                    Ok(())
                },
            );
            next.unwrap();
        });
        let ended = pc.prepare_alone(
            "ab",
            || true,
            || {
                note("ended");
                Ok(())
            },
        );
        assert!(ended.is_err());
        assert_eq!(
            *steps.lock().unwrap(),
            ["first begins", "another Orbi", "first ends", "next"]
        );
    }

    #[test]
    fn local_runs_in_workspace_with_botctl_on_path() {
        let pc = Computer::parse("local", "/srv/ws".into(), "/opt/ob/bin".into(), 7420).unwrap();
        let env = [("ORBITBOT_TOKEN".to_string(), "t".to_string())];
        let c = pc.command(
            "claude",
            &["-p".into(), "hi there".into()],
            &env,
            Some("b1"),
        );
        assert_eq!(c.get_program(), "claude");
        assert_eq!(args(&c), ["-p", "hi there"]);
        assert_eq!(c.get_current_dir(), Some(Path::new("/srv/ws")));
        let envs: Vec<_> = c
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&("AUTH_PASSWORD".into(), None)));
        assert!(envs.contains(&("ORBITBOT_TOKEN".into(), Some("t".into()))));
        assert_eq!(pc.botctl(), "/opt/ob/bin/botctl");
        assert_eq!(pc.api_url("b1"), "http://127.0.0.1:7420");
    }

    #[test]
    fn ssh_wraps_quoted_command_with_tunnel_and_process_group() {
        let pc = Computer::parse(
            "ssh://orbi@box-1:2222",
            "/home/orbi/ws".into(),
            "/x".into(),
            7420,
        )
        .unwrap()
        .with_sandbox("image".into(), "2g".into(), "1".into(), "/data/api".into());
        assert_eq!(pc.api_url("b1"), "unix:/tmp/orbitbot-b1.sock");
        // No environment: nothing to copy first. With one, see the test with the fake ssh below.
        let c = pc.command(
            "claude",
            &["--".into(), "it's done".into()],
            &[],
            Some("b1"),
        );
        assert_eq!(c.get_program(), "ssh");
        let a = args(&c);
        assert!(
            a.windows(2)
                .any(|x| x == ["-R", "/tmp/orbitbot-b1.sock:/data/api/orbitbot.sock"])
        );
        let remote = a.last().unwrap();
        assert!(remote.contains("setsid 'claude' '--' 'it'"));
        assert!(remote.contains(r#"'it'\''s done'"#));
        assert!(remote.contains("/bin/kill -TERM"));
        assert!(remote.contains("/tmp/orbitbot-b1.pid"));
        let plain = pc.command("codex", &["debug".into()], &[], None);
        assert!(!args(&plain).contains(&"-R".to_string()));
        assert_eq!(pc.botctl(), "botctl");
        assert_eq!(
            pc.bot_dir(Path::new("/data/bots/b1"), "b1"),
            "/home/orbi/ws/.orbitbot/bots/b1"
        );
        assert_eq!(
            pc.prompts_dir(Path::new("/opt/prompts")),
            "/home/orbi/ws/.orbitbot/prompts"
        );
    }

    #[test]
    fn docker_maps_only_the_orbi_paths() {
        let pc = Computer::parse("docker", "/unused".into(), "/x".into(), 7420).unwrap();
        assert_eq!(
            pc.bot_dir(Path::new("/private/data/bots/b1"), "b1"),
            "/orbitbot"
        );
        assert_eq!(
            pc.memory_file(Path::new("/private/data/bots/b1/MEMORY.md"), "b1"),
            "/orbitbot/MEMORY.md"
        );
        assert_eq!(
            pc.user_file(Path::new("/private/data/USER.md"), "b1"),
            "/orbitbot/USER.md"
        );
        assert_eq!(pc.api_url("b1"), "unix:/run/orbitbot/orbitbot.sock");
        assert_eq!(pc.run_workspace("b1"), "/orbitbot/workspace");
    }

    /// Kind × ability (ADR 38). Local, SSH and Docker answer as they did before the Mac came.
    #[test]
    fn every_kind_has_its_abilities() {
        const YES: bool = true;
        const NO: bool = false;
        type Ability = fn(&Computer) -> bool;
        let table: [(&str, Ability, [bool; 4]); 11] = [
            // ability, how to ask, [local, ssh, docker, mac]
            ("isolated", Computer::is_isolated, [NO, NO, YES, YES]),
            ("live screen", Computer::has_live_screen, [NO, YES, YES, NO]),
            ("teach", Computer::can_teach, [NO, NO, YES, NO]),
            (
                "pay in browser",
                Computer::can_pay_in_browser,
                [NO, NO, YES, NO],
            ),
            ("browse", Computer::can_browse, [YES, YES, YES, NO]),
            ("speech", Computer::has_speech, [YES, YES, YES, NO]),
            (
                "command servers",
                Computer::has_command_servers,
                [YES, YES, YES, NO],
            ),
            ("containers", Computer::uses_containers, [NO, NO, YES, NO]),
            (
                "own programs",
                Computer::has_own_programs,
                [NO, NO, NO, YES],
            ),
            (
                "guards the app",
                Computer::guards_own_app,
                [YES, YES, NO, YES],
            ),
            ("API socket", Computer::uses_api_socket, [NO, YES, YES, YES]),
        ];
        let kinds = ["local", "ssh://orbi@box", "docker", "mac"];
        for (spec, at) in kinds.into_iter().zip(0..) {
            let pc = Computer::parse(spec, "/ws".into(), "/x".into(), 1).unwrap();
            for (name, ability, expected) in table {
                assert_eq!(ability(&pc), expected[at], "{name} on {spec}");
            }
            assert!(spec.starts_with(pc.name()));
            let mode = [None, Some("mac"), Some("x11"), Some("none")][at];
            assert_eq!(pc.screen_mode(), mode, "screen mode on {spec}");
            assert_eq!(pc.own_root("ab").is_some(), pc.is_isolated(), "{spec}");
        }
    }

    /// Notes what it is asked for and starts the plain program instead of a sandbox.
    #[derive(Debug, Default)]
    struct NotingJail(std::sync::Mutex<Vec<String>>);

    impl NotingJail {
        fn note(&self, what: String) {
            self.0.lock().unwrap().push(what);
        }
        fn taken(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl Jail for NotingJail {
        fn command(
            &self,
            profile: Profile<'_>,
            bot: Option<&str>,
            bin: &str,
            args: &[String],
            env: &[(String, String)],
        ) -> Result<Command, String> {
            let profile = match profile {
                Profile::Orbi => "orbi",
                Profile::Login { .. } => "login",
                Profile::Oneshot { .. } => "oneshot",
            };
            self.note(format!("{profile} {bot:?} {bin}"));
            let mut c = Command::new(bin);
            c.args(args).envs(env.iter().map(|(k, v)| (k, v)));
            Ok(c)
        }
        fn prepare(&self, bot: &str) -> Result<(), String> {
            self.note(format!("prepare {bot}"));
            Ok(())
        }
        fn read(&self, bot: &str, path: &str, _: &str) -> Result<Vec<u8>, String> {
            self.note(format!("read {bot} {path}"));
            Ok(b"seen".into())
        }
        fn stop(&self, bot: &str) -> Result<(), String> {
            self.note(format!("stop {bot}"));
            Ok(())
        }
        fn stop_all(&self) -> Result<(), String> {
            self.note("stop all".into());
            Ok(())
        }
        fn end_oneshot(&self, dir: &Path) -> Result<(), String> {
            let name = dir.file_name().unwrap().to_string_lossy();
            assert!(name.starts_with("orbitbot-query-"), "{name}");
            self.note("end oneshot".into());
            Ok(())
        }
        fn pause(&self, bot: &str, on: bool) -> Result<(), String> {
            self.note(format!("pause {bot} {on}"));
            Ok(())
        }
        fn finish(&self, bot: &str) -> Result<(), String> {
            self.note(format!("finish {bot}"));
            Err("ended".into())
        }
    }

    #[test]
    fn folders_nobody_may_write_go_too_and_a_link_out_of_them_is_not_followed() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let lock = |path: &Path| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).unwrap()
        };
        let root = std::env::temp_dir().join(format!("orbitbot-locked-{}", std::process::id()));
        let _ = remove_tree(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("letter"), "x").unwrap();
        lock(&outside);
        // The module cache of Go: folders without the right to write.
        let fill = |bot: &str| {
            let dir = root.join("bots").join(bot);
            let module = dir.join("home/go/pkg/mod/x@v1");
            std::fs::create_dir_all(&module).unwrap();
            std::fs::write(module.join("x.go"), "package x").unwrap();
            std::os::unix::fs::symlink(&outside, module.join("link")).unwrap();
            lock(&module);
            lock(module.parent().unwrap());
            dir
        };
        let (deleted, wiped, remote) = (fill("ab"), fill("cd"), fill("ef"));
        std::fs::write(wiped.join("MEMORY.md"), "me").unwrap();
        // What the user sent: the chats still show it.
        std::fs::create_dir(wiped.join("attachments")).unwrap();
        std::fs::write(wiped.join("attachments/a1.pdf"), "Vertrag").unwrap();

        remove_dir(&deleted).unwrap();
        assert!(!deleted.exists());
        wipe_dir(&wiped).unwrap();
        let left: Vec<_> = std::fs::read_dir(&wiped).unwrap().flatten().collect();
        assert_eq!(left.len(), 2, "memory and chat files stay: {left:?}");
        assert!(wiped.join("attachments/a1.pdf").is_file());
        // The same line in front of `rm` on an SSH computer.
        let dir = quote(&remote.display().to_string());
        let line = format!("{}rm -rf -- {dir}", open_folders_line(&dir));
        assert!(
            Command::new("sh")
                .args(["-c", &line])
                .status()
                .unwrap()
                .success()
        );
        assert!(!remote.exists());

        assert_eq!(mode(&outside), 0o555);
        assert!(outside.join("letter").exists());
        remove_tree(&root).unwrap();
    }

    fn mac(name: &str) -> (Computer, Arc<NotingJail>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("orbitbot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let roots = MacRoots::open(&dir.join("data"), &dir.join("programs"), &dir.join("t"));
        let mut pc = Computer::parse("mac", "/unused".into(), "/app/bin".into(), 7420)
            .unwrap()
            .with_mac(roots.unwrap());
        let jail = Arc::new(NotingJail::default());
        pc.jail = jail.clone();
        (pc, jail, dir)
    }

    #[test]
    fn the_end_of_a_run_on_a_mac_says_why_the_jail_ended_it() {
        let (pc, jail, dir) = mac("mac-finish");
        assert_eq!(pc.finish_run("b1", &dir), Err("ended".into()));
        assert_eq!(jail.taken(), ["finish b1"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mac_gives_every_orbi_its_own_paths_and_the_api_by_socket() {
        let (pc, _, dir) = mac("mac-paths");
        let data = dir.join("data").canonicalize().unwrap();
        let orbi = data.join("bots/ab").display().to_string();
        assert_eq!(pc.bot_dir(Path::new("/elsewhere"), "ab"), orbi);
        assert_eq!(pc.own_root("ab").unwrap(), orbi);
        assert_eq!(pc.run_workspace("ab"), format!("{orbi}/workspace"));
        assert_ne!(pc.run_workspace("ab"), pc.run_workspace("cd"));
        assert_eq!(
            pc.api_url("ab"),
            format!("unix:{}/api/orbitbot.sock", data.display())
        );
        assert_eq!(pc.botctl(), "/app/bin/botctl");
        // A program counts only as OrbitBot's own copy, not because the user has it.
        assert_eq!(pc.installed(&["sh"], QUERY_TIMEOUT), Ok(vec![]));
        std::fs::create_dir_all(dir.join("programs/bin")).unwrap();
        std::fs::write(dir.join("programs/bin/claude"), "").unwrap();
        assert_eq!(
            pc.installed(&["claude", "codex"], QUERY_TIMEOUT),
            Ok(vec!["claude".to_string()])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn everything_on_a_mac_starts_in_the_jail() {
        let (pc, jail, dir) = mac("mac-jail");
        let (home, login) = (dir.join("home"), dir.join("login"));
        let c = pc.harness_command("claude", &["-p".into()], &[], "ab");
        assert_eq!(
            c.get_current_dir().unwrap(),
            Path::new(&pc.run_workspace("ab"))
        );
        assert_eq!(jail.taken(), [r#"orbi Some("ab") claude"#]);
        // A command for nobody would run without an area of its own: it does not start.
        let out = pc.command("claude", &[], &[], None).output().unwrap();
        assert!(!out.status.success());
        assert_eq!(jail.taken(), [""; 0]);
        let c = pc
            .interactive("codex", &["login"], &home, &[("A", "b")], Some(&login), "n")
            .unwrap();
        let line = args(&c);
        assert_eq!(line[..4], ["-q", "/dev/null", "/bin/sh", "-c"]);
        assert!(line[4].ends_with("exec 'codex' 'login'"), "{line:?}");
        assert_eq!(c.get_current_dir(), Some(home.as_path()));
        assert_eq!(jail.taken(), ["login None /usr/bin/script"]);
        assert_eq!(
            pc.output("printf", &["hi"], Some(&home)).as_deref(),
            Ok("hi")
        );
        assert_eq!(jail.taken(), ["oneshot None printf", "end oneshot"]);
        assert_eq!(
            std::fs::read_dir(dir.join("t")).unwrap().count(),
            0,
            "folder of the question is gone"
        );
        assert_eq!(pc.read_as("ab", "/x", "cat").unwrap(), b"seen");
        pc.prepare_run("ab", "claude", &dir, &dir, None, Duration::ZERO, &[])
            .unwrap();
        assert!(
            pc.prepare_run("../x", "claude", &dir, &dir, None, Duration::ZERO, &[])
                .is_err()
        );
        pc.pause_run("ab").unwrap();
        pc.stop_run("ab", &dir).unwrap();
        assert_eq!(
            jail.taken(),
            ["read ab /x", "prepare ab", "pause ab true", "stop ab"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_an_orbi_on_a_mac_ends_it_and_leaves_nothing() {
        let (pc, jail, dir) = mac("mac-delete");
        let data = dir.join("data");
        for folder in ["data/bots/ab/home", "data/bots/cd", "data/sandbox", "t/ab"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::write(data.join("sandbox/ab.json"), "{}").unwrap();
        pc.cleanup_bot("ab", &data).unwrap();
        assert_eq!(jail.taken(), ["stop ab"]);
        for gone in ["data/bots/ab", "data/sandbox/ab.json", "t/ab"] {
            assert!(!dir.join(gone).exists(), "{gone}");
        }
        assert!(data.join("bots/cd").exists());
        assert!(pc.cleanup_bot("..", &data).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_built_jail_nothing_starts_on_a_mac() {
        let pc = Computer::parse("mac", "/unused".into(), "/x".into(), 1).unwrap();
        let out = pc.command("true", &[], &[], Some("ab")).output().unwrap();
        assert!(!out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), NOT_BUILT);
        assert_eq!(
            pc.prepare_run(
                "ab",
                "claude",
                Path::new("/"),
                Path::new("/"),
                None,
                Duration::ZERO,
                &[]
            ),
            Err(NOT_BUILT.into())
        );
    }

    #[test]
    fn a_query_that_never_answers_ends() {
        let pc = Computer::parse("local", "/tmp".into(), "/x".into(), 1).unwrap();
        let started = Instant::now();
        let query = |script: &str| pc.output("sh", &["-c", script], None);
        // The program hangs, and a child that outlives it keeps the output open.
        assert!(query("sleep 60").unwrap_err().contains("no answer"));
        assert!(query("sleep 60 & echo hi").is_err());
        assert!(started.elapsed() < Duration::from_secs(20));
        // More output than a pipe holds still arrives whole.
        let long = query("head -c 300000 /dev/zero | tr '\\0' x").unwrap();
        assert_eq!(long.len(), 300_000);
        assert_eq!(query("echo bad >&2; exit 1").unwrap_err(), "bad");
    }

    #[test]
    fn parse_rejects_bad_specs() {
        let p = |s: &str, ws: &str| Computer::parse(s, ws.into(), "/x".into(), 1);
        assert!(p("ssh://host", "/ws").is_err());
        assert!(p("ssh://u@host:x", "/ws").is_err());
        assert!(p("ssh://u@ho st", "/ws").is_err());
        assert!(p("ssh://u@host", "ws").is_err());
        assert!(p("ftp://u@host", "/ws").is_err());
        assert_eq!(
            p("ssh://u@host", "/ws").unwrap().kind,
            Kind::Ssh {
                target: "u@host".into(),
                port: None
            }
        );
    }

    #[test]
    fn ssh_environment_travels_in_a_private_file_not_in_the_arguments() {
        let body = env_file_body(&[
            ("ANTHROPIC_API_KEY".into(), "sk-ant-it's".into()),
            ("MULTI".into(), "a\nb".into()),
        ])
        .unwrap();
        assert_eq!(
            body,
            "export ANTHROPIC_API_KEY='sk-ant-it'\\''s'\nexport MULTI='a\nb'\n"
        );
        assert!(env_file_body(&[("A B".into(), "x".into())]).is_err());
        assert!(env_file_body(&[("A;rm".into(), "x".into())]).is_err());
        assert!(env_file_body(&[("1A".into(), "x".into())]).is_err());
        let remote = ssh_remote(
            "/ws",
            "claude",
            &["-p".into()],
            Some("/tmp/orbitbot-env.AbC"),
            None,
        );
        assert!(remote.starts_with(
            "[ -r '/tmp/orbitbot-env.AbC' ] || exit 97; . '/tmp/orbitbot-env.AbC'; rm -f "
        ));
        assert!(remote.ends_with("exec 'claude' '-p'"));
    }

    /// A stand-in for `ssh` that runs the remote script on this machine, so the whole path
    /// (stage the file, source it, delete it) is exercised.
    #[cfg(unix)]
    #[test]
    fn ssh_environment_reaches_the_command_and_leaves_no_file_or_argument() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-fakessh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("ssh");
        std::fs::write(
            &fake,
            "#!/bin/sh\nfor last; do :; done\nexec sh -c \"$last\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ws = dir.join("ws");
        let mut pc = Computer::parse(
            "ssh://orbi@box-1",
            ws.display().to_string(),
            "/x".into(),
            7420,
        )
        .unwrap();
        pc.ssh_program = fake.display().to_string();
        // Only the referenced file and folder should reach this turn's workspace.
        let local = dir.join("bots/ava/attachments");
        std::fs::create_dir_all(local.join("folder/Work")).unwrap();
        std::fs::write(local.join("folder/Work/one.txt"), "folder file").unwrap();
        std::fs::write(local.join("first.txt"), "first").unwrap();
        std::fs::write(local.join("other.txt"), "not selected").unwrap();
        let file = crate::db::Attachment {
            id: "first".into(),
            bot_id: "ava".into(),
            name: "A name.txt".into(),
            media_type: "text/plain".into(),
            size: 5,
            files: None,
            created_at: 0,
            mac_path: None,
            only_on_mac: false,
        };
        let folder = crate::db::Attachment {
            id: "folder".into(),
            name: "Work".into(),
            media_type: "inode/directory".into(),
            files: Some(1),
            ..file.clone()
        };
        // A file deleted after the prompt named it does not fail the turn.
        let gone = crate::db::Attachment {
            id: "gone".into(),
            ..file.clone()
        };
        pc.push_attachments("ava", &dir, &[file, gone, folder])
            .unwrap();
        let remote = ws.join(".orbitbot/bots/ava/attachments");
        assert_eq!(
            std::fs::read_to_string(remote.join("first.txt")).unwrap(),
            "first"
        );
        assert_eq!(
            std::fs::read_to_string(remote.join("folder/Work/one.txt")).unwrap(),
            "folder file"
        );
        assert!(!remote.join("other.txt").exists());
        assert_eq!(std::fs::read_dir(dir.join("uploads")).unwrap().count(), 0);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let secret = "sk-ant-secret'value";
        let mut c = pc.command(
            "sh",
            &["-c".into(), "printf %s \"$ANTHROPIC_API_KEY\"".into()],
            &[("ANTHROPIC_API_KEY".into(), secret.into())],
            None,
        );
        assert!(args(&c).iter().all(|a| !a.contains("sk-ant")));
        let output = c.env("TMPDIR", &tmp).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), secret);
        assert_eq!(
            std::fs::read_dir(&tmp).unwrap().count(),
            0,
            "env file removed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stop that finds an empty or garbled pid file (read between `rm` and `echo`, or written
    /// by the Orbi) still marks the stop and closes the Orbi's browser.
    #[cfg(unix)]
    #[test]
    fn an_ssh_stop_with_an_unreadable_pid_still_closes_the_browser() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-fakestop-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = dir.join("ssh");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nfor last; do :; done\nPATH={}:$PATH exec sh -c \"$last\"\n",
                bin.display()
            ),
        )
        .unwrap();
        let closed = dir.join("closed");
        let browser = bin.join("agent-browser");
        std::fs::write(
            &browser,
            format!("#!/bin/sh\necho \"$@\" >> {}\n", closed.display()),
        )
        .unwrap();
        // The stop limits the close with `timeout`; not every test machine has one.
        let limit = bin.join("timeout");
        std::fs::write(&limit, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
        for file in [&fake, &browser, &limit] {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let ws = dir.join("ws");
        let pc = Computer::parse(
            "ssh://orbi@box-1",
            ws.display().to_string(),
            "/x".into(),
            7420,
        )
        .unwrap()
        .with_ssh_program(&fake.display().to_string());
        let id = format!("ab{}", std::process::id());
        for garbled in ["", "12x", "0"] {
            let _ = std::fs::remove_file(&closed);
            std::fs::write(pid_file(&id), garbled).unwrap();
            pc.stop_run(&id, &dir).unwrap();
            assert!(ws.join(format!(".orbitbot/bots/{id}/run.stop")).exists());
            assert_eq!(
                std::fs::read_to_string(&closed).unwrap_or_default().trim(),
                format!("--session orbitbot-{id} close"),
                "pid file {garbled:?}"
            );
        }
        let _ = std::fs::remove_file(pid_file(&id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ssh_call_gives_up_on_a_computer_that_does_not_answer() {
        let pc = Computer::parse("ssh://orbi@remote", "/tmp".into(), PathBuf::new(), 0).unwrap();
        let args: Vec<String> = pc
            .ssh(&[])
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for option in [
            "BatchMode=yes",
            "ConnectTimeout=15",
            "ServerAliveInterval=15",
            "ServerAliveCountMax=3",
        ] {
            assert!(args.iter().any(|a| a == option), "{option}");
        }
    }

    /// Orbis keep what they learned although the line drops when a turn ends.
    #[cfg(unix)]
    #[test]
    fn memory_that_could_not_be_fetched_is_brought_back_before_the_next_turn() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-rescue-{}", crate::short_id()));
        let home = dir.join("data/bots/ava");
        let prompts = dir.join("prompts");
        for folder in [&home, &prompts, &dir.join("ws")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(prompts.join("CORE.md"), "x").unwrap();
        // The line is down while `down` exists.
        let (ssh, down) = (dir.join("ssh"), dir.join("down"));
        std::fs::write(
            &ssh,
            format!(
                "#!/bin/sh\n[ -e {} ] && exit 255\nfor last; do :; done\nexec sh -c \"$last\"\n",
                down.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ws = dir.join("ws").display().to_string();
        let pc = Computer::parse("ssh://orbi@box-1", ws, "/x".into(), 7420)
            .unwrap()
            .with_ssh_program(&ssh.display().to_string());
        let data = dir.join("data");
        let there = dir.join("ws/.orbitbot/bots/ava");
        let read = |file: PathBuf| std::fs::read_to_string(file).unwrap();
        std::fs::write(home.join("MEMORY.md"), "alt\n").unwrap();
        std::fs::write(home.join("USER.md"), "- Tee\n").unwrap();

        pc.prepare_ssh("ava", &prompts, &data).unwrap();
        std::fs::write(there.join("MEMORY.md"), "alt\nneu gelernt\n").unwrap();
        std::fs::write(there.join("USER.md"), "- Tee\n- Kiel\n").unwrap();
        std::fs::write(&down, "").unwrap();
        assert!(pc.finish_run("ava", &data).is_err());
        assert_eq!(read(home.join("MEMORY.md")), "alt\n");
        // Still down: the turn does not start and nothing is lost there.
        assert!(pc.prepare_ssh("ava", &prompts, &data).is_err());
        std::fs::remove_file(&down).unwrap();

        // Meanwhile another Orbi added a line to the shared file.
        std::fs::write(home.join("USER.md"), "- Tee\n- Rad\n").unwrap();
        pc.prepare_ssh("ava", &prompts, &data).unwrap();
        for memory in [home.join("MEMORY.md"), there.join("MEMORY.md")] {
            assert_eq!(read(memory), "alt\nneu gelernt\n");
        }
        for user in [home.join("USER.md"), there.join("USER.md")] {
            let text = read(user);
            for line in ["- Tee", "- Rad", "- Kiel"] {
                assert_eq!(text.matches(line).count(), 1, "{text}");
            }
        }

        // Fetched the usual way it is not brought back again: a later edit in the app stays.
        std::fs::write(there.join("MEMORY.md"), "alt\nneu gelernt\nnoch was\n").unwrap();
        pc.finish_run("ava", &data).unwrap();
        assert!(read(home.join("MEMORY.md")).contains("noch was"));
        std::fs::write(home.join("MEMORY.md"), "vom Nutzer\n").unwrap();
        pc.prepare_ssh("ava", &prompts, &data).unwrap();
        assert_eq!(read(there.join("MEMORY.md")), "vom Nutzer\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changes_that_are_here_already_do_not_come_twice() {
        assert_eq!(merge_again("a\n", "a\nb\n", "a\nb\n"), "a\nb\n");
        assert_eq!(merge_again("a\n", "a\nb\n", "a\nb\nc\n"), "a\nb\nc\n");
        assert_eq!(merge_again("a\nx\n", "a\nb\n", "a\nx\nc\n"), "a\nb\nc\n");
        assert_eq!(merge_again("", "b\n", ""), "b\n");
    }
}
