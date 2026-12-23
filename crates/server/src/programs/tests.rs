//! A small stand-in for both makers on 127.0.0.1. Its files are shell scripts; "signed" means a line
//! `team=<team>` in them. The real `codesign` has tests of its own.

use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const CLAUDE_TEAM: &str = "Q6L2SF6YDW";
pub(crate) const CODEX_TEAM: &str = "2DC432GLL2";
const CODEX_FILE: &str = "codex-aarch64-apple-darwin";
const HELPER_FILE: &str = "codex-code-mode-host-aarch64-apple-darwin";

#[derive(Clone)]
struct Answer {
    status: u16,
    headers: String,
    body: Vec<u8>,
    /// Bytes that are announced but never sent.
    cut: usize,
}

impl Answer {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: String::new(),
            body: body.into(),
            cut: 0,
        }
    }

    fn redirect(to: &str) -> Self {
        Self {
            status: 302,
            headers: format!("Location: {to}\r\n"),
            body: Vec::new(),
            cut: 0,
        }
    }
}

pub(crate) struct Maker {
    port: u16,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
    /// The head of every request, lower case.
    requests: Arc<Mutex<Vec<String>>>,
}

impl Maker {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let maker = Self {
            port: listener.local_addr().unwrap().port(),
            answers: Arc::default(),
            requests: Arc::default(),
        };
        let (answers, requests) = (maker.answers.clone(), maker.requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (answers, requests) = (answers.clone(), requests.clone());
                std::thread::spawn(move || answer(stream, &answers, &requests));
            }
        });
        maker
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn set(&self, path: &str, answer: Answer) {
        self.answers
            .lock()
            .unwrap()
            .insert(path.to_string(), answer);
    }

    fn paths(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| Some(r.split_whitespace().nth(1)?.to_string()))
            .collect()
    }

    pub(crate) fn claude(&self, version: &str, body: &[u8]) {
        self.claude_as(version, body, &hash(body), body.len());
    }

    fn claude_as(&self, version: &str, body: &[u8], sha256: &str, size: usize) {
        self.set("/claude/stable", Answer::ok(format!("{version}\n")));
        self.set(
            &format!("/claude/{version}/manifest.json"),
            Answer::ok(
                serde_json::json!({"version": version, "platforms": {"darwin-arm64":
                    {"binary": "claude", "checksum": sha256, "size": size}}})
                .to_string(),
            ),
        );
        self.set(&claude_file(version), Answer::ok(body));
    }

    /// `packed` is the archive of the program itself. The helper beside it is always right.
    pub(crate) fn codex(&self, version: &str, packed: &[u8]) {
        let helper = script(CODEX_TEAM, version);
        self.codex_with(version, packed, &archive(&[(HELPER_FILE, &helper)], &[]));
    }

    fn codex_with(&self, version: &str, program: &[u8], helper: &[u8]) {
        let mut assets = vec![
            serde_json::json!({"name": "codex-x86_64-apple-darwin.tar.gz", "size": 1, "digest": "sha256:00"}),
        ];
        for (member, packed) in [(CODEX_FILE, program), (HELPER_FILE, helper)] {
            let name = format!("{member}.tar.gz");
            assets.push(serde_json::json!({"name": name, "size": packed.len(),
                "digest": format!("sha256:{}", hash(packed))}));
            self.set(
                &format!("/files/rust-v{version}/{name}"),
                Answer::ok(packed),
            );
        }
        let release = serde_json::json!({"tag_name": format!("rust-v{version}"), "assets": assets});
        self.set("/api/latest", Answer::ok(release.to_string()));
    }
}

fn claude_file(version: &str) -> String {
    format!("/claude/{version}/darwin-arm64/claude")
}

fn answer(
    mut stream: std::net::TcpStream,
    answers: &Mutex<HashMap<String, Answer>>,
    requests: &Mutex<Vec<String>>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    while reader.read_line(&mut head).is_ok_and(|n| n > 2) {}
    if head.is_empty() {
        return;
    }
    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
    requests.lock().unwrap().push(head.to_lowercase());
    let answer = answers
        .lock()
        .unwrap()
        .get(&path)
        .cloned()
        .unwrap_or(Answer {
            status: 404,
            ..Answer::ok("")
        });
    let _ = write!(
        stream,
        "HTTP/1.1 {} X\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
        answer.status,
        answer.headers,
        answer.body.len() + answer.cut
    );
    let _ = stream.write_all(&answer.body);
}

