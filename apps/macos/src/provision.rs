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
const NOT_ROOT: &str = "Melde dich mit dem Benutzer root an. Lässt dein Server das nicht zu, installiere OrbitBot dort im Terminal, wie in der Anleitung unter „A server without root sign-in“.";
/// Cloud images (AWS, Oracle) answer a sign-in as root with one sentence and hang up.
const ROOT_CLOSED: &str = "Dieser Server lässt root nicht hinein. Installiere OrbitBot dort im Terminal, wie in der Anleitung unter „A server without root sign-in“, oder nimm einen Server, der root zulässt.";
const ROOT_CLOSED_OWN: &str = "Dieser Server lässt root nicht hinein. Trage unter „Erweitert“ den Benutzer ein, mit dem du dich sonst auf dem Server anmeldest.";
const KEYS_ONLY: &str = "Dieser Server nimmt kein Passwort an, nur SSH-Schlüssel, und keiner von deinem Mac passt. Hinterlege beim Anbieter den Schlüssel deines Macs und lass das Passwort leer. Hat der Schlüssel eine Passphrase oder liegt er in einer eigenen Datei, gib vorher im Programm „Terminal“ „ssh-add“ ein, ein Leerzeichen und den Pfad der Schlüsseldatei.";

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
    // Its own connection, never one a shared master from ~/.ssh/config holds: that one would let the
    // app in although its key is missing on the server, and the Mac bridge answers only the tunnel's
    // own process (see `bridge.rs`).
    let mut options: Vec<String> = ["-o", "ControlMaster=no", "-o", "ControlPath=none"]
        .map(String::from)
        .into();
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
        Err(ssh_failure(&output.stdout, &output.stderr))
    }
}

/// What a failed call says. A server that refuses root says so on stdout, everything else is on stderr.
fn ssh_failure(stdout: &[u8], stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stdout);
    if root_closed(&said) {
        return said.trim().to_string();
    }
    String::from_utf8_lossy(stderr).trim().to_string()
}

