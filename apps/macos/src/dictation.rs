//! Dictation on this Mac with Apple's speech recognition (`SFSpeechRecognizer`), only on the device:
//! the recording never leaves the Mac. There is nothing to load: "install" asks for the permission, and
//! macOS brings the language model with its own dictation (System Settings → Keyboard).
//! A model the user downloaded (`speech_models.rs`) goes first; Apple steps in when it fails.

use crate::lang::t;
use crate::native::{Owned, cf_string};
use crate::speech_models::Model;
use crate::speech_worker::{self, Failed};
use crate::system::{Block, BlockDescriptor, Id, Released, class, require_bundle, sel, send};
use crate::system::{send_int, send_with, text};
use serde_json::{Value, json};
use std::ffi::{CStr, c_void};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[link(name = "Speech", kind = "framework")]
unsafe extern "C" {}

unsafe extern "C" {
    static _NSConcreteGlobalBlock: c_void;
    static _NSConcreteStackBlock: c_void;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn getuid() -> u32;
    fn kill(pid: i32, signal: i32) -> i32;
}

/// What Objective-C leaves to "later" goes with this value; a thread of Rust has no pool of its own.
struct Pool(*mut c_void);

impl Pool {
    fn new() -> Self {
        // SAFETY: pushed and popped on the same thread, in the order of the values' drops.
        Self(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the token of the push above.
        unsafe { objc_autoreleasePoolPop(self.0) }
    }
}

/// The largest recording taken: several minutes of speech.
const MAX_AUDIO: usize = 25 * 1024 * 1024;
/// The longest a recording is waited for.
const MOST: Duration = Duration::from_secs(15 * 60);
const PREFIX: &str = "orbitbot-dictation-";

/// The language of the recognizer. Only German and English, like the app.
fn locale(lang: &str) -> &'static str {
    if lang.to_ascii_lowercase().starts_with("de") {
        "de-DE"
    } else {
        "en-US"
    }
}

/// `SFSpeechRecognizerAuthorizationStatus`.
const NOT_DETERMINED: isize = 0;
const AUTHORIZED: isize = 3;

fn authorization() -> Result<isize, String> {
    Ok(send_int(
        class(c"SFSpeechRecognizer")?,
        c"authorizationStatus",
    ))
}

fn flag(receiver: Id, selector: &CStr) -> bool {
    // SAFETY: a getter that returns a BOOL.
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void) -> i8,
        >(objc_msgSend);
        call(receiver, sel(selector)) != 0
    }
}

fn set_flag(receiver: Id, selector: &CStr, value: bool) {
    // SAFETY: a setter that takes a BOOL.
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void, i8),
        >(objc_msgSend);
        call(receiver, sel(selector), i8::from(value));
    }
}

/// A new recognizer for the language; `None` when Apple has none.
fn recognizer(lang: &str) -> Result<Option<Released>, String> {
    let name: Owned = unsafe { cf_string(locale(lang))? };
    let locale = Released(send_with(
        send(class(c"NSLocale")?, c"alloc"),
        c"initWithLocaleIdentifier:",
        name.0,
    ));
    let recognizer = send_with(
        send(class(c"SFSpeechRecognizer")?, c"alloc"),
        c"initWithLocale:",
        locale.0.cast_const(),
    );
    Ok((!recognizer.is_null()).then(|| Released(recognizer)))
}

/// Whether the model for the language lies on this Mac.
fn on_device(lang: &str) -> Result<bool, String> {
    Ok(recognizer(lang)?.is_some_and(|recognizer| {
        flag(recognizer.0, c"supportsOnDeviceRecognition") && flag(recognizer.0, c"isAvailable")
    }))
}

/// The question of macOS is open.
static ASKING: AtomicBool = AtomicBool::new(false);
/// What the last recording was refused for, shown until something works again.
static LAST_PROBLEM: Mutex<Option<String>> = Mutex::new(None);

fn no_permission() -> String {
    t(
        "OrbitBot darf die Spracherkennung nicht nutzen. Erlaube es in den Systemeinstellungen unter „Datenschutz & Sicherheit → Spracherkennung“.",
        "OrbitBot is not allowed to use speech recognition. Allow it in System Settings under “Privacy & Security → Speech Recognition”.",
    )
    .into()
}

fn no_model() -> String {
    t(
        "Auf diesem Mac fehlt das Sprachmodell. Schalte in den Systemeinstellungen unter „Tastatur“ die Diktierfunktion ein und wähle die Sprache.",
        "The language model is missing on this Mac. Turn on Dictation in System Settings under “Keyboard” and choose the language.",
    )
    .into()
}

