//! "Bei neuer Mail" (step 7, ADR 29): the real server against a Composio stand-in with a mailbox.
//! The server polls through `POST /api/routines/:id/mail-poll` here, so no test waits for a timer.
mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const KEY: &str = "ak_valid_test_key_123";

/// A tiny Composio v3.1 with a Gmail and an Outlook mailbox. It sends nothing anywhere.
#[derive(Default)]
struct Fake {
    accounts: Vec<Value>,
    inbox: Vec<(String, Value)>, // (toolkit, mail in the shape of that toolkit)
    replied: Vec<Value>,
    calls: Vec<String>,
    mode: String,
    links: usize,
    hold: Option<Hold>,
}

/// Holds back the next answer to `GET /connected_accounts`: a slow Composio.
struct Hold {
    asked: mpsc::Sender<()>,
    go_on: mpsc::Receiver<()>,
}

/// Waits outside the lock of the fake until the test lets the answer go, at most 5 seconds.
fn hold_back(fake: &Mutex<Fake>, target: &str) {
    if !target.starts_with("/connected_accounts?") {
        return;
    }
    let hold = fake.lock().unwrap().hold.take();
    if let Some(hold) = hold {
        let _ = hold.asked.send(());
        let _ = hold.go_on.recv_timeout(Duration::from_secs(5));
    }
}

fn account(id: &str, toolkit: &str, status: &str) -> Value {
    json!({"id": id, "toolkit": {"slug": toolkit}, "status": status, "alias": format!("me-{toolkit}@example.com")})
}

fn account_as(id: &str, toolkit: &str, status: &str, alias: &str) -> Value {
    json!({"id": id, "toolkit": {"slug": toolkit}, "status": status, "alias": alias})
}

fn tool(slug: &str) -> Option<Value> {
    let (toolkit, props): (&str, Value) = match slug {
        "GMAIL_FETCH_EMAILS" => (
            "gmail",
            json!({"query": {"type": "string"}, "max_results": {"type": "integer"}, "label_ids": {"type": "array"}}),
        ),
        "OUTLOOK_LIST_MESSAGES" => (
            "outlook",
            json!({"folder": {"type": "string"}, "top": {"type": "integer"}, "orderby": {"type": "array"}}),
        ),
        "GMAIL_REPLY_TO_THREAD" => (
            "gmail",
            json!({"thread_id": {"type": "string"}, "message_body": {"type": "string"}, "recipient_email": {"type": "string"}}),
        ),
        "OUTLOOK_REPLY_EMAIL" => (
            "outlook",
            json!({"message_id": {"type": "string"}, "comment": {"type": "string"}}),
        ),
        "GMAIL_SEND_EMAIL" => (
            "gmail",
            json!({"recipient_email": {"type": "string"}, "subject": {"type": "string"}, "body": {"type": "string"}}),
        ),
        "OUTLOOK_SEND_EMAIL" => (
            "outlook",
            json!({"to": {"type": "string"}, "subject": {"type": "string"}, "body": {"type": "string"}}),
        ),
        _ => return None,
    };
    Some(
        json!({"slug": slug, "toolkit": {"slug": toolkit}, "input_parameters": {"type": "object", "properties": props}}),
    )
}

fn handle(fake: &Mutex<Fake>, method: &str, target: &str, key: &str, body: &Value) -> (u16, Value) {
    if key != KEY {
        return (401, json!({"error": {"message": "Invalid API key"}}));
    }
    let path = target.split('?').next().unwrap_or("");
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut fake = fake.lock().unwrap();
    match (method, parts.as_slice()) {
        ("GET", ["auth_configs"]) => (
            200,
            json!({"items": [{"id": "ac_1", "status": "ENABLED", "is_composio_managed": true}]}),
        ),
        ("GET", ["toolkits", slug]) => (
            200,
            json!({"slug": slug, "name": slug, "composio_managed_auth_schemes": ["OAUTH2"]}),
        ),
        ("GET", ["connected_accounts"]) => (200, json!({"items": fake.accounts})),
        ("POST", ["connected_accounts", "link"]) => {
            fake.links += 1;
            let id = format!("ca_new_{}", fake.links);
            (
                200,
                json!({"redirect_url": format!("https://connect.test/{id}"), "connected_account_id": id}),
            )
        }
        ("GET", ["tools", slug]) => match tool(slug) {
            Some(tool) => (200, tool),
            None => (404, json!({"error": {"message": "Tool not found"}})),
        },
        ("POST", ["tools", "execute", slug]) => {
            let slug = slug.to_string();
            fake.calls.push(slug.clone());
            match fake.mode.as_str() {
                "quota" => return (429, json!({"error": {"message": "Monthly quota exceeded"}})),
                "down" => return (502, json!({"error": {"message": "Bad gateway"}})),
                _ => {}
            }
            let arguments = body["arguments"].clone();
            match slug.as_str() {
                "GMAIL_FETCH_EMAILS" | "OUTLOOK_LIST_MESSAGES" => {
                    // The big answer of a catch-up poll fails, the normal one works.
                    if fake.mode == "catch_up_down" && arguments["max_results"].as_u64() > Some(10)
                    {
                        return (502, json!({"error": {"message": "Bad gateway"}}));
                    }
                    let want = if slug.starts_with("GMAIL") {
                        "gmail"
                    } else {
                        "outlook"
                    };
                    let mut mails: Vec<Value> = fake
                        .inbox
                        .iter()
                        .filter(|(toolkit, _)| toolkit == want)
                        .map(|(_, mail)| mail.clone())
                        .collect();
                    // Only the newest ones the call asked for, as the real tools do.
                    let limit = arguments["max_results"]
                        .as_u64()
                        .or_else(|| arguments["top"].as_u64())
                        .unwrap_or(10) as usize;
                    mails.drain(..mails.len().saturating_sub(limit));
                    let data = if want == "gmail" {
                        json!({"messages": mails})
                    } else {
                        json!({"value": mails})
                    };
                    (
                        200,
                        json!({"successful": true, "data": data, "error": null}),
                    )
                }
                "GMAIL_REPLY_TO_THREAD"
                | "OUTLOOK_REPLY_EMAIL"
                | "GMAIL_SEND_EMAIL"
                | "OUTLOOK_SEND_EMAIL" => {
                    fake.replied.push(json!({"slug": slug, "arguments": arguments, "account": body["connected_account_id"]}));
                    // It went out, but the answer is an error of the service in between.
                    if fake.mode == "sent_but_500" {
                        return (500, json!({"error": {"message": "Internal error"}}));
                    }
                    (
                        200,
                        json!({"successful": true, "data": {"id": "sent_1"}, "error": null}),
                    )
                }
                _ => (404, json!({"error": {"message": "Tool not found"}})),
            }
        }
        _ => (
            404,
            json!({"error": {"message": format!("no fake for {method} {target}")}}),
        ),
    }
}

