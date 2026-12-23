//! "Server einrichten": installs OrbitBot on a fresh Ubuntu server over SSH.
//!
//! 1. The app creates its own Ed25519 key (once) in its private folder.
//! 2. It signs in once (existing SSH key or the root password via `SSH_ASKPASS`, never
//!    stored) and adds its public key to `~/.ssh/authorized_keys`.
//! 3. It uploads the bundled server package and runs its installer, which reports
//!    progress lines (`::orbitbot-step n/3 text`) and returns as soon as the service runs
//!    (`::orbitbot-done`, after a few seconds).
//! 4. The server installs Docker, the programs, the Linux desktop and speech input in the
//!    background (`orbitbot-setup` unit); the setup in the server UI goes on meanwhile and
//!    shows that progress (`GET /api/setup`) only where it has to wait.
//!
//! Afterwards the server runs on its own; the app only opens a tunnel while it is open.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

use crate::connection::{CANCELLED, Kind, Settings, app_dir};

/// Environment variable that turns the app binary into an askpass helper for one SSH call.
pub const ASKPASS_ENV: &str = "ORBITBOT_ASKPASS_SECRET";
const SERVICE_USER: &str = "orbitbot";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub kind: Kind,
    pub host: String,
    pub ssh_port: u16,
    pub user: String,
    pub password: String,
}

fn ssh_dir() -> Result<PathBuf, String> {
    let dir = app_dir()?.join("ssh");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir)
}

fn key_path() -> Result<PathBuf, String> {
    Ok(ssh_dir()?.join("id_ed25519"))
}

/// SSH options for the tunnel and setup: the app's key and known hosts when `app_key`.
pub fn ssh_options(ssh_port: Option<u16>, app_key: bool) -> Result<Vec<String>, String> {
    let mut options = Vec::new();
    if let Some(port) = ssh_port {
        options.extend(["-p".into(), port.to_string()]);
    }
    if app_key {
        let known_hosts = ssh_dir()?.join("known_hosts");
        options.extend([
            "-i".into(),
            key_path()?.display().to_string(),
            "-o".into(),
            "IdentitiesOnly=yes".into(),
            "-o".into(),
            format!("UserKnownHostsFile=\"{}\"", known_hosts.display()),
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
        ]);
    }
    Ok(options)
}

/// Creates the app's key pair once and returns the public key line.
pub fn ensure_key() -> Result<String, String> {
    let key = key_path()?;
    if !key.exists() {
        let status = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "orbitbot-mac", "-f"])
            .arg(&key)
            .stdin(Stdio::null())
            .status()
            .map_err(|error| format!("Schlüssel konnte nicht erstellt werden: {error}"))?;
        if !status.success() {
            return Err("Schlüssel konnte nicht erstellt werden".into());
        }
    }
    std::fs::read_to_string(key.with_extension("pub"))
        .map(|text| text.trim().to_string())
        .map_err(|error| error.to_string())
}

fn validate(request: &Request) -> Result<String, String> {
    let host = request.host.trim();
    let user = request.user.trim();
    let valid_host = !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | ':'));
    let valid_user = !user.is_empty()
        && user
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'));
    if !valid_host {
        return Err("Gib die IP-Adresse deines Servers ein, zum Beispiel 203.0.113.10".into());
    }
    if !valid_user {
        return Err("Der Benutzername ist ungültig".into());
    }
    if request.ssh_port == 0 {
        return Err("Der SSH-Port muss zwischen 1 und 65535 liegen".into());
    }
    Ok(format!("{user}@{host}"))
}

fn ssh(target: &str, port: u16, app_key: bool) -> Result<Command, String> {
    let mut command = Command::new("ssh");
    command.env_remove(ASKPASS_ENV);
    // No `-p 22`: an alias in ~/.ssh/config keeps its own port.
    command
        .args(ssh_options((port != 22).then_some(port), app_key)?)
        .args(["-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=15"]);
    if !app_key {
        // The setup's own known-hosts file, so a fresh server never asks a question.
        let known_hosts = ssh_dir()?.join("known_hosts");
        command.args([
            "-o".to_string(),
            format!("UserKnownHostsFile=\"{}\"", known_hosts.display()),
            "-o".to_string(),
            "StrictHostKeyChecking=accept-new".to_string(),
        ]);
    }
    command.arg(target);
    Ok(command)
}

