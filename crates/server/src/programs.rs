//! The programs of a server that runs straight on a Mac (ADR 38): Claude Code, Codex and the driver of
//! the Orbis' browser, loaded into OrbitBot's own folder with a pinned checksum.
//!
//! ```text
//! programs/<name>/<version>/<name>   the program, one older version stays next to it; for Codex with
//!                                    the helper it starts from its own folder
//! programs/bin/<name>                link to the version in use, switched with one rename
//! programs/state.json                version, checksum and time of the version in use
//! ```
//!
//! A file becomes executable only after its size, its SHA-256 and the maker's code signature are
//! right; `agent-browser` has no signature of a maker, so its version and checksums stand here. Every function here blocks; call them from a blocking thread, never from async code.

use crate::auth;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Names neither the user nor their setup.
const USER_AGENT: &str = "installer/1.0";
/// For connecting and for each pause between two pieces of a download, not for the whole of it.
const STALL: Duration = Duration::from_secs(60);
const MAX_ANSWER: u64 = 8 << 20;
const MAX_DOWNLOAD: u64 = 1 << 30;
const MAX_UNPACKED: u64 = 2 << 30;
/// What stays free on the Mac after an install.
const KEEP_FREE: u64 = 500_000_000;
/// An archive and its content together, as a multiple of the archive (Codex: 120 MB and 280 MB).
const UNPACKED_FACTOR: u64 = 4;
/// The driver of the browser, the version of the container (`share/deploy/sandbox/Dockerfile`).
/// Apache-2.0; only the package with the one program for this kind of Mac, no Node. A new version
/// changes all of these together: `shasum -a 256` of the package and of the program in it.
const DRIVER: Pinned = Pinned {
    url: "https://registry.npmjs.org/@agent-browser/cli-darwin-arm64/-/cli-darwin-arm64-0.45.0.tgz",
    version: "0.45.0",
    size: 9_352_726,
    sha256: "cb6e50833fe36443216e2b0a35683011ebb592d3fd103e4d0c38fb8996a14690",
    program_sha256: "bdd665cddefcc61488e0ffe383d7aee33d47b7a6b5b36dc75ae10d1e827826f7",
};
const DRIVER_FILE: &str = "package/bin/agent-browser";
/// What the maker adds to the name of a program in its release for this kind of Mac.
const CODEX_PLATFORM: &str = "-aarch64-apple-darwin";
const PART: &str = ".part";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Claude,
    Codex,
    /// Drives the browser of the Orbis (`mac_browser.rs`)
    Driver,
}

impl Program {
    /// Those an Orbi works with. The driver comes on its own when the Mac has Google Chrome.
    pub const HARNESSES: [Program; 2] = [Program::Claude, Program::Codex];
    pub const ALL: [Program; 3] = [Program::Claude, Program::Codex, Program::Driver];

    /// The name of the harness and of its command.
    pub fn name(self) -> &'static str {
        match self {
            Program::Claude => "claude",
            Program::Codex => "codex",
            Program::Driver => crate::mac_browser::COMMAND,
        }
    }

    /// The files of a version, the program itself first. Codex runs every tool through its helper, which
    /// the maker offers on its own: without it Codex answers but can do nothing.
    fn files(self) -> &'static [&'static str] {
        match self {
            Program::Claude => &["claude"],
            Program::Codex => &["codex", "codex-code-mode-host"],
            Program::Driver => &[crate::mac_browser::COMMAND],
        }
    }

    fn maker(self) -> &'static str {
        match self {
            Program::Claude => "Anthropic",
            Program::Codex => "OpenAI",
            Program::Driver => "npm",
        }
    }

    /// The maker's team at Apple, part of every signature. The driver has none.
    fn team(self) -> Option<&'static str> {
        match self {
            Program::Claude => Some("Q6L2SF6YDW"),
            Program::Codex => Some("2DC432GLL2"),
            Program::Driver => None,
        }
    }
}