/// A folder of its own for each test, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "orbitbot-programs-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn marked(file: &Path, team: &str) -> Result<(), String> {
    if file.components().any(|c| c.as_os_str() == PART) {
        let mode = fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o111,
            0,
            "executable before its signature was checked"
        );
    }
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    text.contains(&format!("team={team}"))
        .then_some(())
        .ok_or_else(|| "signed by somebody else".into())
}

fn programs(folder: &Folder, maker: &Maker) -> Programs {
    stand_in(folder.0.join("programs"), maker)
}

/// Programs that come from `maker`, for tests of other modules too.
pub(crate) fn stand_in(root: PathBuf, maker: &Maker) -> Programs {
    Programs {
        root,
        source: Source {
            claude: format!("{}/claude", maker.url()),
            codex_api: format!("{}/api/latest", maker.url()),
            codex_files: format!("{}/files", maker.url()),
            claude_hosts: &["127.0.0.1"],
            codex_hosts: &["127.0.0.1"],
            driver: DRIVER,
            driver_hosts: &["127.0.0.1"],
            https_only: false,
        },
        verify: marked,
        free: |_| Some(100 << 30),
    }
}

/// Prints its version and then waits until its input ends.
pub(crate) fn script(team: &str, version: &str) -> Vec<u8> {
    format!("#!/bin/sh\n# team={team}\necho {version}\nread wait\nexit 0\n").into_bytes()
}

fn claude(version: &str) -> Vec<u8> {
    script(CLAUDE_TEAM, version)
}

fn hash(bytes: &[u8]) -> String {
    let folder = Folder::new();
    let file = folder.0.join("bytes");
    fs::write(&file, bytes).unwrap();
    sha256(&file).unwrap()
}

fn quiet(_: u8) {}