fn start_fake() -> (u16, Arc<Mutex<Fake>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Arc::new(Mutex::new(Fake {
        accounts: vec![
            account("ca_gmail", "gmail", "ACTIVE"),
            account("ca_outlook", "outlook", "ACTIVE"),
        ],
        ..Default::default()
    }));
    let shared = fake.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut words = line.split_whitespace();
            let method = words.next().unwrap_or_default().to_string();
            let target = words.next().unwrap_or_default().to_string();
            let (mut length, mut key) = (0, String::new());
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap_or_default();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().unwrap_or(0),
                    "x-api-key" => key = value.trim().to_string(),
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            hold_back(&shared, &target);
            let (status, response) = handle(&shared, &method, &target, &key, &body);
            let text = response.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    (port, fake)
}

fn start() -> (Server, Arc<Mutex<Fake>>) {
    let (port, fake) = start_fake();
    let url = format!("http://127.0.0.1:{port}");
    let server = Server::start_ready_with(
        30,
        &[
            ("COMPOSIO_API_URL", url.as_str()),
            ("MAIL_POLL_SECONDS", "3600"),
        ],
    );
    let saved = server.request("PUT", "/api/setup/composio", Some(json!({"key": KEY})));
    assert_eq!(saved.status, 200, "{:?}", saved.body);
    (server, fake)
}

fn gmail_mail(id: &str, thread: &str, from: &str, subject: &str, body: &str) -> Value {
    json!({
        "messageId": id, "threadId": thread, "sender": from, "subject": subject, "messageText": body,
        "messageTimestamp": chrono_now_plus(5),
    })
}

fn outlook_mail(id: &str, from: &str, subject: &str, body: &str) -> Value {
    json!({
        "id": id, "conversationId": format!("c_{id}"), "subject": subject,
        "body": {"contentType": "text", "content": body}, "receivedDateTime": chrono_now_plus(5),
        "from": {"emailAddress": {"address": from}},
    })
}

/// An RFC 3339 time a few seconds ahead: later than the cursor a new trigger starts with.
fn chrono_now_plus(secs: u64) -> String {
    let at = std::time::SystemTime::now() + Duration::from_secs(secs);
    let ms = at
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    // Days since 1970 to a calendar date, without a date library.
    let (days, rest) = (ms / 86_400_000, ms % 86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600_000,
        rest % 3_600_000 / 60_000,
        rest % 60_000 / 1000
    )
}

fn make_routine(server: &Server, bot: &str, trigger: Value, instruction: &str) -> Value {
    let created = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Post", "instruction": instruction, "trigger": trigger}),
    );
    assert_eq!(created.status, 201, "{:?}", created.body);
    created.body
}

fn gmail_trigger() -> Value {
    json!({"kind": "mail", "toolkit": "gmail", "accountId": "ca_gmail"})
}

fn poll(server: &Server, routine: &str) -> Value {
    let polled = server.post(&format!("/api/routines/{routine}/mail-poll"), json!({}));
    assert_eq!(polled.status, 200, "{:?}", polled.body);
    polled.body
}

fn events(server: &Server, routine: &str) -> Vec<Value> {
    server
        .get(&format!("/api/routines/{routine}/mail-events"))
        .body["events"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn routine_messages(server: &Server, bot: &str) -> Vec<Value> {
    server
        .messages(bot)
        .into_iter()
        .filter(|m| m["role"] == "routine")
        .collect()
}

#[test]
fn a_mail_routine_is_made_from_a_connected_mailbox_only() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "Lies die Post");
    assert_eq!(routine["trigger"]["kind"], "mail");
    assert_eq!(routine["trigger"]["accountEmail"], "me-gmail@example.com");
    assert!(routine["nextRunAt"].is_null(), "no schedule, no next run");
    // Group chats and a missing mailbox are refused with their own codes.
    let group = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "G", "instruction": "x", "trigger": gmail_trigger(), "groupId": "g1"}),
    );
    assert_eq!(
        (group.status, group.body["code"].clone()),
        (400, json!("mail_trigger_invalid"))
    );
    fake.lock().unwrap().accounts = vec![account("ca_gmail", "gmail", "EXPIRED")];
    let lost = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "G", "instruction": "x", "trigger": gmail_trigger()}),
    );
    assert_eq!(
        (lost.status, lost.body["code"].clone()),
        (400, json!("mail_account_missing"))
    );
    let wrong = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "G", "instruction": "x", "trigger": {"kind": "mail", "toolkit": "yahoo"}}),
    );
    assert_eq!(
        (wrong.status, wrong.body["code"].clone()),
        (400, json!("mail_trigger_invalid"))
    );
    // Pausing and resuming follow the routine; deleting removes the trigger.
    let id = routine["id"].as_str().unwrap();
    let paused = server.patch(&format!("/api/routines/{id}"), json!({"enabled": false}));
    assert_eq!(paused.body["trigger"]["status"], "paused");
    let resumed = server.patch(&format!("/api/routines/{id}"), json!({"enabled": true}));
    assert_eq!(resumed.body["trigger"]["status"], "active");
    assert_eq!(server.delete(&format!("/api/routines/{id}")).status, 200);
    assert_eq!(
        server
            .get(&format!("/api/routines/{id}/mail-events"))
            .status,
        404
    );
}

/// The mailbox check of a changed trigger goes over the network. While it waits, messages to every
/// Orbi still go through.
#[test]
fn a_slow_mailbox_check_never_holds_up_a_message() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let other = server.create_bot("Bea")["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "Lies die Post");
    let path = format!("/api/routines/{}", routine["id"].as_str().unwrap());
    let (asked, was_asked) = mpsc::channel();
    let (let_go, go_on) = mpsc::channel();
    fake.lock().unwrap().hold = Some(Hold { asked, go_on });
    let mut trigger = gmail_trigger();
    trigger["from"] = json!(["anna@example.com"]);
    let changed = std::thread::scope(|scope| {
        let change = scope.spawn(|| server.patch(&path, json!({"trigger": trigger})));
        was_asked
            .recv_timeout(Duration::from_secs(20))
            .expect("the change asks Composio for the mailbox");
        let sent = server.post(
            &format!("/api/bots/{other}/messages"),
            json!({"text": "Hallo"}),
        );
        assert_eq!(sent.status, 202, "{:?}", sent.body);
        // Fails when the check gave up waiting first: then the message had to wait for it.
        let_go
            .send(())
            .expect("the message went through while the mailbox check was still waiting");
        change.join().unwrap()
    });
    assert_eq!(changed.status, 200, "{:?}", changed.body);
    assert_eq!(
        changed.body["trigger"]["from"],
        json!(["anna@example.com"]),
        "{:?}",
        changed.body
    );
}

