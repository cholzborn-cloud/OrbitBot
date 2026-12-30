//! Closes the tabs `botctl product` left open. A stop, the time limit of the harness and a crash end `botctl`
//! without a word, mostly with everything it started. So a second process, which belongs to nobody, holds the end
//! of a pipe: it hears that `botctl` is gone and closes what is left.

use super::pages;
use std::io::{BufRead, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};

/// `botctl product --keep` starts `--keep-on` and ends: that one then has no parent whose end would end it, too.
const START: &str = "--keep";
const STAY: &str = "--keep-on";
/// The last line: nothing is left to close.
const DONE: &str = "done";

pub struct Keeper {
    line: ChildStdin,
    /// What the empty tabs are called until they have a number.
    pub mark: String,
}

impl Keeper {
    pub fn start(address: &str) -> Option<Keeper> {
        let mut child = quiet(START, Stdio::piped()).spawn().ok()?;
        let line = child.stdin.take()?;
        if !child.wait().ok()?.success() {
            return None;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let mark = format!("about:blank#orbitbot-{}-{now}", std::process::id());
        let mut keeper = Keeper { line, mark };
        // The address holds a key: it never stands in the arguments, which every program can read.
        let head = format!("{address}\n{}", keeper.mark);
        keeper.say(&head).then_some(keeper)
    }

    /// `false`: nobody is there to close anything.
    pub fn say(&mut self, line: &str) -> bool {
        writeln!(self.line, "{line}").is_ok()
    }

    pub fn done(mut self) {
        self.say(DONE);
    }
}

fn quiet(word: &str, stdin: Stdio) -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(std::env::current_exe().unwrap_or_else(|_| "botctl".into()));
    command
        .args(["product", word])
        .stdin(stdin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    command
}

/// The two inner commands; `None` for everything else.
pub fn inner(words: &[String]) -> Option<Result<(String, u8), String>> {
    let done = match words {
        [word] if word == START => quiet(STAY, Stdio::inherit())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string()),
        [word] if word == STAY => {
            stay();
            Ok(())
        }
        _ => return None,
    };
    Some(done.map(|()| (String::new(), 0)))
}

fn stay() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (over, wait) = mpsc::channel();
    let (lines, end) = (heard.clone(), over.clone());
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            lines.lock().unwrap_or_else(|e| e.into_inner()).push(line);
        }
        let _ = end.send(());
    });
    // A stop asks everything of the Orbi to end, this process too: it closes the tabs first.
    std::thread::spawn(move || {
        asked_to_end();
        let _ = over.send(());
    });
    let _ = wait.recv();
    let heard = heard.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let [address, mark, tabs @ ..] = &heard[..]
        && tabs.last().is_none_or(|last| last != DONE)
    {
        let _ = pages::close_left(address, mark, tabs);
    }
}

/// Waits for a signal that asks to end; for ever when signals cannot be heard.
fn asked_to_end() {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let heard = runtime.is_ok_and(|runtime| {
        runtime.block_on(async {
            let kinds = [
                SignalKind::terminate(),
                SignalKind::interrupt(),
                SignalKind::hangup(),
            ];
            let [Ok(mut term), Ok(mut int), Ok(mut hup)] = kinds.map(signal) else {
                return false;
            };
            tokio::select! { _ = term.recv() => {}, _ = int.recv() => {}, _ = hup.recv() => {} }
            true
        })
    });
    if !heard {
        loop {
            std::thread::park();
        }
    }
}
