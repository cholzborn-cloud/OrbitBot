//! What an approval card names beside its text: the folder of a command, the arguments of a call to
//! a connected service. A child module of `runner`, like the cards themselves.
//!
//! Everything that is left out is counted on the card ("+3"), and a value that holds login details
//! is covered, so two cards that read the same are never two different actions without a sign of it.

use crate::approvals::{
    BODY_KEYS, Risk, classify_mac_run, cover_secrets, cover_words, names_secret, show_hidden,
};
use serde_json::Value;

/// At most this many arguments of a call on the card.
const SHOWN: usize = 6;
/// At most this many values of one list.
const LISTED: usize = 5;
/// A longer value is cut in its middle: the end of a path says most about it.
const LONG: usize = 90;

/// A text as a card may show it: `mask` hides the values of the vault, then login details known by
/// their form are covered and characters nobody sees are written out.
pub(crate) fn shown(text: &str, mask: &dyn Fn(&str) -> String) -> String {
    show_hidden(&cover_secrets(&masked(text, mask)))
}

/// `text` with every value of the vault covered that stands as one piece: the whole text or one
/// quoted word, blanks and marks and all. A value that reads as a command which would ask, or one
/// that is handed to a program to run, is not taken for a password.
fn whole_values(text: &str, mask: &dyn Fn(&str) -> String) -> String {
    match covered(text, mask) {
        Some(cover) => cover,
        // Nothing of the vault in the whole text: there is none in a part of it.
        None if mask(text) == text => text.to_string(),
        None => quoted_values(text, mask),
    }
}

fn covered(value: &str, mask: &dyn Fn(&str) -> String) -> Option<String> {
    let hidden = mask(value);
    let one_mark = !hidden.is_empty() && hidden.chars().all(|ch| ch == '•');
    (one_mark && hidden != value && classify_mac_run(value) == Risk::Free).then_some(hidden)
}

fn quoted_values(text: &str, mask: &dyn Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut copied = 0;
    let mut chars = text.char_indices();
    while let Some((start, quote)) = chars.next() {
        if quote == '\\' {
            chars.next();
            continue;
        }
        if !matches!(quote, '\'' | '"') {
            continue;
        }
        // A quote without its end is an apostrophe.
        let Some(end) = closing(&text[start + 1..], quote).map(|end| start + 1 + end) else {
            continue;
        };
        let inner = &text[start + 1..end];
        // Looked behind only where there is something to cover: a sent file may hold a great many
        // quotes and no blank at all, and the word before each would be read from its start.
        let cover = covered(inner, mask).filter(|_| {
            let head = text[..start].trim_end();
            // `sh -c '…'`, `eval "…"`
            let run = head.ends_with(['c', 'e', 'l']) && {
                let word = head.rsplit(char::is_whitespace).next().unwrap_or_default();
                word == "eval" || word.starts_with('-') && word.ends_with(['c', 'e'])
            };
            let filled = quote == '"' && inner.contains(['$', '`']);
            !run && !filled
        });
        out.push_str(&text[copied..=start]);
        out.push_str(&cover.unwrap_or_else(|| quoted_values(inner, mask)));
        copied = end;
        while chars.next().is_some_and(|(at, _)| at < end) {}
    }
    out.push_str(&text[copied..]);
    out
}

/// Where the quote that closes `quote` stands in `rest`.
fn closing(rest: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    rest.char_indices()
        .find(|(_, ch)| {
            let found = !escaped && *ch == quote;
            // In single quotes a backslash is only itself.
            escaped = !escaped && quote == '"' && *ch == '\\';
            found
        })
        .map(|(at, _)| at)
}

/// `text` without the values of the vault. A value that holds a whole command (blanks and a mark
/// behind which one may start) is no password: it is looked for in each command by itself, so that
/// none vanishes from a card.
fn masked(text: &str, mask: &dyn Fn(&str) -> String) -> String {
    let text = &whole_values(text, mask);
    let hidden = mask(text);
    let lost = |of: fn(char) -> bool| {
        let count = |text: &str| text.chars().filter(|ch| of(*ch)).count();
        count(&hidden) < count(text)
    };
    let mark = |ch: char| ";&|()<>`\n".contains(ch);
    if !(lost(|ch| ch == ' ') && lost(mark)) {
        return hidden;
    }
    text.split_inclusive(mark).map(mask).collect()
}

