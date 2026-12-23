//! Routes of the travel track (step 7, W1-TRAVEL): `GET /api/orbi/weather`, `GET /api/orbi/place`
//! (`botctl weather`, `botctl place search`), the map picture `GET /api/map` and the
//! brand favicons `GET /api/logos/{domain}` (`logos.rs`).
//! The lookups use blocking HTTP, so each runs on a blocking thread. Error texts are German:
//! an Orbi reads them and passes them on.

use crate::error::ApiError;
use crate::place::Failure;
use crate::weather::{self, WeatherError};
use crate::{AppState, Res};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde::Deserialize;
use serde_json::json;

/// The routes of the Orbis, merged into `/api/orbi`.
pub fn orbi_routes() -> Router<AppState> {
    Router::new()
        .route("/weather", get(weather_route))
        .route("/place", get(place_route))
}

/// The routes of the app, merged into `/api`.
pub fn user_routes() -> Router<AppState> {
    Router::new()
        .route("/map", get(map_route))
        .route("/logos/{domain}", get(logo_route))
}

#[derive(Deserialize)]
struct LogoQuery {
    /// `1` from a chat link: only what is already on disk, the site is never asked (`logos.rs`).
    #[serde(default)]
    cached: Option<String>,
}

#[derive(Deserialize)]
struct MapQuery {
    lat: f64,
    lon: f64,
    /// As in the tile addresses: the world is 256 · 2^z pixels wide; parts of a step are fine.
    z: f64,
    w: u32,
    h: u32,
    #[serde(default)]
    theme: String,
    #[serde(default)]
    lang: String,
    /// Where the app puts pins and cards: "x,y,w,h;…" in pixels of the picture.
    #[serde(default)]
    covered: String,
}

/// The map behind the places, hotels and map cards as an SVG picture (`map_render.rs`).
async fn map_route(State(app): State<AppState>, Query(q): Query<MapQuery>) -> Res<Response> {
    let view = crate::map_render::View {
        lat: q.lat,
        lon: q.lon,
        zoom: q.z,
        width: q.w,
        height: q.h,
        dark: q.theme == "dark",
        english: q.lang == "en",
        covered: crate::map_render::boxes(&q.covered),
    };
    if !view.is_valid() {
        return Err(ApiError::bad(
            "map_out_of_range",
            "A map needs a point, a zoom from 1 to 19 and 64 to 2400 pixels a side",
        ));
    }
    let data_dir = app.cfg.data_dir.clone();
    let drawn = tokio::task::spawn_blocking(move || crate::map_render::picture(&data_dir, &view))
        .await
        .map_err(blocked)?
        .map_err(|_| ApiError::upstream("map_unavailable", "The map is not available now"))?;
    let mut response = drawn.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=604800"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Opened on its own it is only a picture.
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    );
    Ok(response)
}

/// A brand's favicon for a chat card (`logos.rs`); 404 when the site has none we accept.
async fn logo_route(
    State(app): State<AppState>,
    Path(domain): Path<String>,
    Query(query): Query<LogoQuery>,
) -> Res<Response> {
    if !crate::logos::valid_domain(&domain) {
        return Err(ApiError::bad(
            "logo_domain",
            "A logo needs a plain host name like example.com",
        ));
    }
    let found = if query.cached.as_deref() == Some("1") {
        crate::logos::stored(&app.cfg.data_dir, &domain)
    } else {
        crate::logos::logo(&app.cfg.data_dir, &domain).await
    };
    let Some((bytes, kind)) = found else {
        return Err(ApiError::not_found(
            "logo_not_found",
            "This site has no logo we can show",
        ));
    };
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct WeatherQuery {
    place: Option<String>,
    days: Option<String>,
    day: Option<String>,
}

#[derive(Deserialize)]
struct PlaceQuery {
    q: Option<String>,
    limit: Option<String>,
}

fn blocked(task: tokio::task::JoinError) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, task.to_string())
}

fn wanted(text: Option<String>, what: &str) -> Result<String, ApiError> {
    let text: String = text
        .map(|t| t.trim().chars().take(120).collect())
        .unwrap_or_default();
    if text.is_empty() {
        return Err(ApiError::bad("query_invalid", format!("{what} fehlt.")));
    }
    Ok(text)
}