/// Why a program could not be installed. The version in use stays untouched in every case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Offline,
    /// `missing` bytes more are needed, 0 when unknown.
    NoSpace {
        missing: u64,
    },
    /// Size or SHA-256 differ from what the maker published.
    Checksum,
    /// The signature is broken or belongs to somebody else.
    Vendor,
    /// The same program is being installed already.
    Busy,
    /// The maker's server answered something unexpected.
    Provider,
    /// Writing into OrbitBot's own folder failed.
    Storage,
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub kind: Kind,
    /// The raw text for the log, never for the user.
    pub detail: String,
}

impl Failure {
    fn new(kind: Kind, detail: impl ToString) -> Self {
        Self {
            kind,
            detail: detail.to_string(),
        }
    }

    /// The plain line for the user.
    pub fn shown(&self, program: Program, english: bool) -> String {
        let name = auth::display_name(program.name());
        let maker = program.maker();
        let (german, en) = match self.kind {
            Kind::Offline => (
                format!(
                    "{name} konnte nicht geladen werden. Prüf kurz das Internet und versuch es noch einmal."
                ),
                format!(
                    "{name} could not be downloaded. Check the internet briefly and try again."
                ),
            ),
            Kind::NoSpace { missing } => {
                let gb = missing.div_ceil(1_000_000_000).max(1);
                (
                    format!(
                        "Für {name} fehlt Platz auf deinem Mac. Mach etwa {gb} GB frei und versuch es noch einmal."
                    ),
                    format!(
                        "Your Mac is too full for {name}. Free up about {gb} GB and try again."
                    ),
                )
            }
            Kind::Checksum => (
                format!(
                    "{name} kam beschädigt an und wurde nicht installiert. Versuch es noch einmal."
                ),
                format!("{name} arrived damaged and was not installed. Try again."),
            ),
            Kind::Vendor => (
                format!(
                    "Die geladene Datei für {name} ist nicht von {maker} unterschrieben und wurde nicht installiert. Versuch es später noch einmal."
                ),
                format!(
                    "The downloaded file for {name} is not signed by {maker} and was not installed. Try again later."
                ),
            ),
            Kind::Busy => (
                format!("{name} wird gerade schon geladen. Warte kurz."),
                format!("{name} is being downloaded already. Wait a moment."),
            ),
            Kind::Provider => (
                format!(
                    "{maker} liefert {name} gerade nicht wie erwartet aus. Versuch es später noch einmal."
                ),
                format!("{maker} is not delivering {name} as expected right now. Try again later."),
            ),
            Kind::Storage => (
                format!(
                    "{name} konnte auf deinem Mac nicht gespeichert werden. Starte OrbitBot neu und versuch es noch einmal."
                ),
                format!("{name} could not be saved on your Mac. Restart OrbitBot and try again."),
            ),
        };
        if english { en } else { german }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        let kind = match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Kind::NoSpace { missing: 0 }
            }
            _ => Kind::Storage,
        };
        Self::new(kind, error)
    }
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        // A refused redirect is the server's doing, everything else the connection's.
        let kind = if error.is_redirect() {
            Kind::Provider
        } else {
            Kind::Offline
        };
        Self::new(kind, format!("{error:?}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// The file behind `bin/<name>`.
    pub path: PathBuf,
}

/// One entry of `state.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    version: String,
    /// Of the installed program itself, for Codex not of the archive it came in.
    sha256: String,
    installed_at: i64,
    /// The one older version that stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<String>,
}

/// A version that is fixed in this file.
#[derive(Clone, Copy)]
struct Pinned {
    url: &'static str,
    version: &'static str,
    size: u64,
    /// Of the package
    sha256: &'static str,
    /// Of the program in it
    program_sha256: &'static str,
}

/// Where the programs come from. Only the tests can build another one than `official`.
struct Source {
    claude: String,
    codex_api: String,
    codex_files: String,
    claude_hosts: &'static [&'static str],
    codex_hosts: &'static [&'static str],
    driver: Pinned,
    driver_hosts: &'static [&'static str],
    https_only: bool,
}

