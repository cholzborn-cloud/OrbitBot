//! The speech models a user can add to this Mac for dictation: what there is, the download, the files.
//! Nothing is loaded without a click. Each file has a fixed address (a commit, not a branch), a fixed size and
//! a SHA-256; it only gets its real name after the check. The recognition itself runs in `speech_worker.rs`.

use crate::lang::t;
use crate::{host, provision, speech_worker, update};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const HOST: &str = "https://huggingface.co";
/// Left free on the Mac after a download.
const RESERVE: u64 = 1_000_000_000;
/// Tries in a row that bring nothing new before the user is asked.
const TRIES: u32 = 4;
/// The free space is looked at again after so many bytes: something else may fill the Mac, too.
const LOOK: u64 = 50_000_000;
/// The licences by name and address, both name the makers on the page.
const CC_BY: (&str, &str) = ("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/");
const APACHE: (&str, &str) = ("Apache 2.0", "https://www.apache.org/licenses/LICENSE-2.0");

#[derive(Debug)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    by: &'static str,
    /// Whose model it was trained from.
    base: Option<&'static str>,
    license: (&'static str, &'static str),
    /// `owner/name` on Hugging Face.
    repo: &'static str,
    commit: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
    /// It hears by itself which language is spoken; otherwise it is told the language of the app.
    pub finds_language: bool,
    /// Seconds it hears at once; longer recordings are cut at a pause. `None`: it does that by itself.
    pub longest: Option<usize>,
}

/// GGUF files by handy-computer for transcribe.cpp, all `Q8_0`. Parakeet TDT 0.6B v3 is left out on purpose:
/// Parakeet Ultra is the same model trained further, as large, with the same languages and fewer mistakes.
pub static MODELS: [Model; 3] = [
    Model {
        id: "parakeet-ultra",
        name: "Parakeet Ultra",
        by: "Moondream",
        base: Some("NVIDIA"),
        license: CC_BY,
        repo: "handy-computer/parakeet-ultra-gguf",
        commit: "a1539be1b849ea7463b88343e5277b373d0c4ea9",
        file: "parakeet-ultra-Q8_0.gguf",
        size: 740_363_168,
        sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
        finds_language: true,
        longest: None,
    },
    Model {
        id: "canary-180m-flash",
        name: "Canary 180M Flash",
        by: "NVIDIA",
        base: None,
        license: CC_BY,
        repo: "handy-computer/canary-180m-flash-gguf",
        commit: "8b01fc77ac169a0a05c5c0332bbfe54acf65c26f",
        file: "canary-180m-flash-Q8_0.gguf",
        size: 218_447_648,
        sha256: "f942ab746040b531a29ab78ca3afc8dc9564efd8e4c942b5541e53644be9c408",
        finds_language: false,
        longest: Some(30),
    },
    Model {
        id: "cohere-transcribe-2",
        name: "Cohere Transcribe 2.0",
        by: "Cohere",
        base: None,
        license: APACHE,
        repo: "handy-computer/cohere-transcribe-2.0-gguf",
        commit: "c5ee570b152bafdede71a08da15a10526d889209",
        file: "cohere-transcribe-2.0-Q8_0.gguf",
        size: 2_352_361_856,
        sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
        finds_language: true,
        longest: None,
    },
];

/// The model with this id; none on a Mac without an Apple chip, where they would be too slow.
pub fn find(id: &str) -> Option<&'static Model> {
    MODELS
        .iter()
        .find(|model| speech_worker::HERE && model.id == id)
}

impl Model {
    fn text(&self) -> &'static str {
        match self.id {
            "parakeet-ultra" => t(
                "Schnell und genau. Erkennt die gesprochene Sprache selbst.",
                "Fast and accurate. Recognises the spoken language by itself.",
            ),
            "canary-180m-flash" => t(
                "Klein und sehr schnell, macht aber mehr Fehler. Schreibt in der Sprache der App.",
                "Small and very fast, but makes more mistakes. Writes in the language of the app.",
            ),
            _ => t(
                "Am genauesten, aber groß und langsamer. Für Macs mit mindestens 16\u{a0}GB Speicher.",
                "The most accurate, but large and slower. For Macs with at least 16\u{a0}GB of memory.",
            ),
        }
    }

    fn languages(&self) -> &'static str {
        match self.id {
            "parakeet-ultra" => t("25 Sprachen", "25 languages"),
            // It also knows French and Spanish, but is told the language of the app.
            "canary-180m-flash" => t("Deutsch und Englisch", "German and English"),
            _ => t("14 Sprachen", "14 languages"),
        }
    }
}

