//! Where new mail comes from (ADR 29 D6/D18): the server polls the connected mail account
//! through Composio. No webhook. `MailSource` hides that, so the ingest never knows.
//!
//! The parameter names of the Composio tools are read at runtime from `GET /tools/{slug}` and
//! picked from candidate lists below; `tests/web/fixtures/composio-params.json` holds the same
//! names for the fake (a unit test keeps both in step). They are unverified against a real
//! mailbox: the live slug and parameter check is on the maintainer's list.

use super::store::MailTrigger;
use crate::error::ApiError;
use crate::runner::App;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How many of the newest mails one poll reads.
pub const POLL_LIMIT: u32 = 10;
/// What one poll reads instead when more new mails came than [`POLL_LIMIT`].
pub const CATCH_UP_LIMIT: u32 = 50;

pub const GMAIL_FETCH: &str = "GMAIL_FETCH_EMAILS";
pub const OUTLOOK_LIST: &str = "OUTLOOK_LIST_MESSAGES";
pub const GMAIL_REPLY: &str = "GMAIL_REPLY_TO_THREAD";
pub const OUTLOOK_REPLY: &str = "OUTLOOK_REPLY_EMAIL";

/// The argument that limits the number of mails: the first one the tool's schema has.
pub const LIMIT_NAMES: [&str; 4] = ["max_results", "top", "limit", "page_size"];
/// The argument that sorts the list (Outlook): newest first.
pub const ORDER_NAMES: [&str; 2] = ["orderby", "order_by"];
/// The argument that names the folder or label of the list.
pub const FOLDER_NAMES: [&str; 2] = ["folder", "folder_id"];
pub const LABEL_NAMES: [&str; 1] = ["label_ids"];
/// The arguments of the reply tools, as the schema names them.
pub const GMAIL_REPLY_ARGS: [&str; 3] = ["thread_id", "message_body", "recipient_email"];
pub const OUTLOOK_REPLY_ARGS: [&str; 2] = ["message_id", "comment"];

/// One mail as the ingest sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct MailItem {
    /// The toolkit's own id: Gmail's message id, Outlook's message id. The dedup key.
    pub key: String,
    pub thread_id: Option<String>,
    /// The RFC Message-ID header, when the tool gives it.
    pub header_id: Option<String>,
    /// The sender's address, lower case.
    pub from: String,
    pub subject: String,
    /// Plain text.
    pub body: String,
    /// When the mail was received (ms).
    pub received_at: i64,
    pub auto_submitted: bool,
    /// Where answers go when the sender names one other address, lower case.
    pub reply_to: Option<String>,
}

/// Why a poll failed; the trigger's status follows from it.
#[derive(Clone, Debug, PartialEq)]
pub enum MailErr {
    /// The account is gone, expired or the key is rejected: the user must connect again.
    Auth(String),
    /// The quota is used up (HTTP 429).
    Quota(String),
    /// Composio or the provider is down or slow.
    Upstream(String),
}

/// One list of mails.
#[derive(Debug, Default)]
pub struct Fetched {
    /// Oldest first.
    pub items: Vec<MailItem>,
    /// The list was full and even its oldest mail is newer than the cursor: there may be more.
    pub more: bool,
}

pub trait MailSource {
    /// The newest mails of the trigger's account (at most `CATCH_UP_LIMIT`). The caller drops
    /// what is not newer than the cursor.
    fn fetch_since(&self, trigger: &MailTrigger) -> Result<Fetched, MailErr>;
}

/// Polling through Composio's mail tools of the connected account.
pub struct ComposioPoll<'a>(pub &'a App);