impl Source {
    fn official() -> Self {
        Self {
            claude: "https://downloads.claude.ai/claude-code-releases".into(),
            codex_api: "https://api.github.com/repos/openai/codex/releases/latest".into(),
            codex_files: "https://github.com/openai/codex/releases/download".into(),
            claude_hosts: &["downloads.claude.ai"],
            // GitHub hands its release files over to one of the two storage hosts.
            codex_hosts: &[
                "api.github.com",
                "github.com",
                "release-assets.githubusercontent.com",
                "objects.githubusercontent.com",
            ],
            driver: DRIVER,
            driver_hosts: &["registry.npmjs.org"],
            https_only: true,
        }
    }

    fn client(&self, program: Program) -> Result<reqwest::blocking::Client, Failure> {
        let hosts = match program {
            Program::Claude => self.claude_hosts,
            Program::Codex => self.codex_hosts,
            Program::Driver => self.driver_hosts,
        };
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            let known = attempt.url().host_str().is_some_and(|h| hosts.contains(&h));
            if known && attempt.previous().len() <= 5 {
                attempt.follow()
            } else {
                attempt.error("redirect refused")
            }
        });
        Ok(reqwest::blocking::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(STALL)
            .connect_timeout(STALL)
            .https_only(self.https_only)
            .referer(false)
            .redirect(redirects)
            .build()?)
    }

    /// The newest version the maker recommends to everybody.
    fn latest(
        &self,
        client: &reqwest::blocking::Client,
        program: Program,
    ) -> Result<Release, Failure> {
        let (version, files) = match program {
            Program::Claude => {
                let answer = fetch(client, &format!("{}/stable", self.claude))?;
                let version = version_of(String::from_utf8_lossy(&answer).trim())?;
                let base = format!("{}/{version}", self.claude);
                let manifest = fetch_json(client, &format!("{base}/manifest.json"))?;
                let file = &manifest["platforms"]["darwin-arm64"];
                let program = Download {
                    name: "claude",
                    url: format!("{base}/darwin-arm64/claude"),
                    size: file["size"].as_u64().unwrap_or(0),
                    sha256: checksum_of(file["checksum"].as_str())?,
                    member: None,
                };
                (version, vec![program])
            }
            Program::Codex => {
                let answer = fetch_json(client, &self.codex_api)?;
                let tag = answer["tag_name"].as_str().unwrap_or("");
                let version = version_of(tag.strip_prefix("rust-v").unwrap_or(""))?;
                let file = |&name: &&'static str| {
                    let archive = format!("{name}{CODEX_PLATFORM}.tar.gz");
                    let file = answer["assets"]
                        .as_array()
                        .and_then(|all| all.iter().find(|a| a["name"] == archive.as_str()))
                        .ok_or_else(|| {
                            Failure::new(Kind::Provider, format!("no {archive} in {tag}"))
                        })?;
                    let digest = file["digest"].as_str();
                    Ok(Download {
                        name,
                        url: format!("{}/{tag}/{archive}", self.codex_files),
                        size: file["size"].as_u64().unwrap_or(0),
                        sha256: checksum_of(digest.and_then(|d| d.strip_prefix("sha256:")))?,
                        member: Some(format!("{name}{CODEX_PLATFORM}")),
                    })
                };
                let files = program.files().iter().map(file);
                (version, files.collect::<Result<_, Failure>>()?)
            }
            Program::Driver => {
                let file = Download {
                    name: program.name(),
                    url: self.driver.url.into(),
                    size: self.driver.size,
                    sha256: checksum_of(Some(self.driver.sha256))?,
                    member: Some(DRIVER_FILE.into()),
                };
                (version_of(self.driver.version)?, vec![file])
            }
        };
        for file in &files {
            if file.size == 0 || file.size > MAX_DOWNLOAD {
                return Err(Failure::new(
                    Kind::Provider,
                    format!("size {} of {}", file.size, file.url),
                ));
            }
        }
        Ok(Release { version, files })
    }
}

struct Release {
    version: String,
    /// In the order of `Program::files`
    files: Vec<Download>,
}

