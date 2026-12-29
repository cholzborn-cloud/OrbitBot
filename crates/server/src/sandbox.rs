use crate::computer::{QUERY_TIMEOUT, output_within, quote};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const CONTAINER_HOME: &str = "/orbitbot/home";
const CONTAINER_WORKSPACE: &str = "/orbitbot/workspace";
/// On the disk: `/tmp` is memory and holds only 256 MB, too little for videos and pictures.
const CONTAINER_TMP: &str = "/orbitbot/tmp";
const API_SOCKET: &str = "/run/orbitbot/orbitbot.sock";
/// Claude Code's login folder (ADR 37), outside the folders an Orbi can write.
pub const CLAUDE_LOGIN: &str = "/run/orbitbot/claude-login";
/// Bumped when the container mounts change, so existing sandboxes are recreated.
const LAYOUT: &str = "6";

/// How Chrome starts on the Orbi's desktop, one argument per line (`agent-browser --help`): the window
/// fills the screen, without the bars that would push the page down.
const BROWSER_ARGS: &str = "AGENT_BROWSER_ARGS=--no-sandbox\n--start-maximized\n--test-type\n--disable-infobars\n--hide-crash-restore-bubble";

/// How long Docker may take: a Docker that hangs must not hold an Orbi for ever. A stop, a pause and what
/// they look at first wait `QUERY_TIMEOUT`.
#[cfg(not(test))]
const LOOK_LIMIT: Duration = Duration::from_secs(2 * 60);
/// Starting or removing a container.
#[cfg(not(test))]
const START_LIMIT: Duration = Duration::from_secs(2 * 60);
/// The first container of a new image, which is unpacked for it.
#[cfg(not(test))]
const CREATE_LIMIT: Duration = Duration::from_secs(15 * 60);
#[cfg(test)]
const LOOK_LIMIT: Duration = QUERY_TIMEOUT;
#[cfg(test)]
const START_LIMIT: Duration = QUERY_TIMEOUT;
#[cfg(test)]
const CREATE_LIMIT: Duration = QUERY_TIMEOUT;

#[derive(Clone, Debug)]
pub struct Sandbox {
    pub image: String,
    pub memory: String,
    pub cpus: String,
    pub socket_dir: PathBuf,
    /// `docker`, or a stand-in in tests.
    pub program: String,
}

impl Default for Sandbox {
    fn default() -> Self {
        Self {
            image: "orbitbot-sandbox:latest".into(),
            memory: "2g".into(),
            cpus: "1".into(),
            socket_dir: PathBuf::new(),
            program: "docker".into(),
        }
    }
}

impl Sandbox {
    fn docker(&self) -> Command {
        Command::new(&self.program)
    }

    /// One command of Docker with its output, never longer than `limit`.
    pub(crate) fn docker_within(
        &self,
        limit: Duration,
        args: &[&str],
    ) -> Result<std::process::Output, String> {
        let mut command = self.docker();
        command.args(args);
        output_within(command, limit)
    }