fn switched_off() -> String {
    t(
        "Die Diktierfunktion ist ausgeschaltet. Schalte sie in den Systemeinstellungen unter „Tastatur“ ein.",
        "Dictation is switched off. Turn it on in System Settings under “Keyboard”.",
    )
    .into()
}

/// The answer of `dictation_state`: `{supported,state,progress,error}`.
fn answer(supported: bool, state: &str, error: Option<String>) -> Value {
    json!({"supported":supported,"state":state,"progress":null,"error":error})
}

/// What the state is from what macOS says: `removed` is the user's "Remove".
fn judge(
    removed: bool,
    asking: bool,
    status: isize,
    model: bool,
    problem: Option<String>,
) -> Value {
    if asking {
        answer(true, "installing", None)
    } else if removed || status == NOT_DETERMINED {
        answer(true, "absent", None)
    } else if status != AUTHORIZED {
        answer(true, "error", Some(no_permission()))
    } else if !model {
        answer(true, "error", Some(no_model()))
    } else if let Some(problem) = problem {
        // Only another recording can tell whether it still holds.
        let mut state = answer(true, "error", Some(problem));
        state["retry"] = json!(true);
        state
    } else {
        answer(true, "ready", None)
    }
}

/// The state for the page: Apple's as before, and `models` (the downloadable ones, `speech_models.rs`) and
/// `apple`. With a downloaded model in use dictation is ready, whatever Apple says.
pub fn state(removed: bool, lang: &str, models: Value) -> Value {
    with_models(apple_state(removed, lang), models)
}

fn with_models(apple: Value, models: Value) -> Value {
    let chosen = models
        .as_array()
        .is_some_and(|all| all.iter().any(|model| model["active"] == true));
    let mut state = if chosen {
        answer(true, "ready", None)
    } else {
        apple.clone()
    };
    state["apple"] = json!({"state": apple["state"], "error": apple["error"], "active": !chosen});
    state["models"] = models;
    state
}

fn apple_state(removed: bool, lang: &str) -> Value {
    let _pool = Pool::new();
    let Ok(status) = authorization() else {
        return answer(false, "absent", None);
    };
    match on_device(lang) {
        Ok(model) => judge(
            removed,
            ASKING.load(Ordering::SeqCst),
            status,
            model,
            LAST_PROBLEM
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        ),
        Err(error) => answer(false, "error", Some(error)),
    }
}

type AnswerBlock = Block<unsafe extern "C" fn(*const c_void, isize)>;

unsafe extern "C" fn answered(_block: *const c_void, _status: isize) {
    ASKING.store(false, Ordering::SeqCst);
}

static ASK_DESCRIPTOR: BlockDescriptor = BlockDescriptor {
    reserved: 0,
    size: size_of::<AnswerBlock>(),
};
static ANSWERED: AnswerBlock = Block {
    isa: &raw const _NSConcreteGlobalBlock,
    flags: 1 << 28, // BLOCK_IS_GLOBAL
    reserved: 0,
    invoke: answered,
    descriptor: &ASK_DESCRIPTOR,
};

/// "Install": asks macOS once for the permission. `Some(pane)`: the page of System Settings that helps,
/// because macOS does not ask (again).
pub fn install(lang: &str) -> Result<Option<&'static str>, String> {
    require_bundle()?;
    let _pool = Pool::new();
    *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    match authorization()? {
        NOT_DETERMINED => {
            ASKING.store(true, Ordering::SeqCst);
            // SAFETY: the block is global and takes the status.
            unsafe {
                let call = std::mem::transmute::<
                    unsafe extern "C" fn(),
                    unsafe extern "C" fn(Id, *mut c_void, *const c_void),
                >(objc_msgSend);
                call(
                    class(c"SFSpeechRecognizer")?,
                    sel(c"requestAuthorization:"),
                    (&raw const ANSWERED).cast(),
                );
            }
            Ok(None)
        }
        AUTHORIZED if on_device(lang)? => Ok(None),
        AUTHORIZED => Ok(Some("dictation")),
        _ => Ok(Some("speech")),
    }
}

/// A finished piece of the recording: where in the audio it begins and ends (seconds), if macOS says so.
#[derive(Clone, Debug)]
struct Part {
    time: Option<(f64, f64)>,
    words: String,
}

/// The text of one recognition, filled by the callbacks.
#[derive(Default)]
struct Heard {
    generation: u64,
    /// Sentences macOS has finished; it may start over after a pause.
    done: Vec<Part>,
    /// The words so far of the sentence that is not finished.
    open: String,
    result: Option<Result<String, (isize, String)>>,
}

