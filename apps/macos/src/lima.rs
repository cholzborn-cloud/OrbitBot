//! Private Lima runtime and VM. Every limactl invocation uses the app's LIMA_HOME.
use crate::{connection::app_dir, provision};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const ARCHIVE: &str =
    "https://github.com/lima-vm/lima/releases/download/v2.3.1/lima-2.3.1-Darwin-arm64.tar.gz";
const SHA256: &str = "79d2b6c357cfd1c4a93ead440d7f545c5b5e159d1c2090c4a2b418cfa4198bc1";
const VM: &str = "orbitbot";
const RUNTIME: &str = "lima-2.3.1";
const GIB: u64 = 1 << 30;

fn output(command: &mut Command) -> Result<String, String> {
    let output = command.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn memory(arm: bool, bytes: u64, free: u64) -> Result<u64, String> {
    if !arm {
        return Err("Für den lokalen Server brauchst du einen Mac mit Apple-Chip.".into());
    }
    if bytes < 8 * GIB {
        return Err("Für den lokalen Server brauchst du 8 GB Arbeitsspeicher.".into());
    }
    if free < 30_000_000_000 {
        return Err("Für den lokalen Server brauchst du 30 GB freien Speicher.".into());
    }
    Ok(if bytes > 16 * GIB {
        8
    } else if bytes >= 16 * GIB {
        6
    } else {
        4
    })
}

fn runtime(dir: &Path, report: &dyn Fn(Value)) -> Result<(), String> {
    if dir.join(RUNTIME).join("bin/limactl").is_file() {
        return Ok(());
    }
    let archive = dir.join("lima.tar.gz.part");
    let mut download = Command::new("/usr/bin/curl")
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--retry",
            "4",
            "--retry-all-errors",
            "-o",
        ])
        .arg(&archive)
        .arg(ARCHIVE)
        .spawn()
        .map_err(|e| e.to_string())?;
    loop {
        if let Some(status) = download.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err("Lima konnte nicht heruntergeladen werden.".into());
            }
            break;
        }
        let mb = fs::metadata(&archive).map_or(0, |f| f.len() / 1_000_000);
        report(json!({"phase":"connect","text":format!("Lima wird geladen ({mb} MB).")}));
        std::thread::sleep(Duration::from_millis(500));
    }
    if provision::checksum(&archive)? != SHA256 {
        return Err("Die Lima-Prüfsumme stimmt nicht.".into());
    }
    let staging = dir.join("lima-install");
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    output(
        Command::new("/usr/bin/tar")
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(&staging),
    )?;
    fs::rename(staging, dir.join(RUNTIME)).map_err(|e| e.to_string())?;
    fs::remove_file(archive).map_err(|e| e.to_string())
}

/// LIMA_HOME. Short on purpose: Lima's SSH socket path must stay under 104 bytes, which
/// `~/Library/Application Support/...` breaks for account names of 22+ characters.
pub fn vm_home() -> Result<std::path::PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not available")?;
    Ok(std::path::PathBuf::from(home).join(".orbitbot-lima"))
}

