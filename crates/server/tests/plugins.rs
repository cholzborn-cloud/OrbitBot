mod common;

use common::Server;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const KEY: &str = "ak_valid_test_key_123";

/// A tiny stand-in for Composio v3.1 with just the routes OrbitBot calls.
#[derive(Default)]
struct Fake {
    accounts: Vec<Value>,
    auth_configs: Vec<Value>,
    created_configs: usize,
    links: usize,
    /// How long the list of accounts takes, and how often accounts and catalogue pages were asked.
    slow_ms: u64,
    account_calls: usize,
    page_calls: usize,
    /// The whole catalogue comes back without its list, as a broken page would.
    short: bool,
}

fn toolkit(slug: &str) -> Option<Value> {
    let (name, managed) = match slug {
        "gmail" => ("Gmail", json!(["OAUTH2"])),
        "googlecalendar" => ("Google Calendar", json!(["OAUTH2"])),
        "slack" => ("Slack", json!([])),
        _ => return None,
    };
    Some(json!({
        "slug":slug, "name":name, "composio_managed_auth_schemes":managed,
        "meta":{"description":format!("{name} tools"), "logo":format!("https://logos.test/{slug}.svg"), "tools_count":2}
    }))
}

fn handle(fake: &Mutex<Fake>, method: &str, target: &str, key: &str, body: &Value) -> (u16, Value) {
    if key != KEY {
        return (
            401,
            json!({"error":{"message":"Invalid API key", "status":401}}),
        );
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
            .map(String::from)
    };
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if matches!((method, parts.as_slice()), ("GET", ["connected_accounts"])) {
        // Outside the lock, so that other requests are served meanwhile.
        let slow = fake.lock().unwrap().slow_ms;
        std::thread::sleep(std::time::Duration::from_millis(slow));
    }
    let mut fake = fake.lock().unwrap();
    match (method, parts.as_slice()) {
        ("GET", ["toolkits"]) => {
            fake.page_calls += usize::from(param("limit").as_deref() == Some("1000"));
            let search = param("search").unwrap_or_default();
            // The whole catalogue (limit=1000) comes in two pages, the second repeating one app.
            let slugs: &[&str] = match (param("limit").as_deref(), param("cursor").as_deref()) {
                (Some("1000"), None) => &["gmail", "googlecalendar"],
                (Some("1000"), Some("page2")) => &["gmail", "slack"],
                _ => &["gmail", "googlecalendar", "slack"],
            };
            let next = (param("cursor").is_none()).then_some("page2");
            let items: Vec<Value> = slugs
                .iter()
                .filter(|slug| slug.contains(&search))
                .filter_map(|slug| toolkit(slug))
                .collect();
            if fake.short && param("limit").as_deref() == Some("1000") {
                return (200, json!({"next_cursor":next}));
            }
            (200, json!({"items":items, "next_cursor":next}))
        }
        ("GET", ["toolkits", slug]) => match toolkit(slug) {
            Some(toolkit) => (200, toolkit),
            None => (404, json!({"error":{"message":"Toolkit not found"}})),
        },
        ("GET", ["auth_configs"]) => {
            let slug = param("toolkit_slug");
            let items: Vec<Value> = fake
                .auth_configs
                .iter()
                .filter(|config| {
                    slug.as_ref()
                        .is_none_or(|slug| config["toolkit"]["slug"] == *slug)
                })
                .cloned()
                .collect();
            (200, json!({"items":items}))
        }
        ("POST", ["auth_configs"]) => {
            fake.created_configs += 1;
            let id = format!("ac_{}", fake.created_configs);
            fake.auth_configs.push(json!({
                "id":id, "toolkit":{"slug":body["toolkit"]["slug"]},
                "is_composio_managed":true, "status":"ENABLED"
            }));
            (
                201,
                json!({"toolkit":{"slug":body["toolkit"]["slug"]}, "auth_config":{"id":id}}),
            )
        }
        ("GET", ["connected_accounts"]) => {
            assert_eq!(
                param("user_ids").map(|u| u.starts_with("orbitbot_")),
                Some(true)
            );
            fake.account_calls += 1;
            (200, json!({"items":fake.accounts}))
        }
        ("POST", ["connected_accounts", "link"]) => {
            fake.links += 1;
            let id = format!("ca_{}", fake.links);
            let config = fake
                .auth_configs
                .iter()
                .find(|config| config["id"] == body["auth_config_id"])
                .cloned()
                .expect("link for a known auth config");
            // No user_id in the response: Composio is phasing it out.
            fake.accounts.push(json!({
                "id":id, "toolkit":{"slug":config["toolkit"]["slug"]}, "status":"INITIATED",
                "state":{"val":{"access_token":"never-leaves-the-server"}}
            }));
            (
                201,
                json!({
                    "link_token":"lt", "redirect_url":format!("https://connect.test/{id}"),
                    "expires_at":"2026-12-01T00:00:00Z", "connected_account_id":id
                }),
            )
        }
        ("DELETE", ["connected_accounts", id]) => {
            fake.accounts.retain(|account| account["id"] != *id);
            (200, json!({"success":true}))
        }
        ("GET", ["tools"]) => (
            200,
            json!({"items":[
                {"slug":"GMAIL_FETCH_EMAILS", "name":"Fetch emails", "description":"Read mail", "tags":["readOnlyHint"]},
                {"slug":"GMAIL_SEND_EMAIL", "name":"Send email", "description":"Send mail"}
            ]}),
        ),
        _ => (
            404,
            json!({"error":{"message":format!("no fake for {method} {target}")}}),
        ),
    }
}