fn run(mut command: Command) -> Result<String, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("SSH konnte nicht gestartet werden: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Keys that "OrbitBot entfernen" left in `~/.ssh` (`keep_key`): a server OrbitBot set up may
/// accept nothing else, and `ssh` never tries a file with such a name by itself.
fn kept_keys() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let ssh = PathBuf::from(home).join(".ssh");
    let first = ssh.join("orbitbot_ed25519");
    std::iter::once(first)
        .chain((2..10).map(|number| ssh.join(format!("orbitbot_ed25519_{number}"))))
        .filter(|key| key.is_file())
        .collect()
}

/// Signs in once and adds the app's key. Tries the app key, then the Mac's own SSH keys, then
/// the kept keys of an earlier OrbitBot, then the password.
fn authorize(target: &str, request: &Request) -> Result<(), String> {
    let public = ensure_key()?;
    let mut check = ssh(target, request.ssh_port, true)?;
    check.args(["-o", "BatchMode=yes", "true"]);
    if run(check).is_ok() {
        return Ok(());
    }
    let install = format!(
        "umask 077; mkdir -p ~/.ssh; touch ~/.ssh/authorized_keys; grep -qxF '{public}' ~/.ssh/authorized_keys || echo '{public}' >> ~/.ssh/authorized_keys"
    );
    let mut existing = ssh(target, request.ssh_port, false)?;
    existing.args(["-o", "BatchMode=yes", &install]);
    let error = match run(existing) {
        Ok(_) => return Ok(()),
        Err(error) => error,
    };
    if error.contains("Permission denied") {
        for key in kept_keys() {
            let mut kept = ssh(target, request.ssh_port, false)?;
            kept.arg("-i").arg(key);
            kept.args(["-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes", &install]);
            if run(kept).is_ok() {
                return Ok(());
            }
        }
    }
    if request.password.is_empty() {
        return Err(if error.contains("Permission denied") {
            "Gib das Root-Passwort deines Servers ein".into()
        } else {
            friendly(&error)
        });
    }
    let helper = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut with_password = ssh(target, request.ssh_port, false)?;
    with_password
        .args([
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "NumberOfPasswordPrompts=1",
            &install,
        ])
        .env("SSH_ASKPASS", helper)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env(ASKPASS_ENV, &request.password);
    run(with_password).map(|_| ()).map_err(|error| {
        if keys_only(&error) {
            "Dieser Server nimmt kein Passwort an, nur SSH-Schlüssel. Hinterlege beim Anbieter den Schlüssel deines Macs und lass das Passwort leer.".into()
        } else if error.contains("Permission denied") {
            "Das Passwort stimmt nicht. Du findest oder änderst es auf der Webseite deines Server-Anbieters.".into()
        } else {
            friendly(&error)
        }
    })
}

/// The `known_hosts` name of a server: the host, or `[host]:port` for another SSH port.
fn known_hosts_entry(host: &str, ssh_port: u16) -> String {
    let host = host.trim();
    if ssh_port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{ssh_port}")
    }
}