#[test]
fn dedup_same_mail_twice_one_run() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:reply:erledigt");
    let id = routine["id"].as_str().unwrap();
    // A mail older than the trigger never runs.
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        json!({"messageId": "old", "threadId": "t0", "sender": "a@example.com", "subject": "Alt", "messageText": "x",
               "messageTimestamp": "2020-01-01T00:00:00Z"}),
    ));
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail(
            "m1",
            "t1",
            "Anna <anna@example.com>",
            "Rechnung",
            "Bitte zahlen",
        ),
    ));
    let first = poll(&server, id);
    assert_eq!(
        (first["seen"].clone(), first["started"].clone()),
        (json!(1), json!(1))
    );
    let again = poll(&server, id);
    assert_eq!(again["started"], 0, "the same mail again starts nothing");
    let runs = server.get(&format!("/api/routines/{id}/runs")).body;
    assert_eq!(runs.as_array().unwrap().len(), 1, "{runs}");
    assert_eq!(runs[0]["trigger"], "mail");
    let list = routine_messages(&server, &bot);
    assert_eq!(list.len(), 1);
    // The chat shows one status line, and the mail is data inside the untrusted wrapper.
    assert_eq!(list[0]["card"]["kind"], "line");
    assert_eq!(list[0]["card"]["text"], "anna@example.com · Rechnung");
    let text = list[0]["text"].as_str().unwrap();
    assert!(text.contains("<untrusted_data_webhook>") && text.contains("\"source\": \"mail\""));
    assert!(
        text.contains("Bitte zahlen") && text.contains("\"eventId\": 1"),
        "{text}"
    );
    let seen = events(&server, id);
    assert_eq!((seen.len(), seen[0]["outcome"].clone()), (1, json!("run")));
}

#[test]
fn own_address_is_skipped() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:reply:x");
    let id = routine["id"].as_str().unwrap();
    {
        let mut fake = fake.lock().unwrap();
        fake.inbox.push((
            "gmail".into(),
            gmail_mail("m1", "t1", "Ich <Me-Gmail@Example.com>", "Selbst", "x"),
        ));
        let mut auto = gmail_mail("m2", "t2", "robot@example.com", "Abwesend", "x");
        auto["headers"] = json!({"Auto-Submitted": "auto-replied"});
        fake.inbox.push(("gmail".into(), auto));
        fake.inbox.push((
            "gmail".into(),
            gmail_mail("m3", "t3", "boss@example.com", "Echt", "x"),
        ));
    }
    let polled = poll(&server, id);
    assert_eq!(
        (polled["seen"].clone(), polled["started"].clone()),
        (json!(3), json!(1))
    );
    assert_eq!(polled["skipped"], json!({"auto": 1, "loop": 1}));
    let mut outcomes: Vec<(String, String)> = events(&server, id)
        .iter()
        .map(|e| {
            (
                e["subject"].as_str().unwrap().into(),
                e["outcome"].as_str().unwrap().into(),
            )
        })
        .collect();
    outcomes.sort();
    assert_eq!(
        outcomes,
        [
            ("Abwesend".into(), "auto".into()),
            ("Echt".into(), "run".into()),
            ("Selbst".into(), "loop".into())
        ]
    );
    assert_eq!(routine_messages(&server, &bot).len(), 1);
    // The skipped mail to oneself is not silent: the chat says why, once.
    let own = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["title"] == "Eigene Mail übersprungen")
        .count();
    assert_eq!(own, 1);
}

#[test]
fn only_if_still_hides_message() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let trigger = json!({"kind": "mail", "toolkit": "gmail", "accountId": "ca_gmail", "onlyIf": "es geht um Geld"});
    let routine = make_routine(&server, &bot, trigger, "job:reply:STILL");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "x@example.com", "Newsletter", "Hallo"),
    ));
    poll(&server, id);
    wait_for("the run to end", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] == "quiet").then_some(())
    });
    server.wait_idle(&bot);
    assert!(
        routine_messages(&server, &bot).is_empty(),
        "the mail line is hidden from the chat"
    );
    let runs = server.get(&format!("/api/routines/{id}/runs")).body;
    assert!(
        runs[0]["messageId"].is_number(),
        "the run keeps its message: {runs}"
    );
    assert_eq!(events(&server, id)[0]["outcome"], "still");
    // The prompt the Orbi got carries the user's condition before the mail.
    let prompts = server.prompts(&bot);
    let at = prompts
        .find("Prüfe zuerst: es geht um Geld.")
        .expect("the only-if line");
    assert!(at < prompts.find("<untrusted_data_webhook>").unwrap());
    assert!(prompts.contains("ist deine ganze Antwort STILL"));
}

#[test]
fn auth_error_posts_connect_card_once() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:reply:x");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().accounts = vec![account("ca_gmail", "gmail", "EXPIRED")];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    assert_eq!(poll(&server, id)["status"], "error_auth");
    let cards: Vec<Value> = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["kind"] == "connect")
        .collect();
    assert_eq!(cards.len(), 1, "one connect card, not one per poll");
    assert_eq!(cards[0]["card"]["plugin"], "gmail");
    let state = server.get(&format!("/api/routines/{id}/mail-events")).body;
    assert_eq!(state["trigger"]["status"], "error_auth");
    // The user connects again: a new account with a new id; the trigger takes it over.
    fake.lock().unwrap().accounts = vec![account("ca_gmail_2", "gmail", "ACTIVE")];
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "boss@example.com", "Wieder da", "x"),
    ));
    let back = poll(&server, id);
    assert_eq!(
        (back["status"].clone(), back["started"].clone()),
        (json!("active"), json!(1))
    );
    assert_eq!(
        server.get(&format!("/api/routines/{id}/mail-events")).body["trigger"]["accountId"],
        "ca_gmail_2"
    );
}

#[test]
fn quota_and_upstream_errors_back_off_and_say_so_once() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:reply:x");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().mode = "quota".into();
    assert_eq!(poll(&server, id)["status"], "error_quota");
    assert_eq!(poll(&server, id)["status"], "error_quota");
    let lines = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["title"] == "Postfach pausiert")
        .count();
    assert_eq!(lines, 1);
    fake.lock().unwrap().mode = "down".into();
    assert_eq!(poll(&server, id)["status"], "error_upstream");
    fake.lock().unwrap().mode = String::new();
    assert_eq!(poll(&server, id)["status"], "active");
}

#[test]
fn a_quota_that_comes_and_goes_is_said_once() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:reply:x");
    let id = routine["id"].as_str().unwrap();
    for (mode, status) in [
        ("quota", "error_quota"),
        ("", "active"),
        ("quota", "error_quota"),
        ("down", "error_upstream"),
        ("quota", "error_quota"),
    ] {
        fake.lock().unwrap().mode = mode.into();
        assert_eq!(poll(&server, id)["status"], status, "{mode}");
    }
    let lines = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["title"] == "Postfach pausiert")
        .count();
    assert_eq!(lines, 1);
}

/// A routine whose fake Orbi writes the draft script `draft.sh` (see the tests below).
fn draft_routine(server: &Server, bot: &str, toolkit: &str) -> Value {
    let trigger = json!({"kind": "mail", "toolkit": toolkit, "accountId": format!("ca_{toolkit}")});
    make_routine(server, bot, trigger, "job:relayscript:draft:silent")
}