impl Heard {
    /// Everything heard, the unfinished sentence included.
    fn so_far(&self) -> String {
        let mut parts = self.done.clone();
        let open = Part {
            time: None,
            words: self.open.clone(),
        };
        fold(&mut parts, open);
        join(&parts)
    }
}

static HEARD: Mutex<Option<Heard>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();
static BUSY: Mutex<()> = Mutex::new(());
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The words without punctuation and capitals: a repeated sentence may be written a little differently.
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

fn join(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| part.words.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether more than two thirds of `old` are said again in `new`.
fn repeats(old: &[Part], new: &[String]) -> bool {
    let old = words(&join(old));
    let mut left = new.to_vec();
    let found = old
        .iter()
        .filter(|word| {
            let at = left.iter().position(|other| other == *word);
            at.map(|at| left.swap_remove(at)).is_some()
        })
        .count();
    found * 3 > old.len() * 2
}

/// Whether every part has a time and each begins after the one before. If not, the times start over with
/// every sentence and tell nothing.
fn timed(parts: &[Part]) -> bool {
    parts.iter().all(|part| part.time.is_some())
        && parts
            .windows(2)
            .all(|pair| pair[0].time.map(|t| t.0) < pair[1].time.map(|t| t.0))
}

fn ends_sentence(word: &str) -> bool {
    word.ends_with(['.', '!', '?', '…'])
}

/// Whether `new` can be `old` heard again: where `old` ends a sentence, `new` ends one too. "Nein." and then
/// "Nein, das geht nicht." are two sentences.
fn goes_on(old: &[Part], new: &str) -> bool {
    let old = join(old);
    let ended = old.split_whitespace().last().is_some_and(ends_sentence);
    let there = new
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .nth(words(&old).len().saturating_sub(1));
    !ended || there.is_some_and(ends_sentence)
}

/// Adds what macOS heard. It may give only the new sentence, or everything again from an earlier point, then
/// perhaps with words it has thought about once more. Where the audio times tell the two apart, they do: a
/// repetition overlaps earlier parts in time and says mostly the same. Without times only a text that
/// begins with all the words so far replaces them. When in doubt the words stay: doubled is better than lost.
fn fold(parts: &mut Vec<Part>, new: Part) {
    let said = words(&new.words);
    if said.is_empty() {
        return;
    }
    if let Some((start, _)) = new.time
        && timed(parts)
    {
        let from = parts
            .iter()
            .position(|part| part.time.is_some_and(|(_, end)| end > start + 0.05));
        if let Some(from) = from
            && repeats(&parts[from..], &said)
            && goes_on(&parts[from..], &new.words)
        {
            parts.truncate(from);
        }
    } else if parts.last().is_some_and(|last| words(&last.words) == said) {
        return;
    } else if said.starts_with(&words(&join(parts))) && goes_on(parts, &new.words) {
        parts.clear();
    }
    parts.push(new);
}

/// Where the words of a transcription lie in the audio. macOS gives no times (all zero) for
/// sentences it has not finished.
fn time_of(transcription: Id) -> Option<(f64, f64)> {
    let segments = send(transcription, c"segments");
    let count = send_int(segments, c"count");
    if count <= 0 {
        return None;
    }
    // SAFETY: an index inside the array, and getters that return a double.
    unsafe {
        let at = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void, isize) -> Id,
        >(objc_msgSend);
        let time = |segment: Id, selector: &CStr| number(segment, selector);
        let first = at(segments, sel(c"objectAtIndex:"), 0);
        let last = at(segments, sel(c"objectAtIndex:"), count - 1);
        let end = time(last, c"timestamp") + time(last, c"duration");
        (end > 0.0).then(|| (time(first, c"timestamp"), end))
    }
}

fn number(receiver: Id, selector: &CStr) -> f64 {
    // SAFETY: only used for getters that return a `double` (`NSTimeInterval`).
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void) -> f64,
        >(objc_msgSend);
        call(receiver, sel(selector))
    }
}

/// `SFSpeechRecognizer`'s result handler, with the number of its recognition.
#[repr(C)]
struct ResultBlock {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: unsafe extern "C" fn(*const ResultBlock, Id, Id),
    descriptor: *const BlockDescriptor,
    generation: u64,
}

static RESULT_DESCRIPTOR: BlockDescriptor = BlockDescriptor {
    reserved: 0,
    size: size_of::<ResultBlock>(),
};

