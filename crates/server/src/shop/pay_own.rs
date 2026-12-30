//! Path B (ADR 31 D3): a shop without a pay recipe. The user typed the card into the pay card;
//! the server enters it into the Orbi's own browser, where the cart and the login are.
//!
//! Guard rails, in this order: the Orbi is paused; the page must stand on the order's shop origin;
//! the total on the page must equal the order total (else `price_changed` and a new pay card,
//! before any card value flows); the card fields are in the page itself or in a frame of a known
//! payment provider (`frame_trusted`), never in any other frame; each field is typed and checked,
//! and the page is read once more, all before the order counts as `paying`; then one click. After
//! it the server waits until the page leaves the card form. A page that stays, or that still holds
//! the card at another address, gets its fields cleared (or is reloaded) before the Orbi runs
//! again. Unknown fields, 3-D Secure or a CAPTCHA fall back to path A, the live screen. Card values
//! live in memory only: never in the database, a log, a process argument or the chat.

use super::pay_c::{self, CardValues};
use super::store::{Move, Order};
use super::watch::parse_price;
use super::{domain_of, money, origin_of};
use crate::browser_form::{self, Driver, Frame, OrbiBrowser, Press, Seen, Spot, Want};
use crate::db::Report;
use crate::runner::App;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// How often the server looks whether the page left the card form (about one second apart).
const WAIT_ROUNDS: usize = 25;
/// How often it looks for the card form before it gives up: payment fields load late.
const FORM_ROUNDS: usize = 12;
/// How often a form without a code field is read again before it is filled without one.
const LATE_ROUNDS: usize = 4;
/// A page that left the form is looked at again: the bank's page often comes a moment later.
const LEFT_ROUNDS: usize = 3;
/// How often in a row a page of the shop has to look like no checkout before the checkout is opened.
const ELSEWHERE_ROUNDS: usize = 4;

/// The detail of `approved → paying` right before the server's click: from then on the shop may
/// have the money.
pub(super) const CLICKS: &str = "pay card, own browser";

/// One marked field and where it is.
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Field {
    /// `number` (or `number0`…`number3`), `expiry`, `month`, `year`, `cvc`, `holder`, `zip`,
    /// `city`, `street`.
    pub key: String,
    /// How the field wants the expiry or the year (`MM/YY`, `MMYY`, `MM/YYYY`, `MMYYYY`, `month`, `YYYY`).
    pub format: Option<String>,
    pub select: bool,
    pub empty: bool,
    #[serde(skip)]
    pub path: Vec<usize>,
    #[serde(skip)]
    pub origin: String,
}

/// What one document answered (`orbitForms.pay()`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CardLook {
    url: String,
    fields: Vec<Field>,
    submit: bool,
    unclear: bool,
    total: Option<String>,
    currency: Option<String>,
    captcha: bool,
    three_ds: bool,
    bank_asks: bool,
    bank_words: bool,
    text: String,
    filled: bool,
    method: bool,
    frames: Vec<Frame>,
}

/// The page with its trusted frames as one. No card value is ever in here: `number_filled` only
/// says whether a card field holds anything.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Scan {
    pub url: String,
    pub fields: Vec<Field>,
    /// Where the one pay button is.
    pub submit: Option<(Vec<usize>, String)>,
    /// Several different pay buttons.
    pub unclear: bool,
    /// The text of the total (`12,90`), when exactly one total was on the page.
    pub total: Option<String>,
    /// The sign or code right beside that total (`€`, `CHF`), when there is one.
    pub currency: Option<String>,
    /// Card fields in a frame of somebody the server does not know.
    pub foreign_frame: bool,
    pub captcha: bool,
    /// A challenge of the bank stands on the page.
    pub three_ds: bool,
    /// The page asks for a confirmation in the bank's app or a TAN.
    pub bank_asks: bool,
    /// The page only talks about 3-D Secure or a banking app.
    pub bank_words: bool,
    /// The start of the visible text, for the words of a declined card.
    pub text: String,
    pub number_filled: bool,
    /// "Kreditkarte" can be chosen, and no card field is there yet.
    pub method: bool,
}

impl Scan {
    fn has(&self, key: &str) -> bool {
        self.fields.iter().any(|f| f.key == key)
    }

    fn number(&self) -> bool {
        self.has("number") || self.has("number3")
    }

    fn merge(shop_origin: &str, seen: Vec<Seen<CardLook>>) -> Self {
        let mut all = Self::default();
        let mut trusted: Vec<Vec<usize>> = vec![];
        for Seen { path, look } in seen {
            let origin = browser_form::page_origin(&look.url).unwrap_or_default();
            let known = path.is_empty()
                || (trusted.contains(&path[..path.len() - 1].to_vec())
                    && frame_trusted(shop_origin, &origin));
            all.captcha |= look.captcha;
            all.three_ds |= look.three_ds;
            if !known {
                all.foreign_frame |= look
                    .fields
                    .iter()
                    .any(|f| f.key.starts_with("number") || f.key == "cvc");
                continue;
            }
            trusted.push(path.clone());
            for mut field in look.fields {
                if !all.has(&field.key) {
                    field.path.clone_from(&path);
                    field.origin.clone_from(&origin);
                    all.fields.push(field);
                }
            }
            all.unclear |= look.unclear;
            if look.submit {
                // One button in the page and one in the provider's form: nobody knows which.
                all.unclear |= all.submit.is_some();
                all.submit = all.submit.or(Some((path.clone(), origin)));
            }
            if all.total.is_none() {
                (all.total, all.currency) = (look.total, look.currency);
            }
            all.number_filled |= look.filled;
            if path.is_empty() {
                all.url = look.url;
                all.text = look.text;
                all.bank_asks = look.bank_asks;
                all.bank_words = look.bank_words;
                all.method = look.method;
            }
        }
        all
    }
}

/// Payment providers whose card fields live in their own frame. The card may be typed there: this
/// is the shop's normal way to take a card, and the frame's address is checked in the frame itself.
const PROVIDERS: &[&str] = &[
    "stripe.com",
    "stripe.network",
    "adyen.com",
    "adyenpayments.com",
    "mollie.com",
    "braintreegateway.com",
    "braintree-api.com",
    "paypal.com",
    "checkout.com",
    "squareup.com",
    "squarecdn.com",
    "klarna.com",
    "klarnacdn.net",
    "worldpay.com",
    "cybersource.com",
    "authorize.net",
    "unzer.com",
    "heidelpay.com",
    "payone.com",
    "pay1.de",
    "computop.com",
    "computop-paygate.com",
    "saferpay.com",
    "datatrans.com",
    "datatrans.ch",
    "novalnet.de",
    "sumup.com",
    "shopify.com",
    "shopifycs.com",
    "recurly.com",
    "chargebee.com",
    "spreedly.com",
    "basistheory.com",
    "verygoodvault.com",
    "paddle.com",
    "six-payment-services.com",
    "ogone.com",
    "worldline-solutions.com",
    "v-psp.com",
    "nets.eu",
    "dibspayment.eu",
    "multisafepay.com",
    "buckaroo.nl",
    "pay.nl",
    "micropayment.de",
    "secupay.com",
    "payu.com",
];

/// Whether card values may be typed into a frame of this origin inside the shop's checkout: the
/// shop itself, another host of the same site, or a known payment provider, over https.
pub fn frame_trusted(shop_origin: &str, frame_origin: &str) -> bool {
    if frame_origin == shop_origin {
        return true;
    }
    let Ok(url) = reqwest::Url::parse(frame_origin) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    // The test shop of this server: its "payment provider" is the same machine under another name.
    if super::test_origin().as_deref() == Some(shop_origin) && host == "localhost" {
        return true;
    }
    url.scheme() == "https"
        && (crate::product_page::same_site(shop_origin, frame_origin)
            || PROVIDERS
                .iter()
                .any(|p| host == *p || host.strip_suffix(p).is_some_and(|h| h.ends_with('.'))))
}

