//! Private Lima runtime and VM. Every limactl invocation uses the app's LIMA_HOME.
use crate::{connection::app_dir, host, provision};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Lima is built for macOS 26. An older one may still start it, so only a failure names the version.
/// A download that broke off is no matter of the version.
fn explain(error: String, macos: &str) -> String {
    match macos.split('.').next().and_then(|v| v.parse::<u32>().ok()) {
        Some(major) if major < 26 && !error.contains("konnte nicht heruntergeladen werden") => {
            eprintln!("lima: {error}");
            format!(
                "Der eigene Computer für deine Orbis startet auf macOS {major} nicht. Er ist für macOS 26 oder neuer gebaut. Aktualisiere deinen Mac oder nimm „Direkt auf diesem Mac“."
            )
        }
        _ => error,
    }
}

/// `explain` with the version of this Mac.
fn on_this_macos(error: String) -> String {
    let version = output(Command::new("/usr/bin/sw_vers").arg("-productVersion"));
    explain(error, &version.unwrap_or_default())
}

fn runtime(dir: &Path, report: &dyn Fn(Value)) -> Result<(), String> {
    runtime_from(dir, &|archive| fetch(archive, report))
}

/// What one attempt to load Lima writes, with its process in the name: a second app may load it at the same time.
const ARCHIVE_PART: &str = "lima.tar.gz.";
const STAGING_PART: &str = "lima-install.";

/// Where this attempt loads and unpacks.
fn own_places(dir: &Path) -> (PathBuf, PathBuf) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let own = format!(
        "{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    (
        dir.join(format!("{ARCHIVE_PART}{own}")),
        dir.join(format!("{STAGING_PART}{own}")),
    )
}

/// Removes what attempts left that broke off: those of a process that has ended, and the names of older apps.
fn tidy(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let owner = [ARCHIVE_PART, STAGING_PART]
            .iter()
            .find_map(|start| name.strip_prefix(start))
            .and_then(|own| own.split('.').next()?.parse::<u32>().ok());
        let old = name == "lima.tar.gz.part" || name == "lima-install";
        if old || owner.is_some_and(|pid| host::birth(pid).is_none()) {
            discard(&entry.path());
        }
    }
}

fn discard(path: &Path) {
    let _ = fs::remove_dir_all(path).or_else(|_| fs::remove_file(path));
}

/// `fetch` loads the checked archive to the path it gets.
fn runtime_from(dir: &Path, fetch: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let home = dir.join(RUNTIME);
    let there = || home.join("bin/limactl").is_file();
    if there() {
        return Ok(());
    }
    tidy(dir);
    let (archive, staging) = own_places(dir);
    let unpacked = fetch(&archive).and_then(|()| {
        fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        output(
            Command::new("/usr/bin/tar")
                .arg("-xzf")
                .arg(&archive)
                .arg("-C")
                .arg(&staging),
        )
    });
    let result = unpacked.and_then(|_| {
        // Another app was faster, and its Lima may run already.
        if there() {
            return Ok(());
        }
        // What is left of a runtime that lost its program.
        match fs::remove_dir_all(&home) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
        fs::rename(&staging, &home).or_else(|e| if there() { Ok(()) } else { Err(e.to_string()) })
    });
    discard(&archive);
    discard(&staging);
    result
}

fn fetch(archive: &Path, report: &dyn Fn(Value)) -> Result<(), String> {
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
            // A network that swallows the load ends it, instead of a bar that never moves.
            "--connect-timeout",
            "20",
            "--speed-limit",
            "1",
            "--speed-time",
            "60",
            "-o",
        ])
        .arg(archive)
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
        let mb = fs::metadata(archive).map_or(0, |f| f.len() / 1_000_000);
        report(json!({"phase":"connect","text":format!("Lima wird geladen ({mb} MB).")}));
        std::thread::sleep(Duration::from_millis(500));
    }
    if provision::checksum(archive)? != SHA256 {
        return Err("Die Lima-Prüfsumme stimmt nicht.".into());
    }
    Ok(())
}

/// LIMA_HOME. Short on purpose: Lima's SSH socket path must stay under 104 bytes, which
/// `~/Library/Application Support/...` breaks for account names of 22+ characters.
#[cfg(not(test))]
pub fn vm_home() -> Result<std::path::PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not available")?;
    Ok(std::path::PathBuf::from(home).join(".orbitbot-lima"))
}

/// No test ever reaches a VM of the person running the tests.
#[cfg(test)]
pub fn vm_home() -> Result<std::path::PathBuf, String> {
    Ok(std::env::temp_dir().join(format!("orbitbot-lima-{}", std::process::id())))
}

fn ctl(dir: &Path) -> Result<Command, String> {
    ctl_in(dir, vm_home()?)
}

