//! Dictation on this Mac with Apple's speech recognition (`SFSpeechRecognizer`), only on the device:
//! the recording never leaves the Mac. There is nothing to load: "install" asks for the permission, and
//! macOS brings the language model with its own dictation (System Settings → Keyboard).

use crate::lang::t;
use crate::native::{Owned, cf_string};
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
}

/// The largest recording taken: several minutes of speech.
const MAX_AUDIO: usize = 25 * 1024 * 1024;
const LIMIT: Duration = Duration::from_secs(120);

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
        answer(true, "error", Some(problem))
    } else {
        answer(true, "ready", None)
    }
}

pub fn state(removed: bool, lang: &str) -> Value {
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

/// The text of one recognition, filled by the callbacks.
#[derive(Default)]
struct Heard {
    generation: u64,
    /// Sentences macOS has finished; it may start over after a pause.
    done: Vec<String>,
    result: Option<Result<String, (isize, String)>>,
}

impl Heard {
    /// Folded in as it comes: whether macOS repeats everything or gives only the new part.
    fn sentence(&mut self, words: &str) {
        self.done = vec![whole(&self.done, words)];
    }
}

static HEARD: Mutex<Option<Heard>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();
static BUSY: Mutex<()> = Mutex::new(());
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Letters and digits only: punctuation and capitals of a repeated sentence may differ.
fn bare(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The whole recording. macOS may give only the last part at the end after a pause, or everything.
fn whole(done: &[String], last: &str) -> String {
    let before = done.join(" ");
    let (kept, new) = (bare(&before), bare(last));
    if kept.is_empty() || new.starts_with(&kept) {
        last.trim().into()
    } else if new.is_empty() || kept.ends_with(&new) {
        before.trim().into()
    } else {
        format!("{} {}", before.trim(), last.trim())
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
        if finished {
            heard.result = Some(Ok(whole(&heard.done, &words)));
        } else if !send(result, c"speechRecognitionMetadata").is_null() {
            heard.sentence(&words);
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

/// What an error of the recognizer means: no words at all is not a failure.
fn outcome(result: Result<String, (isize, String)>, done: &[String]) -> Result<String, String> {
    match result {
        Ok(words) => Ok(words),
        // "No speech detected": the text so far, or nothing.
        Err((1110 | 203, _)) => Ok(done.join(" ")),
        Err((201, _)) => Err(switched_off()),
        Err((_, message)) if !done.is_empty() => {
            eprintln!("Dictation stopped early: {message}");
            Ok(done.join(" "))
        }
        Err((_, message)) => Err(format!(
            "{} {message}",
            t("Das Diktat hat nicht geklappt.", "Dictation did not work.")
        )),
    }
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
    let broken = || -> String { "Die Aufnahme ist beschädigt".into() };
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
            "orbitbot-dictation-{}-{}.{extension}",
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

/// Text of a recording. Waits for macOS, so never on the main thread.
pub fn transcribe(audio: &str, mime: &str, lang: &str, removed: bool) -> Result<String, String> {
    let extension = extension(mime)?;
    let bytes = decode(audio)?;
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
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let file = Scratch::new(&bytes, extension)?;
    let result = recognize(&file.0, lang);
    *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = result
        .as_ref()
        .err()
        .filter(|error| **error == switched_off())
        .cloned();
    result
}

fn recognize(file: &std::path::Path, lang: &str) -> Result<String, String> {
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
        return Err("Die Aufnahme ist nicht lesbar".into());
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
    let end = Instant::now() + LIMIT;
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
    match finished.result {
        Some(result) => outcome(result, &finished.done),
        None => {
            send(task, c"cancel");
            Err(t(
                "Das Diktat hat zu lange gedauert.",
                "Dictation took too long.",
            )
            .into())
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

    #[test]
    fn a_pause_in_the_recording_loses_nothing_and_doubles_nothing() {
        let done = vec!["Hallo Bea.".to_string()];
        // macOS gives only what came after the pause.
        assert_eq!(whole(&done, "Bis morgen."), "Hallo Bea. Bis morgen.");
        // It gives everything again, written a little differently.
        assert_eq!(whole(&done, "hallo Bea bis morgen"), "hallo Bea bis morgen");
        assert_eq!(whole(&done, "Hallo Bea."), "Hallo Bea.");
        assert_eq!(whole(&done, ""), "Hallo Bea.");
        assert_eq!(whole(&[], " Nur das. "), "Nur das.");
    }

    #[test]
    fn several_pauses_give_every_sentence_once() {
        for parts in [["A.", "A. B.", "A. B. C."], ["A.", "B.", "C."]] {
            let mut heard = Heard::default();
            heard.sentence(parts[0]);
            heard.sentence(parts[1]);
            assert_eq!(whole(&heard.done, parts[2]), "A. B. C.", "{parts:?}");
        }
    }

    #[test]
    fn silence_is_an_empty_text_and_switched_off_dictation_says_where() {
        assert_eq!(outcome(Err((1110, "x".into())), &[]), Ok(String::new()));
        assert_eq!(outcome(Err((201, "x".into())), &[]), Err(switched_off()));
        assert!(
            outcome(Err((1, "boom".into())), &[])
                .unwrap_err()
                .contains("boom")
        );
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
        let _ = state(false, "en");
    }
}
