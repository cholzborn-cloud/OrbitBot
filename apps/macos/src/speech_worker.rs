//! Speech to text with a downloaded model (`speech_models.rs`), by transcribe.cpp in a process of its own: a model
//! that crashes ends that process and not the app, and its memory is really free again once it ends. The process
//! is this same program, started with [`MODEL_ENV`]; it reads one request per line and answers with one line.

use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

/// Whether this Mac runs the models: only with an Apple chip.
pub const HERE: bool = cfg!(target_arch = "aarch64");
/// The model file; set only for the helper process.
pub const MODEL_ENV: &str = "ORBITBOT_SPEECH_MODEL";
/// So long without a recording, then the model leaves the memory.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// What the models hear: samples in a second.
const RATE: usize = 16_000;

struct Worker {
    model: PathBuf,
    child: Child,
    to: ChildStdin,
    from: Receiver<String>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(program: &Path, model: &Path) -> Result<Worker, String> {
    let mut child = Command::new(program)
        .env(MODEL_ENV, model)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (Some(to), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("no pipes".into());
    };
    let (send, from) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    Ok(Worker {
        model: model.into(),
        child,
        to,
        from,
    })
}

/// The text of a WAV file ([`wav`]). `lang`: the language spoken, `None` lets the model find it. `longest`: the seconds
/// the model hears at once.
pub fn transcribe(
    model: &Path,
    wav: &Path,
    lang: Option<&str>,
    longest: Option<usize>,
) -> Result<String, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    // Loading takes seconds, the work a small part of the recording's length; without a GPU a good part.
    let seconds = std::fs::metadata(wav).map_or(0, |file| file.len()) / (2 * RATE as u64);
    ask(
        &program,
        model,
        &json!({"wav": wav, "lang": lang, "longest": longest}),
        Duration::from_secs(60 + seconds),
    )
}

fn ask(program: &Path, model: &Path, request: &Value, limit: Duration) -> Result<String, String> {
    let mut slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if slot
        .as_mut()
        .is_some_and(|w| w.model != model || !matches!(w.child.try_wait(), Ok(None)))
    {
        *slot = None;
    }
    let worker = match &mut *slot {
        Some(worker) => worker,
        none => none.insert(start(program, model)?),
    };
    let request = format!("{request}\n");
    let answer = worker
        .to
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())
        .and_then(|()| worker.from.recv_timeout(limit).map_err(|e| e.to_string()))
        .and_then(|line| serde_json::from_str::<Value>(&line).map_err(|e| e.to_string()));
    match answer {
        Ok(answer) => match answer["text"].as_str() {
            Some(text) => Ok(text.trim().into()),
            None => Err(answer["error"].as_str().unwrap_or("no text").into()),
        },
        Err(error) => {
            // Crashed or stuck: the next recording gets a new process.
            *slot = None;
            Err(error)
        }
    }
}

/// Ends the helper process, if one runs; with a model only one that has loaded it.
pub fn stop(model: Option<&Path>) {
    let mut slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if slot
        .as_ref()
        .is_some_and(|worker| model.is_none_or(|model| worker.model == model))
    {
        *slot = None;
    }
}

/// Turns a recording into what the models hear: 16 kHz, one channel, 16 bit.
pub fn wav(from: &Path, to: &Path) -> Result<(), String> {
    let done = Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
        .arg(from)
        .arg(to)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if done.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&done.stderr).trim().into())
    }
}

/// The samples of a WAV file written by [`wav`]. `afconvert` puts a filler before the data.
fn samples(file: &[u8]) -> Result<Vec<f32>, String> {
    let mut rest = file
        .strip_prefix(b"RIFF")
        .and_then(|rest| rest.get(4..))
        .and_then(|rest| rest.strip_prefix(b"WAVE"))
        .ok_or("not a WAV file")?;
    while let Some((head, body)) = rest.split_at_checked(8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if head.starts_with(b"data") {
            let data = &body[..size.min(body.len())];
            let sample = |pair: &[u8; 2]| f32::from(i16::from_le_bytes(*pair)) / 32768.0;
            return Ok(data.as_chunks::<2>().0.iter().map(sample).collect());
        }
        rest = body.get(size + size % 2..).unwrap_or_default();
    }
    Err("no sound in the file".into())
}

