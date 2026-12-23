use serde_json::Value;

use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ascii_word, ask, clip, contains_any,
    js_string, number_string, word_tails,
};

const NAME_RULES: &[(RiskReason, &[&str])] = &[
    (
        Delete,
        &[
            "delete",
            "remove",
            "destroy",
            "drop",
            "wipe",
            "purge",
            "erase",
            "empty_trash",
        ],
    ),
    (
        Money,
        &[
            "pay",
            "purchase",
            "buy",
            "checkout",
            "order",
            "subscribe",
            "transfer",
            "charge",
            "refund",
            "invoice_send",
            "donate",
            "withdraw",
            "topup",
            "top_up",
        ],
    ),
    (
        Publish,
        &[
            "publish",
            "post",
            "tweet",
            "deploy",
            "release",
            "share_public",
            "make_public",
            "go_live",
        ],
    ),
    (
        Message,
        &[
            "send", "reply", "forward", "message", "comment", "invite", "email", "dm", "notify",
            "respond",
        ],
    ),
    (
        Credentials,
        &["secret", "token", "credential", "api_key", "password"],
    ),
];
/// Money as a thing, not an action: `STRIPE_CREATE_PAYMENT_INTENT`. Unlike the verbs above, one
/// of these at the start of a name (`payment_get`) does not make the call an action.
const MONEY_NOUNS: &[&str] = &[
    "payment",
    "payments",
    "payout",
    "payouts",
    "subscription",
    "subscriptions",
    "refunds",
    "charges",
    "purchases",
    "orders",
    "transfers",
    "donation",
    "donations",
    "withdrawal",
    "withdrawals",
];
const READ_VERBS: &[&str] = &[
    "get", "list", "search", "read", "fetch", "find", "query", "view", "lookup", "describe",
    "count", "retrieve", "show",
];
/// Calls that only work with an amount and move nothing.
const CALCULATE_VERBS: &[&str] = &[
    "calculate",
    "compute",
    "estimate",
    "preview",
    "simulate",
    "validate",
    "compare",
    "format",
];
/// Verbs that only organise a message (move, flag, label…). With one of these and no
/// sending verb, a name such as `OUTLOOK_MOVE_MESSAGE` is not a message in the user's name.
const ORGANISE_VERBS: &[&str] = &[
    "move", "mark", "flag", "label", "archive", "copy", "download", "update", "draft",
];
const SENDING_VERBS: &[&str] = &[
    "send", "reply", "forward", "respond", "invite", "notify", "dm",
];
/// Argument names that hold an address, written like `normal_key` writes them, best one first.
/// The approval rules, the draft card and its delivery all use these lists.
pub const TO_KEYS: &[&str] = &[
    "to",
    "recipients",
    "recipient",
    "email",
    "emails",
    "recipientemail",
    "recipientemails",
    "toemail",
    "toemails",
    "toaddress",
    "toaddresses",
    "torecipients",
    "tonumber",
    "tophonenumber",
    "touser",
    "touserid",
    "emailaddress",
    "emailaddresses",
    "recipientaddress",
    "recipientid",
    "recipientids",
    "extrarecipients",
    "additionalrecipients",
    "channel",
    "channelid",
    "channelname",
    "chatid",
    "phone",
    "phonenumber",
    "user",
    "users",
    "userids",
    "attendees",
    "invitees",
];
pub const CC_KEYS: &[&str] = &[
    "cc",
    "ccemail",
    "ccemails",
    "ccaddress",
    "ccaddresses",
    "ccrecipients",
];
pub const BCC_KEYS: &[&str] = &[
    "bcc",
    "bccemail",
    "bccemails",
    "bccaddress",
    "bccaddresses",
    "bccrecipients",
];
pub const SUBJECT_KEYS: &[&str] = &["subject", "title", "betreff"];
pub const BODY_KEYS: &[&str] = &[
    "body",
    "text",
    "message",
    "content",
    "draft",
    "messagebody",
    "markdowntext",
    "htmlbody",
    "comment",
];
const AMOUNT_KEYS: &[&str] = &["amount", "price", "total", "betrag", "sum", "cost", "preis"];