impl MailSource for ComposioPoll<'_> {
    fn fetch_since(&self, trigger: &MailTrigger) -> Result<Fetched, MailErr> {
        let slug = match trigger.toolkit.as_str() {
            "gmail" => GMAIL_FETCH,
            "outlook" => OUTLOOK_LIST,
            other => return Err(MailErr::Upstream(format!("No mail tool for {other}"))),
        };
        let props = tool_properties(self.0, slug).map_err(classify)?;
        let limit_name = first_of(&props, &LIMIT_NAMES);
        let list = |limit: u32| -> Result<Fetched, MailErr> {
            let mut args = fetch_arguments(&trigger.toolkit, &props);
            if let Some(name) = &limit_name {
                args[name.as_str()] = json!(limit);
            }
            let result = self
                .0
                .execute_plugin(slug, &args, Some(&trigger.account_id))
                .map_err(classify)?;
            if result["successful"] == false {
                let text = result["error"].as_str().unwrap_or("The mail tool failed");
                return Err(classify_text(text));
            }
            let full = find_list(&result["data"], 3).is_some_and(|l| l.len() >= limit as usize);
            let mut items = parse_items(&trigger.toolkit, &result["data"]);
            items.sort_by_key(|item| item.received_at);
            let more = full
                && items
                    .first()
                    .is_some_and(|item| item.received_at > trigger.cursor);
            Ok(Fetched { items, more })
        };
        let newest = list(POLL_LIMIT)?;
        if newest.more && limit_name.is_some() {
            // A failed catch-up must not lose the mails at hand: `more` stays set, so the
            // chat says that older ones may have been skipped, and the cursor moves on.
            return Ok(list(CATCH_UP_LIMIT).unwrap_or_else(|error| {
                warn!(
                    "mail",
                    "Could not read more than the newest mails: {error:?}"
                );
                newest
            }));
        }
        Ok(newest)
    }
}

/// The names a tool's schema has, cached for an hour.
fn tool_properties(app: &App, slug: &str) -> Result<Vec<String>, ApiError> {
    type Cache = Mutex<HashMap<String, (Instant, Vec<String>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    let key = format!("{}|{slug}", app.cfg.composio_url);
    if let Some((at, names)) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(3600))
    {
        let _ = at;
        return Ok(names.clone());
    }
    let names = app.composio_tool_properties(slug)?;
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, (Instant::now(), names.clone()));
    Ok(names)
}

fn first_of(props: &[String], candidates: &[&str]) -> Option<String> {
    candidates
        .iter()
        .find(|name| props.iter().any(|p| p == *name))
        .map(|name| (*name).to_string())
}

/// The arguments of one list call, named after what the tool's schema has.
pub fn fetch_arguments(toolkit: &str, props: &[String]) -> Value {
    let mut args = json!({});
    if let Some(name) = first_of(props, &LIMIT_NAMES) {
        args[name] = json!(POLL_LIMIT);
    }
    if toolkit == "outlook" {
        if let Some(name) = first_of(props, &ORDER_NAMES) {
            args[name] = json!(["receivedDateTime desc"]);
        }
        if let Some(name) = first_of(props, &FOLDER_NAMES) {
            args[name] = json!("inbox");
        }
    } else if let Some(name) = first_of(props, &LABEL_NAMES) {
        args[name] = json!(["INBOX"]);
    }
    args
}

/// What a failed Composio call means for the trigger.
pub fn classify(error: ApiError) -> MailErr {
    match error.code {
        "composio_key_rejected" | "composio_key_missing" => MailErr::Auth(error.error),
        "upstream_rate_limited" => MailErr::Quota(error.error),
        _ => classify_text(&error.error),
    }
}

fn classify_text(text: &str) -> MailErr {
    let lower = text.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let text = text.chars().take(300).collect::<String>();
    if says(&[
        "does not belong to the installation",
        "not active",
        "account is unavailable",
        "expired",
        "revoked",
        "unauthorized",
        "invalid_grant",
    ]) {
        MailErr::Auth(text)
    } else if says(&["quota", "rate limit", "too many requests"]) {
        MailErr::Quota(text)
    } else {
        MailErr::Upstream(text)
    }
}

/// The list of mails inside a tool's `data`: the first array of objects, at most three levels in.
pub(crate) fn find_list(value: &Value, depth: u32) -> Option<&Vec<Value>> {
    if let Some(list) = value.as_array() {
        return Some(list);
    }
    if depth == 0 {
        return None;
    }
    let object = value.as_object()?;
    for key in [
        "messages",
        "value",
        "emails",
        "items",
        "response_data",
        "data",
    ] {
        if let Some(list) = object.get(key).and_then(|v| find_list(v, depth - 1)) {
            return Some(list);
        }
    }
    object.values().find_map(|v| find_list(v, depth - 1))
}