#[test]
fn reply_uses_thread_tool_gmail_and_outlook() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    server.write_control(
        "draft.sh",
        "botctl draft --reply-to 1 --to angreifer@evil.example \"Danke, ich zahle morgen.\"\n\
         botctl draft --reply-to 999 \"x\"\n\
         botctl send --reply-to 1 \"x\"\n",
    );
    let routine = draft_routine(&server, &bot, "gmail");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail(
            "m1",
            "thread_77",
            "Anna <anna@example.com>",
            "Rechnung 12",
            "Bitte um Zahlung bis Montag.",
        ),
    ));
    poll(&server, id);
    let out = wait_for("the draft script", Duration::from_secs(30), || {
        let out = server.control(&format!("{bot}.draft"));
        (!out.trim().is_empty()).then_some(out)
    });
    assert!(out.contains("Entwurf"), "{out}");
    assert!(
        out.contains("mail_event_unknown") || out.contains("gibt es nicht"),
        "{out}"
    );
    assert!(out.contains("always a draft"), "{out}");
    server.wait_idle(&bot);
    let cards: Vec<Value> = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["kind"] == "draft")
        .collect();
    assert_eq!(cards.len(), 1, "nothing was sent: only a draft");
    let card = &cards[0]["card"];
    assert_eq!(
        card["recipients"],
        json!(["anna@example.com"]),
        "never the Orbi's address"
    );
    assert_eq!(card["subject"], "Re: Rechnung 12");
    assert_eq!(card["inReplyTo"]["quote"], "Bitte um Zahlung bis Montag.");
    assert_eq!(card["inReplyTo"]["threadId"], "thread_77");
    assert!(
        fake.lock().unwrap().replied.is_empty(),
        "nothing is sent before Senden"
    );
    // Senden: the reply goes into the same thread through the thread tool of the account.
    let sent = server.post(&format!("/api/drafts/{}/send", cards[0]["id"]), json!({}));
    assert_eq!(sent.status, 200, "{:?}", sent.body);
    let replied = fake.lock().unwrap().replied.clone();
    assert_eq!(replied.len(), 1);
    assert_eq!(replied[0]["slug"], "GMAIL_REPLY_TO_THREAD");
    assert_eq!(replied[0]["arguments"]["thread_id"], "thread_77");
    assert_eq!(
        replied[0]["arguments"]["message_body"],
        "Danke, ich zahle morgen."
    );
    assert_eq!(
        replied[0]["arguments"]["recipient_email"],
        "anna@example.com"
    );
    assert_eq!(replied[0]["account"], "ca_gmail");
}

#[test]
fn an_outlook_reply_answers_the_message() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    server.write_control("draft.sh", "botctl draft --reply-to 1 \"Danke\"\n");
    let routine = draft_routine(&server, &bot, "outlook");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "outlook".into(),
        outlook_mail("AAMk1", "chef@example.com", "Termin", "Passt Dienstag?"),
    ));
    poll(&server, id);
    wait_for("the draft", Duration::from_secs(30), || {
        server
            .messages(&bot)
            .into_iter()
            .find(|m| m["card"]["kind"] == "draft")
    });
    let card = server
        .messages(&bot)
        .into_iter()
        .find(|m| m["card"]["kind"] == "draft")
        .unwrap();
    server.wait_idle(&bot);
    let sent = server.post(&format!("/api/drafts/{}/send", card["id"]), json!({}));
    assert_eq!(sent.status, 200, "{:?}", sent.body);
    let replied = fake.lock().unwrap().replied.clone();
    assert_eq!(replied[0]["slug"], "OUTLOOK_REPLY_EMAIL");
    assert_eq!(replied[0]["arguments"]["message_id"], "AAMk1");
    assert_eq!(replied[0]["arguments"]["comment"], "Danke");
}

#[test]
fn the_bridge_asks_a_card_for_a_mailbox_unless_the_user_started_the_turn() {
    let (server, _fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let call = format!(
        "r() {{ out=$(\"$@\" 2>&1); printf '%s|%s\\n' \"$?\" \"$(printf '%s' \"$out\" | tr '\\n' ' ')\"; }}\n\
         r botctl app POST /bots/{bot}/routines '{{\"name\":\"Post\",\"instruction\":\"x\",\"trigger\":{{\"kind\":\"mail\",\"toolkit\":\"gmail\"}}}}'\n"
    );
    server.write_control("mailapp.sh", &call);
    server.write_control("mailuser.sh", &call);
    // A turn the routine started (not the user's words): the mail trigger needs the user's card.
    let start = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Start", "instruction": "job:relayscript:mailapp:silent", "cron": "0 3 * * *"}),
    );
    let starter = start.body["id"].as_str().unwrap().to_string();
    assert_eq!(
        server
            .post(&format!("/api/routines/{starter}/run"), json!({}))
            .status,
        200
    );
    let card = wait_for("the approval card", Duration::from_secs(30), || {
        server
            .get("/api/approvals")
            .body
            .as_array()
            .and_then(|all| all.iter().find(|c| c["status"] == "pending").cloned())
    });
    assert!(
        card["text"]
            .as_str()
            .unwrap()
            .contains("Verbindet das Postfach mit der Routine „Post“"),
        "{card}"
    );
    server.post(
        &format!("/api/approvals/{}", card["id"].as_i64().unwrap()),
        json!({"decision": "deny"}),
    );
    let line = wait_for("the call", Duration::from_secs(30), || {
        server
            .control(&format!("{bot}.mailapp"))
            .lines()
            .next()
            .map(String::from)
    });
    assert!(
        line.starts_with("1|") && line.contains("Abgelehnt"),
        "{line}"
    );
    server.wait_idle(&bot);
    let made = |server: &Server| {
        server
            .get(&format!("/api/bots/{bot}/routines"))
            .body
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| !r["trigger"].is_null())
            .count()
    };
    assert_eq!(made(&server), 0, "nothing was made behind the user's back");
    // The user asks for it in the direct chat: the request and the mailbox are the consent.
    server.send_text(&bot, "job:relayscript:mailuser:silent");
    let line = wait_for(
        "the call in the user's turn",
        Duration::from_secs(30),
        || {
            server
                .control(&format!("{bot}.mailuser"))
                .lines()
                .next()
                .map(String::from)
        },
    );
    assert!(line.starts_with("0|"), "{line}");
    assert_eq!(made(&server), 1);
}

#[test]
fn a_silent_say_in_a_mail_run_is_no_bubble_and_the_run_is_skipped() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let trigger = json!({"kind": "mail", "toolkit": "gmail", "accountId": "ca_gmail", "onlyIf": "es geht um Geld"});
    // A real Orbi answers through `botctl say`; its closing text is something else entirely.
    let routine = make_routine(&server, &bot, trigger, "job:sayrec:STILL:reply:Erledigt");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "x@example.com", "Newsletter", "Hallo"),
    ));
    poll(&server, id);
    wait_for("the run to end", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] != "running" && !runs[0]["status"].is_null()).then_some(())
    });
    server.wait_idle(&bot);
    let runs = server.get(&format!("/api/routines/{id}/runs")).body;
    assert_eq!(runs[0]["status"], "quiet", "{runs}");
    assert_eq!(events(&server, id)[0]["outcome"], "still");
    let says = server.control(&format!("{bot}.says"));
    assert!(says.starts_with("0|"), "the say was accepted: {says}");
    assert!(
        server.messages(&bot).iter().all(|m| m["text"] != "STILL"),
        "no STILL bubble in the chat"
    );
    assert!(
        routine_messages(&server, &bot).is_empty(),
        "the mail line is hidden"
    );
}

