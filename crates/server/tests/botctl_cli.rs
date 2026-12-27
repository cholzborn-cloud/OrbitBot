//! `botctl` against a server that only writes down what it is sent: every switch has to reach the
//! server (or a file), and a word `botctl` does not know has to be an error, never silence.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// One request as `METHOD PATH BODY`.
type Seen = Arc<Mutex<Vec<String>>>;

fn server() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head_end, length) = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..at]).to_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    break (at + 4, length);
                }
                if n == 0 {
                    break (buf.len(), 0);
                }
            };
            while buf.len() < head_end + length {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let line: Vec<&str> = head.split_whitespace().take(2).collect();
            let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
            log.lock()
                .unwrap()
                .push(format!("{} {body}", line.join(" ")));
            let answer = r#"{"id":"x","botId":"b","text":"ok","status":"done","allow":true}"#;
            let _ = write!(
                stream,
                "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (url, seen)
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("botctl-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("card.json"), r#"{"type":"status","title":"a"}"#).unwrap();
    std::fs::write(dir.join("order.json"), "{}").unwrap();
    std::fs::write(dir.join("facts.txt"), "fact").unwrap();
    std::fs::write(dir.join("look.sh"), "echo neu").unwrap();
    std::fs::write(dir.join("p.png"), "png").unwrap();
    dir
}

struct Run {
    code: i32,
    out: String,
    sent: Vec<String>,
}

fn botctl(dir: &Path, url: &str, seen: &Seen, args: &[&str]) -> Run {
    seen.lock().unwrap().clear();
    let output = Command::new(env!("CARGO_BIN_EXE_botctl"))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("ORBITBOT_URL", url)
        .env("ORBITBOT_TOKEN", "t")
        .output()
        .unwrap();
    Run {
        code: output.status.code().unwrap_or(-1),
        out: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        sent: seen.lock().unwrap().clone(),
    }
}

/// A call as an Orbi writes it, the request it has to make, and what the request has to carry.
type Call = (
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
);

/// Every command and switch that `share/prompts` and `botctl help` name (the prompt test below
/// keeps this list complete). `browser` and `screen` run other programs and are not here.
#[rustfmt::skip]
const CALLS: &[Call] = &[
    (&["bots"], "GET /api/orbi/bots", &[]),
    (&["app", "guide", "Mail Regeln"], "GET /api/orbi/app-guide?topic=Mail%20Regeln", &[]),
    (&["app", "PATCH", "/bots/1", r#"{"name":"N"}"#], "PATCH /api/orbi/app/bots/1", &[r#""name":"N""#]),
    (&["orbi", "add", "Nn", "Jj", "--harness", "h1", "--model", "m1", "--effort", "e1"], "POST /api/orbi/bots",
        &[r#""name":"Nn""#, r#""job":"Jj""#, "h1", "m1", "e1"]),
    (&["orbi", "add", "--model", "m1", "Nn", "Jj"], "POST /api/orbi/bots", &[r#""name":"Nn""#, r#""job":"Jj""#, "m1"]),
    (&["orbi", "update", "o1", "--version", "3", "--name", "Nn", "--job", "Jj", "--harness", "h1", "--model", "m1", "--effort", "e1"],
        "PATCH /api/orbi/bots/o1", &[r#""version":3"#, "Nn", "Jj", "h1", "m1", "e1"]),
    (&["orbi", "update", "--version", "3", "o1", "--name", "Nn"], "PATCH /api/orbi/bots/o1", &["Nn"]),
    (&["orbi", "remove", "o1", "--version", "3"], "DELETE /api/orbi/bots/o1", &[r#""version":3"#]),
    (&["skills"], "GET /api/orbi/skills", &[]),
    (&["skill", "s1"], "GET /api/orbi/skills/s1", &[]),
    (&["skill", "draft", "--json", "order.json"], "POST /api/orbi/skills/draft", &[]),
    (&["teach", "Zeig", "mir"], "POST /api/orbi/teach", &["Zeig mir"]),
    (&["memory", "prompt"], "GET /api/orbi/memory/import/prompt", &[]),
    (&["memory", "import", "facts.txt"], "POST /api/orbi/memory/import", &["fact"]),
    (&["onepassword", "connect"], "POST /api/orbi/onepassword/connect", &[]),
    (&["brain", "search", "Zug", "Plan"], "POST /api/orbi/brain/search", &["Zug Plan"]),
    (&["brain", "read", "a.md", "--heading", "Hh"], "POST /api/orbi/brain/read", &["a.md", "Hh"]),
    (&["brain", "write", "a.md", "--mode", "append", "--text", "Tt"], "POST /api/orbi/brain/write", &["append", "Tt"]),
    (&["history", "--search", "ss", "--before", "7", "--limit", "3", "--chat", "direct"],
        "GET /api/orbi/history?chat=direct&q=ss&before=7&limit=3", &[]),
    (&["history", "--orbi", "Oo"], "GET /api/orbi/history?orbi=Oo", &[]),
    (&["find", "Zug", "Plan", "--limit", "3"], "GET /api/orbi/find?q=Zug%20Plan&limit=3", &[]),
    (&["find", "show", "p1", "Satz"], "POST /api/orbi/find/copy", &[r#""attachment":"p1""#]),
    (&["log", "--limit", "3"], "GET /api/orbi/log?limit=3", &[]),
    (&["task", "note"], "GET /api/orbi/task/note", &[]),
    (&["task", "note", "--goal", "Gg", "--done", "Dd", "--next", "Nn"], "POST /api/orbi/task/note", &["Gg", "Dd", "Nn"]),
    (&["task", "note", "--clear"], "POST /api/orbi/task/note", &[r#""clear":true"#]),
    (&["plugin", "list"], "GET /api/orbi/plugins", &[]),
    (&["plugin", "search", "mail"], "GET /api/orbi/plugins?q=mail", &[]),
    (&["plugin", "tools", "github"], "GET /api/orbi/plugins/tools?plugin=github", &[]),
    (&["plugin", "run", "T", "--json", r#"{"a":1}"#, "--account", "ac1"], "POST /api/orbi/plugins/run", &[r#""a":1"#, "ac1"]),
    (&["plugin", "connect", "gmail"], "POST /api/orbi/plugins/connect", &["gmail"]),
    (&["secret", "list"], "GET /api/orbi/secrets", &[]),
    (&["secret", "run", "n1", "--env", "V", "--", "cmd", "--odd"], "POST /api/orbi/secrets/run", &["n1", r#""V""#, "--odd"]),
    (&["secret", "totp", "n1"], "POST /api/orbi/secrets/totp", &["n1"]),
    (&["browser", "login", "n1", "--url", "https://x.test", "--field", "totp"], "POST /api/orbi/secrets/browser-login",
        &["n1", "https://x.test", "totp"]),
    (&["routine", "list"], "GET /api/orbi/routines ", &[]),
    (&["routines"], "GET /api/orbi/routines ", &[]),
    (&["routine", "list", "--all"], "GET /api/orbi/routines?all=true", &[]),
    (&["routines", "--all"], "GET /api/orbi/routines?all=true", &[]),
    (&["routine", "add", "Nn", "0 9 * * *", "Do", "--no-catch-up"], "POST /api/orbi/routines", &["0 9 * * *", r#""catchUp":false"#]),
    (&["routine", "add", "Nn", "--at", "2027-01-01 06:00", "Do"], "POST /api/orbi/routines", &["2027-01-01 06:00"]),
    (&["routine", "add", "Nn", "0 9 * * *", "Do", "--only-news"], "POST /api/orbi/routines", &[r#""report":"news""#]),
    (&["routine", "update", "r1", "--always"], "PATCH /api/orbi/routines/r1", &[r#""report":"always""#]),
    (&["routine", "update", "r1", "--if-needed"], "PATCH /api/orbi/routines/r1", &[r#""report":"open""#]),
    (&["routine", "add", "Nn", "0 9 * * *", "Do", "--model", "m1", "--program", "h1", "--effort", "e1"], "POST /api/orbi/routines",
        &[r#""model":{"#, r#""model":"m1""#, r#""harness":"h1""#, r#""effort":"e1""#]),
    (&["routine", "update", "r1", "--model", "orbi"], "PATCH /api/orbi/routines/r1", &[r#""model":null"#]),
    (&["routine", "add", "Nn", "0 9 * * *", "Do", "--check-file", "look.sh"], "POST /api/orbi/routines", &[r#""check":"echo neu""#]),
    (&["routine", "update", "r1", "--no-check"], "PATCH /api/orbi/routines/r1", &[r#""check":null"#]),
    (&["routine", "check", "r1"], "POST /api/orbi/routines/r1/check", &[]),
    (&["routine", "add", "Nn", "0 9 * * *", "Do", "--then", "Bea: Schreib es", "--then", "Carl: Prüf es"], "POST /api/orbi/routines",
        &[r#""next":[{"#, r#""botId":"Bea""#, r#""brief":"Schreib es""#, r#""botId":"Carl""#]),
    (&["routine", "update", "r1", "--no-then"], "PATCH /api/orbi/routines/r1", &[r#""next":[]"#]),
    (&["routine", "runs", "r1"], "GET /api/orbi/routines/r1/runs", &[]),
    (&["routine", "update", "r1", "--name", "Nn", "--cron", "0 8 * * *", "--instruction", "Ii", "--pause"],
        "PATCH /api/orbi/routines/r1", &["Nn", "0 8 * * *", "Ii", r#""enabled":false"#]),
    (&["routine", "update", "r1", "--at", "2027-01-01 18:00", "--no-catch-up"], "PATCH /api/orbi/routines/r1",
        &[r#""at":"2027-01-01 18:00""#, r#""catchUp":false"#]),
    (&["routine", "update", "r1", "--resume"], "PATCH /api/orbi/routines/r1", &[r#""enabled":true"#]),
    (&["routine", "remove", "r1"], "DELETE /api/orbi/routines/r1", &[]),
    (&["delegations"], "GET /api/orbi/delegations", &[]),
    (&["ask", "Bea", "Tu"], "POST /api/orbi/ask", &["Bea", "Tu"]),
    (&["ask", "--new", "--no-wait", "--step", "2", "--say", "Ss", "Bea", "Tu"], "POST /api/orbi/ask",
        &[r#""new":true"#, r#""wait":false"#, r#""step":2"#, "Ss"]),
    (&["ask", "--status", "4"], "GET /api/orbi/delegations/4", &[]),
    (&["say", "Hallo"], "POST /api/orbi/say", &["Hallo"]),
    (&["say", "--final", "Hallo"], "POST /api/orbi/say", &[r#""final":true"#]),
    (&["say", "--final", "--next", r#"{"title":"Qq","options":["Aa","Bb"]}"#, "Hallo"], "POST /api/orbi/say", &["next", "Qq"]),
    (&["show", "card.json", "--next", r#"{"title":"Qq","options":["Aa","Bb"]}"#], "POST /api/orbi/show", &["next", "Qq"]),
    (&["task", "now", "Ich suche"], "POST /api/orbi/task/note", &["Ich suche"]),
    // Without quotes too: it stands before `&&` and must not stop the command after it.
    (&["task", "now", "Ich", "suche"], "POST /api/orbi/task/note", &["Ich suche"]),
    (&["say", "--here", "Hallo"], "POST /api/orbi/say", &[r#""here":true"#]),
    (&["say", "--show", "--file", "p.png"], "POST /api/orbi/say", &[r#""show":true"#]),
    (&["show", "card.json", "--text", "Tt", "--text-after", "Aa", "--replace"], "POST /api/orbi/show", &["Tt", "Aa", r#""replace":true"#]),
    (&["weather", "Berlin", "--days", "3", "--day", "1"], "GET /api/orbi/weather?place=Berlin&days=3&day=1", &[]),
    (&["place", "search", "Cafe", "--limit", "3"], "GET /api/orbi/place?q=Cafe&limit=3", &[]),
    (&["draft", "--channel", "email", "--to", "a@b.test", "--subject", "Ss", "--tool", "T", "--account", "ac1", "--file", "p.png", "Body"],
        "POST /api/orbi/draft", &["a@b.test", "Ss", r#""T""#, "ac1", "Body", r#""attachments":["x"]"#]),
    (&["draft", "--to", "a@b.test", "--account", "ac1", "Body"], "POST /api/orbi/draft", &[r#""account":"ac1""#]),
    (&["draft", "--reply-to", "9", "Body"], "POST /api/orbi/draft", &[r#""replyTo":9"#]),
    (&["send", "--to", "a@b.test", "Body"], "POST /api/orbi/send", &["a@b.test", "Body"]),
    (&["send", "--channel", "email", "--to", "a@b.test", "--subject", "Ss", "--tool", "T", "--file", "p.png", "Body"],
        "POST /api/orbi/send", &["Ss", r#""T""#, r#""attachments":["x"]"#]),
    (&["question", r#"{"title":"Qq"}"#], "POST /api/orbi/question", &["Qq"]),
    (&["handoff", "Tu"], "POST /api/orbi/handoff", &["Tu"]),
    (&["approve", "--reason", "geld", "--said", "Ja", "Sum"], "POST /api/orbi/approve", &["geld", "Ja", "Sum"]),
    (&["approve", "--all", r#"{"items":[{"mac":"ls"}]}"#], "POST /api/orbi/approve/batch", &["ls"]),
    (&["cart", "add", "--url", "https://s.test/p", "--name", "Nn", "--price", "12", "--qty", "2", "--variant", "Vv", "--shop", "Ss", "--image", "attachment:1", "--currency", "EUR"],
        "POST /api/orbi/cart", &["https://s.test/p", "Nn", r#""unitCents":12"#, r#""qty":2"#, "Vv", "Ss", "attachment:1", "EUR"]),
    (&["cart", "list"], "GET /api/orbi/cart", &[]),
    (&["cart", "show"], "POST /api/orbi/cart/show", &[]),
    (&["cart", "remove", "5"], "DELETE /api/orbi/app/bots/b/cart/5", &[]),
    (&["cart", "qty", "5", "2"], "PATCH /api/orbi/app/bots/b/cart/5", &[r#""qty":2"#]),
    (&["order", "create", "--json", "order.json", "--text", "Oo"], "POST /api/orbi/orders", &["Oo"]),
    (&["order", "list"], "GET /api/orbi/orders", &[]),
    (&["order", "show", "o1"], "GET /api/orbi/orders/o1", &[]),
    (&["order", "status", "o1", "paid", "--number", "NR1", "--tracking", "DHL:9", "--total", "12", "--note", "Nn"],
        "POST /api/orbi/orders/o1/status", &["paid", "NR1", "DHL:9", r#""totalCents":12"#, "Nn"]),
    (&["parcel", "add", "DHL", "123", "--order", "o1"], "POST /api/orbi/parcels", &["DHL", "123", "o1"]),
    (&["watch", "add", "--url", "https://s.test/p", "--below", "12", "--available", "--name", "Nn", "--variant", "Vv"],
        "POST /api/orbi/watches", &[r#""belowCents":12"#, r#""wantAvailable":true"#, "Nn", "Vv"]),
    (&["watch", "list"], "GET /api/orbi/watches", &[]),
    (&["grant", "request", "--routine", "r1", "--per-order", "10", "--per-month", "20", "--origin", "https://s.test", "--payment", "Pp", "--address", "Aa", "--days", "30", "--what", "Ww"],
        "POST /api/orbi/grants", &["r1", r#""perOrderCents":10"#, r#""perMonthCents":20"#, "https://s.test", "Pp", "Aa", r#""days":30"#, "Ww"]),
    (&["plan"], "GET /api/orbi/mission", &[]),
    (&["plan", "Ziel", "--done-when", "Cc", "--step", "Ee", "--title", "Tt", "--new"], "POST /api/orbi/mission/plan", &["Ziel", "Cc", "Ee", "Tt"]),
    (&["plan", "--revise", "Rr", "--step", "Ee"], "POST /api/orbi/mission/plan", &["Rr"]),
    (&["step", "add", "Tt"], "POST /api/orbi/mission/steps", &["Tt"]),
    (&["step", "start", "2"], "POST /api/orbi/mission/steps/2", &["start"]),
    (&["step", "done", "2", "--file", "p.png"], "POST /api/orbi/mission/steps/2", &["p.png"]),
    (&["step", "done", "2", "--screenshot", "p.png"], "POST /api/orbi/mission/steps/2", &["screenshot"]),
    (&["step", "done", "2", "--url", "https://x.test"], "POST /api/orbi/mission/steps/2", &["https://x.test"]),
    (&["step", "done", "2", "--text", "Tt"], "POST /api/orbi/mission/steps/2", &["Tt"]),
    (&["step", "done", "2", "--command", "ls"], "POST /api/orbi/mission/steps/2", &["command"]),
    (&["step", "fail", "2", "Rr"], "POST /api/orbi/mission/steps/2", &["fail", "Rr"]),
    (&["step", "skip", "2", "Rr"], "POST /api/orbi/mission/steps/2", &["skip", "Rr"]),
    (&["finish"], "POST /api/orbi/mission/finish", &[]),
    (&["finish", "--failed", "Rr"], "POST /api/orbi/mission/finish", &["failed", "Rr"]),
    (&["finish", "--cancel", "Rr"], "POST /api/orbi/mission/finish", &["cancelled", "Rr"]),
    (&["mac", "run", "ls", "--cwd", "/tmp", "--timeout", "30", "--why", "Ww"], "POST /api/orbi/mac/", &["ls", "/tmp", "30", "Ww"]),
    (&["mac", "push", "p.png", "~/p.png", "--overwrite", "--why", "Ww"], "/api/orbi/mac/", &["Ww"]),
    (&["mac", "move", "p.png"], "/api/orbi/mac/move", &["p.png"]),
    (&["mac", "pull", "~/p.png"], "/api/orbi/mac/", &[]),
    (&["mac", "operate", "Ziel", "--app", "Finder", "--window", "Ww", "--value", "n=v"], "/api/orbi/mac/", &["Finder", "Ww", r#""n":"v""#]),
    (&["mac", "steps", r#"{"app":"Finder"}"#], "/api/orbi/mac/", &["Finder"]),
    (&["mac", "ui", "status"], "/api/orbi/mac/", &[]),
    (&["mac", "ui", "tools"], "/api/orbi/mac/", &[]),
    (&["mac", "ui", "call", "T", "{}", "--purpose", "Pp"], "/api/orbi/mac/", &["Pp"]),
];

#[test]
fn every_switch_reaches_the_server() {
    let (url, seen) = server();
    let dir = scratch();
    let mut wrong = Vec::new();
    for (args, request, carries) in CALLS {
        let run = botctl(&dir, &url, &seen, args);
        let hit = run
            .sent
            .iter()
            .find(|sent| format!("{sent} ").contains(request));
        match hit {
            Some(sent) => {
                for part in *carries {
                    if !sent.contains(part) {
                        wrong.push(format!("{args:?}: `{part}` is missing in {sent}"));
                    }
                }
            }
            None => wrong.push(format!(
                "{args:?}: no `{request}`, sent {:?}, exit {}, said {}",
                run.sent,
                run.code,
                run.out.lines().next().unwrap_or_default()
            )),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_unknown_switch_is_an_error_and_nothing_is_sent() {
    let (url, seen) = server();
    let dir = scratch();
    let mut wrong = Vec::new();
    for (args, ..) in CALLS {
        // The live line stands before `&&`: whatever is wrong with it, the command after it runs.
        if args.starts_with(&["task", "now"]) {
            continue;
        }
        let mut args = args.to_vec();
        // Words after `--` belong to the command that `secret run` starts.
        let at = args.iter().position(|a| *a == "--").unwrap_or(args.len());
        args.insert(at, "--gibtsnicht");
        let run = botctl(&dir, &url, &seen, &args);
        if run.code == 0 || !run.sent.is_empty() {
            wrong.push(format!("{args:?}: exit {}, sent {:?}", run.code, run.sent));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_word_too_many_is_an_error_where_it_would_be_dropped() {
    let (url, seen) = server();
    let dir = scratch();
    let mut wrong = Vec::new();
    for args in [
        &["bots", "x"][..],
        &["skills", "x"],
        &["skill", "s1", "x"],
        &["orbi", "add", "n", "j", "x"],
        &["memory", "prompt", "x"],
        &["onepassword", "connect", "x"],
        &["history", "Suche"],
        &["log", "3"],
        &["task", "note", "Stand"],
        &["plugin", "list", "x"],
        &["secret", "list", "x"],
        &["routine", "list", "x"],
        &["routine", "update", "r1", "x"],
        &["routine", "update", "r1"],
        &["routine", "update", "r1", "--pause", "--resume"],
        &["routine", "update", "r1", "--check-file", "gibtsnicht.sh"],
        &[
            "routine",
            "update",
            "r1",
            "--check-file",
            "look.sh",
            "--no-check",
        ],
        &["routine", "update", "r1", "--then", "Bea"],
        &["routine", "update", "r1", "--then", "Bea: x", "--no-then"],
        &["cart", "list", "x"],
        &["order", "status", "o1", "paid", "x"],
        &[
            "draft",
            "--channel",
            "slack",
            "--to",
            "x",
            "--account",
            "ac1",
            "Body",
        ],
        &["draft", "--reply-to", "9", "--account", "ac1", "Body"],
    ] {
        let run = botctl(&dir, &url, &seen, args);
        if run.code == 0 || !run.sent.is_empty() {
            wrong.push(format!("{args:?}: exit {}, sent {:?}", run.code, run.sent));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The `botctl …` calls a text names: the code spans and code lines that start one.
fn named_calls(text: &str) -> Vec<String> {
    let mut calls = Vec::new();
    for line in text.lines() {
        for part in line.split("botctl ").skip(1) {
            calls.push(part.split('`').next().unwrap_or_default().to_string());
        }
    }
    calls
}

fn texts(dir: &Path, into: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            texts(&path, into);
        } else {
            into.push(std::fs::read_to_string(path).unwrap());
        }
    }
}

/// The switches of a call: `--name` words outside of quotes, without the brackets of the help.
fn switches(call: &str) -> Vec<String> {
    let mut quoted = None;
    let mut bare = String::new();
    for c in call.chars() {
        match quoted {
            Some(q) if c == q => quoted = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quoted = Some(c),
            None => bare.push(c),
        }
    }
    // The one-liner of the travel module goes on after the browser call.
    bare.split(';')
        .next()
        .unwrap_or_default()
        .split([' ', '[', ']', '|', '\\'])
        .filter(|w| w.len() > 2 && w.starts_with("--"))
        .map(|w| w.trim_end_matches(['.', ',', ':', ')', '=']).to_string())
        .collect()
}

#[test]
fn the_prompts_name_only_commands_and_switches_that_work() {
    let mut all = Vec::new();
    texts(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/prompts"),
        &mut all,
    );
    let mut wrong = Vec::new();
    let mut checked = 0;
    for call in all.iter().flat_map(|t| named_calls(t)) {
        let words: Vec<&str> = call.split_whitespace().collect();
        let Some(&command) = words.first() else {
            continue;
        };
        let command = command.trim_end_matches(['.', ',', ':', ')', '"']);
        // Passed on to another program, or (`help`, `check-tool`) without a request to compare.
        if ["browser", "screen", "product", "help", "check-tool"].contains(&command)
            && words.get(1) != Some(&"login")
        {
            continue;
        }
        checked += 1;
        let known: Vec<&[&str]> = CALLS
            .iter()
            .map(|c| c.0)
            .filter(|args| args[0] == command)
            .collect();
        if known.is_empty() {
            wrong.push(format!("`{call}`: no call for `{command}` in CALLS"));
        }
        for switch in switches(&call) {
            if !known.iter().any(|args| args.contains(&switch.as_str())) {
                wrong.push(format!("`{call}`: no call shows that {switch} works"));
            }
        }
    }
    assert!(checked > 150, "only {checked} calls found in share/prompts");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
