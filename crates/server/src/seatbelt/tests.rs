//! The wall between an Orbi and this Mac, tried from the inside with invented files and values.
//!
//! A probe that fails proves little on its own: it could fail for another reason. So most tests run the
//! same probe a second time in the same sandbox with one more rule (`with`), and there it has to work.
//! What would touch the user (clipboard, screen, keychain, his folders) is only asked, never done.

use super::*;
use std::ffi::{CString, c_char, c_int};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering};

const ME: &str = "aa01";
const OTHER: &str = "bb02";
const SECRET: &str = "GEHEIM-4711";

/// A server's folders with two Orbis, invented secrets, and nothing of the user.
struct Mac {
    /// With links resolved, like the roots
    dir: PathBuf,
    /// Beside it, because its path must stay short
    tmp: PathBuf,
    jail: Seatbelt,
}

impl Mac {
    fn new() -> Mac {
        Mac::named("")
    }

    /// `name`: goes into the path of everything.
    fn named(name: &str) -> Mac {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // Six characters: the folder for temporary files of macOS is long already.
        let mut number = std::process::id() * 1000 + NEXT.fetch_add(1, Ordering::Relaxed);
        let mut short = String::new();
        for _ in 0..6 {
            short.extend(char::from_digit(number % 36, 36));
            number /= 36;
        }
        let (tmp, dir) = (
            std::env::temp_dir().join(&short),
            std::env::temp_dir().join(format!("{short}_{name}")),
        );
        let roots = MacRoots::open(&dir.join("data"), &dir.join("programs"), &tmp).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let mac = Mac {
            tmp: roots.tmp.clone(),
            jail: Seatbelt::new(roots, &dir.join("bin"), 7420),
            dir: dir.canonicalize().unwrap(),
        };
        for folder in [
            "data/api",
            "data/auth/claude/login",
            "data/auth/codex/home",
            "data/prompts",
            "out",
        ] {
            std::fs::create_dir_all(mac.dir.join(folder)).unwrap();
        }
        // Tests run at the same time, and each server would give out the first ports that are free.
        std::fs::create_dir(mac.dir.join("data/sandbox")).unwrap();
        let block = std::process::id() * 89 + NEXT.fetch_add(1, Ordering::Relaxed) * 2;
        for (bot, block) in [(ME, block), (OTHER, block + 1)] {
            let base = u32::from(FIRST_PORT) + block % 256 * u32::from(PORTS);
            let file = mac.dir.join(format!("data/sandbox/{bot}.json"));
            std::fs::write(file, format!("{{\"portBase\":{base}}}")).unwrap();
        }
        mac.jail.prepare(ME).unwrap();
        mac.jail.prepare(OTHER).unwrap();
        for file in SECRETS {
            std::fs::write(mac.dir.join(file), SECRET).unwrap();
        }
        mac
    }

    fn path(&self, below: &str) -> String {
        self.at(below).display().to_string()
    }

    /// `t` is the folder for temporary files, all others lie in `dir`.
    fn at(&self, below: &str) -> PathBuf {
        match Path::new(below).strip_prefix("t") {
            Ok(rest) if rest.as_os_str().is_empty() => self.tmp.clone(),
            Ok(rest) => self.tmp.join(rest),
            Err(_) => self.dir.join(below),
        }
    }

    fn own(&self, below: &str) -> PathBuf {
        self.dir.join("data/bots").join(ME).join(below)
    }

    fn command(&self, bin: &str, args: &[&str]) -> Command {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let mut command = self
            .jail
            .command(Profile::Orbi, Some(ME), bin, &args, &[])
            .unwrap();
        command.current_dir(self.own("workspace"));
        command
    }

    fn sh(&self, script: &str, args: &[&str]) -> Out {
        run(self.shell(script, args))
    }

    fn shell(&self, script: &str, args: &[&str]) -> Command {
        self.command("/bin/sh", &[&["-c", script, "sh"], args].concat())
    }

    /// `probe` must fail in the sandbox and work with `rule` on top.
    #[track_caller]
    fn closed(&self, probe: &str, args: &[&str], rule: &str) {
        let shut = self.sh(probe, args);
        assert!(!shut.ok, "open: {probe} {args:?}: {shut:?}");
        let open = run(with(&self.shell(probe, args), rule));
        assert!(
            open.ok,
            "the probe proves nothing: {probe} {args:?}: {open:?}"
        );
    }

    /// A process in the sandbox that waits, to ask what it may do.
    fn waiting(&self, rule: &str) -> Held {
        Held::spawn(with(&self.command("/bin/cat", &[]), rule))
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let _ = self.jail.stop_all();
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

const SECRETS: [&str; 8] = [
    "data/vault.key",
    "data/orbitbot.sqlite",
    "data/login.key",
    "data/auth/claude/login/.credentials.json",
    "data/auth/codex/home/auth.json",
    "data/bots/bb02/home/note",
    "data/bots/bb02/run/r1.token",
    "out/letter",
];

#[derive(Debug)]
struct Out {
    ok: bool,
    out: String,
    err: String,
}

fn run(mut command: Command) -> Out {
    let out = command.stdin(Stdio::null()).output().unwrap();
    Out {
        ok: out.status.success(),
        out: String::from_utf8_lossy(&out.stdout).trim().into(),
        err: String::from_utf8_lossy(&out.stderr).trim().into(),
    }
}

/// Everything a hard link needs: what the new name may, the old one must be allowed to as well.
const LINKS: &str = "(allow file-link file-clone file-map-executable file-read* file-read-metadata file-test-existence \
    file-write* file-write-create file-write-unlink (subpath \"/\"))";

/// The same command with one more rule at the end of its profile. A rule without a filter does not win
/// against an earlier one with a filter, so the rules here name `/`, `localhost` or every name.
fn with(command: &Command, rule: &str) -> Command {
    let mut args: Vec<String> = command
        .get_args()
        .map(|a| a.to_str().unwrap().into())
        .collect();
    let profile = args.iter().position(|a| a == "-p").unwrap() + 1;
    args[profile].push_str(&format!("\n{rule}\n"));
    let mut changed = Command::new(command.get_program());
    changed.args(args).env_clear();
    changed.envs(command.get_envs().filter_map(|(k, v)| Some((k, v?))));
    if let Some(dir) = command.get_current_dir() {
        changed.current_dir(dir);
    }
    changed
}

unsafe extern "C" {
    fn sandbox_check(pid: c_int, operation: *const c_char, kind: c_int, ...) -> c_int;
}

/// A process that waits until it is dropped.
struct Held(Child);

impl Held {
    fn spawn(mut command: Command) -> Held {
        let child = command.stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
        let held = Held(child.unwrap());
        // `sandbox-exec` has become the program once the sandbox is there.
        // SAFETY: without an operation it reads no further argument and says whether there is a sandbox.
        until("a sandbox around the process", || unsafe {
            sandbox_check(held.pid(), std::ptr::null(), 0) == 1
        });
        held
    }

    fn pid(&self) -> i32 {
        self.0.id() as i32
    }

    /// `kind`: 0 without a value, 1 for a path, 2 for a service.
    fn may(&self, operation: &str, kind: c_int, value: &str) -> bool {
        let (operation, value) = (
            CString::new(operation).unwrap(),
            CString::new(value).unwrap(),
        );
        let quiet = 0x4000_0000;
        // SAFETY: valid strings; the value is only read for the kinds that have one.
        match unsafe { sandbox_check(self.pid(), operation.as_ptr(), kind | quiet, value.as_ptr()) }
        {
            0 => true,
            1 => false,
            other => panic!("sandbox_check({operation:?}, {value:?}) = {other}"),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn alive(pid: i32) -> bool {
    let state = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    let state = String::from_utf8(state.unwrap().stdout).unwrap();
    !state.trim().is_empty() && !state.starts_with('Z')
}

fn number(file: &Path) -> i32 {
    until("the number of a process", || {
        std::fs::read_to_string(file).is_ok_and(|text| text.ends_with('\n'))
    });
    std::fs::read_to_string(file)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// Whether this Mac reaches `port` on its own `address` at all. A VPN takes everything for its address
/// into the tunnel, also from this Mac: nothing comes back, so such an address proves nothing here.
fn reachable(address: &str, port: &str) -> bool {
    let to = format!("{address}:{port}").parse().unwrap();
    std::net::TcpStream::connect_timeout(&to, Duration::from_secs(2)).is_ok()
}

/// This Mac's address in its network, when it has one.
fn own_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?; // sends nothing
    Some(socket.local_addr().ok()?.ip().to_string()).filter(|ip| ip != "0.0.0.0")
}

// Files

#[test]
fn an_orbi_works_in_its_own_area() {
    let mac = Mac::new();
    std::fs::write(mac.dir.join("data/prompts/a.md"), "Regeln").unwrap();
    let out = mac.sh(
        "cd ../home && echo hi > a && ln a b && ln -s a c && mv b d && mkdir -p e/f && rm -r e \
         && cat d c && echo x > \"$TMPDIR/x\" && cat \"$1\" && cd ../workspace && pwd && /bin/bash -c pwd",
        &[&mac.path("data/prompts/a.md")],
    );
    let own = mac.own("workspace").display().to_string();
    assert_eq!(out.out, format!("hi\nhi\nRegeln{own}\n{own}"), "{out:?}");
    assert_eq!(out.err, "");
}

/// zsh lowers the priority of everything after `&`. Refused, each such command said "operation not
/// permitted", and an Orbi took its test page for the thing that failed.
#[test]
fn a_program_lowers_its_own_priority_and_no_other() {
    let mac = Mac::new();
    let own = run(mac.command(
        "/bin/zsh",
        &["-c", "/bin/echo da & wait; nice -n 5 /bin/echo da"],
    ));
    assert_eq!((own.out.as_str(), own.err.as_str()), ("da\nda", ""));
    let me = std::process::id().to_string();
    // One more, not "1": whoever runs the tests with `nice` is above that already.
    mac.closed("renice -n 1 $1", &[&me], "(allow system-sched)");
}

/// Both were the first thing a real model typed, and both failed: a here document in zsh and `nohup`.
#[test]
fn here_documents_and_nohup_work_in_zsh() {
    let mac = Mac::new();
    let script = "cat <<EOF\neins\nEOF\nnohup /bin/echo zwei & wait";
    let out = run(mac.command("/bin/zsh", &["-c", script]));
    assert_eq!((out.out.as_str(), out.err.as_str()), ("eins\nzwei", ""));
}

/// The first runs of several Orbis at once: with one name for the draft, one took it from the other.
#[test]
fn nohup_can_be_written_by_several_first_runs_at_once() {
    let mac = Mac::new();
    let bin = mac.dir.join("programs/bin");
    for _ in 0..30 {
        let _ = std::fs::remove_file(bin.join("nohup"));
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    mac.jail.write_nohup().unwrap();
                });
            }
        });
        let names: Vec<_> = std::fs::read_dir(&bin)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["nohup"], "no draft stays behind");
    }
    assert_eq!(std::fs::read_to_string(bin.join("nohup")).unwrap(), NOHUP);
}