/// The decision before any card value leaves the server.
#[derive(Debug, PartialEq)]
pub enum Before {
    Fill,
    /// The page asks for another amount: a new pay card with it.
    PriceChanged(i64),
    /// The server cannot fill this page: the user pays on the live screen.
    Screen(&'static str),
}

/// Whether the sign beside the total surely means another currency than the order's. `$` is the
/// sign of many dollars, and a sign nobody knows says nothing.
fn other_currency(sign: &str, currency: &str) -> bool {
    let currency = currency.to_uppercase();
    match sign.to_uppercase().as_str() {
        "€" | "EUR" => currency != "EUR",
        "£" | "GBP" => currency != "GBP",
        "CHF" => currency != "CHF",
        "USD" => currency != "USD",
        "$" => matches!(currency.as_str(), "EUR" | "GBP" | "CHF"),
        _ => false,
    }
}

/// Checks the page before the fill. Pure, so every refusal has a test.
pub fn before(
    shop_origin: &str,
    total_cents: i64,
    currency: &str,
    scan: &Scan,
    card_has_cvc: bool,
) -> Before {
    if origin_of(&scan.url).as_deref() != Some(shop_origin) {
        return Before::Screen("Der Browser steht nicht auf der Kasse des Shops.");
    }
    if scan.three_ds || (scan.bank_words && !scan.number()) {
        return Before::Screen("Die Bank will die Zahlung direkt bestätigen lassen.");
    }
    let dates = scan.has("expiry") || (scan.has("month") && scan.has("year"));
    if !scan.number() || !dates {
        return Before::Screen(if scan.captcha {
            "Die Kasse zeigt eine Prüfung gegen Roboter."
        } else if scan.foreign_frame {
            "Die Kartenfelder liegen in einem Rahmen eines unbekannten Anbieters."
        } else {
            "Die Kartenfelder der Kasse habe ich nicht sicher erkannt."
        });
    }
    // The user approved an amount in one currency: the same number in another one is another price.
    if scan
        .currency
        .as_deref()
        .is_some_and(|sign| other_currency(sign, currency))
    {
        return Before::Screen("Die Kasse rechnet in einer anderen Währung als die Bestellung.");
    }
    match scan.total.as_deref().and_then(parse_price) {
        Some(cents) if cents == total_cents => {}
        Some(cents) => return Before::PriceChanged(cents),
        None => return Before::Screen("Den Betrag der Kasse konnte ich nicht sicher lesen."),
    }
    if scan.unclear || scan.submit.is_none() {
        return Before::Screen("Den Knopf zum Bezahlen habe ich nicht sicher erkannt.");
    }
    if scan.has("cvc") && !card_has_cvc {
        return Before::Screen("Der Shop fragt nach der Prüfnummer.");
    }
    if scan.captcha {
        return Before::Screen("Die Kasse zeigt eine Prüfung gegen Roboter.");
    }
    Before::Fill
}

/// What the page means after the click.
#[derive(Debug, PartialEq)]
pub enum After {
    /// The card form is gone: the Orbi reads the page and reports.
    Left,
    Declined,
    /// 3-D Secure or a CAPTCHA: the user goes on on the live screen.
    NeedsPerson,
    /// Still the same form: not decided yet.
    Stayed,
}

const DECLINES: &[&str] = &[
    "abgelehnt",
    "declined",
    "nicht autorisiert",
    "zahlung fehlgeschlagen",
    "payment failed",
    "card was refused",
];

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// Whether the page now says in a sentence of its own that the card was declined. A question or a
/// condition ("Was tun, wenn die Karte abgelehnt wurde?") says nothing about this payment.
fn newly_declined(before: &str, now: &str) -> bool {
    let (before, now) = (before.to_lowercase(), now.to_lowercase());
    now.split_inclusive(['.', '!', '?', '\n'])
        .map(str::trim)
        .any(|sentence| {
            DECLINES.iter().any(|word| sentence.contains(word))
                && !sentence.ends_with('?')
                && !["wenn ", "falls ", "if "]
                    .iter()
                    .any(|w| sentence.contains(w))
                && !before.contains(sentence)
        })
}

/// Reads the page after the click, compared with the card form before it. A decline counts
/// only when it is new, the page changed and the card form is still there: a word the form showed
/// already (a footer, an FAQ), a page that has not moved yet or a thank-you page that explains what
/// happens "sollte die Zahlung abgelehnt werden" must never settle the order as declined while the
/// shop may still charge the card. Without the form the Orbi reads the page and reports. The same
/// holds for words about 3-D Secure.
pub fn after(form: &Scan, scan: &Scan) -> After {
    let moved = without_fragment(&scan.url) != without_fragment(&form.url);
    if scan.three_ds
        || scan.captcha
        || (scan.bank_asks && (moved || !form.bank_asks))
        || (scan.bank_words && !form.bank_words)
    {
        return After::NeedsPerson;
    }
    let changed = moved || scan.text != form.text;
    if changed && scan.number() && newly_declined(&form.text, &scan.text) {
        return After::Declined;
    }
    if moved || !scan.number() {
        return After::Left;
    }
    After::Stayed
}

/// The order's address, for fields the shop left empty beside the card.
#[derive(Default, Clone)]
pub struct Address {
    pub zip: String,
    pub city: String,
    pub street: String,
}

/// The Orbi's browser, as path B needs it. Tests use a fake.
pub trait OwnBrowser {
    fn scan(&mut self) -> Result<Scan, String>;
    /// Shows the checkout (the browser stood somewhere else).
    fn open(&mut self, url: &str) -> Result<(), String>;
    /// Chooses "Kreditkarte" among the ways to pay.
    fn choose_card(&mut self);
    /// Types every field and checks that the page took it. Presses nothing. `Ok(false)`: a field did
    /// not take its value.
    fn fill(&mut self, scan: &Scan, card: &CardValues, address: &Address) -> Result<bool, String>;
    /// How the pay button can be pressed; `None`: it is off, or the page itself would refuse to
    /// send the form (an empty required field, a box that is not ticked).
    fn ready(&mut self, scan: &Scan) -> Result<Option<Press>, String>;
    /// Presses the pay button once. `Ok(false)`: surely not pressed; `Err`: unclear.
    fn click(&mut self, scan: &Scan, how: Press) -> Result<bool, String>;
    /// Empties the card fields.
    fn clear(&mut self, scan: &Scan) -> Result<(), String>;
    fn reload(&mut self) -> Result<(), String>;
    fn close(&mut self);
    /// About one second between two looks at the page.
    fn wait(&mut self);
}

/// Whether this server can take path B at all: a Docker computer with the Orbi's browser on.
pub fn possible(app: &App) -> bool {
    app.pc.can_pay_in_browser() && app.browser()
}

/// Whether the browser shows another page of the shop, for example the article the Orbi looked at
/// after the pay card came: another path, and nothing on it that a checkout has. In doubt `false`:
/// opening the checkout again throws away what stands in it.
fn not_the_checkout(scan: &Scan, checkout_url: &str) -> bool {
    let path = |url: &str| {
        reqwest::Url::parse(url)
            .ok()
            .map(|url| url.path().trim_end_matches('/').to_string())
    };
    let (Some(here), Some(checkout)) = (path(&scan.url), path(checkout_url)) else {
        return false;
    };
    let like_a_checkout = !scan.fields.is_empty()
        || scan.submit.is_some()
        || scan.total.is_some()
        || scan.unclear
        || scan.method
        || scan.foreign_frame
        || scan.captcha
        || scan.three_ds
        || scan.bank_asks;
    here != checkout && !like_a_checkout
}

/// The checkout with its card form, waited for: fields of a provider load late, some shops show
/// them only after "Kreditkarte" was chosen, and the Orbi may have closed its browser.
fn find_form(
    browser: &mut dyn OwnBrowser,
    order: &Order,
    card_has_cvc: bool,
) -> Result<(Scan, Before), String> {
    let (mut opened, mut chosen) = (false, false);
    let mut last = Err("Der Browser des Orbis antwortet nicht.".to_string());
    let (mut dearer, mut without_cvc, mut elsewhere) = (0, 0, 0);
    for round in 0..FORM_ROUNDS {
        if round > 0 {
            browser.wait();
        }
        let scan = match browser.scan() {
            Ok(scan) => scan,
            Err(_) if !opened => {
                opened = true;
                let _ = browser.open(&order.checkout_url);
                continue;
            }
            Err(_) => continue,
        };
        if origin_of(&scan.url).as_deref() != Some(order.shop_origin.as_str()) && !opened {
            opened = true;
            let _ = browser.open(&order.checkout_url);
            continue;
        }
        elsewhere = if not_the_checkout(&scan, &order.checkout_url) {
            elsewhere + 1
        } else {
            0
        };
        if elsewhere >= ELSEWHERE_ROUNDS && !opened {
            opened = true;
            let _ = browser.open(&order.checkout_url);
            continue;
        }
        if scan.method && !chosen && !scan.number() {
            chosen = true;
            browser.choose_card();
            continue;
        }
        let decision = before(
            &order.shop_origin,
            order.total_cents,
            &order.currency,
            &scan,
            card_has_cvc,
        );
        dearer = match decision {
            Before::PriceChanged(_) => dearer + 1,
            _ => 0,
        };
        // An amount may still be counting up while the page loads. The same holds for the code
        // field in a frame of its own, which often arrives after number and date.
        if decision == Before::Fill && !scan.has("cvc") {
            without_cvc += 1;
        }
        let sure = (decision == Before::Fill && (scan.has("cvc") || without_cvc >= LATE_ROUNDS))
            || dearer >= 3;
        last = Ok((scan, decision));
        if sure {
            break;
        }
    }
    last
}

/// The Orbis whose checkout the server fills right now (an entry per payment).
static FILLING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Marks an Orbi as one the server pays for, until this is dropped.
pub(crate) struct Filling(String);

impl Filling {
    pub(crate) fn start(bot_id: &str) -> Self {
        let mut all = FILLING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        all.push(bot_id.into());
        Self(bot_id.into())
    }
}

impl Drop for Filling {
    fn drop(&mut self) {
        let mut all = FILLING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = all.iter().position(|bot| *bot == self.0) {
            all.swap_remove(at);
        }
    }
}

/// Whether the server fills or watches a checkout in this Orbi's browser right now. Its pause then
/// has no takeover mark, and the order may still be `approved`.
pub(crate) fn filling(bot_id: &str) -> bool {
    FILLING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|bot| bot == bot_id)
}

