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
use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};

const NOT_HERE: &str = "Die Karte ist nicht gezeigt: Karten gibt es nur im Einzelchat.";

/// The routes, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    // Room for the cards of `MAX_SHOW_BYTES` and the rest of the request around them.
    let room = axum::extract::DefaultBodyLimit::max(2 * MAX_SHOW_BYTES);
    Router::new().route("/show", post(show).layer(room))
}

/// The most data of one show, all its cards together.
const MAX_SHOW_BYTES: usize = 2 * 1024 * 1024;
const TOO_MUCH: &str = "Karte nicht gezeigt: Alle Karten zusammen sind größer als 2 MB. Verteil sie auf mehrere `botctl show`.";
/// The longest text above or under a card, in characters.
const MAX_SHOW_TEXT: usize = 2_000;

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
    if raw.is_empty() {
        return Err(ApiError::bad(
            "card_invalid",
            "Karte nicht gezeigt: Schick mindestens eine Karte.",
        ));
    }
    // Any number of cards: what one message does not carry goes into further ones. Only the size counts.
    if serde_json::to_string(&raw).map_or(usize::MAX, |s| s.len()) > MAX_SHOW_BYTES {
        return Err(ApiError::bad("card_invalid", TOO_MUCH));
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
    body: Result<Json<Value>, JsonRejection>,
) -> Res {
    let Json(mut v) = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::bad("card_invalid", TOO_MUCH)
        } else {
            ApiError::coded(e.status(), "card_invalid", e.body_text())
        }
    })?;
    // Before anything is fetched or stored: a text is shown as it is or refused, never cut.
    short_enough(&v)?;
    let next = v.as_object_mut().and_then(|o| o.remove("next"));
    if v.as_object_mut().and_then(|o| o.remove("newTopic")) == Some(json!(true)) {
        app.note_new_topic(&me);
    }
    if v["replace"] != true {
        // More results come: an open "how do we go on" card would stand between them.
        app.retire_next_cards(&me);
    }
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
            let today = chrono::Local::now().date_naive();
            let asked = card["days"].as_array().map_or(0, |days| {
                crate::weather::focus_from_request(&request, days, today)
            });
            // An explicit `focus: 0` (today) stays: only a missing focus is filled in.
            if card.get("focus").is_none_or(Value::is_null) && asked > 0 {
                card["focus"] = json!(asked);
            }
        }
    }
    // Whether a place is open is asked for that day too, not for now. Only the user's words count.
    let day = app.current_request(&me).and_then(|request| {
        crate::weather::day_from_request(&request, chrono::Local::now().date_naive())
    });
    // `seenAt`: what the Orbi says about "open now" holds only for a while.
    for card in list.iter_mut().filter(|c| c["type"] == "places") {
        let Some(card) = card.as_object_mut() else {
            continue;
        };
        card.insert("seenAt".into(), json!(crate::db::now()));
        match day {
            Some(day) => card.insert("day".into(), json!(day.to_string())),
            None => card.remove("day"),
        };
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
        .map(String::from);
    let replace = v["replace"].as_bool().unwrap_or(false);
    let count = list.len();
    // The Orbi can still find a page with photos for a place that has none. Said once, before the
    // card is in the chat: a card the user already sees is not built anew.
    if !replace
        && let Some(why) = without_photo(&list)
        && app.first_without_photo(&me)
    {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "card_without_photo",
            why,
        ));
    }
    // A further card of the request joins its final bubble: one message, any number of cards
    // (flights, hotel and weather of a trip). `replace` fixes the last card of the same type.
    // `--replace` must not take the place of a card from an earlier turn's result.
    let target = app
        .show_target(&me)
        .filter(|id| !replace || app.may_replace_final(&me, *id));
    if let Some(id) = target {
        let (ids, lost) = app.add_shown_cards(&me, id, list, text.as_deref(), replace);
        return Ok(Json(shown(&ids, count, lost)));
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
        let (ids, lost) = app
            .add_group_cards(&me, group, turn, list, replace)
            .unwrap_or_default();
        return Ok(Json(shown(&ids, count, lost)));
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
        && let Some((ids, lost)) = app.add_group_cards(&me, group, turn, list.clone(), replace)
    {
        return Ok(Json(shown(&ids, count, lost)));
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
    Ok(Json(shown(&ids, count, lost)))
}

/// A text under a card (`afterText` of the body for `botctl show --text-after`, or of one card):
/// trimmed, its length checked by `short_enough`, possibly empty (`null` is empty too: it removes the text).
/// `None` when it is neither a string nor `null`.
fn after_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some(String::new()),
        _ => v.as_str().map(|t| t.trim().to_string()),
    }
}

/// The texts above and under the cards of a show: at most [`MAX_SHOW_TEXT`] characters each.
fn short_enough(v: &Value) -> Result<(), ApiError> {
    let own = std::iter::once(&v["card"]).chain(v["cards"].as_array().into_iter().flatten());
    let texts = [("text", &v["text"]), ("afterText", &v["afterText"])]
        .into_iter()
        .chain(own.map(|card| ("afterText", &card["afterText"])));
    for (name, text) in texts {
        let long = text.as_str().map_or(0, |t| t.trim().chars().count());
        if long > MAX_SHOW_TEXT {
            return Err(ApiError::bad(
                "card_invalid",
                format!(
                    "Karte nicht gezeigt: {name} hat {long} Zeichen, höchstens {MAX_SHOW_TEXT} gehen. Kürz ihn selbst auf das Wichtigste; muss alles hinein, schick eine Datei mit `botctl say --file`."
                ),
            ));
        }
    }
    Ok(())
}