/// `toRecipients`, `to_recipients` and `To-Recipients` are the same argument.
fn normal_key(key: &str) -> String {
    key.to_lowercase().replace(['_', '-', ' '], "")
}

/// The first argument of `input` that is one of `keys` and holds a value `usable` accepts.
pub fn argument_key<'a>(
    input: &'a Value,
    keys: &[&str],
    usable: impl Fn(&Value) -> bool,
) -> Option<&'a str> {
    let object = input.as_object()?;
    keys.iter().find_map(|key| {
        object
            .iter()
            .find(|(name, value)| normal_key(name) == *key && usable(value))
            .map(|(name, _)| name.as_str())
    })
}

/// The words of a tool name: `sendPayment` and `SEND_PAYMENT` are the same.
fn name_words(name: &str) -> Vec<String> {
    let mut separated = String::new();
    let mut previous = ' ';
    for ch in name.chars() {
        if (previous.is_ascii_lowercase() || previous.is_ascii_digit()) && ch.is_ascii_uppercase() {
            separated.push('_');
        }
        separated.push(ch);
        previous = ch;
    }
    separated
        .to_lowercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every reason the tool's name gives, the worst first, and whether an amount in its arguments
/// can move money.
fn name_reason(words: &[String]) -> (Vec<RiskReason>, bool) {
    let parts: Vec<&str> = words.iter().map(String::as_str).collect();
    // Composio names start with the toolkit (`OUTLOOK_GET_MESSAGE`), so a read verb may
    // also come second, unless the first word is itself an action such as `send`.
    let read_at = |index: usize| {
        parts
            .get(index)
            .is_some_and(|verb| READ_VERBS.contains(verb))
    };
    let action_first = parts.first().is_some_and(|first| {
        NAME_RULES
            .iter()
            .any(|(_, patterns)| patterns.contains(first))
    });
    let noun_first = parts
        .first()
        .is_some_and(|first| MONEY_NOUNS.contains(first));
    let read = read_at(0) || (read_at(1) && (noun_first || (parts.len() > 2 && !action_first)));
    let organise_only = parts.iter().any(|part| ORGANISE_VERBS.contains(part))
        && !parts.iter().any(|part| SENDING_VERBS.contains(part));
    let joined = format!("_{}_", parts.join("_"));
    let mut reasons: Vec<RiskReason> = NAME_RULES
        .iter()
        .filter_map(|(reason, patterns)| {
            ((!read || *reason == Credentials)
                && !(organise_only && *reason == Message)
                && (patterns
                    .iter()
                    .any(|pattern| joined.contains(&format!("_{pattern}_")))
                    || *reason == Money && parts.iter().any(|part| MONEY_NOUNS.contains(part))))
            .then_some(*reason)
        })
        .collect();
    reasons.sort_by_key(|reason| reason.rank());
    let only_calculates = parts
        .iter()
        .any(|part| READ_VERBS.contains(part) || CALCULATE_VERBS.contains(part))
        || parts.contains(&"convert") && parts.contains(&"currency");
    (reasons, !only_calculates)
}

/// Whether an argument is called amount (`amount`, `unit_amount`, `betrag`) and holds one.
fn has_amount(input: &Value) -> bool {
    match input {
        Value::Object(object) => object.iter().any(|(key, value)| {
            let words = name_words(key);
            let named = words
                .iter()
                .any(|word| matches!(word.as_str(), "amount" | "betrag"));
            // The user's own table or page: a column called "Betrag" moves no money.
            let table = words.last().is_some_and(|word| {
                matches!(
                    word.as_str(),
                    "properties" | "fields" | "values" | "records" | "rows" | "cells"
                )
            });
            named
                && (value.is_object() || js_string(value).contains(|ch: char| ch.is_ascii_digit()))
                || !table && has_amount(value)
        }),
        Value::Array(items) => items.iter().any(has_amount),
        _ => false,
    }
}

/// Words that make a calendar tool a write. A name with one of them keeps the class it had
/// before the calendar reason (`GOOGLECALENDAR_CREATE_EVENT`, `..._QUICK_ADD`).
const CALENDAR_WRITE_WORDS: &[&str] = &[
    "create", "update", "patch", "delete", "remove", "insert", "move", "quick", "add", "send",
    "invite", "respond", "accept", "decline", "cancel", "clear", "import", "watch", "stop",
];

/// A read of the user's calendar (D26): a Composio `*CALENDAR*` tool that lists, gets, finds or
/// views, plus `OUTLOOK_LIST_EVENTS` and `OUTLOOK_GET_CALENDAR_VIEW`.
fn reads_calendar(name: &str, words: &[String]) -> bool {
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    if has(CALENDAR_WRITE_WORDS) {
        return false;
    }
    let upper = name.to_uppercase();
    if upper == "OUTLOOK_LIST_EVENTS" || upper == "OUTLOOK_GET_CALENDAR_VIEW" {
        return true;
    }
    if !upper.contains("CALENDAR") {
        return false;
    }
    // These read no events: the clock, the colour palette and the settings.
    if upper.contains("CURRENT_DATE_TIME") || has(&["colors", "settings"]) {
        return false;
    }
    has(&[
        "list", "get", "find", "view", "events", "search", "free", "busy",
    ])
}

const PRIVATE_WORDS: &[&str] = &["private", "draft", "preview", "unlisted", "staging"];

/// A tool whose name says it publishes only privately (`save_version_and_deploy_private`).
fn names_private(words: &[String]) -> bool {
    words
        .iter()
        .any(|word| PRIVATE_WORDS.contains(&word.as_str()))
}

/// Words that make a publication public, whatever else the name says: `PUBLISH_DRAFT_RELEASE`
/// and `deploy_staging_to_production` publish.
const PUBLIC_WORDS: &[&str] = &[
    "publish",
    "published",
    "publishing",
    "release",
    "releases",
    "production",
    "prod",
    "live",
    "public",
    "promote",
    "go",
];
/// Words of a tool that writes to people: never lifted, whatever else the name says.
const WRITING_WORDS: &[&str] = &[
    "send", "reply", "forward", "message", "messages", "email", "mail", "dm", "post", "tweet",
    "comment", "notify", "invite", "respond", "chat",
];

/// A deploy tool whose own name says its action is private (`save_version_and_deploy_private`,
/// `deploy_preview`). Only the name counts, never an argument the Orbi sets; a name that also says
/// publish, release, production, live or public publishes publicly.
fn private_publish(words: &[String]) -> bool {
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    names_private(words) && !has(PUBLIC_WORDS) && !has(WRITING_WORDS)
}

pub(super) fn classify(tool: &str, server: &str, name: &str, input: &Value) -> Risk {
    // The kind is the tool name, which an outside server chose: it can never carry the mark of a
    // private publication.
    let tool = tool.replace('|', "_");
    let tool = tool.as_str();
    let words = name_words(name);
    let (mut named, moves_money) = name_reason(&words);
    // An amount turns anything that is no plain read into a payment, a deletion with one too.
    if moves_money
        && has_amount(input)
        && named
            .iter()
            .all(|reason| matches!(reason, Message | Publish | Credentials | Delete))
    {
        named.insert(0, Money);
    }
    // A calendar read only replaces "free" (D26): a tool whose name already says send, hand out
    // a token or pay keeps its stricter reason, so "Immer erlauben" for Kalender never covers it.
    if named.is_empty() && reads_calendar(name, &words) {
        return ask(
            Calendar,
            tool,
            "Liest deinen Kalender",
            None,
            vec![ActionPart::new(Calendar, vec![])],
        );
    }
    let Some(&top) = named.first() else {
        return Risk::Free;
    };
    let mut reason = top;
    if reason == Publish
        && [
            "slack", "teams", "discord", "telegram", "whatsapp", "gmail", "outlook",
        ]
        .iter()
        .any(|communication| {
            // Composio tools all come from the server "composio"; the app is in the name.
            server.to_lowercase().contains(communication)
                || words.iter().any(|word| word.contains(communication))
        })
        && ["message", "chat", "dm", "send", "reply"]
            .iter()
            .any(|action| name.to_lowercase().contains(action))
    {
        reason = Message;
    }
    // A private deploy asks nobody by default, but stays a publication for the rules.
    let private = reason == Publish && private_publish(&words);
    let mut recipients = vec![];
    if matches!(reason, Message | Money) {
        collect_recipients(input, &mut recipients);
    }
    // A payment that also sends something (a reminder, a payout to somebody) has both parts.
    let sends = reason == Message
        || reason == Money
            && (!recipients.is_empty()
                || words
                    .iter()
                    .any(|word| SENDING_VERBS.contains(&word.as_str())));
    let to = if recipients.is_empty() {
        String::new()
    } else {
        let safe: Vec<_> = recipients
            .iter()
            .map(|value| {
                if looks_like_secret(value) {
                    HIDDEN
                } else {
                    value
                }
            })
            .collect();
        format!(" an {}", safe.join(", "))
    };
    // Plain words for the user: the server and tool name never show (the kind keeps them for rules).
    let text = match reason {
        Money => "Gibt Geld aus",
        Publish => "Veröffentlicht etwas öffentlich im Netz",
        Message => "Sendet eine Nachricht in deinem Namen",
        Delete => "Löscht etwas endgültig",
        Credentials => "Nutzt Zugangsdaten",
        System => "Ändert etwas am System",
        Permanent => "Ändert etwas dauerhaft",
        Calendar => "Liest deinen Kalender",
        Private => "Liest private Daten",
    };
    let mut parts = Vec::new();
    if reason == Money {
        parts.push(ActionPart::new(Money, amounts(input)));
    }
    if sends {
        // No recognised recipient: one target nothing can name, so the user's words never
        // cover it and a card comes.
        let targets = if recipients.is_empty() {
            vec![vec![]]
        } else {
            recipients.into_iter().map(|one| vec![one]).collect()
        };
        parts.push(ActionPart::new(Message, targets));
    }
    if parts.is_empty() {
        parts.push(ActionPart::new(reason, vec![]));
    }
    // Every other reason the name gives is a part too: an "Erst fragen" rule matches any of them.
    for other in named.iter().skip(1) {
        if !parts.iter().any(|part| part.reason == *other) {
            parts.push(ActionPart::new(*other, vec![]));
        }
    }
    // A deletion or publication that names no target of its own is named by the tool: the user's
    // words must say what it does ("delete a repository secret"), not just contain "delete".
    for part in &mut parts {
        if part.targets.is_empty() && matches!(part.reason, Delete | Publish) {
            // Composio names start with the toolkit (`GITHUB_DELETE_…`): the rest is also a name.
            let mut names = vec![name.to_string(), words.join(" "), words.join("_")];
            if words.len() > 2 {
                names.push(words[1..].join(" "));
            }
            part.targets = vec![names];
        }
    }
    let kind = if private {
        format!("{tool}{PRIVATE_MARK}")
    } else {
        tool.to_string()
    };
    ask(
        reason,
        kind,
        format!("{text}{to}"),
        approval_detail(reason, input),
        parts,
    )
}

fn values(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
}

/// Every address in the arguments, at any depth: the values of address arguments, and anything
/// that looks like an email address in an argument that is not the subject or the text.
fn collect_recipients(input: &Value, found: &mut Vec<String>) {
    let object = match input {
        Value::Object(object) => object,
        Value::Array(items) => {
            return items
                .iter()
                .for_each(|item| collect_recipients(item, found));
        }
        Value::String(text) => {
            return found.extend(
                text.split(|ch: char| ch.is_whitespace() || ",;<>\"'".contains(ch))
                    .filter(|word| {
                        word.split_once('@')
                            .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty())
                    })
                    .map(str::to_owned),
            );
        }
        _ => return,
    };
    for (key, value) in object {
        let key = normal_key(key);
        let key = key.as_str();
        if [TO_KEYS, CC_KEYS, BCC_KEYS]
            .iter()
            .any(|keys| keys.contains(&key))
        {
            for value in values(value) {
                if value.is_string() || value.is_number() {
                    found.extend(
                        js_string(value)
                            .split([',', ';'])
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(str::to_owned),
                    );
                } else {
                    collect_recipients(value, found);
                }
            }
        } else if !value.is_string() || !(SUBJECT_KEYS.contains(&key) || BODY_KEYS.contains(&key)) {
            collect_recipients(value, found);
        }
    }
}