/// Where the models lie: `speech-models` in the folder of the app.
pub struct Store {
    folder: PathBuf,
    /// Another address than [`HOST`] only in tests.
    host: String,
}

enum Phase {
    Loading,
    Checking,
    /// Why the last try ended.
    Failed(String),
}

struct Load {
    phase: Phase,
    loaded: u64,
    stop: bool,
    curl: Option<Child>,
}

/// The downloads of this run of the app, by file.
static LOADS: Mutex<Option<HashMap<PathBuf, Load>>> = Mutex::new(None);

fn with_loads<T>(act: impl FnOnce(&mut HashMap<PathBuf, Load>) -> T) -> T {
    let mut loads = LOADS.lock().unwrap_or_else(|e| e.into_inner());
    act(loads.get_or_insert_default())
}

fn size_of(file: &Path) -> Option<u64> {
    fs::symlink_metadata(file)
        .ok()
        .filter(|file| file.is_file())
        .map(|file| file.len())
}

fn gone(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

fn memory() -> u64 {
    static MEMORY: OnceLock<u64> = OnceLock::new();
    *MEMORY.get_or_init(|| {
        std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
            .unwrap_or(0)
    })
}

/// The model that suits a Mac: Parakeet Ultra from 8 GB of memory, else or without the room for it the small one.
/// `None`: not even that fits, Apple's recognition stays.
fn recommend(memory: u64, fits: impl Fn(&Model) -> bool) -> Option<&'static str> {
    let [ultra, small, _] = &MODELS;
    if memory >= 8 << 30 && fits(ultra) {
        Some(ultra.id)
    } else {
        fits(small).then_some(small.id)
    }
}

impl Store {
    pub fn new(app: &Path) -> Self {
        Self {
            folder: app.join("speech-models"),
            host: HOST.into(),
        }
    }

    fn file(&self, model: &Model) -> PathBuf {
        self.folder.join(model.file)
    }

    fn part(&self, model: &Model) -> PathBuf {
        self.folder.join(format!("{}.part", model.file))
    }

    /// The checked file of the model, if it is there.
    pub fn ready(&self, model: &Model) -> Option<PathBuf> {
        let file = self.file(model);
        (size_of(&file) == Some(model.size)).then_some(file)
    }

    /// Every model for the page; `active` is the id of the one in use.
    pub fn list(&self, active: &str) -> Value {
        if !speech_worker::HERE {
            return json!([]);
        }
        let home = self.folder.parent().unwrap_or(&self.folder);
        // Unknown space stops nothing here: the download checks again.
        let free = host::free_space(home).unwrap_or(u64::MAX);
        let seen: Vec<_> = MODELS
            .iter()
            .map(|model| {
                let (state, loaded, error) = self.state(model);
                let fits = state == "ready" || free >= model.size.saturating_sub(loaded) + RESERVE;
                (model, state, loaded, error, fits)
            })
            .collect();
        let best = recommend(memory(), |model| {
            seen.iter()
                .any(|(other, _, _, _, fits)| other.id == model.id && *fits)
        });
        seen.iter()
            .map(|(model, state, loaded, error, fits)| {
                json!({
                    "id": model.id, "name": model.name, "by": model.by, "base": model.base,
                    "license": model.license.0, "licenseUrl": model.license.1,
                    "url": format!("{HOST}/{}", model.repo), "size": model.size,
                    "languages": model.languages(), "text": model.text(),
                    "state": state, "loaded": loaded, "error": error, "free": free, "fits": fits,
                    "active": *state == "ready" && model.id == active,
                    "recommended": best == Some(model.id),
                })
            })
            .collect()
    }

    fn state(&self, model: &Model) -> (&'static str, u64, Option<String>) {
        if self.ready(model).is_some() {
            return ("ready", model.size, None);
        }
        let part = size_of(&self.part(model)).unwrap_or(0).min(model.size);
        with_loads(|loads| match loads.get(&self.file(model)) {
            Some(load) => match &load.phase {
                Phase::Loading => ("loading", load.loaded.min(model.size), None),
                Phase::Checking => ("checking", model.size, None),
                Phase::Failed(why) => ("error", part, Some(why.clone())),
            },
            None if part > 0 => ("paused", part, None),
            None => ("absent", 0, None),
        })
    }

    /// Claims the download, so that a second click starts no second one. Then [`Store::load`].
    pub fn claim(&self, model: &Model) -> bool {
        with_loads(|loads| {
            let file = self.file(model);
            if loads
                .get(&file)
                .is_some_and(|load| !matches!(load.phase, Phase::Failed(_)))
            {
                return false;
            }
            let load = Load {
                phase: Phase::Loading,
                loaded: size_of(&self.part(model)).unwrap_or(0),
                stop: false,
                curl: None,
            };
            loads.insert(file, load);
            true
        })
    }