/// Names the places of the cards that have no picture, with the way to add one.
fn without_photo(list: &[Value]) -> Option<String> {
    // Counted over hotels and places like `card_images` does: a further place gets no photo of its
    // page, so naming it would only send the Orbi on a search that brings nothing.
    let names: Vec<&str> = list
        .iter()
        .filter(|card| card["type"] == "places" || card["type"] == "hotels")
        .filter_map(|card| Some((card["type"] == "places", card["items"].as_array()?)))
        .flat_map(|(place, items)| items.iter().map(move |item| (place, item)))
        .take(crate::card_images::MAX_PLACES)
        .filter(|(place, item)| *place && item["image"].is_null())
        .filter_map(|(_, item)| item["name"].as_str())
        .take(6)
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "Karte noch nicht gezeigt, ohne Foto für: {}. Such für jeden dieser Orte eine Seite mit Fotos von ihm (seine Webseite, sonst ein Artikel über ihn), trag sie als `url` ein und zeig die Karte dann. Findest du nichts, schick denselben Befehl noch einmal; dann kommt sie so in den Chat.",
            names.join(", ")
        )
    })
}

/// The answer of a show: the message the cards are on (the first, when they needed several).
fn shown(ids: &[i64], count: usize, lost: usize) -> Value {
    let mut answer = json!({ "ok": true, "shown": lost < count, "messageId": ids.first(), "cards": count - lost });
    if ids.len() > 1 {
        answer["messageIds"] = json!(ids);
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
    use super::{checked, show, without_photo};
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
        assert!(hint.contains("noch einmal"), "{hint}");
        assert_eq!(without_photo(&cards[..1]), None);
    }

    #[test]
    fn a_place_beyond_those_whose_pages_are_read_is_not_named() {
        let places = |bare: &dyn Fn(usize) -> bool| {
            let items: Vec<_> = (0..15)
                .map(|i| {
                    let mut item = json!({ "name": format!("Ort {i}") });
                    if !bare(i) {
                        item["image"] = json!("attachment:a");
                    }
                    item
                })
                .collect();
            json!({ "type": "places", "items": items })
        };
        assert_eq!(without_photo(&[places(&|i| i >= 12)]), None);
        let hint = without_photo(&[places(&|i| i == 2 || i >= 12)]).unwrap();
        assert!(hint.contains("für: Ort 2."), "{hint}");
        let hotels = json!({ "type": "hotels", "items": vec![json!({ "name": "H" }); 12] });
        assert_eq!(without_photo(&[hotels, places(&|_| true)]), None);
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

    #[test]
    fn any_number_of_cards_is_taken_and_only_too_much_data_refused() {
        let many = checked(&json!({ "cards": vec![grid(json!({})); 45] })).unwrap();
        assert_eq!(many.len(), 45);
        assert!(checked(&json!({ "cards": [] })).is_err());
        let big = grid(json!({ "rows": vec![["x".repeat(450)]; 200] }));
        let error = checked(&json!({ "cards": vec![big; 30] })).unwrap_err();
        assert_eq!(error.code, "card_invalid");
        assert!(error.error.contains("2 MB"), "{}", error.error);
    }

    /// The outcome of a show in a direct chat, and the texts that reached it.
    async fn shows(body: serde_json::Value) -> (Result<serde_json::Value, String>, Vec<String>) {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Ava", None, "claude", None, None, true);
        let reply = show(
            axum::extract::State(app.clone()),
            axum::Extension(crate::Caller(bot.id.clone())),
            Ok(axum::Json(body)),
        )
        .await;
        let texts = app.db.messages_page(&bot.id, None, 80, None);
        (
            reply.map(|v| v.0).map_err(|e| e.error),
            texts.into_iter().map(|m| m.text).collect(),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_text_that_is_too_long_is_refused_and_never_cut() {
        let long = "ä".repeat(2_001);
        for body in [
            json!({ "card": grid(json!({})), "text": long }),
            json!({ "card": grid(json!({})), "text": "Hier.", "afterText": long }),
            json!({ "cards": [grid(json!({})), grid(json!({ "afterText": long }))], "text": "Hier." }),
        ] {
            let (reply, texts) = shows(body).await;
            let error = reply.unwrap_err();
            assert!(error.contains("2001") && error.contains("2000"), "{error}");
            assert!(texts.is_empty(), "nothing is posted: {texts:?}");
        }
        // The limit itself still fits, blanks around it do not count.
        let full = "ä".repeat(2_000);
        let (reply, texts) =
            shows(json!({ "card": grid(json!({})), "text": format!("  {full}\n") })).await;
        assert_eq!(reply.unwrap()["shown"], true);
        assert_eq!(texts, [full]);
    }

    /// A turn without a request of the user (a routine) loses no card either.
    #[tokio::test(flavor = "multi_thread")]
    async fn cards_past_the_limit_go_on_without_a_request_too() {
        let body = json!({ "cards": vec![grid(json!({})); 45], "text": "Alle." });
        let (reply, texts) = shows(body).await;
        let reply = reply.unwrap();
        assert_eq!(reply["cards"], 45, "{reply}");
        assert_eq!(texts.len(), 3, "{texts:?}");
    }
}