    pub fn bot_dir(&self) -> &'static str {
        "/orbitbot"
    }

    pub fn prompts_dir(&self) -> &'static str {
        "/orbitbot/prompts"
    }

    pub fn api_url(&self) -> String {
        format!("unix:{API_SOCKET}")
    }

    pub fn command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        bot_id: &str,
    ) -> Command {
        self.command_impl(bin, args, env, bot_id, false, false)
    }

    /// Like `command`, with `docker exec -i`: the container program reads the caller's stdin.
    /// For values that must never be in an argument or the environment (P0-3).
    pub fn stdin_command(&self, bin: &str, args: &[String], bot_id: &str) -> Command {
        self.command_impl(bin, args, &[], bot_id, false, true)
    }

    pub fn harness_command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        bot_id: &str,
    ) -> Command {
        self.command_impl(bin, args, env, bot_id, true, false)
    }

    fn command_impl(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        bot_id: &str,
        harness: bool,
        stdin: bool,
    ) -> Command {
        let mut remote = format!(
            "if [ -e /orbitbot/run.stop ]; then exit 0; fi; cd {} && ",
            quote(CONTAINER_WORKSPACE)
        );
        // Environment, program and arguments follow one by one: Linux allows 128 KiB for a single
        // argument, so one script line holding all of them fails with a long prompt.
        remote.push_str(if harness {
            "setsid env \"$@\""
        } else {
            "exec env \"$@\""
        });
        if harness {
            remote.push_str(
                " & child=$!; echo \"$child\" > /orbitbot/run.pid; \
                 term() { /bin/kill -TERM -- \"-$child\" 2>/dev/null || true; }; \
                 trap term HUP TERM INT; wait \"$child\"; status=$?; \
                 rm -f /orbitbot/run.pid; trap - HUP TERM INT; exit \"$status\"",
            );
        }
        let mut c = self.docker();
        c.arg("exec");
        if stdin {
            c.arg("-i");
        }
        c.args(["--workdir", CONTAINER_WORKSPACE]);
        // Only the names go into the argument list: `docker exec --env NAME` takes the value from
        // the docker CLI's own environment, so a secret (`botctl secret run --env`) never shows
        // up in `ps` on the host or in the container (P0-3). Names the docker CLI or the host's
        // loader would read themselves (PATH, DOCKER_HOST …) stay `NAME=value` arguments; they
        // carry no secrets (`vault::valid_env` refuses them).
        let env: Vec<_> = env.iter().filter(|(k, _)| env_name_ok(k)).collect();
        for (k, v) in env.iter().filter(|(k, _)| !host_reads_env(k)) {
            c.env(k, v).args(["--env", k]);
        }
        c.arg(container_name(bot_id))
            .args(["sh", "-c", &remote, "sh"])
            .args(
                env.iter()
                    .filter(|(k, _)| host_reads_env(k))
                    .map(|(k, v)| format!("{k}={v}")),
            )
            .arg(bin)
            .args(args);
        c
    }

    /// All of it within `QUERY_TIMEOUT`: the queue goes on then, and a late step would end the next run.
    pub fn pause(&self, bot_id: &str) -> Result<(), String> {
        let until = Instant::now() + QUERY_TIMEOUT;
        let left = || until.saturating_duration_since(Instant::now());
        if !self.exists(bot_id, left())? {
            return Ok(());
        }
        self.require_managed(bot_id, left())?;
        let script = "if [ -r /orbitbot/run.pid ]; then read -r p < /orbitbot/run.pid; \
                 case \"$p\" in ''|0*|*[!0-9]*) exit 0;; esac; \
                 /bin/kill -TERM -- \"-$p\" 2>/dev/null || true; \
                 n=0; while /bin/kill -0 \"$p\" 2>/dev/null && [ \"$n\" -lt 50 ]; do sleep 0.1; n=$((n+1)); done; \
                 /bin/kill -KILL -- \"-$p\" 2>/dev/null || true; fi";
        let name = container_name(bot_id);
        let output = self
            .docker_within(left(), &["exec", &name, "sh", "-c", script])
            .map_err(|e| format!("sandbox pause: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(stderr(&output))
        }
    }

    /// What `script` prints in a throwaway container of the image. An image that was never unpacked (a
    /// build that was cut off) is unpacked first, which takes minutes: hence `limit`.
    pub fn ask(&self, script: &str, limit: Duration) -> Result<String, String> {
        let name = query_name();
        let mut command = self.docker();
        command
            .args(["run", "--rm", "--name", &name])
            .args(["--network", "none", "--entrypoint", "sh"])
            .arg(&self.image)
            .args(["-c", script]);
        let out = query_within(command, &name, limit)?;
        crate::computer::command_result("docker", out)
    }

    /// `script -qfec <line>` in a throwaway container with `home` mounted as HOME, so a
    /// harness login gets a terminal and writes its credentials there; Claude Code writes them
    /// to `claude_login`.
    pub fn interactive(
        &self,
        line: &str,
        home: &Path,
        env: &[(&str, &str)],
        claude_login: Option<&Path>,
        name: &str,
    ) -> Result<Command, String> {
        let (uid, gid) = host_ids()?;
        let mut command = self.docker();
        command
            .args([
                "run",
                "--rm",
                "-i",
                "--name",
                name,
                "--entrypoint",
                "script",
            ])
            .args(["--user", &format!("{uid}:{gid}")])
            .args(["--env", &format!("HOME={CONTAINER_HOME}")])
            .args([
                "--env",
                "NO_OPEN_BROWSER=1",
                "--env",
                "BROWSER=true",
                "--env",
                "TERM=xterm",
            ])
            .args(
                env.iter()
                    .flat_map(|(k, v)| ["--env".to_string(), format!("{k}={v}")]),
            )
            .args([
                "--mount",
                &format!(
                    "type=bind,source={},target={CONTAINER_HOME}",
                    home.display()
                ),
            ])
            .args(
                claude_login
                    .into_iter()
                    .flat_map(|dir| claude_mount(dir, true)),
            )
            .arg(&self.image)
            .args(["-qfec", line, "/dev/null"]);
        Ok(command)
    }

    /// A command of Claude Code in a throwaway container with its login folder writable. Only these and
    /// the sign-in may write there: Claude Code renews or ends its login.
    pub fn claude_keeper(
        &self,
        args: &[&str],
        env: &[(String, String)],
        home: Option<&Path>,
        login: &Path,
    ) -> Result<String, String> {
        let name = query_name();
        let out = query(
            self.claude_keeper_command(args, env, home, login, &name)?,
            &name,
        )
        .map_err(|e| format!("docker run: {e}"))?;
        crate::computer::command_result("claude", out)
    }

    fn claude_keeper_command(
        &self,
        args: &[&str],
        env: &[(String, String)],
        home: Option<&Path>,
        login: &Path,
        name: &str,
    ) -> Result<Command, String> {
        let mut command = self.throwaway("claude", home, name)?;
        command.args(claude_mount(login, true));
        for (key, value) in env {
            command.env(key, value).args(["--env", key]);
        }
        command.arg(&self.image).args(args);
        Ok(command)
    }

    pub fn output(&self, bin: &str, args: &[&str], home: Option<&Path>) -> Result<String, String> {
        let name = query_name();
        let out = query(self.output_command(bin, args, home, &name)?, &name)
            .map_err(|e| format!("docker run: {e}"))?;
        crate::computer::command_result(bin, out)
    }

    /// A throwaway container that runs one program (a model list). It gets the same limits as
    /// the long-lived sandbox, and an Orbi-writable HOME is the only place it can write.
    fn output_command(
        &self,
        bin: &str,
        args: &[&str],
        home: Option<&Path>,
        name: &str,
    ) -> Result<Command, String> {
        let mut command = self.throwaway(bin, home, name)?;
        command.arg(&self.image).args(args);
        Ok(command)
    }

    /// A throwaway container for one plain harness answer (the memory summary): the same limits
    /// as a model list, started in its empty `/tmp`, with `env` passed by name only.
    pub fn oneshot_command(
        &self,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
        home: Option<&Path>,
        claude_login: Option<&Path>,
        name: &str,
    ) -> Result<Command, String> {
        let mut command = self.throwaway(bin, home, name)?;
        command.args(["--workdir", "/tmp"]);
        command.args(
            claude_login
                .into_iter()
                .flat_map(|dir| claude_mount(dir, false)),
        );
        for (key, value) in env {
            // `--env NAME` takes the value from the docker client's environment, never from `ps`.
            command.env(key, value).args(["--env", key]);
        }
        command.arg(&self.image).args(args);
        Ok(command)
    }

    /// `docker run` with every option of a throwaway container, up to the image.
    fn throwaway(&self, bin: &str, home: Option<&Path>, name: &str) -> Result<Command, String> {
        let mut command = self.docker();
        command.args(["run", "--rm", "--name", name]);
        // A login home that is gone (only the login folder was restored or copied) would leave the
        // program as root without any right: it could not read its login and said "Not logged in".
        // Anything that is there stays as it is, a link too.
        if let Some(home) = home
            && fs::symlink_metadata(home).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(home)
                .map_err(|e| format!("program home: {e}"))?;
        }
        // The program writes its caches to HOME; without a mounted home it needs the writable
        // image folders, so only a run with a home is read-only.
        let home = home.filter(|home| fs::symlink_metadata(home).is_ok_and(|m| m.is_dir()));
        if home.is_some() {
            command.args([
                "--read-only",
                "--tmpfs",
                "/tmp:rw,nosuid,nodev,size=268435456",
            ]);
        }
        command.args([
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            "512",
            "--memory",
            &self.memory,
            "--cpus",
            &self.cpus,
            "--entrypoint",
            bin,
        ]);
        if let Some(home) = home.filter(|home| fs::symlink_metadata(home).is_ok_and(|m| m.is_dir()))
        {
            let (uid, gid) = host_ids()?;
            command.args([
                "--user",
                &format!("{uid}:{gid}"),
                "--env",
                &format!("HOME={CONTAINER_HOME}"),
                "--mount",
                &format!(
                    "type=bind,source={},target={CONTAINER_HOME}",
                    home.display()
                ),
            ]);
        }
        Ok(command)
    }

    /// Removes a throwaway container by name (one that outlived its stopped client).
    pub fn remove_throwaway(&self, name: &str) {
        let mut remove = self.docker();
        remove.args(["rm", "--force", name]);
        let _ = crate::computer::limited_output(remove);
    }

    /// `claude_login`: Claude Code's login folder, for an Orbi that uses Claude Code. `keep`: how old
    /// a running container may be to stay although there is a newer image (`computer_rest`).
    pub fn prepare(
        &self,
        bot_id: &str,
        harness: &str,
        prompts: &Path,
        data_dir: &Path,
        claude_login: Option<&Path>,
        keep: Duration,
    ) -> Result<(), String> {
        if bot_id.is_empty() || !bot_id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("Invalid Orbi id for sandbox".into());
        }
        let bot_dir = data_dir.join("bots").join(bot_id);
        let home = bot_dir.join("home");
        let workspace = bot_dir.join("workspace");
        let tmp = bot_dir.join("tmp");
        // The Orbi can swap these folders for links; never create or fill through one.
        for dir in [&home, &workspace, &tmp] {
            if fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) {
                remove_if_present(dir).map_err(|e| format!("sandbox folder: {e}"))?;
            }
        }
        fs::create_dir_all(&home).map_err(|e| format!("sandbox home: {e}"))?;
        fs::create_dir_all(&workspace).map_err(|e| format!("sandbox workspace: {e}"))?;
        fs::create_dir_all(&tmp).map_err(|e| format!("sandbox tmp: {e}"))?;
        remove_if_present(&bot_dir.join("run.stop"))
            .map_err(|e| format!("sandbox stop marker: {e}"))?;
        self.seed_auth(&home, harness)?;
        self.ensure_container(bot_id, prompts, data_dir, claude_login, keep)
    }

    /// Whether the Orbi's own container runs.
    pub fn runs(&self, bot_id: &str) -> bool {
        let mut look = self.docker();
        look.args([
            "inspect",
            "--format",
            "{{index .Config.Labels \"orbitbot.managed\"}}|{{.State.Running}}",
        ])
        .arg(container_name(bot_id));
        crate::computer::limited_output(look)
            .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"orbitbot|true")
    }

    /// Lets commands run again in a container that a stop ended.
    pub fn lift_stop_mark(&self, bot_id: &str, data_dir: &Path) -> std::io::Result<()> {
        remove_if_present(&data_dir.join("bots").join(bot_id).join("run.stop"))
    }

    /// Starts the Orbi's container again when it only stands still (a stopped turn, a restart of the
    /// server's machine), so that its screen can be watched. False: there is no container.
    pub fn wake(&self, bot_id: &str) -> Result<bool, String> {
        let state = self
            .docker_within(
                QUERY_TIMEOUT,
                &[
                    "inspect",
                    "--format",
                    "{{.State.Running}}",
                    &container_name(bot_id),
                ],
            )
            .map_err(|e| format!("docker inspect: {e}"))?;
        if !state.status.success() {
            return Ok(false);
        }
        if state.stdout.starts_with(b"true") {
            return Ok(true);
        }
        self.require_managed(bot_id, QUERY_TIMEOUT)?;
        let started = self
            .docker_within(START_LIMIT, &["start", &container_name(bot_id)])
            .map_err(|e| format!("docker start: {e}"))?;
        if started.status.success() {
            Ok(true)
        } else {
            Err(stderr(&started))
        }
    }

    pub fn stop(&self, bot_id: &str, data_dir: &Path) -> Result<(), String> {
        let bot_dir = data_dir.join("bots").join(bot_id);
        // The Orbi can write this folder, so never follow a link it placed there.
        let marker = fs::create_dir_all(&bot_dir)
            .and_then(|()| write_new(&bot_dir.join("run.stop"), b"stopped\n"))
            .map_err(|e| format!("sandbox stop marker: {e}"));
        // Within `QUERY_TIMEOUT`, like `pause`.
        let until = Instant::now() + QUERY_TIMEOUT;
        let left = || until.saturating_duration_since(Instant::now());
        if self.exists(bot_id, left())? {
            self.require_managed(bot_id, left())?;
            let name = container_name(bot_id);
            let output = self
                .docker_within(left(), &["stop", "--time", "2", &name])
                .map_err(|e| format!("docker stop: {e}"))?;
            if !output.status.success() {
                return Err(stderr(&output));
            }
        }
        marker
    }

    pub fn remove_container(&self, bot_id: &str) -> Result<(), String> {
        if !self.exists(bot_id, QUERY_TIMEOUT)? {
            return Ok(());
        }
        self.require_managed(bot_id, QUERY_TIMEOUT)?;
        let output = self
            .docker_within(START_LIMIT, &["rm", "--force", &container_name(bot_id)])
            .map_err(|e| format!("docker rm: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(stderr(&output))
        }
    }

    /// Removes the Orbi's container if it was made from another image than `image_id`.
    pub fn remove_outdated(&self, bot_id: &str, image_id: &str) -> Result<(), String> {
        let name = container_name(bot_id);
        let output = self
            .docker_within(
                QUERY_TIMEOUT,
                &["container", "inspect", "--format", "{{.Image}}", &name],
            )
            .map_err(|e| format!("docker inspect: {e}"))?;
        // No container, or one that is up to date.
        if !output.status.success() || output.stdout.trim_ascii() == image_id.as_bytes() {
            return Ok(());
        }
        self.remove_container(bot_id)
    }

    pub fn cleanup(&self, bot_id: &str, data_dir: &Path) -> Result<(), String> {
        self.remove_container(bot_id)?;
        let dir = data_dir.join("bots").join(bot_id);
        if dir.exists() {
            crate::computer::remove_tree(&dir).map_err(|e| format!("sandbox data: {e}"))?;
        }
        let mounts = mount_dir(data_dir, bot_id);
        if mounts.exists() {
            fs::remove_dir_all(mounts).map_err(|e| format!("sandbox mounts: {e}"))?;
        }
        Ok(())
    }

    fn ensure_container(
        &self,
        bot_id: &str,
        prompts: &Path,
        data_dir: &Path,
        claude_login: Option<&Path>,
        keep: Duration,
    ) -> Result<(), String> {
        let socket = self.socket_dir.join("orbitbot.sock");
        let socket_meta = fs::metadata(&socket)
            .map_err(|e| format!("Orbi API socket {}: {e}", socket.display()))?;
        let socket_id = format!("{}-{}", socket_meta.dev(), socket_meta.ino());
        let image_id = self.image_id()?;
        let (uid, gid) = host_ids()?;
        // The login folder is part of it: an Orbi that starts or stops using Claude Code gets a
        // new container, all others keep theirs.
        let run_config = format!(
            "{LAYOUT};{};{};{};{};{}{}",
            self.memory,
            self.cpus,
            uid,
            gid,
            prompts.display(),
            if claude_login.is_some() {
                ";claude-login"
            } else {
                ""
            }
        );

        // Check the mount sources on every path, also before `docker start`: runc
        // resolves them again on the host, so nothing the Orbi can write may sit there.
        let bot_dir = data_dir.join("bots").join(bot_id);
        let memory = bot_dir.join("MEMORY.md");
        let (passwd, group) = prepare_mount_files(bot_id, data_dir, &uid, &gid)?;

        if self.exists(bot_id, LOOK_LIMIT)? {
            let name = container_name(bot_id);
            let output = self
                .docker_within(LOOK_LIMIT, &[
                    "inspect",
                    "--format",
                    "{{index .Config.Labels \"orbitbot.managed\"}}|{{.Image}}|{{index .Config.Labels \"orbitbot.api-socket\"}}|{{index .Config.Labels \"orbitbot.run-config\"}}|{{.State.Running}}|{{.Created}}",
                    &name,
                ])
                .map_err(|e| format!("docker inspect: {e}"))?;
            if !output.status.success() {
                return Err(stderr(&output));
            }
            let actual = String::from_utf8_lossy(&output.stdout);
            let actual = actual.trim_end();
            if !actual.starts_with("orbitbot|") {
                return Err(format!(
                    "Refusing to replace unmanaged container {}",
                    container_name(bot_id)
                ));
            }
            let wanted = [&*image_id, &*socket_id, &*run_config];
            let found = what_to_do(actual, wanted, keep, chrono::Utc::now());
            if found == Found::Replace {
                let removed = self
                    .docker_within(START_LIMIT, &["rm", "--force", &name])
                    .map_err(|e| format!("docker rm: {e}"))?;
                if !removed.status.success() {
                    return Err(stderr(&removed));
                }
            } else if found == Found::Use {
                return Ok(());
            } else {
                let started = self
                    .docker_within(START_LIMIT, &["start", &name])
                    .map_err(|e| format!("docker start: {e}"))?;
                return if started.status.success() {
                    Ok(())
                } else {
                    Err(stderr(&started))
                };
            }
        }

        for path in [&*bot_dir, &memory, prompts, &socket, &passwd, &group]
            .into_iter()
            .chain(claude_login)
        {
            if path.to_string_lossy().contains(',') {
                return Err(format!(
                    "Docker mount path contains a comma: {}",
                    path.display()
                ));
            }
        }

        let mut c = self.docker();
        c.args([
            "run",
            "--detach",
            "--init",
            "--name",
            &container_name(bot_id),
            "--hostname",
            &container_name(bot_id),
            "--label",
            "orbitbot.managed=orbitbot",
            "--label",
            &format!("orbitbot.api-socket={socket_id}"),
            "--label",
            &format!("orbitbot.run-config={run_config}"),
            "--user",
            &format!("{uid}:{gid}"),
            "--env",
            &format!("HOME={CONTAINER_HOME}"),
            "--env",
            &format!("TMPDIR={CONTAINER_TMP}"),
            "--env",
            "AGENT_BROWSER_EXECUTABLE_PATH=/usr/local/bin/orbitbot-chrome",
            "--env",
            "DISPLAY=:99",
            "--env",
            BROWSER_ARGS,
            // Also a browser the server starts (a login, a checkout) is on the screen the user watches.
            "--env",
            "AGENT_BROWSER_HEADED=1",
            "--mount",
            &format!("type=bind,source={},target=/orbitbot", bot_dir.display()),
            "--mount",
            &format!(
                "type=bind,source={},target=/orbitbot/MEMORY.md",
                memory.display()
            ),
            "--mount",
            &format!(
                "type=bind,source={},target=/orbitbot/prompts,readonly",
                prompts.display()
            ),
            "--mount",
            &format!(
                "type=bind,source={},target={API_SOCKET},readonly",
                socket.display()
            ),
            "--mount",
            &format!(
                "type=bind,source={},target=/etc/passwd,readonly",
                passwd.display()
            ),
            "--mount",
            &format!(
                "type=bind,source={},target=/etc/group,readonly",
                group.display()
            ),
            "--read-only",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=268435456",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            "512",
            "--memory",
            &self.memory,
            "--cpus",
            &self.cpus,
        ])
        .args(claude_login.into_iter().flat_map(|dir| claude_mount(dir, false)))
        .arg(&self.image)
        .args([
            "sh",
            "-c",
            // Images since the XFCE desktop bring their own start script; older ones get Openbox.
            "command -v orbitbot-desktop >/dev/null && exec orbitbot-desktop; Xvfb :99 -screen 0 1280x800x24 >/tmp/xvfb.log 2>&1 & openbox >/tmp/openbox.log 2>&1 & x11vnc -display :99 -localhost -forever -shared -nopw >/tmp/x11vnc.log 2>&1 & exec sleep infinity",
        ]);
        let output = output_within(c, CREATE_LIMIT).map_err(|e| format!("docker run: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(stderr(&output))
        }
    }

    pub fn image_id(&self) -> Result<String, String> {
        let output = self
            .docker_within(
                LOOK_LIMIT,
                &["image", "inspect", "--format", "{{.Id}}", &self.image],
            )
            .map_err(|e| format!("docker image inspect: {e}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().into())
        } else {
            Err(format!(
                "Sandbox image {} is unavailable: {}",
                self.image,
                stderr(&output)
            ))
        }
    }

    /// Whether the Orbi has a container. A Docker that gives no answer is an error: "none" would leave
    /// what runs in it alone.
    fn exists(&self, bot_id: &str, limit: Duration) -> Result<bool, String> {
        match self.docker_within(limit, &["container", "inspect", &container_name(bot_id)]) {
            Ok(output) => Ok(output.status.success()),
            Err(e) if e.starts_with("no answer within ") => Err(format!("docker inspect: {e}")),
            Err(_) => Ok(false), // no Docker here at all
        }
    }

    fn require_managed(&self, bot_id: &str, limit: Duration) -> Result<(), String> {
        let name = container_name(bot_id);
        let output = self
            .docker_within(
                limit,
                &[
                    "inspect",
                    "--format",
                    "{{index .Config.Labels \"orbitbot.managed\"}}",
                    &name,
                ],
            )
            .map_err(|e| format!("docker inspect: {e}"))?;
        if output.status.success() && output.stdout.trim_ascii() == b"orbitbot" {
            Ok(())
        } else {
            Err(format!(
                "Refusing to stop or remove unmanaged container {name}"
            ))
        }
    }

    fn seed_auth(&self, home: &Path, harness: &str) -> Result<(), String> {
        // Claude Code keeps its login itself (ADR 37): nothing of it is copied.
        if harness == "claude" {
            return Ok(());
        }
        let Some(source_home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return Ok(());
        };
        if !is_real_dir(home) {
            return Ok(());
        }
        let files = crate::auth::auth_files(harness);
        for name in files {
            let source = source_home.join(name);
            let target = home.join(name);
            // Skip anything already there, and links the Orbi placed on the way.
            let linked = target
                .ancestors()
                .skip(1)
                .take_while(|p| *p != home)
                .any(|p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()));
            if source.exists() && fs::symlink_metadata(&target).is_err() && !linked {
                copy_tree(&source, &target)?;
            }
        }
        Ok(())
    }
}

/// What to do with the container an Orbi has.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Use,
    Start,
    Replace,
}