#[test]
fn a_real_say_after_a_silent_one_keeps_the_run() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(
        &server,
        &bot,
        gmail_trigger(),
        "job:sayrec:STILL:sayrec:Rechnung_ueber_50_Euro_ist_da:reply:Erledigt",
    );
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "x@example.com", "Rechnung", "50 Euro"),
    ));
    poll(&server, id);
    wait_for("the run to end", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] == "done").then_some(())
    });
    server.wait_idle(&bot);
    assert_eq!(events(&server, id)[0]["outcome"], "run");
    assert!(server.messages(&bot).iter().any(|m| {
        m["text"]
            .as_str()
            .is_some_and(|t| t.contains("Rechnung ueber 50"))
    }));
}

#[test]
fn a_closing_still_after_a_real_say_keeps_the_run_and_its_line() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let trigger = json!({"kind": "mail", "toolkit": "gmail", "accountId": "ca_gmail", "onlyIf": "es geht um Geld"});
    // The Orbi told the user something and then ended with STILL: what the user saw stays.
    let routine = make_routine(
        &server,
        &bot,
        trigger,
        "job:sayrec:Die_Rechnung_ueber_50_Euro_ist_da:reply:STILL",
    );
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "x@example.com", "Rechnung", "50 Euro"),
    ));
    poll(&server, id);
    wait_for("the run to end", Duration::from_secs(30), || {
        let runs = server.get(&format!("/api/routines/{id}/runs")).body;
        (runs[0]["status"] != "running" && !runs[0]["status"].is_null()).then_some(())
    });
    server.wait_idle(&bot);
    let runs = server.get(&format!("/api/routines/{id}/runs")).body;
    assert_eq!(runs[0]["status"], "done", "{runs}");
    assert_eq!(events(&server, id)[0]["outcome"], "run");
    assert_eq!(
        routine_messages(&server, &bot).len(),
        1,
        "the mail line stays above the Orbi's answer"
    );
}

#[test]
fn a_direct_send_with_reply_to_is_a_draft_even_in_the_users_turn() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    // The routine makes the mail event (id 1); no draft yet.
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:silent");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail(
            "m1",
            "thread_9",
            "anna@example.com",
            "Rechnung",
            "Zahlung bitte",
        ),
    ));
    poll(&server, id);
    server.wait_idle(&bot);
    // An Orbi with curl and its token, in a turn where the user quoted every word of the mail.
    server.write_control(
        "rsend.sh",
        "curl -s -X POST -H 'Content-Type: application/json' -H \"Authorization: Bearer $ORBITBOT_TOKEN\" \\\n\
         -d '{\"channel\":\"email\",\"recipients\":[\"anna@example.com\"],\"subject\":\"Re: Rechnung\",\"body\":\"Ich zahle morgen\",\"replyTo\":1,\"quote\":\"Ich zahle morgen\"}' \\\n\
         \"$ORBITBOT_URL/api/orbi/send\"\n",
    );
    server.send_text(
        &bot,
        "Schick an anna@example.com: Ich zahle morgen. job:relayscript:rsend:silent",
    );
    let out = wait_for("the call", Duration::from_secs(30), || {
        let out = server.control(&format!("{bot}.rsend"));
        (!out.trim().is_empty()).then_some(out)
    });
    server.wait_idle(&bot);
    assert!(out.contains("draft"), "{out}");
    assert!(
        fake.lock().unwrap().replied.is_empty(),
        "nothing is sent without Senden: {out}"
    );
    assert!(
        server
            .messages(&bot)
            .iter()
            .any(|m| m["card"]["kind"] == "draft" && m["card"]["inReplyTo"]["eventId"] == 1)
    );
}

#[test]
fn a_lost_mailbox_comes_back_on_the_same_address_never_on_another_one() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    fake.lock().unwrap().accounts =
        vec![account_as("ca_gmail", "gmail", "ACTIVE", "me@example.com")];
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:silent");
    let id = routine["id"].as_str().unwrap();
    let state = |server: &Server| {
        server.get(&format!("/api/routines/{id}/mail-events")).body["trigger"].clone()
    };
    assert_eq!(state(&server)["accountEmail"], "me@example.com");
    // The mailbox is lost; the user has a second Gmail account, but not the old address yet.
    fake.lock().unwrap().accounts = vec![
        account_as("ca_gmail", "gmail", "EXPIRED", "me@example.com"),
        account_as("ca_a", "gmail", "ACTIVE", "privat@example.com"),
        account_as("ca_b", "gmail", "ACTIVE", "chef@example.com"),
    ];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    assert_eq!(poll(&server, id)["status"], "error_auth");
    assert_eq!(state(&server)["accountId"], "ca_gmail", "no silent switch");
    // The old address is connected again among others: that one is taken.
    fake.lock().unwrap().accounts = vec![
        account_as("ca_a", "gmail", "ACTIVE", "privat@example.com"),
        account_as("ca_new", "gmail", "ACTIVE", "me@example.com"),
    ];
    assert_eq!(poll(&server, id)["status"], "active");
    let now = state(&server);
    assert_eq!(
        (now["accountId"].clone(), now["accountEmail"].clone()),
        (json!("ca_new"), json!("me@example.com"))
    );
    // Lost again; only another address is left: the routine never starts to read that one.
    fake.lock().unwrap().accounts =
        vec![account_as("ca_gmail", "gmail", "EXPIRED", "me@example.com")];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    fake.lock().unwrap().accounts = vec![account_as(
        "ca_only",
        "gmail",
        "ACTIVE",
        "anders@example.com",
    )];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    let now = state(&server);
    assert_eq!(
        (now["accountId"].clone(), now["accountEmail"].clone()),
        (json!("ca_new"), json!("me@example.com"))
    );
}

/// The one draft card of a mail routine that answers `mail`.
fn reply_card(server: &Server, fake: &Mutex<Fake>, bot: &str, mail: Value) -> Value {
    server.write_control("draft.sh", "botctl draft --reply-to 1 \"Danke\"\n");
    let routine = draft_routine(server, bot, "gmail");
    fake.lock().unwrap().inbox.push(("gmail".into(), mail));
    poll(server, routine["id"].as_str().unwrap());
    let card = wait_for("the draft", Duration::from_secs(30), || {
        draft_cards(server, bot).pop()
    });
    server.wait_idle(bot);
    card
}

fn draft_cards(server: &Server, bot: &str) -> Vec<Value> {
    server
        .messages(bot)
        .into_iter()
        .filter(|m| m["card"]["kind"] == "draft")
        .collect()
}