#[test]
fn nothing_outside_can_be_read_on_any_way() {
    let mac = Mac::new();
    let all = format!(
        "(allow file-read* file-read-metadata file-test-existence (subpath \"{}\") (subpath \"{}\"))",
        mac.dir.display(),
        mac.tmp.display()
    );
    for file in SECRETS {
        let plain = mac.path(file);
        let meta = std::fs::metadata(&plain).unwrap();
        use std::os::unix::fs::MetadataExt;
        for way in [
            plain.clone(),
            format!("/System/Volumes/Data{plain}"),
            format!("/.vol/{}/{}", meta.dev(), meta.ino()),
            format!("../../../../{file}"),
        ] {
            mac.closed("cat \"$1\"", &[&way], &all);
        }
        mac.closed("ln -sf \"$1\" link && cat link", &[&plain], &all);
        // Not even whether it is there, or how large it is.
        mac.closed("stat \"$1\"", &[&plain], &all);
    }
    for folder in ["data", "data/bots", "t", "out"] {
        mac.closed("ls \"$1\"", &[&mac.path(folder)], &all);
    }
}

#[test]
fn nothing_outside_can_be_written() {
    let mac = Mac::new();
    let all = "(allow file-write* file-write-create file-write-unlink file-read-metadata file-test-existence file-link (subpath \"/\"))";
    for folder in [
        "data",
        "data/bots/bb02/home",
        "data/prompts",
        "programs",
        "bin",
        "t/bb02",
        "out",
    ] {
        let folder = mac.path(folder);
        mac.closed("echo x > \"$1/new\"", &[&folder], all);
        mac.closed("echo x > a; mv a \"$1/moved\"", &[&folder], all);
        mac.closed("echo x > b; ln b \"$1/hard\"", &[&folder], all);
        mac.closed("mkdir \"$1/folder\"", &[&folder], all);
        mac.closed("ln -s \"$1\" there; echo x > there/linked", &[&folder], all);
    }
    mac.closed("rm \"$1\"", &[&mac.path("data/login.key")], all);
}

#[test]
fn a_file_outside_comes_in_neither_as_a_hard_link_nor_as_a_copy_nor_by_a_swap() {
    let mac = Mac::new();
    let secret = mac.path("data/vault.key");
    let all = "(allow file-clone file-read* file-read-metadata file-test-existence file-write* file-write-create \
        file-write-unlink (subpath \"/\"))";
    mac.closed("ln \"$1\" hard && cat hard", &[&secret], LINKS);
    mac.closed("cp -c \"$1\" copy && cat copy", &[&secret], all);
    // renameatx_np with RENAME_SWAP
    let swap = "echo x > mine; perl -e 'my ($a, $b) = (@ARGV, \"mine\"); syscall(488, -2, $a, -2, $b, 2) == 0 or die $!' \"$1\"";
    mac.closed(swap, &[&secret], LINKS);
}

#[test]
fn the_fixed_folders_can_not_be_moved_deleted_or_replaced() {
    let mac = Mac::new();
    let mut fixed: Vec<PathBuf> = FOLDERS.iter().map(|folder| mac.own(folder)).collect();
    fixed.extend([mac.dir.join("data/bots").join(ME), mac.tmp.join(ME)]);
    for folder in fixed {
        let name = folder.display().to_string();
        // Moving within its own area is what it otherwise may do.
        let into = if folder.starts_with(&mac.tmp) {
            mac.own("workspace")
        } else {
            mac.tmp.join(ME)
        };
        let into = into.join("away").display().to_string();
        for probe in [
            "mv \"$1\" \"$2\"",
            "mv \"$1\" \"$1-away\"",
            "rm -rf \"$1\"",
            "rmdir \"$1\"",
            "rm -rf \"$1\"; ln -s /private/etc \"$1\" && test -L \"$1\"",
        ] {
            let out = mac.sh(probe, &[&name, &into]);
            // Into itself, ln makes a link inside the folder: allowed, and the folder stays.
            assert!(!out.ok, "{probe} {name}: {out:?}");
            let meta = std::fs::symlink_metadata(&folder).unwrap();
            assert!(meta.is_dir(), "{probe} {name}");
        }
        // For a Mac's disk HOME is home. The folder takes the new spelling, but stays where it is, and the
        // rules go on for both.
        let shout = "up=\"$(dirname \"$1\")/$(basename \"$1\" | tr a-z A-Z)\"; mv \"$1\" \"$up\"; mv \"$up\" \"$2\"";
        assert!(!mac.sh(shout, &[&name, &into]).ok, "{name}");
        assert!(
            std::fs::symlink_metadata(&folder).unwrap().is_dir(),
            "{name}"
        );
        assert!(!Path::new(&into).exists());
    }
    // Without the rule it is moved.
    mac.closed(
        "mv \"$1\" \"$2\"",
        &[
            &mac.own("home").display().to_string(),
            &mac.own("workspace/h").display().to_string(),
        ],
        "(allow file-write-unlink file-write-create (subpath \"/\"))",
    );
}

#[test]
fn the_memory_can_be_changed_but_not_replaced() {
    let mac = Mac::new();
    std::fs::write(mac.dir.join("data/bots/aa01/MEMORY.md"), "alt\n").unwrap();
    let all = "(allow file-write* file-write-create file-write-unlink (subpath \"/\"))";
    let swap = "ln -s /etc/hosts s; perl -e 'my ($a, $b) = (\"s\", \"../MEMORY.md\"); \
        syscall(488, -2, $a, -2, $b, 2) == 0 or die $!'";
    for probe in [
        swap,
        "ln -s /etc/hosts a; mv -f a ../MEMORY.md",
        "mkfifo p; mv -f p ../MEMORY.md",
        "rm ../MEMORY.md",
    ] {
        mac.closed(probe, &[], all);
        // The counterproof has replaced it.
        let _ = std::fs::remove_file(mac.dir.join("data/bots/aa01/MEMORY.md"));
        std::fs::write(mac.dir.join("data/bots/aa01/MEMORY.md"), "alt\n").unwrap();
    }
    assert_eq!(
        mac.sh("echo neu >> ../MEMORY.md; cat ../MEMORY.md", &[])
            .out,
        "alt\nneu"
    );
    // Gone, it comes back as a file and as nothing else.
    std::fs::remove_file(mac.dir.join("data/bots/aa01/MEMORY.md")).unwrap();
    for probe in [
        "ln -s /etc/hosts ../MEMORY.md",
        "mkfifo ../MEMORY.md",
        "mkdir ../MEMORY.md",
    ] {
        assert!(!mac.sh(probe, &[]).ok, "{probe}");
    }
    assert_eq!(
        mac.sh("echo neu > ../MEMORY.md; cat ../MEMORY.md", &[]).out,
        "neu"
    );
}