unsafe extern "C" fn recognized(block: *const ResultBlock, result: Id, error: Id) {
    // SAFETY: macOS calls the block it copied from the one built in `recognize`.
    let generation = unsafe { (*block).generation };
    let mut heard = HEARD.lock().unwrap_or_else(|e| e.into_inner());
    let Some(heard) = heard
        .as_mut()
        .filter(|heard| heard.generation == generation)
    else {
        return;
    };
    if heard.result.is_some() {
        return;
    }
    if !result.is_null() {
        let best = send(result, c"bestTranscription");
        let words = text(send(best, c"formattedString")).unwrap_or_default();
        let finished = flag(result, c"isFinal");
        if finished || !send(result, c"speechRecognitionMetadata").is_null() {
            let time = time_of(best);
            fold(&mut heard.done, Part { time, words });
            heard.open.clear();
            if finished {
                heard.result = Some(Ok(join(&heard.done)));
            }
        } else {
            heard.open = words;
        }
    }
    if heard.result.is_none() && !error.is_null() {
        let code = send_int(error, c"code");
        let message = text(send(error, c"localizedDescription")).unwrap_or_default();
        heard.result = Some(Err((code, message)));
    }
    if heard.result.is_some() {
        CHANGED.notify_all();
    }
}

/// The text of a recording; `notice` says that it is not all of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    pub notice: Option<String>,
}

fn all(text: String) -> Result<Transcript, String> {
    Ok(Transcript { text, notice: None })
}

fn only_a_part() -> &'static str {
    t(
        "Nur ein Teil der Aufnahme wurde in Text umgewandelt.",
        "Only a part of the recording was turned into text.",
    )
}

/// What was heard until something went wrong, with a word about it.
fn part(text: String) -> Result<Transcript, String> {
    Ok(Transcript {
        text,
        notice: Some(only_a_part().into()),
    })
}

/// What an error of the recognizer means: no words at all is not a failure.
fn outcome(result: Result<String, (isize, String)>, so_far: String) -> Result<Transcript, String> {
    match result {
        Ok(words) => all(words),
        // "No speech detected": the text so far, or nothing.
        Err((1110 | 203, _)) => all(so_far),
        Err((201, _)) => Err(switched_off()),
        Err((_, message)) if !so_far.is_empty() => {
            eprintln!("Dictation stopped early: {message}");
            part(so_far)
        }
        Err((_, message)) => Err(format!(
            "{} {message}",
            t("Das Diktat hat nicht geklappt.", "Dictation did not work.")
        )),
    }
}

/// The wait ran out: what is there, else an error.
fn timed_out(so_far: String) -> Result<Transcript, String> {
    if so_far.is_empty() {
        Err(t(
            "Das Diktat hat zu lange gedauert.",
            "Dictation took too long.",
        )
        .into())
    } else {
        part(so_far)
    }
}

/// How long to wait: a minute, and twice the length of the recording. Without a length it is guessed from
/// the size, generously (a recording of this kind has more than 4000 bytes a second).
fn patience(seconds: Option<f64>, bytes: usize) -> Duration {
    let seconds = seconds
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .unwrap_or(bytes as f64 / 4000.0);
    Duration::from_secs_f64((60.0 + 2.0 * seconds).min(MOST.as_secs_f64()))
}

/// The length of the audio in seconds, as `AVAudioPlayer` reads it. Nothing is played.
fn length(url: Id) -> Option<f64> {
    let player = send(class(c"AVAudioPlayer").ok()?, c"alloc");
    // SAFETY: the initializer takes a URL and a place for an error, which is not wanted.
    let player = unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void, Id, *mut Id) -> Id,
        >(objc_msgSend);
        call(
            player,
            sel(c"initWithContentsOfURL:error:"),
            url,
            std::ptr::null_mut(),
        )
    };
    (!player.is_null()).then(|| number(Released(player).0, c"duration"))
}

/// The file type the Mac reads, from the type the recorder gave.
fn extension(mime: &str) -> Result<&'static str, String> {
    let kind = mime.split(';').next().unwrap_or_default().trim();
    Ok(match kind.to_ascii_lowercase().as_str() {
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/aac" => "aac",
        "audio/wav" | "audio/wave" | "audio/x-wav" => "wav",
        "audio/x-caf" => "caf",
        "audio/mpeg" => "mp3",
        _ => {
            return Err(t(
                "Dieses Aufnahmeformat kann der Mac nicht lesen. Nimm die Spracheingabe auf dem Server.",
                "This Mac cannot read this kind of recording. Use speech input on the server.",
            )
            .into());
        }
    })
}

fn decode(data: &str) -> Result<Vec<u8>, String> {
    let broken =
        || -> String { t("Die Aufnahme ist beschädigt", "The recording is broken").into() };
    if data.len() / 4 * 3 > MAX_AUDIO {
        return Err(t("Die Aufnahme ist zu lang.", "The recording is too long.").into());
    }
    let (mut bytes, mut bits, mut count) = (Vec::with_capacity(data.len() / 4 * 3), 0u32, 0u8);
    for byte in data.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(broken()),
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    if bytes.is_empty() {
        return Err(broken());
    }
    Ok(bytes)
}