/// The names in a folder, sorted.
fn names(path: &Path) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(path)
        .map(|entries| {
            entries
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    all.sort();
    all
}

fn state(programs: &Programs) -> Value {
    serde_json::from_slice(&fs::read(programs.root.join("state.json")).unwrap()).unwrap()
}

/// Packs `files` into an archive; `extra` are further arguments for tar.
fn archive(files: &[(&str, &[u8])], extra: &[&str]) -> Vec<u8> {
    let folder = Folder::new();
    let content = folder.0.join("content");
    fs::create_dir(&content).unwrap();
    for (name, bytes) in files {
        fs::write(content.join(name), bytes).unwrap();
    }
    pack(&content, &folder.0.join("a.tar.gz"), extra)
}

/// The archive the maker of Codex offers.
pub(crate) fn codex_archive(version: &str) -> Vec<u8> {
    archive(&[(CODEX_FILE, &script(CODEX_TEAM, version))], &[])
}

fn pack(content: &Path, to: &Path, extra: &[&str]) -> Vec<u8> {
    let status = Command::new("/usr/bin/tar")
        .env("COPYFILE_DISABLE", "1")
        .args(["-P", "-czf"])
        .arg(to)
        .args(extra)
        .arg("-C")
        .arg(content)
        .args(names(content))
        .status()
        .unwrap();
    assert!(status.success());
    fs::read(to).unwrap()
}

#[test]
fn install_puts_a_checked_program_behind_the_link() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let mut body = claude("2.1.0");
    body.resize(3_000_000, b'\n');
    maker.claude("2.1.0", &body);
    assert_eq!(programs.installed(Program::Claude), None);

    let steps = Mutex::new(Vec::new());
    let installed = programs
        .install(Program::Claude, &|p| steps.lock().unwrap().push(p))
        .unwrap();

    assert_eq!(installed.version, "2.1.0");
    assert_eq!(programs.installed(Program::Claude), Some(installed.clone()));
    let steps = steps.into_inner().unwrap();
    assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
    assert_eq!((steps.first(), steps.last()), (Some(&0), Some(&100)));
    let run = Command::new(programs.bin().join("claude"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "2.1.0\n");
    assert_eq!(names(&programs.root.join("claude")), ["2.1.0"]);
    assert_eq!(names(&programs.bin()), ["claude"]);
    let state = state(&programs);
    assert_eq!(state["claude"]["version"], "2.1.0");
    assert_eq!(state["claude"]["sha256"], hash(&body));
    assert!(state["claude"]["installedAt"].as_i64().unwrap() > 1_700_000_000_000);

    // There already: nothing is asked again.
    let before = maker.paths().len();
    programs.install(Program::Claude, &quiet).unwrap();
    assert_eq!(maker.paths().len(), before);
}

#[test]
fn requests_carry_nothing_about_the_user() {
    let (folder, maker) = (Folder::new(), Maker::start());
    maker.claude("2.1.0", &claude("2.1.0"));
    programs(&folder, &maker)
        .install(Program::Claude, &quiet)
        .unwrap();
    let requests = maker.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    for request in requests.iter() {
        let headers: Vec<&str> = request
            .lines()
            .skip(1)
            .filter_map(|l| Some(l.split_once(':')?.0))
            .collect();
        assert!(
            headers
                .iter()
                .all(|h| ["accept", "host", "user-agent"].contains(h)),
            "{request}"
        );
        assert!(request.contains("user-agent: installer/1.0\r\n"));
    }
}

#[test]
fn codex_takes_only_the_expected_file_out_of_the_archive() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let body = script(CODEX_TEAM, "0.9.0");
    let packed = archive(
        &[
            ("codex-aarch64-apple-darwin", &body),
            ("evil", b"evil"),
            ("other", b"other"),
        ],
        &["-s", ",^evil$,../../../evil,"],
    );
    // The trap is real: the archive does name a path outside.
    let list = folder.0.join("list.tar.gz");
    fs::write(&list, &packed).unwrap();
    let listed = system("/usr/bin/tar").arg("-tzf").arg(&list).output();
    let listed = String::from_utf8(listed.unwrap().stdout).unwrap();
    assert!(listed.contains("../../../evil"), "{listed}");
    fs::remove_file(&list).unwrap();
    maker.codex("0.9.0", &packed);

    let installed = programs.install(Program::Codex, &quiet).unwrap();

    assert_eq!(installed.version, "0.9.0");
    assert_eq!(fs::read(&installed.path).unwrap(), body);
    assert_eq!(
        names(installed.path.parent().unwrap()),
        ["codex", "codex-code-mode-host"]
    );
    assert_eq!(names(&programs.root.join("codex")), ["0.9.0"]);
    assert_eq!(names(&folder.0), ["programs"]);
    assert_eq!(state(&programs)["codex"]["sha256"], hash(&body));
}

/// Codex finds its helper only beside itself, and without it no tool works.
#[test]
fn codex_comes_with_its_helper_or_not_at_all() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let foreign = script(CLAUDE_TEAM, "0.9.0");
    let foreign = archive(&[(HELPER_FILE, &foreign)], &[]);
    maker.codex_with("0.9.0", &codex_archive("0.9.0"), &foreign);
    let failure = programs.install(Program::Codex, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Vendor, "{failure:?}");
    assert_eq!(programs.installed(Program::Codex), None);

    maker.codex("0.9.0", &codex_archive("0.9.0"));
    let steps = Mutex::new(Vec::new());
    let installed = programs
        .install(Program::Codex, &|p| steps.lock().unwrap().push(p))
        .unwrap();
    let steps = steps.into_inner().unwrap();
    assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
    assert_eq!((steps.first(), steps.last()), (Some(&0), Some(&100)));

    // An installation without it, as an earlier version made it, is completed.
    let helper = installed.path.with_file_name("codex-code-mode-host");
    fs::remove_file(&helper).unwrap();
    programs.install(Program::Codex, &quiet).unwrap();
    assert!(helper.is_file());
}

