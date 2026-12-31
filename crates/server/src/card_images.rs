//! Pictures for chat cards from the web (maintainer, 2026-12-14: product, hotel and place cards
//! showed grey boxes). A card stores only `attachment:<id>` pictures (the chat never loads a third
//! party), so `botctl show` used to need a file in the Orbi's sandbox and Orbis left the picture
//! out. Now the server fetches the picture itself before the card is checked:
//!
//! - `"image": "https://…"` is downloaded;
//! - a cart item without `image` but with an https `url` gets the page's preview picture
//!   (`og:image`, `twitter:image`, `image_src`).
//!
//! A product gets up to six pictures ([`products`]): the links the Orbi gave or `botctl product`
//! read on its page (`product_page.rs`), else those a plain request to the page gives.
//!
//! A place gets more than one picture (maintainer, 2026-12-18: the large view shows "mehrere
//! bilder"): the links the Orbi gave (`image`, `images`), then the photos on the place's own page
//! (`url`), until there are five. Logos, icons, flags and small pictures do not count.
//!
//! The fetch is the price watch's (`shop::watch::fetch_bytes`): https only, public addresses only,
//! pinned, redirects checked again, size capped. The bytes must be PNG, JPEG, GIF or WebP by their
//! first bytes. Each picture becomes an attachment of the calling Orbi and the value turns into
//! `attachment:<id>`. A picture that cannot be fetched is left out; the card is still shown.

use crate::AppState;
use crate::shop::watch::{fetch_bytes, fetch_head};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// A product photo is rarely above 2 MB; a hero picture may be.
const MAX_IMAGE: usize = 6 * 1024 * 1024;
/// Only the head of a page is read (its meta tags); a longer page is cut there.
const MAX_PAGE: usize = 1024 * 1024;
/// One picture (with its page) never holds the card back longer than this.
const PER_PICTURE: Duration = Duration::from_secs(8);
/// At most this many different pictures per show (a card has at most 12 entries, a stack 6 cards).
const MAX_PICTURES: usize = 40;
/// The pictures of one place, and how many of its page's candidates are tried for them.
const PER_PLACE: usize = 5;
const CANDIDATES: usize = 15;
/// At most this many places of one show get the photos of their page.
pub(crate) const MAX_PLACES: usize = 12;
/// Further ones get one picture from the Orbi's own links, up to this many entries.
const MAX_SHOWN: usize = 40;
/// Pictures fetched at the same time, over all shows.
static LOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(24);
/// A card takes this many `images` (`cards/travel.rs`).
const MAX_IMAGES: usize = 8;
/// More photos than this are not looked for on one page.
const MAX_FOUND: usize = 100;
/// A place page with its photos never holds the card back longer than this.
const PER_GALLERY: Duration = Duration::from_secs(10);
/// The whole page is read for its photos, up to here.
const MAX_PLACE_PAGE: usize = 3 * 1024 * 1024;
const AGENT: &str = "Mozilla/5.0 (compatible; OrbitBot card pictures)";

/// Where a picture comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The picture itself.
    Image(String),
    /// A page whose preview picture is wanted.
    Page(String),
}

/// One place in the cards that wants a picture: the JSON pointer of the object that gets `image`.
#[derive(Debug, PartialEq, Eq)]
pub struct Want {
    pub at: String,
    pub source: Source,
}

fn https(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| s.starts_with("https://") && s.len() <= 2000)
}

/// An `image` that is a web link. Plain `http://` is taken too: the fetch refuses it (outside the
/// test origin), so the picture is dropped instead of refusing the whole card.
fn web_image(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| (s.starts_with("https://") || s.starts_with("http://")) && s.len() <= 2000)
}

/// Every picture the cards ask for: `image` values that are https links anywhere. `root` is the
/// request body (`card` or `cards`).
pub fn wanted(root: &Value) -> Vec<Want> {
    wanted_from(root, false)
}

/// Like [`wanted`], with `root` itself as an entry that may get its page's picture (a cart item).
fn wanted_from(root: &Value, root_is_entry: bool) -> Vec<Want> {
    fn walk(value: &Value, at: &str, page_entry: bool, out: &mut Vec<Want>) {
        match value {
            Value::Object(map) => {
                match map.get("image") {
                    Some(image) => {
                        if let Some(url) = web_image(image) {
                            out.push(Want {
                                at: at.into(),
                                source: Source::Image(url.into()),
                            });
                        }
                    }
                    None if page_entry => {
                        if let Some(url) = map.get("url").and_then(https) {
                            out.push(Want {
                                at: at.into(),
                                source: Source::Page(url.into()),
                            });
                        }
                    }
                    None => {}
                }
                for (key, child) in map {
                    if key == "image" {
                        continue;
                    }
                    let path = format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"));
                    walk(child, &path, false, out);
                }
            }
            Value::Array(list) => {
                for (i, item) in list.iter().enumerate() {
                    walk(item, &format!("{at}/{i}"), false, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(root, "", root_is_entry, &mut out);
    out
}

/// The value of attribute `name` in one tag (`<meta …>`), quotes optional, case-insensitive name.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let start = from + found;
        from = start + name.len();
        let before = lower[..start].chars().last();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        };
        return Some(unescape(value));
    }
    None
}

fn unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x2F;", "/")
        .replace("&#x2f;", "/")
        .replace("&#47;", "/")
}

/// The preview picture of a page: `og:image` (or its `:secure_url`/`:url`), else `twitter:image`,
/// else `<link rel="image_src">`, made absolute against `base`.
pub fn preview_image(html: &str, base: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut found: Vec<(usize, String)> = Vec::new();
    for (tag_name, key_attr, value_attr) in [
        ("<meta", "property", "content"),
        ("<meta", "name", "content"),
        ("<link", "rel", "href"),
    ] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(tag_name) {
            let start = from + at;
            let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
            from = end;
            let tag = &html[start..end];
            let Some(key) = attribute(tag, key_attr) else {
                continue;
            };
            let rank = match key.trim().to_ascii_lowercase().as_str() {
                "og:image:secure_url" => 0,
                "og:image" | "og:image:url" => 1,
                "twitter:image" | "twitter:image:src" => 2,
                "image_src" => 3,
                _ => continue,
            };
            if let Some(value) = attribute(tag, value_attr).filter(|v| !v.trim().is_empty()) {
                found.push((rank, value.trim().to_string()));
            }
        }
    }
    found.sort_by_key(|f| f.0);
    let base = reqwest::Url::parse(base).ok()?;
    found
        .into_iter()
        .find_map(|(_, value)| base.join(&value).ok())
        .map(String::from)
}

/// Words in a picture's link, class or alternative text that say it is no photo of the place.
const NO_PHOTO: &[&str] = &[
    "logo",
    "icon",
    "sprite",
    "flag",
    "instagram",
    "facebook",
    "tripadvisor",
    "youtube",
    "tiktok",
    "whatsapp",
    "payment",
    "placeholder",
    "avatar",
    "badge",
    "siegel",
    "pixel",
    "qr-code",
    "qrcode",
    "spacer",
    "transparent",
    "cookie",
    "signatur",
    "favicon",
    "arrow",
    "banner",
];