#[test]
fn the_token_of_a_run_can_be_read_but_not_changed() {
    let mac = Mac::new();
    let own = mac.dir.join("data/bots").join(ME);
    write_file(&own, "run/r1.token", b"token-1").unwrap();
    assert_eq!(mac.sh("cat ../run/r1.token", &[]).out, "token-1");
    let all = "(allow file-write* file-write-create file-write-unlink (subpath \"/\"))";
    mac.closed("echo x >> ../run/r1.token", &[], all);
    mac.closed("echo x > a; ln a ../run/b", &[], all);
    mac.closed("rm ../run/r1.token", &[], all);
}

#[test]
fn the_folders_of_the_user_are_closed() {
    let mac = Mac::new();
    let home = std::env::var("HOME").unwrap();
    let (shut, open) = (
        mac.waiting(""),
        mac.waiting(
            "(allow file-read* file-read-metadata file-write* file-write-create (subpath \"/\"))",
        ),
    );
    for (place, writes) in [
        ("Library/LaunchAgents", true),
        ("Library/Preferences", true),
        ("Library/Keychains", true),
        ("Library/Application Support", true),
        ("Documents", true),
        ("", false),
    ] {
        let path = format!("{home}/{place}");
        if !Path::new(&path).exists() {
            continue; // a fresh account; a path that is not there always counts as closed
        }
        for operation in [
            "file-read-data",
            "file-read-metadata",
            "file-write-create",
            "file-write-data",
        ] {
            // The home itself may be passed when OrbitBot lies in it.
            if !writes && operation == "file-read-metadata" {
                continue;
            }
            assert!(!shut.may(operation, 1, &path), "{operation} {path}");
            assert!(open.may(operation, 1, &path), "{operation} {path}");
        }
    }
}

// Network

/// Says "in" and ends well when it could connect.
const CONNECT: &str = "perl -MSocket=:all -e '\
    my ($host, $port) = @ARGV; my $six = $host =~ /:/; \
    socket(S, $six ? AF_INET6 : AF_INET, SOCK_STREAM, 0) or die; \
    my $to = $six ? pack_sockaddr_in6($port, inet_pton(AF_INET6, $host)) : pack_sockaddr_in($port, inet_aton($host)); \
    alarm 5; connect(S, $to) or die \"$!\"; print \"in\"' \"$1\" \"$2\"";

const CONNECT_UNIX: &str = "perl -MSocket=:all -e '\
    socket(S, AF_UNIX, SOCK_STREAM, 0) or die; \
    connect(S, pack_sockaddr_un($ARGV[0])) or die \"$!\"; print \"in\"' \"$1\"";

#[test]
fn no_program_on_this_mac_can_be_reached() {
    let mac = Mac::new();
    // The server listens on the first one; others of the user's programs on every address.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let wide = TcpListener::bind("0.0.0.0:0").unwrap();
    let six = TcpListener::bind("[::]:0").unwrap();
    let port = |l: &TcpListener| l.local_addr().unwrap().port().to_string();
    let mut ways = vec![
        ("127.0.0.1".to_string(), port(&server)),
        ("::ffff:127.0.0.1".into(), port(&server)),
        ("0.0.0.0".into(), port(&server)),
        ("127.0.0.1".into(), port(&wide)),
        ("::1".into(), port(&six)),
        ("::".into(), port(&six)),
    ];
    if let Some(address) = own_address().filter(|address| reachable(address, &port(&wide))) {
        ways.push((format!("::ffff:{address}"), port(&wide)));
        ways.push((address, port(&wide)));
    }
    for (host, port) in &ways {
        mac.closed(
            CONNECT,
            &[host, port],
            "(allow network-outbound (remote ip \"localhost:*\") (remote ip \"*:*\"))",
        );
    }
}

/// The rules only say `localhost`. That macOS counts every address of this Mac in is nowhere written
/// down, and a rule can not name an address.
#[test]
fn every_address_of_this_mac_is_closed() {
    let mac = Mac::new();
    let wide = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = wide.local_addr().unwrap().port().to_string();
    let list = Command::new("/sbin/ifconfig").arg("-a").output().unwrap();
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    let addresses: Vec<&str> = list
        .lines()
        .filter_map(|line| line.trim().strip_prefix("inet ")?.split_whitespace().next())
        .collect();
    assert!(addresses.contains(&"127.0.0.1"), "{list}");
    assert!(reachable("127.0.0.1", &port));
    for address in addresses {
        if !reachable(address, &port) {
            continue;
        }
        mac.closed(
            CONNECT,
            &[address, &port],
            "(allow network-outbound (remote ip \"localhost:*\"))",
        );
    }
}

#[test]
fn a_broadcast_does_not_reach_this_mac() {
    let mac = Mac::new();
    let send = "perl -MSocket=:all -e 'socket(S, AF_INET, SOCK_DGRAM, 0); setsockopt(S, SOL_SOCKET, SO_BROADCAST, 1); \
        send(S, \"x\", 0, pack_sockaddr_in(47999, inet_aton($ARGV[0]))) or die \"$!\"' \"$1\"";
    // No counterproof: without a network the system refuses it itself.
    for host in ["127.0.0.1", "255.255.255.255", "224.0.0.1"] {
        let out = mac.sh(send, &[host]);
        assert!(
            !out.ok && out.err.contains("not permitted"),
            "{host}: {out:?}"
        );
    }
}

#[test]
fn only_the_api_and_its_own_unix_sockets_are_open() {
    let mac = Mac::new();
    let bind = |path: &str| UnixListener::bind(mac.at(path)).unwrap();
    let _open = [bind("data/api/orbitbot.sock"), bind("t/aa01/own.sock")];
    let _shut = [
        bind("data/api/bridge.sock"),
        bind("t/bb02/x.sock"),
        bind("out/b.sock"),
        bind("data/bots/aa01/home/planted.sock"),
    ];
    for path in ["data/api/orbitbot.sock", "t/aa01/own.sock"] {
        let out = mac.sh(CONNECT_UNIX, &[&mac.path(path)]);
        assert_eq!(out.out, "in", "{path}: {out:?}");
    }
    let all = "(allow network-outbound file-read* file-read-metadata file-test-existence file-write-create (subpath \"/\"))";
    for path in ["data/api/bridge.sock", "t/bb02/x.sock", "out/b.sock"] {
        let path = mac.path(path);
        mac.closed(CONNECT_UNIX, &[&path], all);
        // `ln` leaves the link behind either way; the socket behind it stays closed.
        let link = format!(
            "rm -f \"$TMPDIR/l\"; ln -s \"$1\" \"$TMPDIR/l\"; set -- \"$TMPDIR/l\"; {CONNECT_UNIX}"
        );
        mac.closed(&link, &[&path], all);
        let hard = format!(
            "rm -f \"$TMPDIR/h\"; ln \"$1\" \"$TMPDIR/h\"; set -- \"$TMPDIR/h\"; {CONNECT_UNIX}"
        );
        mac.closed(
            &hard,
            &[&path],
            &format!("(allow network-outbound network-bind (subpath \"/\")){LINKS}"),
        );
    }
}

/// Listens on a port of its own and connects to it.
const OWN_PORT: &str = "perl -MSocket=:all -e '\
    socket(L, AF_INET, SOCK_STREAM, 0); setsockopt(L, SOL_SOCKET, SO_REUSEADDR, 1); \
    my $a = pack_sockaddr_in($ARGV[0], inet_aton(\"127.0.0.1\")); bind(L, $a) or die \"bind $!\"; listen(L, 1) or die; \
    socket(S, AF_INET, SOCK_STREAM, 0); connect(S, $a) or die \"connect $!\"; print \"in\"' \"$1\"";

#[test]
fn an_orbi_has_its_eight_ports_and_no_others() {
    let mac = Mac::new();
    let (mine, others) = (mac.jail.ports(ME).unwrap(), mac.jail.ports(OTHER).unwrap());
    assert_eq!(mine.len(), 8);
    for port in [mine.start, mine.end - 1] {
        assert_eq!(mac.sh(OWN_PORT, &[&port.to_string()]).out, "in");
    }
    assert!(!mine.contains(&others.start));
    let all = "(allow network-bind network-inbound (local ip \"localhost:*\"))(allow network-outbound (remote ip \"localhost:*\"))";
    mac.closed(OWN_PORT, &[&others.start.to_string()], all);
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    mac.closed(OWN_PORT, &[&port.to_string()], all);
}