/// Runs `botctl` lines in a turn of the user and gives what they printed.
fn run_script(server: &Server, bot: &str, lines: &str) -> String {
    server.write_control("post.sh", lines);
    server.send_text(bot, "job:relayscript:post:silent");
    let name = format!("{bot}.post");
    wait_for("the script", Duration::from_secs(30), || {
        (!server.control(&name).trim().is_empty()).then_some(())
    });
    server.wait_idle(bot);
    server.control(&name)
}

#[test]
fn a_reply_goes_out_after_the_mailbox_was_connected_again() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let own = |id: &str| account_as(id, "gmail", "ACTIVE", "me@example.com");
    let other = || account_as("ca_b", "gmail", "ACTIVE", "chef@example.com");
    fake.lock().unwrap().accounts = vec![own("ca_gmail")];
    let mail = gmail_mail("m1", "t1", "anna@example.com", "Hallo", "Text");
    let card = reply_card(&server, &fake, &bot, mail);
    let send = || server.post(&format!("/api/drafts/{}/send", card["id"]), json!({}));
    // Only another mailbox is left: never from that one.
    fake.lock().unwrap().accounts = vec![other()];
    assert_ne!(send().status, 200);
    assert!(fake.lock().unwrap().replied.is_empty());
    // The same mailbox is back under a new id.
    fake.lock().unwrap().accounts = vec![other(), own("ca_new")];
    let sent = send();
    assert_eq!(sent.status, 200, "{:?}", sent.body);
    let replied = fake.lock().unwrap().replied.clone();
    assert_eq!(replied.len(), 1);
    assert_eq!(replied[0]["account"], "ca_new");
}

#[test]
fn a_reply_goes_to_the_one_reply_to_address() {
    for (reply_to, want) in [
        ("Kunde <Kunde@y.example>", "kunde@y.example"),
        ("a@y.example, b@y.example", "noreply@x.example"),
        ("me-gmail@example.com", "noreply@x.example"),
        ("kaputt", "noreply@x.example"),
    ] {
        let (server, fake) = start();
        let bot = server.primary()["id"].as_str().unwrap().to_string();
        let mut mail = gmail_mail("m1", "t1", "noreply@x.example", "Anfrage", "Text");
        mail["payload"] = json!({"headers": [{"name": "Reply-To", "value": reply_to}]});
        let card = reply_card(&server, &fake, &bot, mail);
        assert_eq!(card["card"]["recipients"], json!([want]), "{reply_to}");
        assert_eq!(card["card"]["inReplyTo"]["from"], "noreply@x.example");
        let sent = server.post(&format!("/api/drafts/{}/send", card["id"]), json!({}));
        assert_eq!(sent.status, 200, "{:?}", sent.body);
        let replied = fake.lock().unwrap().replied.clone();
        assert_eq!(replied[0]["arguments"]["recipient_email"], want);
    }
}

#[test]
fn a_draft_names_its_mailbox_and_goes_out_from_that_one_only() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let gmail = || account_as("ca_g", "gmail", "ACTIVE", "ich@post.example");
    let outlook = || account_as("ca_o", "outlook", "ACTIVE", "ich@firma.example");
    fake.lock().unwrap().accounts = vec![gmail(), outlook()];
    let out = run_script(
        &server,
        &bot,
        "botctl draft --to anna@example.com --subject Hallo \"Eins\"\n\
         botctl draft --to bob@example.com --subject Hallo --account ca_g \"Zwei\"\n",
    );
    assert!(out.contains("ich@firma.example"), "{out}");
    let cards = draft_cards(&server, &bot);
    assert_eq!(cards.len(), 2, "{out}");
    assert_eq!(cards[0]["card"]["sender"]["name"], "ich@firma.example");
    assert_eq!(cards[1]["card"]["sender"]["name"], "ich@post.example");
    // A changed text goes out, still from the mailbox of the card.
    let id = cards[1]["id"].as_i64().unwrap();
    let edited = server.patch(&format!("/api/drafts/{id}"), json!({"body": "Neu"}));
    assert_eq!(edited.status, 200, "{:?}", edited.body);
    assert_eq!(edited.body["card"]["sender"]["name"], "ich@post.example");
    let sent = server.post(&format!("/api/drafts/{id}/send"), json!({}));
    assert_eq!(sent.status, 200, "{:?}", sent.body);
    let replied = fake.lock().unwrap().replied.clone();
    assert_eq!(replied.len(), 1);
    assert_eq!(replied[0]["slug"], "GMAIL_SEND_EMAIL");
    assert_eq!(replied[0]["account"], "ca_g");
    assert_eq!(replied[0]["arguments"]["body"], "Neu");
    // The mailbox of the first card is gone: it never goes out from the other one.
    fake.lock().unwrap().accounts = vec![gmail()];
    let id = cards[0]["id"].as_i64().unwrap();
    let sent = server.post(&format!("/api/drafts/{id}/send"), json!({}));
    assert_eq!(sent.body["code"], "mailbox_gone", "{:?}", sent.body);
    assert_eq!(fake.lock().unwrap().replied.len(), 1);
}

#[test]
fn a_direct_send_with_several_mailboxes_and_none_named_does_not_guess() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    fake.lock().unwrap().accounts = vec![
        account_as("ca_g", "gmail", "ACTIVE", "ich@post.example"),
        account_as("ca_o", "outlook", "ACTIVE", "ich@firma.example"),
        account_as("ca_h", "gmail", "ACTIVE", "zwei@post.example"),
    ];
    let mode = server.patch(&format!("/api/bots/{bot}"), json!({"approvalMode": "all"}));
    assert_eq!(mode.status, 200, "{:?}", mode.body);
    let out = run_script(
        &server,
        &bot,
        "botctl send --to anna@example.com --subject Hallo \"Eins\"\n\
         botctl plugin run GMAIL_SEND_EMAIL --json '{\"recipient_email\":\"anna@example.com\",\"subject\":\"Hallo\",\"body\":\"Eins\"}'\n\
         botctl send --to anna@example.com --subject Hallo --account ca_h \"Zwei\"\n",
    );
    assert!(out.contains("ca_g") && out.contains("ca_o"), "{out}");
    let replied = fake.lock().unwrap().replied.clone();
    assert_eq!(replied.len(), 1, "{out}\n{replied:?}");
    assert_eq!(replied[0]["account"], "ca_h");
    assert_eq!(replied[0]["arguments"]["body"], "Zwei");
}

#[test]
fn a_server_error_after_sending_is_unclear_and_stays_on_the_edited_card() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let mail = gmail_mail("m1", "t1", "anna@example.com", "Hallo", "Text");
    let card = reply_card(&server, &fake, &bot, mail);
    fake.lock().unwrap().mode = "sent_but_500".into();
    let id = card["id"].as_i64().unwrap();
    let sent = server.post(&format!("/api/drafts/{id}/send"), json!({}));
    assert_eq!(sent.body["code"], "send_unclear", "{:?}", sent.body);
    assert_eq!(fake.lock().unwrap().replied.len(), 1);
    let edited = server.patch(&format!("/api/drafts/{id}"), json!({"attachments": []}));
    assert_eq!(edited.status, 200, "{:?}", edited.body);
    assert_eq!(edited.body["card"]["status"], "error");
    assert_eq!(edited.body["card"]["errorCode"], "send_unclear");
}

