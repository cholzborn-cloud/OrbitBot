//! An HTML file of a chat as a running page (ADR 51). An AI wrote the page, so it counts as hostile: it runs in a frame of
//! its own origin (`sandbox` without `allow-same-origin`), and [`CSP`] lets it load nothing but what is in the file.
//! The answer carries the sandbox itself, so the address is no way around the frame.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::attachments::media_type;
use crate::error::ApiError;
use crate::{AppState, Res, attachment_bytes};

/// `data:` and `blob:` hold only what the page already has. Pages made by an AI are one file with inline
/// scripts and handlers, so these run: what keeps a script harmless is the frame, not the policy on scripts.
/// `allow-forms` only lets a page hear its own `submit` event (Chromium asks the sandbox first); `form-action 'none'`
/// stops every form that would really be sent.
const CSP: &str = "sandbox allow-forms allow-scripts allow-pointer-lock; default-src 'none'; \
    script-src 'unsafe-inline' 'unsafe-eval' data: blob:; style-src 'unsafe-inline' data: blob:; \
    img-src data: blob:; font-src data: blob:; media-src data: blob:; connect-src data: blob:; \
    worker-src data: blob:; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'self'; webrtc 'block'";
const PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), display-capture=(), \
    autoplay=(), usb=(), serial=(), hid=(), bluetooth=(), midi=(), clipboard-read=(), clipboard-write=()";
const PRELUDE: &str = include_str!("../assets/preview-prelude.js");
/// What the frame gets when its page went elsewhere: it tells the window around it, which starts the file again.
const LEFT: &str =
    "<!doctype html><script>parent.postMessage('orbitbot-preview-left','*')</script>";

/// `GET /attachments/{id}/preview`
pub async fn route(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Res<Response> {
    if fetched_as(&headers).is_some_and(|dest| dest != "iframe") {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            "preview_frame_only",
            "A preview only opens inside OrbitBot",
        ));
    }
    let (file, bytes) = attachment_bytes(&app, &id).await?;
    if !is_page(&file.name, &file.media_type) {
        return Err(ApiError::bad(
            "preview_not_html",
            "Only an HTML file has a preview",
        ));
    }
    let (charset, page) = with_prelude(bytes);
    Ok(page_response(StatusCode::OK, charset, page))
}

fn page_response(status: StatusCode, charset: &str, page: Vec<u8>) -> Response {
    (
        status,
        [
            (
                header::CONTENT_TYPE,
                format!("text/html; charset={charset}"),
            ),
            (header::CONTENT_SECURITY_POLICY, CSP.to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::REFERRER_POLICY, "no-referrer".to_string()),
            (header::X_DNS_PREFETCH_CONTROL, "off".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (
                header::HeaderName::from_static("permissions-policy"),
                PERMISSIONS.to_string(),
            ),
        ],
        page,
    )
        .into_response()
}

/// The same rule as `previewKind` in `core/file-preview.js`.
fn is_page(name: &str, media: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        media_type(Some(media)).as_str(),
        "text/html" | "application/xhtml+xml"
    ) || name.ends_with(".html")
        || name.ends_with(".htm")
}

/// What the browser wants the answer for. curl, `botctl` and browsers before 2023 do not say.
fn fetched_as(headers: &HeaderMap) -> Option<&str> {
    headers.get("sec-fetch-dest")?.to_str().ok()
}

/// A frame asks, and not because the app's own page opened it: a page in the preview went somewhere by itself
/// (`location.reload()` in a game, or a try to open the API). It would come with the user's login in WebKit.
pub fn left_its_frame(headers: &HeaderMap) -> bool {
    matches!(
        fetched_as(headers),
        Some("iframe" | "frame" | "embed" | "object")
    ) && headers
        .get("sec-fetch-site")
        .is_some_and(|site| site != "same-origin" && site != "none")
}

pub fn left() -> Response {
    page_response(StatusCode::FORBIDDEN, "utf-8", LEFT.into())
}

/// The page with the prelude in front of its first script, and its charset. The prelude stands behind the doctype: in
/// front of it the browser would fall back to the layout rules of the nineties.
fn with_prelude(bytes: Vec<u8>) -> (&'static str, Vec<u8>) {
    let utf16 = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks()
            .0
            .iter()
            .map(|pair| of(*pair))
            .collect();
        String::from_utf16_lossy(&units).into_bytes()
    };
    let (charset, page) = match bytes.as_slice() {
        [0xff, 0xfe, ..] => ("utf-8", utf16(u16::from_le_bytes)),
        [0xfe, 0xff, ..] => ("utf-8", utf16(u16::from_be_bytes)),
        [0xef, 0xbb, 0xbf, rest @ ..] => ("utf-8", rest.to_vec()),
        all if std::str::from_utf8(all).is_ok() => ("utf-8", bytes),
        _ => ("windows-1252", bytes),
    };
    let at = after_doctype(&page);
    let mut out = Vec::with_capacity(page.len() + PRELUDE.len() + 20);
    out.extend_from_slice(&page[..at]);
    out.extend_from_slice(b"<script>");
    out.extend_from_slice(PRELUDE.as_bytes());
    out.extend_from_slice(b"</script>");
    out.extend_from_slice(&page[at..]);
    (charset, out)
}