    /// Loads the claimed model, or what is missing of it. Takes minutes. `true`: it is there and checked;
    /// `false`: stopped or failed, [`Store::list`] says which.
    pub fn load(&self, model: &Model) -> bool {
        let result = self.fetch(model);
        with_loads(|loads| {
            let file = self.file(model);
            match result {
                Err(why) => {
                    if let Some(load) = loads.get_mut(&file) {
                        load.phase = Phase::Failed(why);
                    }
                    false
                }
                Ok(done) => {
                    loads.remove(&file);
                    done
                }
            }
        })
    }

    /// Stops the download and waits until it has: the answer to the page is the new state, and "Resume" works at once.
    pub fn cancel(&self, model: &Model) {
        let file = self.file(model);
        with_loads(|loads| {
            if let Some(load) = loads.get_mut(&file) {
                load.stop = true;
                if let Some(curl) = &mut load.curl {
                    let _ = curl.kill();
                }
            }
        });
        let running = || {
            with_loads(|loads| {
                loads
                    .get(&file)
                    .is_some_and(|load| matches!(load.phase, Phase::Loading))
            })
        };
        for _ in 0..250 {
            if !running() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn stopped(&self, model: &Model) -> bool {
        with_loads(|loads| loads.get(&self.file(model)).is_none_or(|load| load.stop))
    }

    /// Deletes the model, or the part that was loaded of it.
    pub fn remove(&self, model: &Model) -> Result<(), String> {
        let file = self.file(model);
        let running = with_loads(|loads| match loads.get(&file) {
            Some(load) if !matches!(load.phase, Phase::Failed(_)) => true,
            _ => {
                loads.remove(&file);
                false
            }
        });
        if running {
            return Err(t(
                "Das Modell wird gerade geladen. Brich das zuerst ab.",
                "The model is loading. Cancel that first.",
            )
            .into());
        }
        speech_worker::stop(Some(&file));
        gone(&file)?;
        gone(&self.part(model))
    }

    fn fetch(&self, model: &Model) -> Result<bool, String> {
        let (file, part) = (self.file(model), self.part(model));
        if self.ready(model).is_some() {
            return Ok(true);
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)
            .map_err(|e| e.to_string())?;
        // Something of another size under the real name is not ours to use.
        gone(&file)?;
        if size_of(&part).is_none_or(|size| size > model.size) {
            gone(&part)?;
        }
        let have = size_of(&part).unwrap_or(0);
        if host::free_space(&self.folder).is_some_and(|free| free < model.size - have + RESERVE) {
            return Err(no_room());
        }
        let mut idle = 0;
        loop {
            let before = size_of(&part).unwrap_or(0);
            if before == model.size {
                break;
            }
            let Some(code) = self.piece(model, &part, before)? else {
                return Ok(false);
            };
            let now = size_of(&part).unwrap_or(0);
            if now == model.size {
                break;
            }
            idle = if now > before { 0 } else { idle + 1 };
            if idle == TRIES {
                // 22: an answer, but not the file.
                return Err(if code == 22 { refused() } else { offline() });
            }
            for _ in 0..idle * 10 {
                if self.stopped(model) {
                    return Ok(false);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        with_loads(|loads| {
            if let Some(load) = loads.get_mut(&file) {
                load.phase = Phase::Checking;
            }
        });
        if provision::checksum(&part)? != model.sha256 {
            // Going on from here would never end well.
            gone(&part)?;
            return Err(damaged());
        }
        fs::rename(&part, &file).map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// One run of curl, from byte `from` on, and its exit code. `None`: the user stopped it. The app writes the file itself, so a
    /// curl that outlives the app has nobody to give its bytes to and ends.
    fn piece(&self, model: &Model, part: &Path, from: u64) -> Result<Option<i32>, String> {
        let url = format!(
            "{}/{}/resolve/{}/{}",
            self.host, model.repo, model.commit, model.file
        );
        let key = self.file(model);
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(part)
            .map_err(|e| e.to_string())?;
        let started = with_loads(|loads| {
            let load = loads.get_mut(&key).filter(|load| !load.stop)?;
            let mut child = match update::curl(&url)
                .args(["-f", "--speed-limit", "1", "--speed-time", "60"])
                .args(["-C", &from.to_string()])
                .arg(&url)
                .stdout(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(error) => return Some(Err(error.to_string())),
            };
            let out = child.stdout.take();
            load.curl = Some(child);
            out.map(Ok)
        });
        let Some(out) = started else {
            return Ok(None);
        };
        let mut out = out?;
        let (mut at, mut looked, mut buffer) = (from, from, vec![0; 256 * 1024]);
        let copied = loop {
            let count = match out.read(&mut buffer) {
                Ok(0) | Err(_) => break Ok(()),
                Ok(count) => count,
            };
            if at + count as u64 > model.size {
                break Err(damaged());
            }
            if at - looked >= LOOK {
                looked = at;
                if host::free_space(&self.folder).is_some_and(|free| free < RESERVE) {
                    break Err(no_room());
                }
            }
            if let Err(error) = file.write_all(&buffer[..count]) {
                // 28: ENOSPC.
                break Err(if error.raw_os_error() == Some(28) {
                    no_room()
                } else {
                    error.to_string()
                });
            }
            at += count as u64;
            with_loads(|loads| {
                if let Some(load) = loads.get_mut(&key) {
                    load.loaded = at;
                }
            });
        };
        drop(out);
        let (curl, stopped) = with_loads(|loads| {
            loads
                .get_mut(&key)
                .map_or((None, true), |load| (load.curl.take(), load.stop))
        });
        let mut code = 0;
        if let Some(mut curl) = curl {
            if copied.is_err() {
                let _ = curl.kill();
            }
            code = curl.wait().ok().and_then(|end| end.code()).unwrap_or(0);
        }
        if copied == Err(damaged()) {
            let _ = gone(part);
        }
        copied.map(|()| (!stopped).then_some(code))
    }
}

fn no_room() -> String {
    t(
        "Auf dem Mac ist zu wenig Platz für dieses Modell.",
        "There is too little space on the Mac for this model.",
    )
    .into()
}

fn offline() -> String {
    t(
        "Die Verbindung ist abgebrochen. Das Geladene bleibt erhalten.",
        "The connection was lost. What was downloaded is kept.",
    )
    .into()
}

fn refused() -> String {
    t(
        "Hugging Face gibt das Modell gerade nicht heraus. Versuch es später noch einmal.",
        "Hugging Face does not hand out the model right now. Try again later.",
    )
    .into()
}

fn damaged() -> String {
    t(
        "Die geladene Datei ist nicht die richtige. Sie wurde gelöscht.",
        "The downloaded file is not the right one. It was deleted.",
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("orbitbot-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A model of 300,000 bytes with the right or a wrong checksum.
    fn model(body: &[u8], right: bool) -> Model {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::SeqCst);
        let file =
            std::env::temp_dir().join(format!("orbitbot-sum-{}-{number}", std::process::id()));
        fs::write(&file, body).unwrap();
        let sum: &'static str = provision::checksum(&file).unwrap().leak();
        let _ = fs::remove_file(&file);
        Model {
            file: "small.gguf",
            size: body.len() as u64,
            sha256: if right { sum } else { "00" },
            ..MODELS[0]
        }
    }

    fn body() -> Vec<u8> {
        (0..300_000u32).map(|n| (n % 251) as u8).collect()
    }

    /// Serves `body` with ranges. The first `cuts` answers break off after 100,000 bytes; with `slow` one trickles.
    fn serve(body: Vec<u8>, cuts: usize, slow: bool) -> (String, Arc<Mutex<Vec<u64>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, count) = (asked.clone(), AtomicUsize::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let mut from = 0;
                for line in lines.by_ref().take_while(|line| !line.is_empty()) {
                    if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().unwrap();
                    }
                }
                seen.lock().unwrap().push(from);
                let rest = &body[from as usize..];
                let status = if from > 0 {
                    "206 Partial Content"
                } else {
                    "200 OK"
                };
                let mut stream = &stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n",
                    rest.len(),
                    body.len() - 1,
                    body.len()
                );
                if count.fetch_add(1, Ordering::SeqCst) < cuts {
                    let _ = stream.write_all(&rest[..rest.len().min(100_000)]);
                    continue;
                }
                for piece in rest.chunks(if slow { 1000 } else { rest.len().max(1) }) {
                    if stream.write_all(piece).is_err() {
                        break;
                    }
                    if slow {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        });
        (address, asked)
    }

    fn store(name: &str, host: String) -> Store {
        Store {
            folder: folder(name).join("speech-models"),
            host,
        }
    }

    #[test]
    fn a_download_goes_on_where_it_broke_off() {
        let (host, asked) = serve(body(), 2, false);
        let (store, model) = (store("resume", host), model(&body(), true));
        assert_eq!(store.state(&model).0, "absent");
        assert!(store.claim(&model));
        assert!(!store.claim(&model), "a second click starts nothing");
        assert!(store.remove(&model).is_err(), "not while it loads");
        assert!(store.load(&model));
        assert_eq!(*asked.lock().unwrap(), [0, 100_000, 200_000]);
        assert_eq!(fs::read(store.ready(&model).unwrap()).unwrap(), body());
        assert!(!store.part(&model).exists());
        store.remove(&model).unwrap();
        assert_eq!(store.state(&model), ("absent", 0, None));
    }

    #[test]
    fn a_wrong_file_is_deleted_and_never_ready() {
        let (host, _) = serve(body(), 0, false);
        let (store, model) = (store("wrong", host), model(&body(), false));
        assert!(store.claim(&model) && !store.load(&model));
        assert_eq!(store.state(&model), ("error", 0, Some(damaged())));
        assert!(store.ready(&model).is_none() && !store.part(&model).exists());
        // More bytes than there should be are not kept either.
        let (host, _) = serve([body(), body()].concat(), 0, false);
        let store = Store { host, ..store };
        assert!(store.claim(&model) && !store.load(&model));
        assert!(!store.part(&model).exists());
    }

    #[test]
    fn cancel_stops_at_once_and_keeps_the_part() {
        let (host, asked) = serve(body(), 0, true);
        let (store, model) = (Arc::new(store("cancel", host)), model(&body(), true));
        assert!(store.claim(&model));
        let runs = {
            let (store, model) = (store.clone(), Model { ..model });
            std::thread::spawn(move || store.load(&model))
        };
        while store.state(&model).1 < 5000 {
            std::thread::sleep(Duration::from_millis(10));
        }
        store.cancel(&model);
        let start = std::time::Instant::now();
        assert!(!runs.join().unwrap());
        assert!(start.elapsed() < Duration::from_secs(2));
        let (state, loaded, error) = store.state(&model);
        assert!(state == "paused" && (5000..300_000).contains(&loaded) && error.is_none());
        assert_eq!(asked.lock().unwrap().len(), 1);
        store.remove(&model).unwrap();
        assert_eq!(store.state(&model).0, "absent");
    }

    #[test]
    fn no_server_and_no_room_say_so() {
        let store = store("offline", "http://127.0.0.1:1".into());
        let model = model(&body(), true);
        assert!(store.claim(&model) && !store.load(&model));
        assert_eq!(store.state(&model).2, Some(offline()));
        let huge = Model {
            size: 1 << 60,
            ..model
        };
        assert!(store.claim(&huge), "after a failure a new try is possible");
        assert!(!store.load(&huge));
        assert_eq!(store.state(&huge).2, Some(no_room()));
    }

    #[test]
    fn the_recommendation_follows_memory_and_room() {
        let all = |_: &Model| true;
        assert_eq!(recommend(8 << 30, all), Some("parakeet-ultra"));
        assert_eq!(recommend(4 << 30, all), Some("canary-180m-flash"));
        let small = |model: &Model| model.size < 300_000_000;
        assert_eq!(recommend(16 << 30, small), Some("canary-180m-flash"));
        assert_eq!(recommend(16 << 30, |_| false), None);
    }

    #[test]
    fn every_model_has_a_fixed_address_and_checksum() {
        for model in &MODELS {
            assert!(
                model.commit.len() == 40 && model.sha256.len() == 64,
                "{}",
                model.id
            );
            assert!(model.file.ends_with("-Q8_0.gguf"));
            assert!(find(model.id).is_some() == speech_worker::HERE);
        }
        assert!(find("apple").is_none() && find("../x").is_none());
    }

    /// The real thing, by hand: loads the smallest model from Hugging Face into `ORBITBOT_TEST_FOLDER`, stops in the
    /// middle, goes on and checks it.
    #[test]
    #[ignore = "loads 218 MB"]
    fn the_smallest_model_loads_from_its_address() {
        let store = Arc::new(Store::new(Path::new(
            &std::env::var_os("ORBITBOT_TEST_FOLDER").unwrap(),
        )));
        let model = find("canary-180m-flash").unwrap();
        assert!(store.claim(model));
        let runs = {
            let store = store.clone();
            std::thread::spawn(move || store.load(model))
        };
        while store.state(model).1 < 30_000_000 {
            assert_eq!(store.state(model).2, None);
            std::thread::sleep(Duration::from_millis(5));
        }
        store.cancel(model);
        let (state, loaded, _) = store.state(model);
        println!("stopped: {state}, {loaded} bytes");
        assert!(!runs.join().unwrap() && state == "paused" && loaded < model.size);
        assert!(store.claim(model) && store.load(model));
        println!("ready: {:?}", store.ready(model).unwrap());
    }
}