/// One payment by path B. Runs on a blocking thread; `card` is dropped before the Orbi runs again.
pub fn run(app: &Arc<App>, order: &Order, card: CardValues, browser: &mut dyn OwnBrowser) {
    let bot = order.bot_id.clone();
    let _filling = Filling::start(&bot);
    // 1. The Orbi keeps its hands off the page while the server fills it.
    if !app.pause(&bot, true) {
        return super::pay_b::on_screen(app, order, "Der Orbi ließ sich nicht anhalten.");
    }
    // A stop (or "Abbrechen") that came before the pause: no card value is typed any more.
    if app
        .db
        .order(&order.id)
        .is_none_or(|o| o.status != "approved")
    {
        app.end_payment_pause(&bot);
        return;
    }
    // After a stop its computer stands still, and with it the browser.
    app.wake_after_stop(&bot);
    // Unpause before the screen: the live screen pauses again for the takeover, and nothing may
    // unpause after that (it would end the takeover).
    let to_screen = |why: &str| {
        app.end_payment_pause(&bot);
        super::pay_b::on_screen(app, order, why);
    };
    let to_new_price = |cents: i64| {
        app.end_payment_pause(&bot);
        pay_c::fall_back(
            app,
            order,
            Some(cents),
            &format!(
                "Die Kasse verlangt {} statt {}.",
                money(cents, &order.currency),
                money(order.total_cents, &order.currency)
            ),
        );
    };
    let card_has_cvc = !card.lacks_cvc();
    // 2-4. Origin, total, fields: all before any card value flows.
    let form = match find_form(browser, order, card_has_cvc) {
        Err(why) => return to_screen(&why),
        Ok((_, Before::PriceChanged(cents))) => return to_new_price(cents),
        Ok((_, Before::Screen(why))) => return to_screen(why),
        Ok((form, Before::Fill)) => form,
    };
    // 5. The values, still without any click. What cannot be filled is emptied again and goes to the
    // screen; the order has not started.
    let filled = browser.fill(&form, &card, &address_of(app, order));
    drop(card);
    let ready = match filled {
        Ok(true) => {
            // The address may have changed the shipping costs: the total is read once more.
            match browser.scan().map(|scan| {
                before(
                    &order.shop_origin,
                    order.total_cents,
                    &order.currency,
                    &scan,
                    true,
                )
            }) {
                Ok(Before::Fill) => match browser.ready(&form) {
                    Ok(Some(how)) => Ok(how),
                    _ => Err(Before::Screen(
                        "Auf der Kasse fehlt noch eine Angabe, zum Beispiel ein Häkchen.",
                    )),
                },
                Ok(other) => Err(other),
                Err(_) => Err(Before::Screen("Der Browser des Orbis antwortet nicht.")),
            }
        }
        _ => Err(Before::Screen(
            "Ein Kartenfeld der Kasse ließ sich nicht ausfüllen.",
        )),
    };
    let how = match ready {
        Ok(how) => how,
        Err(why) => {
            clean(browser, &form);
            return match why {
                Before::PriceChanged(cents) => to_new_price(cents),
                Before::Screen(why) => to_screen(why),
                Before::Fill => to_screen("Die Kasse hat sich geändert."),
            };
        }
    };
    // The one compare-and-set before the click.
    let go = app
        .db
        .order_move(
            &order.id,
            &Move {
                from: &["approved"],
                to: "paying",
                actor: "user",
                detail: CLICKS.into(),
                attempt_up: true,
                ..Default::default()
            },
        )
        .report("start a path B payment")
        == Some(true);
    if !go {
        clean(browser, &form);
        app.end_payment_pause(&bot);
        return;
    }
    super::order::refreshed(app, &order.id);
    // 6. One click. Never repeated.
    let clicked = browser.click(&form, how);
    let domain = domain_of(&order.shop_origin);
    if clicked == Ok(false) {
        clean(browser, &form);
        pay_c::settle(
            app,
            order,
            "failed",
            "the pay button was gone before the click",
            None,
        );
        super::pay_b::close_pay_card(app, order, "failed");
        app.end_payment_pause(&bot);
        return pay_c::tell(
            app,
            &bot,
            &format!(
                "Die Bestellung {} wurde nicht abgeschickt: der Knopf zum Bezahlen bei {domain} war weg. Sag dem Nutzer, dass nichts bestellt wurde.",
                order.id
            ),
        );
    }
    // 7. Wait until the page leaves the card form.
    let mut outcome = After::Stayed;
    let mut left = 0;
    for _ in 0..WAIT_ROUNDS {
        browser.wait();
        let Ok(scan) = browser.scan() else { continue };
        outcome = after(&form, &scan);
        left = if outcome == After::Left { left + 1 } else { 0 };
        if matches!(outcome, After::Declined | After::NeedsPerson) || left >= LEFT_ROUNDS {
            break;
        }
    }
    match outcome {
        After::Left => {
            // The address changed, but the filled form may still stand there ("Bitte prüfe deine
            // Angaben"): the Orbi reads this page next.
            clean_if_filled(browser);
            // The submit was the user's approval and the server saw the form go: the Orbi's
            // report counts like after "Fertig" on the live screen.
            app.db
                .order_confirm(&order.id)
                .report("confirm a path B order");
            app.end_payment_pause(&bot);
            pay_c::tell(
                app,
                &bot,
                &format!(
                    "Der Server hat die Karte bei {domain} eingetragen und einmal auf Bezahlen geklickt; die Seite hat das Kartenformular verlassen. Lies die Seite im Browser und melde das Ergebnis: `botctl order status {} paid --number <Bestellnummer> --total <Cent>` (oder declined / failed). Bestell nichts noch einmal.",
                    order.id
                ),
            );
        }
        After::NeedsPerson => {
            // The Orbi stays paused (now for the takeover): the user confirms on the live screen
            // and taps "Fertig"; its [event] then lets the Orbi read the page.
            pay_c::line(
                app,
                &bot,
                "alert",
                "Bitte bei der Bank bestätigen",
                "Die Karte ist eingetragen. Deine Bank will die Zahlung bestätigen lassen: mach das auf dem Live-Bildschirm und tippe danach auf Erledigt.",
            );
            super::pay_a::show_handoff(app, order, false);
        }
        After::Declined => {
            // 8. The fields are empty again before the Orbi runs.
            clean(browser, &form);
            pay_c::settle(app, order, "declined", "declined by the shop", None);
            super::pay_b::close_pay_card(app, order, "declined");
            app.end_payment_pause(&bot);
            pay_c::line(
                app,
                &bot,
                "alert",
                "Nicht bezahlt",
                &format!(
                    "{domain} hat die Karte abgelehnt. Nimm eine andere Karte in der neuen Bezahlkarte."
                ),
            );
            pay_c::successor_card(app, order, None);
        }
        After::Stayed => {
            clean(browser, &form);
            pay_c::settle(app, order, "unknown", "page stayed on the card form", None);
            super::pay_b::close_pay_card(app, order, "unknown");
            app.end_payment_pause(&bot);
            pay_c::line(
                app,
                &bot,
                "alert",
                "Unklar, ob bezahlt",
                "Die Kasse blieb nach dem Klick stehen. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.",
            );
            pay_c::tell(
                app,
                &bot,
                &format!(
                    "Bei der Bestellung {} blieb die Kasse nach dem Klick stehen; unklar, ob bezahlt. Sie wird nicht wiederholt. Sag dem Nutzer, er soll Bank oder Bestellmail prüfen.",
                    order.id
                ),
            );
        }
    }
}

