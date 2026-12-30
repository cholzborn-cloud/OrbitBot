//! Against a browser made here, whose pages take as long as their address says. No shop, no Chrome.

use super::*;
use std::net::{IpAddr, TcpListener};
use std::sync::{Arc, Mutex};

/// What the browser saw: tabs open now and most at once, in all and of `eins.example`; how many were closed.
#[derive(Default, Debug)]
struct Seen {
    open: HashMap<String, String>,
    most: usize,
    most_of_one: usize,
    closed: usize,
    /// Pages that were really asked for.
    asked: Vec<String>,
}

/// It takes 400 ms to start. `…/200` is there after 200 ms, `…/tot` never answers, `…/halb` never gets complete,
/// `…/ende` ends the browser, at `…/absturz` the tab dies, at `…/einmal/to/URL` the first time only. `…/to/URL` leads on to `URL`.
fn browser() -> (String, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://{}/token", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let all = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let all = all.clone();
            std::thread::spawn(move || serve(stream.unwrap(), all));
        }
    });
    (address, seen)
}

fn serve(stream: TcpStream, all: Arc<Mutex<Seen>>) {
    {
        let mut socket = tungstenite::accept(stream).unwrap();
        let mut came: HashMap<String, Instant> = HashMap::new();
        let mut starting = true;
        while let Ok(message) = socket.read() {
            if starting {
                std::thread::sleep(Duration::from_millis(400));
                starting = false;
            }
            let Ok(text) = message.to_text() else {
                continue;
            };
            let Ok(call) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            let mut seen = all.lock().unwrap();
            let params = &call["params"];
            let tab = call["sessionId"].as_str().unwrap_or("").to_string();
            let url = seen.open.get(&tab).cloned().unwrap_or_default();
            let answer = match call["method"].as_str().unwrap() {
                "Target.createTarget" => {
                    let tab = format!("t{}", seen.open.len() + seen.closed + 1);
                    let url = params["url"].as_str().unwrap().to_string();
                    seen.open.insert(tab.clone(), url);
                    seen.most = seen.most.max(seen.open.len());
                    json!({ "targetId": tab })
                }
                "Target.getTargets" => {
                    let one = |(id, url): (&String, &String)| json!({ "targetId": id, "url": url });
                    json!({ "targetInfos": seen.open.iter().map(one).collect::<Vec<_>>() })
                }
                "Target.attachToTarget" => json!({ "sessionId": params["targetId"] }),
                "Page.navigate" => {
                    let url = params["url"].as_str().unwrap().to_string();
                    seen.open.insert(tab.clone(), url);
                    came.insert(tab.clone(), Instant::now());
                    let one = seen.open.values().filter(|u| u.contains("eins.example"));
                    seen.most_of_one = seen.most_of_one.max(one.count());
                    // As Chrome does it: this answer comes with the page, and the page waits.
                    let url = &params["url"];
                    let _ = socket.send(paused(call["sessionId"].as_str().unwrap(), url));
                    continue;
                }
                "Fetch.continueRequest" => {
                    seen.asked.push(url.clone());
                    if url.ends_with("/ende") {
                        return;
                    }
                    let first = seen.asked.iter().filter(|one| **one == url).count() == 1;
                    if url.ends_with("/absturz") || first && url.contains("/einmal/") {
                        let said = json!({ "method": "Inspector.targetCrashed", "sessionId": tab, "params": {} });
                        let _ = socket.send(Message::text(said.to_string()));
                    } else if let Some((_, next)) = url.split_once("/to/") {
                        seen.open.insert(tab.clone(), next.to_string());
                        let _ = socket.send(paused(&tab, &json!(next)));
                    } else {
                        let ip = if url.contains("rebound") {
                            "[::1]"
                        } else {
                            "93.184.216.34"
                        };
                        let answer =
                            json!({ "url": url, "remoteIPAddress": ip, "remotePort": 443 });
                        let event =
                            json!({ "type": "Document", "frameId": tab, "response": answer });
                        let said = json!({ "method": "Network.responseReceived", "sessionId": tab, "params": event });
                        let _ = socket.send(Message::text(said.to_string()));
                    }
                    json!({})
                }
                "Target.closeTarget" => {
                    let gone = seen.open.remove(params["targetId"].as_str().unwrap());
                    seen.closed += usize::from(gone.is_some());
                    json!({ "success": true })
                }
                "Runtime.evaluate" if url.ends_with("/tot") => continue,
                "Runtime.evaluate" if params["expression"] == "ready" => {
                    let takes = url.rsplit('/').next().and_then(|t| t.parse().ok());
                    let there =
                        takes.is_some_and(|ms| came[&tab].elapsed() >= Duration::from_millis(ms));
                    json!({ "result": { "value": there } })
                }
                "Runtime.evaluate" => json!({ "result": { "value": url } }),
                _ => json!({}),
            };
            drop(seen);
            let answer = json!({ "id": call["id"], "result": answer });
            if socket.send(Message::text(answer.to_string())).is_err() {
                return;
            }
        }
    }
}