fn ctl(dir: &Path) -> Result<Command, String> {
    let vm = vm_home()?;
    for path in [vm.clone(), vm.join(VM), dir.join(RUNTIME)] {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_symlink() => {
                return Err("Der lokale Serverordner darf keine Verknüpfung sein.".into());
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    let mut command = Command::new(dir.join(RUNTIME).join("bin/limactl"));
    command
        .env("LIMA_HOME", &vm)
        .env("HOME", dir) // Lima uses os.UserCacheDir for Ubuntu downloads.
        .arg("--tty=false");
    Ok(command)
}

/// `containerd` off: OrbitBot brings Docker; Lima's own default loads about 280 MB more for nothing.
fn machine_yaml(memory: u64, port: u16) -> String {
    format!(
        "vmType: vz\narch: aarch64\ncpus: 4\nmemory: {memory}GiB\nmounts: []\nssh:\n  localPort: {port}\n  loadDotSSHPubKeys: false\ncontainerd:\n  system: false\n  user: false\nimages:\n- location: https://cloud-images.ubuntu.com/releases/noble/release-20261017/ubuntu-24.04-server-cloudimg-arm64.img\n  arch: aarch64\n  digest: sha256:50e24e1fb79e89116e939d90aa7738f7af48c442fa1bc2510131e0b39c50348e\n"
    )
}

pub fn remove(dir: &Path) -> Result<(), String> {
    let vm = vm_home()?;
    if vm.join(VM).exists() {
        output(ctl(dir)?.args(["delete", "--force", VM]))?;
    }
    match fs::remove_dir_all(vm) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Cancelling kills only the waiting `limactl` client. Lima's host agent runs detached and
/// keeps booting the VM, so a later start finds it running instead of half started.
pub fn start(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    let output = provision::output_unless(
        ctl(&app_dir()?)?.args(["start", VM]).stdin(Stdio::null()),
        cancelled,
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(())
}

/// Megabytes of the Ubuntu image Lima has loaded so far; `None` while nothing is loading.
fn image_loaded(dir: &Path) -> Option<u64> {
    fs::read_dir(dir.join("Library/Caches/lima/download/by-url-sha256"))
        .ok()?
        .flatten()
        .find_map(|entry| fs::metadata(entry.path().join("data.part")).ok())
        .map(|part| part.len() / 1_000_000)
}

type Start<'a> = &'a dyn Fn(&dyn Fn() -> bool) -> Result<(), String>;

/// The first start loads the Ubuntu image (about 600 MB). A connection that breaks off must not
/// end the setup: Lima goes on where it stopped, so a load that fails gets three more tries.
fn first_start(
    dir: &Path,
    report: &dyn Fn(Value),
    start: Start,
    pause: Duration,
) -> Result<(), String> {
    let say = |text: String| report(json!({"phase":"connect","text":text}));
    let shown = std::cell::Cell::new(None);
    say("Ubuntu wird gestartet.".into());
    // `start` asks this several times a second.
    let watch = || {
        let loaded = image_loaded(dir);
        if loaded != shown.replace(loaded) {
            say(match loaded {
                Some(mb) => format!("Ubuntu wird geladen ({mb} MB)."),
                None => "Ubuntu wird gestartet.".into(),
            });
        }
        false
    };
    for attempt in 0.. {
        match start(&watch) {
            Err(error) if error.contains("failed to download") => {
                if attempt == 3 {
                    return Err("Ubuntu konnte nicht heruntergeladen werden.".into());
                }
                std::thread::sleep(pause);
            }
            done => return done,
        }
    }
    unreachable!("the loop only ends with a result")
}

pub fn setup(report: &dyn Fn(Value)) -> Result<u16, String> {
    let dir = app_dir()?;
    if !vm_home()?.join(VM).join("lima.yaml").is_file() {
        let ram = output(Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]))?
            .parse()
            .map_err(|_| "RAM unbekannt")?;
        let arm = output(Command::new("/usr/sbin/sysctl").args(["-n", "hw.optional.arm64"]))
            .as_deref()
            == Ok("1");
        let disk = output(Command::new("/bin/df").arg("-Pk").arg(&dir))?;
        let free: u64 = disk
            .lines()
            .nth(1)
            .and_then(|l| l.split_whitespace().nth(3))
            .and_then(|n| n.parse().ok())
            .ok_or("Freier Speicher unbekannt")?;
        let size = memory(arm, ram, free.saturating_mul(1024))?;
        runtime(&dir, report)?;
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        let config = dir.join("orbitbot.yaml");
        fs::write(&config, machine_yaml(size, port)).map_err(|e| e.to_string())?;
        output(ctl(&dir)?.args(["create", "--name", VM]).arg(config))?;
    }
    first_start(&dir, report, &start, Duration::from_secs(5))?;
    let instance: Value = serde_json::from_str(&output(ctl(&dir)?.args(["list", "--json", VM]))?)
        .map_err(|e| e.to_string())?;
    let port = instance["sshLocalPort"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|p| *p > 0)
        .ok_or("Lima meldet keinen SSH-Port.")?;
    // limactl shell authenticates with Lima's private instance key. Provision and
    // reconnect as root with the app key, just like a remote server.
    let key = provision::ensure_key()?;
    let mut child = ctl(&dir)?.args(["shell","--workdir=/",VM,"sudo","sh","-c",
        "set -eu; read -r key; umask 077; mkdir -p /root/.ssh; touch /root/.ssh/authorized_keys; grep -Fxq -- \"$key\" /root/.ssh/authorized_keys || echo \"$key\" >> /root/.ssh/authorized_keys"])
        .stdin(Stdio::piped()).spawn().map_err(|e|e.to_string())?;
    writeln!(child.stdin.take().ok_or("SSH-Eingabe fehlt")?, "{key}").map_err(|e| e.to_string())?;
    if !child.wait().map_err(|e| e.to_string())?.success() {
        return Err("Der VM-Schlüssel konnte nicht eingerichtet werden.".into());
    }
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_image_download_goes_on_and_says_what_failed() {
        let dir = std::env::temp_dir().join(format!("orbit-image-{}", std::process::id()));
        let part = dir.join("Library/Caches/lima/download/by-url-sha256/ab");
        fs::create_dir_all(&part).unwrap();
        fs::write(part.join("data.part"), vec![0; 2_500_000]).unwrap();
        let texts = std::cell::RefCell::new(Vec::new());
        let report = |value: Value| texts.borrow_mut().push(value["text"].to_string());
        let broken = "level=fatal msg=\"failed to download \\\"https://x/server.img\\\"\"";
        let tries = std::cell::Cell::new(0);
        let run = |good_from: u32, error: &'static str| {
            tries.set(0);
            first_start(
                &dir,
                &report,
                &|watch| {
                    tries.set(tries.get() + 1);
                    assert!(!watch());
                    (tries.get() >= good_from)
                        .then_some(())
                        .ok_or_else(|| error.to_owned())
                },
                Duration::ZERO,
            )
        };
        assert_eq!(run(3, broken), Ok(()));
        assert_eq!(tries.get(), 3);
        assert!(
            texts
                .borrow()
                .contains(&"\"Ubuntu wird geladen (2 MB).\"".to_owned())
        );
        assert_eq!(
            run(99, broken),
            Err("Ubuntu konnte nicht heruntergeladen werden.".into())
        );
        assert_eq!(tries.get(), 4);
        // Anything else is no download and fails at once, with its own words.
        assert_eq!(run(99, "no vz"), Err("no vz".into()));
        assert_eq!(tries.get(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preflight_sizes_and_private_home() {
        for (ram, vm) in [(8, 4), (16, 6), (24, 8)] {
            assert_eq!(memory(true, ram * GIB, 30_000_000_000), Ok(vm));
        }
        assert!(memory(false, 16 * GIB, 40 * GIB).is_err());
        assert!(memory(true, 7 * GIB, 40 * GIB).is_err());
        assert!(memory(true, 8 * GIB, 29_999_999_999).is_err());
        let dir = Path::new("/private/tmp/orbit-lima-test");
        assert!(
            ctl(dir)
                .unwrap()
                .get_envs()
                .any(|(name, val)| name == "LIMA_HOME"
                    && val == Some(vm_home().unwrap().as_os_str()))
        );
        let config = machine_yaml(6, 23456);
        for expected in [
            "cpus: 4",
            "memory: 6GiB",
            "localPort: 23456",
            "vmType: vz",
            "digest: sha256:",
        ] {
            assert!(config.contains(expected));
        }
    }
}