fn start_fake() -> (u16, Arc<Mutex<Fake>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fake = Arc::new(Mutex::new(Fake::default()));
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

fn activate(fake: &Mutex<Fake>, id: &str) {
    let mut fake = fake.lock().unwrap();
    let account = fake.accounts.iter_mut().find(|a| a["id"] == id).unwrap();
    account["status"] = json!("ACTIVE");
}

#[test]
fn composio_setup_store_and_one_click_connect() {
    let (port, fake) = start_fake();
    let url = format!("http://127.0.0.1:{port}");
    let server = Server::start_ready_with(30, &[("COMPOSIO_API_URL", url.as_str())]);

    // Setup: no key yet, with the link where to get one.
    let setup = server.get("/api/setup/composio");
    assert_eq!(setup.status, 200);
    assert_eq!(setup.body["configured"], false);
    assert!(
        setup.body["keyUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://")
    );
    let store = server.get("/api/plugins");
    assert_eq!(store.status, 200);
    assert_eq!(store.body["composioConfigured"], false);

    // A wrong key is rejected and not stored; the right one is checked and stored.
    let wrong = server.request(
        "PUT",
        "/api/setup/composio",
        Some(json!({"key":"ak_wrong_key_0000"})),
    );
    assert_eq!(wrong.status, 400);
    assert!(wrong.body["error"].as_str().unwrap().contains("rejected"));
    assert_eq!(server.get("/api/setup/composio").body["configured"], false);
    let pasted = format!("COMPOSIO_API_KEY=\"{KEY}\"");
    let saved = server.request("PUT", "/api/setup/composio", Some(json!({"key":pasted})));
    assert_eq!(saved.status, 200, "{:?}", saved.body);
    assert_eq!(saved.body["configured"], true);
    assert_eq!(saved.body["valid"], true);
    let checked = server.get("/api/setup/composio?check=1");
    assert_eq!(checked.body["valid"], true);
    assert!(!server.get("/api/secrets").body.to_string().contains(KEY));

    // Store: entries with logo, category and status; search goes to Composio.
    let store = server.get("/api/plugins?limit=50");
    assert_eq!(store.body["composioConfigured"], true);
    assert_eq!(store.body["nextCursor"], "page2");
    let gmail = store.body["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["slug"] == "gmail")
        .unwrap()
        .clone();
    assert_eq!(gmail["connectionStatus"], "none");
    assert_eq!(gmail["logoUrl"], "https://logos.test/gmail.svg");
    assert_eq!(gmail["category"], "Nachrichten");
    let found = server.get("/api/plugins?q=slack");
    assert_eq!(found.body["plugins"].as_array().unwrap().len(), 1);
    let category = server.get("/api/plugins?category=Nachrichten");
    assert!(
        category.body["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["category"] == "Nachrichten")
    );

    // One click: sign-in link without a chat card, then poll until the browser finished.
    let connect = server.post("/api/plugins/gmail/connect", json!({}));
    assert_eq!(connect.status, 200, "{:?}", connect.body);
    assert_eq!(connect.body["status"], "pending");
    assert_eq!(connect.body["url"], "https://connect.test/ca_1");
    let account = connect.body["accountId"].as_str().unwrap().to_string();
    let pending = server.get(&format!("/api/plugins/gmail/status?accountId={account}"));
    assert_eq!(pending.body["connectionStatus"], "pending");
    activate(&fake, &account);
    let done = server.get(&format!("/api/plugins/gmail/status?accountId={account}"));
    assert_eq!(done.body["connectionStatus"], "connected");
    assert!(!done.body.to_string().contains("never-leaves-the-server"));
    assert_eq!(
        server.get("/api/plugins/gmail/status").body["connectionStatus"],
        "connected"
    );

    // Connected: a second click does nothing, "additional" adds an account on the same auth config.
    let again = server.post("/api/plugins/gmail/connect", json!({}));
    assert_eq!(again.body["status"], "connected");
    let more = server.post("/api/plugins/gmail/connect", json!({"additional":true}));
    assert_eq!(more.body["status"], "pending");
    assert_eq!(fake.lock().unwrap().created_configs, 1);

    let connected = server.get("/api/plugins?connected=1");
    let slugs: Vec<_> = connected.body["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].clone())
        .collect();
    assert_eq!(slugs, [json!("gmail")]);

    // The whole store in one list. `known` answers from disk, also when Composio is away.
    let empty = server.get("/api/plugins?all=1&known=1");
    assert_eq!(empty.body["known"], false, "{:?}", empty.body);
    let all = server.get("/api/plugins?all=1");
    assert_eq!(all.body["known"], true);
    assert_eq!(all.body["nextCursor"], Value::Null);
    let slugs: Vec<_> = all.body["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].clone())
        .collect();
    assert_eq!(
        slugs,
        [json!("gmail"), json!("googlecalendar"), json!("slack")],
        "every page once, connected first"
    );
    assert_eq!(all.body["plugins"][0]["connectionStatus"], "connected");
    assert!(!all.body.to_string().contains("never-leaves-the-server"));
    let kept = server.get("/api/plugins?all=1&known=1");
    assert_eq!(kept.body["plugins"], all.body["plugins"]);

    // A broken answer never replaces the good catalogue, however old it is.
    let file = server.root.join("data/plugin-catalogue.json");
    let mut old: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(!old.to_string().contains(KEY), "no key in the file");
    old["fetchedMs"] = json!(0);
    std::fs::write(&file, old.to_string()).unwrap();
    fake.lock().unwrap().short = true;
    let broken = server.get("/api/plugins?all=1");
    assert_eq!(
        broken.body["plugins"], all.body["plugins"],
        "{:?}",
        broken.body
    );
    fake.lock().unwrap().short = false;

    // A catalogue belongs to its key: one changed in any other way (the Tresor) makes it unknown.
    let mut other: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let print = other["key"].clone();
    other["key"] = json!("another key");
    std::fs::write(&file, other.to_string()).unwrap();
    assert_eq!(
        server.get("/api/plugins?all=1&known=1").body["known"],
        false
    );
    other["key"] = print;
    std::fs::write(&file, other.to_string()).unwrap();

    // Several requests at once: the ones that waited take what was just fetched.
    let mut stale: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    stale["fetchedMs"] = json!(0);
    std::fs::write(&file, stale.to_string()).unwrap();
    {
        let mut fake = fake.lock().unwrap();
        (fake.slow_ms, fake.account_calls, fake.page_calls) = (600, 0, 0);
    }
    std::thread::scope(|scope| {
        let asked: Vec<_> = (0..5)
            .map(|_| scope.spawn(|| server.get("/api/plugins?all=1")))
            .collect();
        for request in asked {
            assert_eq!(request.join().unwrap().body["plugins"], all.body["plugins"]);
        }
    });
    {
        let mut fake = fake.lock().unwrap();
        // The first fetches, the next in line fetches for all who wait (its answer is newer than
        // their question), and the two pages of the catalogue are loaded once.
        assert!(
            fake.account_calls <= 2,
            "{} account calls",
            fake.account_calls
        );
        assert_eq!(fake.page_calls, 2);
        fake.slow_ms = 0;
    }

    // An own server with the name of an app: the address says which of the two is meant.
    let own = server.post(
        "/api/mcp",
        json!({"name":"gmail", "kind":"https", "url":"https://127.0.0.1:9/mcp"}),
    );
    assert_eq!(own.status, 201, "{:?}", own.body);
    assert_eq!(
        server.get("/api/plugins/gmail").body["custom"],
        true,
        "old links"
    );
    assert_eq!(
        server.get("/api/plugins/gmail?kind=mcp").body["custom"],
        true
    );
    let app_side = server.get("/api/plugins/gmail?kind=app");
    assert_ne!(app_side.body["custom"], true, "{:?}", app_side.body);
    assert_eq!(app_side.body["name"], "Gmail");
    assert_eq!(
        server.get("/api/plugins/gmail/actions?kind=app").body["actions"][0]["id"],
        "GMAIL_FETCH_EMAILS"
    );
    assert!(server.get("/api/plugins/gmail/status?kind=app").body["connectionStatus"].is_string());
    let removed = server.delete(&format!("/api/mcp/{}", own.body["id"].as_str().unwrap()));
    assert_eq!(removed.status, 200, "{:?}", removed.body);
    assert_eq!(server.get("/api/plugins/gmail?kind=mcp").status, 404);
    assert_eq!(server.get("/api/plugins/gmail").body["name"], "Gmail");

    // Detail page and tools with access. Every Orbi may use a connected plugin.
    let detail = server.get("/api/plugins/gmail");
    assert_eq!(detail.body["connectionStatus"], "connected");
    assert_eq!(detail.body["accounts"].as_array().unwrap().len(), 2);
    assert!(detail.body.get("orbis").is_none());
    assert!(!detail.body.to_string().contains("never-leaves-the-server"));
    let actions = server.get("/api/plugins/gmail/actions");
    let actions = actions.body["actions"].as_array().unwrap().clone();
    assert_eq!(actions[0]["access"], "allowed");
    assert_eq!(actions[0]["readOnly"], true);
    assert_eq!(actions[1]["access"], "ask");

    // The per-Orbi allow-list is gone, and a chat id on connect is ignored: no card.
    let primary = server.primary()["id"].as_str().unwrap().to_string();
    assert_eq!(server.get("/api/plugins/gmail/orbis").status, 404);
    let limited = server.request(
        "PUT",
        "/api/plugins/gmail/orbis",
        Some(json!({"botIds":[primary]})),
    );
    assert_eq!(limited.status, 404);
    let calendar = server.post(
        "/api/plugins/googlecalendar/connect",
        json!({"botId":primary}),
    );
    assert_eq!(calendar.status, 200, "{:?}", calendar.body);
    let card_account = calendar.body["accountId"].as_str().unwrap().to_string();
    activate(&fake, &card_account);
    server.get(&format!(
        "/api/plugins/googlecalendar/status?accountId={card_account}"
    ));
    assert!(
        server
            .messages(&primary)
            .iter()
            .all(|m| m["card"]["kind"] != "connect")
    );

    // Services without managed sign-in explain the next step.
    let slack = server.post("/api/plugins/slack/connect", json!({}));
    assert_eq!(slack.status, 400);
    assert!(slack.body["error"].as_str().unwrap().contains("own app"));

    let suggestions = server.get("/api/plugins/suggestions");
    let slugs: Vec<_> = suggestions.body["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["slug"].clone())
        .collect();
    assert_eq!(
        slugs,
        [json!("gmail"), json!("googlecalendar"), json!("slack")]
    );

    // Disconnect one account, then the rest.
    let one = server.request(
        "DELETE",
        "/api/plugins/gmail/accounts",
        Some(json!({"accountIds":[account]})),
    );
    assert_eq!(one.body["removed"], json!([account]));
    let foreign = server.request(
        "DELETE",
        "/api/plugins/gmail/accounts",
        Some(json!({"accountIds":[card_account]})),
    );
    assert_eq!(
        foreign.status, 400,
        "an id in the body that does not exist is 400"
    );
    assert_eq!(foreign.body["code"], "account_not_found");
    let rest = server.request("DELETE", "/api/plugins/gmail/accounts", None);
    assert_eq!(rest.body["ok"], true);
    assert_eq!(
        server.get("/api/plugins/gmail/status").body["connectionStatus"],
        "none"
    );

    // Removing the key returns the store to setup.
    let removed = server.request("DELETE", "/api/setup/composio", None);
    assert_eq!(removed.body["configured"], false);
    assert_eq!(server.get("/api/plugins").body["composioConfigured"], false);
    let gone = server.get("/api/plugins?all=1&known=1");
    assert_eq!(gone.body["composioConfigured"], false);
    assert_eq!(gone.body["plugins"], json!([]));
}
