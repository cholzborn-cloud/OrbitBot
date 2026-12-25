//! Parcels (ADR 29 C1, C2): `botctl order status … --tracking CARRIER:NUMBER` starts one. The order
//! block moves with `shipped`, `out_for_delivery`, `delivered` and `problem`, usually reported by
//! the Orbi from the shipping mail. DHL is polled every 2 hours (hourly while out for delivery)
//! only when the reserved vault secret `dhl` holds an API key; without it nothing is polled.

use super::store::{Order, Parcel};
use crate::runner::App;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const POLL_MS: i64 = 2 * 60 * 60 * 1000;
const POLL_OUT_MS: i64 = 60 * 60 * 1000;
const GIVE_UP_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// `DHL:00340434161094042557` into `("DHL", "00340434161094042557")`. The carrier is a short plain word.
pub fn parse_tracking(text: &str) -> Option<(String, String)> {
    let (carrier, number) = text.trim().split_once(':')?;
    let carrier = carrier.trim().to_uppercase();
    let number = number.trim().to_string();
    let plain = |s: &str, max: usize| {
        !s.is_empty()
            && s.chars().count() <= max
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    (plain(&carrier, 20) && plain(&number, 40)).then_some((carrier, number))
}

/// Starts tracking (a second call for the same number changes nothing).
pub async fn register(
    app: &Arc<App>,
    bot_id: &str,
    order_id: Option<&str>,
    carrier: &str,
    number: &str,
) -> Option<Parcel> {
    use crate::db::Report;
    app.db
        .parcel_upsert(bot_id, order_id, carrier, number)
        .report("start tracking a parcel")
}

/// What the Orbi reads about a parcel nobody has a status of yet: whether the server will ask.
pub fn not_looked_up(app: &App, parcel: &Parcel) -> String {
    let polled =
        parcel.carrier == "DHL" && app.vault.value_by_name(&app.db, "dhl", "value").is_ok();
    let server = if polled {
        "Der Server fragt DHL alle 2 Stunden ab, hat aber noch keine Antwort."
    } else {
        "Der Server prüft dieses Paket nicht selbst: Versprich nicht, es im Auge zu behalten."
    };
    format!(
        "{} {} ist notiert. Der Stand ist unbekannt, noch hat niemand bei {} nachgesehen. {server} Willst du einen Stand nennen, lies ihn jetzt auf der Seite des Versenders; sonst sag, dass du ihn nicht kennst.",
        parcel.carrier, parcel.number, parcel.carrier
    )
}

/// Every state an order can leave with the news of a parcel, also the one of an order that seemed there.
pub const ON_ITS_WAY_AGAIN: &[&str] = &[
    "paid",
    "shipped",
    "out_for_delivery",
    "problem",
    "delivered",
];

/// A parcel as the Orbi names it: carrier and number.
pub type Tracking = (String, String);

/// The parcels that belong to an order. A shop may send several.
pub fn of_order(app: &App, order: &Order) -> Vec<Parcel> {
    let mut parcels = app.db.parcels_of(&order.bot_id);
    parcels.retain(|p| p.order_id.as_deref() == Some(&*order.id));
    parcels
}

/// Whether a report of the Orbi is about this parcel: the named one, else every one still on its way.
fn meant(parcel: &Parcel, named: Option<&Tracking>) -> bool {
    named.map_or(parcel.status != "delivered", |(carrier, number)| {
        parcel.carrier == *carrier && parcel.number == *number
    })
}

/// How the order stands once `report` (a status and maybe one parcel) is in, and the parcel its card
/// names. A problem counts first, then the parcel that is furthest behind: the order is there only
/// when every parcel is. `None`: it has no parcel.
pub fn after_report(
    parcels: &[Parcel],
    report: Option<(&str, Option<&Tracking>)>,
) -> Option<(String, Tracking)> {
    let mut states: Vec<(String, Tracking)> = parcels
        .iter()
        .map(|p| {
            let now = report
                .filter(|(_, named)| meant(p, *named))
                .map_or(&*p.status, |(status, _)| status);
            (now.to_string(), (p.carrier.clone(), p.number.clone()))
        })
        .collect();
    if let Some((status, Some(named))) = report
        && !parcels.iter().any(|p| meant(p, Some(named)))
    {
        states.push((status.to_string(), named.clone()));
    }
    let (status, parcel) = states
        .into_iter()
        .min_by_key(|(status, _)| match status.as_str() {
            "problem" => 0,
            "out_for_delivery" => 2,
            "delivered" => 3,
            _ => 1,
        })?;
    // Nobody has looked at this one yet, but the order is on its way.
    let status = if status == "registered" {
        "shipped".into()
    } else {
        status
    };
    Some((status, parcel))
}

/// The order and its card name its parcel, also one entered on its own (`botctl parcel add --order`):
/// without it the card shows neither the carrier nor the way to follow the parcel.
pub fn name_on_order(app: &App, order_id: &str) {
    use crate::db::Report;
    let Some(order) = app.db.order(order_id) else {
        return;
    };
    let Some((_, (carrier, number))) = after_report(&of_order(app, &order), None) else {
        return;
    };
    let shown = app.db.order_tracking(order_id, &carrier, &number);
    if shown.report("name the parcel of an order") == Some(true) {
        super::order::refreshed(app, order_id);
    }
}

/// The Orbi's status report moves the parcels of this order along (only the named one, if it named one).
pub fn note_status(
    app: &Arc<App>,
    order: &Order,
    status: &str,
    named: Option<&Tracking>,
    note: Option<&str>,
) {
    use crate::db::Report;
    let done = status == "delivered";
    for parcel in of_order(app, order).iter().filter(|p| meant(p, named)) {
        let next = (!done).then(|| {
            crate::db::now()
                + if status == "out_for_delivery" {
                    POLL_OUT_MS
                } else {
                    POLL_MS
                }
        });
        app.db
            .parcel_update(parcel.id, status, note, done, next)
            .report("update a parcel");
    }
}

/// What DHL's shipment answer says: our status word and the last event text.
pub fn parse_dhl(body: &Value) -> Option<(&'static str, String)> {
    let shipment = body["shipments"].as_array()?.first()?;
    let status = &shipment["status"];
    let text = status["description"]
        .as_str()
        .or_else(|| status["status"].as_str())
        .unwrap_or("")
        .to_string();
    let word = match status["statusCode"]
        .as_str()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "delivered" => "delivered",
        "failure" => "problem",
        "transit" => {
            if text.to_lowercase().contains("zustellung")
                || text.to_lowercase().contains("out for delivery")
            {
                "out_for_delivery"
            } else {
                "shipped"
            }
        }
        "pre-transit" => "shipped",
        _ => return None,
    };
    Some((word, text))
}

