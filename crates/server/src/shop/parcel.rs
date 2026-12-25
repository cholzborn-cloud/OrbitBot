//! Parcels (ADR 29 C1, C2): `botctl order status … --tracking CARRIER:NUMBER` starts one. The order
//! block moves with `shipped`, `out_for_delivery`, `delivered` and `problem`, usually reported by
//! the Orbi from the shipping mail. DHL is polled every 2 hours (hourly while out for delivery)
//! only when the reserved vault secret `dhl` holds an API key; without it nothing is polled.

use super::store::Parcel;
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

/// The Orbi's status report moves the parcel of this order along.
pub fn note_status(app: &Arc<App>, order_id: &str, status: &str, note: Option<&str>) {
    use crate::db::Report;
    let Some(order) = app.db.order(order_id) else {
        return;
    };
    let done = status == "delivered";
    for parcel in app
        .db
        .parcels_of(&order.bot_id)
        .into_iter()
        .filter(|p| p.order_id.as_deref() == Some(order_id))
    {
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
            app.db
                .parcel_update(
                    parcel.id,
                    &parcel.status,
                    Some("Nicht mehr verfolgt"),
                    true,
                    None,
                )
                .report("stop a parcel");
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
        let poll = if status == "out_for_delivery" {
            POLL_OUT_MS
        } else {
            POLL_MS
        };
        app.db
            .parcel_update(
                parcel.id,
                status,
                Some(&text),
                status == "delivered",
                (status != "delivered").then_some(crate::db::now() + poll),
            )
            .report("update a parcel");
        let Some(order_id) = parcel.order_id.as_deref() else {
            continue;
        };
        // Nothing new: no event row and no redrawn card every two hours.
        if app.db.order(order_id).is_none_or(|o| o.status == status) {
            continue;
        }
        let from: &[&str] = &["paid", "shipped", "out_for_delivery", "problem"];
        let moved = app.db.order_move(
            order_id,
            &super::store::Move {
                from,
                to: status,
                actor: "dhl",
                detail: text,
                finished: status == "delivered",
                ..Default::default()
            },
        );
        if moved.report("move an order with DHL") == Some(true) {
            super::order::refreshed(app, order_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