/// Removes the stored host key of a server, after the person said that it was set up
/// again (the setup window's button). Never done silently: a changed key can also mean
/// that someone else answers on that address.
pub fn forget_host(host: &str, ssh_port: u16) -> Result<(), String> {
    validate(&Request {
        kind: Kind::Own,
        host: host.into(),
        ssh_port,
        user: "root".into(),
        password: String::new(),
    })?;
    let known_hosts = ssh_dir()?.join("known_hosts");
    if !known_hosts.exists() {
        return Ok(());
    }
    let _ = Command::new("ssh-keygen")
        .args(["-R", &known_hosts_entry(host, ssh_port), "-f"])
        .arg(&known_hosts)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

/// `Permission denied (publickey).`: the brackets name what the server would accept.
fn keys_only(error: &str) -> bool {
    error
        .split_once("Permission denied (")
        .and_then(|(_, rest)| rest.split_once(')'))
        .is_some_and(|(methods, _)| {
            !methods.contains("password") && !methods.contains("keyboard-interactive")
        })
}

/// Translates common SSH errors into short German text.
fn friendly(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("password change required") || lower.contains("password has expired") {
        // Hetzner and others mail a password that works only once.
        "Dein Server will zuerst ein neues Passwort. Öffne das Programm „Terminal“, gib „ssh root@“ mit der IP-Adresse dahinter ein, melde dich an und lege das neue Passwort fest. Trage es dann hier ein.".into()
    } else if lower.contains("timed out") || lower.contains("no route") {
        "Der Server antwortet nicht. Prüfe die IP-Adresse und ob der Server läuft.".into()
    } else if lower.contains("connection refused") {
        "Der Server lehnt die Verbindung ab. Prüfe den SSH-Port (meist 22).".into()
    } else if lower.contains("could not resolve") {
        "Diese Adresse gibt es nicht. Prüfe die IP-Adresse.".into()
    } else if lower.contains("host key") {
        "Der Server hat sich verändert. Wenn du ihn neu aufgesetzt hast, klicke unten auf „Server wurde neu aufgesetzt: trotzdem verbinden“.".into()
    } else if error.is_empty() {
        "Die Verbindung zum Server hat nicht geklappt.".into()
    } else {
        format!("Die Verbindung zum Server hat nicht geklappt ({error}).")
    }
}

/// The server must be Ubuntu 24.04 or newer on x86-64 or arm64, signed in as root. Returns its
/// processor (`uname -m`), which picks the server package.
fn check_server(target: &str, port: u16) -> Result<String, String> {
    let mut command = ssh(target, port, true)?;
    command.args([
        "-o",
        "BatchMode=yes",
        "uname -m; . /etc/os-release; echo \"$ID $VERSION_ID\"; id -u",
    ]);
    let output = run(command).map_err(|error| friendly(&error))?;
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    server_supported(&lines).map(String::from)
}

fn server_supported<'a>(lines: &[&'a str]) -> Result<&'a str, String> {
    let [arch, os, uid, ..] = lines else {
        return Err("Der Server hat unerwartet geantwortet".into());
    };
    if !matches!(*arch, "x86_64" | "aarch64") {
        return Err(format!(
            "OrbitBot braucht einen Server mit x86-64- oder ARM64-Prozessor (dieser hat {arch})."
        ));
    }
    let (id, version) = os.split_once(' ').unwrap_or((os, ""));
    let release = version
        .trim_matches('"')
        .split_once('.')
        .and_then(|(year, month)| Some((year.parse::<u32>().ok()?, month.parse::<u32>().ok()?)));
    if id != "ubuntu"
        || !release
            .is_some_and(|(year, month)| (1..=12).contains(&month) && (year, month) >= (24, 4))
    {
        return Err(
            "OrbitBot braucht Ubuntu 24.04 oder neuer. Wähle bei deinem Anbieter „Ubuntu 24.04“ als Betriebssystem."
                .into(),
        );
    }
    if *uid != "0" {
        return Err("Melde dich mit dem Benutzer root an.".into());
    }
    Ok(*arch)
}

fn bundle_path(resources: PathBuf, arch: &str) -> Result<PathBuf, String> {
    let path = resources
        .join("resources")
        .join(format!("orbitbot-server-linux-{arch}.tar.gz"));
    if path.exists() {
        Ok(path)
    } else {
        Err(crate::host::or_moved(
            "Das Server-Paket fehlt in dieser App. Lade die App neu herunter.",
        ))
    }
}

pub fn checksum(file: &Path) -> Result<String, String> {
    let output = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .arg(file)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .next()
        .filter(|s| {
            output.status.success() && s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
        })
        .map(str::to_owned)
        .ok_or("SHA-256 konnte nicht berechnet werden.".into())
}

// The caller changes to /opt. Verify the complete download before replacing an installation.
fn unpack_command(sha: &str) -> String {
    format!(
        "set -eu
\
        umask 077
\
        exec 9>orbitbot-upload.lock
\
        flock -x 9
\
        cat > orbitbot-dist.tgz.part
\
        echo '{sha}  orbitbot-dist.tgz.part' | sha256sum -c -
\
        rm -rf orbitbot-dist.staging
\
        mkdir orbitbot-dist.staging
\
        tar -xzf orbitbot-dist.tgz.part -C orbitbot-dist.staging --strip-components=1
\
        echo '{sha}' > orbitbot-dist.staging/.bundle-sha256
\
        rm -rf orbitbot-dist
\
        mv orbitbot-dist.staging orbitbot-dist
\
        rm orbitbot-dist.tgz.part"
    )
}