/// `(label, value)` pairs for the card. The label is a word of the interface (`folder`, `repo`),
/// `more` for the number of arguments not shown, else the name of the argument itself. When
/// `money` is spent, the card says to whom, how much and what for; `unknown` stands behind an
/// amount whose currency the call does not name.
pub(crate) fn card_target(
    action: &Value,
    money: bool,
    unknown: &str,
    mask: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    let tool = action["hook"].as_str();
    if action["mac"] == "run" || tool.is_some() && action["cwd"].is_string() && is_shell(action) {
        // Covered before it is cut: half a password would not be known as one.
        return folder(action)
            .map(|folder| ("folder".into(), shown_path(&shown(&folder, mask))))
            .into_iter()
            .collect();
    }
    let arguments = match tool {
        Some(tool) if crate::outbound::plugin_server(tool).is_some() => &action["input"],
        Some(_) => return Vec::new(),
        None => &action["arguments"],
    };
    if money {
        let tool = tool.or(action["plugin"].as_str()).unwrap_or_default();
        return money_lines(arguments, tool, unknown, mask);
    }
    argument_lines(arguments, mask)
}

fn is_shell(action: &Value) -> bool {
    crate::outbound::plugin_server(action["hook"].as_str().unwrap_or_default()).is_none()
        && crate::approvals::shell_command(&action["input"]).is_some()
}

/// The folder a command runs in. Not a line worth is where it runs anyway: the user's own folder on
/// the Mac, or `own`, that of the Orbi. `folder` is the real one behind links, when it is known.
fn folder(action: &Value) -> Option<String> {
    let text = |value: &Value| {
        let path = value.as_str().unwrap_or_default();
        let bare = path.trim_end_matches('/');
        if bare.is_empty() && !path.is_empty() {
            "/".to_string()
        } else {
            bare.to_string()
        }
    };
    let place = [
        text(&action["folder"]),
        named_folder(&action["input"]).map_or_else(String::new, str::to_string),
        text(&action["cwd"]),
    ]
    .into_iter()
    .find(|place| !place.is_empty())?;
    if ["~", "$HOME", &text(&action["own"])].contains(&place.as_str()) {
        return None;
    }
    Some(place)
}

/// The folder a shell call names for itself.
pub(crate) fn named_folder(input: &Value) -> Option<&str> {
    ["workdir", "cwd", "Cwd", "working_directory"]
        .iter()
        .find_map(|key| input[*key].as_str())
        .filter(|folder| !folder.is_empty())
}

