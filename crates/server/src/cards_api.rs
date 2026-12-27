//! `POST /api/orbi/show` (`botctl show`): an Orbi shows block cards in the chat (ADR 29).
//! The text of the first show of a request is its final answer, so the say gate of ADR 23
//! applies to it as to `botctl say --final`; the cards are then set on that bubble. Every further
//! show of the same request adds its cards to the same bubble, in order (flights, hotel and
//! weather of a trip in one message); `replace` fixes the last card of the same type instead.
//! Errors are German: the Orbi reads them and passes them on. The shapes are checked in `cards`.

use crate::cards::{self, CardError, Producer};
use crate::error::ApiError;
use crate::runner::chat_run::Gate;
use crate::{AppState, Caller, Res};
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};

const NOT_HERE: &str = "Die Karte ist nicht gezeigt: Karten gibt es nur im Einzelchat.";

/// The routes, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    Router::new().route("/show", post(show))
}

fn refused(error: CardError) -> ApiError {
    let status = if error.code == "card_kind_reserved" {
        StatusCode::FORBIDDEN
    } else {
        StatusCode::BAD_REQUEST
    };
    ApiError::coded(status, error.code, error.message)
}

/// The cards of one `POST /show`: `card` (one, as every `botctl` sends it) or `cards` (a list),
/// each checked; all or nothing. A refusal names the card by its place when there are several.
fn checked(v: &Value) -> Result<Vec<Value>, ApiError> {
    let raw: Vec<&Value> = match v.get("cards") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(_) => {
            return Err(ApiError::bad(
                "card_invalid",
                "Karte nicht gezeigt: cards muss eine Liste von Karten sein.",
            ));
        }
        None => vec![&v["card"]],
    };
    if raw.is_empty() || raw.len() > cards::MAX_CARDS {
        return Err(ApiError::bad(
            "card_invalid",
            format!(
                "Karte nicht gezeigt: Schick 1 bis {} Karten auf einmal.",
                cards::MAX_CARDS
            ),
        ));
    }
    let many = raw.len() > 1;
    let total = raw.len();
    let mut list = Vec::with_capacity(total);
    for (i, one) in raw.into_iter().enumerate() {
        // With several cards a refusal names the card by its place.
        let placed = |message: String| {
            if many {
                message.replacen(
                    "Karte nicht gezeigt:",
                    &format!("Keine Karte gezeigt, Karte {} von {total}:", i + 1),
                    1,
                )
            } else {
                message
            }
        };
        // `afterText` of a card is the text under it, not a field of its type: it is taken off
        // before the check and put back on the stored card. An empty one (`""` or `null`) stays
        // as `""`: with `replace` it removes the text under the card it fixes.
        let mut one = one.clone();
        let after = one
            .as_object_mut()
            .and_then(|fields| fields.remove("afterText"))
            .map(|text| {
                after_text(&text).ok_or_else(|| {
                    ApiError::bad(
                        "card_invalid",
                        placed("Karte nicht gezeigt: afterText muss ein Text sein.".into()),
                    )
                })
            })
            .transpose()?;
        let mut card = cards::validate(Producer::Orbi, &one).map_err(|mut error| {
            error.message = placed(error.message);
            refused(error)
        })?;
        if let Some(after) = after
            && card["kind"] == "block"
        {
            card["afterText"] = json!(after);
        }
        if many && card["kind"] == "line" {
            return Err(ApiError::bad(
                "card_invalid",
                format!(
                    "Keine Karte gezeigt: Karte {} ist eine Statuszeile. Zeig sie mit einem eigenen `botctl show`.",
                    i + 1
                ),
            ));
        }
        list.push(card);
    }
    Ok(list)
}

async fn show(
    State(app): State<AppState>,
    Extension(Caller(me)): Extension<Caller>,
    Json(mut v): Json<Value>,
) -> Res {
    let next = v.as_object_mut().and_then(|o| o.remove("next"));
    let Json(mut reply) = show_cards(app.clone(), me.clone(), v).await?;
    // Also a later show of the request: a card with buttons of its own takes the next card away.
    app.retire_next_cards_under_buttons(&me);
    if reply["shown"] != false {
        crate::with_next(&app, &me, next, &mut reply);
    }
    Ok(Json(reply))
}