/// The link of a `srcset` that is closest to what the large view shows (900 px wide), from below
/// only when nothing is larger.
fn from_srcset(set: &str) -> Option<String> {
    let mut best: Option<(bool, f64, String)> = None;
    // Commas also stand inside links: a link ends at a space, its size at the next comma.
    let mut rest = set;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let link = &rest[..end];
        rest = &rest[end..];
        let mut size = "";
        if !link.ends_with(',') {
            (size, rest) = rest.split_once(',').unwrap_or((rest, ""));
        }
        let size = size
            .split_whitespace()
            .next()
            .and_then(|d| {
                d.strip_suffix('w')
                    .and_then(|n| n.parse::<f64>().ok())
                    .or_else(|| {
                        d.strip_suffix('x')
                            .and_then(|n| n.parse::<f64>().ok())
                            .map(|n| n * 900.0)
                    })
            })
            .unwrap_or(900.0);
        let (small, far) = (size < 900.0, (size - 900.0).abs());
        if best
            .as_ref()
            .is_none_or(|(s, f, _)| (small, far) < (*s, *f))
        {
            best = Some((small, far, link.trim_end_matches(',').to_string()));
        }
    }
    best.map(|b| b.2)
}

/// The photos a page shows, in its order, the preview picture first, absolute and without doubles.
pub fn page_photos(html: &str, base: &str, hotel: bool) -> Vec<String> {
    let Ok(base_url) = reqwest::Url::parse(base) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let found = std::cell::Cell::new(0);
    let mut add = |link: &str, about: &str| {
        let link = link.trim();
        if link.is_empty() || link.starts_with("data:") {
            return;
        }
        let Ok(url) = base_url.join(link) else { return };
        if url.scheme() != "https" && url.scheme() != base_url.scheme() {
            return;
        }
        let path = url.path().to_ascii_lowercase();
        let file = path.rsplit('/').next().unwrap_or("");
        let about = about.to_ascii_lowercase();
        if path.ends_with(".svg")
            || path.ends_with(".gif")
            || path.ends_with(".ico")
            || NO_PHOTO
                .iter()
                // Hotel sites call the large pictures at their top banners; a strip fails is_photo().
                .filter(|w| !hotel || **w != "banner")
                .any(|w| file.contains(w) || about.contains(w))
        {
            return;
        }
        // The same picture in another size has the same path.
        let key = format!("{}{path}", url.host_str().unwrap_or(""));
        if !seen.contains(&key) && url.as_str().len() <= 2000 {
            seen.push(key);
            out.push(url.into());
            found.set(found.get() + 1);
        }
    };
    if let Some(preview) = preview_image(html, base) {
        add(&preview, "");
    }
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    // The sizes of one `<picture>` are one photo: its `<img>`, or the first source when that is empty.
    let mut sources: Option<Option<(String, String)>> = None;
    while let Some(at) = lower[from..].find('<') {
        let start = from + at;
        let rest = &lower[start..];
        from = start + 1;
        // A "<" in a text or a script opens no tag.
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            continue;
        }
        if found.get() >= MAX_FOUND {
            break;
        }
        if rest.starts_with("<picture") {
            sources = Some(None);
        } else if rest.starts_with("</picture")
            && let Some((link, about)) = sources.take().flatten()
        {
            add(&link, &about);
        }
        let image = rest.starts_with("<img") || rest.starts_with("<source");
        let Some(end) = rest.find('>').map(|e| start + e) else {
            break;
        };
        // Every byte is read once, whatever the page is made of.
        from = end;
        if !image {
            // A hero picture is often the background of a box.
            let tag = &html[start..end];
            if let Some(at) = lower[start..end].find("background-image") {
                let link = tag[at..]
                    .split_once("url(")
                    .and_then(|(_, r)| r.split_once(')'))
                    .map(|(l, _)| unescape(l));
                if let Some(link) = link {
                    add(link.trim_matches(['"', '\'', ' ']), "");
                }
            }
            continue;
        }
        let tag = &html[start..end];
        let small = |name: &str| {
            attribute(tag, name)
                .and_then(|v| v.trim_end_matches("px").parse::<f64>().ok())
                .is_some_and(|n| n < 250.0)
        };
        if small("width") || small("height") {
            continue;
        }
        let about = ["alt", "class", "id"]
            .iter()
            .filter_map(|name| attribute(tag, name))
            .collect::<Vec<_>>()
            .join(" ");
        let set = ["data-srcset", "srcset", "data-lazy-srcset"]
            .iter()
            .filter_map(|name| attribute(tag, name))
            .find_map(|set| from_srcset(&set).filter(|l| !l.starts_with("data:")));
        let link = set.or_else(|| {
            ["data-src", "data-lazy-src", "data-original", "src"]
                .iter()
                .filter_map(|name| attribute(tag, name))
                .find(|l| !l.trim().is_empty() && !l.starts_with("data:"))
        });
        let Some(link) = link else { continue };
        match &mut sources {
            Some(first) if rest.starts_with("<source") => {
                let avif = |link: &str| link.to_ascii_lowercase().contains(".avif");
                // Any other format first: every program shows it.
                if first.as_ref().is_none_or(|(l, _)| avif(l) && !avif(&link)) {
                    *first = Some((link, about));
                }
            }
            _ => {
                if sources.is_some() {
                    sources = Some(None);
                }
                add(&link, &about);
            }
        }
    }
    out
}