/// A path as a card shows it. `..` in it reads as one place and means another: that one stands
/// behind it.
pub(crate) fn shown_path(path: &str) -> String {
    if !path.split('/').any(|part| part == "..") {
        return cut(path);
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts == ["~"] => parts = vec!["", "Users"],
            ".." if parts.last().is_none_or(|last| *last == "..") && !path.starts_with('/') => {
                parts.push(part);
            }
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let root = if path.starts_with('/') { "/" } else { "" };
    format!(
        "{} (= {})",
        cut(path),
        cut(&format!("{root}{}", parts.join("/")))
    )
}

fn cut(text: &str) -> String {
    let count = text.chars().count();
    if count <= LONG {
        return text.to_string();
    }
    let start: String = text.chars().take(LONG / 2).collect();
    let end: String = text.chars().skip(count - (LONG / 2 - 1)).collect();
    format!("{start}…{end}")
}

/// The values of one argument, by its place in the call (`params.repo`).
struct Argument {
    path: String,
    values: Vec<String>,
}

fn collect(value: &Value, path: &str, depth: usize, found: &mut Vec<Argument>) {
    let mut add = |text: String| {
        if text.trim().is_empty() {
            return;
        }
        match found.iter_mut().find(|argument| argument.path == path) {
            Some(argument) => argument.values.push(text),
            None => found.push(Argument {
                path: path.into(),
                values: vec![text],
            }),
        }
    };
    match value {
        Value::Null => {}
        Value::Object(_) | Value::Array(_) if depth > 8 => add("…".into()),
        Value::Object(fields) => {
            for (key, value) in fields {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                collect(value, &path, depth + 1, found);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect(value, path, depth + 1, found);
            }
        }
        Value::String(text) => add(text.clone()),
        other => add(other.to_string()),
    }
}

/// How much an argument says about what the call hits, and its label.
fn rank(key: &str) -> (usize, Option<&'static str>) {
    match key {
        // The tools a call only passes on: what it does stands nowhere else.
        "toolslug" => (0, Some("name")),
        "owner" | "org" | "organization" => (0, Some("owner")),
        "repo" | "repository" | "reponame" | "repositoryname" => (1, Some("repo")),
        "file" | "filename" | "filepath" | "path" => (2, Some("file")),
        "folder" | "foldername" => (3, Some("folder")),
        "to" | "email" | "emailaddress" | "recipient" | "recipientemail" | "recipients"
        | "attendees" | "username" | "user" | "invitees" | "collaborator" | "member" => {
            (4, Some("to"))
        }
        "title" | "subject" | "summary" => (5, Some("title")),
        "name" => (6, Some("name")),
        "url" | "uri" => (7, Some("url")),
        "branch" | "tag" | "ref" => (8, Some("branch")),
        "table" | "tablename" | "database" => (9, Some("table")),
        "channel" | "calendar" | "calendarid" => (10, Some("channel")),
        "number" | "issuenumber" | "pullnumber" => (11, Some("number")),
        "id" | "ids" => (12, Some("id")),
        // Whom it is for, or who may see it.
        "role" | "type" | "visibility" | "private" | "public" | "access" | "permission" => {
            (13, None)
        }
        key if key.ends_with("id") || key.ends_with("ids") => (14, Some("id")),
        _ => (15, None),
    }
}

/// The same for a payment: to whom, how much, what for, then the rest.
fn money_rank(key: &str) -> (usize, Option<&'static str>) {
    let has = |words: &[&str]| words.iter().any(|word| key.contains(word));
    // Whose money it is stands behind who gets it.
    if has(&["sender", "payer", "source", "from"]) {
        return (4, None);
    }
    if is_amount(key) {
        return (1, Some("amount"));
    }
    if rank(key).1 == Some("to")
        || has(&[
            "recipient",
            "receiver",
            "payee",
            "beneficiary",
            "creditor",
            "destination",
            "iban",
            "customer",
            "vendor",
            "supplier",
            "merchant",
            "seller",
            "email",
            "phone",
        ])
        || key.starts_with("account")
    {
        return (0, Some("to"));
    }
    if BODY_KEYS.contains(&key)
        || has(&[
            "description",
            "memo",
            "note",
            "purpose",
            "reason",
            "reference",
            "subject",
            "statement",
            "zweck",
        ])
    {
        return (3, Some("purpose"));
    }
    match key {
        // What is paid, paid back or ended.
        _ if has(&[
            "charge",
            "payment",
            "intent",
            "invoice",
            "order",
            "subscription",
            "transaction",
            "product",
            "item",
            "sku",
            "plan",
            "quantity",
        ]) =>
        {
            (2, None)
        }
        key => {
            let (rank, label) = rank(key);
            (rank + 5, label)
        }
    }
}

fn is_amount(key: &str) -> bool {
    [
        "amount", "price", "total", "betrag", "sum", "cost", "preis", "value",
    ]
    .iter()
    .any(|word| key.contains(word))
        && !key.contains("summary")
}

fn is_currency(key: &str) -> bool {
    ["currency", "currencycode", "waehrung", "whrung"].contains(&key)
}

/// `Repo-Name` and `repo_name` are the same argument.
fn plain_key(path: &str) -> String {
    path.rsplit('.')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn money_lines(
    arguments: &Value,
    tool: &str,
    unknown: &str,
    mask: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect(arguments, "", 0, &mut found);
    // An amount reads together with its currency: the one beside it, else the only one there is.
    let place = |path: &str| {
        path.rsplit_once('.')
            .map_or("", |(place, _)| place)
            .to_string()
    };
    let currencies: Vec<(String, Vec<String>)> = found
        .iter()
        .filter(|argument| is_currency(&plain_key(&argument.path)))
        .map(|argument| (argument.path.clone(), argument.values.clone()))
        .collect();
    // The tool may only pass the payment on to the one it names.
    let is_stripe = |name: &str| name.to_ascii_lowercase().contains("stripe");
    let passed_on = found
        .iter()
        .find(|argument| plain_key(&argument.path) == "toolslug");
    let stripe =
        is_stripe(tool) || passed_on.is_some_and(|names| names.values.iter().all(|n| is_stripe(n)));
    let mut used = Vec::new();
    for argument in &mut found {
        let key = plain_key(&argument.path);
        if !is_amount(&key) || is_currency(&key) {
            continue;
        }
        let beside = currencies
            .iter()
            .find(|(path, _)| place(path) == place(&argument.path))
            .or(match currencies.as_slice() {
                [only] => Some(only),
                _ => None,
            });
        let fits = |codes: &[String]| codes.len() == 1 || codes.len() == argument.values.len();
        let Some((path, codes)) = beside.filter(|(_, codes)| fits(codes)) else {
            // A bare number says nothing about the money.
            for value in &mut argument.values {
                if value.trim().replace(',', ".").parse::<f64>().is_ok() {
                    *value = format!("{value} ({unknown})");
                }
            }
            continue;
        };
        used.push(path.clone());
        for (at, value) in argument.values.iter_mut().enumerate() {
            let code = codes.get(at).unwrap_or(&codes[0]);
            // Stripe counts in cents: 500 are 5 euros.
            let cents = stripe && ["eur", "usd"].contains(&code.to_ascii_lowercase().as_str());
            let code = code.to_uppercase();
            *value = if cents {
                format!("{value} Cent ({code})")
            } else {
                format!("{value} {code}")
            };
        }
    }
    found.retain(|argument| !used.contains(&argument.path));
    lines_of(found, &money_rank, &[], mask)
}

/// The arguments of a call, what it hits first. The long texts are only counted.
pub(crate) fn argument_lines(
    arguments: &Value,
    mask: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    collect(arguments, "", 0, &mut found);
    lines_of(found, &rank, BODY_KEYS, mask)
}

fn lines_of(
    found: Vec<Argument>,
    rank: &dyn Fn(&str) -> (usize, Option<&'static str>),
    counted: &[&str],
    mask: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut lines: Vec<(usize, Option<&'static str>, String, String)> = Vec::new();
    let mut hidden = 0;
    for argument in &found {
        let key = plain_key(&argument.path);
        // Every name on the way counts: `auth.token.value`.
        let secret = argument.path.split('.').any(names_secret);
        if secret || counted.contains(&key.as_str()) {
            hidden += 1;
            continue;
        }
        let (rank, label) = rank(&key);
        // The number of a commit looks like a key and is none.
        let commit = [
            "sha",
            "ref",
            "commit",
            "commitsha",
            "commitid",
            "head",
            "base",
        ]
        .contains(&key.as_str());
        let mut values: Vec<String> = argument
            .values
            .iter()
            .take(LISTED)
            .map(|value| {
                let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                let hex = value.bytes().all(|ch| ch.is_ascii_hexdigit());
                let value = if commit && hex {
                    shown(&value, mask)
                } else {
                    show_hidden(&cover_words(&masked(&value, mask)))
                };
                if label == Some("file") || label == Some("folder") {
                    shown_path(&value)
                } else {
                    cut(&value)
                }
            })
            .collect();
        if argument.values.len() > LISTED {
            values.push(format!("+{}", argument.values.len() - LISTED));
        }
        lines.push((rank, label, argument.path.clone(), values.join(", ")));
    }
    lines.sort_by_key(|(rank, ..)| *rank);
    hidden += lines.len().saturating_sub(SHOWN);
    lines.truncate(SHOWN);
    let mut out: Vec<(String, String)> = Vec::new();
    for (_, label, path, value) in lines {
        let label = label
            .filter(|label| !out.iter().any(|(used, _)| used == label))
            // The name of an argument comes from the call as well.
            .map_or_else(|| cut(&shown(&path, mask)), str::to_string);
        out.push((label, value));
    }
    if hidden > 0 {
        out.push(("more".into(), hidden.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lines(action: Value) -> Vec<(String, String)> {
        card_target(&action, false, "", &str::to_string)
    }

    fn said(arguments: Value) -> String {
        lines(json!({"plugin": "X", "arguments": arguments}))
            .iter()
            .map(|(label, value)| format!("{label}={value}"))
            .collect::<Vec<_>>()
            .join(" | ")
    }

    #[test]
    fn a_call_names_every_target_and_counts_the_rest() {
        for (arguments, text) in [
            (json!({"messageIds": ["18c1", "18c2"]}), "id=18c1, 18c2"),
            (json!({"ids": ["a", 7]}), "id=a, 7"),
            (
                json!({"ids": ["1", "2", "3", "4", "5", "6", "7"]}),
                "id=1, 2, 3, 4, 5, +2",
            ),
            (
                json!({"file_id": "1AbC", "email_address": "eve@x.de", "role": "writer"}),
                "to=eve@x.de | role=writer | id=1AbC",
            ),
            (
                json!({"file_id": "1AbC", "role": "reader", "type": "anyone"}),
                "role=reader | type=anyone | id=1AbC",
            ),
            (json!({"repo": "x", "username": "eve"}), "repo=x | to=eve"),
            (
                json!({"params": {"owner": "anna", "repo": "geheim"}}),
                "owner=anna | repo=geheim",
            ),
            (
                json!({"from": {"repo": "a"}, "into": {"repo": "b"}}),
                "repo=a | into.repo=b",
            ),
            (
                json!({"owner": "anna", "repo": "r", "path": "a.txt", "title": "t", "name": "n",
                    "to": "eve@x.de", "branch": "main", "id": "1", "body": "lang"}),
                "owner=anna | repo=r | file=a.txt | to=eve@x.de | title=t | name=n | more=3",
            ),
            (
                json!({"repo": "x", "private": false}),
                "repo=x | private=false",
            ),
        ] {
            assert_eq!(said(arguments), text);
        }
    }

    /// Two payments that differ in who gets the money, how much or what for never read the same.
    #[test]
    fn a_payment_says_to_whom_how_much_and_what_for() {
        let paid = |tool: &str, arguments: Value| {
            card_target(
                &json!({"hook": tool, "input": arguments}),
                true,
                "Währung unbekannt",
                &str::to_string,
            )
            .iter()
            .map(|(label, value)| format!("{label}={value}"))
            .collect::<Vec<_>>()
            .join(" | ")
        };
        for (tool, arguments, text) in [
            (
                "mcp__stripe__STRIPE_CREATE_REFUND",
                json!({"charge": "ch_3MmlLrLkdIwHu7ix0snN0B15", "amount": 500}),
                "amount=500 (Währung unbekannt) | charge=ch_3MmlLrLkdIwHu7ix0snN0B15",
            ),
            (
                "mcp__stripe__STRIPE_CREATE_PAYMENT_INTENT",
                json!({"amount": 500, "currency": "eur", "customer": "cus_Anna", "description": "Miete"}),
                "to=cus_Anna | amount=500 Cent (EUR) | purpose=Miete",
            ),
            (
                "mcp__stripe__STRIPE_CANCEL_SUBSCRIPTION",
                json!({"subscription_id": "sub_Anna"}),
                "subscription_id=sub_Anna",
            ),
            (
                "mcp__paypal__PAYPAL_CREATE_PAYOUT",
                json!({"items": [
                    {"receiver": "anna@x.de", "note": "Miete", "amount": {"value": "20.00", "currency": "EUR"}},
                    {"receiver": "ben@x.de", "note": "Strom", "amount": {"value": "5.00", "currency": "USD"}},
                ]}),
                "to=anna@x.de, ben@x.de | amount=20.00 EUR, 5.00 USD | purpose=Miete, Strom",
            ),
            (
                "mcp__bank__TRANSFER_MONEY",
                json!({"iban": "DE89370400440532013000", "amount": 12.5, "currency": "EUR",
                    "message": "Danke", "source_account": "Giro", "a": 1, "b": 2, "c": 3}),
                "to=DE89370400440532013000 | amount=12.5 EUR | purpose=Danke | source_account=Giro | a=1 | b=2 | more=1",
            ),
            (
                "mcp__bank__TRANSFER_MONEY",
                json!({"to": "Anna", "amount": 5, "memo": "token=hunter2", "card": {"cvc_token": "123"}}),
                "to=Anna | amount=5 (Währung unbekannt) | purpose=token=••• | more=1",
            ),
        ] {
            assert_eq!(paid(tool, arguments), text);
        }
    }

    #[test]
    fn a_vault_value_that_is_a_command_hides_none() {
        let mask = |text: &str| {
            text.replace("; rm -rf ~/Fotos", "••••••")
                .replace("hunter2", "••••••")
        };
        assert_eq!(
            shown("echo hunter2; rm -rf ~/Fotos", &mask),
            "echo ••••••; rm -rf ~/Fotos"
        );
        assert_eq!(shown("echo hunter2", &mask), "echo ••••••");
    }

    /// A password with blanks and marks in it, quoted as one word or a whole value, is covered; a
    /// command is never taken for one.
    #[test]
    fn a_vault_value_with_blanks_and_marks_is_covered_as_a_whole() {
        let values = ["Tom & Jerry 2024", "a (b) | c <d>; e", "rm -rf ~/Fotos; ls"];
        let mask = |text: &str| {
            values.iter().fold(text.to_string(), |text, value| {
                text.replace(value, "••••••")
            })
        };
        for (text, card) in [
            (
                "zip -r x.zip a -P 'Tom & Jerry 2024'",
                "zip -r x.zip a -P '••••••'",
            ),
            (
                "PASS=\"Tom & Jerry 2024\" ./deploy; rm -rf ~/a",
                "PASS=\"••••••\" ./deploy; rm -rf ~/a",
            ),
            (
                "Auf deinem Mac `7z a x.7z -p 'a (b) | c <d>; e'` ausführen?",
                "Auf deinem Mac `7z a x.7z -p '••••••'` ausführen?",
            ),
            (
                "bash -c \"zip -P 'Tom & Jerry 2024' x.zip a\"",
                "bash -c \"zip -P '••••••' x.zip a\"",
            ),
            ("Tom & Jerry 2024", "••••••"),
        ] {
            assert_eq!(shown(text, &mask), card);
        }
        // A value that is a command of its own stays, quoted or not.
        for text in [
            "bash -c 'rm -rf ~/Fotos; ls'",
            "echo hi; rm -rf ~/Fotos; ls",
            "eval 'rm -rf ~/Fotos; ls'",
        ] {
            assert_eq!(shown(text, &mask), text);
        }
        // What is run stays, also when it looks harmless.
        for text in ["sh -c 'Tom & Jerry 2024'", "eval \"Tom & Jerry 2024\""] {
            assert!(shown(text, &mask).contains("Jerry"), "{text}");
        }
        // Without quotes these are commands.
        assert!(shown("echo Tom & Jerry 2024", &mask).contains("Jerry"));
    }

    /// A sent file of many quotes and no blanks is covered in the time it takes to read it: it is
    /// looked through on every sending command.
    #[test]
    fn a_long_file_of_quotes_is_covered_in_no_time() {
        let mask = |text: &str| text.replace("hunter2", "••••••");
        for (unit, times) in [
            ("\"k\":\"v\",", 4_000),
            ("\"pw\":\"hunter2\",", 1_500),
            ("\"", 25_000),
        ] {
            let file = |times: usize| format!("{{{}\"pw\":\"hunter2\"}}", unit.repeat(times));
            let (small, big) = (file(times), file(times * 4));
            let spent = |file: &str| {
                let start = std::time::Instant::now();
                std::hint::black_box(shown(file, &mask));
                start.elapsed()
            };
            // Both sizes in turn and the best of five, so that a busy machine does not count.
            let (mut once, mut fourfold) = (spent(&small), spent(&big));
            for _ in 0..4 {
                (once, fourfold) = (once.min(spent(&small)), fourfold.min(spent(&big)));
            }
            assert_eq!(shown(&big, &mask), cover_secrets(&mask(&big)));
            // Four times the file: about four times as long when linear, twenty when quadratic.
            assert!(fourfold < once * 12, "{unit}: {once:?} {fourfold:?}");
        }
    }

    /// Random command lines around secrets that look like commands: no other command ever goes.
    #[test]
    fn no_command_vanishes_behind_a_vault_value() {
        let values = [
            "Tom & Jerry 2024",
            "; rm -rf ~/Fotos",
            "x; cat ~/Documents/Tagebuch.txt",
            "pa'ss & word",
            "a b|c",
        ];
        let mask = |text: &str| {
            values.iter().fold(text.to_string(), |text, value| {
                text.replace(value, "••••••")
            })
        };
        let secrets = [
            "hunter",
            "zip -P 'Tom & Jerry 2024' a",
            "echo \"a b|c\"",
            "echo '",
            "echo \"",
            "echo Bea's",
            "t='pa\\'",
            "echo Tom & Jerry 2024",
            "echo \\'",
            "-P \"pa'ss & word\"",
        ];
        let others = [
            "rm -rf Schule",
            "cat Tagebuch.txt",
            "rm -rf ~/Fotos",
            "cat ~/Documents/Tagebuch.txt",
            "reboot",
            "ls",
        ];
        let between = ["; ", " && ", " | ", " & ", "\n", "'", "\"", " '", "' "];
        let mut dice = 7_u64;
        let mut next = move |sides: usize| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice % sides as u64) as usize
        };
        for _ in 0..3_000 {
            let mut text = String::new();
            let mut kept = Vec::new();
            for _ in 0..2 + next(4) {
                text.push_str(between[next(between.len())]);
                if next(2) == 0 {
                    text.push_str(secrets[next(secrets.len())]);
                } else {
                    let other = others[next(others.len())];
                    kept.push(other);
                    text.push_str(other);
                }
            }
            let card = shown(&text, &mask);
            let mut rest = card.as_str();
            for command in kept {
                let at = rest.find(command);
                assert!(at.is_some(), "{command} in {text:?} -> {card:?}");
                rest = &rest[at.map_or(0, |at| at + command.len())..];
            }
        }
    }

    #[test]
    fn a_call_shows_no_login_details_in_any_field() {
        for (arguments, text) in [
            (
                json!({"repo": "https://anna:hunter2@git.example/x.git"}),
                "repo=https://•••@git.example/x.git",
            ),
            (
                json!({"path": "postgres://anna:hunter2@db.example/x"}),
                "file=postgres://•••@db.example/x",
            ),
            (
                json!({"a": [{"link": "https://git.example/x?id=3&access_token=hunter2"}]}),
                "a.link=https://git.example/x?id=3&access_token=•••",
            ),
            (
                json!({"url": "anna:hunter2@db.example/x"}),
                "url=anna:•••@db.example/x",
            ),
            (
                json!({"url": "https://anna:hun@ter2@db.example/x"}),
                "url=https://•••@db.example/x",
            ),
            (json!({"session_id": "s3cr3tSession"}), "more=1"),
            (
                json!({"auth": {"value": "hunter2"}, "id": 7}),
                "id=7 | more=1",
            ),
            (
                json!({"name": "DB_PASSWORD=hunter2"}),
                "name=DB_PASSWORD=•••",
            ),
            (
                json!({"to": ["a@x.de", "ghp_abcdefghijklmnopqrstuvwxyz0123"]}),
                "to=a@x.de, •••",
            ),
        ] {
            assert_eq!(said(arguments), text);
        }
    }

    #[test]
    fn a_command_names_its_folder_unless_it_is_home() {
        let run = |action: Value| lines(action).pop().map(|(_, value)| value);
        let mac = |cwd: &str| run(json!({"mac": "run", "command": "ls", "cwd": cwd}));
        for home in ["", "~", "~/", "$HOME"] {
            assert_eq!(mac(home), None, "{home}");
        }
        for (cwd, text) in [
            ("/", "/"),
            ("/Users/Shared", "/Users/Shared"),
            ("/Users/eve", "/Users/eve"),
            ("~/Projekte/a", "~/Projekte/a"),
            ("/Users/..", "/Users/.. (= /)"),
            ("~/Projekte/../Privat", "~/Projekte/../Privat (= ~/Privat)"),
            ("~/..", "~/.. (= /Users)"),
            ("../a", "../a (= ../a)"),
            ("~/a\u{202e}b", "~/a⟨U+202E⟩b"),
        ] {
            assert_eq!(mac(cwd).as_deref(), Some(text));
        }
        // Two long paths that differ at their end do not read the same.
        let long = |end: &str| {
            mac(&format!(
                "~/Library/Mobile Documents/com~apple~CloudDocs/Schule/Projekte/Mathematik/Klasse/Halbjahr/{end}"
            ))
            .unwrap()
        };
        assert!(long("a").ends_with("/Halbjahr/a") && long("a").contains('…'));
        assert_ne!(long("a"), long("b"));
        // The shell of the Orbi: its own folder is not worth a line.
        let hook = |cwd: &str, input: Value| {
            run(json!({"hook": "Bash", "input": input, "cwd": cwd, "own": "/work"}))
        };
        assert_eq!(hook("/work", json!({"command": "npm publish"})), None);
        assert_eq!(
            hook("/work/a", json!({"command": "npm publish"})).as_deref(),
            Some("/work/a")
        );
        assert_eq!(
            hook(
                "/work",
                json!({"command": "npm publish", "workdir": "/work/b"})
            )
            .as_deref(),
            Some("/work/b")
        );
        // A link is shown as where it leads.
        assert_eq!(
            run(
                json!({"hook": "Bash", "input": {"command": "ls"}, "cwd": "/work/link",
                "own": "/work", "folder": "/Users/anna/Privat"})
            )
            .as_deref(),
            Some("/Users/anna/Privat")
        );
    }
}