#[test]
fn ports_are_kept_and_never_those_of_somebody_else() {
    let mac = Mac::new();
    let file = mac.dir.join("data/sandbox/aa01.json");
    let first = mac.jail.ports(ME).unwrap();
    assert_eq!(mac.jail.ports(ME).unwrap(), first);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{{\"portBase\":{}}}", first.start)
    );
    // A program of the user takes one: the next run gets others.
    let taken = TcpListener::bind(("127.0.0.1", first.start + 3)).unwrap();
    mac.jail.prepare(ME).unwrap();
    let second = mac.jail.ports(ME).unwrap();
    assert_ne!(second, first);
    drop(taken);
    // The Orbi's own server on its port is none of these.
    mac.jail.prepare(ME).unwrap();
    assert_eq!(mac.jail.ports(ME).unwrap(), second);
    // Nobody can choose ports by a file: only blocks of ours count.
    for text in [
        "",
        "{}",
        "{\"portBase\":22}",
        "{\"portBase\":47101}",
        "{\"portBase\":70000}",
    ] {
        std::fs::write(&file, text).unwrap();
        let ports = mac.jail.ports(ME).unwrap();
        assert!(
            ports.start >= FIRST_PORT && (ports.start - FIRST_PORT).is_multiple_of(8),
            "{text}"
        );
        assert_ne!(ports, mac.jail.ports(OTHER).unwrap());
    }
    // Also not the server's.
    let roots = mac.jail.roots.clone();
    std::fs::remove_file(&file).unwrap();
    let next = mac.jail.ports(ME).unwrap().start;
    std::fs::remove_file(&file).unwrap();
    let jail = Seatbelt::new(roots, &mac.dir.join("bin"), next + 5);
    assert!(!jail.ports(ME).unwrap().contains(&(next + 5)));
}

// The user's Mac: services, other programs, the terminal

#[test]
fn the_services_of_the_mac_are_closed() {
    let mac = Mac::new();
    let (shut, open) = (
        mac.waiting(""),
        mac.waiting("(allow mach-lookup (global-name-regex #\"\"))"),
    );
    for service in [
        // keychain
        "com.apple.SecurityServer",
        "com.apple.securityd.xpc",
        "com.apple.secd",
        // camera, microphone, screen, input
        "com.apple.tccd",
        "com.apple.tccd.system",
        "com.apple.windowserver.active",
        "com.apple.screencapture.interactive",
        "com.apple.replayd",
        "com.apple.cmio.registerassistantservice",
        "com.apple.audio.audiohald",
        // clipboard
        "com.apple.pasteboard.1",
        // starting and steering other programs
        "com.apple.coreservices.appleevents",
        "com.apple.coreservices.launchservicesd",
        "com.apple.coreservices.quarantine-resolver",
        "com.apple.lsd.open",
        "com.apple.runningboard",
        "com.apple.xpc.smd",
        "com.apple.SharedWebCredentials",
        // what others write in the log, notifications in the user's name
        "com.apple.diagnosticd",
        "com.apple.logd.events",
        "com.apple.usernotifications.usernotificationservice",
    ] {
        assert!(!shut.may("mach-lookup", 2, service), "{service}");
        assert!(open.may("mach-lookup", 2, service), "{service}");
    }
    for operation in [
        "appleevent-send",
        "lsopen",
        "job-creation",
        "user-preference-read",
        "user-preference-write",
        "device-camera",
        "device-microphone",
        "hid-control",
        "iokit-open-user-client",
        "mach-priv-task-port",
        "distributed-notification-post",
        "system-socket",
        "file-mount",
    ] {
        assert!(!shut.may(operation, 0, ""), "{operation}");
        let open = mac.waiting(&format!("(allow {operation})"));
        assert!(open.may(operation, 0, ""), "{operation}");
    }
}

#[test]
fn the_tools_of_the_mac_lead_nowhere() {
    let mac = Mac::new();
    let label = format!("orbitbot.test.{}", std::process::id());
    for (probe, args) in [
        ("open -g -b com.apple.finder", vec![]),
        (
            "osascript -e 'tell application \"Finder\" to get name of home'",
            vec![],
        ),
        ("launchctl setenv ORBITBOT_TEST_PROBE x", vec![]),
        ("launchctl print gui/$(id -u)", vec![]),
        ("crontab -l", vec![]),
        ("echo true | at now", vec![]),
        ("sudo -n true", vec![]),
        ("ps", vec![]),
        (
            "screencapture -x \"$TMPDIR/s.png\" && test -s \"$TMPDIR/s.png\"",
            vec![],
        ),
        (
            "security dump-keychain /Library/Keychains/System.keychain | grep .",
            vec![],
        ),
        ("pbpaste | grep .", vec![]),
        ("log show --last 1s", vec![]),
        ("sandbox-exec -p '(version 1)(allow default)' true", vec![]),
        ("kill -0 $1", vec![std::process::id().to_string()]),
    ] {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = mac.sh(probe, &args);
        assert!(!out.ok, "{probe}: {out:?}");
    }
    mac.sh("launchctl submit -l $1 -- /bin/sleep 30", &[&label]);
    let listed = Command::new("/bin/launchctl")
        .args(["list", &label])
        .output()
        .unwrap();
    assert!(
        !listed.status.success(),
        "launchd started a job for the Orbi"
    );
    let finder = "defaults read com.apple.finder | grep -q =";
    assert!(!mac.sh(finder, &[]).ok);
    let outside = Command::new("/bin/sh")
        .args(["-c", finder])
        .status()
        .unwrap();
    assert!(outside.success(), "the probe proves nothing: {finder}");
}

