//! The pay container of step 7 (ADR 30) against a real docker and the real `agent-browser`, with the fake shop and
//! the published test cards only. Ignored unless `STEP7_DOCKER=1`; run it on the step 7 test host (docker, image
//! `STEP7_IMAGE`, default `orbitbot-sandbox:step7test`, node in the image):
//!
//!   STEP7_DOCKER=1 cargo test --locked -p orbitbot-server --test pay_container -- --ignored --nocapture
//!
//! It drives the container with the server's own code (`src/shop/pay_answer.rs`, included below): the `docker run`
//! and `docker exec` argument lists of `run_args` and `exec_args`, and the readers `read_total_from`,
//! `submitted_from` and `classify_with` on the real answer of `agent-browser batch --json --bail`. It proves what the
//! unit tests cannot: the pay container starts with its flags (not root, HOME on /tmp), the batch answer has the
//! shape `pay_c` reads, the test cards end as paid and declined, and no card number is ever in a process argument
//! list (`ps -eo args`) on the host or in the container while the card is filled.
#[path = "../src/shop/pay_answer.rs"]
mod pay_answer;
use pay_answer::{
    Outcome, Submitted, classify_with, exec_args, read_total_from, run_args, step_ok, step_text,
    submitted_from,
};
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const PORT: &str = "4242";

fn enabled() -> bool {
    std::env::var("STEP7_DOCKER").as_deref() == Ok("1")
}

fn image() -> String {
    std::env::var("STEP7_IMAGE").unwrap_or_else(|_| "orbitbot-sandbox:step7test".into())
}