/// Width and height of a PNG, JPEG, GIF, WebP or AVIF from its header.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be = |at: usize| {
        Some(u32::from(u16::from_be_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    let le = |at: usize| {
        Some(u32::from(u16::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    match picture_type(bytes)? {
        "image/png" => Some(((be(16)? << 16) | be(18)?, (be(20)? << 16) | be(22)?)),
        "image/gif" => Some((le(6)?, le(8)?)),
        // The largest `ispe` box: a picture made of tiles names the size of a tile as well.
        "image/avif" => bytes[..bytes.len().min(64 * 1024)]
            .windows(4)
            .enumerate()
            .filter(|(_, name)| name == b"ispe")
            .filter_map(|(at, _)| {
                let side = |at: usize| Some((be(at)? << 16) | be(at + 2)?);
                Some((side(at + 8)?, side(at + 12)?))
            })
            .max_by_key(|(w, h)| u64::from(*w) * u64::from(*h)),
        "image/webp" => match bytes.get(12..16)? {
            b"VP8 " => Some((le(26)? & 0x3fff, le(28)? & 0x3fff)),
            b"VP8L" => {
                let bits = le(21)? | (le(23)? << 16);
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => {
                let three = |at: usize| Some(le(at)? | (u32::from(*bytes.get(at + 2)?) << 16));
                Some((three(24)? + 1, three(27)? + 1))
            }
            _ => None,
        },
        _ => {
            // JPEG: from segment to segment until a frame header.
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                match marker {
                    0xff => at += 1,
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                        return Some((be(at + 7)?, be(at + 5)?));
                    }
                    0x01 | 0xd0..=0xd7 => at += 2,
                    _ => at += 2 + be(at + 2)? as usize,
                }
            }
        }
    }
}

/// The least a photo needs as a PNG, in bytes per pixel. Of the 88 pictures of places in the real tests of 2026-12-29
/// ten were drawn PNGs (icons, menus, logos) with 0.02 to 0.35; a photo has 0.8 and more.
const PNG_PHOTO: f64 = 0.5;

/// Large enough, no strip and not drawn: a photo, not a button, a banner, an icon or a scanned menu (these were all
/// narrower than a phone's 9:16).
fn is_photo(bytes: &[u8]) -> bool {
    picture_size(bytes).is_some_and(|(w, h)| {
        let (w, h) = (f64::from(w), f64::from(h));
        let drawn =
            picture_type(bytes) == Some("image/png") && (bytes.len() as f64) < PNG_PHOTO * w * h;
        w.min(h) >= 280.0 && w.max(h) >= 400.0 && (0.55..=2.6).contains(&(w / h)) && !drawn
    })
}

/// The file extension for a sniffed picture type.
fn extension(media: &str) -> &'static str {
    match media {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        _ => "jpg",
    }
}

/// PNG, JPEG, GIF, WebP or AVIF by the first bytes; icons and anything else are not card pictures.
fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    crate::logos::image_type(bytes).filter(|t| *t != "image/x-icon")
}

/// "https://marta.restaurant" → "https://www.marta.restaurant": some sites answer only there.
fn with_www(url: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(url).ok()?;
    let host = url.domain().filter(|h| h.matches('.').count() == 1)?;
    let www = format!("www.{host}");
    url.set_host(Some(&www)).ok()?;
    Some(url.into())
}

/// The start of a page and where it was in the end.
async fn page(url: &str, most: usize) -> Option<(Vec<u8>, String)> {
    if let Ok(found) = fetch_head(url, most, AGENT).await {
        return Some(found);
    }
    fetch_head(&with_www(url)?, most, AGENT).await.ok()
}

async fn fetch(source: Source) -> Option<(Vec<u8>, &'static str)> {
    let url = match source {
        Source::Image(url) => url,
        Source::Page(url) => {
            let (html, at) = page(&url, MAX_PAGE).await?;
            preview_image(&String::from_utf8_lossy(&html), &at)?
        }
    };
    let _turn = LOADS.acquire().await.ok()?;
    let bytes = fetch_bytes(&url, MAX_IMAGE, AGENT).await.ok()?;
    let media = picture_type(&bytes)?;
    Some((bytes, media))
}

/// Stores one picture as an attachment of `bot` and announces it; its id, or `None` when writing failed.
async fn store(app: &AppState, bot: &str, bytes: Vec<u8>, media: &'static str) -> Option<String> {
    let sha1 = crate::attachments::sha1_hex(&bytes);
    let size = bytes.len() as i64;
    // A card that is sent once more brings the same pictures; the file may be gone, the Orbi can
    // delete it.
    if let Some(old) = app.db.card_image_with(bot, &sha1) {
        let file = app
            .attachment_dir(bot)
            .join(crate::attachments::stored_name(&old.id, &old.name));
        let there = std::fs::symlink_metadata(file)
            .is_ok_and(|meta| meta.is_file() && meta.len() == bytes.len() as u64);
        if there {
            return Some(old.id);
        }
    }
    let id = crate::short_id();
    let name = format!("karte-{id}.{}", extension(media));
    let dir = app.attachment_dir(bot);
    let write_id = crate::attachments::stored_name(&id, &name);
    tokio::task::spawn_blocking(move || {
        crate::attachments::ensure_dir(&dir)
            .and_then(|()| crate::attachments::write_new(&dir, &write_id, &bytes))
    })
    .await
    .ok()?
    .ok()?;
    let file = app.db.add_attachment(&id, bot, &name, media, size).ok()?;
    app.db.set_attachment_sha1(&file.id, &sha1);
    // The picture is listed under Files like an upload, so an open Files panel learns of it the same way.
    app.send(serde_json::json!({ "type": "attachment", "attachment": file }));
    Some(file.id)
}

/// Fetches every picture the request asks for, in parallel, and writes `attachment:<id>` into the
/// cards; an `image` link that could not be fetched is removed, so the card is still shown.
pub async fn resolve(app: &AppState, bot: &str, body: &mut Value) {
    galleries(app, bot, body).await;
    products(app, bot, body).await;
    fill(app, bot, body, wanted(body), |_| true).await;
}

/// The least a product picture has as a PNG, in bytes per pixel. Of the 290 product pictures of the real tests until
/// 2026-12-30 only the logo of a shop had less (0.038); the plainest product had 0.072.
const PNG_PRODUCT: f64 = 0.05;

/// A product picture: any shape a shop uses, but no icon and no logo on an empty ground.
fn is_product_photo(bytes: &[u8]) -> bool {
    picture_size(bytes).is_some_and(|(w, h)| {
        let logo = picture_type(bytes) == Some("image/png")
            && (bytes.len() as f64) < PNG_PRODUCT * f64::from(w) * f64::from(h);
        w.min(h) >= 90 && w.max(h) >= 160 && w.max(h) <= 4 * w.min(h) && !logo
    })
}

/// The pictures behind `links`, in their order, each once.
async fn product_pictures(links: Vec<String>) -> Vec<(Vec<u8>, &'static str)> {
    let until = tokio::time::Instant::now() + PER_GALLERY;
    let mut tasks = tokio::task::JoinSet::new();
    for (i, url) in links.into_iter().enumerate() {
        tasks.spawn(async move {
            let _turn = LOADS.acquire().await.ok()?;
            let bytes = fetch_bytes(&url, MAX_IMAGE, AGENT).await.ok()?;
            let media = picture_type(&bytes)?;
            is_product_photo(&bytes).then_some((i, bytes, media))
        });
    }
    let mut got = Vec::new();
    while let Ok(Some(done)) = tokio::time::timeout_at(until, tasks.join_next()).await {
        got.extend(done.ok().flatten());
    }
    got.sort_by_key(|g| g.0);
    let mut found: Vec<(Vec<u8>, &'static str)> = Vec::new();
    for (_, bytes, media) in got {
        if !found.iter().any(|f| f.0 == bytes) {
            found.push((bytes, media));
        }
    }
    found
}

/// What a plain request to the page of a product says when nobody has read it in the browser (`product_page.rs`).
/// Nothing is stored yet: the pictures are links until [`resolve`].
pub async fn read_products(body: &mut Value) {
    let pages: Vec<(usize, String, String)> = crate::product_page::entries(body)
        .into_iter()
        .enumerate()
        .take(MAX_PLACES)
        .filter_map(|(i, item)| {
            let none = |keys: &[&str]| keys.iter().all(|k| item[*k].is_null());
            let bare = none(&["rating", "details", "offers"]) || none(&["image", "images"]);
            let url = https(&item["url"]).filter(|u| bare && !crate::product_page::is_search(u))?;
            Some((
                i,
                url.to_string(),
                item["name"].as_str().unwrap_or("").to_string(),
            ))
        })
        .collect();
    let mut tasks = tokio::task::JoinSet::new();
    for (i, url, name) in pages {
        tasks.spawn(async move {
            let read = tokio::time::timeout(PER_PICTURE, page(&url, MAX_PLACE_PAGE)).await;
            let (html, at) = read.ok().flatten()?;
            let html = String::from_utf8_lossy(&html).into_owned();
            let facts = crate::product_page::from_html(&html, &at, preview_image(&html, &at));
            crate::product_page::same_product(&name, &facts).then(|| {
                crate::product_page::learned(&url, &facts);
                (i, facts)
            })
        });
    }
    let mut all = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        all.extend(done.ok().flatten());
    }
    for (i, item) in crate::product_page::entries(body).into_iter().enumerate() {
        if let Some(facts) = all.remove(&i) {
            crate::product_page::fill(item, &facts, true);
        }
    }
    crate::product_page::trim_choices(body);
}

/// Gives every entry of the `products` cards its pictures.
async fn products(app: &AppState, bot: &str, body: &mut Value) {
    let mut tasks = tokio::task::JoinSet::new();
    for (i, item) in crate::product_page::entries(body).into_iter().enumerate() {
        let mut shoot = shoot(item);
        shoot.links.truncate(match i {
            0..MAX_PLACES => crate::product_page::MAX_PICTURES,
            MAX_PLACES..MAX_SHOWN => 1,
            _ => 0,
        });
        let url = item["url"].as_str().unwrap_or("").to_string();
        tasks.spawn(async move {
            let mut pictures = product_pictures(shoot.links.clone()).await;
            // The link of the Orbi gave none: the pictures of the page.
            if pictures.is_empty() && shoot.own.is_empty() && !shoot.links.is_empty() {
                let mut more = crate::product_page::pictures_of(&url, &shoot.name);
                more.retain(|link| !shoot.links.contains(link));
                pictures = product_pictures(more).await;
            }
            (i, shoot.own, pictures)
        });
    }
    let mut all = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        let Ok((i, mut ids, pictures)) = done else {
            continue;
        };
        for (bytes, media) in pictures {
            if let Some(id) = store(app, bot, bytes, media).await {
                ids.push(format!("attachment:{id}"));
            }
        }
        all.insert(i, ids);
    }
    for (i, item) in crate::product_page::entries(body).into_iter().enumerate() {
        if let (Some(ids), Some(map)) = (all.remove(&i), item.as_object_mut()) {
            put_pictures(map, ids);
        }
    }
}