/// Where the doctype ends, or 0 without one. Only blanks and comments may stand before it, read the way a browser
/// reads them, so nothing of the page can run ahead of the prelude.
fn after_doctype(page: &[u8]) -> usize {
    let find = |from: usize, end: &[u8]| {
        page.get(from..)?
            .windows(end.len())
            .position(|part| part == end)
            .map(|at| from + at + end.len())
    };
    let mut at = 0;
    loop {
        let rest = &page[at..];
        let next = if rest.first().is_some_and(u8::is_ascii_whitespace) {
            Some(at + 1)
        } else if rest.starts_with(b"<!--") {
            // `<!-->` is a whole comment, and `--!>` ends one too. One pass that stops at the first end: a search for
            // each of the two to the end of the file would take hours in a file full of short comments.
            (at + 2..page.len()).find_map(|from| {
                let rest = &page[from..];
                if rest.starts_with(b"-->") {
                    Some(from + 3)
                } else if from >= at + 4 && rest.starts_with(b"--!>") {
                    Some(from + 4)
                } else {
                    None
                }
            })
        } else if rest.starts_with(b"<?") {
            find(at, b">")
        } else {
            let doctype = rest
                .get(..9)
                .is_some_and(|start| start.eq_ignore_ascii_case(b"<!doctype"));
            return doctype.then(|| find(at, b">")).flatten().unwrap_or(0);
        };
        match next {
            Some(next) => at = next,
            None => return 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| {
                (
                    header::HeaderName::from_static(name),
                    header::HeaderValue::from_static(value),
                )
            })
            .collect()
    }

    #[test]
    fn the_policy_seals_the_page_off_and_opens_no_network() {
        let sandbox = CSP.split(';').next().unwrap();
        assert_eq!(
            sandbox,
            "sandbox allow-forms allow-scripts allow-pointer-lock"
        );
        for open in ["http:", "https:", "ws:", "wss:", "*", "allow-same-origin"] {
            assert!(!CSP.contains(open), "{open}");
        }
        // 'self' only says who may show the frame.
        assert_eq!(CSP.matches("'self'").count(), 1);
        assert!(CSP.contains("frame-ancestors 'self'"));
        for shut in ["default-src", "frame-src", "base-uri", "form-action"] {
            assert!(CSP.contains(&format!("{shut} 'none'")), "{shut}");
        }
        assert!(!PRELUDE.to_ascii_lowercase().contains("</script"));
    }

    #[test]
    fn the_prelude_runs_first_and_keeps_the_doctype_first() {
        let at = |page: &str| after_doctype(page.as_bytes());
        assert_eq!(at("<!DOCTYPE html><p>"), 15);
        assert_eq!(at(" \n<!-- a > b --><!doctype html>x"), 31);
        assert_eq!(at("<?xml version='1.0'?><!doctype html>x"), 36);
        for none in ["", "<p>", "text <!doctype html>", "<!-- open", "<!doctype"] {
            assert_eq!(at(none), 0, "{none}");
        }
        // Comments a browser ends sooner than it looks: the script behind them must not run ahead.
        for early in [
            "<!--><script>1</script><!-- --><!doctype html>",
            "<!---><script>1</script><!-- --><!doctype html>",
            "<!-- --!><script>1</script> --><!doctype html>",
        ] {
            assert_eq!(at(early), 0, "{early}");
        }
        assert_eq!(at("<!-- --!><!doctype html>x"), 24);
        // `<!--!>` is still open: the script is part of the comment.
        let open = "<!--!><script>1</script>--><!doctype html>";
        assert_eq!(at(open), open.len());
    }

    #[test]
    fn a_file_full_of_short_comments_is_read_in_one_pass() {
        let started = std::time::Instant::now();
        for comment in ["<!-->", "<!---->", "<!----!>"] {
            let mut page = comment.repeat(400_000 / comment.len()).into_bytes();
            assert_eq!(after_doctype(&page), 0, "{comment}");
            page.extend_from_slice(b"<!doctype html>");
            assert_eq!(after_doctype(&page), page.len(), "{comment}");
        }
        // A search to the end of the file for every comment takes minutes here.
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn every_text_encoding_ends_as_one_the_browser_is_told() {
        let page = |bytes: &[u8]| {
            let (charset, page) = with_prelude(bytes.to_vec());
            (charset, page)
        };
        let ends = |page: &[u8], end: &[u8]| page.ends_with(end);
        let (charset, out) = page("<!doctype html>ä".as_bytes());
        assert!(charset == "utf-8" && ends(&out, "</script>ä".as_bytes()));
        assert!(out.starts_with(b"<!doctype html><script>"));
        let (charset, out) = page(b"\xef\xbb\xbf<!doctype html>x");
        assert!(charset == "utf-8" && out.starts_with(b"<!doctype html><script>"));
        let (charset, out) = page(b"\xff\xfe\xe4\x00");
        assert!(charset == "utf-8" && ends(&out, "ä".as_bytes()));
        let (charset, out) = page(b"\xfe\xff\x00\xe4");
        assert!(charset == "utf-8" && ends(&out, "ä".as_bytes()));
        let (charset, out) = page(b"\xe4");
        assert!(charset == "windows-1252" && ends(&out, b"\xe4"));
    }

    #[test]
    fn only_a_frame_that_led_itself_away_is_turned_back() {
        let left = |dest, site| {
            left_its_frame(&headers(&[
                ("sec-fetch-dest", dest),
                ("sec-fetch-site", site),
            ]))
        };
        assert!(left("iframe", "cross-site") && left("iframe", "same-site"));
        assert!(!left("iframe", "same-origin")); // the preview itself, and a PDF
        assert!(!left("document", "cross-site")); // a link in a mail that opens OrbitBot
        assert!(!left("empty", "cross-site"));
        assert!(!left_its_frame(&HeaderMap::new()));
    }

    #[test]
    fn a_page_is_known_by_type_or_name() {
        assert!(is_page("a", "text/html; charset=utf-8"));
        assert!(is_page("Spiel.HTML", "text/plain") && is_page("a.htm", ""));
        assert!(!is_page("a.svg", "image/svg+xml") && !is_page("html", "text/plain"));
    }
}