fn amounts(input: &Value) -> Vec<Vec<String>> {
    let Some(object) = input.as_object() else {
        return vec![];
    };
    object
        .iter()
        .filter_map(|(key, value)| {
            let key = key.to_lowercase();
            if !contains_any(&key, AMOUNT_KEYS) && !key.contains("value") {
                return None;
            }
            let number = value
                .as_f64()
                .or_else(|| {
                    let text = value.as_str()?.trim();
                    let (whole, fraction) = text
                        .split_once(['.', ','])
                        .map_or((text, None), |(whole, fraction)| (whole, Some(fraction)));
                    let digits =
                        |part: &str| !part.is_empty() && part.bytes().all(|ch| ch.is_ascii_digit());
                    if digits(whole) && fraction.is_none_or(digits) {
                        text.replace(',', ".").parse::<f64>().ok()
                    } else {
                        None
                    }
                })
                .filter(|number| number.is_finite())?;
            let dot = number_string(number);
            let fixed = if number.abs() >= 1e21 {
                dot.clone()
            } else if (number * 8.0).abs() % 2.0 == 1.0 {
                // JS rounds an exact half cent away from zero.
                format!("{:.2}", (number * 100.0).round() / 100.0)
            } else {
                format!("{:.2}", if number == 0.0 { 0.0 } else { number })
            };
            let mut spellings = Vec::new();
            for value in [
                dot.clone(),
                dot.replace('.', ","),
                fixed.clone(),
                fixed.replace('.', ","),
            ] {
                if !spellings.contains(&value) {
                    spellings.push(value);
                }
            }
            Some(spellings)
        })
        .collect()
}