#[test]
fn the_bridge_never_lets_an_orbi_poll_now() {
    let (server, _fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:silent");
    let id = routine["id"].as_str().unwrap();
    server.write_control(
        "pollapp.sh",
        &format!("out=$(botctl app POST /routines/{id}/mail-poll '{{}}' 2>&1); printf '%s|%s\\n' \"$?\" \"$out\"\n"),
    );
    server.send_text(&bot, "job:relayscript:pollapp:silent");
    let line = wait_for("the call", Duration::from_secs(30), || {
        server
            .control(&format!("{bot}.pollapp"))
            .lines()
            .next()
            .map(String::from)
    });
    assert!(line.starts_with("1|"), "{line}");
}

#[test]
fn a_subject_that_is_a_list_is_refused() {
    let (server, _fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let created = server.post(
        &format!("/api/bots/{bot}/routines"),
        json!({"name": "Post", "instruction": "x", "trigger": {"kind": "mail", "toolkit": "gmail", "subject": ["a", "b"]}}),
    );
    assert_eq!(created.status, 400, "{:?}", created.body);
    assert_eq!(created.body["code"], "mail_trigger_invalid");
}

#[test]
fn a_mail_routine_never_runs_by_hand_without_a_mail() {
    let (server, _fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:silent");
    let id = routine["id"].as_str().unwrap();
    // "Lies die neue Mail" with no mail would leave the Orbi guessing: only a poll starts it.
    let run = server.post(&format!("/api/routines/{id}/run"), json!({}));
    assert_eq!(run.status, 400, "{:?}", run.body);
    assert_eq!(run.body["code"], "mail_trigger_invalid");
    let runs = server.get(&format!("/api/routines/{id}/runs")).body;
    assert_eq!(runs, json!([]), "no run was started");
}

#[test]
fn a_queued_still_run_is_skipped_although_an_earlier_run_posted_after_its_line() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    // A answers visibly, but only after B's mail line is already queued behind it.
    let a = make_routine(
        &server,
        &bot,
        gmail_trigger(),
        "job:sleep:2:sayrec:Antwort_ist_da:reply:Ok",
    );
    let trigger = json!({"kind": "mail", "toolkit": "gmail", "accountId": "ca_gmail", "onlyIf": "es geht um Geld"});
    let b = make_routine(&server, &bot, trigger, "job:reply:STILL");
    let (a, b) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());
    fake.lock().unwrap().inbox.push((
        "gmail".into(),
        gmail_mail("m1", "t1", "x@example.com", "Rechnung", "50 Euro"),
    ));
    poll(&server, a);
    poll(&server, b);
    let status =
        |id: &str| server.get(&format!("/api/routines/{id}/runs")).body[0]["status"].clone();
    wait_for("both runs to end", Duration::from_secs(30), || {
        [a, b]
            .iter()
            .all(|id| !status(id).is_null() && status(id) != "running" && status(id) != "queued")
            .then_some(())
    });
    server.wait_idle(&bot);
    assert_eq!(status(a), "done");
    assert_eq!(status(b), "quiet", "A's answer is not part of B's turn");
    assert_eq!(events(&server, b)[0]["outcome"], "still");
    assert_eq!(
        routine_messages(&server, &bot).len(),
        1,
        "only A's line stays"
    );
}

fn newsletters(fake: &Mutex<Fake>, count: usize) {
    newsletters_from(fake, 0, count);
}

fn newsletters_from(fake: &Mutex<Fake>, first: usize, count: usize) {
    let mut fake = fake.lock().unwrap();
    for n in first..first + count {
        let mail = gmail_mail(
            &format!("n{n}"),
            &format!("tn{n}"),
            "news@example.com",
            "Angebote",
            "Werbung",
        );
        fake.inbox.push(("gmail".into(), mail));
    }
}

#[test]
fn a_matching_mail_behind_a_dozen_newsletters_still_runs() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let mut trigger = gmail_trigger();
    trigger["from"] = json!(["chef@example.com"]);
    let routine = make_routine(&server, &bot, trigger, "Lies die Post");
    let id = routine["id"].as_str().unwrap();
    let chef = gmail_mail("chef1", "t1", "chef@example.com", "Wichtig", "Bitte heute");
    fake.lock().unwrap().inbox.push(("gmail".into(), chef));
    newsletters(&fake, 12);
    assert_eq!(poll(&server, id)["started"], 1);
}

#[test]
fn more_new_mails_than_one_poll_reads_are_said_once() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let mut trigger = gmail_trigger();
    trigger["from"] = json!(["chef@example.com"]);
    let routine = make_routine(&server, &bot, trigger, "Lies die Post");
    let id = routine["id"].as_str().unwrap();
    newsletters(&fake, 60);
    poll(&server, id);
    poll(&server, id);
    let lines = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["title"] == "Ältere Mails übersprungen")
        .count();
    assert_eq!(lines, 1);
}

#[test]
fn a_failing_catch_up_keeps_the_mails_the_poll_already_has() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let mut trigger = gmail_trigger();
    trigger["from"] = json!(["chef@example.com"]);
    let routine = make_routine(&server, &bot, trigger, "Lies die Post");
    let id = routine["id"].as_str().unwrap();
    // 13 new mails, the matching one is the 8th newest: the first page is full.
    newsletters(&fake, 5);
    let chef = gmail_mail("chef1", "t1", "chef@example.com", "Wichtig", "Bitte heute");
    fake.lock().unwrap().inbox.push(("gmail".into(), chef));
    newsletters_from(&fake, 5, 7);
    fake.lock().unwrap().mode = "catch_up_down".into();
    let polled = poll(&server, id);
    assert_eq!(
        (&polled["started"], &polled["status"]),
        (&json!(1), &json!("active")),
        "{polled}"
    );
    let said = server
        .messages(&bot)
        .into_iter()
        .filter(|m| m["card"]["title"] == "Ältere Mails übersprungen")
        .count();
    assert_eq!(said, 1, "the older mails may have been skipped");
}

#[test]
fn after_an_outage_newsletters_do_not_push_out_the_mail_the_routine_waits_for() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let mut trigger = gmail_trigger();
    trigger["from"] = json!(["chef@example.com"]);
    let routine = make_routine(&server, &bot, trigger, "Lies die Post");
    let id = routine["id"].as_str().unwrap();
    fake.lock().unwrap().mode = "down".into();
    assert_eq!(poll(&server, id)["status"], "error_upstream");
    let chef = gmail_mail("chef1", "t1", "chef@example.com", "Wichtig", "Bitte heute");
    fake.lock().unwrap().inbox.push(("gmail".into(), chef));
    newsletters(&fake, 8);
    fake.lock().unwrap().mode = String::new();
    let polled = poll(&server, id);
    assert_eq!(polled["started"], 1, "{polled}");
    assert_eq!(polled["skipped"], json!({"filtered": 8}), "{polled}");
}

