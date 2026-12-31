//! The first tests need nothing. The others drive the real Google Chrome with the real `agent-browser`
//! in the real sandboxes, on a page of their own; without one of the two they say so and pass:
//!
//!   ORBITBOT_AGENT_BROWSER=<file> cargo test -p orbitbot-server --bin orbitbotd mac_browser -- --nocapture

use super::*;

fn clients(roots: &[&str]) -> (Clients, Vec<mpsc::UnboundedReceiver<String>>) {
    let mut clients = Clients::default();
    let ends = roots
        .iter()
        .map(|root| {
            let (send, end) = mpsc::unbounded_channel();
            clients.enter(root.to_string(), send);
            end
        })
        .collect();
    (clients, ends)
}

fn goes(clients: &mut Clients, text: &str) -> Option<(u64, String)> {
    match clients.answer(text) {
        Some(Goes::Client(client, text)) => Some((client, text)),
        _ => None,
    }
}

#[test]
fn two_clients_with_the_same_numbers_get_their_own_answers() {
    let (mut all, _ends) = clients(&["A", "B"]);
    let mut ask = |client| {
        let call = all.call(client, r#"{"id":1,"method":"Target.getTargets"}"#);
        serde_json::from_str::<Value>(&call.unwrap()).unwrap()
    };
    let (first, second) = (ask(1), ask(2));
    assert_eq!(
        (&first["sessionId"], &second["sessionId"]),
        (&json!("A"), &json!("B"))
    );
    assert_ne!(first["id"], second["id"]);
    let answer = |id: &Value, root: &str| {
        format!(r#"{{"id":{id},"result":{{"id":7}},"sessionId":"{root}"}}"#)
    };
    let own = r#"{"id":1,"result":{"id":7}}"#.to_string();
    let to_second = goes(&mut all, &answer(&second["id"], "B"));
    assert_eq!(to_second, Some((2, own.clone())));
    let to_first = goes(&mut all, &answer(&first["id"], "A"));
    assert_eq!(to_first, Some((1, own)));
    // Nobody waits for it any more.
    assert_eq!(goes(&mut all, &answer(&first["id"], "A")), None);
}

#[test]
fn what_a_page_says_goes_to_the_one_who_opened_it() {
    let (mut all, _ends) = clients(&["A", "B"]);
    let attached =
        r#"{"method":"Target.attachedToTarget","params":{"sessionId":"P","x":1},"sessionId":"B"}"#;
    let seen = r#"{"method":"Target.attachedToTarget","params":{"sessionId":"P","x":1}}"#;
    assert_eq!(goes(&mut all, attached), Some((2, seen.into())));
    // Half of a surrogate pair is no valid Unicode, but pages have it.
    let event = r#"{"method":"Page.x","params":{"text":"\ud83d"},"sessionId":"P"}"#;
    assert_eq!(goes(&mut all, event), Some((2, event.into())));
    let call = all.call(2, r#"{"id":4,"method":"Page.reload","sessionId":"P"}"#);
    assert!(call.unwrap().contains(r#""sessionId":"P""#));
    all.leave(2);
    assert_eq!(goes(&mut all, event), None);
    assert!(all.calls.is_empty());
}

#[test]
fn chrome_speaks_the_language_of_the_app() {
    let of = |locale: &str| {
        let mut args = arguments(Path::new("/p"), locale);
        args.retain(|a| a.contains("lang="));
        args
    };
    assert_eq!(
        of("de_DE.UTF-8"),
        ["--lang=de-DE", "--accept-lang=de-DE,de,en-US,en"]
    );
    assert_eq!(
        of("en_US.UTF-8"),
        ["--lang=en-US", "--accept-lang=en-US,en"]
    );
    assert!(of("C.UTF-8").is_empty() && of("").is_empty());
}

#[test]
fn only_the_whole_token_opens() {
    assert!(same("abc", "abc"));
    for wrong in ["", "ab", "abd", "abcd"] {
        assert!(!same(wrong, "abc"), "{wrong}");
    }
}

#[test]
fn only_the_question_for_the_version_is_answered_without_chrome() {
    let answer = version_answer(r#"{"id":1,"method":"Browser.getVersion"}"#).unwrap();
    assert!(answer.starts_with(r#"{"id":1,"result":{"#), "{answer}");
    assert_eq!(
        version_answer(r#"{"id":1,"method":"Target.getTargets"}"#),
        None
    );
}

/// Starts the plain program instead of a sandbox and has one free port for the browser.
#[derive(Debug)]
struct PlainJail {
    programs: PathBuf,
    port: u16,
}

impl PlainJail {
    fn new(programs: &Path) -> PlainJail {
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        PlainJail {
            programs: programs.into(),
            port: free.local_addr().unwrap().port(),
        }
    }
}

impl Jail for PlainJail {
    fn command(
        &self,
        _: crate::computer::Profile<'_>,
        _: Option<&str>,
        bin: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<std::process::Command, String> {
        let mut command = std::process::Command::new(self.programs.join("bin").join(bin));
        command.args(args).envs(env.iter().map(|(k, v)| (k, v)));
        Ok(command)
    }
    fn prepare(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn read(&self, _: &str, _: &str, _: &str) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
    fn stop(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn stop_all(&self) -> Result<(), String> {
        Ok(())
    }
    fn end_oneshot(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn pause(&self, _: &str, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn browser_port(&self, _: &str) -> Result<u16, String> {
        Ok(self.port)
    }
}

#[tokio::test]
async fn a_page_that_waits_for_a_code_outlives_the_quiet_time() {
    let (to_chrome, mut said) = mpsc::unbounded_channel();
    let browser = Arc::new(Browser {
        bot: "ab".into(),
        jail: Arc::new(PlainJail::new(Path::new("/unused"))),
        to_chrome,
        clients: Mutex::default(),
        gone: watch::Sender::new(false),
    });
    let idle = Duration::from_millis(100);
    let (working, patience) = (watch::Sender::new(false), watch::Sender::new(CODE_WAIT));
    let quiet = browser
        .clone()
        .end_when_idle(working.subscribe(), patience.subscribe(), idle);
    let quiet = tokio::spawn(quiet);
    tokio::time::sleep(idle * 5).await;
    assert!(said.try_recv().is_err(), "it ended while the code was due");
    patience.send_replace(idle);
    let last = tokio::time::timeout(Duration::from_secs(10), said.recv()).await;
    assert!(last.unwrap().unwrap().contains("Browser.close"));
    browser.gone.send_replace(true);
    quiet.await.unwrap();
}

/// The whole way from the login to the browser, with a stand-in for `agent-browser` whose page wants a
/// code.
#[test]
fn a_login_that_wants_a_code_keeps_its_page_until_the_next_run() {
    use crate::browser_form::End;
    use crate::vault::{Login, login_answer};
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::runner::test_dir().canonicalize().unwrap();
    let roots = MacRoots::open(&dir.join("d"), &dir.join("p"), &dir.join("t")).unwrap();
    for folder in ["d/bots/ab/workspace", "p/bin"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let script = r#"#!/bin/sh
asked=$(cat)
case "$asked" in
*'stringify(orbitForms.login()'*) r='{\"url\":\"https://schule.example/login\",\"password\":true,\"otp\":1,\"submit\":true}';;
*) r='{\"ok\":true}';;
esac
steps=
for _ in $(printf '%s' "$asked" | grep -o '\["[a-z]*",'); do steps="$steps,{\"success\":true,\"result\":{\"result\":\"$r\"}}"; done
printf '[%s]' "${steps#,}"
"#;
    let driver = dir.join("p/bin").join(COMMAND);
    std::fs::write(&driver, script).unwrap();
    std::fs::set_permissions(&driver, std::fs::Permissions::from_mode(0o755)).unwrap();
    let jail = PlainJail::new(&roots.programs);
    let mut pc = crate::computer::Computer::parse("mac", "/unused".into(), dir.join("b"), 0)
        .unwrap()
        .with_mac(roots)
        .with_jail(Arc::new(jail));
    pc.set_browsers(IDLE, || Some(PathBuf::from("/")));
    let app = crate::runner::test_app_on(dir.join("d"), pc.clone());
    app.browser.store(true, Ordering::Relaxed);
    let entry = json!({"url": "https://schule.example/login", "username": "benutzer-x9", "password": "pass-1234"});
    app.vault
        .save(&app.db, None, "schule", "login", &entry)
        .unwrap();
    let browsers = pc.browsers();
    browsers.open("ab").unwrap();
    browsers.run_started("ab");
    let door = browsers.door("ab").unwrap();
    assert_eq!(*door.patience.borrow(), IDLE);

    let login = app.browser_login("ab", "schule", None, None).unwrap();
    let Login::Done(answer) = login else {
        panic!("the login gave no answer");
    };
    assert_eq!(answer["status"], "needs_code", "{answer}");
    browsers.run_ended("ab");
    assert_eq!(*door.patience.borrow(), CODE_WAIT);
    browsers.run_started("ab");
    assert_eq!(*door.patience.borrow(), IDLE);

    // A tap on the phone is waited for like a code, a refused login is not.
    app.keep_page_for_code("ab", &login_answer(&End::Refused, "schule", false));
    assert_eq!(*door.patience.borrow(), IDLE);
    app.keep_page_for_code("ab", &login_answer(&End::NeedsConfirm, "schule", false));
    assert_eq!(*door.patience.borrow(), CODE_WAIT);
    browsers.close("ab");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "macos")]
mod real {
    use super::*;
    use crate::computer::Computer;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::process::{Command, Output};

    const ME: &str = "ab01cd23";
    const OTHER: &str = "ef45ab67";

    const PAGE: &str = r#"<!doctype html><title>Lab</title><body style="background:#0a0">
<form onsubmit="event.preventDefault();document.title='sent '+document.getElementById('n').value;document.cookie='seen=yes;max-age=9999'">
<label>Name <input id="n"></label><button>Senden</button></form>
<input type="file" id="f"><a id="d" download="down.txt" href="data:text/plain,page%20file">Laden</a>
<p id="c"></p><script>c.textContent='cookie:'+document.cookie</script>"#;

    /// A server with two Orbis, a page and the real browser.
    struct Lab {
        dir: PathBuf,
        tmp: PathBuf,
        pc: Computer,
        page: String,
    }

    impl Lab {
        fn new(idle: Duration) -> Option<Lab> {
            Lab::with(idle, chrome)
        }

        fn with(idle: Duration, find: fn() -> Option<PathBuf>) -> Option<Lab> {
            let driver = std::env::var_os("ORBITBOT_AGENT_BROWSER").map(PathBuf::from);
            let (Some(driver), Some(_)) = (driver, chrome()) else {
                eprintln!("skipped: needs Google Chrome and ORBITBOT_AGENT_BROWSER");
                return None;
            };
            // Short: its sockets have to fit into 104 bytes.
            let id = &crate::short_id()[..6];
            let tmp = std::env::temp_dir().join(id);
            let dir = std::env::temp_dir().join(format!("{id}_"));
            let roots = MacRoots::open(&dir.join("d"), &dir.join("p"), &tmp).unwrap();
            let dir = dir.canonicalize().unwrap();
            for folder in ["d/api", "d/prompts", "p/bin", "b"] {
                std::fs::create_dir_all(dir.join(folder)).unwrap();
            }
            std::fs::copy(driver, dir.join("p/bin").join(COMMAND)).unwrap();
            let workspace = dir.display().to_string();
            let mut pc = Computer::parse("mac", workspace, dir.join("b"), 7420)
                .unwrap()
                .with_mac(roots);
            pc.set_browsers(idle, find);
            let mut lab = Lab {
                dir,
                tmp,
                pc,
                page: String::new(),
            };
            lab.run(ME);
            lab.show_page();
            Some(lab)
        }

        /// The page is on a port of the Orbi: no other one of this Mac opens in its browser.
        fn show_page(&mut self) {
            let port = self.port(ME) + 1;
            let page = format!("http://127.0.0.1:{port}/");
            if self.page != page {
                serve(port);
                self.page = page;
            }
        }

        fn run(&self, bot: &str) {
            let data = self.dir.join("d");
            self.pc
                .prepare_run(bot, "claude", &data, &data, None, Duration::ZERO, &[])
                .unwrap();
        }

        fn port(&self, bot: &str) -> u16 {
            let file = std::fs::read(self.dir.join(format!("d/sandbox/{bot}.json"))).unwrap();
            let ports: Value = serde_json::from_slice(&file).unwrap();
            ports["portBase"].as_u64().unwrap() as u16
        }

        fn own(&self, bot: &str) -> PathBuf {
            self.dir.join("d/bots").join(bot)
        }

        fn address(&self, bot: &str) -> String {
            let config = std::fs::read(self.own(bot).join(CONFIG)).unwrap();
            let config: Value = serde_json::from_slice(&config).unwrap();
            config["cdp"].as_str().unwrap().into()
        }

        fn sh(&self, bot: &str, script: &str) -> Output {
            let args = ["-c", script].map(String::from);
            self.pc
                .command("/bin/sh", &args, &[], Some(bot))
                .output()
                .unwrap()
        }

        /// One command of the browser, as `botctl browser` starts it.
        #[track_caller]
        fn browse(&self, script: &str) -> String {
            let profile = self.own(ME).join("browser");
            let line = format!(
                "agent-browser --profile {} --session orbitbot-{ME} {script}",
                profile.display()
            );
            let out = self.sh(ME, &line);
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{script}: {text} {error}");
            text.trim().into()
        }

        /// macOS checks a Chrome it has never started. That can take longer than one command waits.
        fn browse_new(&self, script: &str) {
            for _ in 0..6 {
                let started = Instant::now();
                let line = format!("agent-browser --session orbitbot-{ME} {script}");
                let out = self.sh(ME, &line);
                println!("{:.1} s: {out:?}", started.elapsed().as_secs_f32());
                if out.status.success() {
                    return;
                }
            }
            panic!("Chrome does not start");
        }

        fn chromes(&self) -> usize {
            self.chrome_ids().len()
        }

        /// The process ids of the running Chromes with this profile
        fn chrome_ids(&self) -> Vec<String> {
            let profile = self.own(ME).join(PROFILE).display().to_string();
            let list = Command::new("/bin/ps")
                .args(["-axww", "-o", "pid=,command="])
                .output()
                .unwrap();
            String::from_utf8_lossy(&list.stdout)
                .lines()
                .filter(|line| line.contains(&profile) && line.contains("MacOS/Google Chrome --"))
                .filter_map(|line| Some(line.split_whitespace().next()?.into()))
                .collect()
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            for bot in [ME, OTHER] {
                let _ = self.pc.stop_run(bot, &self.dir.join("d"));
            }
            let _ = std::fs::remove_dir_all(&self.dir);
            let _ = std::fs::remove_dir_all(&self.tmp);
        }
    }

    fn serve(port: u16) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = stream.read(&mut [0; 4096]);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        PAGE.len()
                    );
                    let _ = stream.write_all(format!("{head}{PAGE}").as_bytes());
                });
            }
        });
    }

    /// The first line of the answer to a WebSocket request.
    fn knock(address: &str, origin: &str) -> String {
        let rest = address.strip_prefix("ws://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        let limit = Some(Duration::from_secs(25));
        stream.set_read_timeout(limit).unwrap();
        write!(
            stream,
            "GET /{path} HTTP/1.1\r\nHost: {host}\r\n{origin}Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: h0/ESucuQOn8Mi4cfoE7uQ==\r\n\r\n"
        )
        .unwrap();
        let mut answer = [0; 32];
        let read = stream.read(&mut answer).unwrap();
        let answer = String::from_utf8_lossy(&answer[..read]);
        answer.lines().next().unwrap_or("").into()
    }

    #[test]
    fn an_orbi_fills_a_form_clicks_and_takes_a_picture() {
        let Some(mut lab) = Lab::new(IDLE) else {
            return;
        };
        assert!(lab.pc.can_browse());
        assert_eq!(lab.chromes(), 0, "Chrome starts with the first command");
        lab.browse(&format!("open {}", lab.page));
        assert_eq!(lab.chromes(), 1);
        lab.browse("fill '#n' 'Käthe 🌻'");
        lab.browse("click button");
        assert_eq!(lab.browse("get title"), "sent Käthe 🌻");
        let picture = lab.own(ME).join("workspace/page.png");
        lab.browse(&format!("screenshot {}", picture.display()));
        let bytes = std::fs::read(&picture).unwrap();
        assert!(bytes.starts_with(b"\x89PNG") && bytes.len() > 1000);
        // A second session joins the one Chrome, and the first goes on when it leaves.
        let second = lab.sh(
            ME,
            "agent-browser --session two get title && agent-browser --session two close",
        );
        let seen = String::from_utf8_lossy(&second.stdout).into_owned();
        assert!(seen.contains("sent Käthe 🌻"), "{second:?}");
        assert_eq!(lab.browse("get title"), "sent Käthe 🌻");
        assert_eq!(lab.chromes(), 1);

        // The login lives on after a stop, and the next run finds a new Chrome.
        lab.pc.stop_run(ME, &lab.dir).unwrap();
        assert_eq!(lab.chromes(), 0);
        lab.run(ME);
        lab.show_page(); // the Orbi has other ports now: on one of the old ones somebody listens
        lab.browse(&format!("open {}", lab.page));
        assert_eq!(lab.browse("get text '#c'"), "cookie:seen=yes");
    }

    static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

    /// With a copy of Chrome; the user's own is only read. The worst case: the old one is gone at once.
    /// The updater of Chrome keeps its files until it is started again.
    #[test]
    fn an_update_of_chrome_needs_nobody() {
        let Some(mut lab) = Lab::with(IDLE, || COPY.get().cloned()) else {
            return;
        };
        let app = lab.dir.join("Google Chrome.app");
        let copy = || {
            let done = Command::new("/bin/cp")
                .arg("-cR")
                .args([&chrome().unwrap(), &app])
                .status();
            assert!(done.unwrap().success());
        };
        copy();
        COPY.set(app.clone()).unwrap();
        lab.run(ME);
        lab.show_page();
        lab.browse_new(&format!("open {}", lab.page));
        let before = lab.chrome_ids();
        assert_eq!(before.len(), 1);
        std::fs::remove_dir_all(&app).unwrap();
        copy();
        // Still the same run. The old one goes on or, when it misses a file, ends and the new one starts.
        let line = format!(
            "agent-browser --session orbitbot-{ME} open {} && agent-browser --session orbitbot-{ME} get title",
            lab.page
        );
        let old = lab.sh(ME, &line);
        println!("the old Chrome after the update: {old:?}");
        lab.pc.finish_run(ME, &lab.dir).unwrap();
        lab.run(ME);
        assert!(!lab.chrome_ids().contains(&before[0]));
        lab.show_page();
        lab.browse_new(&format!("open {}", lab.page));
        assert_eq!(lab.browse("get title"), "Lab");
    }

    /// About two minutes: `… mac_browser -- --ignored --nocapture`
    #[test]
    #[ignore = "needs node next to Google Chrome and ORBITBOT_AGENT_BROWSER"]
    fn saved_logins_are_filled_in_like_in_the_container() {
        let Some(lab) = Lab::new(IDLE) else { return };
        let app = crate::runner::test_app_on(lab.dir.join("d"), lab.pc.clone());
        app.browser.store(true, Ordering::Relaxed);
        let port = lab.port(ME) + 2; // it takes the next one, too
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/web/fixtures/form-lab.mjs"
        );
        let mut site = Command::new("node")
            .args([script, &port.to_string()])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::browser_form::lab::logins(&app, ME, &format!("http://127.0.0.1:{port}"));
        }));
        let _ = site.kill();
        let _ = site.wait();
        done.unwrap();
    }

    #[test]
    fn files_go_in_and_out_through_the_workspace_only() {
        let Some(lab) = Lab::new(IDLE) else { return };
        let work = lab.own(ME).join("workspace");
        std::fs::write(work.join("up.txt"), "hello").unwrap();
        lab.browse(&format!("open {}", lab.page));
        lab.browse(&format!("upload '#f' {}", work.join("up.txt").display()));
        let read = "eval \"document.getElementById('f').files[0].text()\"";
        assert!(lab.browse(read).contains("hello"));
        lab.browse("click '#d'");
        let down = work.join("downloads/down.txt");
        let started = Instant::now();
        while !std::fs::read(&down).is_ok_and(|file| file == b"page file") {
            assert!(started.elapsed() < Duration::from_secs(10), "no download");
            std::thread::sleep(Duration::from_millis(100));
        }
        // The Orbi's logins stay closed for a page, whatever tells the browser to open them.
        let home = lab.own(ME).join("home/secret.txt");
        std::fs::write(&home, "secret").unwrap();
        let profile = lab.own(ME).join("browser");
        let line = |file: &Path| {
            format!(
                "agent-browser --profile {} --session orbitbot-{ME} open file://{} ; agent-browser --session orbitbot-{ME} get text body",
                profile.display(),
                file.display()
            )
        };
        let shows = |file: &Path, text: &str| {
            let out = lab.sh(ME, &line(file));
            String::from_utf8_lossy(&out.stdout).contains(text)
        };
        assert!(
            shows(&work.join("up.txt"), "hello"),
            "the probe proves nothing"
        );
        assert!(!shows(&home, "secret"));
    }

    #[test]
    fn nobody_else_gets_into_the_browser() {
        let Some(lab) = Lab::new(IDLE) else { return };
        lab.run(OTHER);
        let address = lab.address(ME);
        let port = lab.port(ME);
        let refused = |answer: String| assert!(answer.contains("404"), "{answer}");
        refused(knock(&address, "Origin: http://evil.example\r\n"));
        refused(knock(&format!("{address}0"), ""));
        refused(knock(&format!("ws://127.0.0.1:{port}/json/version"), ""));
        assert_eq!(lab.chromes(), 0, "a wrong token starts nothing");
        // Another Orbi neither reads the token nor reaches the port, also when it knows both.
        let config = lab.own(ME).join(CONFIG).display().to_string();
        assert!(!lab.sh(OTHER, &format!("cat {config}")).status.success());
        let probe = |bot: &str| lab.sh(bot, &format!("nc -z -w 3 127.0.0.1 {port}"));
        assert!(probe(ME).status.success(), "the probe proves nothing");
        assert!(!probe(OTHER).status.success());
        let stolen = lab.sh(
            OTHER,
            &format!("unset AGENT_BROWSER_CONFIG; agent-browser --session x --cdp {address} open about:blank"),
        );
        assert!(!stolen.status.success(), "{stolen:?}");
        assert_eq!(lab.chromes(), 0);
        // Nor does it find the token in the processes of the first one.
        lab.browse("get url");
        let token = address.rsplit('/').next().unwrap();
        let seen = lab.sh(OTHER, "ps eww -ax; sysctl kern.procargs2");
        let seen = [seen.stdout, seen.stderr].concat();
        assert!(!String::from_utf8_lossy(&seen).contains(token));
        // The Orbi cannot lead its own way somewhere else either.
        assert!(!lab.sh(ME, &format!("echo x > {config}")).status.success());
        assert!(knock(&address, "").contains("101"));
    }

    #[test]
    fn a_page_that_waits_for_a_code_is_still_there_in_the_next_run() {
        let Some(lab) = Lab::new(Duration::from_secs(4)) else {
            return;
        };
        lab.browse(&format!("open {}", lab.page));
        lab.pc.wait_for_user(ME);
        lab.pc.finish_run(ME, &lab.dir).unwrap();
        std::thread::sleep(Duration::from_secs(8));
        assert_eq!(lab.chromes(), 1);
        lab.run(ME);
        assert_eq!(lab.browse("get title"), "Lab");
        // Only once: after this run the usual time counts again.
        lab.pc.finish_run(ME, &lab.dir).unwrap();
        std::thread::sleep(Duration::from_secs(8));
        assert_eq!(lab.chromes(), 0);
    }

    #[test]
    fn a_crash_an_old_lock_and_a_quiet_time_need_nobody() {
        let Some(lab) = Lab::new(Duration::from_secs(4)) else {
            return;
        };
        let profile = lab.own(ME).join(PROFILE);
        std::fs::create_dir_all(&profile).unwrap();
        // As if Chrome had crashed while the Mac had another name.
        std::os::unix::fs::symlink("old-name.local-1", profile.join("SingletonLock")).unwrap();
        lab.browse(&format!("open {}", lab.page));
        // Chrome dies in the middle of the work. Only the one with this profile.
        let killed = Command::new("/usr/bin/pkill")
            .args(["-9", "-f", &format!("user-data-dir={}", profile.display())])
            .status()
            .unwrap();
        assert!(killed.success());
        std::thread::sleep(Duration::from_millis(500));
        lab.browse(&format!("open {}", lab.page));
        assert_eq!(lab.browse("get title"), "Lab");
        // While the Orbi works it stays, however long nobody touches it.
        std::thread::sleep(Duration::from_secs(6));
        assert_eq!(lab.chromes(), 1);
        lab.pc.finish_run(ME, &lab.dir).unwrap();
        std::thread::sleep(Duration::from_secs(8));
        assert_eq!(lab.chromes(), 0);
        // The background part of agent-browser from before is still there and finds the new one.
        lab.run(ME);
        lab.browse(&format!("open {}", lab.page));
        assert_eq!(lab.browse("get title"), "Lab");
    }
}