const SECRET_DETAIL: &str =
    "Zugangsdaten werden nicht angezeigt. Prüfe, welchem Dienst du den Zugriff erlaubst.";
const HIDDEN: &str = "[Inhalt enthält möglicherweise Zugangsdaten und wird nicht angezeigt]";
const MESSAGE_FIELDS: &[(&str, &[&str])] = &[
    ("Empfänger", TO_KEYS),
    ("CC", CC_KEYS),
    ("BCC", BCC_KEYS),
    ("Betreff", SUBJECT_KEYS),
    ("Entwurf", BODY_KEYS),
];
const PAYMENT_FIELDS: &[(&str, &[&str])] = &[
    ("Betrag", AMOUNT_KEYS),
    ("Währung", &["currency", "waehrung", "währung"]),
];

fn approval_detail(reason: RiskReason, args: &Value) -> Option<String> {
    let (fields, required) = match reason {
        Credentials => return Some(SECRET_DETAIL.into()),
        Message => (MESSAGE_FIELDS, "Entwurf"),
        Money => (PAYMENT_FIELDS, "Betrag"),
        _ => return None,
    };
    let mut found = vec![Vec::new(); fields.len()];
    visit_fields(args, 0, fields, &mut found);
    let mut lines = Vec::new();
    let mut missing = true;
    for ((label, _), values) in fields.iter().zip(found) {
        if !values.is_empty() {
            missing &= *label != required;
            lines.push(format!("{label}: {}", values.join(", ")));
        }
    }
    if missing {
        lines.push(format!(
            "{required} konnte nicht automatisch erkannt werden."
        ));
    }
    Some(lines.join("\n"))
}