/// The recording as a file of its own, readable by the user only, gone with this value.
struct Scratch(PathBuf);

impl Scratch {
    fn new(bytes: &[u8], extension: &str) -> Result<Self, String> {
        let name = format!(
            "{PREFIX}{}-{}.{extension}",
            std::process::id(),
            GENERATION.fetch_add(1, Ordering::SeqCst)
        );
        let scratch = Self(std::env::temp_dir().join(name));
        let _ = std::fs::remove_file(&scratch.0);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&scratch.0)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|error| error.to_string())?;
        Ok(scratch)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Recordings a crash left behind, at the start of the app: only files of this user with our name, no
/// links followed, and none of another OrbitBot that still runs.
pub fn sweep(folder: &std::path::Path) {
    use std::os::unix::fs::MetadataExt as _;
    // SAFETY: takes nothing and cannot fail.
    let me = unsafe { getuid() };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|name| name.strip_prefix(PREFIX)) else {
            continue;
        };
        let pid = rest
            .split('-')
            .next()
            .and_then(|pid| pid.parse::<i32>().ok());
        let Some(pid) = pid.filter(|pid| *pid > 0) else {
            continue;
        };
        // SAFETY: signal 0 only asks whether the process is there. "Not permitted" (1) means it is.
        let running = pid != std::process::id() as i32
            && (unsafe { kill(pid, 0) } == 0
                || std::io::Error::last_os_error().raw_os_error() == Some(1));
        // `DirEntry::metadata` does not follow a link.
        let ours = entry
            .metadata()
            .is_ok_and(|file| file.is_file() && file.uid() == me);
        if ours && !running {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A downloaded model in use, and its checked file.
pub type Engine = (&'static Model, PathBuf);

/// Text of a recording as the page gets it: `{text,by,partial?,notice?,fallback?}`. With a downloaded model
/// that one does it; if it fails, Apple does, and `fallback` says so. If Apple cannot either, the page gets the
/// part the model had (`partial`). Waits, so never on the main thread.
pub fn transcribe(
    audio: &str,
    mime: &str,
    lang: &str,
    removed: bool,
    engine: Option<Engine>,
) -> Result<Value, String> {
    let extension = extension(mime)?;
    let bytes = decode(audio)?;
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let file = Scratch::new(&bytes, extension)?;
    drop(bytes);
    answer_with(
        engine.map(|(model, path)| (model.name, with_model(model, &path, &file.0, lang))),
        || with_apple(&file.0, lang, removed),
    )
}

fn with_model(
    model: &Model,
    path: &std::path::Path,
    recording: &std::path::Path,
    lang: &str,
) -> Result<String, Failed> {
    let sound = Scratch::new(&[], "wav")?;
    speech_worker::wav(recording, &sound.0)?;
    let lang = if lang.starts_with("de") { "de" } else { "en" };
    speech_worker::transcribe(
        path,
        &sound.0,
        (!model.finds_language).then_some(lang),
        model.longest,
    )
}

/// The answer for the page from what the model said, and Apple where it failed or none is chosen.
fn answer_with(
    model: Option<(&str, Result<String, Failed>)>,
    apple: impl FnOnce() -> Result<Transcript, String>,
) -> Result<Value, String> {
    let failed = match model {
        Some((name, Ok(text))) => return Ok(json!({ "text": text, "by": name })),
        Some((name, Err(Failed { error, so_far }))) => {
            eprintln!("Dictation with {name} failed: {error}");
            Some((name, so_far))
        }
        None => None,
    };
    let heard = match (apple(), &failed) {
        (Ok(heard), _) => heard,
        (Err(error), None) => return Err(error),
        (Err(error), Some((name, so_far))) if so_far.is_empty() => {
            return Err(format!(
                "{name} {} {error}",
                t("hat nicht geklappt.", "did not work.")
            ));
        }
        // The same recording ends at the same place again: the part is all there is to get.
        (Err(error), Some((name, so_far))) => {
            eprintln!("Apple could not step in: {error}");
            return Ok(json!({
                "text": so_far,
                "by": name,
                "partial": true,
                "notice": only_a_part(),
            }));
        }
    };
    let mut answer = json!({ "text": heard.text, "by": "Apple" });
    if let Some(notice) = heard.notice {
        answer["partial"] = json!(true);
        answer["notice"] = json!(notice);
    }
    if let Some((name, _)) = failed {
        answer["fallback"] = json!(format!(
            "{name} {}",
            t(
                "hat nicht geklappt. Apple hat übernommen.",
                "did not work. Apple took over."
            )
        ));
    }
    Ok(answer)
}

fn with_apple(file: &std::path::Path, lang: &str, removed: bool) -> Result<Transcript, String> {
    require_bundle()?;
    if removed || authorization()? == NOT_DETERMINED {
        return Err(t(
            "Diktieren auf dem Mac ist noch nicht eingerichtet.",
            "Dictation on this Mac is not set up yet.",
        )
        .into());
    }
    if authorization()? != AUTHORIZED {
        return Err(no_permission());
    }
    // A new try: what the last one was refused for is checked again.
    *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let bytes = std::fs::metadata(file).map_or(0, |file| file.len() as usize);
    let result = recognize(file, lang, bytes);
    *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = result
        .as_ref()
        .err()
        .filter(|error| **error == switched_off())
        .cloned();
    result
}

fn recognize(file: &std::path::Path, lang: &str, bytes: usize) -> Result<Transcript, String> {
    // First, so that it goes last: after everything made below.
    let _pool = Pool::new();
    let recognizer = recognizer(lang)?
        .filter(|recognizer| flag(recognizer.0, c"supportsOnDeviceRecognition"))
        .ok_or_else(no_model)?;
    // Not the main queue: the callbacks must run while this thread waits.
    let queue = Released(send(send(class(c"NSOperationQueue")?, c"alloc"), c"init"));
    // SAFETY: a setter that takes an integer.
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void, isize),
        >(objc_msgSend);
        call(queue.0, sel(c"setMaxConcurrentOperationCount:"), 1);
    }
    send_with(recognizer.0, c"setQueue:", queue.0.cast_const());
    let path: Owned = unsafe { cf_string(&file.to_string_lossy())? };
    let url = send_with(class(c"NSURL")?, c"fileURLWithPath:", path.0);
    let request = Released(send_with(
        send(class(c"SFSpeechURLRecognitionRequest")?, c"alloc"),
        c"initWithURL:",
        url.cast_const(),
    ));
    if request.0.is_null() {
        return Err(t(
            "Die Aufnahme ist nicht lesbar",
            "The recording cannot be read",
        )
        .into());
    }
    // Never without this: without it the audio would go to Apple.
    set_flag(request.0, c"setRequiresOnDeviceRecognition:", true);
    set_flag(request.0, c"setShouldReportPartialResults:", true);
    if crate::system::responds(request.0, c"setAddsPunctuation:") {
        set_flag(request.0, c"setAddsPunctuation:", true);
    }
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst);
    *HEARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Heard {
        generation,
        ..Heard::default()
    });
    let block = ResultBlock {
        isa: &raw const _NSConcreteStackBlock,
        flags: 0,
        reserved: 0,
        invoke: recognized,
        descriptor: &RESULT_DESCRIPTOR,
        generation,
    };
    // SAFETY: the method takes a request and a block, which it copies.
    let task = unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, *mut c_void, Id, *const c_void) -> Id,
        >(objc_msgSend);
        call(
            recognizer.0,
            sel(c"recognitionTaskWithRequest:resultHandler:"),
            request.0,
            (&raw const block).cast(),
        )
    };
    let end = Instant::now() + patience(length(url), bytes);
    let mut heard = HEARD.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if heard.as_ref().is_some_and(|heard| heard.result.is_some()) {
            break;
        }
        let Some(left) = end.checked_duration_since(Instant::now()) else {
            break;
        };
        heard = CHANGED
            .wait_timeout(heard, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    let finished = heard.take().unwrap_or_default();
    drop(heard);
    let so_far = finished.so_far();
    match finished.result {
        Some(result) => outcome(result, so_far),
        None => {
            send(task, c"cancel");
            timed_out(so_far)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_german_and_english_and_only_readable_recordings() {
        assert_eq!(locale("de"), "de-DE");
        assert_eq!(locale("de-AT"), "de-DE");
        assert_eq!(locale("en"), "en-US");
        assert_eq!(locale("fr"), "en-US");
        assert_eq!(extension("audio/mp4; codecs=mp4a.40.2").unwrap(), "m4a");
        assert!(extension("audio/webm;codecs=opus").is_err());
        assert_eq!(decode("aGFsbG8=").unwrap(), b"hallo");
        assert_eq!(decode("aGE=").unwrap(), b"ha");
        for bad in ["", "a!", "../x"] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_state_names_what_is_missing() {
        let off = judge(false, false, AUTHORIZED, true, Some(switched_off()));
        assert_eq!(
            (off["state"].as_str(), off["retry"].as_bool()),
            (Some("error"), Some(true))
        );
        assert!(judge(false, false, AUTHORIZED, false, None)["retry"].is_null());
        let state = |removed, asking, status, model| {
            judge(removed, asking, status, model, None)["state"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(state(false, false, NOT_DETERMINED, true), "absent");
        assert_eq!(state(false, true, NOT_DETERMINED, true), "installing");
        assert_eq!(state(true, false, AUTHORIZED, true), "absent");
        assert_eq!(state(false, false, 1, true), "error");
        assert_eq!(state(false, false, AUTHORIZED, false), "error");
        assert_eq!(state(false, false, AUTHORIZED, true), "ready");
    }

    fn said(parts: &[(Option<(f64, f64)>, &str)]) -> String {
        let mut heard = Vec::new();
        for (time, words) in parts {
            fold(
                &mut heard,
                Part {
                    time: *time,
                    words: (*words).into(),
                },
            );
        }
        join(&heard)
    }

    #[test]
    fn pauses_lose_nothing_and_double_nothing() {
        // Only the new sentence each time, with and without audio times.
        let (one, two, three) = (Some((0.2, 1.0)), Some((4.0, 5.0)), Some((9.0, 10.0)));
        assert_eq!(said(&[(one, "A."), (two, "B."), (three, "C.")]), "A. B. C.");
        assert_eq!(
            said(&[(None, "A."), (None, "B."), (None, "C.")]),
            "A. B. C."
        );
        // Everything again each time.
        for start in [one, None] {
            assert_eq!(
                said(&[(start, "A."), (start, "A. B."), (start, "A. B. C.")]),
                "A. B. C."
            );
        }
        // The same words twice are two sentences when they lie at two times.
        assert_eq!(said(&[(one, "Nein."), (two, "Nein.")]), "Nein. Nein.");
        assert_eq!(
            said(&[
                (one, "Ich komme."),
                (two, "Bis dann."),
                (three, "Bis dann.")
            ]),
            "Ich komme. Bis dann. Bis dann."
        );
        // A new sentence that begins like the one before, or like a part of a word of it.
        assert_eq!(said(&[(one, "Ja."), (two, "Ja, genau.")]), "Ja. Ja, genau.");
        assert_eq!(
            said(&[(None, "Ja"), (None, "Januar passt.")]),
            "Ja Januar passt."
        );
        // Heard again with a word changed: replaced, not doubled.
        assert_eq!(
            said(&[
                (one, "Wir sehen uns morgen."),
                (one, "Wir sehen uns Montag. Gut.")
            ]),
            "Wir sehen uns Montag. Gut."
        );
        // Times that start over with every sentence lose nothing either.
        assert_eq!(
            said(&[(one, "Hallo Bea."), (one, "Bis morgen.")]),
            "Hallo Bea. Bis morgen."
        );
        // Times that start over: the last sentence again takes nothing away.
        assert_eq!(
            said(&[(one, "Ich komme."), (one, "Bis dann."), (one, "Bis dann.")]),
            "Ich komme. Bis dann."
        );
        // Two short sentences with one word in common.
        assert_eq!(
            said(&[(one, "Hallo Bea."), (one, "Ja, Bea.")]),
            "Hallo Bea. Ja, Bea."
        );
        // Heard again from a slightly later point: replaced, not doubled.
        let later = Some((0.3, 2.0));
        assert_eq!(said(&[(one, "A."), (later, "A. B.")]), "A. B.");
        assert_eq!(
            said(&[(one, "A."), (two, "B."), (Some((0.3, 5.0)), "A. B.")]),
            "A. B."
        );
        // A longer sentence that begins like the one before is not a repetition.
        for (first, then) in [(one, one), (one, later), (None, None)] {
            assert_eq!(
                said(&[(first, "Nein."), (then, "Nein, das geht nicht.")]),
                "Nein. Nein, das geht nicht."
            );
        }
        // The last one again, or nothing at all.
        assert_eq!(said(&[(None, "A."), (None, "B."), (None, "B.")]), "A. B.");
        assert_eq!(said(&[(one, "A."), (None, "")]), "A.");
    }

    #[test]
    fn silence_is_an_empty_text_and_switched_off_dictation_says_where() {
        assert_eq!(
            outcome(Err((1110, "x".into())), String::new()),
            all(String::new())
        );
        assert_eq!(
            outcome(Err((201, "x".into())), String::new()),
            Err(switched_off())
        );
        let boom = outcome(Err((1, "boom".into())), String::new());
        assert!(boom.unwrap_err().contains("boom"));
    }

    #[test]
    fn a_wait_that_runs_out_keeps_what_was_heard() {
        let mut heard = Heard::default();
        assert!(timed_out(heard.so_far()).is_err());
        heard.done.push(Part {
            time: Some((0.0, 1.0)),
            words: "Erstens.".into(),
        });
        heard.open = "Und zwei".into();
        let kept = timed_out(heard.so_far()).unwrap();
        assert_eq!(kept.text, "Erstens. Und zwei");
        assert!(kept.notice.is_some());
        assert_eq!(patience(Some(10.0), 0), Duration::from_secs(80));
        assert_eq!(patience(Some(300.0), 0), Duration::from_secs(660));
        assert_eq!(patience(Some(1e9), 0), MOST);
        assert_eq!(patience(None, 400_000), Duration::from_secs(260));
    }

    #[test]
    fn apple_steps_in_for_a_model_that_fails_and_only_then() {
        let never = || -> Result<Transcript, String> { panic!("Apple is not asked") };
        let heard = answer_with(Some(("Ultra", Ok("Hallo.".into()))), never).unwrap();
        assert_eq!(heard, json!({"text": "Hallo.", "by": "Ultra"}));
        let heard = answer_with(
            Some(("Ultra", Err("crash".into()))),
            || all("Hallo.".into()),
        );
        let heard = heard.unwrap();
        assert_eq!(
            (&heard["text"], &heard["by"]),
            (&json!("Hallo."), &json!("Apple"))
        );
        assert!(heard["fallback"].as_str().unwrap().starts_with("Ultra "));
        // Standing in is not "only a part": the chat would keep the recording.
        assert!(heard["partial"].is_null() && heard["notice"].is_null());
        // Both fail: one sentence names both.
        let both = answer_with(
            Some(("Ultra", Err("crash".into()))),
            || Err(no_permission()),
        );
        let both = both.unwrap_err();
        assert!(both.starts_with("Ultra ") && both.ends_with(&no_permission()));
        // Unless the model had a part: that one is kept, and the page says that it is not all.
        let broke_off = || {
            let failed = Failed {
                error: "repeats".into(),
                so_far: "Hallo".into(),
            };
            Some(("Ultra", Err(failed)))
        };
        let kept = answer_with(broke_off(), || Err(no_permission())).unwrap();
        let expected =
            json!({"text": "Hallo", "by": "Ultra", "partial": true, "notice": only_a_part()});
        assert_eq!(kept, expected);
        let apple = answer_with(broke_off(), || all("Hallo Welt.".into())).unwrap();
        assert_eq!(
            (&apple["text"], &apple["by"]),
            (&json!("Hallo Welt."), &json!("Apple"))
        );
        assert!(apple["fallback"].is_string() && apple["partial"].is_null());
        let alone = answer_with(None, || part("Hal".into())).unwrap();
        assert!(alone["partial"] == true && alone["fallback"].is_null());
    }

    #[test]
    fn a_model_in_use_makes_dictation_ready_without_apple() {
        let apple = || judge(false, false, NOT_DETERMINED, true, None);
        let state = with_models(apple(), json!([{"id": "a", "active": true}]));
        assert_eq!(state["state"], "ready");
        assert_eq!(
            state["apple"],
            json!({"state": "absent", "error": null, "active": false})
        );
        let state = with_models(apple(), json!([{"id": "a", "active": false}]));
        assert_eq!(
            (&state["state"], &state["apple"]["active"]),
            (&json!("absent"), &json!(true))
        );
    }

    #[test]
    fn left_over_recordings_go_and_nothing_else() {
        let folder = std::env::temp_dir().join(format!("orbitbot-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let gone = folder.join(format!("{PREFIX}999999999-1.m4a"));
        // Process 1 always runs.
        let busy = folder.join(format!("{PREFIX}1-1.m4a"));
        let other = folder.join("notes.m4a");
        for file in [&gone, &busy, &other] {
            std::fs::write(file, b"x").unwrap();
        }
        let link = folder.join(format!("{PREFIX}999999999-2.m4a"));
        std::os::unix::fs::symlink(&other, &link).unwrap();
        sweep(&folder);
        assert!(!gone.exists());
        assert!(busy.exists() && other.exists() && link.symlink_metadata().is_ok());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Only reads: no question of macOS, no sound leaves or is played.
    #[test]
    fn the_classes_of_speech_recognition_are_there() {
        assert!(authorization().is_ok());
        for name in [
            c"SFSpeechURLRecognitionRequest",
            c"SFSpeechRecognizer",
            c"NSOperationQueue",
        ] {
            assert!(class(name).is_ok(), "{name:?}");
        }
        assert!(recognizer("de").unwrap().is_some());
        let _ = apple_state(false, "en");
    }
}