/// A page is about to be asked for in `tab`.
fn paused(tab: &str, url: &Value) -> Message {
    let event = json!({ "requestId": "r", "frameId": tab, "request": { "url": url } });
    let said = json!({ "method": "Fetch.requestPaused", "sessionId": tab, "params": event });
    Message::text(said.to_string())
}

const MARK: &str = "about:blank#test";

/// The names of these tests.
fn leads(url: &str) -> Leads {
    super::super::guard::leads_by(url, |host, _| -> Vec<IpAddr> {
        let ip = match host {
            host if host.starts_with("router") => "192.168.178.1",
            "unknown.example" => return Vec::new(),
            _ => "93.184.216.34",
        };
        vec![ip.parse().unwrap()]
    })
}

/// The pages, whether every tab is closed, and the tabs that were made.
fn read_with(address: &str, urls: &[String], limits: &Limits) -> (Vec<Page>, bool, Vec<String>) {
    let mut tabs = Vec::new();
    let mut caller = Caller {
        mark: MARK,
        made: &mut |tab| tabs.push(tab.to_string()),
        leads,
        start: Instant::now(),
    };
    let (pages, closed) = read(address, urls, &SCRIPTS, limits, &mut caller).unwrap();
    (pages, closed, tabs)
}

fn read_all(address: &str, urls: &[String], limits: &Limits) -> Vec<Page> {
    let (pages, closed, _) = read_with(address, urls, limits);
    assert!(closed);
    pages
}

const SCRIPTS: Scripts = Scripts {
    ready: "ready",
    read: "read",
};

fn limits() -> Limits {
    Limits {
        at_once: 4,
        per_shop: 2,
        page: Duration::from_millis(1500),
        read: Duration::from_millis(500),
        within: Duration::from_secs(20),
        look: Duration::from_millis(10),
    }
}

fn links(all: &[&str]) -> Vec<String> {
    all.iter().map(|one| format!("https://{one}")).collect()
}

fn said(url: &str) -> Page {
    Page::Read(Some(json!(url)))
}