struct Download {
    /// What it is called once it is installed
    name: &'static str,
    url: String,
    size: u64,
    sha256: String,
    /// The program in the archive; `None`: the download is the program.
    member: Option<String>,
}

impl Release {
    fn space(&self) -> u64 {
        let space = |file: &Download| match file.member {
            Some(_) => file.size * UNPACKED_FACTOR,
            None => file.size,
        };
        self.files.iter().map(space).sum::<u64>() + KEEP_FREE
    }
}

/// Checks that the file is intact and signed by this team.
type Verify = fn(&Path, &str) -> Result<(), String>;

pub struct Programs {
    root: PathBuf,
    source: Source,
    verify: Verify,
    free: fn(&Path) -> Option<u64>,
}

impl Programs {
    /// `root` is the programs folder; it is created with the first install.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            source: Source::official(),
            verify: signed_by,
            free: free_space,
        }
    }

    /// The folder for the `PATH` of the Orbis.
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// The version in use. The link decides, not `state.json`. Reads two directory entries only.
    pub fn installed(&self, program: Program) -> Option<Installed> {
        let name = program.name();
        let target = fs::read_link(self.bin().join(name)).ok()?;
        let version = target
            .to_str()?
            .strip_prefix(&format!("../{name}/"))?
            .strip_suffix(&format!("/{name}"))
            .and_then(|v| version_of(v).ok())?;
        let path = self.file(program, &version);
        path.is_file().then_some(Installed { version, path })
    }

    /// Loads the program unless an intact version is there. `progress` gets the percentage of the
    /// download, each value once.
    pub fn install(&self, program: Program, progress: &dyn Fn(u8)) -> Result<Installed, Failure> {
        self.run(program, progress, false)
    }

    /// Loads the newest version unless it is in use already. Runs of the Orbis go on: they keep the
    /// version they started with.
    pub fn update(&self, program: Program, progress: &dyn Fn(u8)) -> Result<Installed, Failure> {
        self.run(program, progress, true)
    }

    /// For the start of the server: removes what an interrupted install left behind and old versions
    /// that were still running at the last update.
    pub fn clean_up(&self) {
        if !self.root.is_dir() {
            return;
        }
        for program in Program::ALL {
            let Ok(_lock) = self.lock(program) else {
                continue;
            };
            remove(&self.folder(program).join(PART));
            remove(&self.new_link(program));
            // The server ended between switching the link and writing the state.
            if let Some(now) = self.installed(program)
                && self.record(program).version != now.version
                && let Ok(sum) = sha256(&now.path)
            {
                let _ = self.write_record(program, &now.version, sum);
            }
            self.prune(program);
        }
    }

    fn run(
        &self,
        program: Program,
        progress: &dyn Fn(u8),
        newest: bool,
    ) -> Result<Installed, Failure> {
        create_dir(&self.root)?;
        let _lock = self.lock(program)?;
        // A damaged version counts as missing, so installing again repairs it.
        let current = self.installed(program).filter(|i| self.intact(program, i));
        if !newest && let Some(current) = current {
            return Ok(current);
        }
        let client = self.source.client(program)?;
        let release = self.source.latest(&client, program)?;
        if let Some(current) = current
            && current.version == release.version
        {
            return Ok(current);
        }
        let part = self.folder(program).join(PART);
        remove(&part);
        create_dir(&part)?;
        let result = self.load(&client, program, &release, &part, progress);
        remove(&part);
        result?;
        self.prune(program);
        self.installed(program)
            .ok_or_else(|| Failure::new(Kind::Storage, "the link is missing after the install"))
    }

    fn intact(&self, program: Program, installed: &Installed) -> bool {
        program.files().iter().all(|name| {
            let file = installed.path.with_file_name(name);
            self.genuine(program, &file).is_ok()
        })
    }

    fn load(
        &self,
        client: &reqwest::blocking::Client,
        program: Program,
        release: &Release,
        part: &Path,
        progress: &dyn Fn(u8),
    ) -> Result<(), Failure> {
        let missing = (self.free)(&self.root).map_or(0, |f| release.space().saturating_sub(f));
        if missing > 0 {
            return Err(Failure::new(
                Kind::NoSpace { missing },
                format!("{missing} bytes missing"),
            ));
        }
        let ready = part.join("ready");
        create_dir(&ready)?;
        let mut progress = Progress::new(release, progress);
        for file in &release.files {
            self.load_file(client, program, file, part, &ready, &mut progress)?;
        }
        let sum = sha256(&ready.join(program.name()))?;

        let target = self.folder(program).join(&release.version);
        if target.symlink_metadata().is_ok() {
            // Damaged, or left over from a rollback. Moved aside, as it may still run.
            let aside = format!(".old-{}", chrono::Utc::now().timestamp_micros());
            fs::rename(&target, self.folder(program).join(aside))?;
        }
        fs::rename(&ready, &target)?;
        self.switch(program, &release.version)?;
        self.write_record(program, &release.version, sum)
    }

    /// The program really comes from its maker: by signature, or by the checksum in this file.
    fn genuine(&self, program: Program, file: &Path) -> Result<(), String> {
        if let Some(team) = program.team() {
            return (self.verify)(file, team);
        }
        let sum = sha256(file).map_err(|e| e.detail)?;
        if sum == self.source.driver.program_sha256 {
            Ok(())
        } else {
            Err(format!("SHA-256 {sum} of {}", program.name()))
        }
    }

    /// The driver is there in the version of this file. Looks at the link only.
    pub fn driver_is_current(&self) -> bool {
        self.installed(Program::Driver)
            .is_some_and(|i| i.version == self.source.driver.version)
    }

    /// Loads one file into the folder `ready`. It can be started only once all its checks passed.
    fn load_file(
        &self,
        client: &reqwest::blocking::Client,
        program: Program,
        file: &Download,
        part: &Path,
        ready: &Path,
        progress: &mut Progress<'_>,
    ) -> Result<(), Failure> {
        let loaded = part.join("download");
        download(client, file, &loaded, progress)?;
        let sum = sha256(&loaded)?;
        if sum != file.sha256 {
            return Err(Failure::new(
                Kind::Checksum,
                format!("SHA-256 {sum} of {} instead of {}", file.name, file.sha256),
            ));
        }
        let to = ready.join(file.name);
        if let Some(member) = &file.member {
            unpack(&loaded, member, &to)?;
            remove(&loaded);
        } else {
            fs::rename(&loaded, &to)?;
        }
        self.genuine(program, &to)
            .map_err(|e| Failure::new(Kind::Vendor, e))?;
        // Nothing before this line could be started.
        fs::set_permissions(&to, fs::Permissions::from_mode(0o500))?;
        Ok(File::open(&to)?.sync_all()?)
    }

    fn switch(&self, program: Program, version: &str) -> Result<(), Failure> {
        let name = program.name();
        create_dir(&self.bin())?;
        let new = self.new_link(program);
        remove(&new);
        // Relative, so the whole folder can move.
        symlink(format!("../{name}/{version}/{name}"), &new)?;
        Ok(fs::rename(&new, self.bin().join(name))?)
    }

    /// Deletes every version except the one in use, the one before it and those still running.
    fn prune(&self, program: Program) {
        let record = self.record(program);
        let current = self.installed(program).map(|i| i.version);
        let keep = [current, Some(record.version), record.previous];
        let Ok(entries) = fs::read_dir(self.folder(program)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if keep.iter().flatten().any(|k| name == k.as_str()) {
                continue;
            }
            let file = entry.path().join(program.name());
            if !file.exists() || !running(&file) {
                remove(&entry.path());
            }
        }
    }

    fn folder(&self, program: Program) -> PathBuf {
        self.root.join(program.name())
    }

    fn file(&self, program: Program, version: &str) -> PathBuf {
        self.folder(program).join(version).join(program.name())
    }

    fn new_link(&self, program: Program) -> PathBuf {
        self.bin().join(format!(".{}.new", program.name()))
    }

    /// One install per program at a time, also across two servers. The system releases the lock when
    /// the server ends, however that happens.
    fn lock(&self, program: Program) -> Result<Lock, Failure> {
        let file = self.lock_file(program.name())?;
        match file.try_lock() {
            Ok(()) => Ok(Lock(file)),
            Err(TryLockError::WouldBlock) => Err(Failure::new(Kind::Busy, "locked")),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    fn lock_file(&self, name: &str) -> io::Result<File> {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.root.join(format!(".{name}.lock")))
    }

    /// A missing or unreadable file counts as empty: the links know the versions.
    fn records(&self) -> BTreeMap<String, Record> {
        fs::read(self.root.join("state.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn record(&self, program: Program) -> Record {
        self.records().remove(program.name()).unwrap_or_default()
    }

    fn write_record(&self, program: Program, version: &str, sha256: String) -> Result<(), Failure> {
        // Both programs share the file and may finish at the same time.
        let file = self.lock_file("state")?;
        file.lock()?;
        let _lock = Lock(file);
        let mut records = self.records();
        let old = records.remove(program.name()).unwrap_or_default();
        let previous = if old.version == version {
            old.previous
        } else {
            Some(old.version).filter(|v| !v.is_empty())
        };
        records.insert(
            program.name().to_string(),
            Record {
                version: version.to_string(),
                sha256,
                installed_at: crate::db::now(),
                previous,
            },
        );
        let new = self.root.join(".state.json.new");
        fs::write(
            &new,
            serde_json::to_vec_pretty(&records).map_err(io::Error::from)?,
        )?;
        Ok(fs::rename(&new, self.root.join("state.json"))?)
    }
}

/// A held file lock. Closing the file is not enough: a process the server starts at that moment holds a
/// copy of it until its own program begins, and the lock would stay with that copy.
struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// A version is part of paths and addresses, so only `1.2.3` and `1.2.3-beta.4` pass.
fn version_of(text: &str) -> Result<String, Failure> {
    let (core, suffix) = text.split_once('-').unwrap_or((text, "0"));
    let numbers: Vec<&str> = core.split('.').collect();
    let valid = text.len() <= 40
        && numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && !suffix.is_empty()
        && suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if valid {
        Ok(text.to_string())
    } else {
        let start: String = text.chars().take(60).collect();
        Err(Failure::new(
            Kind::Provider,
            format!("not a version: {start:?}"),
        ))
    }
}

fn checksum_of(text: Option<&str>) -> Result<String, Failure> {
    text.filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| Failure::new(Kind::Provider, "no SHA-256 published"))
}

fn get(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Result<reqwest::blocking::Response, Failure> {
    let response = client.get(url).send()?;
    if response.status() == reqwest::StatusCode::OK {
        Ok(response)
    } else {
        Err(Failure::new(
            Kind::Provider,
            format!("{} from {url}", response.status()),
        ))
    }
}

fn fetch(client: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>, Failure> {
    let mut answer = Vec::new();
    get(client, url)?
        .take(MAX_ANSWER + 1)
        .read_to_end(&mut answer)
        .map_err(|e| Failure::new(Kind::Offline, e))?;
    if answer.len() as u64 > MAX_ANSWER {
        return Err(Failure::new(
            Kind::Provider,
            format!("answer too long: {url}"),
        ));
    }
    Ok(answer)
}

fn fetch_json(client: &reqwest::blocking::Client, url: &str) -> Result<Value, Failure> {
    serde_json::from_slice(&fetch(client, url)?)
        .map_err(|e| Failure::new(Kind::Provider, format!("{url}: {e}")))
}

/// The percentage over all files of a release, each value once.
struct Progress<'a> {
    show: &'a dyn Fn(u8),
    total: u64,
    done: u64,
    shown: Option<u8>,
}

impl<'a> Progress<'a> {
    fn new(release: &Release, show: &'a dyn Fn(u8)) -> Self {
        let total = release.files.iter().map(|file| file.size).sum();
        Progress {
            show,
            total,
            done: 0,
            shown: None,
        }
    }

    fn add(&mut self, bytes: u64) {
        self.done += bytes;
        // At most 100: no file gives more than its size.
        let percent = (self.done * 100 / self.total) as u8;
        if self.shown != Some(percent) {
            self.shown = Some(percent);
            (self.show)(percent);
        }
    }
}

/// Writes exactly the announced number of bytes, never more.
fn download(
    client: &reqwest::blocking::Client,
    release: &Download,
    to: &Path,
    progress: &mut Progress<'_>,
) -> Result<(), Failure> {
    let mut response = get(client, &release.url)?;
    let mut file = create_file(to)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut done = 0;
    progress.add(0);
    loop {
        let read = match response.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Failure::new(Kind::Offline, format!("{e:?}"))),
        };
        done += read as u64;
        if done > release.size {
            break;
        }
        file.write_all(&buffer[..read])?;
        progress.add(read as u64);
    }
    if done == release.size {
        Ok(())
    } else {
        Err(Failure::new(
            Kind::Checksum,
            format!("{done} bytes instead of {}", release.size),
        ))
    }
}

