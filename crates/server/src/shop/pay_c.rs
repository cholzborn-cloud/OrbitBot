//! The pay container (ADR 30, option C without CDP): a short-lived container from the instance's
//! sandbox image that fills one checkout and presses the pay button once. It runs no model and no
//! Orbi code, has no API socket and no mounts, and is removed afterwards. The server drives it with
//! `docker exec -i <c> agent-browser batch --json`: the card number, expiry, CVC and holder travel
//! only on stdin, never in an argument or the environment, so no process list shows them.
//!
//! Two batches share one browser session. The first opens the checkout and reads the total; it
//! carries no card data, so a changed price never sees a card. After the total matched, the
//! server makes the one compare-and-set (`approved → paying`, attempt 0 → 1) and only then sends
//! the second batch: fill, click once, wait, read the page.

use super::grant::Grant;
use super::order::{post_cards, refreshed, ttl};
pub use super::pay_answer::{
    Outcome, Page, Submitted, exec_args, read_total_from, run_args, submitted_from,
};
use super::recipes::{self, Recipe};
use super::store::{Move, NewOrder, Order};
use super::watch::parse_price;
use super::{domain_of, money};
use crate::db::Report;
use crate::runner::App;
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

/// The card as the vault holds it. Never printed, never logged.
pub struct CardValues {
    number: String,
    expiry: String,
    cvc: String,
    holder: String,
}

impl std::fmt::Debug for CardValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CardValues(…)")
    }
}

impl CardValues {
    pub fn new(number: &str, expiry: &str, cvc: &str, holder: &str) -> Self {
        Self {
            number: number.chars().filter(char::is_ascii_digit).collect(),
            expiry: expiry.trim().to_string(),
            cvc: cvc.trim().to_string(),
            holder: holder.trim().to_string(),
        }
    }

    /// The code typed for this checkout wins over the stored one; an empty one changes nothing.
    pub(super) fn with_cvc(mut self, cvc: &str) -> Self {
        if !cvc.trim().is_empty() {
            self.cvc = cvc.trim().to_string();
        }
        self
    }

    /// The values for one fill batch on stdin (path B). Never logged.
    pub(super) fn parts(&self) -> (&str, &str, &str, &str) {
        (&self.number, &self.expiry, &self.cvc, &self.holder)
    }

    /// Whether there is no CVC, neither typed nor stored.
    pub(super) fn lacks_cvc(&self) -> bool {
        self.cvc.is_empty()
    }

    pub(super) fn last4(&self) -> String {
        let n = self.number.len();
        self.number[n.saturating_sub(4)..].to_string()
    }

    pub(super) fn from_vault(app: &App, entry_id: &str) -> Result<Self, String> {
        let entry = app
            .db
            .vault_entry(entry_id)
            .filter(|e| e.kind == "payment_card")
            .ok_or("Die Karte gibt es nicht mehr.")?;
        let values = app
            .vault
            .values(&entry)
            .map_err(|_| "Die Karte lässt sich nicht lesen.".to_string())?;
        let text = |key: &str| values[key].as_str().unwrap_or_default().to_string();
        let card = Self::new(
            &text("number"),
            &text("expiry"),
            &text("cvc"),
            &text("holder"),
        );
        if card.number.is_empty() {
            return Err("In der Karte fehlt die Nummer.".into());
        }
        Ok(card)
    }
}

pub trait PaySession: Send {
    /// Opens the checkout and reads the text of the total. No card data.
    fn read_total(&mut self) -> Result<String, String>;
    /// Fills the card, clicks the pay button once and reads the page.
    fn submit(&mut self, card: &CardValues) -> Submitted;
}

pub trait PayBackend: Send + Sync {
    fn start(&self, order: &Order, recipe: &Recipe) -> Result<Box<dyn PaySession>, String>;
}