fn visit_fields(
    value: &Value,
    depth: usize,
    fields: &[(&str, &[&str])],
    found: &mut [Vec<String>],
) {
    if depth > 5 {
        return;
    }
    match value {
        Value::Object(object) => {
            for (key, item) in object {
                let key = key.to_lowercase();
                if contains_any(
                    &key,
                    &["secret", "password", "passwort", "token", "credential"],
                ) || key.match_indices("api").any(|(at, _)| {
                    let tail = &key[at + 3..];
                    tail.starts_with("key")
                        || tail.chars().next().is_some_and(|ch| {
                            !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
                                && tail[ch.len_utf8()..].starts_with("key")
                        })
                }) {
                    continue;
                }
                if let Some(index) = fields
                    .iter()
                    .position(|(_, keys)| keys.contains(&normal_key(&key).as_str()))
                {
                    for value in values(item)
                        .iter()
                        .filter(|value| value.is_string() || value.is_number())
                    {
                        let text = js_string(value);
                        let text = text.trim();
                        if text.is_empty() {
                            continue;
                        }
                        let entries = &mut found[index];
                        match entries.len() {
                            0..10 => entries.push(if looks_like_secret(text) {
                                HIDDEN.into()
                            } else {
                                clip(text, 4000, 4000, "… [gekürzt]")
                            }),
                            10 => entries.push("[weitere Angaben nicht angezeigt]".into()),
                            _ => break,
                        }
                    }
                }
                visit_fields(item, depth + 1, fields, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                visit_fields(item, depth + 1, fields, found);
            }
        }
        _ => {}
    }
}

pub(super) fn looks_like_secret(text: &str) -> bool {
    let long = |text: &str, min, pred: fn(char) -> bool| {
        text.chars().take_while(|&ch| pred(ch)).take(min).count() == min
    };
    let prefixed = |prefix, min, pred| word_tails(text, prefix).any(|tail| long(tail, min, pred));
    if prefixed("sk-", 16, |ch| {
        ch.is_ascii_alphanumeric() || "_-".contains(ch)
    }) || ["ghp_", "gho_", "ghs_", "github_pat_"]
        .iter()
        .any(|prefix| prefixed(prefix, 16, ascii_word))
        || word_tails(text, "xox").any(|tail| {
            tail.chars().next().is_some_and(|ch| "abprs".contains(ch))
                && tail.as_bytes().get(1) == Some(&b'-')
                && long(&tail[2..], 10, |ch| ch.is_ascii_alphanumeric() || ch == '-')
        })
        || word_tails(text, "AKIA").any(|tail| {
            long(tail, 16, |ch| {
                ch.is_ascii_digit() || ch.is_ascii_uppercase()
            }) && !tail[16..].starts_with(ascii_word)
        })
        || prefixed("AIza", 30, |ch| {
            ch.is_ascii_alphanumeric() || "_-".contains(ch)
        })
        || text.match_indices("-----BEGIN ").any(|(at, prefix)| {
            text[at + prefix.len()..]
                .split_once("PRIVATE KEY-----")
                .is_some_and(|(label, _)| {
                    label.chars().all(|ch| ch == ' ' || ch.is_ascii_uppercase())
                })
        })
        || text
            .split(|ch| !ascii_word(ch))
            .any(|word| word.len() >= 40 && word.bytes().all(|ch| ch.is_ascii_hexdigit()))
    {
        return true;
    }
    let lower = text.to_lowercase();
    if word_tails(&lower, "bearer").any(|tail| {
        tail.starts_with(char::is_whitespace)
            && long(tail.trim_start(), 20, |ch| {
                ch.is_ascii_alphanumeric() || "._~+/=-".contains(ch)
            })
    }) {
        return true;
    }
    [
        "password",
        "passwort",
        "passwd",
        "pwd",
        "secret",
        "token",
        "api_key",
        "api-key",
        "api key",
        "apikey",
        "schlüssel",
    ]
    .iter()
    .any(|key| {
        word_tails(&lower, key).any(|tail| {
            let tail = tail.trim_start();
            ["ist", "is", "=", ":"].iter().any(|separator| {
                tail.strip_prefix(separator).is_some_and(|value| {
                    value
                        .trim_start()
                        .chars()
                        .take_while(|ch| !ch.is_whitespace())
                        .map(char::len_utf16)
                        .sum::<usize>()
                        >= 6
                })
            })
        })
    })
}