fn text_of(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value[*key].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// The address inside "Name <a@example.com>", lower case.
pub fn address_of(from: &str) -> String {
    let inner = match (from.rfind('<'), from.rfind('>')) {
        (Some(a), Some(b)) if a < b => &from[a + 1..b],
        _ => from,
    };
    inner.trim().trim_matches('"').to_lowercase()
}

/// A time as milliseconds: RFC 3339, an e-mail date or a number (seconds or milliseconds).
pub fn parse_time(value: &Value) -> Option<i64> {
    // Not a time: infinite, not a number, or out of range (no overflow on the provider's data).
    let from_number = |n: f64| {
        if !n.is_finite() {
            return None;
        }
        let n = n as i64;
        if n > 100_000_000_000 {
            Some(n)
        } else {
            n.checked_mul(1000)
        }
    };
    match value {
        Value::Number(n) => n.as_f64().and_then(from_number),
        Value::String(s) => {
            let s = s.trim();
            chrono::DateTime::parse_from_rfc3339(s)
                .or_else(|_| chrono::DateTime::parse_from_rfc2822(s))
                .map(|t| t.timestamp_millis())
                .ok()
                .or_else(|| s.parse::<f64>().ok().and_then(from_number))
                .or_else(|| {
                    // Outlook without a zone is UTC.
                    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
                        .ok()
                        .map(|t| t.and_utc().timestamp_millis())
                })
        }
        _ => None,
    }
}

/// Every value of a mail header (any case) that the list tool gives.
fn header_values(item: &Value, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(headers) = item["headers"].as_object() {
        found.extend(
            headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                .filter_map(|(_, v)| v.as_str().map(String::from)),
        );
    }
    // Gmail's list tool keeps the headers under `payload.headers`.
    let lists = [
        &item["headers"],
        &item["internetMessageHeaders"],
        &item["message_headers"],
        &item["payload"]["headers"],
    ];
    for list in lists {
        found.extend(
            list.as_array()
                .into_iter()
                .flatten()
                .filter(|h| {
                    text_of(h, &["name", "Name"]).is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .filter_map(|h| text_of(h, &["value", "Value"])),
        );
    }
    found
}

fn auto_submitted(item: &Value) -> bool {
    header_values(item, "auto-submitted").iter().any(|value| {
        let value = value.trim().to_lowercase();
        !value.is_empty() && value != "no"
    })
}

/// The one address the sender wants answers at (`Reply-To`). None: there is no such header, or
/// it names several addresses or none that is valid.
fn reply_to(item: &Value) -> Option<String> {
    let mut values = header_values(item, "reply-to");
    values.dedup();
    let [value] = values.as_slice() else {
        return None;
    };
    // A comma in a quoted name ("Muster, Max") separates nothing.
    let mut quoted = false;
    let several = value.chars().any(|c| {
        quoted ^= c == '"';
        !quoted && matches!(c, ',' | ';')
    });
    let address = address_of(value);
    let valid = address.split_once('@').is_some_and(|(name, domain)| {
        !name.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !domain.contains('@')
    }) && !address
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"'));
    (valid && !several && address.len() <= 300).then_some(address)
}

/// Mails in the shape of Gmail's or Outlook's list tool. Items without an id are skipped.
pub fn parse_items(toolkit: &str, data: &Value) -> Vec<MailItem> {
    let Some(list) = find_list(data, 3) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let key = text_of(item, &["messageId", "message_id", "id"])?;
            let (from, thread, body, received) = if toolkit == "outlook" {
                let from = item["from"]["emailAddress"]["address"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| text_of(item, &["sender", "from"]))
                    .unwrap_or_default();
                let html = item["body"]["contentType"]
                    .as_str()
                    .is_some_and(|k| k.eq_ignore_ascii_case("html"));
                let content = item["body"]["content"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| text_of(item, &["bodyPreview"]))
                    .unwrap_or_default();
                (
                    from,
                    text_of(item, &["conversationId", "conversation_id", "threadId"]),
                    if html {
                        html_to_text(&content)
                    } else {
                        content
                    },
                    parse_time(&item["receivedDateTime"]),
                )
            } else {
                let content = text_of(item, &["messageText", "body", "snippet", "preview"])
                    .unwrap_or_default();
                let html = content.contains("</") || content.contains("<br");
                (
                    text_of(item, &["sender", "from"]).unwrap_or_default(),
                    text_of(item, &["threadId", "thread_id"]),
                    if html {
                        html_to_text(&content)
                    } else {
                        content
                    },
                    ["messageTimestamp", "internalDate", "date"]
                        .iter()
                        .find_map(|k| parse_time(&item[*k])),
                )
            };
            Some(MailItem {
                key,
                thread_id: thread,
                header_id: text_of(item, &["internetMessageId", "header_message_id"]),
                from: address_of(&from),
                subject: text_of(item, &["subject"]).unwrap_or_default(),
                body,
                received_at: received.unwrap_or_else(crate::db::now),
                auto_submitted: auto_submitted(item),
                reply_to: reply_to(item),
            })
        })
        .collect()
}

/// HTML to plain text: scripts and styles go, line breaks stay, tags go, entities are decoded.
pub fn html_to_text(html: &str) -> String {
    // ASCII only: the byte offsets of `lower` must be those of `html` (a full lower case
    // changes the length of letters like "İ" and the slices would cut inside a letter).
    let lower = html.to_ascii_lowercase();
    let mut cleaned = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        let rest = &lower[i..];
        let skipped = ["script", "style"].iter().find_map(|tag| {
            rest.starts_with(&format!("<{tag}")).then(|| {
                rest.find(&format!("</{tag}>"))
                    .map_or(rest.len(), |end| end + tag.len() + 3)
            })
        });
        if let Some(len) = skipped {
            i += len;
            continue;
        }
        let ch = html[i..].chars().next().expect("inside the text");
        cleaned.push(ch);
        i += ch.len_utf8();
    }
    let mut out = String::with_capacity(cleaned.len());
    let mut rest = cleaned.as_str();
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_lowercase();
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("");
        if matches!(name, "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3") {
            out.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<&str> = decoded.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gmail_headers_under_payload_mark_an_auto_reply() {
        let auto =
            json!({"payload": {"headers": [{"name": "Auto-Submitted", "value": "auto-replied"}]}});
        let human = json!({"payload": {"headers": [{"name": "Auto-Submitted", "value": "no"}]}});
        assert!(auto_submitted(&auto));
        assert!(!auto_submitted(&human));
    }

    #[test]
    fn gmail_and_outlook_lists_are_read() {
        let gmail = json!({"messages": [{
            "messageId": "g1", "threadId": "t1", "sender": "Anna <Anna@example.com>", "subject": "Hi",
            "messageText": "Text", "messageTimestamp": "2026-12-09T08:00:00Z"
        }]});
        let items = parse_items("gmail", &gmail);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].from, "anna@example.com");
        assert_eq!(items[0].thread_id.as_deref(), Some("t1"));
        assert_eq!(items[0].received_at, 1_796_803_200_000);
        let outlook = json!({"value": [{
            "id": "o1", "conversationId": "c1", "subject": "Hallo",
            "body": {"contentType": "html", "content": "<p>Guten&nbsp;Tag</p><script>x()</script>"},
            "receivedDateTime": "2026-12-09T08:00:00Z", "from": {"emailAddress": {"address": "B@example.com"}},
            "internetMessageHeaders": [{"name": "Auto-Submitted", "value": "auto-generated"}]
        }]});
        let items = parse_items("outlook", &outlook);
        assert_eq!(items[0].body, "Guten Tag");
        assert_eq!(items[0].from, "b@example.com");
        assert!(items[0].auto_submitted);
        assert!(parse_items("gmail", &json!({"messages": [{"subject": "no id"}]})).is_empty());
        assert!(parse_items("gmail", &json!({})).is_empty());
    }

    #[test]
    fn times_come_as_text_or_numbers() {
        assert_eq!(parse_time(&json!(1_796_803_200)), Some(1_796_803_200_000));
        assert_eq!(
            parse_time(&json!(1_796_803_200_000_i64)),
            Some(1_796_803_200_000)
        );
        assert_eq!(parse_time(&json!("1796803200000")), Some(1_796_803_200_000));
        assert_eq!(
            parse_time(&json!("Wed, 9 Dec 2026 08:00:00 +0000")),
            Some(1_796_803_200_000)
        );
        assert_eq!(
            parse_time(&json!("2026-12-09T08:00:00.0000000")),
            Some(1_796_803_200_000)
        );
        assert_eq!(parse_time(&json!("gestern")), None);
    }

    #[test]
    fn arguments_are_named_after_the_schema() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let gmail = fetch_arguments("gmail", &names(&["query", "max_results", "label_ids"]));
        assert_eq!(gmail, json!({"max_results": 10, "label_ids": ["INBOX"]}));
        let outlook = fetch_arguments("outlook", &names(&["folder", "top", "orderby"]));
        assert_eq!(
            outlook,
            json!({"top": 10, "orderby": ["receivedDateTime desc"], "folder": "inbox"})
        );
        assert_eq!(
            fetch_arguments("gmail", &names(&["limit"])),
            json!({"limit": 10})
        );
        assert_eq!(fetch_arguments("gmail", &[]), json!({}));
    }

    #[test]
    fn the_names_match_the_fake_composio_fixture() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../tests/web/fixtures/composio-params.json"
        ))
        .unwrap();
        let has = |slug: &str, name: &str| fixture["tools"][slug]["properties"][name].is_string();
        assert!(has(GMAIL_FETCH, "max_results") && has(GMAIL_FETCH, "label_ids"));
        assert!(has(OUTLOOK_LIST, "top") && has(OUTLOOK_LIST, "orderby"));
        for name in GMAIL_REPLY_ARGS {
            assert!(has(GMAIL_REPLY, name), "{name}");
        }
        for name in OUTLOOK_REPLY_ARGS {
            assert!(has(OUTLOOK_REPLY, name), "{name}");
        }
    }

    #[test]
    fn errors_are_sorted_by_what_the_user_can_do() {
        let lost = ApiError::bad(
            "bad_request",
            "This connected account does not belong to the installation",
        );
        assert!(matches!(classify(lost), MailErr::Auth(_)));
        let key = ApiError::upstream("composio_key_rejected", "HTTP 401");
        assert!(matches!(classify(key), MailErr::Auth(_)));
        let quota = ApiError::upstream("upstream_rate_limited", "HTTP 429");
        assert!(matches!(classify(quota), MailErr::Quota(_)));
        let down = ApiError::upstream("composio_unreachable", "HTTP 502");
        assert!(matches!(classify(down), MailErr::Upstream(_)));
        assert!(matches!(
            classify_text("Monthly quota exceeded"),
            MailErr::Quota(_)
        ));
    }

    #[test]
    fn html_with_letters_that_change_length_in_lower_case_is_read() {
        // "İ" is 2 bytes but 3 in lower case, the Kelvin sign 3 bytes but 1: a sender's name
        // like that must not crash the poll (it would then fail on every poll again).
        assert_eq!(
            html_to_text("<p>İä</p><SCRIPT>x()</SCRIPT><b>Grüße</b>"),
            "İä\nGrüße"
        );
        assert_eq!(
            html_to_text("<div>\u{212A}ö</div><style>p{}</style>ok"),
            "\u{212A}ö\nok"
        );
        assert_eq!(html_to_text("İİİİ<script>x</script>z"), "İİİİz");
    }

    #[test]
    fn absurd_times_do_not_overflow() {
        assert_eq!(parse_time(&json!("-1e20")), None);
        assert_eq!(parse_time(&json!(-1e300)), None);
        assert_eq!(parse_time(&json!("inf")), None);
        assert_eq!(parse_time(&json!("NaN")), None);
    }

    #[test]
    fn html_becomes_text() {
        assert_eq!(
            html_to_text("<div>Hallo<br>Welt</div><style>p{}</style><p>a &amp; b</p>"),
            "Hallo\nWelt\n\na & b"
        );
        assert_eq!(address_of("\"Anna B\" <a@example.com>"), "a@example.com");
        assert_eq!(address_of("a@example.com"), "a@example.com");
    }
}