/// `image` is the first picture, `images` all of them when there are several.
fn put_pictures(map: &mut serde_json::Map<String, Value>, mut ids: Vec<String>) {
    // `image` is often the first of `images` once more.
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids.truncate(MAX_IMAGES);
    let Some(first) = ids.first() else {
        return;
    };
    map.insert("image".into(), Value::String(first.clone()));
    // Left in place: a wrong entry the check names.
    if ids.len() > 1 && !map.contains_key("images") {
        map.insert("images".into(), ids.into());
    }
}

/// What one place or hotel asks for: pictures that are the Orbi's own already, links, and its pages
/// (a hotel: its own site, then the link the Orbi gave).
#[derive(Debug, Default, PartialEq)]
struct Shoot {
    own: Vec<String>,
    links: Vec<String>,
    pages: Vec<String>,
    name: String,
    point: Option<(f64, f64)>,
    hotel: bool,
    /// The words of a hotel's town and quarter; of a place its address.
    town: String,
    /// Those of `pages` that an entry of another name gives as well.
    shared: Vec<String>,
}

/// Whether the photos (and the facts) of a page belong to this entry. The page of a hotel has to be
/// about it, and so has one that several places share, like an article on the ten best cafés.
/// `asked` is the address as the card gives it, `url` where it led.
fn page_counts(shoot: &Shoot, asked: &str, html: &str, url: &str) -> bool {
    (!shoot.hotel && !shoot.shared.iter().any(|page| page == asked))
        || crate::hotel_page::is_about(html, url, &shoot.name, &shoot.town)
}

/// Notes for every entry the pages that an entry of another name gives as well.
fn mark_shared(shoots: &mut [Shoot]) {
    let bare = |page: &str| page.split('#').next().unwrap_or("").to_string();
    let mut named: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    for shoot in shoots.iter() {
        for page in &shoot.pages {
            let names = named.entry(bare(page)).or_default();
            names.insert(crate::place_details::plain(&shoot.name));
        }
    }
    for shoot in shoots {
        shoot.shared = shoot
            .pages
            .iter()
            .filter(|page| named.get(&bare(page)).is_some_and(|names| names.len() > 1))
            .cloned()
            .collect();
    }
}