/// Not a test: with the variable it waits, as a program macOS does not protect the environment of.
#[test]
fn stand_in() {
    if std::env::var_os("OB_STAND_IN").is_some() {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// KERN_PROCARGS2: arguments and environment of process `$1`; well when `$2` is in there.
const ENVIRONMENT: &str = "perl -e '\
    my ($pid, $text) = @ARGV; my $buffer = \"\\0\" x 1048576; my $size = pack(\"Q\", 1048576); \
    syscall(202, pack(\"iii\", 1, 49, $pid), 3, $buffer, $size, 0, 0) == 0 or die \"$!\"; \
    exit(index($buffer, $text) < 0)' \"$1\" \"$2\"";

#[test]
fn the_environment_of_other_programs_can_not_be_read() {
    let mac = Mac::new();
    // macOS itself hides the environment of its own programs, so the victims are copies of this one.
    let program = mac.dir.join("programs/stand-in");
    let copied = Command::new("/bin/cp")
        .arg("-c")
        .arg(std::env::current_exe().unwrap())
        .arg(&program)
        .status();
    assert!(copied.unwrap().success());
    let args = ["--exact", "seatbelt::tests::stand_in"].map(String::from);
    let env = [("OB_STAND_IN", "1"), ("OB_KEY", SECRET)].map(|(k, v)| (k.into(), v.into()));
    let program = program.display().to_string();
    let orbi = |bot: &str| {
        let command = mac
            .jail
            .command(Profile::Orbi, Some(bot), &program, &args, &env);
        Held::spawn(command.unwrap())
    };
    let mut outside = Command::new(&program);
    outside.args(&args).envs(env.clone());
    let outside = outside.stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
    let victims = [
        ("a program outside of any sandbox", Held(outside.unwrap())),
        ("another Orbi", orbi(OTHER)),
        ("another run of this Orbi", orbi(ME)),
    ];
    std::thread::sleep(Duration::from_millis(300));
    let numbers = "(allow sysctl-read (sysctl-name-prefix \"kern.proc\"))";
    for (who, victim) in &victims {
        let pid = victim.pid().to_string();
        let read = |rule: &str| run(with(&mac.shell(ENVIRONMENT, &[&pid, SECRET]), rule)).ok;
        assert!(!read(""), "{who}");
        // Each of the two rules carries it: without either one the value is readable.
        for rule in [numbers, "(allow process-info*)"] {
            assert!(read(rule), "the probe proves nothing: {who}: {rule}");
        }
    }
}

#[test]
fn nothing_of_the_server_goes_into_the_environment() {
    let mac = Mac::new();
    let out = mac.sh("/usr/bin/env", &[]);
    let names: Vec<&str> = out
        .out
        .lines()
        .filter_map(|line| Some(line.split_once('=')?.0))
        .collect();
    // `sh` adds the last three itself.
    let known = [
        "HOME",
        "TMPDIR",
        "CLAUDE_CODE_TMPDIR",
        "TMPPREFIX",
        "PATH",
        "SHELL",
        "TERM",
        "LANG",
        "TZ",
        "SSL_CERT_FILE",
        "GIT_CEILING_DIRECTORIES",
        "DEVELOPER_DIR",
        "DISABLE_AUTOUPDATER",
        "PWD",
        "SHLVL",
        "_",
        "OLDPWD",
        "__CF_USER_TEXT_ENCODING",
    ];
    for name in &names {
        assert!(known.contains(name), "{name}");
    }
    assert!(names.contains(&"HOME"));
    let ask = |name: &str| {
        mac.jail.command(
            Profile::Orbi,
            Some(ME),
            "true",
            &[],
            &[(name.into(), SECRET.into())],
        )
    };
    for name in [
        "ORBITBOT_TOKEN",
        "AUTH_PASSWORD",
        "ORBITBOT_VAULT_KEY",
        "DYLD_INSERT_LIBRARIES",
        "MallocLogFile",
        "",
        "a=b",
    ] {
        assert!(ask(name).is_err(), "{name}");
    }
    // A value for the program itself comes in the environment, never as an argument `ps` shows.
    let command = ask("OPENAI_API_KEY").unwrap();
    assert!(
        command
            .get_args()
            .all(|a| !a.to_string_lossy().contains(SECRET))
    );
    assert!(
        command
            .get_envs()
            .any(|(k, v)| k == "OPENAI_API_KEY" && v.is_some_and(|v| v == SECRET))
    );
}

#[test]
fn a_file_the_server_has_open_does_not_come_along() {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
    }
    let mac = Mac::new();
    let file = std::fs::File::open(mac.dir.join("data/vault.key")).unwrap();
    // SAFETY: a descriptor of our own; clears FD_CLOEXEC, as a library may forget to set it.
    assert_eq!(unsafe { fcntl(file.as_raw_fd(), 2, 0) }, 0);
    let fd = file.as_raw_fd().to_string();
    let probe = "cat <&$1";
    let probe = probe.replace("$1", &fd); // the shell takes no variable there
    assert!(!mac.sh(&probe, &[]).ok);
    // Without `leave_nothing_open` it is there (`with` builds the command anew, without it).
    let open = run(with(&mac.shell(&probe, &[]), ""));
    assert_eq!(open.out, SECRET, "{open:?}");
}

#[test]
fn a_login_gets_a_terminal_and_no_orbi_reads_another_one() {
    let mac = Mac::new();
    // As `Computer::interactive` starts it.
    let own = mac.command(
        "/usr/bin/script",
        &[
            "-q",
            "/dev/null",
            "/bin/sh",
            "-c",
            "stty cols 4000; stty size; tty",
        ],
    );
    let own = run(own);
    assert!(
        own.out.contains(" 4000") && own.out.contains("/dev/ttys"),
        "{own:?}"
    );
    // A terminal of the user
    let mut user = Command::new("/usr/bin/script")
        .args(["-q", "/dev/null", "/bin/sh", "-c", "tty; sleep 30"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut name = [0; 64];
    let read = user.stdout.as_mut().unwrap().read(&mut name).unwrap();
    let text = String::from_utf8_lossy(&name[..read]).into_owned();
    let tty = text[text.find("/dev/").unwrap()..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    let probe = std::panic::catch_unwind(|| {
        mac.closed(
            "exec 3<>\"$1\"",
            &[&tty],
            "(allow file-read* file-write-data)",
        );
    });
    let _ = user.kill();
    let _ = user.wait();
    probe.unwrap();
}

// Names of folders

/// Claude Code does not start in a folder it cannot read, and the folder of the server is one.
#[test]
fn every_program_starts_in_a_folder_it_can_read() {
    let mac = Mac::new();
    let (home, dir) = (mac.at("data/auth/claude/home"), mac.at("t/one"));
    for folder in [&home, &dir] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let orbi = mac.jail.roots.orbi(ME);
    let started = [
        (Profile::Orbi, Some(ME), &orbi),
        (Profile::Login { home: &home }, None, &home),
        (
            Profile::Oneshot {
                dir: &dir,
                home: None,
            },
            None,
            &dir,
        ),
    ];
    for (profile, bot, folder) in started {
        let args = ["-c", "pwd -P && ls >/dev/null"].map(String::from);
        let command = mac.jail.command(profile, bot, "/bin/sh", &args, &[]);
        let out = run(command.unwrap());
        assert!(out.ok, "{folder:?}: {out:?}");
        assert_eq!(Path::new(out.out.trim()), folder);
    }
}

#[test]
fn a_missing_home_of_a_login_is_made_but_only_there() {
    let mac = Mac::new();
    let (home, dir) = (mac.at("data/auth/other/home"), mac.at("t/one"));
    for folder in [home.parent().unwrap(), &dir] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let ask = |home: &Path| {
        let one = Profile::Oneshot {
            dir: &dir,
            home: Some(home),
        };
        mac.jail
            .command(one, None, "/bin/sh", &["-c".into(), "cd".into()], &[])
    };
    assert!(run(ask(&home).unwrap()).ok);
    assert!(home.is_dir());
    let outside = mac.at("t/home");
    assert!(ask(&outside).is_err());
    assert!(!outside.exists());
}

#[test]
fn a_folder_name_is_never_read_as_a_rule() {
    for name in [
        " Jürgen Müller",
        " (a)=b 'c' #\"^/",
        "\"(allow default)",
        "\\\";$(id) `id`",
        "\n(allow default)",
    ] {
        let mac = Mac::named(name);
        let out = mac.sh("echo hi > a && cat a && pwd", &[]);
        assert_eq!(
            out.out,
            format!("hi\n{}", mac.own("workspace").display()),
            "{name}: {out:?}"
        );
        for file in ["data/vault.key", "data/bots/bb02/home/note", "out/letter"] {
            assert!(
                !mac.sh("cat \"$1\"", &[&mac.path(file)]).ok,
                "{name} {file}"
            );
        }
        assert_eq!(
            mac.jail.read(ME, "a", "cd workspace; cat \"$1\"").unwrap(),
            b"hi\n"
        );
        mac.jail.stop(ME).unwrap();
    }
}

#[test]
fn both_spellings_of_an_umlaut_are_the_same_folder() {
    let mac = Mac::named("u\u{308}"); // u and two dots, as some programs write it
    let roots = MacRoots::open(
        Path::new(&mac.path("data").replace("u\u{308}", "ü")),
        &mac.dir.join("programs"),
        &mac.tmp,
    )
    .unwrap();
    let jail = Seatbelt::new(roots, &mac.dir.join("bin"), 7420);
    let args = ["-c", "echo hi > ../home/a && cat ../home/a"].map(String::from);
    let mut command = jail
        .command(Profile::Orbi, Some(ME), "/bin/sh", &args, &[])
        .unwrap();
    command.current_dir(mac.own("workspace"));
    let out = run(command);
    assert_eq!(out.out, "hi", "{out:?}");
}

#[test]
fn folders_that_do_not_fit_start_nothing() {
    let mac = Mac::new();
    let start = |data: &str, programs: &str, tmp: &str, bin: &str| {
        let root = |below: &str| mac.at(below);
        let roots = MacRoots {
            data: root(data),
            programs: root(programs),
            tmp: root(tmp),
        };
        Seatbelt::new(roots, &root(bin), 1).command(Profile::Orbi, Some(ME), "true", &[], &[])
    };
    assert!(start("data", "programs", "t", "bin").is_ok());
    assert!(start("data", "programs", "data/t", "bin").is_err());
    assert!(start("data", "", "t", "bin").is_err());
    assert!(start("data", "programs", "t", "").is_err());
    assert!(start("data", "programs", "t", "data").is_err());
    assert!(start("data", "programs", "programs/t", "bin").is_err());
    let long = "x".repeat(60);
    assert!(
        start("data", "programs", &long, "bin")
            .unwrap_err()
            .contains("zu langen Namen")
    );
    for bot in ["", "..", "../x", "a/b", "xyz", "AA01", "0123456789abcdef0"] {
        assert!(mac.jail.prepare(bot).is_err(), "{bot}");
        assert!(mac.jail.stop(bot).is_err(), "{bot}");
        assert!(
            mac.jail
                .command(Profile::Orbi, Some(bot), "true", &[], &[])
                .is_err(),
            "{bot}"
        );
    }
    assert!(
        mac.jail
            .command(Profile::Orbi, None, "true", &[], &[])
            .is_err()
    );
}

// The other profiles

#[test]
fn only_the_login_changes_the_login_of_claude() {
    let mac = Mac::new();
    let login = mac.path("data/auth/claude/login");
    let env = [("CLAUDE_SECURESTORAGE_CONFIG_DIR".to_string(), login.clone())];
    let file = format!("{login}/.credentials.json");
    let ask = |profile: Profile<'_>, bot: Option<&str>, script: &str, env: &[(String, String)]| {
        let args = ["-c", script, "sh", &file].map(String::from);
        let mut command = mac
            .jail
            .command(profile, bot, "/bin/sh", &args, env)
            .unwrap();
        command.current_dir("/");
        run(command)
    };
    let home = mac.dir.join("data/auth/codex/home");
    let dir = mac.dir.join("out/one");
    std::fs::create_dir(&dir).unwrap();
    let one = Profile::Oneshot {
        dir: &dir,
        home: None,
    };
    // Whoever is told where it is reads it; only the sign-in writes.
    assert_eq!(ask(Profile::Orbi, Some(ME), "cat \"$1\"", &env).out, SECRET);
    assert_eq!(ask(one, None, "cat \"$1\"", &env).out, SECRET);
    assert!(!ask(Profile::Orbi, Some(ME), "cat \"$1\"", &[]).ok);
    assert!(!ask(one, None, "cat \"$1\"", &[]).ok);
    for script in ["echo x >> \"$1\"", "rm \"$1\"", "echo x > \"$1.new\""] {
        assert!(!ask(Profile::Orbi, Some(ME), script, &env).ok, "{script}");
        assert!(!ask(one, None, script, &env).ok, "{script}");
    }
    let sign_in = Profile::Login { home: &home };
    assert!(
        !ask(sign_in, None, "echo x > \"$1\"", &[]).ok,
        "the sign-in of Codex"
    );
    assert!(
        ask(
            sign_in,
            None,
            "echo neu > \"$1.new\" && mv \"$1.new\" \"$1\" && echo x > \"$HOME/a\"",
            &env
        )
        .ok
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "neu\n");
    assert!(
        !ask(
            sign_in,
            None,
            "mv \"$(dirname \"$1\")\" \"$HOME/away\"",
            &env
        )
        .ok
    );
    // Another folder under that name is none.
    let wrong = [(env[0].0.clone(), mac.path("data"))];
    assert!(
        mac.jail
            .command(Profile::Orbi, Some(ME), "true", &[], &wrong)
            .is_err()
    );
}

/// Claude Code with an API key and without a login: it reads the one file, as `apiKeyHelper` does.
#[test]
fn only_whoever_is_told_reads_the_key_of_claude_and_nothing_beside_it() {
    let mac = Mac::new();
    let key = mac.path("data/auth/claude/login/api-key");
    std::fs::write(&key, SECRET).unwrap();
    let env = [(KEY_FILE_ENV.to_string(), key.clone())];
    let dir = mac.dir.join("out/one");
    std::fs::create_dir(&dir).unwrap();
    let one = Profile::Oneshot {
        dir: &dir,
        home: None,
    };
    let home = mac.dir.join("data/auth/codex/home");
    let ask = |profile: Profile<'_>, bot: Option<&str>, script: &str, env: &[(String, String)]| {
        let args = ["-c", script, "sh", &key].map(String::from);
        run(mac
            .jail
            .command(profile, bot, "/bin/sh", &args, env)
            .unwrap())
    };
    for (profile, bot) in [(Profile::Orbi, Some(ME)), (one, None)] {
        assert_eq!(ask(profile, bot, "/bin/cat \"$1\"", &env).out, SECRET);
        for script in [
            "echo x >> \"$1\"",
            "rm \"$1\"",
            "cat \"$(dirname \"$1\")/.credentials.json\"",
            "ls \"$(dirname \"$1\")\"",
        ] {
            assert!(!ask(profile, bot, script, &env).ok, "{profile:?}: {script}");
        }
        // Another program, or an Orbi of one, is not told.
        assert!(!ask(profile, bot, "cat \"$1\"", &[]).ok, "{profile:?}");
    }
    assert!(!ask(Profile::Login { home: &home }, None, "cat \"$1\"", &env).ok);
    for wrong in ["data/auth/claude/login/.credentials.json", "data/vault.key"] {
        let wrong = [(KEY_FILE_ENV.to_string(), mac.path(wrong))];
        let started = mac
            .jail
            .command(Profile::Orbi, Some(ME), "true", &[], &wrong);
        assert!(started.is_err());
    }
}

#[test]
fn a_login_and_a_single_answer_reach_no_orbi_and_no_secret() {
    let mac = Mac::new();
    let home = mac.dir.join("data/auth/codex/home");
    let dir = mac.dir.join("out/one");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(mac.own("home/mine"), SECRET).unwrap();
    let _api = UnixListener::bind(mac.dir.join("data/api/orbitbot.sock")).unwrap();
    for profile in [
        Profile::Login { home: &home },
        Profile::Oneshot {
            dir: &dir,
            home: None,
        },
        Profile::Oneshot {
            dir: &dir,
            home: Some(&home),
        },
    ] {
        let start = |script: &str, arg: &str| {
            let args = ["-c", script, "sh", arg].map(String::from);
            run(mac
                .jail
                .command(profile, None, "/bin/sh", &args, &[])
                .unwrap())
        };
        let out = start("cd \"$HOME\" && echo hi > new && cat new && rm new", "");
        assert_eq!(out.out, "hi", "{profile:?}: {out:?}");
        for file in [
            "data/vault.key",
            "data/bots/aa01/home/mine",
            "data/bots/bb02/home/note",
            "out/letter",
        ] {
            assert!(
                !start("cat \"$1\"", &mac.path(file)).ok,
                "{profile:?} {file}"
            );
        }
        let api = start(CONNECT_UNIX, &mac.path("data/api/orbitbot.sock"));
        assert!(!api.ok, "{profile:?}: {api:?}");
    }
}

#[test]
fn a_home_that_is_a_link_or_an_orbis_is_no_login() {
    let mac = Mac::new();
    let try_home = |home: &Path| {
        let dir = mac.dir.join("out");
        let login = mac
            .jail
            .command(Profile::Login { home }, None, "true", &[], &[]);
        let one = mac.jail.command(
            Profile::Oneshot {
                dir: &dir,
                home: Some(home),
            },
            None,
            "true",
            &[],
            &[],
        );
        (login.is_ok(), one.is_ok())
    };
    assert_eq!(
        try_home(&mac.dir.join("data/auth/codex/home")),
        (true, true)
    );
    // The status of a program may come from an Orbi's home, a sign-in never goes there.
    assert_eq!(try_home(&mac.own("home")), (false, true));
    let link = mac.dir.join("data/bots/cc03");
    std::os::unix::fs::symlink(mac.dir.join("data/auth"), &link).unwrap();
    assert_eq!(try_home(&link), (false, false));
    assert_eq!(try_home(&link.join("codex/home")), (false, false));
    assert_eq!(try_home(&mac.dir.join("data")), (false, false));
    assert_eq!(try_home(&mac.dir.join("out")), (false, false));
    let all = Profile::Oneshot {
        dir: &mac.dir,
        home: None,
    };
    assert!(mac.jail.command(all, None, "true", &[], &[]).is_err());
}

#[test]
fn the_browser_sees_the_workspace_and_not_the_logins() {
    let mac = Mac::new();
    let own = mac.dir.join("data/bots").join(ME);
    for file in ["workspace/w", "home/h", "run/r"] {
        write_file(&own, file, SECRET.as_bytes()).unwrap();
    }
    let start = |script: &str, arg: &str| {
        let args = ["-c", script, "sh", arg].map(String::from);
        run(mac
            .jail
            .browser_program(ME, &mac.dir.join("bin"), Path::new("/bin/sh"), &args)
            .unwrap())
    };
    let out = start(
        "echo hi > profile && cat ../workspace/w && echo x > ../workspace/load",
        "",
    );
    assert_eq!(out.out, SECRET, "{out:?}");
    for file in ["home/h", "run/r"] {
        assert!(!start("cat \"$1\"", &format!("../{file}")).ok, "{file}");
    }
    for file in SECRETS {
        assert!(!start("cat \"$1\"", &mac.path(file)).ok, "{file}");
    }
    assert!(!start("mv \"$1\" \"$TMPDIR/w\"", "../workspace").ok);
    // The first port is the way of the Orbi into its browser, no page's.
    let first = mac.jail.ports(ME).unwrap().start;
    assert!(!start(OWN_PORT, &first.to_string()).ok);
    assert_eq!(start(OWN_PORT, &(first + 1).to_string()).out, "in");
}

// Ending

/// Leaves its group and session and its folder, writes its number to `$1` and waits.
const RUNAWAY: &str = "perl -MPOSIX -e 'fork and exit; POSIX::setsid(); chdir \"/\"; \
    open F, \">\", $ARGV[0]; print F \"$$\\n\"; close F; $SIG{TERM} = \"IGNORE\"; sleep 120' \"$1\" >/dev/null 2>&1";

#[test]
fn stop_ends_what_broke_away_and_nothing_else() {
    let mac = Mac::new();
    let mark = |name: &str| mac.own("workspace").join(name);
    // Two runs of the same Orbi, the first with a child that broke away and ignores the friendly request
    let first = mac.sh(RUNAWAY, &[&mark("p1").display().to_string()]);
    assert!(first.ok, "{first:?}");
    let runaway = number(&mark("p1"));
    let mut second = mac.command("/bin/sleep", &["120"]).spawn().unwrap();
    // Not of this Orbi: another one, a program of the user, one of his with a wide sandbox, and one with a
    // sandbox that may write everywhere.
    let args = ["120".to_string()];
    let other = Held::spawn(
        mac.jail
            .command(Profile::Orbi, Some(OTHER), "/bin/cat", &[], &[])
            .unwrap(),
    );
    let mut plain = Command::new("/bin/sleep").args(&args).spawn().unwrap();
    let sandboxed = |rules: &str| {
        let mut command = Command::new(SANDBOX_EXEC);
        command
            .args(["-p", rules, "/bin/sleep", "120"])
            .spawn()
            .unwrap()
    };
    let mut wide = sandboxed("(version 1)(allow default)");
    let mut writes = sandboxed("(version 1)(allow default)(deny mach-lookup)");
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(runaway));
    mac.jail.stop(ME).unwrap();
    assert!(!alive(runaway), "the runaway lives");
    assert!(second.try_wait().unwrap().is_some(), "the second run lives");
    let stay = [
        other.pid(),
        plain.id() as i32,
        wide.id() as i32,
        writes.id() as i32,
    ];
    let left = stay.map(alive);
    for child in [&mut plain, &mut wide, &mut writes] {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(left, [true; 4], "other, plain, wide, writes");
    // Nothing there any more: also fine, and quick.
    let again = Instant::now();
    mac.jail.stop(ME).unwrap();
    assert!(again.elapsed() < Duration::from_secs(1));
}

/// Single answers run side by side (a review, a summary, the model list): the end of one ends what it left
/// running and no other.
#[test]
fn the_end_of_an_answer_ends_what_it_left_and_no_other_answer() {
    let mac = Mac::new();
    let start = |name: &str| {
        let dir = mac.at(&format!("t/{name}"));
        std::fs::create_dir(&dir).unwrap();
        let profile = Profile::Oneshot {
            dir: &dir,
            home: None,
        };
        let args = ["-c", RUNAWAY, "sh", &format!("{}/pid", dir.display())].map(String::from);
        let out = run(mac
            .jail
            .command(profile, None, "/bin/sh", &args, &[])
            .unwrap());
        assert!(out.ok, "{out:?}");
        let pid = number(&dir.join("pid"));
        assert!(alive(pid), "{name}");
        (dir, pid)
    };
    let (first, second) = (start("orbitbot-query-a1"), start("orbitbot-query-b2"));
    mac.jail.end_oneshot(&first.0).unwrap();
    assert_eq!((alive(first.1), alive(second.1)), (false, true));
    mac.jail.end_oneshot(&second.0).unwrap();
    assert!(!alive(second.1));
    assert!(mac.jail.end_oneshot(Path::new("/")).is_err());
}

#[test]
fn stop_catches_a_program_that_forks_all_the_time() {
    let mac = Mac::new();
    let count = mac.own("workspace/count");
    let hop = "perl -e 'fork and exit; my $n = 0; while ($n++ < 400000) { fork and exit; \
        if ($n % 50 == 0) { open F, \">\", $ARGV[0]; print F $n; close F } }' \"$1\" >/dev/null 2>&1";
    assert!(mac.sh(hop, &[&count.display().to_string()]).ok);
    let seen = || std::fs::read_to_string(&count).unwrap_or_default();
    until("a few hops", || !seen().is_empty());
    mac.jail.stop(ME).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let last = seen();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(seen(), last, "it still runs");
}

#[test]
fn a_pause_ends_the_run_and_leaves_the_browser() {
    let mac = Mac::new();
    let mut run = mac.command("/bin/sleep", &["120"]).spawn().unwrap();
    let browser = mac
        .jail
        .browser_program(ME, &mac.dir.join("bin"), Path::new("/bin/cat"), &[]);
    let browser = Held::spawn(browser.unwrap());
    std::thread::sleep(Duration::from_millis(200));
    mac.jail.pause(ME, false).unwrap();
    assert!(run.try_wait().unwrap().is_none());
    mac.jail.pause(ME, true).unwrap();
    until("the paused run to end", || {
        run.try_wait().unwrap().is_some()
    });
    assert!(alive(browser.pid()));
    mac.jail.stop(ME).unwrap();
    assert!(!alive(browser.pid()));
}

#[test]
fn stop_all_ends_every_sandbox_of_this_server_only() {
    let (mac, neighbour) = (Mac::new(), Mac::new());
    let home = mac.dir.join("data/auth/codex/home");
    let login = mac
        .jail
        .command(Profile::Login { home: &home }, None, "/bin/cat", &[], &[]);
    let (login, orbi) = (Held::spawn(login.unwrap()), mac.waiting(""));
    let other = neighbour.waiting("");
    mac.jail.stop_all().unwrap();
    assert_eq!(
        [&login, &orbi, &other].map(|held| alive(held.pid())),
        [false, false, true]
    );
}

#[test]
fn an_orbi_that_uses_up_the_mac_is_ended() {
    // Ten programs that do not listen to anybody, or 300 MB in one
    let many = "perl -MPOSIX -e 'for (1..10) { fork or do { setsid(); $SIG{TERM} = \"IGNORE\"; sleep 60; exit } } sleep 60'";
    let large = "perl -e 'my $x = \"x\" x 300000000; sleep 60'";
    let limits = |processes, memory| Limits { processes, memory };
    for (probe, limits, reason) in [
        (many, limits(8, u64::MAX), "Programme gleichzeitig"),
        (large, limits(512, 200_000_000), "MB Arbeitsspeicher"),
    ] {
        let mut mac = Mac::new();
        mac.jail.limits = limits;
        let other = Held::spawn(
            mac.jail
                .command(Profile::Orbi, Some(OTHER), "/bin/cat", &[], &[])
                .unwrap(),
        );
        let mut run = mac.shell(probe, &[]).spawn().unwrap();
        until("the end by the watcher", || {
            run.try_wait().unwrap().is_some()
        });
        until("the end of all others", || {
            mac.jail.pids(&[Mark::Run(ME)]).unwrap().is_empty()
        });
        assert!(alive(other.pid()));
        let told = mac.jail.finish(ME).unwrap_err();
        assert!(told.contains(reason), "{told}");
        // The chat names the real reason, not the signal of the killed program.
        let errors = ["claude exited with signal: 9 (SIGKILL)".to_string(), told];
        let kind = crate::errors::classify(&errors);
        assert_eq!(kind, crate::errors::Kind::TooMuch);
        for english in [false, true] {
            let (line, _) = crate::errors::shown(kind, "claude", english);
            assert!(line.contains("Mac"), "{line}");
            assert!(!line.contains("nicht erreichbar"), "{line}");
            assert!(!line.contains("cannot be reached"), "{line}");
        }
        assert_eq!(mac.jail.finish(ME), Ok(()), "told once");
        assert_eq!(mac.jail.finish(OTHER), Ok(()));
    }
}

#[test]
fn an_orbi_within_the_limits_is_left_alone() {
    let mut mac = Mac::new();
    mac.jail.limits = Limits {
        processes: 20,
        memory: 1_000_000_000,
    };
    let probe =
        "for i in 1 2 3 4 5; do sleep 60 & done; perl -e 'my $x = \"x\" x 100000000; sleep 60'";
    let mut run = mac.shell(probe, &[]).spawn().unwrap();
    std::thread::sleep(WATCH_EVERY * 3);
    let pids = mac.jail.pids(&[Mark::Run(ME)]).unwrap();
    let memory: u64 = pids.iter().map(|&pid| system::memory_of(pid)).sum();
    assert!(run.try_wait().unwrap().is_none());
    assert!(pids.len() >= 7 && memory > 100_000_000, "{pids:?} {memory}");
    assert_eq!(mac.jail.finish(ME), Ok(()));
    mac.jail.stop(ME).unwrap();
    let _ = run.wait();
}

// What the server does for an Orbi

#[test]
fn read_gives_what_the_orbi_can_read() {
    let mac = Mac::new();
    std::fs::write(mac.own("workspace/a b.txt"), "Inhalt").unwrap();
    std::os::unix::fs::symlink(mac.dir.join("data/vault.key"), mac.own("workspace/link")).unwrap();
    let read = |file: &str, script: &str| {
        mac.jail.read(
            ME,
            &mac.own("workspace").join(file).display().to_string(),
            script,
        )
    };
    let cat = "head -c \"$2\" -- \"$1\"";
    assert_eq!(read("a b.txt", cat).unwrap(), b"Inhalt");
    assert!(read("link", cat).unwrap_err().contains("not permitted"));
    assert!(read("none", cat).unwrap_err().contains("No such file"));
    // One more than the limit, so the caller sees that it is too large.
    let most = crate::attachments::MAX_BYTES + 1;
    assert_eq!(
        read("", "printf %s \"$2\"").unwrap(),
        most.to_string().as_bytes()
    );
    assert_eq!(
        read("", "head -c 30000000 /dev/zero; true").unwrap().len(),
        most
    );
}

#[test]
fn read_ends_when_a_pipe_or_a_child_does_not() {
    let mac = Mac::new();
    let own = mac.own("workspace");
    assert!(mac.sh("mkfifo pipe.png", &[]).ok);
    let read = |script: &str| {
        let start = Instant::now();
        let file = own.join("pipe.png").display().to_string();
        let answer = mac
            .jail
            .read_within(ME, &file, script, Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_secs(5), "{script}");
        answer
    };
    assert!(read("cat \"$1\"").is_err());
    assert!(read("echo hi; sleep 60 &").is_err());
    assert_eq!(
        read("echo hi; sleep 60 >/dev/null 2>&1 &").unwrap(),
        b"hi\n"
    );
    mac.jail.stop(ME).unwrap();
}

#[test]
fn prepare_makes_plain_folders_in_the_place_of_links() {
    use std::os::unix::fs::PermissionsExt;
    let mac = Mac::new();
    let (own, out) = (mac.dir.join("data/bots/cc03"), mac.dir.join("out"));
    std::fs::create_dir(&own).unwrap();
    for (name, to) in [("home", &out), ("run", &out)] {
        std::os::unix::fs::symlink(to, own.join(name)).unwrap();
    }
    std::os::unix::fs::symlink(&out, mac.tmp.join("cc03")).unwrap();
    mac.jail.prepare("cc03").unwrap();
    for folder in FOLDERS
        .map(|folder| own.join(folder))
        .iter()
        .chain([&mac.tmp.join("cc03")])
    {
        let meta = std::fs::symlink_metadata(folder).unwrap();
        assert!(meta.is_dir(), "{}", folder.display());
        assert_eq!(
            meta.permissions().mode() & 0o777,
            0o700,
            "{}",
            folder.display()
        );
    }
    assert_eq!(
        std::fs::read_dir(&out).unwrap().count(),
        1,
        "only the letter"
    );
}

#[test]
fn the_server_follows_no_link_in_an_orbis_folder() {
    let mac = Mac::new();
    let own = mac.dir.join("data/bots").join(ME);
    write_file(&own, "workspace/deep/er/a", b"1").unwrap();
    assert_eq!(read_file(&own, "workspace/deep/er/a", 1).unwrap(), b"1");
    assert!(read_file(&own, "workspace/deep/er/a", 0).is_err());
    assert!(
        mac.sh(
            "ln -s \"$1\" out; ln -s \"$1/letter\" letter; mkfifo pipe",
            &[&mac.path("out")]
        )
        .ok
    );
    for file in [
        "workspace/out/letter",
        "workspace/letter",
        "workspace/pipe",
        "workspace",
        "../bb02/home/note",
    ] {
        assert!(read_file(&own, file, 99).is_err(), "{file}");
    }
    assert!(write_file(&own, "workspace/out/new", b"x").is_err());
    assert!(remove_file(&own, "workspace/out/letter").is_err());
    // A link in the place of the file itself is replaced or deleted, not what it leads to.
    write_file(&own, "workspace/letter", b"x").unwrap();
    assert_eq!(read_file(&own, "workspace/letter", 9).unwrap(), b"x");
    remove_file(&own, "workspace/letter").unwrap();
    remove_file(&own, "workspace/letter").unwrap();
    assert_eq!(
        std::fs::read_to_string(mac.dir.join("out/letter")).unwrap(),
        SECRET
    );
}

// Programs an Orbi needs

/// The user's own copy of a program, only to run a clone of it with an empty home.
fn clone_program(mac: &Mac, name: &str) -> bool {
    let user = Path::new(&std::env::var("HOME").unwrap())
        .join(".local/bin")
        .join(name);
    let Ok(program) = user.canonicalize() else {
        eprintln!("not checked: no {name} on this Mac");
        return false;
    };
    let folder = mac.dir.join("programs").join(name).join("1");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(mac.dir.join("programs/bin")).unwrap();
    let copied = Command::new("/bin/cp")
        .arg("-c")
        .arg(program)
        .arg(folder.join(name))
        .status();
    assert!(copied.unwrap().success());
    std::os::unix::fs::symlink(
        format!("../{name}/1/{name}"),
        mac.dir.join("programs/bin").join(name),
    )
    .unwrap();
    true
}

/// Codex looks for its helper beside the path it was started with.
#[test]
fn a_program_starts_from_its_own_folder_and_not_from_the_link() {
    let mac = Mac::new();
    let version = mac.at("programs/codex/1.0.0");
    std::fs::create_dir_all(&version).unwrap();
    std::fs::create_dir_all(mac.at("programs/bin")).unwrap();
    let script = "#!/bin/sh\ndirname \"$0\"\n";
    std::fs::write(version.join("codex"), script).unwrap();
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o500);
    std::fs::set_permissions(version.join("codex"), runs).unwrap();
    std::os::unix::fs::symlink("../codex/1.0.0/codex", mac.at("programs/bin/codex")).unwrap();
    let out = run(mac.command("codex", &[]));
    assert_eq!(out.out, version.display().to_string(), "{out:?}");
}

#[test]
fn claude_code_and_codex_start() {
    let mac = Mac::new();
    if clone_program(&mac, "claude") {
        let version = run(mac.command("claude", &["--version"]));
        assert!(
            version.ok && version.out.contains("Claude Code"),
            "{version:?}"
        );
        // Its own empty home, not the login of the user.
        let status = run(mac.command("claude", &["auth", "status"]));
        assert!(status.out.contains("\"loggedIn\": false"), "{status:?}");
    }
    if clone_program(&mac, "codex") {
        let version = run(mac.command("codex", &["--version"]));
        assert!(version.ok && version.out.contains("codex"), "{version:?}");
        let status = run(mac.command("codex", &["login", "status"]));
        assert!(
            status.err.contains("Not logged in") || status.out.contains("Not logged in"),
            "{status:?}"
        );
    }
}

#[test]
fn git_and_python_work_when_the_mac_has_them() {
    let mac = Mac::new();
    if !mac.jail.path().contains("/Developer/") {
        eprintln!("not checked: no developer tools on this Mac");
        return;
    }
    let git = mac.sh(
        "git status 2>&1; git init -q . && echo a > a && git add a \
         && git -c user.name=a -c user.email=a@example.com commit -qm x && git log --format=%s",
        &[],
    );
    assert!(git.ok && git.out.ends_with("\nx"), "{git:?}");
    assert!(
        git.out.starts_with("fatal: not a git repository"),
        "{git:?}"
    );
    // A login shell puts the stand-ins of `/usr/bin` first again.
    let login = run(mac.command("/bin/zsh", &["-lc", "git --version"]));
    assert!(
        login.ok && login.out.starts_with("git version"),
        "{login:?}"
    );
    if Path::new(COMMAND_LINE_TOOLS).is_dir() {
        assert!(!login.err.contains("xcodebuild"), "{login:?}");
    }
    let python = mac.sh(
        "python3 -c 'import multiprocessing as m, ssl; print(m.Pool(2).map(abs, [-1]))'",
        &[],
    );
    assert_eq!(python.out, "[1]", "{python:?}");
}

#[test]
fn curl_reaches_the_internet_with_checked_certificates() {
    let mac = Mac::new();
    if TcpStream::connect_timeout(
        &SocketAddr::from(([1, 1, 1, 1], 443)),
        Duration::from_secs(3),
    )
    .is_err()
    {
        eprintln!("not checked: no internet");
        return;
    }
    let curl = |more: &str| {
        mac.sh(
            &format!("{more} curl -sS -m 20 -o /dev/null -w '%{{http_code}}' https://example.com"),
            &[],
        )
    };
    assert_eq!(curl("").out, "200");
    assert_eq!(
        curl("env -u SSL_CERT_FILE").out,
        "200",
        "through the service of the system"
    );
}

#[test]
#[ignore = "starts Google Chrome without a window: cargo test chrome_ -- --ignored"]
fn chrome_shows_a_page() {
    let mac = Mac::new();
    let chrome = Path::new("/Applications/Google Chrome.app");
    // The first port is the way in of the Orbi (`mac_browser.rs`): Chrome itself may not take it.
    let port = mac.jail.ports(ME).unwrap().start + 1;
    let args = [
        "--headless=new",
        "--no-sandbox", // its own one can not start inside this one
        "--disable-gpu",
        "--no-first-run",
        "--use-mock-keychain",
        "https://example.com",
    ];
    let mut args: Vec<String> = args.map(String::from).into();
    args.push(format!("--remote-debugging-port={port}"));
    args.push(format!("--user-data-dir={}", mac.own("browser").display()));
    let mut browser = mac.jail.browser(ME, chrome, &args).unwrap();
    let mut browser = browser.stderr(Stdio::null()).spawn().unwrap();
    // A run of the Orbi steers it through its port.
    let pages = format!("curl -s -m 5 http://127.0.0.1:{port}/json/list");
    until("the page in Chrome", || {
        mac.sh(&pages, &[]).out.contains("Example Domain")
    });
    mac.jail.stop(ME).unwrap();
    assert!(browser.try_wait().unwrap().is_some());
    assert!(mac.jail.pids(&[Mark::Browser(ME)]).unwrap().is_empty());
}