/// The backend this server may pay with: the Docker pay container on a Docker computer, the
/// loopback stand-in in test mode, else none (then every order asks with a card).
pub fn backend(app: &App) -> Option<Arc<dyn PayBackend>> {
    #[cfg(test)]
    if let Some(stub) = tests::stub() {
        return Some(stub);
    }
    if app.pc.can_pay_in_browser() {
        let fake = std::env::var_os("SHOP_FAKE_SHOP_FILE").map(PathBuf::from);
        let label = std::env::var("PAY_LABEL")
            .ok()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| "orbitbot".into());
        return Some(Arc::new(DockerPay {
            image: app.pc.sandbox.image.clone(),
            label,
            fake_shop_file: fake,
        }));
    }
    (test_mode() && super::test_origin().is_some())
        .then(|| Arc::new(TestPay) as Arc<dyn PayBackend>)
}

fn test_mode() -> bool {
    std::env::var_os("ORBITBOT_TEST_MODE").is_some_and(|v| v == "1")
}

// ---------------------------------------------------------------- the batches (pure)

pub fn container_name(order_id: &str) -> String {
    format!("orbitbot-pay-{order_id}")
}

/// Batch one: open the checkout, read the total. Nothing secret.
pub fn open_batch(recipe: &Recipe, url: &str) -> String {
    json!([["open", url], ["get", "text", recipe.total_selector]]).to_string()
}

/// Batch two: the card, one click, a short wait, the address and the text of the page.
pub fn submit_batch(recipe: &Recipe, card: &CardValues) -> String {
    json!([
        ["fill", recipe.fields.number, card.number],
        ["fill", recipe.fields.expiry, card.expiry],
        ["fill", recipe.fields.cvc, card.cvc],
        ["fill", recipe.fields.holder, card.holder],
        ["click", recipe.submit],
        ["wait", "1500"],
        ["get", "url"],
        ["get", "text", "body"]
    ])
    .to_string()
}

pub fn classify(recipe: &Recipe, page: &Page) -> Outcome {
    super::pay_answer::classify_with(
        recipe.confirm_marker,
        recipe.decline_markers,
        recipe.wait_markers,
        page,
    )
}

// ---------------------------------------------------------------- Docker

pub struct DockerPay {
    pub image: String,
    pub label: String,
    pub fake_shop_file: Option<PathBuf>,
}

/// Docker for one step, a new container included.
const DOCKER_LIMIT: std::time::Duration = std::time::Duration::from_secs(2 * 60);
/// The pay container ends itself after ten minutes (`sleep 600`); after that nobody answers.
const PAY_LIMIT: std::time::Duration = std::time::Duration::from_secs(11 * 60);

fn docker(args: &[String]) -> Result<std::process::Output, String> {
    let mut command = Command::new("docker");
    command.args(args);
    crate::computer::output_within(command, DOCKER_LIMIT).map_err(|e| format!("docker: {e}"))
}

fn docker_ok(args: &[String]) -> Result<String, String> {
    let output = docker(args)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(300)
            .collect())
    }
}

struct DockerSession {
    name: String,
    recipe: Recipe,
    url: String,
}

impl Drop for DockerSession {
    fn drop(&mut self) {
        // Always: the container never outlives the payment (and `sleep 600` ends it anyway).
        let _ = docker(&["rm".into(), "-f".into(), self.name.clone()]);
    }
}

impl DockerSession {
    fn exec(&self, commands: &str) -> Result<std::process::Output, String> {
        let mut command = Command::new("docker");
        command.args(exec_args(&self.name));
        crate::browser_form::limited_with_stdin(command, commands.as_bytes(), PAY_LIMIT)
    }
}

impl PaySession for DockerSession {
    fn read_total(&mut self) -> Result<String, String> {
        let output = self.exec(&open_batch(&self.recipe, &self.url))?;
        read_total_from(&output.stdout)
    }

    fn submit(&mut self, card: &CardValues) -> Submitted {
        match self.exec(&submit_batch(&self.recipe, card)) {
            Ok(output) => submitted_from(&output.stdout, output.status.success()),
            Err(_) => Submitted::Unclear("Der Browser im Bezahl-Container antwortet nicht.".into()),
        }
    }
}