/// Like `Command::output`, but kills the program as soon as `cancelled` returns true.
pub fn output_unless(
    command: &mut Command,
    cancelled: &dyn Fn() -> bool,
) -> Result<Output, String> {
    fn drain(pipe: Option<impl Read + Send + 'static>) -> Option<JoinHandle<Vec<u8>>> {
        pipe.map(|mut pipe| {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                bytes
            })
        })
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            // The readers end with the pipes; nothing waits for them.
            return Err(CANCELLED.into());
        }
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            let collect = |reader: Option<JoinHandle<Vec<u8>>>| {
                reader.and_then(|r| r.join().ok()).unwrap_or_default()
            };
            return Ok(Output {
                status,
                stdout: collect(stdout),
                stderr: collect(stderr),
            });
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Cancelling only stops the transfer: the server unpacks into a staging folder after the
/// checksum matched, so a cut-off upload changes nothing there.
fn upload(
    target: &str,
    port: u16,
    bundle: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let sha = checksum(bundle)?;
    let mut probe = ssh(target, port, true)?;
    probe.args(["-o","BatchMode=yes","test -f /opt/orbitbot-dist/share/deploy/install-server.sh && cat /opt/orbitbot-dist/.bundle-sha256"]);
    if run(probe).is_ok_and(|s| s.trim() == sha) {
        return Ok(());
    }
    let file = std::fs::File::open(bundle).map_err(|error| error.to_string())?;
    let mut command = ssh(target, port, true)?;
    command.args([
        "-o",
        "BatchMode=yes",
        &format!("set -e; cd /opt; {}", unpack_command(&sha)),
    ]);
    let output = output_unless(command.stdin(file), cancelled)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Das Hochladen hat nicht geklappt ({}).",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Parses an installer progress line: `::orbitbot-step 3/7 Text`.
fn progress(line: &str) -> Option<(u32, u32, String)> {
    let rest = line.strip_prefix("::orbitbot-step ")?;
    let (count, text) = rest.split_once(' ')?;
    let (step, total) = count.split_once('/')?;
    Some((step.parse().ok()?, total.parse().ok()?, text.to_string()))
}

/// Why the installation failed: what the installer says itself, else its last line.
fn failure(said: Option<String>, tail: &[String], stderr: &str) -> String {
    match said {
        Some(reason) => format!("Die Installation ist abgebrochen. {reason}"),
        None => {
            let detail = tail.last().map_or(stderr.trim(), String::as_str);
            format!("Die Installation ist abgebrochen. Versuche es noch einmal. ({detail})")
        }
    }
}

fn install(target: &str, port: u16, harden: bool, report: &dyn Fn(Value)) -> Result<(), String> {
    let flag = if harden { " --harden" } else { "" };
    let mut command = ssh(target, port, true)?;
    command.args([
        "-o",
        "BatchMode=yes",
        &format!(
            "bash /opt/orbitbot-dist/share/deploy/install-server.sh {SERVICE_USER} --start{flag} 2>&1"
        ),
    ]);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut tail: Vec<String> = Vec::new();
    let mut said = None;
    let mut done = false;
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((step, total, text)) = progress(&line) {
                report(json!({"phase":"install","step":step,"total":total,"text":text}));
            } else if line.trim() == "::orbitbot-done" {
                done = true;
            } else if let Some(reason) = line.strip_prefix("::orbitbot-error ") {
                said = Some(reason.trim().to_string());
            } else {
                tail.push(line);
                if tail.len() > 20 {
                    tail.remove(0);
                }
            }
        }
    }
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() && done {
        Ok(())
    } else {
        Err(failure(said, &tail, &stderr))
    }
}