fn ctl_in(dir: &Path, vm: PathBuf) -> Result<Command, String> {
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

/// Puts `limactl` into the app folder where it is not there.
type Fetch<'a> = &'a dyn Fn(&Path) -> Result<(), String>;

pub fn remove(dir: &Path) -> Result<(), String> {
    remove_in(dir, vm_home()?, &|dir| runtime(dir, &|_| {}))
}

fn remove_in(dir: &Path, vm: PathBuf, fetch: Fetch) -> Result<(), String> {
    if vm.join(VM).exists() {
        fetch(dir)?;
        output(ctl_in(dir, vm.clone())?.args(["delete", "--force", VM]))?;
    }
    match fs::remove_dir_all(vm) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Cancelling kills only the waiting `limactl` client. Lima's host agent runs detached and
/// keeps booting the VM, so a later start finds it running instead of half started.
pub fn start(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    let dir = app_dir()?;
    runtime(&dir, &|_| {})?;
    wait_for_stop(&dir, cancelled);
    let output = provision::output_unless(
        ctl(&dir)?.args(["start", VM]).stdin(Stdio::null()),
        cancelled,
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(())
}

/// Shuts the VM down, where there is one, so Orbis in it work only while OrbitBot is open. Without
/// `--force`: Ubuntu ends its programs as for any shutdown. `limactl` runs on its own, so the end
/// of the app neither waits for it nor cuts it off.
pub fn stop() {
    let Ok(vm) = vm_home() else { return };
    // Before `app_dir`, which would make the folder again right after "Remove OrbitBot".
    if vm.join(VM).exists()
        && let Ok(dir) = app_dir()
    {
        stop_in(&dir, vm);
    }
}

/// `limactl stop` refuses a VM that is still starting, and its host agent would then finish the start without the app.
/// So it is asked again as long as that agent ($0 is its `ha.pid`) is there, but well within `STOP_WAIT`: a later start
/// must not meet it.
const STOP: &str = "end=$(($(date +%s) + 20)); \
    until \"$@\"; do [ -e \"$0\" ] && [ \"$(date +%s)\" -lt \"$end\" ] || exit 1; sleep 1; done";

fn stop_in(dir: &Path, vm: PathBuf) {
    let agent = vm.join(VM).join("ha.pid");
    let Ok(mut limactl) = ctl_in(dir, vm) else {
        return;
    };
    limactl.args(["stop", VM]);
    let child = Command::new("/bin/sh")
        .args(["-c", STOP])
        .arg(agent)
        .arg(limactl.get_program())
        .args(limactl.get_args())
        .envs(
            limactl
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    match child {
        Ok(mut child) => {
            // For a `start` that comes while the VM still shuts down, also of the next app.
            let _ = fs::write(dir.join(STOPPING), child.id().to_string());
            drop(std::thread::spawn(move || child.wait()));
        }
        Err(error) => eprintln!("The VM could not be stopped: {error}"),
    }
}

/// Holds the process of the stop that may still run.
const STOPPING: &str = "vm-stop.pid";
/// A shutdown that is not over by now is stuck: `limactl` then says what is wrong.
const STOP_WAIT: Duration = Duration::from_secs(30);

/// `limactl start` calls a VM that still shuts down "running", and nothing connects to it: the
/// stop is waited for.
fn wait_for_stop(dir: &Path, cancelled: &dyn Fn() -> bool) {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    let file = dir.join(STOPPING);
    // An older note is of a process long gone, whose number another one may have now.
    let fresh = fs::metadata(&file)
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < STOP_WAIT));
    let pid = fs::read_to_string(&file)
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .filter(|pid| fresh && *pid > 1);
    if let Some(pid) = pid {
        let end = std::time::Instant::now() + STOP_WAIT;
        while unsafe { kill(pid, 0) } == 0 && std::time::Instant::now() < end && !cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    // A cancelled wait leaves the note: the stop still asks, and the next start must not meet it.
    if !cancelled() {
        let _ = fs::remove_file(file);
    }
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

/// Makes the VM where there is none, then starts it. `create` already loads the Ubuntu image and leaves `lima.yaml`
/// behind when that breaks off: the next call goes on with `start`, which loads the rest.
fn create_and_start(
    dir: &Path,
    vm: PathBuf,
    config: &Path,
    start: Start,
    watch: &dyn Fn() -> bool,
) -> Result<(), String> {
    if !vm.join(VM).join("lima.yaml").is_file() {
        let output = provision::output_unless(
            ctl_in(dir, vm)?
                .args(["create", "--name", VM])
                .arg(config)
                .stdin(Stdio::null()),
            watch,
        )?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
    }
    start(watch)
}

/// The first time loads the Ubuntu image (about 600 MB), see `create_and_start`. A connection that breaks off must
/// not end the setup: Lima goes on where it stopped, so a load that fails gets three more tries.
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
    let vm = vm_home()?;
    let exists = vm.join(VM).join("lima.yaml").is_file();
    // Before anything is downloaded.
    let size = if exists {
        None
    } else {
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
        Some(memory(arm, ram, free.saturating_mul(1024))?)
    };
    // Also for a VM that is already there: somebody may have deleted the app folder with `limactl`.
    runtime(&dir, report)?;
    let config = dir.join("orbitbot.yaml");
    if let Some(size) = size {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        fs::write(&config, machine_yaml(size, port)).map_err(|e| e.to_string())?;
    }
    first_start(
        &dir,
        report,
        &|watch| create_and_start(&dir, vm.clone(), &config, &start, watch),
        Duration::from_secs(5),
    )
    .map_err(on_this_macos)?;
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

    /// A Lima archive whose program says `who`.
    fn pack(archive: &Path, who: &str) -> Result<(), String> {
        let content = archive.with_extension("content");
        fs::create_dir_all(content.join("bin")).unwrap();
        fs::write(content.join("bin/limactl"), who).unwrap();
        let mut tar = Command::new("/usr/bin/tar");
        output(
            tar.arg("-czf")
                .arg(archive)
                .arg("-C")
                .arg(&content)
                .arg("bin"),
        )
        .unwrap();
        fs::remove_dir_all(content).unwrap();
        Ok(())
    }

    #[test]
    fn two_apps_that_load_lima_at_once_do_not_disturb_each_other() {
        let dir = std::env::temp_dir().join(format!("orbit-lima-two-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let first = runtime_from(&dir, &|archive| {
            pack(archive, "first")?;
            // The second one starts now and is done before the first goes on.
            runtime_from(&dir, &|archive| pack(archive, "second"))
        });
        assert_eq!(first, Ok(()));
        // It may run already: the first one must not put its own in place.
        let program = dir.join(RUNTIME).join("bin/limactl");
        assert_eq!(fs::read_to_string(program).unwrap(), "second");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "something is left");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_off_load_of_lima_is_removed_and_a_running_one_stays() {
        let dir = std::env::temp_dir().join(format!("orbit-lima-tidy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut ended = Command::new("/usr/bin/true").spawn().unwrap();
        ended.wait().unwrap();
        let gone = [
            "lima.tar.gz.part".to_string(),
            format!("lima.tar.gz.{}.0", ended.id()),
        ];
        let stays = format!("lima.tar.gz.{}.x", std::process::id());
        fs::create_dir_all(dir.join(format!("lima-install.{}.0", ended.id()))).unwrap();
        fs::create_dir_all(dir.join("lima-install/bin")).unwrap();
        fs::create_dir_all(dir.join("instance")).unwrap();
        for name in gone.iter().chain([&stays]) {
            fs::write(dir.join(name), "").unwrap();
        }
        let failed = runtime_from(&dir, &|archive| {
            fs::write(archive, "half").unwrap();
            Err("offline".into())
        });
        assert_eq!(failed, Err("offline".into()));
        let mut left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["instance".to_string(), stays]);
        fs::remove_dir_all(&dir).unwrap();
    }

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
    fn an_old_macos_is_named_when_the_vm_does_not_start() {
        let old = explain("dyld: missing symbol".into(), "15.7.1");
        assert!(old.contains("startet auf macOS 15 nicht"), "{old}");
        // The setup window would turn these words into "not responding".
        assert!(!old.contains("Server") && !old.contains("SSH"));
        assert_eq!(explain("no vz".into(), "26.0"), "no vz");
        assert_eq!(explain("no vz".into(), ""), "no vz");
        let download = "Ubuntu konnte nicht heruntergeladen werden.";
        assert_eq!(explain(download.into(), "14.2"), download);
    }

    /// A VM of its own in a temporary folder and a `limactl` that only writes down what it is asked.
    fn lost_app_folder(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("orbit-lima-{name}-{}", std::process::id()));
        let vm = root.join("vm");
        fs::create_dir_all(vm.join(VM)).unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        (root.join("app"), vm)
    }

    fn fake_limactl(dir: &Path) -> Result<(), String> {
        fake_limactl_that(dir, "");
        Ok(())
    }

    /// It also does what the shell lines in `then` say.
    fn fake_limactl_that(dir: &Path, then: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join(RUNTIME).join("bin");
        fs::create_dir_all(&bin).unwrap();
        let program = bin.join("limactl");
        let script = format!("#!/bin/sh\necho \"$*\" >> \"$HOME/asked\"\n{then}\n");
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_new_vm_shows_the_load_of_ubuntu_and_goes_on_after_a_break() {
        let (dir, vm) = lost_app_folder("create");
        fs::remove_dir_all(&vm).unwrap();
        fake_limactl_that(
            &dir,
            r#"case "$*" in *create*) ;; *) exit 0 ;; esac
mkdir -p "$LIMA_HOME/orbitbot" "$HOME/Library/Caches/lima/download/by-url-sha256/ab"
echo "vmType: vz" > "$LIMA_HOME/orbitbot/lima.yaml"
head -c 2500000 /dev/zero > "$HOME/Library/Caches/lima/download/by-url-sha256/ab/data.part"
sleep 1
echo 'level=fatal msg="failed to download \"https://x/ubuntu-server.img\""' >&2
exit 1"#,
        );
        let config = dir.join("orbitbot.yaml");
        let texts = std::cell::RefCell::new(Vec::new());
        let report = |value: Value| texts.borrow_mut().push(value["text"].to_string());
        let loading = "\"Ubuntu wird geladen (2 MB).\"".to_owned();
        let set_up = || {
            first_start(
                &dir,
                &report,
                &|watch| {
                    let start: Start = &|_| {
                        // Already said while `create` loaded.
                        assert!(texts.borrow().contains(&loading));
                        output(ctl_in(&dir, vm.clone())?.args(["start", VM])).map(|_| ())
                    };
                    create_and_start(&dir, vm.clone(), &config, start, watch)
                },
                Duration::ZERO,
            )
        };
        assert_eq!(set_up(), Ok(()));
        let asked = || fs::read_to_string(dir.join("asked")).unwrap();
        let create = format!("--tty=false create --name orbitbot {}\n", config.display());
        assert_eq!(asked(), format!("{create}--tty=false start orbitbot\n"));
        // Anything else is no download and ends the setup at once, with its own words.
        fs::remove_dir_all(&vm).unwrap();
        fs::remove_file(dir.join("asked")).unwrap();
        fake_limactl_that(&dir, "echo 'no vz' >&2\nexit 1");
        assert_eq!(set_up(), Err("no vz".into()));
        assert_eq!(asked(), create);
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn removing_fetches_the_program_that_went_with_the_app_folder() {
        let (dir, vm) = lost_app_folder("remove");
        assert_eq!(remove_in(&dir, vm.clone(), &fake_limactl), Ok(()));
        assert_eq!(
            fs::read_to_string(dir.join("asked")).unwrap(),
            "--tty=false delete --force orbitbot\n"
        );
        assert!(!vm.exists());
        // No VM, nothing to load.
        let never = |_: &Path| -> Result<(), String> { panic!("loaded for nothing") };
        assert_eq!(remove_in(&dir, vm, &never), Ok(()));
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn stopping_asks_lima_to_shut_down_and_does_not_wait() {
        let (dir, vm) = lost_app_folder("stop");
        fake_limactl(&dir).unwrap();
        stop_in(&dir, vm);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while fs::read_to_string(dir.join("asked")).unwrap_or_default()
            != "--tty=false stop orbitbot\n"
        {
            assert!(
                std::time::Instant::now() < deadline,
                "limactl was not asked"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_vm_that_still_starts_is_asked_to_stop_until_it_does() {
        let asked = |dir: &Path| {
            // Until the stop has ended, whose process the note holds.
            wait_for_stop(dir, &|| false);
            fs::read_to_string(dir.join("asked")).unwrap()
        };
        let line = "--tty=false stop orbitbot\n";
        let (dir, vm) = lost_app_folder("stop-early");
        fs::write(vm.join(VM).join("ha.pid"), "1").unwrap();
        fake_limactl_that(&dir, "[ \"$(grep -c stop \"$HOME/asked\")\" -ge 3 ]");
        stop_in(&dir, vm);
        assert_eq!(asked(&dir), line.repeat(3));
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        // Without a host agent the VM is off: once is enough.
        let (dir, vm) = lost_app_folder("stop-off");
        fake_limactl_that(&dir, "exit 1");
        stop_in(&dir, vm);
        assert_eq!(asked(&dir), line);
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_start_waits_for_the_stop_that_still_runs() {
        let (dir, _) = lost_app_folder("stopping");
        fs::create_dir_all(&dir).unwrap();
        let mut stop = std::process::Command::new("/bin/sleep")
            .arg("0.5")
            .spawn()
            .unwrap();
        fs::write(dir.join(STOPPING), stop.id().to_string()).unwrap();
        let waiting = std::thread::spawn(move || stop.wait());
        // "Cancel" meanwhile: the next start still knows of the stop.
        wait_for_stop(&dir, &|| true);
        assert!(dir.join(STOPPING).exists());
        let started = std::time::Instant::now();
        wait_for_stop(&dir, &|| false);
        assert!(started.elapsed() >= Duration::from_millis(400));
        assert!(!dir.join(STOPPING).exists());
        waiting.join().unwrap().unwrap();
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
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