impl PayBackend for DockerPay {
    fn start(&self, order: &Order, recipe: &Recipe) -> Result<Box<dyn PaySession>, String> {
        let name = container_name(&order.id);
        docker_ok(&run_args(&name, &self.label, &self.image))?;
        // From here on the guard removes the container, whatever fails.
        let session = DockerSession {
            name: name.clone(),
            recipe: recipe.clone(),
            url: order.checkout_url.clone(),
        };
        if recipe.seed_fake_shop {
            // Test shop only: it runs inside the pay container, on the loopback of that container.
            let file = self
                .fake_shop_file
                .as_ref()
                .ok_or("SHOP_FAKE_SHOP_FILE fehlt: Der Test-Shop kann nicht gestartet werden.")?;
            let port = recipe.origin.rsplit(':').next().unwrap_or("4242");
            docker_ok(&[
                "cp".into(),
                file.display().to_string(),
                format!("{name}:/tmp/fake-shop.mjs"),
            ])?;
            docker_ok(&[
                "exec".into(),
                "-d".into(),
                name.clone(),
                "node".into(),
                "/tmp/fake-shop.mjs".into(),
                port.into(),
            ])?;
            let probe = format!(
                "fetch('http://127.0.0.1:{port}/').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"
            );
            let mut ready = false;
            for _ in 0..40 {
                if docker_ok(&[
                    "exec".into(),
                    name.clone(),
                    "node".into(),
                    "-e".into(),
                    probe.clone(),
                ])
                .is_ok()
                {
                    ready = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            if !ready {
                return Err("Der Test-Shop im Bezahl-Container startet nicht.".into());
            }
        }
        Ok(Box::new(session))
    }
}

// ---------------------------------------------------------------- test stand-in (no Docker)

/// Test mode without Docker: talks to the loopback fake shop over HTTP, like the browser in the
/// container would. Only for `SHOP_TEST_ORIGIN`; a real shop never gets here (`recipes::for_origin`).
pub struct TestPay;

struct TestSession {
    url: String,
    client: reqwest::blocking::Client,
    recipe: Recipe,
}

fn inner_text_of(html: &str, id: &str) -> Option<String> {
    let at = html.find(&format!("id=\"{id}\""))?;
    let start = html[at..].find('>')? + at + 1;
    let end = html[start..].find('<')? + start;
    Some(html[start..end].trim().to_string())
}

impl PaySession for TestSession {
    fn read_total(&mut self) -> Result<String, String> {
        let html = self
            .client
            .get(&self.url)
            .send()
            .and_then(reqwest::blocking::Response::text)
            .map_err(|e| format!("Die Kasse ließ sich nicht öffnen: {e}"))?;
        let id = self.recipe.total_selector.trim_start_matches('#');
        inner_text_of(&html, id).ok_or_else(|| "Der Betrag stand nicht auf der Seite.".into())
    }

    fn submit(&mut self, card: &CardValues) -> Submitted {
        let product = reqwest::Url::parse(&self.url)
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "p")
                    .map(|(_, v)| v.into_owned())
            })
            .unwrap_or_else(|| "p1".into());
        let pay = format!("{}/pay", self.recipe.origin);
        let form = [
            ("p", product.as_str()),
            ("number", card.number.as_str()),
            ("exp", card.expiry.as_str()),
            ("cvc", card.cvc.as_str()),
            ("name", card.holder.as_str()),
        ];
        match self.client.post(pay).form(&form).send() {
            Ok(response) => {
                let url = response.url().to_string();
                match response.text() {
                    Ok(text) => Submitted::Page(Page { url, text }),
                    Err(e) => Submitted::Unclear(format!("Die Seite war nicht lesbar: {e}")),
                }
            }
            Err(e) if e.is_connect() => Submitted::Not("Der Shop antwortet nicht.".into()),
            Err(e) => Submitted::Unclear(format!("Keine Antwort nach dem Bezahlen: {e}")),
        }
    }
}