fn deploy(
    target: &str,
    port: u16,
    resources: PathBuf,
    harden: bool,
    report: &dyn Fn(Value),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let arch = check_server(target, port)?;
    let bundle = bundle_path(resources, &arch)?;
    if cancelled() {
        return Err(CANCELLED.into());
    }
    report(json!({"phase":"upload","text":"OrbitBot hochladen"}));
    upload(target, port, &bundle, cancelled)?;
    if cancelled() {
        return Err(CANCELLED.into());
    }
    // From here on the installer replaces the running service, so it always runs to the
    // end. `final` tells the setup window that "Abbrechen" no longer applies.
    report(
        json!({"phase":"install","step":1,"total":3,"text":"OrbitBot installieren","final":true}),
    );
    install(target, port, harden, report)
}

/// `cancelled` stops the update until the installer starts (see `deploy`).
pub fn update(
    settings: &Settings,
    resources: PathBuf,
    report: &dyn Fn(Value),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if cancelled() {
        return Err(CANCELLED.into());
    }
    // install-server.sh replaces the one default service; another instance is not its to restart.
    if settings.remote_port != 7420 {
        return Err("Dieser Server läuft nicht auf dem Standardanschluss 7420. Aktualisiere ihn direkt auf dem Server.".into());
    }
    if !settings.app_key {
        // Earlier versions let a user connect through an existing ~/.ssh/config alias.
        let request = Request {
            kind: settings.kind,
            host: settings.target.clone(),
            ssh_port: settings.ssh_port.unwrap_or(22),
            user: String::new(),
            password: String::new(),
        };
        authorize(&settings.target, &request)?;
    }
    deploy(
        &settings.target,
        settings.ssh_port.unwrap_or(22),
        resources,
        false,
        report,
        cancelled,
    )
}