/// `actual`: `orbitbot|image|socket|run-config|running|created`. Another socket or run-config means
/// that the container cannot work with this server; an older image only brings older programs, so a
/// running container younger than `keep` stays.
fn what_to_do(
    actual: &str,
    [image, socket, run_config]: [&str; 3],
    keep: Duration,
    now: chrono::DateTime<chrono::Utc>,
) -> Found {
    let mut parts = actual.split('|');
    let mut next = || parts.next().unwrap_or_default();
    let (_, its_image, its_socket, its_config) = (next(), next(), next(), next());
    let running = next() == "true";
    if (its_socket, its_config) != (socket, run_config) {
        return Found::Replace;
    }
    if its_image != image {
        let age = chrono::DateTime::parse_from_rfc3339(next())
            .ok()
            .and_then(|created| (now - created.to_utc()).to_std().ok());
        return if running && age.is_some_and(|age| age < keep) {
            Found::Use
        } else {
            Found::Replace
        };
    }
    if running { Found::Use } else { Found::Start }
}

/// Whether `path` is a real folder, not a link to one (an Orbi may have swapped it).
fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The login part of a file that also holds settings, MCP servers and project data: only this
/// field belongs to a sign-out, the rest is the home's own.
fn shared_field(file: &str) -> Option<&'static str> {
    (file == ".claude.json").then_some("oauthAccount")
}