impl PayBackend for TestPay {
    fn start(&self, order: &Order, recipe: &Recipe) -> Result<Box<dyn PaySession>, String> {
        if super::test_origin().as_deref() != Some(order.shop_origin.as_str()) {
            return Err("Nur der Test-Shop darf so bezahlt werden.".into());
        }
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Box::new(TestSession {
            url: order.checkout_url.clone(),
            client,
            recipe: recipe.clone(),
        }))
    }
}

// ---------------------------------------------------------------- the run

/// A line in the routine's chat.
pub(super) fn line(app: &App, bot_id: &str, icon: &str, title: &str, text: &str) {
    app.add_card(
        bot_id,
        json!({ "kind": "line", "icon": icon, "title": title.chars().take(80).collect::<String>(),
                "text": text.chars().take(200).collect::<String>() }),
    )
    .report("post a pay line");
}

pub(super) fn tell(app: &Arc<App>, bot_id: &str, text: &str) {
    super::pay_a::wake(app, bot_id, text);
}

/// Nothing was sent to the shop, so the normal order card takes over: a new order with the
/// total the shop showed (or the same one) and its approval card; the old one never pays.
pub(super) fn fall_back(app: &Arc<App>, old: &Order, new_total: Option<i64>, why: &str) {
    // Nothing was paid: the next pay card asks again, nothing is kept.
    super::pay_b::finish_keep(app, &old.id, "price_changed");
    let moved = app.db.order_move(
        &old.id,
        &Move {
            from: &["approved"],
            to: if new_total.is_some() {
                "price_changed"
            } else {
                "cancelled"
            },
            actor: "server",
            detail: why.chars().take(200).collect(),
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("fall back to a card") != Some(true) {
        return;
    }
    if new_total.is_some() {
        super::pay_b::close_pay_card(app, old, "price_changed");
    }
    refreshed(app, &old.id);
    successor_card(app, old, new_total);
    line(
        app,
        &old.bot_id,
        "alert",
        "Bitte selbst freigeben",
        &format!(
            "Der Kauf bei {} läuft nicht allein: {why} Du bekommst eine neue Bezahlkarte.",
            domain_of(&old.shop_origin)
        ),
    );
}

/// A new order like `old` (with `new_total` if the shop asks for another one) and its pay card.
pub(super) fn successor_card(app: &Arc<App>, old: &Order, new_total: Option<i64>) {
    let total = new_total.unwrap_or(old.total_cents);
    let new = NewOrder {
        id: crate::short_id(),
        bot_id: old.bot_id.clone(),
        run_origin: old.run_origin.clone(),
        routine_id: old.routine_id.clone(),
        idem_key: format!("{}:c", old.id),
        replaces: Some(old.id.clone()),
        shop_origin: old.shop_origin.clone(),
        shop_name: old.shop_name.clone(),
        checkout_url: old.checkout_url.clone(),
        items: old.items.clone(),
        items_hash: crate::attachments::sha1_hex(
            json!([old.shop_origin, old.items, total, old.currency])
                .to_string()
                .as_bytes(),
        ),
        total_cents: total,
        currency: old.currency.clone(),
        address_entry: old.address_entry.clone(),
        payment_kind: "screen".into(),
        payment_entry: None,
        gift: old.gift.clone(),
        deliver_by: old.deliver_by.clone(),
        expires_at: crate::db::now() + ttl().as_millis() as i64,
    };
    let Ok((order, true)) = app.db.order_insert(&new) else {
        return;
    };
    // The card is made here, on a blocking thread of the runtime.
    let posted = tokio::runtime::Handle::try_current()
        .ok()
        .map(|handle| handle.block_on(post_cards(app, &order)));
    if !matches!(posted, Some(Ok(()))) {
        warn!(
            "shop",
            "The fallback card for order {} was not made", old.id
        );
    }
}

/// One payment through the pay container. Runs on a blocking thread, never on the async workers.
pub fn run(app: &Arc<App>, order_id: &str, backend: &dyn PayBackend) {
    run_with_recipe(app, order_id, backend, recipes::for_origin)
}

pub(super) fn run_with_recipe(
    app: &Arc<App>,
    order_id: &str,
    backend: &dyn PayBackend,
    lookup: fn(&str) -> Option<Recipe>,
) {
    let Some(order) = app.db.order(order_id) else {
        return;
    };
    let grant = app
        .db
        .order_grant_id(order_id)
        .and_then(|id| app.db.grant(&id));
    let (Some(grant), Some(recipe)) = (grant, lookup(&order.shop_origin)) else {
        fall_back(
            app,
            &order,
            None,
            "Für diesen Shop gibt es keine Bezahl-Anleitung.",
        );
        return;
    };
    let card = match CardValues::from_vault(app, &grant.payment_entry) {
        Ok(card) => card,
        Err(why) => return fall_back(app, &order, None, &why),
    };
    // A card that has run out would only be declined at the shop: the user gets the pay card
    // instead, like the pay card refuses an expired saved card (`pay_b`).
    if super::pay_b::run_out(card.parts().1, super::pay_b::this_month()) {
        return fall_back(app, &order, None, "Die gespeicherte Karte ist abgelaufen.");
    }
    // A grant cannot supply a security code. Ask the user before opening the checkout.
    if card.lacks_cvc() && recipe.cvc_required {
        return fall_back(
            app,
            &order,
            None,
            "Die gespeicherte Karte hat keine Prüfnummer, und dieser Shop fragt danach.",
        );
    }
    let mut session = match backend.start(&order, &recipe) {
        Ok(session) => session,
        Err(why) => {
            warn!(
                "shop",
                "Pay container for {order_id}: {}",
                app.vault.mask(&why)
            );
            return fall_back(app, &order, None, "Der Bezahl-Container startet nicht.");
        }
    };
    // 1. The total, read before any card data is sent.
    let seen = match session.read_total() {
        Ok(text) => parse_price(&text),
        Err(why) => {
            warn!(
                "shop",
                "Pay container for {order_id}: {}",
                app.vault.mask(&why)
            );
            return fall_back(app, &order, None, "Die Kasse ließ sich nicht lesen.");
        }
    };
    match seen {
        Some(cents) if cents == order.total_cents => {}
        Some(cents) => {
            return fall_back(
                app,
                &order,
                Some(cents),
                &format!(
                    "Die Kasse verlangt {} statt {}.",
                    money(cents, &order.currency),
                    money(order.total_cents, &order.currency)
                ),
            );
        }
        None => return fall_back(app, &order, None, "Den Betrag der Kasse gibt es nicht."),
    }
    // 2. The one compare-and-set before the click: a revoked grant stops the payment right here.
    let go = {
        let _ops = app
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let still = app
            .db
            .grant_active(&grant.routine_id, crate::db::now())
            .is_some_and(|g: Grant| g.id == grant.id);
        still
            && app
                .db
                .order_move(
                    order_id,
                    &Move {
                        from: &["approved"],
                        to: "paying",
                        actor: &format!("grant:{}", grant.id),
                        detail: "pay container".into(),
                        attempt_up: true,
                        ..Default::default()
                    },
                )
                .report("start the pay container payment")
                == Some(true)
    };
    if !go {
        return fall_back(app, &order, None, "Die Erlaubnis gilt nicht mehr.");
    }
    refreshed(app, order_id);
    // 3. Fill, click once, read the page.
    let outcome = match session.submit(&card) {
        Submitted::Not(why) => {
            settle(app, &order, "failed", &why, None);
            tell(
                app,
                &order.bot_id,
                &format!(
                    "Die Bestellung {order_id} wurde nicht abgeschickt ({why}). Sag dem Nutzer, dass nichts bestellt wurde."
                ),
            );
            return;
        }
        Submitted::Unclear(why) => {
            settle(app, &order, "unknown", &why, None);
            line(
                app,
                &order.bot_id,
                "alert",
                "Unklar, ob bezahlt",
                "Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.",
            );
            tell(
                app,
                &order.bot_id,
                &format!(
                    "Bei der Bestellung {order_id} war unklar, ob bezahlt wurde ({why}). Sie wird nicht wiederholt. Sag dem Nutzer, er soll Bank oder Bestellmail prüfen."
                ),
            );
            return;
        }
        Submitted::Page(page) => classify(&recipe, &page),
    };
    let domain = domain_of(&order.shop_origin);
    match outcome {
        Outcome::Paid(no) => {
            settle(app, &order, "paid", "pay container", no.clone());
            let text = match &no {
                Some(no) => format!("{domain}, Bestellung Nr. {no}"),
                None => domain.clone(),
            };
            line(
                app,
                &order.bot_id,
                "cart",
                &format!("Gekauft für {}", money(order.total_cents, &order.currency)),
                &text,
            );
        }
        Outcome::Declined => {
            settle(app, &order, "declined", "declined by the shop", None);
            line(
                app,
                &order.bot_id,
                "alert",
                "Nicht bezahlt",
                &format!("{domain} hat die Zahlung abgelehnt."),
            );
            tell(
                app,
                &order.bot_id,
                &format!(
                    "Die Zahlung der Bestellung {order_id} wurde abgelehnt. Bestell nichts nochmal; sag dem Nutzer Bescheid."
                ),
            );
        }
        Outcome::NeedsPerson => {
            settle(
                app,
                &order,
                "unknown",
                "3-D Secure or a check by a person",
                None,
            );
            line(
                app,
                &order.bot_id,
                "alert",
                "Bitte selbst bezahlen",
                &format!(
                    "{domain} will eine Bestätigung (zum Beispiel 3-D Secure). Der Server kann das nicht; prüf die Bestellung selbst."
                ),
            );
            tell(
                app,
                &order.bot_id,
                &format!(
                    "Die Bestellung {order_id} wartet auf eine Bestätigung der Bank oder des Shops. Sie steht auf unklar und wird nicht wiederholt. Sag dem Nutzer, er soll selbst bezahlen oder prüfen."
                ),
            );
        }
        Outcome::Unknown => {
            settle(app, &order, "unknown", "page not recognised", None);
            line(
                app,
                &order.bot_id,
                "alert",
                "Unklar, ob bezahlt",
                "Die Seite nach dem Bezahlen war unklar. Bitte Bank oder Bestellmail prüfen.",
            );
            tell(
                app,
                &order.bot_id,
                &format!(
                    "Bei der Bestellung {order_id} war unklar, ob bezahlt wurde. Sie wird nicht wiederholt. Sag dem Nutzer, er soll Bank oder Bestellmail prüfen."
                ),
            );
        }
    }
}

pub(super) fn settle(
    app: &Arc<App>,
    order: &Order,
    to: &str,
    detail: &str,
    number: Option<String>,
) {
    super::pay_b::finish_keep(app, &order.id, to);
    let moved = app.db.order_move(
        &order.id,
        &Move {
            from: &["paying"],
            to,
            actor: "server",
            detail: detail.into(),
            confirmed: to == "paid",
            order_no: number,
            error: match to {
                "unknown" => Some("Unklar, ob bezahlt. Prüf Bank oder Bestellmail.".into()),
                "failed" => Some(detail.chars().take(200).collect()),
                _ => None,
            },
            finished: true,
            ..Default::default()
        },
    );
    if moved.report("settle a pay container order") == Some(true) {
        refreshed(app, &order.id);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    static STUB: Mutex<Option<Arc<dyn PayBackend>>> = Mutex::new(None);

    pub fn stub() -> Option<Arc<dyn PayBackend>> {
        STUB.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_stub(backend: Option<Arc<dyn PayBackend>>) {
        *STUB.lock().unwrap_or_else(|e| e.into_inner()) = backend;
    }

    fn recipe() -> Recipe {
        recipes::Recipe {
            origin: "http://127.0.0.1:4242".into(),
            checkout_path: "/checkout",
            total_selector: "#total",
            fields: recipes::Fields {
                number: "#cc-number",
                expiry: "#cc-exp",
                cvc: "#cc-cvc",
                holder: "#cc-name",
            },
            submit: "form button[type=submit]",
            confirm_marker: "Bestellung Nr.",
            decline_markers: &["Zahlung abgelehnt"],
            wait_markers: &["3-D Secure"],
            cvc_required: true,
            seed_fake_shop: true,
        }
    }

    fn card() -> CardValues {
        CardValues::new("4242 4242 4242 4242", "12/99", "123", "Test User")
    }

    #[test]
    fn card_data_never_in_argv() {
        // The built docker commands hold the container, the label, the image and the program, not a digit of the card.
        let all: Vec<String> = [
            run_args(
                &container_name("o1"),
                "step7test",
                "orbitbot-sandbox:step7test",
            ),
            exec_args(&container_name("o1")),
        ]
        .concat();
        for arg in &all {
            for secret in ["4242", "4242424242424242", "12/99", "123", "Test User"] {
                if secret == "123" {
                    // "123" is a part of no argument either, but a plain substring test would be silly for the digit run.
                    assert!(!arg.contains("123"), "{arg}");
                } else {
                    assert!(!arg.contains(secret), "{arg} holds {secret}");
                }
            }
            assert!(!arg.contains("--env=") && !arg.contains("CARD"), "{arg}");
        }
        // The environment of the container is a home, the browser path and flags, nothing else.
        let envs: Vec<_> = all
            .windows(2)
            .filter(|w| w[0] == "--env")
            .map(|w| w[1].as_str())
            .collect();
        assert_eq!(
            envs,
            [
                "HOME=/tmp",
                "TMPDIR=/tmp",
                "AGENT_BROWSER_EXECUTABLE_PATH=/usr/local/bin/orbitbot-chrome",
                "AGENT_BROWSER_ARGS=--no-sandbox"
            ]
        );
        // The reply never echoes the commands (they hold the card).
        let args = exec_args("c");
        let at = |word: &str| args.iter().position(|a| a == word).unwrap();
        // agent-browser 0.45 refuses `--omit-command` in front of `batch` ("Unknown command").
        assert!(at("batch") < at("--omit-command"));
        // The card is in the stdin batch, and only in the second one.
        let second = submit_batch(&recipe(), &card());
        assert!(second.contains("4242424242424242") && second.contains("12/99"));
        let first = open_batch(&recipe(), "http://127.0.0.1:4242/checkout?p=p1");
        assert!(!first.contains("4242424242424242") && !first.contains("fill"));
    }

    #[test]
    fn the_pay_container_has_no_socket_no_mounts_and_no_powers() {
        let args = run_args("orbitbot-pay-o1", "step7test", "orbitbot-sandbox:step7test");
        let joined = args.join(" ");
        for wanted in [
            "--user 65534:65534",
            // `nobody` has no home of its own; without a writable one the browser cannot start.
            "--env HOME=/tmp",
            "--init",
            "--cpus 1",
            "--cap-drop ALL",
            "--security-opt no-new-privileges",
            "--memory 1g",
            "--label orbitbot.pay=step7test",
            "--rm",
            "sleep 600",
        ] {
            assert!(joined.contains(wanted), "{joined} lacks {wanted}");
        }
        for never in [
            "--mount",
            "-v ",
            "--volume",
            "orbitbot.sock",
            "--privileged",
            "--network host",
        ] {
            assert!(!joined.contains(never), "{joined} has {never}");
        }
        // The Orbi containers' own label is not on it: `require_managed` never treats it as theirs.
        assert!(!joined.contains("orbitbot.managed"));
    }

    #[test]
    fn the_pages_after_the_click_are_told_apart() {
        let r = recipe();
        let page = |text: &str| Page {
            url: "http://127.0.0.1:4242/x".into(),
            text: text.into(),
        };
        assert_eq!(
            classify(&r, &page("<h1>Danke, Bestellung Nr. 1001</h1>")),
            Outcome::Paid(Some("1001".into()))
        );
        assert_eq!(
            classify(&r, &page("Zahlung abgelehnt. Deine Karte wurde abgelehnt.")),
            Outcome::Declined
        );
        assert_eq!(
            classify(&r, &page("3-D Secure: Bitte bestätige")),
            Outcome::NeedsPerson
        );
        assert_eq!(classify(&r, &page("Fehler")), Outcome::Unknown);
        // Two answers at once is no answer.
        assert_eq!(
            classify(&r, &page("Bestellung Nr. 5 und Zahlung abgelehnt")),
            Outcome::Unknown
        );
    }

    #[test]
    fn the_batch_answers_are_read_step_by_step() {
        let first =
            r#"[{"success":true,"result":"x"},{"success":true,"result":"Gesamt: 12,90 €"}]"#
                .as_bytes();
        assert_eq!(read_total_from(first).unwrap(), "Gesamt: 12,90 €");
        assert!(read_total_from(br#"[{"success":false,"error":"boom"}]"#).is_err());
        assert!(read_total_from(b"not json").is_err());
        let ok = |t: &str| json!({"success": true, "result": t});
        let good = json!([
            ok(""),
            ok(""),
            ok(""),
            ok(""),
            ok(""),
            ok(""),
            ok("http://x/confirm/1"),
            ok("Danke, Bestellung Nr. 1")
        ]);
        match submitted_from(good.to_string().as_bytes(), true) {
            Submitted::Page(p) => {
                assert!(p.text.contains("Nr. 1") && p.url.ends_with("/confirm/1"))
            }
            other => panic!("{other:?}"),
        }
        // A fill that failed stops the batch before the click: nothing was sent.
        let failed = json!([ok(""), {"success": false, "error": "no such element"}]);
        assert!(matches!(
            submitted_from(failed.to_string().as_bytes(), false),
            Submitted::Not(_)
        ));
        // The click went through but the page cannot be read: nobody knows.
        let clicked = json!([ok(""), ok(""), ok(""), ok(""), ok("")]);
        assert!(matches!(
            submitted_from(clicked.to_string().as_bytes(), false),
            Submitted::Unclear(_)
        ));
        assert!(matches!(submitted_from(b"", false), Submitted::Unclear(_)));
        // Four fills ok, the click reports failure (a navigation can look like one): the form
        // may have been posted. Unclear, never "not sent", so nobody orders twice.
        let click_failed =
            json!([ok(""), ok(""), ok(""), ok(""), {"success": false, "error": "timeout"}]);
        assert!(matches!(
            submitted_from(click_failed.to_string().as_bytes(), false),
            Submitted::Unclear(_)
        ));
        // The click is missing altogether (bail after the fills).
        let four = json!([ok(""), ok(""), ok(""), ok("")]);
        assert!(matches!(
            submitted_from(four.to_string().as_bytes(), false),
            Submitted::Unclear(_)
        ));
    }

    #[test]
    fn the_order_number_is_capped() {
        let r = recipe();
        let page = Page {
            url: String::new(),
            text: format!("{} {}", r.confirm_marker, "A".repeat(200)),
        };
        match classify(&r, &page) {
            Outcome::Paid(Some(n)) => assert_eq!(n.len(), 40),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_total_is_found_in_the_fake_shops_page() {
        let html = r#"<p data-orbit-total="12.90" id="total">Gesamt: 12,90 €</p>"#;
        assert_eq!(inner_text_of(html, "total").unwrap(), "Gesamt: 12,90 €");
        assert_eq!(parse_price("Gesamt: 12,90 €"), Some(1290));
    }

    #[test]
    fn a_card_is_never_printed() {
        assert_eq!(format!("{:?}", card()), "CardValues(…)");
    }
}