/// Runs the whole setup and returns the connection settings for the new server.
pub fn run_setup(
    mut request: Request,
    resources: PathBuf,
    report: &dyn Fn(Value),
) -> Result<Settings, String> {
    let target = validate(&request)?;
    report(json!({"phase":"connect","text":"Mit dem Server verbinden"}));
    authorize(&target, &request)?;
    drop(std::mem::take(&mut request.password));
    if request.kind == Kind::Own {
        let mut probe = ssh(&target, request.ssh_port, true)?;
        probe.args([
            "-o",
            "BatchMode=yes",
            "curl -fsS --max-time 5 http://127.0.0.1:7420/healthz",
        ]);
        let health: Value = run(probe)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if health["ok"] != true {
            return Err(
                "Auf diesem Anschluss ist kein laufender OrbitBot-Server erreichbar.".into(),
            );
        }
    } else {
        deploy(&target, request.ssh_port, resources, true, report, &|| {
            false
        })?;
    }
    Ok(Settings {
        kind: request.kind,
        target,
        remote_port: 7420,
        ssh_port: (request.ssh_port != 22).then_some(request.ssh_port),
        app_key: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(host: &str, user: &str) -> Request {
        Request {
            kind: Kind::New,
            host: host.into(),
            ssh_port: 22,
            user: user.into(),
            password: String::new(),
        }
    }

    #[test]
    fn bundle_hash_matches_known_bytes_and_verification_precedes_replacement() {
        let path = std::env::temp_dir().join(format!("orbit-checksum-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let sha = checksum(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let script = unpack_command(&sha);
        assert!(script.find("sha256sum -c -").unwrap() < script.find("tar -xzf").unwrap());
        assert!(script.find("tar -xzf").unwrap() < script.find("rm -rf orbitbot-dist\n").unwrap());
    }

    #[test]
    fn host_and_user_are_validated() {
        assert_eq!(
            validate(&request(" 203.0.113.5 ", "root")).unwrap(),
            "root@203.0.113.5"
        );
        assert!(validate(&request("srv.example.com", "root")).is_ok());
        assert!(validate(&request("host name", "root")).is_err());
        assert!(validate(&request("203.0.113.5;rm", "root")).is_err());
        assert!(validate(&request("203.0.113.5", "root x")).is_err());
        assert!(validate(&request("", "root")).is_err());
    }

    #[test]
    fn host_cannot_be_an_ssh_option() {
        // A leading dash would turn the host into an SSH option.
        let result = validate(&request("-oProxyCommand", "root"));
        assert!(result.is_ok_and(|target| target.starts_with("root@")));
    }

    #[test]
    fn installer_progress_lines_are_parsed() {
        assert_eq!(
            progress("::orbitbot-step 3/3 OrbitBot starten"),
            Some((3, 3, "OrbitBot starten".into()))
        );
        assert_eq!(progress("apt-get install"), None);
    }

    #[test]
    fn a_failed_installation_shows_the_reason_the_installer_names() {
        let tail = ["Started orbitbotd.service".to_string()];
        assert_eq!(
            failure(Some("Auf dem Server sind nur 7 GB frei.".into()), &tail, ""),
            "Die Installation ist abgebrochen. Auf dem Server sind nur 7 GB frei."
        );
        assert_eq!(
            failure(None, &tail, "x"),
            "Die Installation ist abgebrochen. Versuche es noch einmal. (Started orbitbotd.service)"
        );
        assert!(failure(None, &[], "Permission denied\n").ends_with("(Permission denied)"));
    }

    #[test]
    fn output_unless_collects_output_or_kills_on_cancel() {
        let done = output_unless(
            Command::new("/bin/sh").args(["-c", "echo out; echo err >&2"]),
            &|| false,
        )
        .unwrap();
        assert!(done.status.success());
        assert_eq!(
            (&done.stdout[..], &done.stderr[..]),
            (&b"out\n"[..], &b"err\n"[..])
        );

        let started = std::time::Instant::now();
        let cancel_at = started + Duration::from_millis(200);
        let result = output_unless(Command::new("/bin/sleep").arg("10"), &|| {
            std::time::Instant::now() >= cancel_at
        });
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_cancelled_update_touches_no_server() {
        let settings = Settings {
            kind: Kind::New,
            target: "root@192.0.2.1".into(),
            remote_port: 7420,
            ssh_port: None,
            app_key: true,
        };
        let reported = std::cell::Cell::new(0);
        let result = update(
            &settings,
            PathBuf::new(),
            &|_| reported.set(reported.get() + 1),
            &|| true,
        );
        assert_eq!(result.err().as_deref(), Some(CANCELLED));
        assert_eq!(reported.get(), 0);
    }

    #[test]
    fn ubuntu_24_04_or_newer_supports_x86_64_and_arm64_as_root() {
        assert!(server_supported(&["x86_64", "ubuntu \"24.04\"", "0"]).is_ok());
        assert!(server_supported(&["x86_64", "ubuntu 24.10", "0"]).is_ok());
        assert!(server_supported(&["x86_64", "ubuntu 26.04", "0"]).is_ok());
        assert_eq!(
            server_supported(&["aarch64", "ubuntu 24.04", "0"]),
            Ok("aarch64")
        );
        assert!(server_supported(&["riscv64", "ubuntu 24.04", "0"]).is_err());
        for os in [
            "ubuntu 22.04",
            "ubuntu 24.03",
            "ubuntu 24",
            "ubuntu 24.x",
            "ubuntu 25.13",
        ] {
            assert!(server_supported(&["x86_64", os, "0"]).is_err(), "{os}");
        }
        assert!(server_supported(&["x86_64", "debian 12", "0"]).is_err());
        assert!(server_supported(&["x86_64", "ubuntu 24.04", "1000"]).is_err());
    }

    #[test]
    fn ssh_errors_become_german() {
        assert!(
            friendly("ssh: connect to host 1.2.3.4 port 22: Operation timed out")
                .contains("antwortet nicht")
        );
        assert!(friendly("Connection refused").contains("SSH-Port"));
        // The setup window shows its "remove the old entry" button for this text.
        assert!(
            friendly("Host key verification failed.").starts_with("Der Server hat sich verändert")
        );
    }

    #[test]
    fn a_password_the_server_cannot_take_is_not_called_wrong() {
        assert!(keys_only("root@192.0.2.1: Permission denied (publickey)."));
        assert!(!keys_only(
            "root@192.0.2.1: Permission denied (publickey,password)."
        ));
        assert!(!keys_only("Connection refused"));
        let expired =
            "WARNING: Your password has expired.\nPassword change required but no TTY available.";
        assert!(friendly(expired).contains("neues Passwort"));
    }

    #[test]
    fn known_hosts_names_follow_the_ssh_port() {
        assert_eq!(known_hosts_entry(" 203.0.113.5 ", 22), "203.0.113.5");
        assert_eq!(known_hosts_entry("203.0.113.5", 2222), "[203.0.113.5]:2222");
    }
}