#[test]
fn an_archive_without_a_real_program_is_refused() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let content = folder.0.join("content");
    fs::create_dir(&content).unwrap();
    symlink("/bin/sh", content.join(CODEX_FILE)).unwrap();
    let linked = pack(&content, &folder.0.join("a.tar.gz"), &[]);
    for packed in [
        linked,
        archive(&[("something", b"else")], &[]),
        b"no archive".to_vec(),
    ] {
        maker.codex("0.9.0", &packed);
        let failure = programs.install(Program::Codex, &quiet).unwrap_err();
        assert_eq!(failure.kind, Kind::Provider, "{failure:?}");
        assert_eq!(programs.installed(Program::Codex), None);
        assert!(names(&programs.root.join("codex")).is_empty());
    }
}

#[test]
fn a_wrong_checksum_is_refused() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let body = claude("2.1.0");
    maker.claude_as("2.1.0", &body, &hash(b"something else"), body.len());

    let failure = programs.install(Program::Claude, &quiet).unwrap_err();

    assert_eq!(failure.kind, Kind::Checksum);
    assert_eq!(programs.installed(Program::Claude), None);
    assert!(names(&programs.root.join("claude")).is_empty());
}

#[test]
fn a_right_checksum_with_a_wrong_signature_is_refused() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let mut programs = programs(&folder, &maker);
    maker.claude("2.1.0", &claude("2.1.0"));
    programs.install(Program::Claude, &quiet).unwrap();

    // Same checksum as published, but signed by the other maker.
    maker.claude("2.2.0", &script(CODEX_TEAM, "2.2.0"));
    let failure = programs.update(Program::Claude, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Vendor);
    assert_eq!(
        programs.installed(Program::Claude).unwrap().version,
        "2.1.0"
    );
    assert_eq!(names(&programs.root.join("claude")), ["2.1.0"]);

    // The real check: a program signed by Apple, not by Anthropic, with the right checksum.
    programs.verify = signed_by;
    maker.claude("2.3.0", &fs::read("/bin/ls").unwrap());
    let failure = programs.update(Program::Claude, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Vendor, "{failure:?}");
    assert_eq!(names(&programs.root.join("claude")), ["2.1.0"]);
}

#[test]
fn the_real_signature_check_refuses_everything_but_the_team() {
    let folder = Folder::new();
    let unsigned = folder.0.join("unsigned");
    fs::write(&unsigned, claude("1.0.0")).unwrap();
    let ad_hoc = folder.0.join("ad-hoc");
    fs::copy("/bin/ls", &ad_hoc).unwrap();
    let status = Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&ad_hoc)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    for file in [&unsigned, &ad_hoc, Path::new("/bin/ls")] {
        assert!(signed_by(file, CLAUDE_TEAM).is_err(), "{}", file.display());
    }
}

#[test]
fn a_file_of_another_size_than_announced_is_refused() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let body = claude("2.1.0");
    for size in [body.len() - 1, body.len() + 1] {
        maker.claude_as("2.1.0", &body, &hash(&body), size);
        let failure = programs.install(Program::Claude, &quiet).unwrap_err();
        assert_eq!(failure.kind, Kind::Checksum, "{failure:?}");
        assert_eq!(programs.installed(Program::Claude), None);
    }
}

#[test]
fn a_broken_download_keeps_the_version_in_use() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    maker.claude("2.1.0", &claude("2.1.0"));
    programs.install(Program::Claude, &quiet).unwrap();

    let next = claude("2.2.0");
    maker.claude("2.2.0", &next);
    maker.set(
        &claude_file("2.2.0"),
        Answer {
            cut: 5,
            ..Answer::ok(&next[..next.len() - 5])
        },
    );
    let failure = programs.update(Program::Claude, &quiet).unwrap_err();

    assert_eq!(failure.kind, Kind::Offline, "{failure:?}");
    assert_eq!(
        programs.installed(Program::Claude).unwrap().version,
        "2.1.0"
    );
    assert_eq!(names(&programs.root.join("claude")), ["2.1.0"]);
}

#[test]
fn no_server_means_offline_and_an_error_page_the_provider() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let mut programs = programs(&folder, &maker);
    let failure = programs.install(Program::Claude, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Provider, "{failure:?}");

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    programs.source.claude = format!("http://{}", free.local_addr().unwrap());
    drop(free);
    let failure = programs.install(Program::Claude, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Offline, "{failure:?}");
}