/// `Please login as the user "ubuntu" rather than the user "root".`
fn root_closed(said: &str) -> bool {
    said.to_lowercase().contains("please login as the user")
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

/// A remote command for `sh`. SSH hands every command to the login shell of the account, and fish or
/// csh stop at what `sh` understands. They all read a quoted text the same way, as long as it is one line.
fn in_sh(script: &str) -> String {
    debug_assert!(!script.contains('\n'));
    format!("sh -c '{}'", script.replace('\'', r"'\''"))
}

/// The remote command that adds the key. A last line without its line break gets it first: the key
/// would stick to it, and then neither of the two lets anybody in.
fn add_key_command(public: &str) -> String {
    in_sh(&format!(
        "umask 077; mkdir -p ~/.ssh; touch ~/.ssh/authorized_keys; \
         grep -qxF '{public}' ~/.ssh/authorized_keys || {{ \
         [ -z \"$(tail -c 1 ~/.ssh/authorized_keys)\" ] || echo >> ~/.ssh/authorized_keys; \
         echo '{public}' >> ~/.ssh/authorized_keys; }}"
    ))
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
    let install = add_key_command(&public);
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
    if root_closed(&error) {
        return Err(match request.kind {
            Kind::Own => ROOT_CLOSED_OWN,
            _ => ROOT_CLOSED,
        }
        .into());
    }
    if request.password.is_empty() {
        return Err(if keys_only(&error) {
            KEYS_ONLY.into()
        } else if error.contains("Permission denied") {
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
            KEYS_ONLY.into()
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
        "Der Server antwortet nicht. Prüfe die IP-Adresse, ob der Server läuft und ob die Firewall bei deinem Anbieter den SSH-Port (meist 22) erlaubt.".into()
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
        &in_sh("uname -m; . /etc/os-release; echo \"$ID $VERSION_ID\"; id -u"),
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
        return Err(NOT_ROOT.into());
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

/// What the server says when another upload or installation holds the lock. English, for `upload_error`.
const UPLOAD_BUSY: &str = "orbitbot-upload-busy";

// The caller changes to /opt. Verify the complete download before replacing an installation. On a full
// disk the unfinished copy goes again: the running server needs the space. English, for `upload_error`.
// Every attempt loads into a file of its own and takes the lock only to unpack: a server does not notice for
// up to hours that the Mac at the other end is gone, and the dead upload would block every new one.
fn unpack_command(sha: &str) -> String {
    format!(
        "set -eu; \
         export LC_ALL=C; \
         umask 077; \
         part=orbitbot-dist.tgz.part.$$; \
         staging=orbitbot-dist.staging.$$; \
         find . -maxdepth 1 \"(\" -name \"orbitbot-dist.tgz.part*\" -o -name \"orbitbot-dist.staging*\" \")\" \
         -mmin +60 -exec rm -rf \"{{}}\" + 2>/dev/null || true; \
         trap 'rm -rf \"$part\" \"$staging\"' EXIT; \
         cat > \"$part\"; \
         echo \"{sha}  $part\" | sha256sum -c -; \
         exec 9>orbitbot-upload.lock; \
         flock -w 120 9 || {{ echo {UPLOAD_BUSY} >&2; exit 1; }}; \
         rm -rf \"$staging\"; \
         mkdir \"$staging\"; \
         tar -xzf \"$part\" -C \"$staging\" --strip-components=1; \
         echo {sha} > \"$staging/.bundle-sha256\"; \
         rm -rf orbitbot-dist; \
         mv \"$staging\" orbitbot-dist"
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
        &in_sh(&format!("cd /opt || exit 1; {}", unpack_command(&sha))),
    ]);
    let output = output_unless(command.stdin(file), cancelled)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(upload_error(&String::from_utf8_lossy(&output.stderr)))
    }
}

fn upload_error(said: &str) -> String {
    if said.contains("No space left on device") {
        "Auf dem Server ist kein Speicherplatz mehr frei. Lösche dort, was du nicht brauchst, und versuche es noch einmal.".into()
    } else if said.contains(UPLOAD_BUSY) {
        // The words of `install-server.sh` for the same case.
        "Auf dem Server läuft schon eine Installation. Warte ein paar Minuten und versuche es noch einmal.".into()
    } else {
        format!("Das Hochladen hat nicht geklappt ({}).", said.trim())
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

/// The remote command that installs the server. `zone` is this Mac's time zone, for the routines of a
/// new server; a name that is none stays out of the shell there.
fn install_command(harden: bool, zone: Option<&str>) -> String {
    let harden = if harden { " --harden" } else { "" };
    let zone = zone
        .filter(|zone| {
            zone.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_+-".contains(&c))
            })
        })
        .map_or(String::new(), |zone| format!(" --tz {zone}"));
    in_sh(&format!(
        "bash /opt/orbitbot-dist/share/deploy/install-server.sh {SERVICE_USER} --start{harden}{zone} 2>&1"
    ))
}

fn install(target: &str, port: u16, harden: bool, report: &dyn Fn(Value)) -> Result<(), String> {
    let mut command = ssh(target, port, true)?;
    command.args([
        "-o",
        "BatchMode=yes",
        &install_command(harden, crate::host::time_zone().as_deref()),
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
    reach(settings)?;
    deploy(
        &settings.target,
        settings.ssh_port.unwrap_or(22),
        resources,
        false,
        report,
        cancelled,
    )
    .map_err(update_error)
}

/// Whether the app with these `resources` could update the server: asked before the app itself is swapped, because
/// the new one does not open an older server.
pub fn can_update(settings: &Settings, resources: &Path) -> Result<(), String> {
    reach(settings)?;
    let port = settings.ssh_port.unwrap_or(22);
    let arch = check_server(&settings.target, port).map_err(update_error)?;
    bundle_path(resources.to_path_buf(), &arch)?;
    let mut command = ssh(&settings.target, port, true)?;
    command.args(["-o", "BatchMode=yes", &in_sh(&room("/opt/orbitbot"))]);
    enough_room(&run(command).map_err(|error| friendly(&error))?)
}

/// Why the app was not swapped: what `can_update` found out, as finished sentences in the language of the app.
pub fn refusal(reason: &str, english: bool) -> String {
    if !english {
        // The card shows only what ends like a sentence.
        let end = if reason.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        return format!(
            "Es wurde nichts installiert, weil sich dein Server von hier nicht aktualisieren lässt. {reason}{end}"
        );
    }
    let room = reason
        .strip_prefix("Auf dem Server sind nur ")
        .and_then(|rest| rest.strip_suffix(" MB."))
        .and_then(|rest| rest.split_once(" MB frei. OrbitBot braucht "));
    // The openings of `friendly`. A server that refuses the key does answer.
    let silent = !reason.contains("Permission denied")
        && [
            "Der Server antwortet nicht",
            "Der Server lehnt die Verbindung ab",
            "Diese Adresse gibt es nicht",
            "Die Verbindung zum Server hat nicht geklappt",
        ]
        .iter()
        .any(|start| reason.starts_with(start));
    let why = match room {
        Some((free, needed)) => {
            format!("The server has only {free} MB of free disk space. OrbitBot needs {needed} MB.")
        }
        None if silent => "It does not answer right now. Check your internet connection and that the server is running, then try again.".into(),
        None => "Update it on the server itself first.".into(),
    };
    format!("Nothing was installed, because your server cannot be updated from here. {why}")
}

/// Prints for the installation in `root`, in MB: free (on the fuller of the two disks `install-server.sh` looks at),
/// the copies of earlier updates except the newest, which the installer keeps, and the database.
fn room(root: &str) -> String {
    format!(
        "df -Pm /var/lib {root} 2>/dev/null | awk 'NR>1 && (m==\"\" || $4<m) {{m=$4}} END {{print m}}'; \
         ls -d {root}/backup/20??-??-??_??-??-?? 2>/dev/null | sort | sed '$d' | xargs -r du -cm 2>/dev/null | \
         awk 'END {{print $1+0}}'; \
         du -cm {root}/data/orbitbot.sqlite* 2>/dev/null | awk 'END {{print $1+0}}'"
    )
}

/// The rule of `install-server.sh` for an update with finished programs. An answer nobody understands stops nothing:
/// the installer asks again.
fn enough_room(answer: &str) -> Result<(), String> {
    let sizes: Vec<u64> = answer
        .lines()
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    match sizes[..] {
        [free, copies, database] if free + copies < 1000 + 2 * database => Err(format!(
            "Auf dem Server sind nur {free} MB frei. OrbitBot braucht {} MB.",
            1000 + 2 * database
        )),
        _ => Ok(()),
    }
}

fn reach(settings: &Settings) -> Result<(), String> {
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
    Ok(())
}

/// A server the user set up by hand is often reached with an admin account, and root may be locked
/// there: an update then also has the way on the server itself (docs/install.md, "Update").
fn update_error(error: String) -> String {
    if error == NOT_ROOT {
        "Die App kann diesen Server nur als root aktualisieren. Verbinde dich als root oder aktualisiere ihn direkt auf dem Server.".into()
    } else {
        error
    }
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

    #[test]
    fn a_full_server_is_found_out_before_the_app_is_swapped() {
        assert!(enough_room("5000\n0\n100\n").is_ok());
        assert!(enough_room("900\n400\n100\n").is_ok(), "old copies go");
        let full = enough_room("900\n0\n100\n").unwrap_err();
        assert!(
            full.contains("900 MB") && full.contains("1200 MB"),
            "{full}"
        );
        assert!(enough_room("").is_ok());
        assert!(enough_room("what?\n").is_ok());
    }

    #[test]
    fn an_app_that_is_not_swapped_says_why_in_both_languages() {
        let own_way = "Update it on the server itself first.";
        let full = enough_room("900\n0\n100\n").unwrap_err();
        let said = refusal(&full, true);
        assert!(
            said.contains("900 MB") && said.contains("1200 MB"),
            "{said}"
        );
        assert!(!said.contains(own_way), "{said}");
        for error in [
            "Operation timed out",
            "Connection refused",
            "Could not resolve hostname x",
            "",
            "Connection reset by peer",
        ] {
            let said = refusal(&friendly(error), true);
            assert!(said.contains("does not answer"), "{error}: {said}");
            assert!(!said.contains(own_way), "{error}: {said}");
        }
        for reason in [
            update_error(NOT_ROOT.into()),
            friendly("root@192.0.2.1: Permission denied (publickey)."),
        ] {
            assert!(refusal(&reason, true).ends_with(own_way), "{reason}");
        }
        assert_eq!(
            refusal(&full, false),
            format!(
                "Es wurde nichts installiert, weil sich dein Server von hier nicht aktualisieren lässt. {full}"
            )
        );
        // Without its end the card would show another text.
        assert!(refusal("Der Server hat unerwartet geantwortet", false).ends_with("geantwortet."));
    }

    #[test]
    fn only_the_copies_the_installer_lets_go_count_as_room() {
        let root = std::env::temp_dir().join(format!("orbit-room-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let keep = |folder: &str, file: &str, mb: usize| {
            let dir = root.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), vec![1u8; mb << 20]).unwrap();
        };
        // The folders themselves may take a block more.
        let ask = || -> Vec<u64> {
            let output = Command::new("/bin/sh")
                .args(["-c", &in_sh(&room(&root.display().to_string()))])
                .output()
                .unwrap();
            let said = String::from_utf8(output.stdout).unwrap();
            said.lines().map(|line| line.parse().unwrap()).collect()
        };
        keep("data", "orbitbot.sqlite", 2);
        keep("data", "orbitbot.sqlite-wal", 1);
        keep("backup/2026-12-03_10-00-00", "orbitbot.sqlite", 8);
        let [free, copies, database] = ask()[..] else {
            panic!("three numbers")
        };
        assert!(free > 0);
        assert_eq!(copies, 0, "the only copy stays");
        assert!((3..=4).contains(&database), "{database}");
        keep("backup/2026-12-02_10-00-00", "orbitbot.sqlite", 1);
        keep("backup/2026-12-01_10-00-00", "orbitbot.sqlite", 4);
        keep("backup/2026-12-04_10-00-00.part", "orbitbot.sqlite", 16);
        let copies = ask()[1];
        assert!((5..=6).contains(&copies), "{copies}");
        std::fs::remove_dir_all(root).unwrap();
    }

    use std::os::unix::fs::PermissionsExt as _;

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
        assert!(script.find("tar -xzf").unwrap() < script.find("rm -rf orbitbot-dist;").unwrap());
    }

    /// Shells of this Mac that a server account can have as well; fish only where it is installed.
    fn login_shells() -> Vec<&'static str> {
        let fish = ["/opt/homebrew/bin/fish", "/usr/local/bin/fish"];
        let fish = fish.into_iter().find(|shell| Path::new(shell).exists());
        ["/bin/sh", "/bin/bash", "/bin/zsh", "/bin/csh"]
            .into_iter()
            .chain(fish)
            .collect()
    }

    #[test]
    fn every_login_shell_unpacks_the_upload_and_a_full_disk_is_named() {
        let dir = std::env::temp_dir().join(format!("orbit-unpack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (opt, tools) = (dir.join("opt"), dir.join("tools"));
        std::fs::create_dir_all(dir.join("bundle/share")).unwrap();
        std::fs::create_dir_all(&opt).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(dir.join("bundle/share/new"), "new").unwrap();
        // The two programs of Ubuntu that macOS does not have or has under another name.
        for (name, body) in [
            ("flock", "exit 0"),
            ("sha256sum", "exec /usr/bin/shasum -a 256 -c -"),
        ] {
            let tool = tools.join(name);
            std::fs::write(&tool, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let bundle = dir.join("bundle.tgz");
        let packed = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&bundle)
            .arg("-C")
            .arg(&dir)
            .arg("bundle")
            .status()
            .unwrap();
        assert!(packed.success());
        let command = in_sh(&unpack_command(&checksum(&bundle).unwrap()));
        let unpack = |shell: &str| {
            Command::new(shell)
                .args(["-c", &command])
                .current_dir(&opt)
                .env("HOME", &dir)
                .env("PATH", format!("{}:/usr/bin:/bin", tools.display()))
                .stdin(std::fs::File::open(&bundle).unwrap())
                .output()
                .unwrap()
        };
        let names = || {
            let mut names: Vec<_> = std::fs::read_dir(&opt)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        for shell in login_shells() {
            let _ = std::fs::remove_dir_all(opt.join("orbitbot-dist"));
            std::fs::create_dir(opt.join("orbitbot-dist")).unwrap();
            std::fs::write(opt.join("orbitbot-dist/old"), "").unwrap();
            let output = unpack(shell);
            let said = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{shell}: {said}");
            assert!(opt.join("orbitbot-dist/share/new").exists(), "{shell}");
            assert!(!opt.join("orbitbot-dist/old").exists(), "{shell}");
            assert_eq!(names(), ["orbitbot-dist", "orbitbot-upload.lock"]);
        }
        // The disk is full: the installation stays, the unfinished copy goes.
        let cat = tools.join("cat");
        std::fs::write(
            &cat,
            "#!/bin/sh\necho half\necho 'cat: write error: No space left on device' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&cat, std::fs::Permissions::from_mode(0o755)).unwrap();
        let output = unpack("/bin/sh");
        assert!(!output.status.success());
        assert!(opt.join("orbitbot-dist/share/new").exists());
        assert_eq!(names(), ["orbitbot-dist", "orbitbot-upload.lock"]);
        let error = upload_error(&String::from_utf8_lossy(&output.stderr));
        assert!(error.starts_with("Auf dem Server ist kein Speicherplatz mehr frei."));
        let english = include_str!("../ui/i18n.js").replace('\\', "");
        assert!(english.contains(&format!("[/^{error}$/")), "{error}");
        assert_eq!(
            upload_error("lost connection\n"),
            "Das Hochladen hat nicht geklappt (lost connection)."
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_dead_upload_does_not_block_the_next_one() {
        let dir = std::env::temp_dir().join(format!("orbit-dead-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (opt, tools) = (dir.join("opt"), dir.join("tools"));
        std::fs::create_dir_all(dir.join("bundle/share")).unwrap();
        std::fs::create_dir_all(&opt).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(dir.join("bundle/share/new"), "new").unwrap();
        // This `flock` really locks what the shell has open as 9, and waits for it without an end.
        for (name, body) in [
            (
                "flock",
                "#!/usr/bin/perl\nopen(my $lock, '>&=', 9) or exit 2;\nexit(flock($lock, 2) ? 0 : 1);\n",
            ),
            ("sha256sum", "#!/bin/sh\nexec /usr/bin/shasum -a 256 -c -\n"),
        ] {
            let tool = tools.join(name);
            std::fs::write(&tool, body).unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let bundle = dir.join("bundle.tgz");
        let packed = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&bundle)
            .arg("-C")
            .arg(&dir)
            .arg("bundle")
            .status()
            .unwrap();
        assert!(packed.success());
        let script = in_sh(&unpack_command(&checksum(&bundle).unwrap()));
        let unpack = || {
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", &script])
                .current_dir(&opt)
                .env("PATH", format!("{}:/usr/bin:/bin", tools.display()));
            command
        };
        let names = || {
            let mut names: Vec<_> = std::fs::read_dir(&opt)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        // What an upload left whose server went down: too old to be one that still runs.
        std::fs::write(opt.join("orbitbot-dist.tgz.part.1"), "half").unwrap();
        std::fs::create_dir(opt.join("orbitbot-dist.staging.1")).unwrap();
        let aged = Command::new("/usr/bin/touch")
            .args(["-t", "202001010000"])
            .arg(opt.join("orbitbot-dist.tgz.part.1"))
            .arg(opt.join("orbitbot-dist.staging.1"))
            .status()
            .unwrap();
        assert!(aged.success());
        // The Mac of the first upload is gone: nothing comes any more, and nothing ends either.
        let mut dead = unpack()
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !names()
            .iter()
            .any(|name| name.starts_with("orbitbot-dist.tgz.part") && !name.ends_with("part.1"))
        {
            assert!(std::time::Instant::now() < deadline, "no upload began");
            thread::sleep(Duration::from_millis(10));
        }
        let end = std::time::Instant::now() + Duration::from_secs(20);
        let next = output_unless(
            unpack().stdin(std::fs::File::open(&bundle).unwrap()),
            &|| std::time::Instant::now() >= end,
        )
        .expect("the next upload waits for the dead one");
        let said = String::from_utf8_lossy(&next.stderr);
        assert!(next.status.success(), "{said}");
        // Only now the server learns of the end. What the second one brought stays.
        drop(dead.stdin.take());
        assert!(!dead.wait().unwrap().success());
        assert!(opt.join("orbitbot-dist/share/new").exists());
        assert_eq!(names(), ["orbitbot-dist", "orbitbot-upload.lock"]);
        std::fs::remove_dir_all(dir).unwrap();
        // An older app still holds the lock while it loads.
        let busy = upload_error(&format!("{UPLOAD_BUSY}\n"));
        assert!(busy.starts_with("Auf dem Server läuft schon eine Installation."));
        let english = include_str!("../ui/i18n.js").replace('\\', "");
        assert!(english.contains(&format!("[/^{busy}$/")), "{busy}");
    }

    #[test]
    fn the_apps_key_gets_a_line_of_its_own() {
        let home = std::env::temp_dir().join(format!("orbit-keys-{}", std::process::id()));
        let file = home.join(".ssh/authorized_keys");
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        let app = "ssh-ed25519 AAAA orbitbot-mac";
        for (before, after) in [
            ("", format!("{app}\n")),
            ("ssh-rsa BBBB\n", format!("ssh-rsa BBBB\n{app}\n")),
            ("ssh-rsa BBBB", format!("ssh-rsa BBBB\n{app}\n")),
            (app, app.into()),
        ] {
            // The second time in a shell there is nothing to add.
            for (index, shell) in login_shells().into_iter().flat_map(|s| [s, s]).enumerate() {
                if index % 2 == 0 {
                    std::fs::write(&file, before).unwrap();
                }
                let status = Command::new(shell)
                    .args(["-c", &add_key_command(app)])
                    .env("HOME", &home)
                    .status()
                    .unwrap();
                assert!(status.success(), "{shell}");
                let now = std::fs::read_to_string(&file).unwrap();
                assert_eq!(now, after, "{shell}, {before:?}");
            }
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn no_call_uses_a_shared_connection() {
        for app_key in [false, true] {
            let options = ssh_options(None, app_key).unwrap();
            for option in ["ControlMaster=no", "ControlPath=none"] {
                assert!(options.iter().any(|o| o == option), "{option}, {app_key}");
            }
        }
    }

    #[test]
    fn a_new_server_gets_the_time_zone_of_this_mac() {
        let command = install_command(true, Some("America/Argentina/Buenos_Aires"));
        assert!(command.ends_with(
            "install-server.sh orbitbot --start --harden --tz America/Argentina/Buenos_Aires 2>&1'"
        ));
        assert!(install_command(false, Some("Etc/GMT+5")).contains("--start --tz Etc/GMT+5 "));
        for bad in ["", "/etc", "../x", "A;id", "A $(id)", "A\nB", "A//B"] {
            assert!(
                install_command(false, Some(bad)).ends_with("--start 2>&1'"),
                "{bad}"
            );
        }
        assert!(install_command(false, None).ends_with("--start 2>&1'"));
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
        let not_root = server_supported(&["x86_64", "ubuntu 24.04", "1000"]).unwrap_err();
        assert_eq!(not_root, NOT_ROOT);
        // An update names the way without root as well, in both languages; other errors stay.
        let update = update_error(not_root);
        assert!(update.ends_with("aktualisiere ihn direkt auf dem Server."));
        let english = include_str!("../ui/i18n.js").replace('\\', "");
        assert!(english.contains(&format!("[/^{update}$/")), "{update}");
        assert_eq!(update_error(CANCELLED.into()), CANCELLED);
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
    fn a_server_that_refuses_root_is_recognised_on_stdout() {
        let said = b"Please login as the user \"ubuntu\" rather than the user \"root\".\n\n";
        assert!(root_closed(&ssh_failure(said, b"")));
        // The first contact also warns on stderr.
        assert!(root_closed(&ssh_failure(
            said,
            b"Warning: Permanently added"
        )));
        assert_eq!(
            ssh_failure(b"half a line", b" Connection refused\n"),
            "Connection refused"
        );
    }

    #[test]
    fn every_way_out_has_its_english_text() {
        let english = include_str!("../ui/i18n.js").replace('\\', "");
        let timed_out = friendly("Operation timed out");
        for text in [
            NOT_ROOT,
            ROOT_CLOSED,
            ROOT_CLOSED_OWN,
            KEYS_ONLY,
            &timed_out,
        ] {
            assert!(english.contains(&format!("[/^{text}$/")), "{text}");
        }
        // The setup window puts a text with this word under the password field.
        assert!(KEYS_ONLY.contains("Passwort"));
        assert!(!ROOT_CLOSED.contains("Passwort") && !NOT_ROOT.contains("Passwort"));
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