/// Cuts a long recording into pieces of at most `longest` samples, each at the quietest moment of its last third.
fn pieces(mut sound: &[f32], longest: usize) -> Vec<&[f32]> {
    let moment = RATE / 10;
    let mut all = Vec::new();
    while sound.len() > longest {
        let loud = |at: &usize| -> f32 { sound[*at..at + moment].iter().map(|s| s * s).sum() };
        let quiet = (longest * 2 / 3..=longest - moment)
            .step_by(moment)
            .min_by(|a, b| loud(a).total_cmp(&loud(b)))
            .unwrap_or(longest - moment);
        let (piece, rest) = sound.split_at(quiet + moment / 2);
        all.push(piece);
        sound = rest;
    }
    all.push(sound);
    all
}

/// Canary writes "Ich komme ." in German: the space before a mark at the end of a word goes.
fn close_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        let mark = word.chars().all(|c| ".,?!:;".contains(c));
        if !out.is_empty() && !mark {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The helper process: loads the model, answers until nobody asks for a while or the app is gone.
pub fn serve(model: &Path) {
    let (send, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut hears = None;
    while let Ok(line) = requests.recv_timeout(IDLE) {
        let answer = match hear(&mut hears, model, &line) {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        };
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{answer}")
            .and_then(|()| out.flush())
            .is_err()
        {
            break;
        }
    }
}

#[cfg(target_arch = "aarch64")]
fn hear(
    hears: &mut Option<transcribe_cpp::Session>,
    model: &Path,
    line: &str,
) -> Result<String, String> {
    let request: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let wav = request["wav"].as_str().ok_or("no recording")?;
    let sound = samples(&std::fs::read(wav).map_err(|e| e.to_string())?)?;
    // Less than a tenth of a second is no speech, and the models refuse it.
    if sound.len() < RATE / 10 {
        return Ok(String::new());
    }
    let session = match hears {
        Some(session) => session,
        none => none.insert(
            transcribe_cpp::Model::load(model)
                .and_then(|model| model.session())
                .map_err(|e| e.to_string())?,
        ),
    };
    let options = transcribe_cpp::RunOptions {
        language: request["lang"].as_str().map(Into::into),
        ..Default::default()
    };
    let longest = request["longest"]
        .as_u64()
        .map_or(usize::MAX, |s| s as usize * RATE);
    let mut text = Vec::new();
    for piece in pieces(&sound, longest) {
        // What is left after the last cut can be too short to be speech.
        if piece.len() >= RATE / 10 {
            let heard = session.run(piece, &options).map_err(|e| e.to_string())?;
            text.push(heard.text.trim().to_owned());
        }
    }
    text.retain(|piece| !piece.is_empty());
    let text = text.join(" ");
    // Only for a model that is told the language, German or English: French wants its space before "?".
    Ok(if options.language.is_some() {
        close_marks(&text)
    } else {
        text
    })
}

#[cfg(not(target_arch = "aarch64"))]
fn hear(_: &mut Option<()>, _: &Path, _: &str) -> Result<String, String> {
    Err("needs an Apple chip".into())
}

/// Waits until the helper process has ended by itself; for the tests.
#[cfg(test)]
fn ended(limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        let mut slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
        if slot
            .as_mut()
            .is_none_or(|w| !matches!(w.child.try_wait(), Ok(None)))
        {
            return true;
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// The one helper process belongs to one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    /// A stand-in for the helper process: a shell script.
    fn script(name: &str, body: &str) -> PathBuf {
        let file =
            std::env::temp_dir().join(format!("orbitbot-worker-{name}-{}", std::process::id()));
        std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        file
    }

    #[test]
    fn a_helper_that_crashes_hangs_or_ends_is_replaced() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (model, wav) = (Path::new("/m"), &json!({"wav": "/w"}));
        let long = Duration::from_secs(10);
        let good = script(
            "good",
            "while read -r line; do echo '{\"text\":\" Hallo. \"}'; done",
        );
        assert_eq!(ask(&good, model, wav, long), Ok("Hallo.".into()));
        assert!(
            !ended(Duration::from_millis(50)),
            "it stays for the next one"
        );
        // Killed in between: the next recording starts a new one.
        let mut slot = WORKER.lock().unwrap();
        slot.as_mut().unwrap().child.kill().unwrap();
        slot.as_mut().unwrap().child.wait().unwrap();
        drop(slot);
        assert_eq!(ask(&good, model, wav, long), Ok("Hallo.".into()));
        stop(None);
        let crash = script("crash", "read -r line; kill -ABRT $$");
        assert!(ask(&crash, model, wav, long).is_err());
        assert!(WORKER.lock().unwrap().is_none());
        let hang = script("hang", "exec sleep 60");
        let start = Instant::now();
        assert!(ask(&hang, model, wav, Duration::from_millis(300)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
        let error = script("error", "read -r line; echo '{\"error\":\"no\"}'");
        assert_eq!(ask(&error, model, wav, long), Err("no".into()));
        stop(None);
        for file in [good, crash, hang, error] {
            let _ = std::fs::remove_file(file);
        }
    }

    /// Deleting a model while it works waits for the answer, then nothing holds the file any more.
    #[test]
    fn deleting_waits_for_the_recording_at_work() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let slow = script(
            "slow",
            "read -r line; sleep 1; echo '{\"text\":\"Da.\"}'; read -r line",
        );
        let program = slow.clone();
        let works = std::thread::spawn(move || {
            ask(
                &program,
                Path::new("/m"),
                &json!({}),
                Duration::from_secs(10),
            )
        });
        std::thread::sleep(Duration::from_millis(300));
        stop(Some(Path::new("/m")));
        assert!(WORKER.lock().unwrap().is_none());
        assert_eq!(works.join().unwrap(), Ok("Da.".into()));
        let _ = std::fs::remove_file(slow);
    }

    #[test]
    fn a_long_recording_is_cut_where_it_is_quiet() {
        let mut sound = vec![0.5; 70 * RATE];
        sound[25 * RATE..26 * RATE].fill(0.0);
        let cut = pieces(&sound, 30 * RATE);
        assert!((25 * RATE..26 * RATE).contains(&cut[0].len()));
        assert!(cut.iter().all(|piece| piece.len() <= 30 * RATE));
        assert_eq!(cut.concat(), sound);
        assert_eq!(pieces(&sound, usize::MAX).len(), 1);
        assert_eq!(pieces(&[], 30 * RATE).len(), 1);
    }

    #[test]
    fn marks_stand_at_their_word() {
        let heard = close_marks("Käse , Brot und .NET . Kommst du ? Ja ...");
        assert_eq!(heard, "Käse, Brot und .NET. Kommst du? Ja...");
        assert_eq!(close_marks(""), "");
    }

    #[test]
    fn a_wav_file_is_read_past_its_filler() {
        let mut file =
            b"RIFF\0\0\0\0WAVEfmt \x02\0\0\0xxFLLR\x03\0\0\0abc\0data\x04\0\0\0".to_vec();
        file.extend([0, 0x40, 0, 0x80]);
        assert_eq!(samples(&file).unwrap(), [0.5, -1.0]);
        for bad in [&b""[..], b"RIFF", b"RIFF\0\0\0\0WAVEfmt \xff\xff\xff\xff"] {
            assert!(samples(bad).is_err());
        }
    }

    /// The real thing, by hand: `ORBITBOT_TEST_MODEL=<gguf> ORBITBOT_TEST_AUDIO=<files split by :>`,
    /// and for a model that must be told `ORBITBOT_TEST_LANG=de ORBITBOT_TEST_LONGEST=30`.
    #[test]
    #[ignore = "needs a model file"]
    #[cfg(target_arch = "aarch64")]
    fn a_real_model_hears() {
        let model = PathBuf::from(std::env::var_os("ORBITBOT_TEST_MODEL").unwrap());
        let mut hears = None;
        for audio in std::env::var("ORBITBOT_TEST_AUDIO").unwrap().split(':') {
            let to = std::env::temp_dir().join(format!("orbitbot-real-{}.wav", std::process::id()));
            let start = Instant::now();
            wav(Path::new(audio), &to).unwrap();
            let converted = start.elapsed();
            let lang = std::env::var("ORBITBOT_TEST_LANG").ok();
            let longest = std::env::var("ORBITBOT_TEST_LONGEST").ok();
            let longest = longest.map(|s| s.parse::<usize>().unwrap());
            let line = json!({ "wav": to, "lang": lang, "longest": longest }).to_string();
            let start = Instant::now();
            let heard = hear(&mut hears, &model, &line).unwrap();
            println!(
                "{audio}\n  convert {converted:?}, hear {:?}\n  {heard}",
                start.elapsed()
            );
            std::fs::remove_file(&to).unwrap();
        }
    }
}