#[test]
fn a_full_mac_stops_before_the_download() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let mut programs = programs(&folder, &maker);
    programs.free = |_| Some(1_000);
    let body = claude("2.1.0");
    maker.claude("2.1.0", &body);

    let failure = programs.install(Program::Claude, &quiet).unwrap_err();

    let missing = KEEP_FREE + body.len() as u64 - 1_000;
    assert_eq!(failure.kind, Kind::NoSpace { missing });
    assert!(!maker.paths().contains(&claude_file("2.1.0")));
}

#[test]
fn redirects_lead_only_to_known_hosts() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let body = claude("2.1.0");
    maker.claude("2.1.0", &body);
    maker.set("/stored", Answer::ok(body));

    let foreign = format!("http://localhost:{}/stored", maker.port);
    maker.set(&claude_file("2.1.0"), Answer::redirect(&foreign));
    let failure = programs.install(Program::Claude, &quiet).unwrap_err();
    assert_eq!(failure.kind, Kind::Provider, "{failure:?}");
    assert!(!maker.paths().contains(&"/stored".to_string()));

    maker.set(&claude_file("2.1.0"), Answer::redirect("/stored"));
    programs.install(Program::Claude, &quiet).unwrap();
}

#[test]
fn the_real_sources_are_https_only() {
    let source = Source::official();
    for url in [&source.claude, &source.codex_api, &source.codex_files] {
        assert!(url.starts_with("https://"), "{url}");
    }
    let maker = Maker::start();
    for program in Program::ALL {
        let client = source.client(program).unwrap();
        assert!(client.get(maker.url()).send().is_err());
    }
    assert!(maker.paths().is_empty());
}

#[test]
fn an_update_keeps_one_older_version_and_every_running_one() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let versions = || names(&programs.root.join("claude"));
    maker.claude("1.0.0", &claude("1.0.0"));
    let first = programs.install(Program::Claude, &quiet).unwrap();
    // A run that started through the link and lasts longer than the updates.
    let mut run = Command::new(programs.bin().join("claude"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(run.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "1.0.0\n");

    for version in ["1.1.0", "1.2.0", "1.3.0"] {
        maker.claude(version, &claude(version));
        let now = programs.update(Program::Claude, &quiet).unwrap();
        assert_eq!(now.version, version);
    }
    assert_eq!(versions(), ["1.0.0", "1.2.0", "1.3.0"]);
    assert!(first.path.is_file());
    assert_eq!(state(&programs)["claude"]["previous"], "1.2.0");

    drop(run.stdin.take());
    assert!(run.wait().unwrap().success());
    programs.clean_up();
    assert_eq!(versions(), ["1.2.0", "1.3.0"]);

    // Nothing new: nothing is loaded.
    let before = maker.paths().len();
    programs.update(Program::Claude, &quiet).unwrap();
    assert_eq!(
        maker.paths()[before..],
        ["/claude/stable", "/claude/1.3.0/manifest.json"]
    );
}

#[test]
fn clean_up_removes_halves_and_repairs_the_state() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    programs.clean_up();
    assert!(!programs.root.exists());
    for version in ["1.0.0", "1.1.0"] {
        maker.claude(version, &claude(version));
        programs.update(Program::Claude, &quiet).unwrap();
    }

    // A download that broke off, and a switch without its state.
    let part = programs.root.join("claude").join(PART);
    fs::create_dir(&part).unwrap();
    fs::write(part.join("download"), "half").unwrap();
    symlink("nowhere", programs.new_link(Program::Claude)).unwrap();
    programs.switch(Program::Claude, "1.0.0").unwrap();
    symlink("nowhere", programs.new_link(Program::Claude)).unwrap();
    programs.clean_up();

    assert_eq!(names(&programs.root.join("claude")), ["1.0.0", "1.1.0"]);
    assert_eq!(names(&programs.bin()), ["claude"]);
    let state = state(&programs);
    assert_eq!(state["claude"]["version"], "1.0.0");
    assert_eq!(state["claude"]["previous"], "1.1.0");
    assert_eq!(state["claude"]["sha256"], hash(&claude("1.0.0")));
}