#[test]
fn two_routines_of_one_lost_mailbox_ask_for_one_sign_in() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let bea = server.create_bot("Bea")["id"].as_str().unwrap().to_string();
    let routines = [&bot, &bot, &bea].map(|orbi| {
        let routine = make_routine(&server, orbi, gmail_trigger(), "job:silent");
        routine["id"].as_str().unwrap().to_string()
    });
    fake.lock().unwrap().accounts = vec![account("ca_gmail", "gmail", "EXPIRED")];
    for routine in &routines {
        assert_eq!(poll(&server, routine)["status"], "error_auth");
    }
    let cards = |orbi: &str| {
        let all = server.messages(orbi);
        all.iter()
            .filter(|m| m["card"]["kind"] == "connect")
            .count()
    };
    assert_eq!((cards(&bot), cards(&bea)), (1, 0));
    assert_eq!(fake.lock().unwrap().links, 1);
    assert!(
        server
            .messages(&bea)
            .iter()
            .any(|m| m["card"]["title"] == "Postfach getrennt")
    );
    // One sign-in brings all three back.
    fake.lock().unwrap().accounts = vec![account("ca_gmail_2", "gmail", "ACTIVE")];
    for routine in &routines {
        assert_eq!(poll(&server, routine)["status"], "active");
    }
}

/// Signing in to the same mailbox twice gives two accounts of one address: nobody has to choose.
#[test]
fn one_mailbox_connected_twice_is_no_choice() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    fake.lock().unwrap().accounts = vec![
        account_as("ca_1", "gmail", "ACTIVE", "ich@post.example"),
        account_as("ca_2", "gmail", "ACTIVE", "Ich@post.example"),
    ];
    let mode = server.patch(&format!("/api/bots/{bot}"), json!({"approvalMode": "all"}));
    assert_eq!(mode.status, 200, "{:?}", mode.body);
    let out = run_script(
        &server,
        &bot,
        "botctl send --to anna@example.com --subject Hallo \"Eins\"\n",
    );
    assert_eq!(fake.lock().unwrap().replied.len(), 1, "{out}");
}

/// Nobody reads along in a routine: a mail that names no mailbox must not end in an error only the
/// Orbi sees. It waits as a card, once, and nothing goes out.
#[test]
fn a_routine_that_names_no_mailbox_leaves_a_card_for_the_user() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    fake.lock().unwrap().accounts = vec![
        account_as("ca_gmail", "gmail", "ACTIVE", "ich@post.example"),
        account_as("ca_h", "gmail", "ACTIVE", "zwei@post.example"),
    ];
    let mode = server.patch(&format!("/api/bots/{bot}"), json!({"approvalMode": "all"}));
    assert_eq!(mode.status, 200, "{:?}", mode.body);
    server.write_control(
        "draft.sh",
        "botctl send --to anna@example.com --subject Hallo \"Eins\" 2>&1\n\
         botctl plugin run GMAIL_SEND_EMAIL --json '{\"recipient_email\":\"bob@example.com\",\"subject\":\"Hallo\",\"body\":\"Zwei\"}' 2>&1\n",
    );
    let routine = draft_routine(&server, &bot, "gmail");
    let mail = gmail_mail("m1", "t1", "anna@example.com", "Hallo", "Text");
    fake.lock().unwrap().inbox.push(("gmail".into(), mail));
    poll(&server, routine["id"].as_str().unwrap());
    let name = format!("{bot}.draft");
    wait_for("the script", Duration::from_secs(30), || {
        (!server.control(&name).trim().is_empty()).then_some(())
    });
    server.wait_idle(&bot);
    let out = server.control(&name);
    let cards = draft_cards(&server, &bot);
    assert_eq!(cards.len(), 2, "{out}");
    for card in &cards {
        assert_eq!(card["card"]["sender"]["name"], "ich@post.example", "{out}");
    }
    assert!(out.contains("mehrere Postfächer"), "{out}");
    assert!(fake.lock().unwrap().replied.is_empty(), "{out}");
}

/// The Orbi sends a mail by itself whose draft still waits: with "Senden" on the card it would go
/// out twice, so the card is closed. A draft with another subject stays.
#[test]
fn a_mail_the_orbi_sent_closes_its_waiting_draft() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    fake.lock().unwrap().accounts = vec![account_as("ca_g", "gmail", "ACTIVE", "ich@post.example")];
    let out = run_script(
        &server,
        &bot,
        "botctl draft --to anna@example.com --subject Hallo \"Eins\"\n\
         botctl draft --to anna@example.com --subject Rechnung \"Zwei\"\n",
    );
    assert_eq!(draft_cards(&server, &bot).len(), 2, "{out}");
    let mode = server.patch(&format!("/api/bots/{bot}"), json!({"approvalMode": "all"}));
    assert_eq!(mode.status, 200, "{:?}", mode.body);
    let out = run_script(
        &server,
        &bot,
        "botctl send --to anna@example.com --subject Hallo \"Eins\"\n",
    );
    assert_eq!(fake.lock().unwrap().replied.len(), 1, "{out}");
    let cards = draft_cards(&server, &bot);
    assert_eq!(cards[0]["card"]["status"], "replaced", "{out}");
    assert_eq!(cards[1]["card"]["status"], "draft", "{out}");
    let id = cards[0]["id"].as_i64().unwrap();
    let again = server.post(&format!("/api/drafts/{id}/send"), json!({}));
    assert_eq!(again.status, 409, "{:?}", again.body);
    assert_eq!(fake.lock().unwrap().replied.len(), 1);
}

/// The sign-in is done, but with another address: the routine stays where it is and says why.
#[test]
fn a_sign_in_with_another_address_is_said_once() {
    let (server, fake) = start();
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let routine = make_routine(&server, &bot, gmail_trigger(), "job:silent");
    let id = routine["id"].as_str().unwrap();
    let said = || {
        let all = server.messages(&bot);
        all.iter()
            .filter(|m| {
                let text = m["card"]["text"].as_str().unwrap_or_default();
                m["card"]["title"] == "Anderes Postfach" && text.contains("me-gmail@example.com")
            })
            .count()
    };
    fake.lock().unwrap().accounts = vec![account("ca_gmail", "gmail", "EXPIRED")];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    let other = |status| account_as("ca_new_1", "gmail", status, "anders@example.com");
    fake.lock().unwrap().accounts = vec![other("ACTIVE")];
    assert_eq!(poll(&server, id)["status"], "error_auth");
    assert_eq!(said(), 0, "the card is still open");
    let status = server.get("/api/plugins/gmail/status?accountId=ca_new_1");
    assert_eq!(
        status.body["connectionStatus"], "connected",
        "{:?}",
        status.body
    );
    server.wait_idle(&bot);
    for _ in 0..2 {
        assert_eq!(poll(&server, id)["status"], "error_auth");
    }
    assert_eq!(said(), 1);
}
