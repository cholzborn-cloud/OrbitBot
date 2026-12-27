//! `botctl cart`, `order`, `parcel` and `watch` (ADR 29). Thin: the server checks everything.

use super::{api, flag, take_switch, text};
use serde_json::{Value, json};

pub const USAGE: &str = "Nutzung: cart add --url U --name N --price CENT [--qty N] [--variant V] [--shop S] [--image attachment:ID] | cart list | cart show | cart remove ID | cart qty ID N | order create --json DATEI [--text SATZ] | order status ID paid|declined|failed|waiting_3ds|price_changed|shipped|out_for_delivery|delivered|problem [--number N] [--tracking CARRIER:NR] [--total CENT] [--note T] | order show ID | order list | parcel add CARRIER NR [--order ID] | watch add --url U (--below CENT | --available) [--name N] [--variant V] | watch list | grant request --routine R --per-order CENT --per-month CENT --origin URL [--payment NAME] [--address NAME] [--days N] [--what TEXT]";

fn reply(v: Value) -> Result<(String, u8), String> {
    let message = v["message"].as_str().map(String::from);
    Ok((message.unwrap_or_else(|| text(v)), 0))
}

fn cents(args: &mut Vec<String>, name: &str) -> Result<Option<i64>, String> {
    flag(args, name)
        .map(|v| {
            v.parse::<i64>()
                .map_err(|_| format!("{name} braucht eine ganze Zahl."))
        })
        .transpose()
}

fn strings(args: &mut Vec<String>, map: &[(&str, &str)], body: &mut Value) {
    for (flag_name, key) in map {
        if let Some(v) = flag(args, flag_name) {
            body[*key] = json!(v);
        }
    }
}

/// `cart remove` and `cart qty`: the same user route the +, - and bin of the cart card use
/// (ADR 24). The id is the one `cart list` prints.
fn change_cart(item: &str, qty: Option<i64>) -> Result<(String, u8), String> {
    let item: i64 = item
        .parse()
        .map_err(|_| "Die ID ist eine Zahl aus `botctl cart list`.".to_string())?;
    let cart = api("GET", "/cart", None)?;
    let bot = cart["botId"]
        .as_str()
        .ok_or("Der Server nennt deinen Warenkorb nicht.")?;
    let path = format!("/app/bots/{bot}/cart/{item}");
    reply(match qty {
        Some(qty) => api("PATCH", &path, Some(json!({ "qty": qty })))?,
        None => api("DELETE", &path, None)?,
    })
}

pub fn run(args: &[String]) -> Result<(String, u8), String> {
    let mut args = args.to_vec();
    let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    match words.as_slice() {
        ["cart", "list"] => reply(api("GET", "/cart", None)?),
        ["cart", "show"] => reply(api("POST", "/cart/show", None)?),
        ["cart", "remove"] if args.len() == 3 => change_cart(&args[2], None),
        ["cart", "qty"] if args.len() == 4 => {
            let qty = args[3]
                .parse::<i64>()
                .map_err(|_| "qty braucht eine ganze Zahl.".to_string())?;
            change_cart(&args[2], Some(qty))
        }
        ["cart", "add"] => {
            args.drain(..2);
            let mut body = json!({});
            strings(
                &mut args,
                &[
                    ("--url", "url"),
                    ("--name", "name"),
                    ("--variant", "variant"),
                    ("--shop", "shop"),
                    ("--image", "image"),
                    ("--currency", "currency"),
                ],
                &mut body,
            );
            if let Some(c) = cents(&mut args, "--price")? {
                body["unitCents"] = json!(c);
            }
            if let Some(q) = cents(&mut args, "--qty")? {
                body["qty"] = json!(q);
            }
            reply(api("POST", "/cart", Some(body))?)
        }
        ["order", "create"] => {
            args.drain(..2);
            let path = flag(&mut args, "--json").ok_or("order create braucht --json DATEI.")?;
            let text = flag(&mut args, "--text");
            let raw = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            let mut body: Value =
                serde_json::from_str(&raw).map_err(|e| format!("{path} ist kein JSON: {e}"))?;
            // The sentence above the cards; anything but an object is refused by the server.
            if let (Some(text), Some(order)) = (text, body.as_object_mut()) {
                order.insert("text".into(), json!(text));
            }
            reply(api("POST", "/orders", Some(body))?)
        }
        ["order", "list"] => reply(api("GET", "/orders", None)?),
        ["order", "show"] if args.len() == 3 => {
            reply(api("GET", &format!("/orders/{}", args[2]), None)?)
        }
        ["order", "status"] if args.len() >= 4 => {
            let id = args[2].clone();
            let mut body = json!({ "status": args[3] });
            args.drain(..4);
            strings(
                &mut args,
                &[
                    ("--number", "number"),
                    ("--tracking", "tracking"),
                    ("--note", "note"),
                ],
                &mut body,
            );
            if let Some(c) = cents(&mut args, "--total")? {
                body["totalCents"] = json!(c);
            }
            reply(api("POST", &format!("/orders/{id}/status"), Some(body))?)
        }
        ["parcel", "add"] if args.len() >= 4 => {
            let mut body = json!({ "carrier": args[2], "number": args[3] });
            args.drain(..4);
            strings(&mut args, &[("--order", "orderId")], &mut body);
            reply(api("POST", "/parcels", Some(body))?)
        }
        ["watch", "list"] => reply(api("GET", "/watches", None)?),
        ["watch", "add"] => {
            args.drain(..2);
            let mut body = json!({});
            strings(
                &mut args,
                &[
                    ("--url", "url"),
                    ("--name", "name"),
                    ("--variant", "variant"),
                    ("--instruction", "instruction"),
                ],
                &mut body,
            );
            if let Some(c) = cents(&mut args, "--below")? {
                body["belowCents"] = json!(c);
            }
            if take_switch(&mut args, "--available") {
                body["wantAvailable"] = json!(true);
            }
            reply(api("POST", "/watches", Some(body))?)
        }
        ["grant", "request"] => {
            args.drain(..2);
            let mut body = json!({});
            strings(
                &mut args,
                &[
                    ("--routine", "routineId"),
                    ("--origin", "origin"),
                    ("--payment", "payment"),
                    ("--address", "address"),
                    ("--what", "what"),
                    ("--currency", "currency"),
                ],
                &mut body,
            );
            for (name, key) in [
                ("--per-order", "perOrderCents"),
                ("--per-month", "perMonthCents"),
                ("--days", "days"),
            ] {
                if let Some(c) = cents(&mut args, name)? {
                    body[key] = json!(c);
                }
            }
            reply(api("POST", "/grants", Some(body))?)
        }
        _ => Err(USAGE.into()),
    }
}