async fn weather_route(Query(q): Query<WeatherQuery>) -> Res {
    let place = wanted(q.place, "Der Ort (place)")?;
    let days = match q.days.as_deref() {
        None | Some("") => weather::DEFAULT_DAYS,
        Some(n) => n
            .parse::<usize>()
            .ok()
            .filter(|d| (1..=weather::MAX_DAYS).contains(d))
            .ok_or_else(|| {
                ApiError::bad(
                    "query_invalid",
                    format!("days muss eine Zahl von 1 bis {} sein.", weather::MAX_DAYS),
                )
            })?,
    };
    // `day` is the day the user asked for (0 = today, 1 = tomorrow); the card highlights it.
    let focus = match q.day.as_deref() {
        None | Some("") => 0,
        Some(n) => n
            .parse::<usize>()
            .ok()
            .filter(|d| *d < days)
            .ok_or_else(|| {
                ApiError::bad(
                    "query_invalid",
                    "day muss eine Zahl von 0 (heute) bis days minus 1 sein.",
                )
            })?,
    };
    let name = place.clone();
    match tokio::task::spawn_blocking(move || weather::lookup(&name, days))
        .await
        .map_err(blocked)?
    {
        Ok(mut block) => {
            if focus > 0 {
                block["focus"] = json!(focus);
            }
            Ok(Json(block))
        }
        Err(WeatherError::NoPlace) => Err(ApiError::not_found(
            "place_not_found",
            format!("Den Ort „{place}“ habe ich nicht gefunden. Versuch einen anderen Namen."),
        )),
        Err(WeatherError::Busy) => Err(ApiError::coded(
            StatusCode::TOO_MANY_REQUESTS,
            "place_busy",
            "Zu viele Ortssuchen auf einmal. Warte kurz und versuch es noch einmal.",
        )),
        Err(WeatherError::Unavailable) => Err(ApiError::upstream(
            "weather_unavailable",
            "Der Wetterdienst antwortet gerade nicht. Versuch es später noch einmal.",
        )),
    }
}

async fn place_route(Query(q): Query<PlaceQuery>) -> Res {
    let query = wanted(q.q, "Die Suche (q)")?;
    let limit = q.limit.and_then(|l| l.parse::<usize>().ok()).unwrap_or(5);
    let find = move || {
        let mut places = crate::place::search(&query, limit)?;
        crate::place_details::enrich(&mut places, std::time::Duration::from_secs(5));
        Ok(places)
    };
    match tokio::task::spawn_blocking(find).await.map_err(blocked)? {
        Ok(places) => Ok(Json(json!({ "places": places }))),
        Err(Failure::Busy) => Err(ApiError::coded(
            StatusCode::TOO_MANY_REQUESTS,
            "place_busy",
            "Zu viele Ortssuchen auf einmal. Warte kurz und versuch es noch einmal.",
        )),
        Err(Failure::Unavailable) => Err(ApiError::upstream(
            "place_unavailable",
            "Die Ortssuche antwortet gerade nicht. Versuch es später noch einmal.",
        )),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_travel_modules_and_their_index_lines_carry_the_step7_marker() {
        let core = include_str!("../../../share/prompts/CORE.md");
        for (name, module) in [
            (
                "reisen",
                include_str!("../../../share/prompts/modules/reisen.md"),
            ),
            (
                "alltag",
                include_str!("../../../share/prompts/modules/alltag.md"),
            ),
        ] {
            assert_eq!(
                module.lines().next(),
                Some("<!-- feature: step7 -->"),
                "{name}"
            );
            let line = core
                .lines()
                .find(|l| l.contains(&format!("modules/{name}.md")))
                .unwrap_or_else(|| panic!("CORE.md points to {name}"));
            assert!(line.ends_with("<!-- feature: step7 -->"), "{line}");
        }
    }

    #[test]
    fn the_travel_prompts_name_the_commands_and_the_approvals() {
        let travel = include_str!("../../../share/prompts/modules/reisen.md");
        let daily = include_str!("../../../share/prompts/modules/alltag.md");
        // Money goes through the pay card (ADR 31); the server refuses `approve --reason geld`.
        assert!(travel.contains("botctl order create"));
        assert!(!travel.contains("--reason geld"));
        assert!(travel.contains("botctl routine add"));
        assert!(travel.contains("Verspätet"));
        // Both lists of a round trip come from one search, and the core sends the Orbi there (2026-12-20).
        assert!(travel.contains("Strecke 2") && travel.contains("Sicherheitskontrolle"));
        assert!(
            include_str!("../../../share/prompts/CORE.md")
                .contains("Lies zuerst `{{PROMPTS_DIR}}/modules/reisen.md`")
        );
        assert!(daily.contains("botctl weather"));
        assert!(daily.contains("botctl place search"));
        assert!(daily.contains("--reason kalender"));
        // The Orbi reaches no tile server itself.
        assert!(!travel.contains("tile.openstreetmap.org"));
    }
}