/// One poll round for the cron tick: only DHL, only with a key.
pub async fn poll_due(app: &Arc<App>) {
    use crate::db::Report;
    let Ok(key) = app.vault.value_by_name(&app.db, "dhl", "value") else {
        return;
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
    else {
        return;
    };
    for parcel in app
        .db
        .parcels_due(crate::db::now())
        .into_iter()
        .filter(|p| p.carrier == "DHL")
    {
        let next = crate::db::now() + POLL_MS;
        if crate::db::now() - parcel.created_at > GIVE_UP_MS {
            give_up(app, &parcel);
            continue;
        }
        let reply = client
            .get("https://api-eu.dhl.com/track/shipments")
            .query(&[("trackingNumber", parcel.number.as_str())])
            .header("DHL-API-Key", &key)
            .send()
            .await;
        let body: Option<Value> = match reply {
            Ok(r) if r.status().is_success() => r.json().await.ok(),
            _ => None,
        };
        let Some((status, text)) = body.as_ref().and_then(parse_dhl) else {
            app.db
                .parcel_update(parcel.id, &parcel.status, None, false, Some(next))
                .report("reschedule a parcel");
            continue;
        };
        heard(app, &parcel, status, &text);
    }
}

/// The carrier's news about one parcel: first the parcel, then its order as all its parcels stand.
fn heard(app: &Arc<App>, parcel: &Parcel, status: &str, text: &str) {
    use crate::db::Report;
    let poll = if status == "out_for_delivery" {
        POLL_OUT_MS
    } else {
        POLL_MS
    };
    app.db
        .parcel_update(
            parcel.id,
            status,
            Some(text),
            status == "delivered",
            (status != "delivered").then_some(crate::db::now() + poll),
        )
        .report("update a parcel");
    let Some(order) = parcel.order_id.as_deref().and_then(|id| app.db.order(id)) else {
        return;
    };
    let Some((to, (carrier, number))) = after_report(&of_order(app, &order), None) else {
        return;
    };
    // Nothing new: no event row and no redrawn card every two hours.
    if order.status == to {
        return name_on_order(app, &order.id);
    }
    let moved = app.db.order_move(
        &order.id,
        &super::store::Move {
            // `delivered` too: the number of a second parcel may come after the first one arrived.
            from: ON_ITS_WAY_AGAIN,
            to: &to,
            actor: "dhl",
            detail: text.into(),
            carrier: Some(carrier),
            tracking: Some(number),
            finished: to == "delivered",
            ..Default::default()
        },
    );
    if moved.report("move an order with DHL") == Some(true) {
        super::order::refreshed(app, &order.id);
    }
}

/// Nobody asks the carrier any more: the user hears it from the Orbi, once.
fn give_up(app: &Arc<App>, parcel: &Parcel) {
    use crate::db::Report;
    let ended = app.db.parcel_update(
        parcel.id,
        &parcel.status,
        Some("Nicht mehr verfolgt"),
        true,
        None,
    );
    if ended.report("stop a parcel").is_none() {
        return;
    }
    super::pay_a::wake(
        app,
        &parcel.bot_id,
        &format!(
            "Das Paket {} {} ist nach 30 Tagen nicht als zugestellt gemeldet. Der Server fragt den Versender ab jetzt nicht mehr. Sag dem Nutzer in einem Satz, dass du es nicht mehr verfolgst und dass er bei {} oder im Shop nachfragen kann, falls es nicht da ist.",
            parcel.carrier, parcel.number, parcel.carrier
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shop::pay_a::claim;
    use crate::shop::store::Move;
    use serde_json::json;

    /// A paid order whose block is in the chat.
    async fn paid_order(app: &Arc<App>) -> Order {
        let order = crate::shop::pay_a::tests::order_in(app, true);
        let m = Move {
            from: &["paying"],
            to: "paid",
            actor: "test",
            ..Default::default()
        };
        assert!(app.db.order_move(&order.id, &m).unwrap());
        crate::shop::order::post_cards(app, &order).await.unwrap();
        app.db.order(&order.id).unwrap()
    }

    /// The order comes in two parcels: it is there when both are, whoever reports it.
    #[tokio::test]
    async fn an_order_in_two_parcels_is_delivered_with_the_second() {
        let app = crate::runner::test_app();
        let order = paid_order(&app).await;
        let report = async |status: &str, tracking: Option<&str>| {
            let v = json!({"status": status, "tracking": tracking});
            claim(&app, &order.bot_id, &order.id, &v).await
        };
        let now = || app.db.order(&order.id).unwrap();
        report("shipped", Some("DHL:1")).await.unwrap();
        report("shipped", Some("DHL:2")).await.unwrap();
        // Which one? The Orbi has to say it.
        assert_eq!(
            report("delivered", None).await.unwrap_err().code,
            "order_invalid"
        );
        let first = report("delivered", Some("DHL:1")).await.unwrap();
        assert_eq!(first["status"], "shipped", "{first}");
        assert_eq!(now().status, "shipped");
        assert_eq!(now().tracking.as_deref(), Some("2"), "the one on its way");
        let of = |n: &str| {
            let all = app.db.parcels_of(&order.bot_id);
            all.into_iter().find(|p| p.number == n).unwrap()
        };
        assert!(of("1").done_at.is_some() && of("2").done_at.is_none());
        report("problem", Some("DHL:2")).await.unwrap();
        assert_eq!(now().status, "problem");
        assert_eq!(of("1").status, "delivered");
        // One is left, so there is nothing to ask.
        report("delivered", None).await.unwrap();
        assert_eq!(now().status, "delivered");
        // The number of a third parcel comes late.
        report("shipped", Some("DHL:3")).await.unwrap();
        assert_eq!(now().status, "shipped");
    }

    /// The shipping mail is read late or twice: a parcel that is there does not leave again, and an
    /// order that arrived without a number does not open for the number of that same parcel.
    #[tokio::test]
    async fn a_late_shipping_mail_does_not_open_a_delivered_order_again() {
        let app = crate::runner::test_app();
        let report = async |order: &Order, status: &str, tracking: Option<&str>| {
            let v = json!({"status": status, "tracking": tracking});
            claim(&app, &order.bot_id, &order.id, &v).await
        };
        let order = paid_order(&app).await;
        report(&order, "shipped", Some("DHL:1")).await.unwrap();
        report(&order, "delivered", Some("DHL:1")).await.unwrap();
        for status in ["shipped", "out_for_delivery"] {
            let late = report(&order, status, Some("DHL:1")).await;
            assert_eq!(late.unwrap_err().code, "order_state", "{status}");
        }
        assert_eq!(app.db.order(&order.id).unwrap().status, "delivered");
        assert_eq!(app.db.parcels_of(&order.bot_id)[0].status, "delivered");
        // It was marked as delivered, but the neighbour does not have it: that still counts.
        report(&order, "problem", Some("DHL:1")).await.unwrap();
        assert_eq!(app.db.order(&order.id).unwrap().status, "problem");

        let order = paid_order(&app).await;
        report(&order, "delivered", None).await.unwrap();
        let late = report(&order, "shipped", Some("DHL:9")).await;
        assert_eq!(late.unwrap_err().code, "order_state");
        assert_eq!(app.db.order(&order.id).unwrap().status, "delivered");
    }

    /// DHL's own news: the same rule, and the card names the parcel although only `parcel add` did.
    #[tokio::test]
    async fn the_news_of_one_parcel_never_closes_the_order_of_two() {
        let app = crate::runner::test_app();
        let order = paid_order(&app).await;
        let now = || app.db.order(&order.id).unwrap();
        let add = async |n: &str| {
            let p = register(&app, &order.bot_id, Some(&order.id), "DHL", n).await;
            name_on_order(&app, &order.id);
            p.unwrap()
        };
        let one = add("1").await;
        assert_eq!(now().tracking.as_deref(), Some("1"));
        assert_eq!(now().status, "paid", "a number alone is no news");
        let two = add("2").await;
        heard(&app, &one, "delivered", "Zugestellt");
        assert_eq!(
            (now().status, now().tracking),
            ("shipped".into(), Some("2".into()))
        );
        heard(&app, &two, "problem", "Annahme verweigert");
        assert_eq!(now().status, "problem");
        heard(&app, &two, "delivered", "Zugestellt");
        assert_eq!(now().status, "delivered");
        let three = add("3").await;
        assert_eq!(now().status, "delivered");
        heard(&app, &three, "out_for_delivery", "In Zustellung");
        assert_eq!(now().status, "out_for_delivery");
    }

    #[tokio::test]
    async fn the_user_hears_when_a_parcel_is_no_longer_followed() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        app.pause(&bot, true);
        let parcel = register(&app, &bot, None, "DHL", "1").await.unwrap();
        give_up(&app, &parcel);
        assert!(app.db.parcel(parcel.id).unwrap().done_at.is_some());
        let told = app.db.messages_page(&bot, None, 9, None);
        assert_eq!(told.len(), 1);
        assert!(told[0].role == "event" && told[0].text.contains("nicht mehr verfolgst"));
    }

    #[test]
    fn a_tracking_text_is_carrier_and_number() {
        assert_eq!(
            parse_tracking("dhl:00340434161094042557"),
            Some(("DHL".into(), "00340434161094042557".into()))
        );
        assert_eq!(parse_tracking("DHL:"), None);
        assert_eq!(parse_tracking("nur-eine-nummer"), None);
        assert_eq!(parse_tracking("DHL:12 34"), None);
        assert_eq!(parse_tracking("DHL:<script>"), None);
    }

    #[test]
    fn dhl_answers_map_to_our_words() {
        let body = |code: &str, text: &str| json!({"shipments": [{"status": {"statusCode": code, "description": text}}]});
        assert_eq!(
            parse_dhl(&body("transit", "Die Sendung wurde abgeholt")),
            Some(("shipped", "Die Sendung wurde abgeholt".into()))
        );
        assert_eq!(
            parse_dhl(&body("transit", "Die Zustellung erfolgt heute"))
                .unwrap()
                .0,
            "out_for_delivery"
        );
        assert_eq!(
            parse_dhl(&body("delivered", "Zugestellt")).unwrap().0,
            "delivered"
        );
        assert_eq!(
            parse_dhl(&body("failure", "Zustellung gescheitert"))
                .unwrap()
                .0,
            "problem"
        );
        assert_eq!(parse_dhl(&body("unknown", "")), None);
        assert_eq!(parse_dhl(&json!({})), None);
    }
}