#[test]
fn a_damaged_program_is_loaded_again() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    maker.claude("1.0.0", &claude("1.0.0"));
    let installed = programs.install(Program::Claude, &quiet).unwrap();
    fs::remove_file(&installed.path).unwrap();
    fs::write(&installed.path, "broken").unwrap();

    assert_eq!(
        programs.install(Program::Claude, &quiet).unwrap(),
        installed
    );

    assert_eq!(fs::read(&installed.path).unwrap(), claude("1.0.0"));
    assert_eq!(names(&programs.root.join("claude")), ["1.0.0"]);
}

#[test]
fn one_install_per_program_at_a_time() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    maker.claude("1.0.0", &claude("1.0.0"));
    maker.codex(
        "0.9.0",
        &archive(&[(CODEX_FILE, &script(CODEX_TEAM, "0.9.0"))], &[]),
    );
    let second = Mutex::new(None);
    let other = Mutex::new(None);
    programs
        .install(Program::Claude, &|percent| {
            if percent == 0 {
                programs.clean_up(); // must leave the running install alone
                let busy = programs.update(Program::Claude, &quiet);
                *second.lock().unwrap() = Some(busy.unwrap_err().kind);
                *other.lock().unwrap() = Some(programs.install(Program::Codex, &quiet));
            }
        })
        .unwrap();
    assert_eq!(second.into_inner().unwrap(), Some(Kind::Busy));
    other.into_inner().unwrap().unwrap().unwrap();
    let state = state(&programs);
    assert_eq!(state["claude"]["version"], "1.0.0");
    assert_eq!(state["codex"]["version"], "0.9.0");
}

#[test]
fn a_process_started_meanwhile_does_not_keep_the_lock() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    create_dir(&programs.root).unwrap();
    let lock = programs.lock(Program::Claude).unwrap();
    // The same open file in other hands, as between fork and exec.
    let _copy = lock.0.try_clone().unwrap();
    assert!(programs.lock(Program::Claude).is_err());
    drop(lock);
    assert!(programs.lock(Program::Claude).is_ok());
}

#[test]
fn versions_and_checksums_are_strict() {
    for good in ["2.1.352", "0.179.0", "0.180.0-alpha.3"] {
        assert_eq!(version_of(good).unwrap(), good);
    }
    for bad in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1..3",
        "../../x",
        "1.2.3/..",
        "1.2.3-",
        "1.2.3-a/b",
        "<html>",
        "v1.2.3",
    ] {
        assert!(version_of(bad).is_err(), "{bad}");
    }
    let sum = "AB".repeat(32);
    assert_eq!(checksum_of(Some(&sum)).unwrap(), "ab".repeat(32));
    for bad in [None, Some(""), Some("ab"), Some(&*"zz".repeat(32))] {
        assert_eq!(checksum_of(bad).unwrap_err().kind, Kind::Provider);
    }
}

#[test]
fn unusable_sizes_are_refused_before_the_download() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let programs = programs(&folder, &maker);
    let body = claude("1.0.0");
    for size in [0, MAX_DOWNLOAD as usize + 1] {
        maker.claude_as("1.0.0", &body, &hash(&body), size);
        let failure = programs.install(Program::Claude, &quiet).unwrap_err();
        assert_eq!(failure.kind, Kind::Provider);
    }
    assert!(!maker.paths().contains(&claude_file("1.0.0")));
}

#[test]
fn every_failure_has_a_plain_line_in_both_languages_without_raw_text() {
    let kinds = [
        Kind::Offline,
        Kind::NoSpace {
            missing: 1_200_000_000,
        },
        Kind::Checksum,
        Kind::Vendor,
        Kind::Busy,
        Kind::Provider,
        Kind::Storage,
    ];
    for kind in kinds {
        let failure = Failure::new(kind, "RAW-DETAIL-9f3");
        for program in Program::ALL {
            let (german, english) = (failure.shown(program, false), failure.shown(program, true));
            assert_ne!(german, english);
            for text in [german, english] {
                assert!(text.contains(auth::display_name(program.name())), "{text}");
                assert!(!text.contains("RAW-DETAIL"), "{text}");
            }
        }
    }
    let full = Failure::new(kinds[1], "");
    assert!(full.shown(Program::Codex, false).contains("etwa 2 GB"));
}