#[test]
fn slow_pages_are_read_at_once_and_stay_in_their_order() {
    let (address, seen) = browser();
    let urls = links(&[
        "a.example/900",
        "b.example/300",
        "c.example/600",
        "d.example/10",
        "e.example/600",
        "f.example/300",
    ]);
    let start = Instant::now();
    let pages = read_all(&address, &urls, &limits());
    // One after the other they take 2.7 s.
    assert!(
        start.elapsed() < Duration::from_millis(2200),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(pages, urls.iter().map(|u| said(u)).collect::<Vec<_>>());
    let seen = seen.lock().unwrap();
    assert_eq!((seen.most, seen.open.len(), seen.closed), (4, 0, 6));
}

#[test]
fn a_shop_gets_two_pages_at_a_time_and_does_not_hold_up_the_others() {
    let (address, seen) = browser();
    let urls = links(&[
        "eins.example/200",
        "www.eins.example/200",
        "eins.example/201",
        "m.eins.example/202",
        "zwei.example/200",
        "drei.example/200",
    ]);
    let pages = read_all(&address, &urls, &limits());
    assert_eq!(pages, urls.iter().map(|u| said(u)).collect::<Vec<_>>());
    let seen = seen.lock().unwrap();
    assert_eq!((seen.most, seen.most_of_one), (4, 2));
}

#[test]
fn a_dead_page_ends_alone_and_in_its_own_time() {
    let (address, seen) = browser();
    let urls = links(&[
        "a.example/tot",
        "b.example/50",
        "c.example/halb",
        "d.example/50",
    ]);
    let start = Instant::now();
    let pages = read_all(&address, &urls, &limits());
    let took = start.elapsed();
    assert!(
        took >= Duration::from_millis(1500) && took < Duration::from_millis(3000),
        "{took:?}"
    );
    assert_eq!(pages[0], Page::Read(None));
    assert_eq!(pages[1], said(&urls[1]));
    assert_eq!(
        pages[2],
        said(&urls[2]),
        "what an unfinished page holds is read"
    );
    assert_eq!(pages[3], said(&urls[3]));
    let seen = seen.lock().unwrap();
    assert_eq!(
        (seen.open.len(), seen.closed),
        (0, 4),
        "its tab is closed too"
    );
}

#[test]
fn the_start_of_the_browser_is_not_the_time_of_a_page() {
    let (address, _) = browser();
    let urls = links(&["a.example/10"]);
    let short = Limits {
        page: Duration::from_millis(300),
        read: Duration::from_millis(100),
        ..limits()
    };
    let pages = read_all(&address, &urls, &short);
    assert_eq!(pages, [said(&urls[0])]);
}

#[test]
fn what_does_not_get_its_turn_in_time_is_named() {
    let (address, _) = browser();
    let urls = links(&["a.example/900", "b.example/10"]);
    let few = Limits {
        at_once: 1,
        // The browser starts within it, the first page ends after it.
        within: Duration::from_millis(1000),
        ..limits()
    };
    let pages = read_all(&address, &urls, &few);
    assert_eq!(pages, [said(&urls[0]), Page::Late]);
}

#[test]
fn a_page_that_leads_into_a_private_network_is_never_asked_for() {
    let (address, seen) = browser();
    let urls = links(&[
        "a.example/to/https://b.example/to/http://192.168.178.1/admin",
        "c.example/to/https://router.example/admin",
        "router.example/admin",
        "rebound.example/10",
        "unknown.example/10",
        "d.example/to/https://e.example/10",
    ]);
    let pages = read_all(&address, &urls, &limits());
    assert_eq!(pages[..4], [const { Page::Private }; 4]);
    assert_eq!(pages[4], Page::Read(None));
    assert_eq!(pages[5], said("https://e.example/10"));
    let seen = seen.lock().unwrap();
    let inside = |url: &&String| url.starts_with("http://192") || url.starts_with("https://router");
    assert_eq!(seen.asked.iter().find(inside), None);
    assert_eq!((seen.open.len(), seen.closed), (0, 6));
}

#[test]
fn a_dead_tab_is_opened_once_more() {
    let (address, seen) = browser();
    let urls = links(&[
        "a.example/absturz",
        "b.example/10",
        "c.example/einmal/to/https://d.example/10",
        "e.example/einmal/to/https://router.example/admin",
    ]);
    let start = Instant::now();
    let pages = read_all(&address, &urls, &limits());
    let read = said("https://d.example/10");
    assert_eq!(pages, [Page::Lost, said(&urls[1]), read, Page::Private]);
    assert!(start.elapsed() < limits().page, "{:?}", start.elapsed());
    let seen = seen.lock().unwrap();
    assert_eq!(
        (seen.open.len(), seen.closed),
        (0, 7),
        "three are tried again"
    );
    let inside = seen
        .asked
        .iter()
        .any(|url| url.starts_with("https://router"));
    assert!(!inside, "{:?}", seen.asked);
}

#[test]
fn a_browser_that_ends_loses_only_what_was_not_read() {
    let (address, seen) = browser();
    let urls = links(&["a.example/10", "b.example/ende", "c.example/10"]);
    let one = Limits {
        at_once: 1,
        ..limits()
    };
    let (pages, closed, tabs) = read_with(&address, &urls, &one);
    assert_eq!(pages, [said(&urls[0]), Page::Lost, Page::Lost]);
    assert!(!closed);
    assert_eq!(tabs, ["t1", "t2"]);
    // Whoever cleans up knows the tab by its number, or by the address of an empty one.
    let mark = "t9".to_string();
    seen.lock().unwrap().open.insert(mark, MARK.into());
    let own = ("front".to_string(), "https://shop.example/".to_string());
    seen.lock().unwrap().open.extend([own.clone()]);
    close_left(&address, MARK, &tabs).unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.open.clone().into_iter().collect::<Vec<_>>(), [own]);
}

#[test]
fn a_shop_is_known_by_its_domain() {
    for (url, name) in [
        ("https://www.otto.de/p/1?a=b", "otto.de"),
        ("https://preisvergleich.check24.de", "check24.de"),
        ("https://www.shop.co.uk/p", "shop.co.uk"),
        ("https://otto.de@Other.Example:443/p", "other.example"),
    ] {
        assert_eq!(shop(url), name);
    }
}