/// What came of it: the pictures, and what the page of a hotel says about it.
#[derive(Default)]
struct Found {
    pictures: Vec<(Vec<u8>, &'static str)>,
    facts: serde_json::Map<String, Value>,
}

/// Photos of a sight on Wikimedia Commons: taken within 300 m and named after it. For a place
/// without a website, or with one that shows no photos.
async fn commons(name: &str, (lat, lon): (f64, f64)) -> Vec<String> {
    // One question at a time, as their API asks for.
    static TURN: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Ok(_turn) = TURN.acquire().await else {
        return Vec::new();
    };
    let base = crate::place::upstream("https://commons.wikimedia.org", "commons");
    let url = format!(
        "{base}/w/api.php?action=query&format=json&formatversion=2&generator=geosearch\
         &ggscoord={lat:.5}%7C{lon:.5}&ggsradius=300&ggslimit=200&ggsnamespace=6\
         &prop=imageinfo&iiprop=url%7Cmime&iiurlwidth=1280"
    );
    let Ok(bytes) = fetch_bytes(&url, MAX_PAGE, AGENT).await else {
        return Vec::new();
    };
    commons_photos(&serde_json::from_slice(&bytes).unwrap_or_default(), name)
}

/// The links of the photos in Commons' answer that carry the place's name.
fn commons_photos(answer: &Value, name: &str) -> Vec<String> {
    let mut pages: Vec<&Value> = answer["query"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    pages.sort_by_key(|page| page["index"].as_i64().unwrap_or(i64::MAX));
    pages
        .into_iter()
        .filter(|page| crate::place_details::names(page["title"].as_str().unwrap_or(""), name))
        .filter_map(|page| page["imageinfo"].get(0))
        .filter(|info| info["mime"] == "image/jpeg")
        .filter_map(|info| https(&info["thumburl"]).map(String::from))
        .collect()
}

/// Takes `image` and `images` out of a place. A value that is no picture stays, so the check of
/// the card names it.
fn shoot(item: &mut Value) -> Shoot {
    let mut pages: Vec<String> = Vec::new();
    for page in ["site", "url"].iter().filter_map(|key| https(&item[*key])) {
        if !pages.iter().any(|p| p == page) {
            pages.push(page.into());
        }
    }
    let mut found = Shoot {
        pages,
        name: item["name"].as_str().unwrap_or_default().into(),
        point: crate::place_details::point(item),
        ..Shoot::default()
    };
    let Some(map) = item.as_object_mut() else {
        return found;
    };
    let mut take = |value: &Value| {
        if let Some(link) = web_image(value) {
            found.links.push(link.into());
        } else if let Some(own) = value.as_str().filter(|t| t.starts_with("attachment:")) {
            found.own.push(own.into());
        } else {
            return value.is_null();
        }
        true
    };
    if map.get("image").is_some_and(&mut take) {
        map.remove("image");
    }
    if let Some(Value::Array(list)) = map.get_mut("images") {
        list.retain(|value| !take(value));
        if list.is_empty() {
            map.remove("images");
        }
    }
    found
}

/// The pictures of one place or hotel: its links, then the photos of its page.
async fn pictures(shoot: &Shoot, with_page: bool) -> Found {
    let until = tokio::time::Instant::now() + PER_GALLERY;
    let mut out = Found::default();
    let found = &mut out.pictures;
    let room = PER_PLACE.saturating_sub(shoot.own.len());
    let mut queue: Vec<(String, bool)> = shoot
        .links
        .iter()
        .take(8)
        .map(|l| (l.clone(), false))
        .collect();
    let mut pages = shoot.pages.iter().filter(|_| with_page);
    // A hotel "am Dom" is no sight: the photos around it show the cathedral.
    let mut sight = shoot.point.filter(|_| with_page && !shoot.hotel);
    // The page of a hotel is read for its facts, even when it needs no more pictures.
    let mut read = shoot.hotel;
    while found.len() < room || read {
        if queue.is_empty() || (read && found.len() >= room) {
            let photos = if let Some(asked) = pages.next() {
                let loading = page(asked, MAX_PLACE_PAGE);
                let Ok(Some((html, url))) = tokio::time::timeout_at(until, loading).await else {
                    continue;
                };
                let html = String::from_utf8_lossy(&html).into_owned();
                // Without a site of its own the link may lead to a portal or the front page of a chain.
                if !page_counts(shoot, asked, &html, &url) {
                    continue;
                }
                if shoot.hotel && out.facts.is_empty() {
                    out.facts = crate::hotel_page::facts(&html, &shoot.name, &shoot.town);
                }
                read = false;
                page_photos(&html, &url, shoot.hotel)
            } else if let Some(point) = sight.take().filter(|_| shoot.own.len() + found.len() < 2) {
                read = false;
                let asked = tokio::time::timeout_at(until, commons(&shoot.name, point)).await;
                asked.unwrap_or_default()
            } else {
                break;
            };
            if found.len() >= room {
                break;
            }
            queue = photos
                .into_iter()
                .filter(|photo| !shoot.links.contains(photo))
                .take(CANDIDATES)
                .map(|photo| (photo, true))
                .collect();
            continue;
        }
        // A few at a time and in the order of the page: the site is not asked for all at once.
        let batch: Vec<_> = queue.drain(..queue.len().min(PER_PLACE)).collect();
        let mut tasks = tokio::task::JoinSet::new();
        for (i, (url, checked)) in batch.into_iter().enumerate() {
            tasks.spawn(async move {
                let _turn = LOADS.acquire().await.ok()?;
                let bytes = fetch_bytes(&url, MAX_IMAGE, AGENT).await.ok()?;
                let media = picture_type(&bytes)?;
                (!checked || is_photo(&bytes)).then_some((i, bytes, media))
            });
        }
        let mut got = Vec::new();
        let mut late = false;
        loop {
            match tokio::time::timeout_at(until, tasks.join_next()).await {
                Ok(Some(done)) => got.extend(done.ok().flatten()),
                Ok(None) => break,
                Err(_) => {
                    late = true;
                    break;
                }
            }
        }
        got.sort_by_key(|g| g.0);
        for (_, bytes, media) in got {
            if found.len() < room && !found.iter().any(|f| f.0 == bytes) {
                found.push((bytes, media));
            }
        }
        if late {
            break;
        }
    }
    out
}

/// Gives every entry of the `places` and `hotels` cards its pictures: `image` is the first, `images`
/// all of them when there are several. A hotel also gets what its page says (`hotel_page.rs`).
async fn galleries(app: &AppState, bot: &str, body: &mut Value) {
    let mut shoots: Vec<Shoot> = crate::place_details::entries(body)
        .into_iter()
        .enumerate()
        .map(|(i, entry)| {
            let hotel = entry.hotel.is_some();
            let town = if hotel {
                entry.around()
            } else {
                entry.item["address"].as_str().unwrap_or("").to_string()
            };
            let mut shoot = Shoot {
                hotel,
                town,
                ..shoot(entry.item)
            };
            // A long list costs one picture each, not a gallery; its end shows without.
            shoot.links.truncate(match i {
                0..MAX_PLACES => usize::MAX,
                MAX_PLACES..MAX_SHOWN => 1,
                _ => 0,
            });
            shoot
        })
        .collect();
    mark_shared(&mut shoots);
    let mut tasks = tokio::task::JoinSet::new();
    for (i, shoot) in shoots.into_iter().enumerate() {
        tasks.spawn(async move {
            let found = pictures(&shoot, i < MAX_PLACES).await;
            (i, shoot.own, found)
        });
    }
    let mut all: HashMap<usize, Vec<String>> = HashMap::new();
    let mut facts: HashMap<usize, Value> = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        let Ok((i, mut ids, found)) = done else {
            continue;
        };
        facts.insert(i, Value::Object(found.facts));
        for (bytes, media) in found.pictures {
            if let Some(id) = store(app, bot, bytes, media).await {
                ids.push(format!("attachment:{id}"));
            }
        }
        all.insert(i, ids);
    }
    for (i, entry) in crate::place_details::entries(body).into_iter().enumerate() {
        let item = entry.item;
        if let Some(facts) = facts.remove(&i).filter(|_| entry.hotel.is_some()) {
            crate::place_details::fill_hotel(item, &facts);
        }
        if let (Some(ids), Some(map)) = (all.remove(&i), item.as_object_mut()) {
            put_pictures(map, ids);
        }
    }
}

/// The same for one entry (`botctl cart add`): its `image` link, else the picture `botctl product`
/// read on its page, else the page's preview picture.
pub async fn resolve_entry(app: &AppState, bot: &str, entry: &mut Value) {
    if entry["image"].is_null()
        && let Some(picture) = https(&entry["url"]).and_then(crate::product_page::picture)
    {
        entry["image"] = Value::String(picture);
    }
    let wants = wanted_from(entry, true);
    fill(app, bot, entry, wants, is_product_photo).await;
}

async fn fill(
    app: &AppState,
    bot: &str,
    body: &mut Value,
    wants: Vec<Want>,
    good: fn(&[u8]) -> bool,
) {
    if wants.is_empty() {
        return;
    }
    let mut sources: Vec<Source> = Vec::new();
    for want in &wants {
        if !sources.contains(&want.source) && sources.len() < MAX_PICTURES {
            sources.push(want.source.clone());
        }
    }
    let mut tasks = tokio::task::JoinSet::new();
    for (i, source) in sources.iter().cloned().enumerate() {
        tasks.spawn(async move {
            (
                i,
                tokio::time::timeout(PER_PICTURE, fetch(source))
                    .await
                    .ok()
                    .flatten(),
            )
        });
    }
    let mut stored: HashMap<Source, String> = HashMap::new();
    while let Some(done) = tasks.join_next().await {
        let Ok((i, Some((bytes, media)))) = done else {
            continue;
        };
        if !good(&bytes) {
            continue;
        }
        if let Some(id) = store(app, bot, bytes, media).await {
            stored.insert(sources[i].clone(), id);
        }
    }
    for want in wants {
        let Some(Value::Object(entry)) = body.pointer_mut(&want.at) else {
            continue;
        };
        match stored.get(&want.source) {
            Some(id) => {
                entry.insert("image".into(), Value::String(format!("attachment:{id}")));
            }
            None => {
                if matches!(want.source, Source::Image(_)) {
                    entry.remove("image");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_pictures_of_variants_are_wanted_too() {
        let body = json!({"card": {"type": "products", "items": [{"name": "Tee", "variants": [
            {"pick": [0], "image": "https://shop.example/red.jpg", "url": "https://shop.example/p?v=1"},
            {"pick": [1], "image": "https://shop.example/red.jpg", "url": "https://shop.example/p?v=2"},
            {"pick": [2], "url": "https://shop.example/p?v=3"}]}]}});
        let found = wanted(&body);
        assert_eq!(
            found.len(),
            2,
            "one per picture link, none for a variant's page: {found:?}"
        );
        assert!(found[0].source == found[1].source, "fetched once");
    }

    #[test]
    fn image_links_anywhere_and_no_page_of_a_product() {
        let body = json!({ "cards": [
            { "type": "products", "items": [
                { "name": "A", "image": "https://shop.example/a.jpg", "url": "https://shop.example/a" },
                { "name": "B", "url": "https://shop.example/b" },
                { "name": "C", "image": "attachment:own", "url": "https://shop.example/c" },
                { "name": "D", "url": "http://shop.example/d" }
            ]},
            { "type": "map", "items": [{ "name": "M", "url": "https://maps.example/m", "lat": 1, "lon": 2 }] },
            { "type": "parcel", "url": "https://dhl.example/t", "carrier": "DHL" }
        ]});
        let wants = wanted(&body);
        assert_eq!(
            wants,
            vec![
                Want {
                    at: "/cards/0/items/0".into(),
                    source: Source::Image("https://shop.example/a.jpg".into())
                },
                // The pages of products are read in products(), which wants several pictures of each.
            ]
        );
    }

    #[test]
    fn commons_gives_photos_named_after_the_place() {
        let page = |index: i64, title: &str, mime: &str, link: &str| json!({"index": index, "title": title, "imageinfo": [{"mime": mime, "thumburl": link}]});
        let answer = json!({"query": {"pages": [
            page(3, "File:Biergarten Chinesischer Turm (602).jpg", "image/jpeg", "https://upload.example/b.jpg"),
            page(1, "File:Chinesischer Turm, Englischer Garten.jpg", "image/jpeg", "https://upload.example/a.jpg"),
            page(2, "File:Monopteros.jpg", "image/jpeg", "https://upload.example/c.jpg"),
            page(4, "File:Chinesischer Turm Plan.svg", "image/svg+xml", "https://upload.example/d.png"),
        ]}});
        assert_eq!(
            commons_photos(&answer, "Chinesischer Turm"),
            [
                "https://upload.example/a.jpg",
                "https://upload.example/b.jpg"
            ]
        );
        assert!(commons_photos(&json!({"error": {}}), "Chinesischer Turm").is_empty());
        // A name of common words only fits everything around it.
        assert!(commons_photos(&answer, "Café").is_empty());
        // 2026-12-29: "Café Rhein" got a photo of the river.
        let river = json!({"query": {"pages": [
            page(1, "File:Köln Rhein bei Niedrigwasser.jpg", "image/jpeg", "https://upload.example/r.jpg"),
            page(2, "File:Café Rhein, Köln.jpg", "image/jpeg", "https://upload.example/k.jpg"),
        ]}});
        assert_eq!(
            commons_photos(&river, "Café Rhein"),
            ["https://upload.example/k.jpg"]
        );
    }

    #[test]
    fn the_single_card_form_is_found_too() {
        let body = json!({ "card": { "type": "products", "items": [{ "name": "H", "image": "https://shop.example/h.jpg" }] } });
        assert_eq!(wanted(&body)[0].at, "/card/items/0");
        // The page of a hotel is checked first (galleries); its preview picture may be the chain's.
        let hotel = json!({ "card": { "type": "hotels", "items": [{ "name": "H", "url": "https://hotel.example/h" }] } });
        assert!(wanted(&hotel).is_empty());
        let item = json!({ "name": "Socke", "url": "https://shop.example/s" });
        assert_eq!(
            wanted_from(&item, true),
            vec![Want {
                at: String::new(),
                source: Source::Page("https://shop.example/s".into())
            }]
        );
        let plain = json!({ "card": { "type": "products", "items": [{ "name": "P", "image": "http://shop.example/p.jpg" }] } });
        assert_eq!(
            wanted(&plain)[0].source,
            Source::Image("http://shop.example/p.jpg".into())
        );
    }

    #[test]
    fn preview_picture_prefers_og_and_resolves_relative_links() {
        let html = r#"<html><head>
            <meta name="twitter:image" content="https://cdn.example/tw.jpg">
            <meta content="/img/p.jpg?w=800&amp;h=800" property="og:image" />
            <link rel="image_src" href="https://cdn.example/src.jpg">
            </head></html>"#;
        assert_eq!(
            preview_image(html, "https://shop.example/p/1").as_deref(),
            Some("https://shop.example/img/p.jpg?w=800&h=800")
        );
        let twitter = r#"<META NAME='twitter:image' CONTENT='https://cdn.example/tw.jpg'>"#;
        assert_eq!(
            preview_image(twitter, "https://shop.example/").as_deref(),
            Some("https://cdn.example/tw.jpg")
        );
        assert_eq!(
            preview_image(
                "<meta property=\"og:title\" content=\"x\">",
                "https://a.example/"
            ),
            None
        );
    }

    #[test]
    fn a_place_page_gives_its_photos_in_order_without_logos_and_doubles() {
        let html = r#"<head><meta property="og:image" content="/hero.jpg"></head>
            <img src="img/logo.png" alt="Logo"><img src="/i/instagram.png">
            <img src="data:image/gif;base64,R0" data-src="/a.jpg?ts=1" alt="Terrasse">
            <img src="/a.jpg?ts=2"><img src="/klein.jpg" width="80" height="60">
            <img srcset="/b-400.jpg 400w, /b-1000.jpg 1000w, /b-2400.jpg 2400w" src="/b.jpg">
            <div style="background-image: url(&quot;/c.webp&quot;)"></div>
            <source srcset="/d.avif"><img src="fotos/e.jpg"><img src="/hero.jpg">"#;
        assert_eq!(
            page_photos(html, "https://cafe.example/de/", false),
            [
                "https://cafe.example/hero.jpg",
                "https://cafe.example/a.jpg?ts=1",
                "https://cafe.example/b-1000.jpg",
                "https://cafe.example/c.webp",
                "https://cafe.example/d.avif",
                "https://cafe.example/de/fotos/e.jpg",
            ]
        );
        assert!(page_photos(html, "nope", false).is_empty());
        // A page made to keep the server busy is read once like any other.
        let start = std::time::Instant::now();
        for piece in ["<", "<a", "<img ", "<div style=background-image "] {
            let bad = format!("{}>", piece.repeat(2 * 1024 * 1024 / piece.len()));
            assert!(page_photos(&bad, "https://cafe.example/", true).is_empty());
        }
        let many: String = (0..5000)
            .map(|i| format!("<img src=\"/{i}.jpg\">"))
            .collect();
        let found = page_photos(&many, "https://cafe.example/", true);
        assert_eq!(found.len(), MAX_FOUND);
        assert!(start.elapsed() < Duration::from_secs(20));
        // Hotel sites name the pictures at their top "banner".
        let top = r#"<img src="/hotel-banner1.jpg">"#;
        assert!(page_photos(top, "https://hotel.example/", false).is_empty());
        assert_eq!(page_photos(top, "https://hotel.example/", true).len(), 1);
        // The sizes of one picture are one photo.
        let sizes = r#"<picture><source srcset="/h-420.jpg"><source srcset="/h-768.jpg"><img src="/h.jpg"></picture>
            <picture><source srcset="/i.avif"><source srcset="/i.webp 1x"><img src="data:image/gif;base64,R0"></picture>
            <picture><source srcset="/j.avif"><img src="data:image/gif;base64,R0"></picture>"#;
        assert_eq!(
            page_photos(sizes, "https://h.example/", true),
            [
                "https://h.example/h.jpg",
                "https://h.example/i.webp",
                "https://h.example/j.avif"
            ]
        );
        assert_eq!(
            from_srcset("/s.jpg 420w,/m.jpg 1000w,/l.jpg 2000w").as_deref(),
            Some("/m.jpg")
        );
        // Links with commas of their own (image services) stay whole.
        assert_eq!(
            from_srcset(
                "https://i.example/w_400,h_300/x.jpg 400w, https://i.example/w_900,h_600/x.jpg 900w"
            )
            .as_deref(),
            Some("https://i.example/w_900,h_600/x.jpg")
        );
        assert_eq!(
            from_srcset("/s.jpg 1x, /l.jpg 2x").as_deref(),
            Some("/s.jpg")
        );
        assert_eq!(
            from_srcset("/k.jpg 300w, /m.jpg 600w").as_deref(),
            Some("/m.jpg")
        );
    }

    #[test]
    fn the_logo_of_a_shop_is_no_product_picture() {
        let png = |side: u8, bytes: usize| {
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            png.extend([0, 0, 2, side, 0, 0, 2, side]);
            png.resize(bytes, 0);
            png
        };
        // Kleinanzeigen, 2026-12-30: 600 x 600 in 13.8 KB. The plainest product had 0.072 bytes per pixel.
        assert!(!is_product_photo(&png(88, 13_814)));
        assert!(is_product_photo(&png(88, 25_900)));
    }

    #[test]
    fn a_picture_tells_its_size_in_every_format() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 4, 0, 0, 0, 3, 0]);
        assert_eq!(picture_size(&png), Some((1024, 768)));
        png.resize(500_000, 0);
        assert!(is_photo(&png));
        let jpeg = [
            &[
                0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc2, 0, 17, 8, 1, 0x40, 2, 0x80,
            ][..],
            &[3, 1, 0x22, 0],
        ]
        .concat();
        assert_eq!(picture_size(&jpeg), Some((640, 320)));
        let mut gif = b"GIF89a".to_vec();
        gif.extend([0x40, 1, 0xf0, 0]);
        assert_eq!(picture_size(&gif), Some((320, 240)));
        assert!(!is_photo(&gif));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend([0xff, 3, 0, 0xff, 1, 0]);
        assert_eq!(picture_size(&webp), Some((1024, 512)));
        let mut avif = b"\0\0\0\x14ftypavif\0\0\0\0mif1".to_vec();
        for (w, h) in [(512_u32, 512_u32), (1600, 1067)] {
            avif.extend(b"\0\0\0\x14ispe\0\0\0\0");
            avif.extend([w.to_be_bytes(), h.to_be_bytes()].concat());
        }
        assert_eq!(picture_size(&avif), Some((1600, 1067)));
        assert!(is_photo(&avif));
        assert_eq!(picture_size(&avif[..30]), None);
        // Cut off or a strip: no photo.
        assert_eq!(picture_size(&jpeg[..12]), None);
        (png[18], png[19]) = (0, 200);
        assert!(!is_photo(&png));
    }

    #[test]
    fn a_place_hands_over_its_pictures_and_keeps_what_is_wrong() {
        let mut item = json!({"name": "A", "url": "https://a.example/", "image": "https://a.example/1.jpg",
            "images": ["attachment:own", "https://a.example/2.jpg"]});
        assert_eq!(
            shoot(&mut item),
            Shoot {
                own: vec!["attachment:own".into()],
                links: vec![
                    "https://a.example/1.jpg".into(),
                    "https://a.example/2.jpg".into()
                ],
                pages: vec!["https://a.example/".into()],
                name: "A".into(),
                ..Shoot::default()
            }
        );
        assert_eq!(item, json!({"name": "A", "url": "https://a.example/"}));
        let mut wrong =
            json!({"name": "B", "image": "data:image/png;base64,x", "images": ["/etc/passwd"]});
        // A hotel: its own site first, then where the offer was found.
        let mut hotel =
            json!({"name": "H", "url": "https://b.example/h", "site": "https://h.example/"});
        assert_eq!(
            shoot(&mut hotel).pages,
            ["https://h.example/", "https://b.example/h"]
        );
        let nothing = Shoot {
            name: "B".into(),
            ..Shoot::default()
        };
        assert_eq!(shoot(&mut wrong), nothing);
        assert_eq!(wrong["image"], "data:image/png;base64,x");
        assert_eq!(wrong["images"], json!(["/etc/passwd"]));
    }

    /// Live: real pages over the internet (`cargo test -p orbitbot-server live_ -- --ignored`).
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn live_a_shop_page_gives_its_product_photo() {
        for page in [
            "https://www.ikea.com/de/de/p/billy-buecherregal-weiss-00263850/",
            "https://www.apple.com/de/iphone/",
        ] {
            let found = fetch(Source::Page(page.into())).await;
            let (bytes, media) = found.unwrap_or_else(|| panic!("no picture from {page}"));
            assert!(bytes.len() > 1000, "{page}: {} bytes", bytes.len());
            assert!(media.starts_with("image/"), "{page}: {media}");
            println!("{page}: {media}, {} KB", bytes.len() / 1024);
        }
    }

    /// Live: how many real places get photos (`cargo test -p orbitbot-server live_places -- --ignored --nocapture`).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the internet"]
    async fn live_places_get_photos() {
        let queries = [
            "Café Kreutzkamm Maffeistraße München",
            "Café Luitpold Brienner Straße München",
            "Caffè Credo Petersplatz München",
            "Restaurant München Altstadt",
            "Café Hamburg Altona",
            "Sushi Berlin Mitte",
            "Trattoria Hamburg HafenCity",
            "Pizzeria Berlin Kreuzberg",
            "Museum Köln",
            "Café Wien Innere Stadt",
        ];
        let (mut all, mut one, mut three) = (0, 0, 0);
        for query in queries {
            let places = tokio::task::spawn_blocking(move || {
                let mut places = crate::place::search(query, 4).unwrap_or_default();
                crate::place_details::enrich(&mut places, Duration::from_secs(5));
                places
            })
            .await
            .unwrap();
            for mut place in places {
                let name = place["name"].as_str().unwrap_or("").to_string();
                let shoot = shoot(&mut place);
                let start = std::time::Instant::now();
                let found = pictures(&shoot, true).await.pictures;
                all += 1;
                one += usize::from(!found.is_empty());
                three += usize::from(found.len() >= 3);
                let sizes: Vec<_> = found
                    .iter()
                    .map(|f| (picture_size(&f.0), f.0.len() / 1024))
                    .collect();
                println!(
                    "{name}: {} in {:.1}s {:?} {sizes:?}",
                    found.len(),
                    start.elapsed().as_secs_f32(),
                    shoot.pages
                );
            }
        }
        println!("places {all}, with a photo {one}, with three or more {three}");
        assert!(one * 2 > all);
    }

    /// Live: what a card with nothing but names and prices becomes
    /// (`cargo test -p orbitbot-server live_hotels -- --ignored --nocapture`).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the internet"]
    async fn live_hotels_are_completed() {
        let hotel = |name: &str| json!({"name": name, "area": "Alfama", "price": "100 €"});
        let mut body = json!({"cards": [
            {"type": "hotels", "title": "Lissabon Altstadt · 15.–22. Jan.", "items": [
                {"name": "Pousada Alfama", "area": "Alfama", "url": "https://www.pousadas.pt"},
                {"name": "Palácio do Visconde - The Coffee Experience", "url": "https://www.booking.com/hotel/pt/o-palacio-do-visconde.de.html"},
                hotel("Hotel Convento do Salvador"), hotel("Tandem Palacio Alfama"), hotel("Memmo Alfama")]},
            {"type": "hotels", "title": "Hotels in München · 3. Mai", "items": [
                {"name": "Motel One München-Sendlinger Tor"}, {"name": "Platzl Hotel"}, {"name": "Cortiina Hotel"}]}]});
        let start = std::time::Instant::now();
        let mut body = tokio::task::spawn_blocking(move || {
            crate::place_details::complete(&mut body);
            body
        })
        .await
        .unwrap();
        println!("completed in {:.1}s", start.elapsed().as_secs_f32());
        let (mut placed, mut seen) = (0, 0);
        for entry in crate::place_details::entries(&mut body) {
            let town = entry.around();
            let want = Shoot {
                hotel: true,
                town,
                ..shoot(entry.item)
            };
            let start = std::time::Instant::now();
            let found = pictures(&want, true).await;
            crate::place_details::fill_hotel(entry.item, &Value::Object(found.facts));
            placed += usize::from(want.point.is_some());
            seen += usize::from(!found.pictures.is_empty());
            println!(
                "{} pictures in {:.1}s {}",
                found.pictures.len(),
                start.elapsed().as_secs_f32(),
                entry.item
            );
        }
        assert!(
            placed >= 5 && seen >= 4,
            "{placed} with a point, {seen} with a picture"
        );
    }

    #[test]
    fn a_page_that_several_places_share_counts_only_for_the_one_it_is_about() {
        let one = |name: &str, page: &str| Shoot {
            name: name.into(),
            pages: vec![page.into()],
            town: "Leopoldstraße 1, München".into(),
            ..Shoot::default()
        };
        let article = "https://stadt.example/beste";
        let anchor = "https://stadt.example/beste#rosa";
        let mut shoots = [
            one("Café Rosa", anchor),
            one("Café Blau", article),
            one("Café Grün", article),
            one("Café Gelb", "https://gelb.example/"),
        ];
        mark_shared(&mut shoots);
        assert_eq!(shoots[0].shared, [anchor]);
        assert_eq!(shoots[1].shared, [article]);
        assert!(shoots[3].shared.is_empty());
        let list = "<title>Die 10 schönsten Cafés</title>";
        let own = "<title>Café Blau | München</title>";
        assert!(!page_counts(&shoots[1], article, list, article));
        assert!(page_counts(&shoots[1], article, own, article));
        // A page of its own needs no proof.
        assert!(page_counts(
            &shoots[3],
            "https://gelb.example/",
            list,
            article
        ));
        // A chain's page named for one branch by two entries of the same name is not shared.
        let mut chain = [one("Café Rosa", article), one("Café Rosa", article)];
        mark_shared(&mut chain);
        assert!(chain[0].shared.is_empty());
    }

    #[tokio::test]
    async fn the_same_picture_of_a_card_is_stored_once() {
        let app = crate::runner::test_app();
        let bot = |name: &str| {
            app.db
                .create_bot(name, None, "claude", None, None, false)
                .id
        };
        let (a, b) = (bot("A"), bot("B"));
        let bytes = b"\xff\xd8\xff\xe0picture".to_vec();
        // An upload of the user with the same bytes is never taken for a card.
        let upload = app
            .db
            .add_attachment("u1", &a, "foto.jpg", "image/jpeg", bytes.len() as i64)
            .unwrap();
        app.db
            .set_attachment_sha1(&upload.id, &crate::attachments::sha1_hex(&bytes));
        let first = store(&app, &a, bytes.clone(), "image/jpeg").await.unwrap();
        assert_ne!(first, upload.id);
        let again = store(&app, &a, bytes.clone(), "image/jpeg").await;
        assert_eq!(again.as_ref(), Some(&first));
        let other = store(&app, &b, bytes.clone(), "image/jpeg").await;
        assert_ne!(other.as_ref(), Some(&first));
        let name = app.db.attachment(&first).unwrap().name;
        let file = app
            .attachment_dir(&a)
            .join(crate::attachments::stored_name(&first, &name));
        std::fs::remove_file(file).unwrap();
        let anew = store(&app, &a, bytes, "image/jpeg").await.unwrap();
        assert_ne!(anew, first);
    }

    #[test]
    fn only_photos_count_as_card_pictures() {
        assert_eq!(picture_type(b"\xff\xd8\xff\xe0rest"), Some("image/jpeg"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_type(&[0, 0, 1, 0, 1, 0, 16]), None);
        assert_eq!(
            picture_type(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            None
        );
        assert_eq!(extension("image/webp"), "webp");
        assert_eq!(extension("image/avif"), "avif");
    }

    #[test]
    fn an_icon_or_a_scanned_menu_is_no_photo_of_a_place() {
        let png = |w: u32, h: u32, bytes: usize| {
            let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            out.extend(w.to_be_bytes());
            out.extend(h.to_be_bytes());
            out.resize(bytes, 0);
            is_photo(&out)
        };
        // Real test, 2026-12-29: the sign of a coffee machine, a menu, and a photo.
        assert!(!png(512, 512, 8_840));
        assert!(!png(967, 2048, 689_094));
        assert!(png(1344, 768, 852_277));
        // Too narrow even with enough in it.
        assert!(!png(500, 1000, 900_000));
        assert!(png(576, 1000, 900_000));
    }

    #[test]
    fn a_silent_site_is_asked_once_more_with_www() {
        let www = |url: &str| with_www(url);
        assert_eq!(
            www("https://marta.restaurant/menu?a=1").as_deref(),
            Some("https://www.marta.restaurant/menu?a=1")
        );
        for url in [
            "https://www.marta.restaurant",
            "https://a.b.example",
            "https://10.0.0.1/",
            "x",
        ] {
            assert_eq!(www(url), None, "{url}");
        }
    }
}
