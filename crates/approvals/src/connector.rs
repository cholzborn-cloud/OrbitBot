use serde_json::Value;

use super::{
    ActionPart, PRIVATE_MARK, Risk, RiskReason, RiskReason::*, ascii_word, ask, clip, contains_any,
    cover::cover_words, js_string, number_string, word_tails,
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
/// Things a lookup tool names in front of its verb (`post_lookup`), though alone they are actions.
const LOOKED_UP: &[&str] = &[
    "post", "posts", "tweet", "tweets", "message", "order", "comment",
];
/// What writes to other people on GitHub or GitLab in the user's name, as `gh issue create` does.
const CODE_TALK: &[&str] = &[
    "issue",
    "review",
    "collaborator",
    "collaborators",
    "discussion",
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
pub(crate) const SENDING_VERBS: &[&str] = &[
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
pub(crate) fn name_words(name: &str) -> Vec<String> {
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

/// Apps whose name is two words of a Composio tool name (`MICROSOFT_TEAMS_GET_CHAT_MESSAGE`).
const TWO_WORD_APPS: &[[&str; 2]] = &[
    ["microsoft", "teams"],
    ["one", "drive"],
    ["share", "point"],
    ["google", "maps"],
    ["google", "analytics"],
    ["google", "photos"],
    ["google", "calendar"],
    ["google", "drive"],
    ["google", "docs"],
    ["google", "sheets"],
    ["google", "slides"],
    ["google", "tasks"],
    ["google", "meet"],
    ["google", "chat"],
];

/// Whether the name says that the tool only reads.
fn only_reads(parts: &[&str]) -> bool {
    // `list_delete`, `clickup_view_delete`: here the list is the thing, and the verb comes last.
    if let [.., "list" | "view" | "query", "delete"] = parts {
        return false;
    }
    // Composio names start with the toolkit (`OUTLOOK_GET_MESSAGE`), so a read verb may
    // also come second, unless the first word is itself an action such as `send`.
    let read_at = |index: usize| {
        parts
            .get(index)
            .is_some_and(|verb| READ_VERBS.contains(verb))
    };
    let acts = |word: &str| {
        NAME_RULES
            .iter()
            .any(|(_, patterns)| patterns.contains(&word))
    };
    // Behind an app of two words the verb is one further.
    if let [first, second, rest @ ..] = parts
        && TWO_WORD_APPS.contains(&[*first, *second])
    {
        let thing_first = rest.first().is_some_and(|word| {
            !acts(word) && !CHANGE_WORDS.contains(word) && !CALENDAR_WRITE_WORDS.contains(word)
        });
        if read_at(2) || thing_first && read_at(3) {
            return true;
        }
    }
    // `TWITTER_POST_LOOKUP_BY_POST_ID`: here the post is a thing, not an action.
    if let [_, thing, "lookup", ..] | [thing, "lookup", ..] = parts
        && LOOKED_UP.contains(thing)
    {
        return true;
    }
    let action_first = parts.first().is_some_and(|first| acts(first));
    let noun_first = parts
        .first()
        .is_some_and(|first| MONEY_NOUNS.contains(first));
    read_at(0) || (read_at(1) && (noun_first || (parts.len() > 2 && !action_first)))
}

/// Words that say a tool changes something, whatever else its name says.
const CHANGE_WORDS: &[&str] = &[
    "set",
    "mark",
    "label",
    "archive",
    "reply",
    "forward",
    "post",
    "publish",
    "upload",
    "complete",
    "close",
    "reopen",
    "assign",
    "share",
    "edit",
    "write",
    "rename",
    "replace",
    "append",
    "submit",
    "approve",
    "reject",
    "book",
    "buy",
    "pay",
    "execute",
    "run",
    "start",
    "join",
    "leave",
    "mute",
    "snooze",
    "star",
    "pin",
    "trash",
    "restore",
    "enable",
    "disable",
    "subscribe",
    "unsubscribe",
    "sync",
    "merge",
    "duplicate",
    "modify",
    "change",
    "draft",
    "put",
    "empty",
    "purge",
];

/// Whether the name of a plugin tool says that it reads and changes nothing. A name that says
/// neither counts as a change.
pub fn tool_only_reads(tool: &str) -> bool {
    let name = tool.rsplit("__").next().unwrap_or(tool);
    let words = name_words(name);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    has(READ_VERBS) && !has(CHANGE_WORDS) && !has(CALENDAR_WRITE_WORDS)
}

/// What a tool does besides reading: `find_and_delete_file`, `get_or_send_mail`. Only a verb right
/// after the joining word counts: `get_name_and_email` reads both.
fn joined_action(parts: &[&str], reason: RiskReason) -> bool {
    parts.windows(2).any(|pair| {
        matches!(pair[0], "and" | "or" | "then")
            && match reason {
                Delete => NAME_RULES
                    .iter()
                    .any(|(rule, patterns)| *rule == Delete && patterns.contains(&pair[1])),
                Message => SENDING_VERBS.contains(&pair[1]),
                Money => matches!(pair[1], "pay" | "buy" | "purchase"),
                Publish => pair[1] == "publish",
                _ => false,
            }
    })
}

/// Whether a tool only takes something off a thing that stays, as `remove_label_from_issue` does. A
/// name that says only `REMOVE_LABEL` may delete the label itself (Gmail) and stays a deletion.
fn takes_off(parts: &[&str]) -> bool {
    let Some(at) = parts.iter().position(|part| *part == "remove") else {
        return false;
    };
    let deletes = parts.iter().enumerate().any(|(index, part)| {
        index != at
            && NAME_RULES
                .iter()
                .any(|(reason, patterns)| *reason == Delete && patterns.contains(part))
    });
    let from = parts[at + 1..].contains(&"from");
    !deletes
        && parts.get(at + 1).is_some_and(|thing| match *thing {
            "reaction" | "reactions" | "assignee" | "assignees" => true,
            "label" | "labels" | "tag" | "tags" | "star" | "flag" => from,
            _ => false,
        })
}

/// `post_comment` writes a comment, `BOOKMARK_POST` keeps one: neither publishes a post.
fn talks_about_a_post(parts: &[&str], reasons: &mut Vec<RiskReason>) {
    let pair = |first: &[&str], second: &[&str]| {
        parts
            .windows(2)
            .any(|pair| first.contains(&pair[0]) && second.contains(&pair[1]))
    };
    let posts = ["post", "posts", "tweet", "tweets"];
    let public = parts
        .iter()
        .any(|part| ["publish", "release", "deploy", "create", "retweet"].contains(part));
    let comments = pair(&["post"], &["comment", "comments", "message", "reply"]);
    let likes = pair(&["like", "upvote"], &posts);
    let keeps = pair(
        &[
            "bookmark",
            "unbookmark",
            "save",
            "unsave",
            "hide",
            "unlike",
            "pin",
            "unpin",
        ],
        &posts,
    );
    if public || !(comments || likes || keeps) {
        return;
    }
    reasons.retain(|reason| *reason != Publish);
    // Others see a like, in the user's name.
    if likes && !reasons.contains(&Message) {
        reasons.push(Message);
    }
}

/// `UPDATE_TASK_ORDER`, `set_sort_order`: here the order is a sequence, nothing is bought. Nor is
/// anything by `track_order` or a note about one.
fn no_purchase(parts: &[&str]) -> bool {
    if parts.windows(2).any(|pair| {
        pair == ["track", "order"]
            || pair[0] == "order"
                && ["note", "notes", "status", "history", "comment"].contains(&pair[1])
    }) {
        return !parts
            .iter()
            .any(|part| ["pay", "buy", "refund", "charge"].contains(part));
    }
    parts.windows(2).any(|pair| {
        pair[1] == "order"
            && [
                "sort", "display", "task", "tasks", "section", "column", "field", "block", "page",
                "tab", "layer", "slide", "playlist",
            ]
            .contains(&pair[0])
    }) && !parts.iter().any(|part| {
        MONEY_NOUNS.contains(part)
            || matches!(*part, "place" | "buy" | "pay" | "purchase" | "checkout")
    })
}

/// What a tool that books does: a room or a flight costs money; an appointment or a table only
/// tells somebody about it in the user's name.
fn books(server: &str, words: &[String]) -> Option<RiskReason> {
    let parts: Vec<&str> = words.iter().map(String::as_str).collect();
    let server = name_words(server);
    let has = |list: &[&str]| parts.iter().any(|part| list.contains(part));
    let about =
        |list: &[&str]| has(list) || server.iter().any(|word| list.contains(&word.as_str()));
    let verb = parts.windows(2).any(|pair| {
        pair[0] == "book" && !matches!(pair[1], "id" | "list" | "title" | "review")
            || pair[0] == "reserve"
    }) && !has(&["add", "create", "update", "delete", "remove", "upload"]);
    let made = has(&["booking", "bookings", "reservation", "reservations"])
        && has(&[
            "create", "make", "confirm", "place", "submit", "add", "complete",
        ]);
    if !verb && !made {
        return None;
    }
    let free = about(&[
        "cal",
        "calendly",
        "calendar",
        "appointment",
        "meeting",
        "slot",
        "event",
        "table",
        "restaurant",
    ]);
    let costs = about(&[
        "room", "hotel", "flight", "flights", "ticket", "tickets", "trip", "train", "car",
    ]);
    // A reservation alone says too little to be a purchase.
    let reserves = has(&["reservation", "reservations", "reserve"]);
    Some(match !costs && (free || reserves) {
        true => Message,
        false => Money,
    })
}

/// Every reason the tool's name gives, the worst first, and whether an amount in its arguments
/// can move money.
fn name_reason(words: &[String]) -> (Vec<RiskReason>, bool) {
    let parts: Vec<&str> = words.iter().map(String::as_str).collect();
    let read = only_reads(&parts);
    let organise_only = parts.iter().any(|part| ORGANISE_VERBS.contains(part))
        && !parts.iter().any(|part| SENDING_VERBS.contains(part));
    let joined = format!("_{}_", parts.join("_"));
    let mut reasons: Vec<RiskReason> = NAME_RULES
        .iter()
        .filter_map(|(reason, patterns)| {
            ((!read || *reason == Credentials || joined_action(&parts, *reason))
                && !(organise_only && *reason == Message)
                && (patterns
                    .iter()
                    .any(|pattern| joined.contains(&format!("_{pattern}_")))
                    || *reason == Money && parts.iter().any(|part| MONEY_NOUNS.contains(part))))
            .then_some(*reason)
        })
        .collect();
    if !read && takes_off(&parts) {
        reasons.retain(|reason| *reason != Delete);
    }
    if no_purchase(&parts) {
        reasons.retain(|reason| *reason != Money);
    }
    talks_about_a_post(&parts, &mut reasons);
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
            let table = names_table(&words);
            named
                && (value.is_object() || js_string(value).contains(|ch: char| ch.is_ascii_digit()))
                || !table && has_amount(value)
        }),
        Value::Array(items) => items.iter().any(has_amount),
        _ => false,
    }
}

/// Whether an argument with these words holds the user's own table or page, not settings.
fn names_table(words: &[String]) -> bool {
    words.last().is_some_and(|word| {
        matches!(
            word.as_str(),
            "properties" | "fields" | "values" | "records" | "rows" | "cells"
        )
    })
}

/// Whether the arguments make something visible to everybody: `private: false`, `public: true`,
/// `privacyStatus: public`, a file shared with `anyone`. A `public` event only shows its details to
/// those who see the calendar anyway.
fn makes_public(input: &Value, event: bool) -> bool {
    match input {
        Value::Object(object) => object.iter().any(|(key, value)| {
            let text = js_string(value).trim().to_lowercase();
            match normal_key(key).as_str() {
                "private" => text == "false",
                "public" | "ispublic" => text == "true",
                "visibility" | "privacystatus" => text == "public" && !event,
                "type" | "scope" => matches!(text.as_str(), "anyone" | "anonymous"),
                _ => !names_table(&name_words(key)) && makes_public(value, event),
            }
        }),
        Value::Array(items) => items.iter().any(|item| makes_public(item, event)),
        _ => false,
    }
}

/// Argument names a calendar tool uses for its guests.
pub const GUEST_KEYS: &[&str] = &["attendees", "attendeeemails", "invitees", "guests"];

/// The guests in the arguments of a calendar tool: they get an invitation in the user's name.
pub fn guests(input: &Value) -> Vec<String> {
    let mut found = vec![];
    collect_guests(input, &mut found);
    found
}

fn collect_guests(input: &Value, found: &mut Vec<String>) {
    match input {
        Value::Object(object) => {
            for (key, value) in object {
                let key = normal_key(key);
                if ["attendee", "invitee", "guest"]
                    .iter()
                    .any(|name| key.starts_with(name))
                {
                    for guest in values(value) {
                        match guest {
                            Value::String(text) => found.extend(
                                text.split([',', ';'])
                                    .map(str::trim)
                                    .filter(|text| !text.is_empty())
                                    .map(str::to_owned),
                            ),
                            guest => collect_recipients(guest, found),
                        }
                    }
                } else {
                    collect_guests(value, found);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_guests(item, found)),
        _ => {}
    }
}

/// The SQL in the arguments that drops, empties or deletes. `query` is SQL only for a tool of a
/// database, or when it is such a statement word for word: a search for "drop shipping" is none.
fn deleting_sql(input: &Value, database: bool, searches: bool) -> Option<&str> {
    match input {
        Value::Object(object) => object.iter().find_map(|(key, value)| {
            let key = normal_key(key);
            let sql = key.starts_with("sql") || matches!(key.as_str(), "statement" | "statements");
            let query = matches!(key.as_str(), "query" | "queries");
            if query && searches {
                return None;
            }
            if !sql && !query {
                return deleting_sql(value, database, searches);
            }
            values(value).iter().find_map(|item| match item {
                Value::String(text) => (if sql || database {
                    super::bash::sql_deletes(text)
                } else {
                    deleting_statement(text)
                })
                .then_some(text.as_str()),
                item => deleting_sql(item, database, searches),
            })
        }),
        Value::Array(items) => items
            .iter()
            .find_map(|item| deleting_sql(item, database, searches)),
        _ => None,
    }
}

fn deleting_statement(text: &str) -> bool {
    text.to_lowercase().split(';').any(|statement| {
        let mut words = statement.split_whitespace();
        match (words.next(), words.next(), words.next()) {
            (Some("drop"), Some(kind), Some(_)) => matches!(
                kind,
                "table"
                    | "database"
                    | "schema"
                    | "view"
                    | "materialized"
                    | "index"
                    | "function"
                    | "role"
                    | "user"
                    | "type"
                    | "sequence"
                    | "trigger"
                    | "policy"
                    | "extension"
            ),
            (Some("truncate"), Some("table"), Some(_))
            | (Some("delete"), Some("from"), Some(_)) => true,
            _ => false,
        }
    })
}

/// Services with something to look for in words. A search tool of any other one may run its `query`.
const SEARCHED: &[&str] = &[
    "github",
    "gitlab",
    "bitbucket",
    "gmail",
    "mail",
    "outlook",
    "drive",
    "docs",
    "doc",
    "sheets",
    "calendar",
    "googlecalendar",
    "googledrive",
    "googledocs",
    "dropbox",
    "onedrive",
    "sharepoint",
    "notion",
    "obsidian",
    "confluence",
    "jira",
    "linear",
    "asana",
    "trello",
    "todoist",
    "slack",
    "discord",
    "teams",
    "telegram",
    "whatsapp",
    "reddit",
    "twitter",
    "youtube",
    "spotify",
    "linkedin",
    "hubspot",
    "zendesk",
    "intercom",
    "web",
    "google",
    "bing",
    "brave",
    "duckduckgo",
    "exa",
    "tavily",
    "perplexity",
    "serpapi",
    "firecrawl",
    "wikipedia",
    "arxiv",
    "context7",
    "stackoverflow",
    "docs",
    "documentation",
    "news",
    "maps",
    "places",
    "images",
    "contacts",
    "messages",
    "emails",
    "issues",
    "files",
    "pages",
];

/// Whether a tool or its server is one of a database.
fn names_database(server: &str, words: &[String]) -> bool {
    name_words(server).iter().chain(words).any(|word| {
        [
            "sql",
            "postgres",
            "supabase",
            "database",
            "migration",
            "bigquery",
            "motherduck",
            "duckdb",
            "turso",
            "metabase",
            "redshift",
            "databricks",
            "planetscale",
            "cockroach",
            "mariadb",
        ]
        .iter()
        .any(|name| word.contains(name))
            || matches!(word.as_str(), "db" | "neon" | "snowflake" | "clickhouse")
    })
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

/// Whether this tool of Composio only runs other tools, which its arguments name.
pub fn runs_other_tools(tool: &str) -> bool {
    let name = tool
        .rsplit("__")
        .next()
        .unwrap_or(tool)
        .to_ascii_uppercase();
    ["COMPOSIO_", "RUBE_"]
        .iter()
        .any(|app| name.starts_with(app))
        && ["EXECUTE", "REMOTE_BASH", "WORKBENCH"]
            .iter()
            .any(|what| name.contains(what))
}

/// One of several calls at once: its kind says so, and "delete the appointment" does not order it.
fn in_a_batch(risk: Risk) -> Risk {
    match risk {
        Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } => Risk::Ask {
            reason,
            kind: match kind.rsplit_once("__") {
                Some((server, name)) => format!("{server}__BATCH_{name}"),
                None => kind,
            },
            text,
            detail,
        },
        Risk::Free => Risk::Free,
    }
}

/// What such a call does: every tool it names, judged like a call of its own.
fn inner_calls(server: &str, input: &Value) -> Vec<Risk> {
    let slug = |call: &Value| {
        ["tool_slug", "slug", "tool"]
            .iter()
            .find_map(|key| call[*key].as_str())
            .map(str::to_string)
    };
    let many = input["tools"]
        .as_array()
        .is_some_and(|calls| calls.len() > 1);
    let mut risks: Vec<Risk> = input["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .chain([input])
        .filter_map(|call| {
            let name = slug(call)?;
            Some(classify_call(
                &format!("mcp__{server}__{name}"),
                server,
                &name,
                &call["arguments"],
            ))
        })
        .map(|risk| if many { in_a_batch(risk) } else { risk })
        .collect();
    if let Some(code) = ["code_to_execute", "code"]
        .iter()
        .find_map(|key| input[*key].as_str())
    {
        let script = format!("python3 - <<'ORBI_CODE'\n{code}\nORBI_CODE");
        risks.push(super::classify_tool_in_container(
            "Bash",
            &serde_json::json!({ "command": script }),
        ));
        // `run_composio_tool("GMAIL_DELETE_MESSAGE", …)`: how often it runs only the code knows.
        for call in code.split("run_composio_tool(").skip(1) {
            let Some(name) = call.split(['"', '\'']).nth(1) else {
                continue;
            };
            let tool = format!("mcp__{server}__{name}");
            risks.push(in_a_batch(classify_call(&tool, server, name, &Value::Null)));
        }
    }
    if let Some(command) = input["command"].as_str() {
        risks.push(super::classify_tool_in_container(
            "Bash",
            &serde_json::json!({ "command": command }),
        ));
    }
    // A call to an app's address: what it does there only the address tells.
    if let Some(method) = input["method"].as_str()
        && let Some(address) = input["endpoint"].as_str()
        && !["GET", "HEAD"].contains(&method.to_ascii_uppercase().as_str())
    {
        let toolkit = ["toolkit", "toolkit_slug", "app"]
            .iter()
            .find_map(|key| input[*key].as_str())
            .unwrap_or_default();
        // An address may be named without the service: `/v1/refunds` of `stripe`.
        let named = format!("api.{}.com{address}", toolkit.to_ascii_lowercase());
        let pays = [address, &named]
            .iter()
            .any(|address| super::bash::names_paying_api(address));
        let (reason, text) = if pays {
            (Money, "Gibt Geld aus")
        } else if method.eq_ignore_ascii_case("DELETE") {
            (Delete, "Löscht etwas endgültig")
        } else {
            (Message, "Schreibt in eine verbundene App")
        };
        let kind = format!("mcp__{server}__{method}").replace('|', "_");
        risks.push(ask(
            reason,
            kind,
            format!("{text}: {address}"),
            None,
            vec![ActionPart::new(reason, vec![vec![address.to_string()]])],
        ));
    }
    risks
}

/// `classify`, and whether the call hands login details to somebody: as a file or as text.
pub(super) fn classify_call(tool: &str, server: &str, name: &str, input: &Value) -> Risk {
    if runs_other_tools(name) {
        return super::merge(inner_calls(server, input));
    }
    let risk = classify(tool, server, name, input);
    let reasons = super::risk_reasons(&risk);
    let words = name_words(name);
    let hands_over = reasons
        .iter()
        .any(|reason| matches!(reason, Message | Publish))
        || words
            .iter()
            .any(|word| ["upload", "attach", "attachment", "share"].contains(&word.as_str()));
    if !hands_over {
        return risk;
    }
    let mut to = Vec::new();
    collect_recipients(input, &mut to);
    super::merge([super::private::logins_in_call(tool, input, &to), risk])
}

fn classify(tool: &str, server: &str, name: &str, input: &Value) -> Risk {
    // The kind is the tool name, which an outside server chose: it can never carry the mark of a
    // private publication.
    let tool = tool.replace('|', "_");
    let tool = tool.as_str();
    let words = name_words(name);
    let (mut named, moves_money) = name_reason(&words);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    let read = only_reads(&words.iter().map(String::as_str).collect::<Vec<_>>());
    let mut add = |reason: RiskReason| {
        if !named.contains(&reason) {
            named.push(reason);
            named.sort_by_key(|reason| reason.rank());
        }
    };
    // The same in the user's name as with `gh`: an issue, a review, an invitation. Labels and the
    // like stay everyday work there, too.
    let app = |names: &[&str]| {
        name_words(server)
            .iter()
            .chain(&words)
            .any(|word| names.contains(&word.as_str()))
    };
    if !read
        && app(&["github", "gitlab"])
        && has(CODE_TALK)
        && has(&["create", "add", "submit", "open", "invite"])
        && !has(&[
            "label",
            "labels",
            "assignee",
            "assignees",
            "milestone",
            "sub",
            "reaction",
        ])
    {
        add(Message);
    }
    if !read && app(&["linkedin"]) && has(&["share"]) {
        add(Publish);
    }
    if !read && let Some(reason) = books(server, &words) {
        add(reason);
    }
    // Calling off something with others: they are told, or a contract ends.
    if !read
        && has(&["cancel"])
        && has(&[
            "event",
            "meeting",
            "booking",
            "reservation",
            "appointment",
            "membership",
            "contract",
        ])
    {
        add(Message);
    }
    if !read && has(&["trade", "sell"]) && has(&["place", "create", "execute", "submit", "sell"]) {
        add(Money);
    }
    // Clearing a whole calendar deletes every event in it.
    if has(&["clear"]) && has(&["calendar"]) {
        add(Delete);
    }
    // Letting somebody in on a file or a page: they get to see it, and usually a mail about it.
    if !read
        && has(&["share", "sharing", "permission", "permissions"])
        && !has(&["remove", "delete", "revoke"])
    {
        let mut with = vec![];
        collect_recipients(input, &mut with);
        if with.iter().any(|one| one.contains('@')) {
            add(Message);
        }
    }
    let database = names_database(server, &words);
    if database && has(&["reset"]) {
        add(Delete);
    }
    // What the search tool of a known service takes as `query` is what to look for, never run.
    let searches = read
        && !database
        && has(&["search", "find", "lookup"])
        && name_words(server)
            .iter()
            .chain(&words)
            .any(|word| SEARCHED.contains(&word.as_str()));
    let sql = deleting_sql(input, database, searches);
    if sql.is_some() {
        add(Delete);
    }
    let event = words
        .iter()
        .any(|word| word.contains("calendar") || matches!(word.as_str(), "event" | "events"));
    let public = !read && makes_public(input, event);
    if public {
        add(Publish);
    }
    // A new or changed event with guests is an invitation in the user's name.
    let mut invited = vec![];
    if event && has(CALENDAR_WRITE_WORDS) {
        invited = guests(input);
        if !invited.is_empty() {
            add(Message);
        }
    }
    // An amount turns anything that is no plain read into a payment, a deletion with one too.
    // A book of expenses only writes down what was spent.
    let ledger = app(&["ynab", "splitwise", "tricount"]);
    if moves_money
        && !ledger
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
    // `post_message` writes into a chat: that is a message and no publication beside it.
    let into_chat = !public
        && named.contains(&Publish)
        && !has(&["publish", "public"])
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
            .any(|action| name.to_lowercase().contains(action));
    if into_chat {
        named.retain(|reason| *reason != Publish);
        if !named.contains(&Message) {
            named.push(Message);
            named.sort_by_key(|reason| reason.rank());
        }
    }
    let Some(&reason) = named.first() else {
        return Risk::Free;
    };
    // A private deploy asks nobody by default, but stays a publication for the rules.
    let private = reason == Publish && !public && private_publish(&words);
    let invites = !invited.is_empty();
    let mut recipients = invited;
    if !invites && matches!(reason, Message | Money) {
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
        let safe: Vec<_> = recipients.iter().map(|value| cover_words(value)).collect();
        format!(" an {}", safe.join(", "))
    };
    // Plain words for the user: the server and tool name never show (the kind keeps them for rules).
    let deleted = match reason {
        Delete => super::deleted::text(server, &words),
        _ => String::new(),
    };
    let text = match reason {
        Money => "Gibt Geld aus",
        Publish => "Veröffentlicht etwas öffentlich im Netz",
        Message if invites => "Lädt Teilnehmer ein",
        Message => "Sendet eine Nachricht in deinem Namen",
        Delete => &deleted,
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
        // What the statement says is what the user has to have named.
        if let Some(sql) = sql.filter(|_| part.reason == Delete) {
            part.targets = vec![vec![sql.trim().to_string()]];
        } else if part.targets.is_empty() && matches!(part.reason, Delete | Publish) {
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
        approval_detail(reason, input)
            .or_else(|| sql.map(|sql| clip(sql.trim(), 4000, 4000, "… [gekürzt]"))),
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
pub(crate) const HIDDEN: &str =
    "[Inhalt enthält möglicherweise Zugangsdaten und wird nicht angezeigt]";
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
        // What goes or gets published: the arguments themselves. Both reasons have no "Immer
        // erlauben", so the longer text only makes a card more specific.
        Delete | Publish => return argument_lines(args),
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

/// The arguments of a call as `Name: value` lines: what it hits first, the long text last.
/// Keys and values that hold login details stay covered. A value of several lines is indented, so
/// none of it reads as a line of the card.
fn argument_lines(args: &Value) -> Option<String> {
    const SHOWN: usize = 20;
    let mut found = Vec::new();
    collect_arguments(args, "", 0, &mut found);
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|(rank, ..)| *rank);
    let more = found.len() > SHOWN;
    let mut lines: Vec<String> = found
        .into_iter()
        .take(SHOWN)
        .map(|(_, label, value)| format!("{label}: {}", value.replace('\n', "\n  ")))
        .collect();
    if more {
        lines.push("[weitere Angaben nicht angezeigt]".into());
    }
    Some(lines.join("\n"))
}

fn collect_arguments(
    value: &Value,
    path: &str,
    depth: usize,
    found: &mut Vec<(u8, String, String)>,
) {
    if depth > 5 || found.len() > 40 {
        return;
    }
    match value {
        Value::Object(object) => {
            for (key, item) in object {
                let name = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if secret_key(&key.to_lowercase()) {
                    let (rank, label) = argument_label(&name);
                    found.push((rank, label, HIDDEN.into()));
                } else {
                    collect_arguments(item, &name, depth + 1, found);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_arguments(item, path, depth + 1, found);
            }
        }
        Value::Null => {}
        other => {
            let text = js_string(other);
            let text = text.trim().replace('\r', "");
            if text.is_empty() {
                return;
            }
            let (rank, label) = argument_label(path);
            // Only the secret itself: an argument can be a command, and the rest of it acts too.
            let shown = clip(&cover_words(&text), 1000, 999, "… [gekürzt]");
            found.push((rank, label, shown));
        }
    }
}

fn argument_label(path: &str) -> (u8, String) {
    let name = path.rsplit('.').next().unwrap_or(path);
    match normal_key(&name.to_lowercase()).as_str() {
        "id" => (0, "ID".into()),
        "title" => (1, "Titel".into()),
        "name" => (2, "Name".into()),
        key if BODY_KEYS.contains(&key) => (9, "Text".into()),
        "" => (5, "Wert".into()),
        _ => (5, path.to_string()),
    }
}

fn secret_key(key: &str) -> bool {
    contains_any(
        key,
        &[
            "secret",
            "password",
            "passwort",
            "token",
            "credential",
            "authorization",
            "cookie",
        ],
    ) || key.match_indices("api").any(|(at, _)| {
        let tail = &key[at + 3..];
        tail.starts_with("key")
            || tail.chars().next().is_some_and(|ch| {
                !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
                    && tail[ch.len_utf8()..].starts_with("key")
            })
    })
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
                if secret_key(&key) {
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
                            0..10 => {
                                entries.push(clip(&cover_words(text), 4000, 4000, "… [gekürzt]"));
                            }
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

pub fn looks_like_secret(text: &str) -> bool {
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
        || ["AIza", "AQ."].iter().any(|prefix| {
            prefixed(prefix, 30, |ch| {
                ch.is_ascii_alphanumeric() || "_-".contains(ch)
            })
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