async fn show_cards(app: AppState, me: String, mut v: Value) -> Res {
    // Places first get what OpenStreetMap knows about them: their point (the map), hours, phone and
    // website; the website then gives the photos.
    let mut given = std::mem::take(&mut v);
    v = tokio::task::spawn_blocking(move || {
        crate::place_details::complete(&mut given);
        crate::product_page::complete(&mut given);
        given
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    crate::card_images::read_products(&mut v).await;
    // The turn contract counts a try, also one the checks below refuse.
    app.mark_act(&me, "show");
    // Products without picture and data, whose pages nobody opened: the Orbi opens them first. Said before any
    // picture is stored. Without a browser it cannot, and gets its card as it is.
    let unread = |why: String| ApiError::bad("card_products_unread", why);
    if app.browser()
        && let Some(why) = crate::product_page::refused(&v)
    {
        return Err(unread(why));
    }
    // Picture links (and the preview picture of an entry's page) become the Orbi's own attachments
    // first, so the check below still only lets `attachment:` pictures into a stored card.
    crate::card_images::resolve(&app, &me, &mut v).await;
    let mut list = checked(&v)?;
    // The same once more for a picture link that led nowhere.
    if app.browser()
        && let Some(why) = list
            .iter()
            .filter(|card| card["type"] == "products")
            .find_map(crate::product_page::unread)
    {
        return Err(unread(why));
    }
    // A text under the cards (`--text-after`): the last card of this show carries it, so the chat
    // draws that card, then the text, then the next card of the message. An empty one removes
    // the text under the card a `replace` fixes.
    let after = match v.get("afterText") {
        None => None,
        Some(text) => Some(after_text(text).ok_or_else(|| {
            ApiError::bad(
                "card_invalid",
                "Karte nicht gezeigt: afterText muss ein Text sein.",
            )
        })?),
    };
    if let (Some(after), Some(last)) = (&after, list.last_mut())
        && last["kind"] == "block"
    {
        last["afterText"] = json!(after);
    }
    cards::day::join(&mut list);
    // The Orbi forgot `--day`: the day the user asked for still leads the weather card.
    if let Some(request) = app.current_request(&me) {
        for card in list.iter_mut().filter(|c| c["type"] == "weather") {
            let asked = card["days"]
                .as_array()
                .map_or(0, |days| crate::weather::focus_from_request(&request, days));
            // An explicit `focus: 0` (today) stays: only a missing focus is filled in.
            if card.get("focus").is_none_or(Value::is_null) && asked > 0 {
                card["focus"] = json!(asked);
            }
        }
    }
    for id in list.iter().flat_map(cards::attachment_ids) {
        if !app.db.attachment(&id).is_some_and(|file| file.bot_id == me) {
            return Err(ApiError::bad(
                "card_image_not_attachment",
                format!(
                    "Karte nicht gezeigt: Das Bild attachment:{id} gehört nicht zu dir. Nenne die Datei als `file:PFAD` in der Karte."
                ),
            ));
        }
    }
    // A status line is no answer: like a question card it gets a message of its own, outside the say
    // gate (a gated line would count as the request's final answer and could replace the Orbi's real
    // one). It does not mark the run as shown either, so the closing text of the turn is still posted.
    if list[0]["kind"] == "line" {
        // Cards live in the direct chat only: not in a group turn, not in an [agent] turn.
        if app.in_other_chat(&me) {
            return Ok(Json(json!({
                "ok": true,
                "shown": false,
                "message": NOT_HERE
            })));
        }
        let card = list.into_iter().next().expect("one line");
        let message = app
            .add_card(&me, card)
            .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let written = |text: &Value| text.as_str().is_some_and(|t| !t.trim().is_empty());
        let above = written(&v["text"]);
        // The text under it can come as `--text-after` or as the card's own `afterText` field.
        let below = after.as_ref().is_some_and(|t| !t.is_empty())
            || written(&v["card"]["afterText"])
            || written(&v["cards"][0]["afterText"]);
        let note = match (above, below) {
            (true, true) => Some(
                "Eine Statuszeile hat keinen Text darüber und keinen darunter; dein --text und dein --text-after wurden nicht gezeigt.",
            ),
            (true, false) => {
                Some("Eine Statuszeile hat keinen Text darüber; dein --text wurde nicht gezeigt.")
            }
            (false, true) => Some(
                "Eine Statuszeile hat keinen Text darunter; dein --text-after wurde nicht gezeigt.",
            ),
            (false, false) => None,
        };
        return Ok(Json(
            json!({ "ok": true, "shown": true, "messageId": message.id, "message": note }),
        ));
    }
    let text: Option<String> = v["text"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(2_000).collect());
    let replace = v["replace"].as_bool().unwrap_or(false);
    let count = list.len();
    // The Orbi can still find a page with photos for a place that has none; a fix is not asked again.
    let hint = (!replace).then(|| without_photo(&list)).flatten();
    // A further card of the request joins its final bubble: one message, any number of cards
    // (flights, hotel and weather of a trip). `replace` fixes the last card of the same type.
    // `--replace` must not take the place of a card from an earlier turn's result.
    let target = app
        .show_target(&me)
        .filter(|id| !replace || app.may_replace_final(&me, *id));
    if let Some(id) = target {
        let (ids, lost) = app.add_shown_cards(&me, id, list, text.as_deref(), replace);
        return Ok(Json(shown(&ids, count, lost, hint)));
    }
    // In a group the cards go on the Orbi's bubble of this turn. Products stay out: their cart
    // belongs to one Orbi's own chat.
    let group = app
        .group_of_run(&me)
        .filter(|_| list.iter().all(|card| card["type"] != "products"));
    let turn = app.current_turn(&me).unwrap_or_default();
    // A further show without a sentence joins the bubble that is there.
    if let Some(group) = group.as_deref()
        && text.is_none()
        && app.db.group_bubble_since(group, &me, turn).is_some()
    {
        let id = app.add_group_cards(&me, group, turn, list, replace);
        return Ok(Json(shown(&Vec::from_iter(id), count, 0, hint)));
    }
    let text = text.ok_or_else(|| {
        ApiError::bad(
            "card_invalid",
            "Karte nicht gezeigt: text fehlt. Schreib ein bis zwei Sätze dazu (`--text`).",
        )
    })?;
    let before = app.db.last_id();
    let (known, replaced) = match app.gate_show(&me, &text) {
        Gate::Posted(id) => {
            app.answered_words(&me);
            (id, false)
        }
        Gate::Replaced(id) | Gate::Restated(id) => {
            app.answered_words(&me);
            (id, true)
        }
        Gate::Open => {
            app.say_from_run(&me, &text);
            (None, false)
        }
        Gate::Held { reason, message } => {
            return Ok(Json(
                json!({ "ok": true, "held": true, "reason": reason, "message": message }),
            ));
        }
        Gate::Refused { code, message } => return Err(ApiError::bad(code, message)),
        Gate::Failed => return Err(crate::chat_run_failed()),
    };
    if let Some(group) = group.as_deref()
        && let Some(id) = app.add_group_cards(&me, group, turn, list.clone(), replace)
    {
        return Ok(Json(shown(&[id], count, 0, hint)));
    }
    // A group run posts into the group, not into the direct chat: no new message there.
    let id = known.or_else(|| {
        let posted = app
            .db
            .last_message(&me, "bot")
            .filter(|m| m.id > before)
            .map(|m| m.id);
        // Outside the say gate nothing else notes that this run wrote it: `--replace` asks for it.
        if let Some(id) = posted {
            app.note_final(&me, id);
        }
        posted
    });
    let Some(id) = id else {
        return Ok(Json(json!({
            "ok": true,
            "shown": false,
            "message": "Der Text ist im Chat, die Karte nicht: Produktkarten gibt es nur im Einzelchat."
        })));
    };
    // The text is already in the bubble (posted or a corrected final): only the cards go on it.
    let (ids, lost) = app.add_shown_cards(&me, id, list, None, replace || replaced);
    Ok(Json(shown(&ids, count, lost, hint)))
}

/// A text under a card (`afterText` of the body for `botctl show --text-after`, or of one card):
/// trimmed, at most 2000 characters, possibly empty (`null` is empty too: it removes the text).
/// `None` when it is neither a string nor `null`.
fn after_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some(String::new()),
        _ => v.as_str().map(|t| t.trim().chars().take(2_000).collect()),
    }
}