fn docker(args: &[&str]) -> (bool, String) {
    let out = Command::new("docker")
        .args(args)
        .output()
        .expect("docker is installed");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

struct Pay {
    name: String,
}

impl Pay {
    fn start(tag: &str) -> Self {
        let name = format!("orbitbot-paytest-{}-{tag}", std::process::id());
        let image = image();
        // The same `docker run` as the server, only with this test's label.
        let args = run_args(&name, "step7test", &image);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (ok, text) = docker(&args);
        assert!(ok, "docker run: {text}");
        let fake = format!(
            "{}/../../tests/web/fixtures/fake-shop.mjs",
            env!("CARGO_MANIFEST_DIR")
        );
        let (ok, text) = docker(&["cp", &fake, &format!("{name}:/tmp/fake-shop.mjs")]);
        assert!(ok, "docker cp: {text}");
        let (ok, text) = docker(&["exec", "-d", &name, "node", "/tmp/fake-shop.mjs", PORT]);
        assert!(ok, "start the fake shop: {text}");
        std::thread::sleep(std::time::Duration::from_secs(1));
        Pay { name }
    }

    /// One `agent-browser batch --json --bail` with the server's `exec_args`, the steps on stdin only.
    /// Answers the raw stdout (for the server's readers), the parsed steps and whether it exited 0.
    fn batch(&self, steps: &Value) -> (Vec<u8>, Value, bool) {
        let mut child = Command::new("docker")
            .args(exec_args(&self.name))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("docker exec");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(steps.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let parsed = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
            panic!(
                "no JSON from agent-browser: {} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.stdout, parsed, out.status.success())
    }

    fn fake_get(&self, path: &str) -> String {
        docker(&[
            "exec",
            &self.name,
            "node",
            "-e",
            &format!(
                "fetch('http://127.0.0.1:{PORT}{path}').then(r => r.text()).then(t => process.stdout.write(t))"
            ),
        ])
        .1
    }

    fn orders(&self) -> Vec<Value> {
        let text = self.fake_get("/__orders");
        serde_json::from_str::<Value>(&text).unwrap()["orders"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn ps(&self) -> String {
        docker(&["exec", &self.name, "ps", "-eo", "args"]).1
    }
}

impl Drop for Pay {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", &self.name]);
    }
}

fn texts(answer: &Value) -> Vec<String> {
    answer
        .as_array()
        .expect("an array of steps")
        .iter()
        .map(|step| {
            assert!(step_ok(step), "a step failed: {step}");
            step_text(step).unwrap_or_default()
        })
        .collect()
}

/// The fake shop's words, as in its recipe in `src/shop/recipes.rs`.
fn outcome(page: &pay_answer::Page) -> Outcome {
    classify_with(
        "Bestellung Nr.",
        &["Zahlung abgelehnt"],
        &["3-D Secure"],
        page,
    )
}

/// Batch one with the server's reader: the total the shop shows, before any card is on the page.
fn total(pay: &Pay) -> String {
    let url = format!("http://127.0.0.1:{PORT}/checkout?p=p1");
    let (stdout, first, _) = pay.batch(&json!([["open", url], ["get", "text", "#total"]]));
    read_total_from(&stdout).unwrap_or_else(|e| panic!("batch one: {e}: {first}"))
}

/// One payment like `pay_c::run` makes it: the total, then the card on stdin, one click, the page.
fn pay(card: &str, tag: &str) -> (Pay, pay_answer::Page) {
    let pay = Pay::start(tag);
    let seen_total = total(&pay);
    assert!(seen_total.contains("12,90"), "the total: {seen_total}");
    // The host's `ps` while the card is filled: a watcher polls it during the second batch.
    let host_name = pay.name.clone();
    let card_number = card.to_string();
    let watcher = std::thread::spawn(move || {
        let mut seen = String::new();
        for _ in 0..40 {
            let host = Command::new("ps").args(["-eo", "args"]).output().unwrap();
            seen.push_str(&String::from_utf8_lossy(&host.stdout));
            let inside = docker(&["exec", &host_name, "ps", "-eo", "args"]).1;
            seen.push_str(&inside);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        (card_number, seen)
    });
    let (stdout, second, exited_ok) = pay.batch(&json!([
        ["fill", "#cc-number", card],
        ["fill", "#cc-exp", "12/30"],
        ["fill", "#cc-cvc", "123"],
        ["fill", "#cc-name", "Test User"],
        ["click", "form button[type=submit]"],
        ["wait", "1500"],
        ["get", "url"],
        ["get", "text", "body"]
    ]));
    let (number, seen) = watcher.join().unwrap();
    assert!(
        !seen.contains(&number),
        "the card number was in a process argument list"
    );
    // `--omit-command`: the reply does not echo the commands, so the card is not in it either.
    assert!(
        !String::from_utf8_lossy(&stdout).contains(&number),
        "the batch reply echoed the card number"
    );
    assert!(pay.ps().contains("sleep"), "the container is alive");
    // Every step ran (the plain reader), and the server's reader sees the page after the click.
    let _ = texts(&second);
    match submitted_from(&stdout, exited_ok) {
        Submitted::Page(page) => (pay, page),
        other => panic!("submitted_from read {other:?} from {second}"),
    }
}

#[test]
#[ignore = "needs docker, the step 7 sandbox image and STEP7_DOCKER=1"]
fn the_pay_container_runs_as_nobody_with_a_home_in_tmp() {
    if !enabled() {
        return;
    }
    let pay = Pay::start("user");
    let (_, id) = docker(&["exec", &pay.name, "id", "-u"]);
    assert_eq!(id.trim(), "65534", "not root");
    let (_, home) = docker(&[
        "exec",
        &pay.name,
        "sh",
        "-c",
        "echo $HOME; touch $HOME/.w && echo ok",
    ]);
    assert!(home.contains("/tmp") && home.contains("ok"), "{home}");
}

#[test]
#[ignore = "needs docker, the step 7 sandbox image and STEP7_DOCKER=1"]
fn the_test_card_pays_once_and_no_process_shows_it() {
    if !enabled() {
        return;
    }
    let (pay, page) = pay("4242424242424242", "ok");
    let paid = outcome(&page);
    assert!(
        matches!(&paid, Outcome::Paid(Some(no)) if no == "1001"),
        "{paid:?} from {page:?}"
    );
    let orders = pay.orders();
    assert_eq!(orders.len(), 1, "exactly one order: {orders:?}");
    assert_eq!(orders[0]["last4"], "4242");
    assert_eq!(orders[0]["status"], "paid");
}

#[test]
#[ignore = "needs docker, the step 7 sandbox image and STEP7_DOCKER=1"]
fn the_declined_test_card_ends_declined_and_pays_nothing() {
    if !enabled() {
        return;
    }
    let (pay, page) = pay("4000000000000002", "declined");
    assert_eq!(outcome(&page), Outcome::Declined, "{page:?}");
    // The fake shop records the attempt, but nothing is paid.
    let orders = pay.orders();
    assert!(
        orders.iter().all(|o| o["status"] == "declined"),
        "nothing was paid: {orders:?}"
    );
}

#[test]
#[ignore = "needs docker, the step 7 sandbox image and STEP7_DOCKER=1"]
fn the_3d_secure_test_card_needs_a_person() {
    if !enabled() {
        return;
    }
    let (pay, page) = pay("4000002500003155", "3ds");
    assert_eq!(outcome(&page), Outcome::NeedsPerson, "{page:?}");
    let orders = pay.orders();
    assert!(
        orders.iter().all(|o| o["status"] != "paid"),
        "nothing was paid: {orders:?}"
    );
}

#[test]
#[ignore = "needs docker, the step 7 sandbox image and STEP7_DOCKER=1"]
fn a_changed_price_is_visible_before_any_card_is_filled() {
    if !enabled() {
        return;
    }
    let pay = Pay::start("price");
    let _ = docker(&[
        "exec",
        &pay.name,
        "node",
        "-e",
        &format!(
            "fetch('http://127.0.0.1:{PORT}/__price', {{method: 'POST', headers: {{'content-type': 'application/json'}}, body: JSON.stringify({{id: 'p1', price: 14.9}})}})"
        ),
    ]);
    // The read happens before the card exists on the page; the server compares it with the order and stops.
    let seen = total(&pay);
    assert!(seen.contains("14,90"), "{seen}");
    assert!(
        pay.orders().is_empty(),
        "no card was filled, nothing ordered"
    );
}
