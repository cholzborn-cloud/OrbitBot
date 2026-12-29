//! The login and the pay card against the test pages of `tests/web/fixtures/form-lab.mjs`, with the
//! real `agent-browser`. Not part of `cargo test`:
//!
//!   node tests/web/fixtures/form-lab.mjs 4300 &
//!   FORM_LAB=http://127.0.0.1:4300 cargo test -p orbitbot-server --bin orbitbotd form_lab -- --ignored --nocapture --test-threads 1
//!
//! `agent-browser` must be in the PATH; `FORM_LAB_SHAPES=a,b` runs only some shapes.

use super::*;
use crate::shop::pay_c::CardValues;
use crate::shop::pay_own;
use crate::shop::store::Move;
use std::sync::Arc;

fn site() -> String {
    std::env::var("FORM_LAB").expect("FORM_LAB names the running form-lab")
}

fn wanted(shape: &str) -> bool {
    std::env::var("FORM_LAB_SHAPES").map_or(true, |list| list.split(',').any(|s| s == shape))
}

fn fetch(url: &str) -> Value {
    let output = Command::new("curl").args(["-s", url]).output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

fn app() -> Arc<App> {
    let data = crate::runner::test_dir();
    let pc = crate::computer::Computer::parse(
        "local",
        data.join("ws").display().to_string(),
        data.clone(),
        0,
    )
    .unwrap();
    let app = crate::runner::test_app_on(data, pc);
    app.browser
        .store(true, std::sync::atomic::Ordering::Relaxed);
    app
}

#[test]
#[ignore = "needs agent-browser and the running form-lab"]
fn form_lab_logins() {
    logins(&app(), "lablogin", &site());
}

/// Every login page of the form-lab at `site`, in the browser of `bot`.
pub fn logins(app: &App, bot: &str, site: &str) {
    let browser = OrbiBrowser::new(app, bot);
    let fetch = |path: &str| fetch(&format!("{site}{path}"));
    let mut wrong = vec![];
    for (shape, end, sent) in [
        ("one-page", "done", true),
        ("two-step", "done", true),
        ("two-step-late", "done", true),
        ("no-hints", "done", true),
        ("labels", "done", true),
        ("shadow", "done", true),
        ("frame-same", "done", true),
        ("frame-cross", "done", true),
        ("controlled", "done", true),
        ("cookies", "done", true),
        ("toggle", "done", true),
        ("wrong", "failed", true),
        ("wrong-spa", "failed", true),
        ("slow", "done", true),
        ("code", "done", true),
        ("code-boxes", "done", true),
        ("popup", "done", true),
        ("new-tab", "done", true),
        ("badge", "done", true),
        ("captcha", "needs_user", false),
        ("passkey", "needs_user", false),
        ("register", "done", true),
    ] {
        if !wanted(shape) {
            continue;
        }
        fetch("/__reset");
        let started = Instant::now();
        let page = format!("{site}/login/{shape}");
        if let Err(e) = open(&browser, &page) {
            // The raw answer: here are no real logins.
            panic!("{e} {:?}", browser.batch(&[json!(["open", page])]));
        }
        let outcome = login(
            &browser,
            &Credentials {
                username: "orbi-test@example.com",
                password: "-Orbit-Tést 2026!€",
                code: &|| Some("492817".into()),
            },
            &|page| !page.starts_with(site) && !page.starts_with("http://localhost:"),
        );
        let got = fetch("/__got");
        let first = &got["logins"][0];
        let password = got["logins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["password"] == true);
        let status = match &outcome {
            Ok(end) => crate::vault::login_answer(end, "lab", true)["status"]
                .as_str()
                .unwrap()
                .to_string(),
            Err(why) => why.clone(),
        };
        let fine = status == end && password == sent && (!sent || first["user"] == true);
        println!(
            "{} {shape}: {status} in {:.1} s, server got {}, cookies {}",
            if fine { "ok  " } else { "FAIL" },
            started.elapsed().as_secs_f32(),
            got["logins"],
            got["cookies"]
        );
        if !fine || (shape == "cookies" && got["cookies"] != json!(["needed"])) {
            wrong.push(shape);
        }
        let _ = browser.batch(&[json!(["close"])]);
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs agent-browser and the running form-lab"]
async fn form_lab_checkouts() {
    crate::shop::set_test_origin(Some(site()));
    let app = app();
    app.vault
        .save(
            &app.db,
            None,
            "Zuhause",
            "address",
            &json!({"name": "Test User", "street": "Weg 1", "zip": "80331", "city": "München"}),
        )
        .unwrap();
    let mut wrong = vec![];
    // The status of the order after path B: `paying` and confirmed is "sent, the Orbi reads the
    // page"; `paying` without it is the live screen.
    for (shape, card, status, sent) in [
        ("plain", "4242424242424242", "sent", 1),
        ("long-year", "4242424242424242", "sent", 1),
        ("no-slash", "4242424242424242", "sent", 1),
        ("selects", "4242424242424242", "sent", 1),
        ("two-fields", "4242424242424242", "sent", 1),
        ("split", "4242424242424242", "sent", 1),
        ("format", "4242424242424242", "sent", 1),
        ("stripe", "4242424242424242", "sent", 1),
        ("stripe-one", "4242424242424242", "sent", 1),
        ("adyen", "4242424242424242", "sent", 1),
        ("mollie", "4242424242424242", "sent", 1),
        ("address", "4242424242424242", "sent", 1),
        ("method", "4242424242424242", "sent", 1),
        ("terms", "4242424242424242", "screen", 0),
        ("dearer", "4242424242424242", "price_changed", 0),
        ("bank", "4242424242424242", "screen", 1),
        // Its "no" is a page of its own without the card form: the Orbi reads it (`pay_own::after`).
        ("plain", "4000000000000002", "sent", 1),
        ("stripe", "4000000000000002", "declined", 1),
    ] {
        if !wanted(shape) {
            continue;
        }
        fetch(&format!("{}/__reset", site()));
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let url = format!("{}/kasse/{shape}", site());
        let order = json!({"checkoutUrl": url, "items": [{"name": "Kaffeebohnen", "qty": 1}],
            "totalCents": 1290, "idemKey": format!("{shape}-{card}")});
        let reply = crate::shop::order::create(&app, &bot, &order)
            .await
            .unwrap();
        let id = reply["orderId"].as_str().unwrap().to_string();
        let approved = Move {
            from: &["awaiting_approval"],
            to: "approved",
            actor: "user",
            detail: "test".into(),
            ..Default::default()
        };
        assert!(app.db.order_move(&id, &approved).unwrap());
        let order = app.db.order(&id).unwrap();
        let started = Instant::now();
        let app2 = app.clone();
        let seen = tokio::task::spawn_blocking(move || {
            // The browser is closed: the server opens the checkout itself.
            let mut browser = pay_own::AgentBrowser::new(&app2, &order);
            let card = CardValues::new(card, "12/30", "123", "Test User");
            pay_own::run(&app2, &order, card, &mut browser);
            let orbi = OrbiBrowser::new(&app2, &order.bot_id);
            let seen = look::<Value>(&orbi, "orbitForms.pay()", |_| &[]);
            let _ = orbi.batch(&[json!(["close"])]);
            seen.map(|s| s[0].look["filled"].clone())
        })
        .await
        .unwrap();
        let order = app.db.order(&id).unwrap();
        let now = match (order.status.as_str(), order.confirmed_by_user) {
            ("paying", true) => "sent",
            ("paying", false) => "screen",
            (other, _) => other,
        };
        let got = fetch(&format!("{}/__got", site()));
        let payments = got["payments"].as_array().unwrap();
        let right = payments.iter().all(|p| {
            p["number"] == true
                && p["exp"] == true
                && p["cvc"] == true
                && p["name"] == true
                && p["coupon"].is_null()
                && (shape != "address" || p["zip"] == "80331" && p["street"] == "Weg 1")
        });
        let all = serde_json::to_string(&app.db.messages_page(&bot, None, 80, None)).unwrap();
        let clean = !all.contains(card) && seen == Ok(json!(false));
        let fine = now == status && payments.len() == sent && right && clean;
        println!(
            "{} {shape} …{}: {now} in {:.1} s, shop got {}, fields empty after: {seen:?}",
            if fine { "ok  " } else { "FAIL" },
            &card[12..],
            started.elapsed().as_secs_f32(),
            got["payments"]
        );
        if !fine {
            wrong.push(shape);
        }
    }
    crate::shop::set_test_origin(None);
    assert!(wrong.is_empty(), "{wrong:?}");
}