/// Empties the card fields; reloads when a value is still there; closes the browser when
/// even that does not help. Runs before the Orbi may look at the page again.
fn clean(browser: &mut dyn OwnBrowser, form: &Scan) {
    let empty = |b: &mut dyn OwnBrowser| b.scan().is_ok_and(|scan| !scan.number_filled);
    if browser.clear(form).is_ok() && empty(browser) {
        return;
    }
    if browser.reload().is_ok() && empty(browser) {
        return;
    }
    browser.close();
}

/// Empties the card fields when one of them still holds a value. Touches nothing else.
fn clean_if_filled(browser: &mut dyn OwnBrowser) {
    if let Ok(scan) = browser.scan()
        && scan.number_filled
    {
        clean(browser, &scan);
    }
}

/// Empties the card fields of a payment that still runs, without leaving its page: the user may be
/// about to go on there. `false`: a value may still stand in the form.
pub fn clear_for_the_orbi(browser: &mut dyn OwnBrowser) -> bool {
    match browser.scan() {
        Ok(scan) if scan.number_filled => {
            browser.clear(&scan).is_ok() && browser.scan().is_ok_and(|scan| !scan.number_filled)
        }
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Empties card fields the user filled on the live screen, before the Orbi reads the page again
/// (a card that was declined there would still stand in the form). Touches nothing else.
pub fn clean_after_handoff(app: &Arc<App>, order: &Order) {
    clean_if_filled(&mut AgentBrowser::new(app, order));
}

/// The order's address from the vault, as far as it is there.
fn address_of(app: &App, order: &Order) -> Address {
    let Some(values) = order
        .address_entry
        .as_deref()
        .and_then(|id| app.db.vault_entry(id))
        .and_then(|entry| app.vault.values(&entry).ok())
    else {
        return Address::default();
    };
    let text = |key: &str| values[key].as_str().unwrap_or_default().trim().to_string();
    Address {
        zip: text("zip"),
        city: text("city"),
        street: text("street"),
    }
}

// ---------------------------------------------------------------- the real browser

/// What goes into one field, and how the page tells that it took it. `None`: nothing to type.
/// Pure, so every shape of an expiry has a test.
fn value_for(field: &Field, card: &CardValues, address: &Address) -> Option<(String, Want)> {
    let (number, expiry, cvc, holder) = card.parts();
    let (month, year) = expiry.split_once(['/', '-', '.']).unwrap_or((expiry, ""));
    let month = format!("{:0>2}", month.trim());
    let year = year.trim();
    let short = &year[year.len().saturating_sub(2)..];
    let long = format!("20{short}");
    let digits = |text: String| {
        let count = text.chars().filter(char::is_ascii_digit).count();
        Some((text, Want::Digits(vec![count])))
    };
    let free = |text: &str| {
        (field.empty && !text.is_empty()).then(|| (text.to_string(), Want::text(text)))
    };
    match field.key.as_str() {
        "number" => digits(number.to_string()),
        // Four boxes of four digits.
        "number0" | "number1" | "number2" | "number3" => {
            let i = usize::from(field.key.as_bytes()[6] - b'0') * 4;
            digits(number.get(i..i + 4).unwrap_or_default().to_string())
        }
        "month" => Some((month, Want::Digits(vec![1, 2]))),
        "year" if field.format.as_deref() == Some("YYYY") => digits(long),
        // A field may write the year out ("30" becomes "2030"); the other way round would be a
        // cut-off value and counts as not taken.
        "year" => Some((short.to_string(), Want::Digits(vec![2, 4]))),
        "expiry" => Some(match field.format.as_deref() {
            Some("MMYY") => (format!("{month}{short}"), Want::Digits(vec![4, 6])),
            Some("MMYYYY") => (format!("{month}{long}"), Want::Digits(vec![6])),
            Some("MM/YYYY") => (format!("{month}/{long}"), Want::Digits(vec![6])),
            Some("month") => (format!("{long}-{month}"), Want::Digits(vec![6])),
            _ => (format!("{month}/{short}"), Want::Digits(vec![4, 6])),
        }),
        "cvc" => digits(cvc.to_string()),
        "holder" => Some((holder.to_string(), Want::text(holder))),
        "zip" => free(&address.zip),
        "city" => free(&address.city),
        "street" => free(&address.street),
        _ => None,
    }
}

/// The card fields a clean-up empties. The address stays.
const CARD_KEYS: &[&str] = &[
    "number", "number0", "number1", "number2", "number3", "expiry", "month", "year", "cvc",
    "holder",
];

/// `agent-browser` in the Orbi's container, with the Orbi's profile and session.
pub struct AgentBrowser {
    app: Arc<App>,
    bot: String,
    shop_origin: String,
}

impl AgentBrowser {
    pub fn new(app: &Arc<App>, order: &Order) -> Self {
        Self {
            app: app.clone(),
            bot: order.bot_id.clone(),
            shop_origin: order.shop_origin.clone(),
        }
    }

    fn driver(&self) -> OrbiBrowser<'_> {
        OrbiBrowser::new(&self.app, &self.bot)
    }

    /// Runs the steps; whether all of them worked.
    fn steps(&self, steps: &[Value]) -> Result<bool, String> {
        let answers = self.driver().batch(steps)?;
        Ok(answers.len() == steps.len() && answers.iter().all(browser_form::step_ok))
    }
}

impl OwnBrowser for AgentBrowser {
    fn scan(&mut self) -> Result<Scan, String> {
        let seen =
            browser_form::look::<CardLook>(&self.driver(), "orbitForms.pay()", |l| &l.frames)?;
        Ok(Scan::merge(&self.shop_origin, seen))
    }

    fn open(&mut self, url: &str) -> Result<(), String> {
        browser_form::open(&self.driver(), url)
    }

    fn choose_card(&mut self) {
        let mut steps = browser_form::enter(&[]);
        steps.push(browser_form::call(&format!(
            "orbitForms.hit(\"method\", {})",
            json!(self.shop_origin)
        )));
        let _ = self.steps(&steps);
    }

    fn fill(&mut self, scan: &Scan, card: &CardValues, address: &Address) -> Result<bool, String> {
        let driver = self.driver();
        for field in &scan.fields {
            let Some((value, want)) = value_for(field, card, address) else {
                continue;
            };
            let spot = Spot {
                mark: &field.key,
                path: &field.path,
                origin: &field.origin,
            };
            let took = if field.select {
                browser_form::choose(&driver, spot, &value)?
            } else if field.format.as_deref() == Some("month") {
                browser_form::put(&driver, spot, &value, &want)?
            } else {
                browser_form::write(&driver, spot, &value, &want)?
            };
            if !took {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn ready(&mut self, scan: &Scan) -> Result<Option<Press>, String> {
        let Some((path, origin)) = &scan.submit else {
            return Ok(None);
        };
        let driver = self.driver();
        let mut steps = browser_form::enter(path);
        steps.push(browser_form::call("orbitForms.blocked()"));
        let answers = driver.batch(&steps)?;
        if answers
            .last()
            .and_then(browser_form::eval_json::<bool>)
            .unwrap_or(true)
        {
            return Ok(None);
        }
        // The button may wake up a moment after the last field.
        for _ in 0..6 {
            let spot = Spot {
                mark: "submit",
                path,
                origin,
            };
            if let Some(how) = browser_form::ready(&driver, spot)? {
                return Ok(Some(how));
            }
            driver.sleep(Duration::from_millis(500));
        }
        Ok(None)
    }

    fn click(&mut self, scan: &Scan, how: Press) -> Result<bool, String> {
        let Some((path, origin)) = &scan.submit else {
            return Ok(false);
        };
        let spot = Spot {
            mark: "submit",
            path,
            origin,
        };
        browser_form::press(&self.driver(), spot, how)
    }

    fn clear(&mut self, scan: &Scan) -> Result<(), String> {
        let mut paths: Vec<&[usize]> = vec![];
        for field in &scan.fields {
            if !paths.contains(&field.path.as_slice()) {
                paths.push(&field.path);
            }
        }
        for path in paths {
            let mut steps = browser_form::enter(path);
            steps.push(browser_form::call(&format!(
                "orbitForms.clear({})",
                json!(CARD_KEYS)
            )));
            if !self.steps(&steps)? {
                return Err("a field could not be cleared".into());
            }
        }
        Ok(())
    }

    fn reload(&mut self) -> Result<(), String> {
        if self.steps(&[json!(["frame", "main"]), json!(["reload"])])? {
            Ok(())
        } else {
            Err("reload failed".into())
        }
    }

    fn close(&mut self) {
        let _ = self.steps(&[json!(["close"])]);
    }

    fn wait(&mut self) {
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "https://shop.example";

    fn field(key: &str) -> Field {
        Field {
            key: key.into(),
            empty: true,
            origin: SHOP.into(),
            ..Default::default()
        }
    }

    fn checkout() -> Scan {
        Scan {
            url: format!("{SHOP}/checkout"),
            fields: ["number", "expiry", "cvc", "holder"].map(field).into(),
            submit: Some((vec![], SHOP.into())),
            total: Some("12,90".into()),
            ..Default::default()
        }
    }

    fn card() -> CardValues {
        CardValues::new("4242 4242 4242 4242", "12/30", "123", "Test User")
    }

    #[test]
    fn a_page_of_another_origin_gets_no_card() {
        let mut scan = checkout();
        scan.url = "https://evil.example/checkout".into();
        assert!(matches!(
            before(SHOP, 1290, "EUR", &scan, true),
            Before::Screen(_)
        ));
        scan.url = "about:blank".into();
        assert!(matches!(
            before(SHOP, 1290, "EUR", &scan, true),
            Before::Screen(_)
        ));
        scan.url = "http://shop.example/checkout".into();
        assert!(
            matches!(before(SHOP, 1290, "EUR", &scan, true), Before::Screen(_)),
            "http is another origin"
        );
    }

    #[test]
    fn another_total_is_a_new_pay_card_and_an_unreadable_one_the_screen() {
        let mut scan = checkout();
        scan.total = Some("14,90 €".into());
        assert_eq!(
            before(SHOP, 1290, "EUR", &scan, true),
            Before::PriceChanged(1490)
        );
        scan.total = None;
        assert!(matches!(
            before(SHOP, 1290, "EUR", &scan, true),
            Before::Screen(_)
        ));
        assert_eq!(before(SHOP, 1290, "EUR", &checkout(), true), Before::Fill);
    }

    #[test]
    fn unknown_fields_frames_captcha_and_3ds_fall_back_to_the_screen() {
        let screen = |change: fn(&mut Scan)| {
            let mut scan = checkout();
            change(&mut scan);
            matches!(before(SHOP, 1290, "EUR", &scan, true), Before::Screen(_))
        };
        assert!(screen(|s| s.fields.retain(|f| f.key != "number")));
        assert!(screen(|s| s.submit = None));
        assert!(screen(|s| s.fields.retain(|f| f.key != "expiry")));
        assert!(screen(|s| s.unclear = true));
        assert!(screen(|s| {
            s.fields.clear();
            s.foreign_frame = true;
        }));
        // A shop that only mentions 3-D Secure beside its card form is no challenge of the bank.
        assert!(!screen(|s| s.bank_words = true));
        assert!(screen(|s| s.captcha = true));
        assert!(screen(|s| s.three_ds = true));
        // A card without a CVC (saved before 2026-12-11): a shop that asks for one goes to the screen.
        assert!(matches!(
            before(SHOP, 1290, "EUR", &checkout(), false),
            Before::Screen(_)
        ));
        // Month and year in two fields are fine, and so is a number in four.
        let mut split = checkout();
        split.fields = ["number0", "number1", "number2", "number3", "month", "year"]
            .map(field)
            .into();
        assert_eq!(before(SHOP, 1290, "EUR", &split, false), Before::Fill);
    }

    #[test]
    fn the_page_after_the_click() {
        let form = checkout();
        assert_eq!(after(&form, &form), After::Stayed);
        let mut left = checkout();
        left.url = format!("{SHOP}/confirm/A-1");
        assert_eq!(after(&form, &left), After::Left);
        let mut gone = checkout();
        gone.fields.clear();
        assert_eq!(after(&form, &gone), After::Left);
        let mut declined = checkout();
        declined.text = "Zahlung abgelehnt".into();
        assert_eq!(after(&form, &declined), After::Declined);
        let mut bank = left.clone();
        bank.three_ds = true;
        assert_eq!(after(&form, &bank), After::NeedsPerson);
        // A decline word the form showed already, on a page that has not moved, is no decline.
        let mut footer = checkout();
        footer.text = "Kasse. Häufige Fragen: Was tun, wenn die Karte abgelehnt wurde?".into();
        assert_eq!(after(&footer, &footer.clone()), After::Stayed);
        let mut still = footer.clone();
        still.url = format!("{SHOP}/confirm/A-2");
        assert_eq!(
            after(&footer, &still),
            After::Left,
            "the old word on a new page is no decline"
        );
        // A thank-you page that explains what happens after a decline is none: the shop may have
        // taken the money, and a new pay card would charge it twice.
        for text in [
            "Danke für deine Bestellung. Sollte deine Zahlung abgelehnt werden, melden wir uns.",
            "Danke! Wird die Zahlung abgelehnt, bekommst du eine Mail.",
            "Thank you. Should your card be declined, we will write to you.",
        ] {
            let mut thanks = left.clone();
            thanks.fields.clear();
            thanks.text = text.into();
            assert_eq!(after(&form, &thanks), After::Left, "{text}");
        }
        // The same question stays, and beside it the shop now says no.
        let mut no = footer.clone();
        no.text = format!("{} Deine Karte wurde abgelehnt.", footer.text);
        assert_eq!(after(&footer, &no), After::Declined);
    }

    #[test]
    fn the_same_number_in_another_currency_gets_no_card() {
        let with = |sign: &str, currency: &str| {
            let mut scan = checkout();
            scan.currency = Some(sign.into());
            before(SHOP, 1290, currency, &scan, true)
        };
        for (sign, currency) in [
            ("CHF", "EUR"),
            ("$", "EUR"),
            ("£", "EUR"),
            ("€", "CHF"),
            ("EUR", "USD"),
        ] {
            assert!(
                matches!(with(sign, currency), Before::Screen(why) if why.contains("Währung")),
                "{sign} for {currency}"
            );
        }
        // Many countries write their own dollar as "$", and an unknown sign says nothing.
        for (sign, currency) in [
            ("€", "EUR"),
            ("eur", "EUR"),
            ("$", "CAD"),
            ("$", "USD"),
            ("kr", "SEK"),
        ] {
            assert_eq!(with(sign, currency), Before::Fill, "{sign} for {currency}");
        }
    }

    #[test]
    fn a_word_about_3ds_counts_only_when_it_is_new() {
        let mut form = checkout();
        form.bank_words = true;
        let mut thanks = form.clone();
        thanks.url = format!("{SHOP}/confirm/A-1");
        assert_eq!(after(&form, &thanks), After::Left);
        assert_eq!(after(&checkout(), &thanks), After::NeedsPerson);
        // The bank's own page asks for a tap in its app.
        thanks.bank_asks = true;
        assert_eq!(after(&form, &thanks), After::NeedsPerson);
    }

    #[test]
    fn every_shape_of_a_field_gets_its_value() {
        let address = Address {
            zip: "80331".into(),
            city: "München".into(),
            street: "Weg 1".into(),
        };
        let value = |key: &str, format: Option<&str>| {
            let field = Field {
                format: format.map(Into::into),
                ..field(key)
            };
            value_for(&field, &card(), &address).unwrap().0
        };
        assert_eq!(value("number", None), "4242424242424242");
        assert_eq!(value("number3", None), "4242");
        // A field may write the expiry or the year out (4 or 6 digits, 2 or 4); never cut off.
        let taken = |key: &str, format: Option<&str>| {
            let field: Field = serde_json::from_value(json!({
                "key": key, "path": [], "origin": "https://shop.example", "format": format
            }))
            .unwrap();
            match value_for(&field, &card(), &address).unwrap().1 {
                Want::Digits(counts) => counts,
                _ => Vec::new(),
            }
        };
        assert_eq!(taken("expiry", None), [4, 6]);
        assert_eq!(taken("expiry", Some("MM/YYYY")), [6]);
        assert_eq!(taken("year", None), [2, 4]);
        assert_eq!(taken("year", Some("YYYY")), [4]);
        assert_eq!(value("expiry", None), "12/30");
        assert_eq!(value("expiry", Some("MMYY")), "1230");
        assert_eq!(value("expiry", Some("MMYYYY")), "122030");
        assert_eq!(value("expiry", Some("MM/YYYY")), "12/2030");
        assert_eq!(value("expiry", Some("month")), "2030-12");
        assert_eq!(value("month", None), "12");
        assert_eq!(value("year", None), "30");
        assert_eq!(value("year", Some("YYYY")), "2030");
        assert_eq!(value("zip", None), "80331");
        // What the shop filled itself stays.
        let mut full = field("zip");
        full.empty = false;
        assert!(value_for(&full, &card(), &address).is_none());
        // A card saved with a short month and a long year.
        let card = CardValues::new("4242424242424242", "3/2031", "123", "Test User");
        let text = value_for(&field("expiry"), &card, &address).unwrap().0;
        assert_eq!(text, "03/31");
        assert!(!format!("{card:?}").contains("4242"));
    }

    #[test]
    fn only_known_frames_get_a_card() {
        for good in [
            SHOP,
            "https://pay.shop.example",
            "https://js.stripe.com",
            "https://checkoutshopper-live.adyen.com",
            "https://js.mollie.com",
        ] {
            assert!(frame_trusted(SHOP, good), "{good}");
        }
        for bad in [
            "http://js.stripe.com",
            "https://stripe.com.evil.example",
            "https://evilstripe.com",
            "https://boese.example",
            "http://localhost:4000",
            "null",
            "",
        ] {
            assert!(!frame_trusted(SHOP, bad), "{bad}");
        }
    }

    #[test]
    fn the_fields_of_the_providers_frames_count_and_foreign_ones_do_not() {
        let look = |url: &str, keys: &[&str], submit: bool| CardLook {
            url: url.into(),
            fields: keys.iter().map(|k| field(k)).collect(),
            submit,
            total: submit.then(|| "12,90".into()),
            ..Default::default()
        };
        let seen = |frame: &str| {
            vec![
                Seen {
                    path: vec![],
                    look: look(&format!("{SHOP}/checkout"), &["holder"], true),
                },
                Seen {
                    path: vec![0],
                    look: look(&format!("{frame}/n"), &["number"], false),
                },
                Seen {
                    path: vec![1],
                    look: look(&format!("{frame}/e"), &["expiry", "cvc"], false),
                },
                // A provider's frame inside a stranger's frame is out of sight for the user too.
                Seen {
                    path: vec![1, 0],
                    look: look("https://js.stripe.com/x", &["street"], false),
                },
            ]
        };
        let scan = Scan::merge(SHOP, seen("https://js.stripe.com"));
        assert_eq!(before(SHOP, 1290, "EUR", &scan, true), Before::Fill);
        let number = scan.fields.iter().find(|f| f.key == "number").unwrap();
        assert_eq!(
            (number.path.as_slice(), number.origin.as_str()),
            (&[0][..], "https://js.stripe.com")
        );
        let scan = Scan::merge(SHOP, seen("https://boese.example"));
        assert!(scan.foreign_frame && scan.fields.len() == 1);
        assert!(matches!(
            before(SHOP, 1290, "EUR", &scan, true),
            Before::Screen(_)
        ));
    }

    /// A fake browser: a script of scans and a log of what was done.
    struct Fake {
        app: Arc<App>,
        bot: String,
        scans: Vec<Scan>,
        clicks: usize,
        log: Vec<String>,
        /// Whether the fields take their values, and whether the button is on.
        takes: bool,
        on: bool,
        /// The fields keep their values when they are emptied.
        sticks: bool,
        /// The user presses "Stopp" during this step.
        stop_at: &'static str,
        /// The user presses "Pausieren" during this step.
        pause_at: &'static str,
    }

    impl Fake {
        fn step(&mut self, name: &str) {
            self.log.push(name.into());
            if self.stop_at == name {
                self.app.stop(&self.bot);
            }
            if self.pause_at == name {
                tokio::runtime::Handle::current().block_on(press_pause(&self.app, &self.bot, true));
            }
        }
    }

    impl OwnBrowser for Fake {
        fn scan(&mut self) -> Result<Scan, String> {
            let scan = if self.scans.len() > 1 {
                self.scans.remove(0)
            } else {
                self.scans[0].clone()
            };
            Ok(scan)
        }
        fn open(&mut self, url: &str) -> Result<(), String> {
            self.log.push(format!("open {url}"));
            Ok(())
        }
        fn choose_card(&mut self) {
            self.log.push("card".into());
        }
        fn fill(&mut self, _: &Scan, _: &CardValues, _: &Address) -> Result<bool, String> {
            // Nothing is on its way before every field is filled.
            assert_ne!(
                self.app
                    .db
                    .orders_of(&self.bot, 1)
                    .first()
                    .map(|o| o.status.as_str()),
                Some("paying")
            );
            self.step("fill");
            Ok(self.takes)
        }
        fn ready(&mut self, _: &Scan) -> Result<Option<Press>, String> {
            Ok(self.on.then_some(Press::Key))
        }
        fn click(&mut self, _: &Scan, _: Press) -> Result<bool, String> {
            self.clicks += 1;
            self.step("click");
            Ok(true)
        }
        fn clear(&mut self, _: &Scan) -> Result<(), String> {
            let paused = self.app.is_paused(&self.bot);
            self.log.push(format!("clear paused={paused}"));
            for scan in &mut self.scans {
                scan.number_filled = self.sticks;
            }
            Ok(())
        }
        fn reload(&mut self) -> Result<(), String> {
            self.log.push("reload".into());
            Ok(())
        }
        fn close(&mut self) {
            self.log.push("close".into());
        }
        fn wait(&mut self) {}
    }

    async fn approved_order(app: &Arc<App>, bot: &str) -> Order {
        app.vault
            .save(
                &app.db,
                None,
                "Zuhause",
                "address",
                &json!({"name": "Anna", "street": "Weg 1", "zip": "80331", "city": "München"}),
            )
            .unwrap();
        let body = json!({
            "checkoutUrl": format!("{SHOP}/checkout"),
            "items": [{"name": "Kaffeebohnen", "qty": 1}],
            "totalCents": 1290, "idemKey": "own-1"
        });
        let reply = super::super::order::create(app, bot, &body).await.unwrap();
        let id = reply["orderId"].as_str().unwrap();
        let moved = app.db.order_move(
            id,
            &Move {
                from: &["awaiting_approval"],
                to: "approved",
                actor: "user",
                detail: "test".into(),
                ..Default::default()
            },
        );
        assert!(moved.unwrap());
        app.db.order(id).unwrap()
    }

    /// Runs path B like `pay_b` does: on a blocking thread of the runtime.
    async fn drive(app: &Arc<App>, order: &Order, mut browser: Fake) -> Fake {
        let (app, order) = (app.clone(), order.clone());
        tokio::task::spawn_blocking(move || {
            run(&app, &order, card(), &mut browser);
            browser
        })
        .await
        .unwrap()
    }

    fn fake(app: &Arc<App>, bot: &str, scans: Vec<Scan>) -> Fake {
        Fake {
            app: app.clone(),
            bot: bot.into(),
            scans,
            clicks: 0,
            log: vec![],
            takes: true,
            on: true,
            sticks: false,
            stop_at: "",
            pause_at: "",
        }
    }

    fn chat(app: &App, bot: &str) -> String {
        serde_json::to_string(&app.db.messages_page(bot, None, 80, None)).unwrap()
    }

    /// "Stopp" while the server fills the checkout: nothing is clicked, and the Orbi stays out until
    /// the fields are empty.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_before_the_click_ends_the_payment() {
        for takes in [true, false] {
            let app = crate::runner::test_app();
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
            let order = approved_order(&app, &bot).await;
            let mut browser = fake(&app, &bot, vec![checkout(), checkout()]);
            browser.stop_at = "fill";
            browser.takes = takes;
            let browser = drive(&app, &order, browser).await;
            assert_eq!(browser.clicks, 0);
            assert_eq!(browser.log, ["fill", "clear paused=true"]);
            assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
            assert!(!app.is_paused(&bot), "the end of the payment frees it");
            let all = chat(&app, &bot);
            assert!(all.contains("nichts bezahlt"), "{all}");
            assert!(!all.contains("selbst bezahlen"), "{all}");
        }
    }

    /// After the click a stop cannot take the payment back: the user hears that, and the pause holds.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_after_the_click_keeps_the_orbi_out() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut stays = checkout();
        stays.number_filled = true;
        let mut browser = fake(&app, &bot, vec![checkout(), checkout(), stays]);
        browser.stop_at = "click";
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.log, ["fill", "click", "clear paused=true"]);
        assert_eq!(app.db.order(&order.id).unwrap().status, "unknown");
        assert!(!app.is_paused(&bot));
        let all = chat(&app, &bot);
        assert!(all.contains("schon auf Bezahlen geklickt"), "{all}");
    }

    /// The pause button of the app.
    async fn press_pause(app: &Arc<App>, bot: &str, paused: bool) {
        let body = axum::Json(json!({ "paused": paused }));
        let (app, bot) = (
            axum::extract::State(app.clone()),
            axum::extract::Path(bot.to_string()),
        );
        let _ = crate::pause_bot(app, bot, body).await.unwrap();
    }

    /// The end of a payment lifts its own pause, never the one the user set, before it or meanwhile.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_users_own_pause_outlives_a_payment() {
        for (before, stays) in [(true, false), (true, true), (false, true)] {
            let app = crate::runner::test_app();
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
            let order = approved_order(&app, &bot).await;
            if before {
                press_pause(&app, &bot, true).await;
            }
            let mut last = checkout();
            if stays {
                last.number_filled = true;
            } else {
                last.url = format!("{SHOP}/confirm/A-1");
                last.fields.clear();
            }
            let mut browser = fake(&app, &bot, vec![checkout(), checkout(), last]);
            if !before {
                browser.pause_at = "click";
            }
            let browser = drive(&app, &order, browser).await;
            assert_eq!(browser.clicks, 1);
            assert!(app.is_paused(&bot), "before {before}, stays {stays}");
            press_pause(&app, &bot, false).await;
            assert!(!app.is_paused(&bot));
        }
    }

    /// Pressed while the user pays on the live screen: "Erledigt" ends the takeover, not the pause.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_users_own_pause_outlives_a_payment_on_the_screen() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        press_pause(&app, &bot, true).await;
        app.pause_for_takeover(&bot, true);
        let paying = Move {
            from: &["approved"],
            to: "paying",
            actor: "server",
            detail: "test".into(),
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &paying).unwrap());
        super::super::pay_a::handoff_answered(&app, &bot, &order.id, true);
        let view = app.bot_view(&app.db.bot(&bot).unwrap());
        assert_eq!(
            (&view["paused"], &view["takeover"]),
            (&json!(true), &json!(false))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_good_page_is_filled_once_and_the_orbi_reports() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut done = checkout();
        done.url = format!("{SHOP}/confirm/A-1");
        done.fields.clear();
        let browser = fake(&app, &bot, vec![checkout(), checkout(), done]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.clicks, 1);
        assert_eq!(browser.log, ["fill", "click"], "the page is left alone");
        let now = app.db.order(&order.id).unwrap();
        assert_eq!(now.status, "paying");
        assert!(now.confirmed_by_user, "the Orbi's report counts");
        assert!(!app.is_paused(&bot), "the Orbi runs again");
        let all = serde_json::to_string(&app.db.messages_page(&bot, None, 80, None)).unwrap();
        assert!(
            !all.contains("4242424242424242") && !all.contains("Test User"),
            "{all}"
        );
    }

    /// The code field sits in a frame that loads late: the form is read again until it is there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_late_code_field_is_waited_for() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut early = checkout();
        early.fields.retain(|field| field.key != "cvc");
        let mut done = checkout();
        done.url = format!("{SHOP}/confirm/A-1");
        done.fields.clear();
        let scans = vec![early.clone(), early, checkout(), checkout(), done];
        let browser = drive(&app, &order, fake(&app, &bot, scans)).await;
        assert_eq!(browser.clicks, 1);
        assert!(browser.scans.len() == 1, "every scan was read");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_wrong_origin_or_total_never_clicks() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut foreign = checkout();
        foreign.url = "https://evil.example/checkout".into();
        let browser = fake(&app, &bot, vec![foreign]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.clicks, 0);
        assert_eq!(browser.log, [format!("open {SHOP}/checkout")], "tried once");
        // The live screen took over (path A).
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        assert!(
            serde_json::to_string(&app.db.messages_page(&bot, None, 80, None))
                .unwrap()
                .contains("handoff")
        );

        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut dearer = checkout();
        dearer.total = Some("14,90".into());
        let browser = fake(&app, &bot, vec![dearer]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.clicks, 0);
        assert_eq!(app.db.order(&order.id).unwrap().status, "price_changed");
        assert!(!app.is_paused(&bot));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_form_that_comes_late_or_after_a_choice_is_filled() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut choice = checkout();
        choice.fields.clear();
        choice.method = true;
        let mut loading = choice.clone();
        loading.method = false;
        let mut done = checkout();
        done.url = format!("{SHOP}/confirm/A-1");
        done.fields.clear();
        let scans = vec![
            choice,
            loading.clone(),
            loading,
            checkout(),
            checkout(),
            done,
        ];
        let browser = drive(&app, &order, fake(&app, &bot, scans)).await;
        assert_eq!(browser.log, ["card", "fill", "click"]);
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
    }

    /// The Orbi looked at another article of the shop after the pay card came: the checkout is opened
    /// once, and the payment goes on there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_browser_on_another_page_of_the_shop_goes_back_to_the_checkout() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let article = Scan {
            url: format!("{SHOP}/produkt/1"),
            ..Default::default()
        };
        let mut done = checkout();
        done.url = format!("{SHOP}/confirm/A-1");
        done.fields.clear();
        let mut scans = vec![article; 4];
        scans.extend([checkout(), checkout(), done.clone()]);
        let browser = drive(&app, &order, fake(&app, &bot, scans)).await;
        let opened = format!("open {SHOP}/checkout");
        assert_eq!(browser.log, [opened.as_str(), "fill", "click"]);
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");

        // The checkout itself, with fields that load late, keeps what stands in it.
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let loading = Scan {
            url: format!("{SHOP}/checkout/?step=2"),
            ..Default::default()
        };
        let mut scans = vec![loading; 6];
        scans.extend([checkout(), checkout(), done]);
        let browser = drive(&app, &order, fake(&app, &bot, scans)).await;
        assert_eq!(browser.log, ["fill", "click"]);
    }

    #[test]
    fn a_page_with_a_sign_of_a_checkout_is_never_left() {
        let url = format!("{SHOP}/checkout");
        let on = |change: fn(&mut Scan)| {
            let mut scan = Scan {
                url: format!("{SHOP}/checkout/payment"),
                ..Default::default()
            };
            change(&mut scan);
            not_the_checkout(&scan, &url)
        };
        assert!(on(|_| {}));
        assert!(!on(|s| s.url = format!("{SHOP}/checkout/#pay")));
        assert!(!on(|s| s.url = "about".into()));
        assert!(!on(|s| s.fields = vec![field("zip")]));
        assert!(!on(|s| s.submit = Some((vec![], SHOP.into()))));
        assert!(!on(|s| s.total = Some("12,90".into())));
        assert!(!on(|s| s.unclear = true));
        assert!(!on(|s| s.method = true));
        assert!(!on(|s| s.foreign_frame = true));
        assert!(!on(|s| s.captcha = true));
        assert!(!on(|s| s.three_ds = true));
        assert!(!on(|s| s.bank_asks = true));
    }

    /// "Gerade nicht" after the server's click: the thank-you page only names the bank's check, so
    /// the money may be gone. Nobody books "nicht bestellt", and the user can say that it was paid.
    #[tokio::test(flavor = "multi_thread")]
    async fn not_now_after_the_servers_click_is_unclear_and_can_be_settled() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut thanks = checkout();
        thanks.url = format!("{SHOP}/confirm/A-1");
        thanks.fields.clear();
        thanks.bank_words = true;
        let scans = vec![checkout(), checkout(), thanks];
        let browser = drive(&app, &order, fake(&app, &bot, scans)).await;
        assert_eq!(browser.clicks, 1);
        // Another price now would be a second pay card for money that may be gone.
        let dearer = json!({"status": "price_changed", "totalCents": 1390});
        let refused = super::super::pay_a::claim(&app, &bot, &order.id, &dearer).await;
        assert_eq!(refused.unwrap_err().code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "paying");
        super::super::pay_a::handoff_answered(&app, &bot, &order.id, false);
        assert_eq!(app.db.order(&order.id).unwrap().status, "unknown");
        let card = app.db.order_cards(&order, "payCard").remove(0);
        assert_eq!(card.card.unwrap()["status"], "unknown");
        assert!(chat(&app, &bot).contains("schon auf Bezahlen geklickt"));
        let paid = super::super::pay_a::confirm_paid(&app, &order.id);
        assert_eq!(paid.unwrap().status, "paid");

        // Without a click of the server (path A) only the user could have paid: nothing is bought.
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut foreign = checkout();
        foreign.url = "https://evil.example/checkout".into();
        let browser = drive(&app, &order, fake(&app, &bot, vec![foreign])).await;
        assert_eq!(browser.clicks, 0);
        super::super::pay_a::handoff_answered(&app, &bot, &order.id, false);
        assert_eq!(app.db.order(&order.id).unwrap().status, "cancelled");
    }

    /// The shop refuses in place: another address, the same form, still filled. The Orbi reads this
    /// page next, so the fields are emptied while it is still paused.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_filled_form_at_a_new_address_is_emptied_before_the_orbi_runs() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut again = checkout();
        again.url = format!("{SHOP}/checkout?error=1");
        again.number_filled = true;
        let browser = fake(&app, &bot, vec![checkout(), checkout(), again]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.log, ["fill", "click", "clear paused=true"]);
        let now = app.db.order(&order.id).unwrap();
        assert_eq!(now.status, "paying");
        assert!(now.confirmed_by_user && !app.is_paused(&bot));
    }

    /// A field that swallows its value, a button that stays off, a total that moved after the
    /// address: nothing is clicked, and the fields are empty before anybody looks at the page.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_cannot_be_filled_is_emptied_and_never_clicked() {
        for case in ["field", "button", "total"] {
            let app = crate::runner::test_app();
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
            let order = approved_order(&app, &bot).await;
            let mut second = checkout();
            if case == "total" {
                second.total = Some("17,80".into());
            }
            let mut browser = fake(&app, &bot, vec![checkout(), second]);
            browser.takes = case != "field";
            browser.on = case != "button";
            let browser = drive(&app, &order, browser).await;
            assert_eq!(browser.clicks, 0, "{case}");
            assert_eq!(browser.log, ["fill", "clear paused=true"], "{case}");
            let status = app.db.order(&order.id).unwrap().status;
            let wanted = if case == "total" {
                "price_changed"
            } else {
                "paying"
            };
            assert_eq!(status, wanted, "{case}");
        }
    }

    /// "Zurückgeben" in the middle of a payment: the fields are emptied, but the page stays, since
    /// the user may go on paying there. A value that stays keeps the Orbi out.
    #[tokio::test]
    async fn the_screen_goes_back_only_without_a_card_in_the_form() {
        let app = crate::runner::test_app();
        let mut typed = checkout();
        typed.number_filled = true;
        let mut browser = fake(&app, "orbi", vec![typed.clone(), typed.clone()]);
        assert!(clear_for_the_orbi(&mut browser));
        assert_eq!(browser.log, ["clear paused=false"], "no reload, no close");
        let mut empty = fake(&app, "orbi", vec![checkout()]);
        assert!(clear_for_the_orbi(&mut empty) && empty.log.is_empty());
        let mut stuck = fake(&app, "orbi", vec![typed.clone(), typed]);
        stuck.sticks = true;
        assert!(!clear_for_the_orbi(&mut stuck));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_that_stays_is_cleared_while_the_orbi_is_still_paused() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut stays = checkout();
        stays.number_filled = true;
        let browser = fake(&app, &bot, vec![checkout(), checkout(), stays]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.clicks, 1);
        assert_eq!(browser.log, ["fill", "click", "clear paused=true"]);
        assert_eq!(app.db.order(&order.id).unwrap().status, "unknown");
        assert!(!app.is_paused(&bot));

        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        let order = approved_order(&app, &bot).await;
        let mut declined = checkout();
        declined.text = "Deine Karte wurde abgelehnt.".into();
        declined.number_filled = true;
        let browser = fake(&app, &bot, vec![checkout(), checkout(), declined]);
        let browser = drive(&app, &order, browser).await;
        assert_eq!(browser.log, ["fill", "click", "clear paused=true"]);
        assert_eq!(app.db.order(&order.id).unwrap().status, "declined");
        let all = serde_json::to_string(&app.db.messages_page(&bot, None, 80, None)).unwrap();
        assert_eq!(
            all.matches("\"payCard\"").count(),
            2,
            "a new pay card: {all}"
        );
    }
}