fn remove_field(home: &Path, file: &str, field: &str) -> std::io::Result<()> {
    let (_, bytes) = read_auth(home, file)?;
    // Not a JSON object: the program cannot read a login from it either.
    let Ok(mut map) = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)
    else {
        return Ok(());
    };
    // A console sign-in leaves its key beside the account: signed out means no access is left.
    let account = map.remove(field).is_some();
    let key = map.remove("primaryApiKey").is_some();
    if !account && !key {
        return Ok(());
    }
    write_auth(home, file, &serde_json::to_vec_pretty(&map)?)
}

/// Deletes the credential files in `home` (sign out); a shared file only loses its login
/// fields. Never follows a link, also not one swapped in during the call. One file that cannot be deleted does not keep the others.
pub fn remove_auth(home: &Path, files: &[&str]) -> Result<(), String> {
    const ELOOP: i32 = if cfg!(target_os = "macos") { 62 } else { 40 };
    let mut failed = Vec::new();
    for file in files {
        let removed = match shared_field(file) {
            Some(field) => remove_field(home, file, field),
            None => at::parent(home, file, false).and_then(|(dir, name)| at::unlink(&dir, &name)),
        };
        match removed {
            Ok(()) => {}
            // Nothing there, or a link the Orbi placed on the way: no credential to delete.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) || e.raw_os_error() == Some(ELOOP) => {}
            Err(e) => failed.push(format!("{}: {e}", home.join(file).display())),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// Reads a credential file inside an Orbi-writable home without following any link, at any
/// depth: every folder is opened relative to the one before (`openat` with `O_NOFOLLOW`), and
/// the file must be a plain file on the opened handle. Returns its time and content.
pub fn read_auth(home: &Path, file: &str) -> std::io::Result<(std::time::SystemTime, Vec<u8>)> {
    use std::io::Read;
    let (dir, name) = at::parent(home, file, false)?;
    let handle = at::open(&dir, &name, at::O_RDONLY | at::O_NONBLOCK, 0)?;
    let meta = handle.metadata()?;
    // A shared file also holds the history of every project.
    let limit: u64 = match shared_field(file) {
        Some(_) => 16 * 1024 * 1024,
        None => 64 * 1024,
    };
    if !meta.is_file() || meta.len() > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a plain credential file",
        ));
    }
    // The Orbi may grow the file after the check: never read more than the limit.
    let mut bytes = Vec::new();
    handle.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "credential file too large",
        ));
    }
    Ok((meta.modified()?, bytes))
}

/// Writes a credential file inside an Orbi-writable home without following any link: beside
/// the file under a fixed name, then renamed over it inside the same opened folder, so a running
/// program never sees a missing or half-written file.
pub fn write_auth(home: &Path, file: &str, bytes: &[u8]) -> std::io::Result<()> {
    const TMP: &str = ".orbitbot-auth-sync";
    let (dir, name) = at::parent(home, file, true)?;
    let _ = at::unlink(&dir, TMP); // usually not there
    let mut handle = at::open(&dir, TMP, at::O_WRONLY | at::O_CREAT | at::O_EXCL, 0o600)?;
    handle.write_all(bytes)?;
    handle.sync_all()?;
    drop(handle);
    at::rename(&dir, TMP, &name)
}

/// Minimal `openat` family: std has no names for them, and the server must never follow a link
/// an Orbi placed in its home, also not one swapped in between a check and a use.
pub(crate) mod at {
    use std::ffi::{CString, c_char, c_int, c_uint};
    use std::fs::File;
    use std::io::{Error, ErrorKind, Result};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::path::{Component, Path};