/// Takes the one file out of the archive. `tar` writes it to its output instead of the disk, so no
/// path or link in the archive can lead anywhere.
fn unpack(archive: &Path, member: &str, to: &Path) -> Result<(), Failure> {
    let mut file = create_file(to)?;
    let mut tar = system("/usr/bin/tar")
        .arg("-xzOf")
        .arg(archive)
        .arg(member)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let copied = match tar.stdout.take() {
        Some(out) => io::copy(&mut out.take(MAX_UNPACKED + 1), &mut file),
        None => Err(io::Error::other("tar has no output")),
    };
    if !matches!(copied, Ok(size) if size <= MAX_UNPACKED) {
        let _ = tar.kill();
    }
    let status = tar.wait()?;
    let size = copied?;
    if status.success() && (1..=MAX_UNPACKED).contains(&size) {
        Ok(())
    } else {
        Err(Failure::new(
            Kind::Provider,
            format!("{member} not usable in the archive: {status}, {size} bytes"),
        ))
    }
}

/// The SHA-256 of a file with the system's own tool; no crate of the server brings it.
fn sha256(file: &Path) -> Result<String, Failure> {
    let output = system("/usr/bin/shasum")
        .args(["-a", "256"])
        .stdin(File::open(file)?)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    checksum_of(text.split_whitespace().next())
        .map_err(|_| Failure::new(Kind::Storage, "shasum gave no SHA-256"))
}