/// Names the places of the cards that have no picture, with the way to add one.
fn without_photo(list: &[Value]) -> Option<String> {
    let names: Vec<&str> = list
        .iter()
        .filter(|card| card["type"] == "places")
        .filter_map(|card| card["items"].as_array())
        .flatten()
        .filter(|item| item["image"].is_null())
        .filter_map(|item| item["name"].as_str())
        .take(6)
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "Die Karte ist im Chat, aber ohne Foto für: {}. Such für jeden dieser Orte eine Seite mit Fotos von ihm (seine Webseite, sonst ein Artikel über ihn), trag sie als `url` ein und zeig die Karte einmal mit `--replace` neu. Findest du nichts, lass sie so.",
            names.join(", ")
        )
    })
}

/// The answer of a show: the message the cards are on (the first, when they needed several).
fn shown(ids: &[i64], count: usize, lost: usize, hint: Option<String>) -> Value {
    let mut answer = json!({ "ok": true, "shown": lost < count, "messageId": ids.first(), "cards": count - lost });
    if ids.len() > 1 {
        answer["messageIds"] = json!(ids);
    }
    if let Some(hint) = hint {
        answer["message"] = json!(hint);
    }
    if lost > 0 {
        answer["message"] = json!(format!(
            "{lost} von {count} Karten passten nicht mehr in die Nachricht und sind nicht gezeigt."
        ));
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::{checked, without_photo};
    use serde_json::json;

    fn grid(extra: serde_json::Value) -> serde_json::Value {
        let mut card = json!({ "type": "grid", "columns": ["a"], "rows": [["x"]] });
        card.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        card
    }

    #[test]
    fn a_card_carries_the_text_under_it() {
        // One card with its own text under it: trimmed and kept on the stored card.
        let one = checked(
            &json!({ "card": grid(json!({ "afterText": "  Der zweite ist mein Tipp.  " })) }),
        )
        .unwrap();
        assert_eq!(one[0]["afterText"], "Der zweite ist mein Tipp.");
        assert_eq!(one[0]["kind"], "block");
        // Several cards: each keeps its own.
        let two = checked(&json!({ "cards": [
            grid(json!({ "afterText": "Unter der ersten." })),
            grid(json!({ "afterText": "  " })),
        ] }))
        .unwrap();
        assert_eq!(two[0]["afterText"], "Unter der ersten.");
        // An empty text (blank or null) says "no text under it": `add_to` drops it, and a fix
        // with it removes the old one.
        assert_eq!(two[1]["afterText"], "");
        let cleared = checked(&json!({ "card": grid(json!({ "afterText": null })) })).unwrap();
        assert_eq!(cleared[0]["afterText"], "");
        // Not a text: refused, naming the card.
        let wrong =
            checked(&json!({ "cards": [grid(json!({})), grid(json!({ "afterText": 3 }))] }))
                .unwrap_err();
        assert_eq!(wrong.code, "card_invalid");
        assert!(wrong.error.contains("Karte 2 von 2"), "{}", wrong.error);
        // Every other unknown field is still refused.
        assert!(checked(&json!({ "card": grid(json!({ "afterTxt": "x" })) })).is_err());
    }

    #[test]
    fn a_place_without_a_photo_is_named_once() {
        let cards = [
            json!({"type": "hotels", "items": [{"name": "H"}]}),
            json!({"type": "places", "items": [{"name": "A", "image": "attachment:a"}, {"name": "B"}]}),
        ];
        let hint = without_photo(&cards).unwrap();
        assert!(hint.contains("für: B."), "{hint}");
        assert!(hint.contains("--replace"), "{hint}");
        assert_eq!(without_photo(&cards[..1]), None);
    }

    #[test]
    fn the_result_module_and_its_index_line_carry_the_step7_marker() {
        let module = include_str!("../../../share/prompts/modules/ergebnisse.md");
        assert_eq!(module.lines().next(), Some("<!-- feature: step7 -->"));
        let core = include_str!("../../../share/prompts/CORE.md");
        let line = core
            .lines()
            .find(|l| l.contains("modules/ergebnisse.md"))
            .expect("CORE.md points to the module");
        assert!(line.ends_with("<!-- feature: step7 -->"), "{line}");
        assert!(module.contains("kein zusätzliches `botctl say --final`"));
        assert!(module.contains("file:"));
    }
}