    unsafe extern "C" {
        fn openat(dirfd: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
        fn mkdirat(dirfd: c_int, path: *const c_char, mode: Mode) -> c_int;
        fn renameat(
            from_dir: c_int,
            from: *const c_char,
            to_dir: c_int,
            to: *const c_char,
        ) -> c_int;
        fn unlinkat(dirfd: c_int, path: *const c_char, flags: c_int) -> c_int;
        fn linkat(
            from_dir: c_int,
            from: *const c_char,
            to_dir: c_int,
            to: *const c_char,
            flags: c_int,
        ) -> c_int;
    }

    #[cfg(target_os = "macos")]
    type Mode = u16;
    #[cfg(not(target_os = "macos"))]
    type Mode = u32;

    const AT_FDCWD: c_int = if cfg!(target_os = "macos") { -2 } else { -100 };
    pub const O_RDONLY: c_int = 0;
    pub const O_WRONLY: c_int = 1;
    #[cfg(target_os = "macos")]
    mod flags {
        pub const O_NONBLOCK: i32 = 0x4;
        pub const O_CREAT: i32 = 0x200;
        pub const O_EXCL: i32 = 0x800;
        pub const O_NOFOLLOW: i32 = 0x100;
        pub const O_DIRECTORY: i32 = 0x100000;
        pub const O_CLOEXEC: i32 = 0x1000000;
    }
    #[cfg(not(target_os = "macos"))]
    mod flags {
        pub const O_NONBLOCK: i32 = 0o4000;
        pub const O_CREAT: i32 = 0o100;
        pub const O_EXCL: i32 = 0o200;
        pub const O_CLOEXEC: i32 = 0o2000000;
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        pub const O_NOFOLLOW: i32 = 0o100000;
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        pub const O_DIRECTORY: i32 = 0o40000;
        #[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
        pub const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
        pub const O_DIRECTORY: i32 = 0o200000;
    }
    use flags::{O_CLOEXEC, O_DIRECTORY, O_NOFOLLOW};
    pub use flags::{O_CREAT, O_EXCL, O_NONBLOCK};

    fn c(name: &str) -> Result<CString> {
        CString::new(name).map_err(|_| Error::new(ErrorKind::InvalidInput, "nul in name"))
    }

    fn raw_open(dir: c_int, name: &str, flags: c_int, mode: c_uint) -> Result<File> {
        let name = c(name)?;
        // SAFETY: a valid NUL-terminated name; the returned descriptor is owned by the File.
        let fd = unsafe { openat(dir, name.as_ptr(), flags | O_NOFOLLOW | O_CLOEXEC, mode) };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: `fd` is a fresh descriptor nobody else owns.
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    pub fn open(dir: &File, name: &str, flags: c_int, mode: c_uint) -> Result<File> {
        raw_open(dir.as_raw_fd(), name, flags, mode)
    }

    /// Opens the folder that holds `file` (relative to `home`), folder by folder, never through
    /// a link; with `create`, missing folders are made (0700).
    pub fn parent(home: &Path, file: &str, create: bool) -> Result<(File, String)> {
        let home = c(&home.to_string_lossy())?;
        // SAFETY: as in `raw_open`; `home` is a server-made path, only its last part is checked.
        let fd = unsafe {
            openat(
                AT_FDCWD,
                home.as_ptr(),
                O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: fresh descriptor.
        let mut dir = unsafe { File::from_raw_fd(fd) };
        let mut parts: Vec<String> = Vec::new();
        for part in Path::new(file).components() {
            match part {
                Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
                _ => return Err(Error::new(ErrorKind::InvalidInput, "bad credential path")),
            }
        }
        let name = parts
            .pop()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "empty credential path"))?;
        for part in parts {
            let next = match open(&dir, &part, O_RDONLY | O_DIRECTORY, 0) {
                Err(e) if create && e.kind() == ErrorKind::NotFound => {
                    let cpart = c(&part)?;
                    // SAFETY: valid descriptor and name.
                    if unsafe { mkdirat(dir.as_raw_fd(), cpart.as_ptr(), 0o700) } < 0 {
                        return Err(Error::last_os_error());
                    }
                    open(&dir, &part, O_RDONLY | O_DIRECTORY, 0)?
                }
                other => other?,
            };
            dir = next;
        }
        Ok((dir, name))
    }

    /// The folder at `path` (a path the server made and trusts; only its last part is checked).
    pub fn open_root(path: &Path) -> Result<File> {
        let path = c(&path.to_string_lossy())?;
        // SAFETY: as in `raw_open`.
        let fd = unsafe {
            openat(
                AT_FDCWD,
                path.as_ptr(),
                O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: fresh descriptor.
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    pub const DT_DIR: u8 = 4;
    pub const DT_REG: u8 = 8;

    /// The folder `name` inside `dir`, never through a link.
    pub fn open_dir(dir: &File, name: &str) -> Result<File> {
        open(dir, name, O_RDONLY | O_DIRECTORY, 0)
    }

    /// Like `open_dir`, but a missing folder is made (0700).
    pub fn open_or_make_dir(dir: &File, name: &str) -> Result<File> {
        match open_dir(dir, name) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let cname = c(name)?;
                // SAFETY: valid descriptor and name.
                if unsafe { mkdirat(dir.as_raw_fd(), cname.as_ptr(), 0o700) } < 0 {
                    let e = Error::last_os_error();
                    if e.kind() != ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
                open_dir(dir, name)
            }
            other => other,
        }
    }

    #[repr(C)]
    struct Dirent {
        ino: u64,
        #[cfg(target_os = "macos")]
        seekoff: u64,
        #[cfg(not(target_os = "macos"))]
        off: i64,
        reclen: u16,
        #[cfg(target_os = "macos")]
        namlen: u16,
        kind: u8,
        name: [c_char; 1],
    }

    unsafe extern "C" {
        fn fdopendir(fd: c_int) -> *mut std::ffi::c_void;
        #[cfg_attr(
            all(target_os = "macos", target_arch = "x86_64"),
            link_name = "readdir$INODE64"
        )]
        fn readdir(dir: *mut std::ffi::c_void) -> *mut Dirent;
        fn closedir(dir: *mut std::ffi::c_void) -> c_int;
    }

    /// What the folder holds: the name and the type the file system names (`DT_*`, 0 = unknown).
    /// Read from the opened folder itself, so it is the folder that was opened, even when its
    /// name is swapped for a link meanwhile. The type of a link is `DT_LNK`, never its target's.
    pub fn entries(dir: &File) -> Result<Vec<(String, u8)>> {
        let own = open(dir, ".", O_RDONLY | O_DIRECTORY, 0)?; // a new descriptor to give away
        // SAFETY: `fdopendir` takes over the descriptor, which is closed with `closedir`.
        let stream = unsafe { fdopendir(std::os::fd::IntoRawFd::into_raw_fd(own)) };
        if stream.is_null() {
            return Err(Error::last_os_error());
        }
        let mut list = Vec::new();
        loop {
            // SAFETY: `stream` is open; the entry stays valid until the next call.
            let entry = unsafe { readdir(stream) };
            if entry.is_null() {
                break;
            }
            // SAFETY: a valid entry; its name is NUL-terminated.
            let (name, kind) = unsafe {
                let name = std::ffi::CStr::from_ptr(std::ptr::addr_of!((*entry).name).cast());
                (name.to_string_lossy().into_owned(), (*entry).kind)
            };
            if name != "." && name != ".." {
                list.push((name, kind));
            }
        }
        // SAFETY: closes the stream and its descriptor once.
        unsafe { closedir(stream) };
        Ok(list)
    }

    /// Moves `from` of one opened folder to `to` of another.
    pub fn rename_between(from_dir: &File, from: &str, to_dir: &File, to: &str) -> Result<()> {
        let (from, to) = (c(from)?, c(to)?);
        // SAFETY: valid descriptors and names.
        if unsafe {
            renameat(
                from_dir.as_raw_fd(),
                from.as_ptr(),
                to_dir.as_raw_fd(),
                to.as_ptr(),
            )
        } < 0
        {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    /// Gives `from` of one opened folder the second name `to` in another (a hard link). Fails with
    /// `AlreadyExists` on a name that is taken, also by a link; a link is never followed.
    pub fn link_between(from_dir: &File, from: &str, to_dir: &File, to: &str) -> Result<()> {
        let (from, to) = (c(from)?, c(to)?);
        // SAFETY: valid descriptors and names; without a flag `linkat` does not follow `from`.
        if unsafe {
            linkat(
                from_dir.as_raw_fd(),
                from.as_ptr(),
                to_dir.as_raw_fd(),
                to.as_ptr(),
                0,
            )
        } < 0
        {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    pub fn unlink(dir: &File, name: &str) -> Result<()> {
        let name = c(name)?;
        // SAFETY: valid descriptor and name; unlinkat never follows a link.
        if unsafe { unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } < 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }

    pub fn rename(dir: &File, from: &str, to: &str) -> Result<()> {
        let (from, to) = (c(from)?, c(to)?);
        let fd = dir.as_raw_fd();
        // SAFETY: valid descriptor and names; both stay inside the opened folder.
        if unsafe { renameat(fd, from.as_ptr(), fd, to.as_ptr()) } < 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
}

/// This server's mark in the names of its throwaway containers: several servers (production and
/// test instances) can share one Docker, and each may only clean up its own (`set_instance`).
static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Sets the mark from the data folder, once at start: the same folder gives the same mark after
/// a restart, so the new server finds what the old one left behind.
pub fn set_instance(data_dir: &Path) {
    let _ =
        INSTANCE.set(crate::md5::md5_hex(data_dir.to_string_lossy().as_bytes())[..8].to_string());
}

fn query_prefix() -> String {
    match INSTANCE.get() {
        Some(mark) => format!("orbitbot-query-{mark}-"),
        None => "orbitbot-query-".to_string(),
    }
}

/// The names of this run of the server: what else carries its mark is left from an earlier run.
fn run_prefix() -> String {
    static RUN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let run = RUN.get_or_init(|| crate::short_id()[..4].to_string());
    format!("{}{run}-", query_prefix())
}

/// The name of a throwaway container that answers one question (status, model list).
pub fn query_name() -> String {
    format!("{}{}", run_prefix(), crate::short_id())
}

/// Removes the throwaway containers (`query_name`) a stopped server left behind: a restart in
/// the middle of a memory summary or a status question kills the docker client, not its
/// container. Those of this run and of other servers on the same Docker stay, so it may run next
/// to questions of this server. Without Docker (or with a stuck one, after the time limit) it does
/// nothing.
pub fn remove_stray_queries() -> usize {
    // Only this server's own: without its mark (set_instance) another server's could match.
    if INSTANCE.get().is_none() {
        return 0;
    }
    let mut list = Command::new("docker");
    let filter = format!("name=^{}", query_prefix());
    list.args(["ps", "--all", "--filter", &filter])
        .args(["--format", "{{.ID}} {{.Names}}"]);
    let Ok(out) = crate::computer::limited_output(list) else {
        return 0;
    };
    let ids = strays(&String::from_utf8_lossy(&out.stdout), &run_prefix());
    if ids.is_empty() {
        return 0;
    }
    let mut remove = Command::new("docker");
    remove.args(["rm", "--force"]).args(&ids);
    let _ = crate::computer::limited_output(remove);
    ids.len()
}

/// The ids in a list of `id name` lines whose name does not start with `mine`.
fn strays(list: &str, mine: &str) -> Vec<String> {
    list.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(_, name)| !name.starts_with(mine))
        .map(|(id, _)| id.to_string())
        .collect()
}

/// Runs a throwaway container with the time limit. Killing the docker client leaves its
/// container running, so a failed one is removed by name.
fn query(command: Command, name: &str) -> Result<std::process::Output, String> {
    query_within(command, name, crate::computer::QUERY_TIMEOUT)
}

fn query_within(
    command: Command,
    name: &str,
    limit: Duration,
) -> Result<std::process::Output, String> {
    crate::computer::output_within(command, limit).inspect_err(|_| {
        let mut remove = Command::new("docker");
        remove.args(["rm", "--force", name]);
        let _ = crate::computer::limited_output(remove);
    })
}

/// How much of one memory file goes into the prompt. The whole prompt can be one argument of the
/// program, and Linux allows 128 KiB for one.
const MEMORY_LIMIT: usize = 32 * 1024;

/// The memory text for the prompt: cut when it is too long, with a note that says so.
pub fn memory_excerpt(mut text: String) -> String {
    let size = text.len();
    if size > MEMORY_LIMIT {
        let cut = (0..=MEMORY_LIMIT)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        text.truncate(cut);
        text.push_str(&format!(
            "\n[Gekürzt: Die Datei ist {} KB groß, hier stehen nur die ersten {} KB. Lies den Rest in der Datei und kürze sie jetzt auf unter {} KB: fasse zusammen und lösche Veraltetes.]",
            size.div_ceil(1024),
            MEMORY_LIMIT / 1024,
            MEMORY_LIMIT / 1024
        ));
    }
    text
}

pub fn container_name(bot_id: &str) -> String {
    format!("orbitbot-{bot_id}")
}

/// Mounts Claude Code's login folder. Read-only for everything but `claude_keeper` and the sign-in: Claude Code then
/// uses the login but never sends the refresh token, which it could not store again, and no Orbi can
/// replace or delete the login of the others.
fn claude_mount(login: &Path, writable: bool) -> [String; 2] {
    let access = if writable { "" } else { ",readonly" };
    [
        "--mount".into(),
        format!(
            "type=bind,source={},target={CLAUDE_LOGIN}{access}",
            login.display()
        ),
    ]
}

fn host_ids() -> Result<(String, String), String> {
    let id = |arg| {
        let output = Command::new("id")
            .arg(arg)
            .output()
            .map_err(|e| format!("id {arg}: {e}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            Err(stderr(&output))
        }
    };
    Ok((id("-u")?, id("-g")?))
}

/// Makes the files the sandbox mounts safe to mount. `MEMORY.md` and `prompts` live in
/// the Orbi's folder, so anything else the Orbi put there is replaced. `passwd` and
/// `group` live in a folder only the server can reach (`DATA_DIR/sandbox/<id>`), because
/// a link the Orbi planted at a mount source would be followed by Docker as root.
fn prepare_mount_files(
    bot_id: &str,
    data_dir: &Path,
    uid: &str,
    gid: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let bot_dir = data_dir.join("bots").join(bot_id);
    let memory = bot_dir.join("MEMORY.md");
    let prompts_mount = bot_dir.join("prompts");
    if !fs::symlink_metadata(&memory).is_ok_and(|m| m.is_file()) {
        write_new(&memory, b"").map_err(|e| format!("sandbox memory: {e}"))?;
    }
    if !fs::symlink_metadata(&prompts_mount).is_ok_and(|m| m.is_dir()) {
        remove_if_present(&prompts_mount)
            .and_then(|()| fs::create_dir(&prompts_mount))
            .map_err(|e| format!("sandbox prompts: {e}"))?;
    }
    let dir = mount_dir(data_dir, bot_id);
    fs::create_dir_all(&dir).map_err(|e| format!("sandbox mounts: {e}"))?;
    let passwd = dir.join("passwd");
    let group = dir.join("group");
    ensure_file(
        &passwd,
        format!("orbi:x:{uid}:{gid}:OrbitBot Orbi:{CONTAINER_HOME}:/bin/bash\n").as_bytes(),
    )
    .map_err(|e| format!("sandbox passwd: {e}"))?;
    ensure_file(&group, format!("orbitbot:x:{gid}:\n").as_bytes())
        .map_err(|e| format!("sandbox group: {e}"))?;
    Ok((passwd, group))
}

/// Whether the docker CLI on the host or its dynamic loader reads this variable itself
/// (`DOCKER_HOST`, `LD_PRELOAD`, `PATH`, proxies …): such a name must never be set on the CLI's
/// own environment, so it cannot go through `docker exec --env NAME`.
pub(crate) fn host_reads_env(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "PATH"
            | "HOME"
            | "USER"
            | "SHELL"
            | "TMPDIR"
            | "HTTP_PROXY"
            | "HTTPS_PROXY"
            | "NO_PROXY"
            | "ALL_PROXY"
            | "GODEBUG"
            | "GOTRACEBACK"
            | "GOMAXPROCS"
            | "GOGC"
            | "GOMEMLIMIT"
    ) || [
        "DOCKER_",
        "LD_",
        "DYLD_",
        "BUILDKIT_",
        "SSL_",
        "XDG_",
        "CURL_",
        "OTEL_",
    ]
    .iter()
    .any(|prefix| upper.starts_with(prefix))
}

/// Environment variable names `env` takes as a variable and never as an option or a program.
fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The server-only folder that holds the generated `passwd` and `group` of one Orbi.
fn mount_dir(data_dir: &Path, bot_id: &str) -> PathBuf {
    data_dir.join("sandbox").join(bot_id)
}

/// Keeps `path` a plain file with exactly `contents`; a running container keeps its file.
fn ensure_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let plain = fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
    if plain && fs::read(path).is_ok_and(|c| c == contents) {
        return Ok(());
    }
    write_new(path, contents)
}

/// Replaces `path` with a new regular file. A link at `path` is removed, never followed.
fn write_new(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    remove_if_present(path)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(contents)
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(source).map_err(|e| format!("{}: {e}", source.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
        for entry in fs::read_dir(source).map_err(|e| format!("{}: {e}", source.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", source.display()))?;
            copy_tree(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else if meta.is_file() {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut input = fs::File::open(source).map_err(|e| format!("{}: {e}", source.display()))?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)
            .map_err(|e| format!("{}: {e}", target.display()))?;
        std::io::copy(&mut input, &mut output)
            .and_then(|_| output.set_permissions(meta.permissions()))
            .map_err(|e| format!("{}: {e}", target.display()))?;
    }
    Ok(())
}

fn stderr(output: &std::process::Output) -> String {
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.trim();
    if message.is_empty() {
        format!("Docker exited with {}", output.status)
    } else {
        message.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser_form::limited_with_stdin;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn throwaway_names_carry_this_servers_mark_so_a_restart_cleans_only_its_own() {
        set_instance(Path::new("/var/lib/orbitbot"));
        let mark = &crate::md5::md5_hex(b"/var/lib/orbitbot")[..8];
        let name = query_name();
        assert!(
            name.starts_with(&format!("orbitbot-query-{mark}-")),
            "{name}"
        );
        assert_eq!(name.len(), "orbitbot-query-".len() + 8 + 1 + 4 + 1 + 8);

        // What this run asks stays, also while the strays go.
        let old = format!("orbitbot-query-{mark}-0123abcd");
        let list = format!("aa {name}\nbb {old}\n");
        assert_eq!(strays(&list, &run_prefix()), ["bb"]);
    }

    #[test]
    fn a_second_name_lands_in_the_opened_folder_when_its_path_becomes_a_link() {
        let root = std::env::temp_dir().join(format!("ob-link-{}", crate::short_id()));
        for name in ["held", "work/d", "outside"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("held/one"), "x").unwrap();
        let held = at::open_root(&root.join("held")).unwrap();
        let (dir, name) = at::parent(&root.join("work"), "d/a.txt", false).unwrap();
        // Between the look and the second name the folder is swapped for a link.
        std::fs::rename(root.join("work/d"), root.join("work/old")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("work/d")).unwrap();
        at::link_between(&held, "one", &dir, &name).unwrap();
        assert!(root.join("work/old/a.txt").is_file());
        assert_eq!(std::fs::read_dir(root.join("outside")).unwrap().count(), 0);
        // A taken name is not replaced.
        let taken = at::link_between(&held, "one", &dir, &name).unwrap_err();
        assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_image_waits_while_the_container_is_in_use() {
        let wanted = ["new", "1-2", "6;2g"];
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-23T12:00:00Z")
            .unwrap()
            .to_utc();
        let (none, two_days) = (Duration::ZERO, Duration::from_secs(48 * 3600));
        let day_old = "2026-12-22T12:00:00.123456789Z";
        for (image, socket, config, running, created, keep, expected) in [
            ("new", "1-2", "6;2g", true, day_old, none, Found::Use),
            ("new", "1-2", "6;2g", false, day_old, none, Found::Start),
            ("old", "1-2", "6;2g", true, day_old, none, Found::Replace),
            ("old", "1-2", "6;2g", true, day_old, two_days, Found::Use),
            (
                "old",
                "1-2",
                "6;2g",
                true,
                day_old,
                Duration::MAX,
                Found::Use,
            ),
            (
                "old",
                "1-2",
                "6;2g",
                false,
                day_old,
                Duration::MAX,
                Found::Replace,
            ),
            (
                "old",
                "1-2",
                "6;2g",
                true,
                "2026-12-20T12:00:00Z",
                two_days,
                Found::Replace,
            ),
            (
                "old",
                "1-2",
                "6;2g",
                true,
                "?",
                Duration::MAX,
                Found::Replace,
            ),
            (
                "old",
                "1-3",
                "6;2g",
                true,
                day_old,
                Duration::MAX,
                Found::Replace,
            ),
            (
                "new",
                "1-3",
                "6;2g",
                true,
                day_old,
                two_days,
                Found::Replace,
            ),
            (
                "new",
                "1-2",
                "6;1g",
                true,
                day_old,
                two_days,
                Found::Replace,
            ),
        ] {
            let actual = format!("orbitbot|{image}|{socket}|{config}|{running}|{created}");
            assert_eq!(
                what_to_do(&actual, wanted, keep, now),
                expected,
                "{actual} {keep:?}"
            );
        }
    }

    #[test]
    fn the_stdin_command_keeps_the_value_out_of_every_argument() {
        // P0-3: the value goes to the program's stdin; `docker exec -i` keeps that pipe open and
        // nothing of it is in the argument list `ps` shows.
        let secret = "dummy-Passw0rd-xyz";
        let sandbox = Sandbox::default();
        let args: Vec<String> = ["--session", "orbitbot-b1", "batch", "--json"]
            .map(String::from)
            .into();
        let command = sandbox.stdin_command("agent-browser", &args, "b1");
        let argv: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(command.get_program(), "docker");
        assert_eq!(argv[0], "exec");
        assert_eq!(argv[1], "-i", "{argv:?}");
        assert!(argv.iter().any(|arg| arg == "batch"));
        assert!(argv.iter().all(|arg| !arg.contains(secret)), "{argv:?}");
        assert_eq!(command.get_envs().count(), 0);
        // The ordinary command stays without `-i`: no program reads our stdin there.
        let plain = sandbox.command("agent-browser", &args, &[], "b1");
        assert_ne!(plain.get_args().nth(1).unwrap(), "-i");
    }

    /// A Docker that does not answer holds nothing for ever, and is never taken for "no container".
    #[test]
    fn a_docker_that_hangs_ends_every_step_with_an_error() {
        let dir = crate::runner::test_dir();
        let docker = dir.join("docker");
        fs::write(&docker, "#!/bin/sh\nsleep 40\n").unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
        let sandbox = Sandbox {
            program: docker.display().to_string(),
            ..Sandbox::default()
        };
        let started = std::time::Instant::now();
        std::thread::scope(|scope| {
            for (what, end) in [
                ("pause", scope.spawn(|| sandbox.pause("ab12"))),
                ("stop", scope.spawn(|| sandbox.stop("ab12", &dir))),
                ("remove", scope.spawn(|| sandbox.remove_container("ab12"))),
                ("wake", scope.spawn(|| sandbox.wake("ab12").map(drop))),
                ("image", scope.spawn(|| sandbox.image_id().map(drop))),
            ] {
                let error = end.join().unwrap().expect_err(what);
                assert!(error.contains("no answer within"), "{what}: {error}");
            }
        });
        assert!(started.elapsed() < Duration::from_secs(25));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn piped_stdin_reaches_the_program_and_not_its_arguments() {
        let mut command = Command::new("sh");
        command.args(["-c", "cat; echo \"args:$*\""]);
        let output = limited_with_stdin(command, b"value-from-stdin\n", QUERY_TIMEOUT).unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("value-from-stdin"), "{text}");
        assert!(!text.contains("args:value"), "{text}");
        // A program that never reads its stdin does not hang or fail the write.
        let mut quiet = Command::new("sh");
        quiet.args(["-c", "exit 3"]);
        let output = limited_with_stdin(quiet, &vec![b'x'; 1 << 20], QUERY_TIMEOUT).unwrap();
        assert_eq!(output.status.code(), Some(3));
    }

    #[test]
    fn credential_files_are_read_and_written_but_never_through_a_link() {
        let root = std::env::temp_dir().join(format!("orbitbot-authat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (home, outside) = (root.join("home"), root.join("outside"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let file = ".claude/.credentials.json";
        // Missing folders are made; the write replaces the file in one step.
        write_auth(&home, file, b"one").unwrap();
        write_auth(&home, file, b"two").unwrap();
        assert_eq!(read_auth(&home, file).unwrap().1, b"two");
        assert!(!home.join(".claude/.orbitbot-auth-sync").exists());
        // A folder swapped for a link: neither read nor written through it.
        fs::write(outside.join(".credentials.json"), "secret").unwrap();
        fs::remove_dir_all(home.join(".claude")).unwrap();
        std::os::unix::fs::symlink(&outside, home.join(".claude")).unwrap();
        assert!(read_auth(&home, file).is_err());
        assert!(write_auth(&home, file, b"x").is_err());
        assert_eq!(
            fs::read_to_string(outside.join(".credentials.json")).unwrap(),
            "secret"
        );
        // The file itself as a link, and the home itself as a link.
        fs::remove_file(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join(".credentials.json"), home.join(file)).unwrap();
        assert!(read_auth(&home, file).is_err());
        let linked = root.join("linked-home");
        std::os::unix::fs::symlink(&outside, &linked).unwrap();
        assert!(read_auth(&linked, ".credentials.json").is_err());
        assert!(write_auth(&home, "../escape", b"x").is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sign_out_deletes_credentials_but_never_through_a_link() {
        let root = std::env::temp_dir().join(format!("orbitbot-signout-{}", std::process::id()));
        let (home, outside) = (root.join("home"), root.join("outside"));
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(home.join(".codex/auth.json"), "token").unwrap();
        fs::write(outside.join(".credentials.json"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, home.join(".claude")).unwrap();
        remove_auth(
            &home,
            &[".codex/auth.json", ".claude/.credentials.json", ".missing"],
        )
        .unwrap();
        assert!(!home.join(".codex/auth.json").exists());
        assert!(outside.join(".credentials.json").exists());
        // A folder in the place of one file is reported, and the next file still goes.
        fs::create_dir_all(home.join(".claude.json")).unwrap();
        fs::write(home.join(".codex/auth.json"), "token").unwrap();
        assert!(remove_auth(&home, &[".claude.json", ".codex/auth.json"]).is_err());
        assert!(!home.join(".codex/auth.json").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_safe_environment_names_reach_the_shell_line() {
        let sandbox = Sandbox::default();
        let command = sandbox.command(
            "claude",
            &[],
            &[
                ("GOOD_NAME1".into(), "a b".into()),
                ("bad;touch x".into(), "1".into()),
                ("1BAD".into(), "1".into()),
                ("".into(), "1".into()),
            ],
            "ab12",
        );
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[3..5], ["--env", "GOOD_NAME1"], "{args:?}");
        assert_eq!(&args[9..], ["sh", "claude"], "{args:?}");
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(
            envs,
            [(
                std::ffi::OsStr::new("GOOD_NAME1"),
                Some(std::ffi::OsStr::new("a b"))
            )]
        );
    }

    #[test]
    fn a_secret_value_is_never_an_argument_of_docker_exec() {
        // P0-3 for `botctl secret run --env`: `ps -eo args` on the host shows the docker CLI's
        // arguments, and the shell in the container sees its own. Only the name may be there.
        let secret = "dummy-Passw0rd-xyz";
        let sandbox = Sandbox::default();
        let env = [("MAIL_PASSWORD".to_string(), secret.to_string())];
        for command in [
            sandbox.command("sh", &["-c".into(), "true".into()], &env, "ab12"),
            sandbox.harness_command("sh", &["-c".into(), "true".into()], &env, "ab12"),
        ] {
            let args: Vec<String> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(args.iter().all(|a| !a.contains(secret)), "{args:?}");
            assert!(args.windows(2).any(|w| w == ["--env", "MAIL_PASSWORD"]));
        }
        // The value still reaches the program.
        let args = ["-c".into(), "printf '%s' \"$MAIL_PASSWORD\"".into()];
        let out = run_inside(&sandbox.command("sh", &args, &env, "ab12"));
        assert_eq!(String::from_utf8_lossy(&out.stdout), secret);
        // Names the docker CLI reads itself never reach its environment.
        let env = [
            ("DOCKER_HOST".to_string(), "tcp://elsewhere".to_string()),
            ("LD_PRELOAD".to_string(), "/x.so".to_string()),
            ("PATH".to_string(), "/usr/bin".to_string()),
        ];
        let command = sandbox.command("true", &[], &env, "ab12");
        assert_eq!(command.get_envs().count(), 0);
        assert!(host_reads_env("http_proxy") && !host_reads_env("GOOGLE_API_KEY"));
    }

    /// Runs the script of `docker exec <container> sh -c …` on this machine, without the two
    /// paths that exist only in the container.
    fn run_inside(command: &Command) -> std::process::Output {
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        // `docker exec` hands the `--env NAME` values from its own environment to the program.
        let args = &args[args.iter().position(|a| a == "sh").unwrap()..];
        let script = args[2].replace("cd '/orbitbot/workspace'", "cd /tmp");
        let mut local = Command::new(&args[0]);
        for (k, v) in command.get_envs() {
            if let Some(v) = v {
                local.env(k, v);
            }
        }
        local
            .arg("-c")
            .arg(script)
            .args(&args[3..])
            .output()
            .unwrap()
    }

    #[test]
    fn long_prompts_are_separate_arguments_and_arrive_unchanged() {
        let long = "x".repeat(100 * 1024);
        let odd = "it's \"$HOME\" `id`\n$(id) ü -- \\";
        let args = [
            "-c".into(),
            "printf '%s|' \"$KEY\" \"$@\"".into(),
            "sh".into(),
            odd.into(),
            long.clone(),
            long.clone(),
        ];
        let env = [("KEY".to_string(), odd.to_string())];
        let sandbox = Sandbox::default();
        for command in [
            sandbox.command("sh", &args, &env, "ab12"),
            sandbox.harness_command("sh", &args, &env, "ab12"),
        ] {
            // Linux: MAX_ARG_STRLEN.
            assert!(command.get_args().all(|a| a.len() < 128 * 1024));
        }
        let out = run_inside(&sandbox.command("sh", &args, &env, "ab12"));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{odd}|{odd}|{long}|{long}|")
        );
    }

    #[test]
    fn a_long_memory_is_cut_with_a_note() {
        assert_eq!(memory_excerpt("kurz".into()), "kurz");
        // "ä" has two bytes, so the limit falls inside one.
        let text = memory_excerpt(format!("a{}", "ä".repeat(MEMORY_LIMIT)));
        assert!(text.len() < MEMORY_LIMIT + 500);
        assert!(text.starts_with("aää") && text.contains("[Gekürzt: Die Datei ist 65 KB"));
    }

    #[test]
    fn a_sign_out_changes_only_the_account_in_claudes_settings() {
        let root = unique_root("claude-json");
        let file = ".claude.json";
        let own = root.join("own");
        fs::create_dir_all(own.join(".claude")).unwrap();
        // Larger than a credential file may be: it also holds the history of every project.
        let settings = serde_json::json!({
            "mcpServers":{"a":{"command":"b"}}, "history":"h".repeat(100 * 1024)
        });
        let mut signed_in = settings.clone();
        signed_in["oauthAccount"] = serde_json::json!({"emailAddress":"old"});
        signed_in["primaryApiKey"] = "sk-test".into();
        fs::write(own.join(file), signed_in.to_string()).unwrap();
        fs::write(own.join(".claude/.credentials.json"), "token").unwrap();
        remove_auth(&own, crate::auth::auth_files("claude")).unwrap();
        assert!(!own.join(".claude/.credentials.json").exists());
        let after: serde_json::Value =
            serde_json::from_slice(&fs::read(own.join(file)).unwrap()).unwrap();
        assert_eq!(after, settings);
        // Unreadable or a link: left alone, and no reason for a sign-out to fail.
        fs::write(own.join(file), "{broken").unwrap();
        remove_auth(&own, &[file]).unwrap();
        assert_eq!(fs::read(own.join(file)).unwrap(), b"{broken");
        let other = root.join("other.json");
        fs::write(&other, signed_in.to_string()).unwrap();
        fs::remove_file(own.join(file)).unwrap();
        std::os::unix::fs::symlink(&other, own.join(file)).unwrap();
        remove_auth(&own, &[file]).unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), signed_in.to_string());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_the_sign_in_and_the_keeper_get_the_login_folder_writable() {
        let sandbox = Sandbox::default();
        let args = |command: Command| -> Vec<String> {
            command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let login = Path::new("/data/auth/claude/login");
        let (writable, readonly) = (
            "type=bind,source=/data/auth/claude/login,target=/run/orbitbot/claude-login",
            "type=bind,source=/data/auth/claude/login,target=/run/orbitbot/claude-login,readonly",
        );
        let env = [(
            "CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(),
            CLAUDE_LOGIN.to_string(),
        )];
        // The sign-in and `claude auth status`/`logout`: Claude Code writes its own login.
        let sign_in = args(
            sandbox
                .interactive(
                    "exec claude auth login",
                    Path::new("/h"),
                    &[],
                    Some(login),
                    "l",
                )
                .unwrap(),
        );
        let status = args(
            sandbox
                .claude_keeper_command(&["auth", "status", "--json"], &env, None, login, "q")
                .unwrap(),
        );
        for args in [&sign_in, &status] {
            assert!(args.iter().any(|a| a == writable), "{args:?}");
        }
        assert_eq!(&status[status.len() - 3..], ["auth", "status", "--json"]);
        // A plain answer only reads it, and a program without it gets no such mount.
        let oneshot = |dir| {
            args(
                sandbox
                    .oneshot_command("claude", &["-p".into()], &env, None, dir, "q")
                    .unwrap(),
            )
        };
        let with = oneshot(Some(login));
        assert!(with.iter().any(|a| a == readonly), "{with:?}");
        assert!(!with.iter().any(|a| a == writable), "{with:?}");
        assert!(!oneshot(None).iter().any(|a| a.contains("/auth/claude")));
        // Only the login folder came back from a copy: the home is made, and the run is the
        // server's own user, who may read the login.
        let data = std::env::temp_dir().join(format!("orbitbot-home-{}", crate::short_id()));
        let home = data.join("auth/claude/home");
        let restored = args(
            sandbox
                .oneshot_command(
                    "claude",
                    &["-p".into()],
                    &env,
                    Some(&home),
                    Some(login),
                    "q",
                )
                .unwrap(),
        );
        let made = fs::metadata(&home).expect("the home is made");
        fs::remove_dir_all(&data).unwrap();
        assert_eq!(made.mode() & 0o777, 0o700);
        assert!(restored.iter().any(|a| a == "--user"), "{restored:?}");
        assert_eq!(claude_mount(login, false)[1], readonly);
    }

    #[test]
    fn the_model_list_container_has_the_sandbox_limits() {
        let sandbox = Sandbox::default();
        let home =
            std::env::temp_dir().join(format!("orbitbot-models-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let command = sandbox
            .output_command(
                "codex",
                &["debug", "models"],
                Some(&home),
                "orbitbot-query-1",
            )
            .unwrap();
        std::fs::remove_dir_all(&home).unwrap();
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for flag in [
            "--read-only",
            "--cap-drop",
            "no-new-privileges",
            "--pids-limit",
            "--memory",
            "--cpus",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag} in {args:?}");
        }
        let at = |word: &str| args.iter().position(|a| a == word).unwrap();
        assert!(at("--cap-drop") < at("--entrypoint") && at("--entrypoint") < at("debug"));
        assert_eq!(&args[args.len() - 2..], ["debug", "models"]);
        assert_eq!(args[at("--name") + 1], "orbitbot-query-1");
        // Without a home folder the image's own writable folders are needed: no read-only.
        let bare = sandbox
            .output_command("codex", &["debug", "models"], None, "orbitbot-query-1")
            .unwrap();
        let bare: Vec<String> = bare
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!bare.iter().any(|a| a == "--read-only") && bare.iter().any(|a| a == "--cap-drop"));
    }

    #[test]
    fn the_summary_container_is_a_throwaway_with_env_names_only() {
        let sandbox = Sandbox::default();
        let command = sandbox
            .oneshot_command(
                "claude",
                &["-p".into(), "--".into(), "Fasse zusammen".into()],
                &[("ANTHROPIC_API_KEY".into(), "sk-geheim".into())],
                None,
                None,
                "orbitbot-query-2",
            )
            .unwrap();
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[..2], ["run", "--rm"]);
        assert!(args.iter().any(|a| a == "--cap-drop"), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("sk-geheim")), "{args:?}");
        let at = |word: &str| args.iter().position(|a| a == word).unwrap();
        assert_eq!(args[at("--workdir") + 1], "/tmp");
        assert_eq!(args[at("--env") + 1], "ANTHROPIC_API_KEY");
        assert!(at("--env") < at(&sandbox.image));
        assert_eq!(&args[args.len() - 3..], ["-p", "--", "Fasse zusammen"]);
        assert!(
            command
                .get_envs()
                .any(|(k, v)| k == "ANTHROPIC_API_KEY" && v.is_some_and(|v| v == "sk-geheim"))
        );
    }

    #[test]
    fn docker_exec_uses_the_orbi_container_and_stop_marker() {
        let sandbox = Sandbox::default();
        let command = sandbox.command(
            "claude",
            &["--mode".into(), "json".into()],
            &[("ORBITBOT_TOKEN".into(), "secret".into())],
            "ab12",
        );
        assert_eq!(command.get_program(), "docker");
        let args: Vec<_> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            &args[..6],
            [
                "exec",
                "--workdir",
                "/orbitbot/workspace",
                "--env",
                "ORBITBOT_TOKEN",
                "orbitbot-ab12"
            ]
        );
        assert!(args[8].contains("/orbitbot/run.stop"));
        assert_eq!(&args[9..], ["sh", "claude", "--mode", "json"]);
        assert!(args.iter().all(|a| !a.contains("secret")), "{args:?}");
    }

    #[test]
    fn write_new_replaces_a_link_instead_of_following_it() {
        let root = std::env::temp_dir().join(format!("orbitbot-link-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let victim = root.join("victim");
        fs::write(&victim, "keep").unwrap();
        let marker = root.join("run.stop");
        std::os::unix::fs::symlink(&victim, &marker).unwrap();
        write_new(&marker, b"stopped\n").unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        assert!(fs::symlink_metadata(&marker).unwrap().is_file());
        fs::remove_dir_all(root).unwrap();
    }

    fn unique_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("orbitbot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn mount_files_are_server_only_and_links_are_replaced() {
        // Regression (audit C1): the Orbi plants links where passwd/group used to be
        // mounted from; before `docker start` they must not matter.
        let root = unique_root("mount-files");
        let bot_dir = root.join("bots/ab12");
        fs::create_dir_all(&bot_dir).unwrap();
        let secret = root.join("vault.key");
        fs::write(&secret, "secret").unwrap();
        for name in ["passwd", "group", "MEMORY.md"] {
            std::os::unix::fs::symlink(&secret, bot_dir.join(name)).unwrap();
        }
        let (passwd, group) = prepare_mount_files("ab12", &root, "1000", "1000").unwrap();
        // The mount sources are outside the Orbi-writable folder.
        assert!(!passwd.starts_with(&bot_dir) && !group.starts_with(&bot_dir));
        assert!(passwd.starts_with(root.join("sandbox/ab12")));
        assert!(
            fs::read_to_string(&passwd)
                .unwrap()
                .starts_with("orbi:x:1000:1000:")
        );
        assert_eq!(fs::read_to_string(&group).unwrap(), "orbitbot:x:1000:\n");
        // MEMORY.md is a plain, empty file again; the secret is untouched.
        let memory = fs::symlink_metadata(bot_dir.join("MEMORY.md")).unwrap();
        assert!(memory.is_file());
        assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
        // Tampering with the server-only files is repaired on the next call.
        fs::remove_file(&passwd).unwrap();
        std::os::unix::fs::symlink(&secret, &passwd).unwrap();
        prepare_mount_files("ab12", &root, "1000", "1000").unwrap();
        assert!(fs::symlink_metadata(&passwd).unwrap().is_file());
        assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_linked_home_is_left_alone() {
        // Regression (audit L1): sign-out and credential copies skip a linked home.
        let root = unique_root("linked-home");
        let (outside, home) = (root.join("outside"), root.join("home"));
        fs::create_dir_all(outside.join(".codex")).unwrap();
        fs::write(outside.join(".codex/auth.json"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, &home).unwrap();
        remove_auth(&home, &[".codex/auth.json"]).unwrap();
        assert!(outside.join(".codex/auth.json").exists());
        assert!(write_auth(&home, ".codex/auth.json", b"new").is_err());
        assert_eq!(
            fs::read_to_string(outside.join(".codex/auth.json")).unwrap(),
            "keep"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_plain_files_recursively() {
        let root =
            std::env::temp_dir().join(format!("orbitbot-sandbox-test-{}", std::process::id()));
        let source = root.join("source");
        let target = root.join("target");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("MEMORY.md"), "private").unwrap();
        copy_tree(&source, &target).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("MEMORY.md")).unwrap(),
            "private"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