/// Intact, signed with a Developer ID that Apple issued, and issued to exactly this team.
fn signed_by(file: &Path, team: &str) -> Result<(), String> {
    let requirement = format!(
        "=anchor apple generic \
         and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
         and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
         and certificate leaf[subject.OU] = \"{team}\""
    );
    let output = system("/usr/bin/codesign")
        .args(["--verify", "--strict", "-R", &requirement])
        .arg(file)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Free bytes on the volume of `path`. Unknown is no reason to stop: a full disk shows while writing.
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    let output = system("/bin/df").arg("-Pk").arg(path).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let kib: u64 = text
        .lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

/// Whether a process still has the file open or runs it. In doubt it does.
fn running(file: &Path) -> bool {
    let output = system("/usr/sbin/lsof")
        .args(["-w", "-t", "--"])
        .arg(file)
        .output();
    // Only this answer means "nobody": exit code 1 without any text.
    !output.is_ok_and(|o| o.status.code() == Some(1) && o.stdout.is_empty() && o.stderr.is_empty())
}

/// A tool of the system without the server's environment.
fn system(tool: &str) -> Command {
    let mut command = Command::new(tool);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null());
    command
}

fn create_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

fn create_file(path: &Path) -> io::Result<File> {
    File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
}

/// Removes a file, a link (not its target) or a folder. What cannot be removed now goes with the next
/// `clean_up`.
fn remove(path: &Path) {
    let _ = match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => Ok(()),
    };
}

// The tools the module calls (codesign, lsof) are those of macOS.
#[cfg(all(test, target_os = "macos"))]
pub(crate) mod tests;