/// Lets `programs` load a driver of `version` from `maker`, packed like the package of npm.
fn offer_driver(programs: &mut Programs, maker: &Maker, version: &'static str) -> Vec<u8> {
    let body = script("none", version);
    let folder = Folder::new();
    let content = folder.0.join("content");
    let file = content.join(DRIVER_FILE);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, &body).unwrap();
    let package = pack(&content, &folder.0.join("a.tgz"), &[]);
    let path = format!("/npm/{version}.tgz");
    maker.set(&path, Answer::ok(package.clone()));
    programs.source.driver = Pinned {
        url: format!("{}{path}", maker.url()).leak(),
        version,
        size: package.len() as u64,
        sha256: hash(&package).leak(),
        program_sha256: hash(&body).leak(),
    };
    body
}

#[test]
fn the_driver_comes_in_the_version_of_this_file() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let mut programs = programs(&folder, &maker);
    offer_driver(&mut programs, &maker, "0.45.0");
    assert!(!programs.driver_is_current());
    programs.install(Program::Driver, &quiet).unwrap();
    assert!(programs.driver_is_current());
    let run = Command::new(programs.bin().join("agent-browser"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "0.45.0\n");

    // OrbitBot was updated and wants another one.
    offer_driver(&mut programs, &maker, "0.46.0");
    assert!(!programs.driver_is_current());
    programs.update(Program::Driver, &quiet).unwrap();
    assert!(programs.driver_is_current());
}

#[test]
fn another_driver_than_the_pinned_one_is_refused() {
    let (folder, maker) = (Folder::new(), Maker::start());
    let mut programs = programs(&folder, &maker);
    offer_driver(&mut programs, &maker, "0.45.0");
    let right = programs.source.driver;
    let other = hash(b"other").leak();
    for (pinned, kind) in [
        (
            Pinned {
                sha256: other,
                ..right
            },
            Kind::Checksum,
        ),
        (
            Pinned {
                program_sha256: other,
                ..right
            },
            Kind::Vendor,
        ),
    ] {
        programs.source.driver = pinned;
        let failure = programs.install(Program::Driver, &quiet).unwrap_err();
        assert_eq!(failure.kind, kind);
        assert_eq!(programs.installed(Program::Driver), None);
    }
}

/// Loads the real programs (450 MB) into `ORBITBOT_REAL_PROGRAMS` and asks them for their version:
/// `ORBITBOT_REAL_PROGRAMS=<folder> cargo test -p orbitbot-server --bin orbitbotd the_real_ -- --ignored --nocapture`
#[test]
#[ignore = "loads 450 MB from the makers"]
fn the_real_programs_install_and_start() {
    install_and_start(&Program::HARNESSES);
}

#[test]
#[ignore = "loads 9 MB from npm"]
fn the_real_driver_installs_and_starts() {
    install_and_start(&[Program::Driver]);
}

fn install_and_start(all: &[Program]) {
    let root = std::env::var_os("ORBITBOT_REAL_PROGRAMS").expect("ORBITBOT_REAL_PROGRAMS");
    let programs = Programs::new(root.into());
    let home = Folder::new();
    for &program in all {
        let installed = programs
            .install(program, &|p| {
                if p % 25 == 0 {
                    println!("{} {p} %", program.name());
                }
            })
            .unwrap();
        let run = Command::new(programs.bin().join(program.name()))
            .arg("--version")
            .env_clear()
            .env("HOME", &home.0)
            .env("TMPDIR", &home.0)
            .env("PATH", "/usr/bin:/bin")
            .env("DISABLE_AUTOUPDATER", "1")
            .current_dir(&home.0)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        println!("{} {}: {}", program.name(), installed.version, text.trim());
        assert!(text.contains(&installed.version), "{run:?}");
        // Another maker's team does not pass with a real signature either.
        let other = if program == Program::Claude {
            CODEX_TEAM
        } else {
            CLAUDE_TEAM
        };
        assert!(signed_by(&installed.path, other).is_err());
    }
}
