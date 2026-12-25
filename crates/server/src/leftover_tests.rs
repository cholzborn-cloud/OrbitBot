//! What runs on after its work is done, straight on a Mac, in the real sandbox: a check script leaves
//! nothing behind; what a command started runs on until its Orbi is paused or stopped.

use crate::computer::{Computer, MacRoots};
use crate::runner::{App, test_app_on};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Lab {
    app: Arc<App>,
    roots: MacRoots,
    bot: String,
    other: String,
}

fn lab() -> Lab {
    let dir = crate::runner::test_dir().canonicalize().unwrap();
    // Six characters: the sandbox leaves room for the paths of sockets.
    let tmp = std::env::temp_dir().join(&crate::short_id()[..6]);
    let roots = MacRoots::open(&dir.join("d"), &dir.join("p"), &tmp).unwrap();
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let data = dir.join("d");
    let pc = Computer::parse(
        "mac",
        dir.join("ws").display().to_string(),
        dir.join("bin"),
        7420,
    );
    let app = test_app_on(data, pc.unwrap().with_mac(roots.clone()));
    let bot = |name: &str| {
        let bot = app
            .db
            .create_bot(name, None, "claude", None, None, false)
            .id;
        let (prompts, data) = (app.prompt_library(), &app.cfg.data_dir);
        app.pc
            .prepare_run(&bot, "claude", &prompts, data, None, Duration::ZERO, &[])
            .unwrap();
        bot
    };
    let (bot, other) = (bot("Eins"), bot("Zwei"));
    Lab {
        app,
        roots,
        bot,
        other,
    }
}

fn alive(pid: i32) -> bool {
    let state = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output();
    let state = String::from_utf8(state.unwrap().stdout).unwrap();
    !state.trim().is_empty() && !state.starts_with('Z')
}

fn gone(pid: i32) -> bool {
    let start = Instant::now();
    while alive(pid) {
        if start.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Waits for the number `script` wrote into `file` of the Orbi's home.
fn number(lab: &Lab, bot: &str, file: &str) -> i32 {
    let file = lab.roots.orbi(bot).join("home").join(file);
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&file)
            && text.ends_with('\n')
        {
            return text.trim().parse().unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no {file:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A program an Orbi's command starts and leaves running.
fn leftover(lab: &Lab, bot: &str) -> i32 {
    let script = "nohup sleep 60 >/dev/null 2>&1 & echo $!".to_string();
    let out = lab
        .app
        .pc
        .command("sh", &["-c".into(), script], &[], Some(bot))
        .output()
        .unwrap();
    let pid = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    assert!(alive(pid), "{}", String::from_utf8_lossy(&out.stderr));
    pid
}

/// Everything a script can leave: a child, one that ignores the hang-up, and one in a session of
/// its own that lost its parent.
const LEAVES: &str = r#"sleep 60 >/dev/null 2>&1 &
echo $! > "$HOME/child"
nohup sleep 60 >/dev/null 2>&1 &
echo $! > "$HOME/nohup"
/usr/bin/perl -MPOSIX -e 'fork and exit; POSIX::setsid(); open F, ">", "$ENV{HOME}/session"; print F "$$\n"; close F; sleep 60' >/dev/null 2>&1
while [ ! -s "$HOME/session" ]; do sleep 0.1; done
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_check_script_leaves_nothing_behind() {
    let lab = lab();
    let kept = leftover(&lab, &lab.bot);
    let script = format!("{LEAVES}echo news");
    let look = crate::routine::check::look(&lab.app, &lab.bot, &script, Vec::new(), true).await;
    assert_eq!(look.unwrap().news, "news");
    for file in ["child", "nohup", "session"] {
        let pid = number(&lab, &lab.bot, file);
        assert!(gone(pid), "{file} runs on");
    }
    assert!(
        alive(kept),
        "what a command of the Orbi started is not the script's"
    );
    lab.app.pc.stop_all().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_ends_what_a_resting_orbi_left_running() {
    let lab = lab();
    let (mine, others) = (leftover(&lab, &lab.bot), leftover(&lab, &lab.other));
    assert!(lab.app.pause(&lab.bot, true));
    assert!(gone(mine), "runs on after the pause");
    assert!(alive(others), "another Orbi's");
    lab.app.pause(&lab.bot, false);
    // The queue waits until the pause is through with its ending, and so does this.
    while lab.app.while_idle(&lab.bot, || ()).is_none() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let again = leftover(&lab, &lab.bot);
    assert!(alive(again));
    lab.app.pc.stop_all().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_what_a_resting_orbi_left_running() {
    let lab = lab();
    let (mine, others) = (leftover(&lab, &lab.bot), leftover(&lab, &lab.other));
    let (app, bot) = (lab.app.clone(), lab.bot.clone());
    let stopped = tokio::task::spawn_blocking(move || app.stop(&bot)).await;
    assert_eq!(stopped.unwrap(), (false, 0));
    assert!(gone(mine), "runs on after the stop");
    assert!(alive(others), "another Orbi's");
    lab.app.pc.stop_all().unwrap();
}
