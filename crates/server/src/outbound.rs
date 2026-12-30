use crate::approvals::{
    BCC_KEYS, BODY_KEYS, CC_KEYS, GUEST_KEYS, Risk, SUBJECT_KEYS, TO_KEYS, argument_key,
    user_said_covers,
};
use crate::error::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub channel: String,
    pub recipients: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cc: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bcc: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Value>,
    /// Files of this Orbi's chat that go out with the message. Only the server fills this, from
    /// ids it checked (`App::draft_files`); the card shows every one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<DraftFile>,
    /// The mail this draft answers (step 7). Only the server fills this, from its own mail events
    /// (`botctl draft --reply-to`): the Orbi never names the thread, the quote or the sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<InReplyTo>,
    /// The mailbox a mail goes out from, as the card shows it. Only the server fills this; what
    /// the user saw is what sends, never another connected mailbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Mailbox>,
}

/// A connected mail account of the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    pub account_id: String,
    pub toolkit: String,
    /// What the card shows: the address, else the name of the account.
    pub name: String,
    /// The address; empty when it is unknown. An account connected again has a new id, but the
    /// same address.
    #[serde(default)]
    pub email: String,
}

impl Mailbox {
    /// Only the id is known (the Orbi named it): the rest is looked up before the card is made.
    fn named(account_id: &str) -> Self {
        Self {
            account_id: account_id.into(),
            toolkit: String::new(),
            name: String::new(),
            email: String::new(),
        }
    }
}

/// The mail a draft answers, as the card shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InReplyTo {
    pub event_id: i64,
    pub thread_id: Option<String>,
    pub message_id: Option<String>,
    pub from: String,
    pub at: i64,
    /// The start of the mail, at most 500 characters, one line.
    pub quote: String,
}

impl InReplyTo {
    /// What makes two drafts answers to the same mail: the thread, else the message.
    fn key(&self) -> String {
        self.thread_id
            .clone()
            .or_else(|| self.message_id.clone())
            .unwrap_or_else(|| self.event_id.to_string())
    }
}

/// An attached file as the card shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftFile {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub size: i64,
}

/// At most this many files go out with one message.
const MAX_DRAFT_FILES: usize = 10;

/// What one draft may hold: people in one field, characters of one of them, of the subject and of
/// the text. More is refused, never cut: nobody would notice who or what is missing.
const MAX_PEOPLE: usize = 500;
const MAX_PERSON: usize = 500;
const MAX_SUBJECT: usize = 1000;
const MAX_BODY: usize = 100_000;

/// `attachments: [id]` of a request: `None` when the key is absent.
pub fn attachment_ids(v: &Value) -> Result<Option<Vec<String>>, ApiError> {
    let Some(list) = v.get("attachments").filter(|list| !list.is_null()) else {
        return Ok(None);
    };
    let bad = || {
        ApiError::bad(
            "draft_attachment_unknown",
            format!("attachments must be a list of at most {MAX_DRAFT_FILES} attachment ids"),
        )
    };
    let list = list
        .as_array()
        .filter(|list| list.len() <= MAX_DRAFT_FILES)
        .ok_or_else(bad)?;
    let mut ids: Vec<String> = Vec::new();
    for id in list {
        let id = id.as_str().ok_or_else(bad)?;
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_string());
        }
    }
    Ok(Some(ids))
}

/// The plugin (MCP server or connector) a tool belongs to: `mcp__<server>__<tool>` or
/// `connector:<server>:<tool>`. Only such a tool can send a draft again; a shell or a file tool
/// has nothing to send with, so its outward call is an approval card, never a draft.
pub fn plugin_server(tool: &str) -> Option<&str> {
    tool.strip_prefix("mcp__")
        .and_then(|name| name.split_once("__").map(|part| part.0))
        .or_else(|| {
            tool.strip_prefix("connector:")
                .and_then(|name| name.split_once(':').map(|part| part.0))
        })
        .filter(|server| !server.is_empty())
}

impl Draft {
    pub fn from_request(v: &Value) -> Result<Self, ApiError> {
        let draft = Self::parse(v)?;
        draft.check_size(None)?;
        Ok(draft)
    }

    /// Refuses a draft that holds too much. Of a changed one (`before`) only what the change made
    /// larger counts: a plugin's own call may hold more, and it goes out as the card shows it.
    fn check_size(&self, before: Option<&Self>) -> Result<(), ApiError> {
        let refuse = |field: &str, most: usize, what: &str| {
            Err(ApiError::bad(
                "draft_too_long",
                format!("{field} is too long: at most {most} {what}. Nothing was cut or sent."),
            ))
        };
        let people = [
            (
                "recipients",
                &self.recipients,
                before.map(|b| &b.recipients),
            ),
            ("cc", &self.cc, before.map(|b| &b.cc)),
            ("bcc", &self.bcc, before.map(|b| &b.bcc)),
        ];
        for (field, now, old) in people {
            if now.len() > MAX_PEOPLE.max(old.map_or(0, Vec::len)) {
                return refuse(field, MAX_PEOPLE, "addresses");
            }
            let known = |one: &String| old.is_some_and(|old| old.iter().any(|o| o.trim() == one));
            if now
                .iter()
                .any(|one| one.chars().count() > MAX_PERSON && !known(one))
            {
                return refuse(field, MAX_PERSON, "characters for each address");
            }
        }
        let length = |text: &str| text.chars().count();
        let subject = |draft: &Self| draft.subject.as_deref().map_or(0, length);
        if subject(self) > MAX_SUBJECT.max(before.map_or(0, subject)) {
            return refuse("subject", MAX_SUBJECT, "characters");
        }
        if length(&self.body) > MAX_BODY.max(before.map_or(0, |b| length(&b.body))) {
            return refuse("body", MAX_BODY, "characters");
        }
        Ok(())
    }

    /// The fields of a request as they are, whatever their size (`check_size`).
    fn parse(v: &Value) -> Result<Self, ApiError> {
        let channel = text(v, "channel")?.chars().take(60).collect();
        let body = text(v, "body")?.to_string();
        let list = |key: &str| {
            v[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect::<Vec<String>>()
        };
        let recipients = list("recipients");
        if recipients.is_empty() {
            return Err("At least one recipient is required".into());
        }
        let (cc, bcc) = (list("cc"), list("bcc"));
        let subject = v["subject"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        // The Orbi may name a plugin tool to send with, but never trust it: it must be a
        // message or post tool, and its arguments are rebuilt from what the card shows.
        let delivery = v["delivery"]
            .is_object()
            .then(|| checked_delivery(&v["delivery"]))
            .transpose()?;
        let mut draft = Self {
            channel,
            recipients,
            cc,
            bcc,
            subject,
            body,
            delivery,
            // Ids from the request are resolved by `App::draft_from_request`, never here.
            attachments: Vec::new(),
            in_reply_to: None,
            sender: None,
        };
        draft.sync_delivery();
        Ok(draft)
    }

    pub fn from_tool(tool: &str, input: &Value, risk: &Risk) -> Self {
        let server = plugin_server(tool).unwrap_or("plugin");
        // Only plain text, numbers and lists of text fill a card field. A nested address stays
        // out of the map and is shown as it is (`extra_arguments`).
        let listed = |value: &Value| match value {
            Value::String(text) => !text.trim().is_empty(),
            Value::Array(items) => !items.is_empty() && items.iter().all(Value::is_string),
            Value::Number(_) => true,
            _ => false,
        };
        let filled = |value: &Value| value.as_str().is_some_and(|text| !text.trim().is_empty());
        // An event goes to its guests.
        let recipient_key = argument_key(input, TO_KEYS, listed)
            .or_else(|| argument_key(input, GUEST_KEYS, listed));
        let cc_key = argument_key(input, CC_KEYS, listed);
        let bcc_key = argument_key(input, BCC_KEYS, listed);
        let subject_key = argument_key(input, SUBJECT_KEYS, filled);
        let body_key = argument_key(input, BODY_KEYS, filled);
        let addresses = |key: Option<&str>, split: bool| match key.map(|key| &input[key]) {
            Some(Value::String(text)) if split => text
                .split([',', ';'])
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect(),
            Some(Value::String(text)) => vec![text.clone()],
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect(),
            Some(Value::Number(number)) => vec![number.to_string()],
            _ => Vec::new(),
        };
        let mut recipients: Vec<String> = addresses(recipient_key, false);
        if recipients.is_empty() {
            recipients = crate::approvals::guests(input);
        }
        if recipients.is_empty() {
            recipients.push(NO_RECIPIENT.into());
        }
        let (cc, bcc) = (addresses(cc_key, true), addresses(bcc_key, true));
        let subject = subject_key.and_then(|key| input[key].as_str().map(String::from));
        let body = body_key
            .and_then(|key| input[key].as_str().map(String::from))
            .or_else(|| match risk {
                Risk::Ask { text, .. } => Some(text.clone()),
                Risk::Free => None,
            })
            .unwrap_or_else(|| "Ausgehende Nachricht".into());
        // A field the call leaves out can still be filled on the card, except the recipient and
        // the text: there the tool uses an argument of its own.
        let mut map = json!({});
        for (field, key, default) in [
            ("recipients", recipient_key, None),
            ("cc", cc_key, Some("cc")),
            ("bcc", bcc_key, Some("bcc")),
            ("subject", subject_key, Some("subject")),
            ("body", body_key, None),
        ] {
            if let Some(key) = key.or(default.filter(|key| input[*key].is_null())) {
                map[field] = json!(key);
            }
        }
        let mut arguments = input.clone();
        if let Some(object) = arguments.as_object_mut() {
            object.remove("user_id");
            object.remove("connected_account_id");
        }
        Self {
            channel: server.into(),
            recipients,
            cc,
            bcc,
            subject,
            body,
            delivery: Some(json!({
                "plugin": server,
                "tool": tool,
                "connectedAccountId": input["connected_account_id"].clone(),
                "arguments": arguments,
                "argumentMap": map
            })),
            attachments: Vec::new(),
            in_reply_to: None,
            sender: None,
        }
    }

    /// The same message to the same people with the same subject through the same plugin action,
    /// so a new version. Another subject is another message: both cards stay. Without a subject
    /// only a card of the same turn counts as older version; the placeholder recipient never does.
    /// Two cards that share no file bring different files, so both stay, too.
    fn replaced_by(&self, newer: &Draft, same_turn: bool) -> bool {
        let subject = |draft: &Draft| draft.subject.as_deref().unwrap_or("").trim().to_lowercase();
        let people = |draft: &Draft| {
            let mut list: Vec<String> = draft
                .recipients
                .iter()
                .map(|name| name.trim().to_lowercase())
                .collect();
            list.sort();
            list
        };
        let placeholder = |draft: &Draft| draft.recipients.iter().any(|name| name == NO_RECIPIENT);
        let named = |draft: &Draft, name: &str| draft.attachments.iter().any(|f| f.name == name);
        let other_files = !self.attachments.is_empty()
            && !newer.attachments.is_empty()
            && !self.attachments.iter().any(|old| named(newer, &old.name));
        self.channel == newer.channel
            && !other_files
            && !placeholder(self)
            && !placeholder(newer)
            && (same_turn || !subject(self).is_empty())
            && subject(self) == subject(newer)
            && people(self) == people(newer)
            && self.delivery.as_ref().and_then(delivery_tool)
                == newer.delivery.as_ref().and_then(delivery_tool)
            && self.in_reply_to.as_ref().map(InReplyTo::key)
                == newer.in_reply_to.as_ref().map(InReplyTo::key)
    }

    pub fn from_card(card: &Value) -> Option<Self> {
        (card["kind"] == "draft")
            .then(|| serde_json::from_value(card.clone()).ok())
            .flatten()
    }

    pub fn card(&self, status: &str) -> Value {
        let mut card = json!(self);
        card["kind"] = json!("draft");
        card["status"] = json!(status);
        card["options"] = json!(["Senden", "Bearbeiten", "Verwerfen"]);
        card["extraArguments"] = json!(self.extra_arguments());
        card
    }

    /// Every argument the delivery sends that no field of the card shows (attachments, a second
    /// address field, a thread id), so nothing goes out unseen.
    fn extra_arguments(&self) -> Vec<Value> {
        let Some(delivery) = &self.delivery else {
            return Vec::new();
        };
        let map = delivery["argumentMap"].as_object();
        delivery["arguments"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, value)| {
                !value.is_null() && !map.is_some_and(|map| map.values().any(|key| key == *name))
            })
            .map(|(name, value)| {
                let value = value
                    .as_str()
                    .map_or_else(|| value.to_string(), String::from);
                json!({"name": name, "value": value})
            })
            .collect()
    }

    pub fn edit(&mut self, v: &Value) -> Result<(), ApiError> {
        let before = self.clone();
        let mut merged = json!(self);
        // The stored delivery was checked when it was created; it is put back below.
        if let Some(object) = merged.as_object_mut() {
            object.remove("delivery");
        }
        for key in ["channel", "recipients", "cc", "bcc", "subject", "body"] {
            if v.get(key).is_some() {
                merged[key] = v[key].clone();
            }
        }
        let delivery = self.delivery.clone();
        let edited = Self::parse(&merged)?;
        edited.check_size(Some(&before))?;
        *self = edited;
        self.delivery = delivery;
        // Files change only through `App::edit_draft`, which checks the ids.
        self.attachments = before.attachments.clone();
        // The mail this answers is the server's fact, not a card field.
        self.in_reply_to = before.in_reply_to.clone();
        self.sender = before.sender.clone();
        self.sync_delivery();
        // A changed field that fills no argument would look sent while the old value goes out.
        let changed = [
            ("recipients", self.recipients != before.recipients),
            ("cc", self.cc != before.cc),
            ("bcc", self.bcc != before.bcc),
            ("subject", self.subject != before.subject),
            ("body", self.body != before.body.trim()),
        ];
        if let Some(delivery) = &self.delivery
            && changed
                .iter()
                .any(|(field, changed)| *changed && delivery["argumentMap"][*field].is_null())
        {
            *self = before;
            return Err(ApiError::bad(
                "draft_field_fixed",
                "The plugin action has no argument this card field could change",
            ));
        }
        Ok(())
    }

    fn sync_delivery(&mut self) {
        let Some(delivery) = self.delivery.as_mut() else {
            return;
        };
        let Some(mut map) = delivery["argumentMap"].as_object().cloned() else {
            return;
        };
        for key in ["cc", "bcc"] {
            if !map.contains_key(key) && delivery["arguments"][key].is_null() {
                map.insert(key.into(), json!(key));
            }
        }
        delivery["argumentMap"] = json!(map);
        for (field, key) in map {
            let Some(key) = key.as_str() else {
                continue;
            };
            let value = match field.as_str() {
                "recipients" => {
                    let argument = &delivery["arguments"][key];
                    if argument.is_number() && self.recipients == [argument.to_string()] {
                        continue;
                    }
                    if argument.is_array() {
                        json!(self.recipients)
                    } else {
                        json!(self.recipients.join(", "))
                    }
                }
                "cc" | "bcc" => {
                    let list = if field == "cc" { &self.cc } else { &self.bcc };
                    if list.is_empty() && delivery["arguments"][key].is_null() {
                        continue;
                    }
                    if delivery["arguments"][key].is_string() {
                        json!(list.join(", "))
                    } else {
                        json!(list)
                    }
                }
                "subject" if self.subject.is_none() && delivery["arguments"][key].is_null() => {
                    continue;
                }
                "subject" => json!(self.subject),
                "body" => json!(self.body),
                _ => continue,
            };
            delivery["arguments"][key] = value;
        }
    }

    /// The risk the approval mode decides on: a public post counts as its delivery tool's own
    /// risk, and files that go along are named.
    fn send_risk(&self, public_post: Option<&Value>) -> Risk {
        let mut risk = public_post
            .and_then(|delivery| {
                let tool = delivery_tool(delivery)?;
                Some(crate::approvals::classify_tool(
                    &tool,
                    &delivery["arguments"],
                ))
            })
            .filter(|risk| *risk != Risk::Free)
            .unwrap_or_else(|| self.risk());
        if let Risk::Ask { detail, .. } = &mut risk
            && !self.attachments.is_empty()
        {
            let names: Vec<&str> = self.attachments.iter().map(|f| f.name.as_str()).collect();
            *detail = Some(format!(
                "Anhänge: {}\n{}",
                names.join(", "),
                detail.as_deref().unwrap_or_default()
            ));
        }
        risk
    }

    /// The whole message, for the reviewer: the card and its detail hold only the start.
    fn review_content(&self, public_post: Option<&Value>) -> String {
        let mut content = format!(
            "Subject: {}\n\n{}",
            self.subject.as_deref().unwrap_or_default(),
            self.body
        );
        if let Some(delivery) = public_post {
            content = format!("{}\n\n{content}", delivery["arguments"]);
        }
        content
    }

    pub fn risk(&self) -> Risk {
        let risk = crate::approvals::outbound(
            &self.channel,
            &self.recipients,
            &self.cc,
            &self.bcc,
            &self.body,
        );
        let files: Vec<&str> = self.attachments.iter().map(|f| f.name.as_str()).collect();
        let handed = json!([self.subject, self.body, files]);
        crate::approvals::with_logins(risk, &handed, &self.recipients)
    }
}

/// What the batch card needs to know about one send (`App::batch_send`).
pub(crate) struct BatchSend {
    pub risk: Risk,
    pub content: String,
    pub covered: bool,
    pub reply: bool,
}

/// A reply to a mail: the draft names one, or its delivery answers one.
fn answers_mail(draft: &Draft) -> bool {
    draft.in_reply_to.is_some()
        || draft.delivery.as_ref().is_some_and(|delivery| {
            delivery_tool(delivery).is_some_and(|tool| is_mail_reply(&tool, &delivery["arguments"]))
        })
}

/// Whether a plugin tool answers a mail: a reply tool of a mail service, or a mail tool that
/// names the thread or message it goes to. No approval mode sends one (ADR 29 D6): a mail from
/// a stranger must not get itself answered.
pub fn is_mail_reply(tool: &str, arguments: &Value) -> bool {
    let tool = tool.to_ascii_lowercase();
    if !tool.contains("mail") && !tool.contains("outlook") {
        return false;
    }
    let name = tool.rsplit("__").next().unwrap_or_default();
    name.contains("reply")
        || [
            "thread_id",
            "threadid",
            "message_id",
            "messageid",
            "in_reply_to",
            "inreplyto",
        ]
        .iter()
        .any(|wanted| {
            arguments.as_object().is_some_and(|object| {
                object.iter().any(|(key, value)| {
                    key.eq_ignore_ascii_case(wanted)
                        && value.as_str().is_some_and(|id| !id.trim().is_empty())
                })
            })
        })
}

/// The tool a delivery runs, named the way the approval rules know plugin tools.
fn delivery_tool(delivery: &Value) -> Option<String> {
    let plugin = delivery["plugin"].as_str().unwrap_or("composio");
    let tool = delivery["tool"].as_str()?.trim();
    (!tool.is_empty()).then(|| {
        if tool.starts_with("mcp__") {
            tool.to_string()
        } else {
            format!("mcp__{plugin}__{tool}")
        }
    })
}

/// Whether the delivery's tool is a plain message (not a public post). `Draft::risk` describes a
/// message to the card's recipients, so only such a delivery may go out on the user's words.
fn delivery_is_message(delivery: &Value) -> bool {
    delivery_tool(delivery).is_some_and(|tool| {
        matches!(
            crate::approvals::classify_tool(&tool, &delivery["arguments"]),
            Risk::Ask {
                reason: crate::approvals::RiskReason::Message,
                ..
            }
        )
    })
}

/// Whether the delivery's tool sends a message or posts something. Anything else (a
/// deletion, a payment, a read) must never run behind a harmless-looking draft card.
pub fn delivery_sends_message(delivery: &Value) -> bool {
    delivery_tool(delivery).is_some_and(|tool| {
        matches!(
            crate::approvals::classify_tool(&tool, &delivery["arguments"]),
            Risk::Ask {
                reason: crate::approvals::RiskReason::Message
                    | crate::approvals::RiskReason::Publish,
                ..
            }
        )
    })
}

fn checked_delivery(delivery: &Value) -> Result<Value, String> {
    let mut delivery = delivery.clone();
    if !delivery["arguments"].is_object() {
        delivery["arguments"] = json!({});
    }
    let Some(map) = delivery["argumentMap"].as_object().cloned() else {
        return Err("delivery needs an argumentMap".into());
    };
    let mapped = |field: &str| map.get(field).and_then(Value::as_str).map(str::to_owned);
    if mapped("recipients").is_none() || mapped("body").is_none() {
        return Err("delivery argumentMap must map recipients and body".into());
    }
    // A card field may only fill the argument it is named after. Otherwise a subject mapped
    // onto `bcc` (or a tool's own extra-recipient field) would hide an address.
    for (field, allowed) in [
        ("cc", &["cc"][..]),
        ("bcc", &["bcc"]),
        ("subject", &["subject", "title"]),
        ("body", &["body", "text", "message", "content"]),
    ] {
        if mapped(field).is_some_and(|key| !allowed.contains(&key.as_str())) {
            return Err(format!(
                "delivery argumentMap cannot map {field} to that argument"
            ));
        }
    }
    if mapped("recipients").is_some_and(|key| {
        [
            "cc", "bcc", "subject", "title", "body", "text", "message", "content",
        ]
        .contains(&key.as_str())
    }) {
        return Err("delivery argumentMap cannot map recipients to that argument".into());
    }
    // Two card fields on one argument key would let a later field overwrite an earlier one
    // (a subject written over the recipient). Unmapped cc/bcc fill "cc"/"bcc" by default.
    let fields = ["recipients", "cc", "bcc", "subject", "body"];
    let mut keys: Vec<String> = fields
        .into_iter()
        .filter_map(|field| match (mapped(field), field) {
            (Some(key), _) => Some(key),
            (None, "cc" | "bcc") => Some(field.to_owned()),
            (None, _) => None,
        })
        .collect();
    keys.sort();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("delivery argumentMap must give every card field its own argument".into());
    }
    // Only arguments the card fills may reach the tool. Anything else the Orbi passed
    // (a second address field, a different channel) would be sent without being shown.
    let shown: Vec<String> = ["recipients", "cc", "bcc", "subject", "body"]
        .into_iter()
        .filter_map(mapped)
        .collect();
    if let Some(arguments) = delivery["arguments"].as_object_mut() {
        arguments.retain(|key, _| shown.contains(key));
    }
    if !delivery_sends_message(&delivery) {
        return Err("delivery must be a message or post tool".into());
    }
    Ok(delivery)
}

pub trait Sender: Send + Sync {
    fn send(&self, bot_id: &str, draft: &Draft) -> Result<(), ApiError>;

    /// The draft with everything decided that `send` would else decide later, and the name of
    /// the account it goes out with.
    fn pin(&self, draft: &Draft) -> Result<(Draft, Option<String>), ApiError> {
        Ok((draft.clone(), None))
    }

    /// The mailbox a mail draft goes out from, for its card. `None`: it is no mail of a connected
    /// mailbox. An error: a named mailbox is not connected, or nobody can say it now.
    fn mailbox(&self, draft: &Draft) -> Result<Option<Mailbox>, ApiError> {
        Ok(draft.sender.clone())
    }
}

pub struct Unavailable;

impl Sender for Unavailable {
    fn send(&self, _bot_id: &str, draft: &Draft) -> Result<(), ApiError> {
        Err(ApiError::upstream(
            "no_sender",
            format!(
                "No connected plugin can send this {} draft yet",
                draft.channel
            ),
        ))
    }
}

pub fn explicitly_requested(origin: Option<&str>, quote: &str, request: &str, risk: &Risk) -> bool {
    if forced_draft(origin) || quote.trim().is_empty() {
        return false;
    }
    user_said_covers(quote.trim(), request, risk)
}

/// The recipient shown when a call names none.
const NO_RECIPIENT: &str = "Empfänger siehe Nachricht";

/// Only a turn with the user's own words can send without a draft. A first run (`wake`) cannot:
/// its text holds the name of the Orbi that created this one, which an Orbi chooses.
pub fn forced_draft(origin: Option<&str>) -> bool {
    !matches!(origin, Some("user" | "group"))
}

/// A send that broke off after it was out: it may have gone through.
pub(crate) const UNCLEAR: &str =
    "Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.";

/// What the Orbi reads when its new draft took the place of an older card.
const REPLACED_NOTE: &str = " Er ersetzt den älteren, noch nicht gesendeten Entwurf an dieselben Empfänger: Dessen Karte ist weg. Sollten beide rausgehen, gib ihnen verschiedene Betreffe.";

impl crate::runner::App {
    /// The files behind attachment ids: each must exist and belong to this Orbi's chat. Name,
    /// type and size come from the store, never from the request.
    pub fn draft_files(&self, bot_id: &str, ids: &[String]) -> Result<Vec<DraftFile>, ApiError> {
        ids.iter()
            .map(|id| {
                self.db
                    .attachment(id)
                    .filter(|file| file.bot_id == bot_id)
                    .map(|file| {
                        if crate::attachments::is_folder(&file.media_type) {
                            Err(ApiError::bad(
                                "draft_attachment_folder",
                                "A folder cannot go out with a message. Send single files.",
                            ))
                        } else {
                            Ok(file)
                        }
                    })
                    .transpose()?
                    .map(|file| DraftFile {
                        id: file.id,
                        name: file.name,
                        media_type: file.media_type,
                        size: file.size,
                    })
                    .ok_or_else(|| ApiError::bad("draft_attachment_unknown", "Unknown attachment"))
            })
            .collect()
    }

    /// `risk` of sending `draft`, with what its attachments hold: a renamed `.env` is one, too.
    fn with_attached(&self, bot_id: &str, draft: &Draft, risk: Risk) -> Risk {
        /// No file with login details is bigger.
        const MOST: u64 = 256 * 1024;
        let dir = self.attachment_dir(bot_id);
        let held: Vec<String> = draft
            .attachments
            .iter()
            .filter(|file| u64::try_from(file.size).is_ok_and(|size| size <= MOST))
            .filter_map(|file| self.db.attachment(&file.id))
            .filter_map(|file| {
                crate::attachments::read_plain(&dir, &crate::attachments::stored_entry(&file)).ok()
            })
            .filter_map(|bytes| String::from_utf8(bytes).ok())
            .collect();
        crate::approvals::with_logins(risk, &json!(held), &draft.recipients)
    }

    /// A draft from a request body of this Orbi, with its attachments resolved. `replyTo` (a mail
    /// event of this Orbi's own routine) makes it an answer: the server sets recipient, subject,
    /// thread and the way it is sent.
    pub fn draft_from_request(&self, bot_id: &str, v: &Value) -> Result<Draft, ApiError> {
        let ids = attachment_ids(v)?;
        let reply = crate::mail::reply::event_of(self, bot_id, v)?;
        let mut body = v.clone();
        if let (Some((event, _)), Some(object)) = (&reply, body.as_object_mut()) {
            // The sender of the mail is the one recipient; the Orbi's own address list is ignored.
            object.insert("recipients".into(), json!([event.from_addr]));
            object.remove("delivery");
        }
        let mut draft = Draft::from_request(&body)?;
        if let Some((event, trigger)) = &reply {
            crate::mail::reply::apply(&mut draft, event, trigger)?;
        }
        if let Some(ids) = ids {
            draft.attachments = self.draft_files(bot_id, &ids)?;
        }
        // The mailbox the Orbi names (`--account` without a tool); an answer has its own.
        let account = v["account"].as_str().map(str::trim).unwrap_or("");
        if !account.is_empty() && reply.is_none() && draft.delivery.is_none() {
            draft.sender = Some(Mailbox::named(account));
        }
        Ok(draft)
    }

    pub fn create_draft(
        &self,
        bot_id: &str,
        draft: &Draft,
    ) -> crate::db::DbResult<crate::db::Message> {
        self.place_draft(bot_id, draft, None).map(|(card, _)| card)
    }

    /// The card of a draft with the mailbox it goes out from. The network is asked before the
    /// card is there: nothing writes over a card the user may already be sending.
    pub fn open_draft(&self, bot_id: &str, draft: &Draft) -> Result<crate::db::Message, ApiError> {
        let mut draft = draft.clone();
        draft.sender = self.mailbox_of(&draft)?;
        Ok(self.create_draft(bot_id, &draft)?)
    }

    /// The mailbox for the card. A mailbox the Orbi named has to be there; else the card comes
    /// without one, and the check before sending asks again.
    fn mailbox_of(&self, draft: &Draft) -> Result<Option<Mailbox>, ApiError> {
        let sender = self
            .outbound
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .mailbox(draft);
        match sender {
            Err(error) if draft.sender.is_some() => Err(error),
            sender => Ok(sender.ok().flatten()),
        }
    }

    /// The new card (with `error`, when it cannot be sent as things are) and how many older
    /// cards it replaced.
    fn place_draft(
        &self,
        bot_id: &str,
        draft: &Draft,
        error: Option<&ApiError>,
    ) -> crate::db::DbResult<(crate::db::Message, usize)> {
        self.mark_card(bot_id);
        let turn = self.current_turn(bot_id);
        let mut card = draft.card("draft");
        card["turn"] = json!(turn);
        if let Some(error) = error {
            card["error"] = json!(error.error);
            card["errorCode"] = json!(error.code);
        }
        let message = self.add_card(bot_id, card)?;
        let replaced = self.replace_older_drafts(bot_id, message.id, draft, turn);
        Ok((message, replaced))
    }

    /// A new version of a draft (same Orbi, same chat, same kind of message to the same
    /// recipients) makes the unsent older card obsolete: its status becomes `replaced`, so it
    /// can no longer be sent. A card the user already changed stays as it is. Gives the number
    /// of replaced cards.
    fn replace_older_drafts(
        &self,
        bot_id: &str,
        new_id: i64,
        draft: &Draft,
        turn: Option<i64>,
    ) -> usize {
        let mut replaced = 0;
        let _guard = self
            .draft_ops
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for mut message in self.db.messages_page(bot_id, Some(new_id), 50, None) {
            let Some(card) = message.card.as_ref() else {
                continue;
            };
            if card["status"] != "draft" || card["edited"] == true {
                continue;
            }
            let Some(old) = Draft::from_card(card) else {
                continue;
            };
            let same_turn = turn.is_some() && card["turn"].as_i64() == turn;
            if !old.replaced_by(draft, same_turn) {
                continue;
            }
            let card = message.card.as_mut().expect("draft card checked");
            card["status"] = json!("replaced");
            if self.db.set_card(message.id, card).is_ok() {
                replaced += 1;
                self.push_message(&message);
            }
        }
        replaced
    }

    /// A message the Orbi sent by itself makes its unsent card obsolete: with "Senden" on it the
    /// same message would go out twice.
    pub(crate) fn close_sent_drafts(&self, bot_id: &str, sent: &Draft) {
        let turn = self.current_turn(bot_id);
        self.replace_older_drafts(bot_id, i64::MAX, sent, turn);
    }

    /// `botctl send`: out at once on the user's words or when the approval mode allows it
    /// (ADR 33), else a draft card.
    pub async fn request_send(
        self: &std::sync::Arc<Self>,
        bot_id: &str,
        draft: &Draft,
    ) -> Result<Value, ApiError> {
        let origin = self.run_origin(bot_id);
        let request = self.current_request(bot_id).unwrap_or_else(|| {
            self.db
                .last_message(bot_id, "user")
                .map(|message| message.text)
                .unwrap_or_default()
        });
        let risk = draft.risk();
        // A ticked send item of a batch card goes out as it is, also in a routine (ADR 34).
        // Its item holds the send tool and the account: what it was allowed for is what goes out.
        let pinned = if self
            .db
            .has_batch_item(bot_id, "send", self.batch_since(bot_id))?
        {
            let (app, plain) = (self.clone(), draft.clone());
            tokio::task::spawn_blocking(move || app.pin_send(&plain))
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };
        let exact = pinned.as_ref().map_or(draft, |(draft, _)| draft);
        let serialized = serde_json::to_value(exact).map_err(|e| {
            ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        })?;
        let action = crate::approval_batch::Action::Send { draft: &serialized };
        let used = match self.redeem(bot_id, &action, &self.batch_send(bot_id, exact).risk) {
            crate::approval_batch::Redeem::Use { .. } => true,
            crate::approval_batch::Redeem::Waiting { .. } => {
                return Ok(
                    json!({"status":"pending", "message":"Noch keine Entscheidung. Beende deinen Turn; die Entscheidung kommt als [event]."}),
                );
            }
            crate::approval_batch::Redeem::Denied { .. } => {
                return Ok(json!({"status":"denied", "message":"Abgelehnt. Tu es nicht."}));
            }
            crate::approval_batch::Redeem::Gate => false,
        };
        let public_post = draft
            .delivery
            .as_ref()
            .filter(|delivery| !delivery_is_message(delivery));
        // The user's words cover no file (it leaves the chat only after they saw it), no public
        // post (the risk below only knows the card's channel and recipients) and nothing from a
        // background turn.
        let said = !used
            && !forced_draft(origin.as_deref())
            && public_post.is_none()
            && draft.attachments.is_empty()
            && self.allowed_without_card(bot_id, &risk, &request).is_some();
        // A reply to a mail is always a draft: nothing answers a stranger's mail without
        // "Senden" (ADR 29 D6).
        let reply = answers_mail(draft);
        let by_mode = !used && !said && !reply && !self.must_ask(bot_id, &risk) && {
            let full = self.with_attached(bot_id, draft, draft.send_risk(public_post));
            let content = draft.review_content(public_post);
            self.mode_allows_showing(bot_id, &full, &content).await
        };
        let going = if used { exact } else { draft }.clone();
        let background = forced_draft(origin.as_deref());
        let (app, bot_id, draft) = (self.clone(), bot_id.to_string(), going);
        tokio::task::spawn_blocking(move || {
            let mut unnamed = false;
            if used || !reply && (said || by_mode) {
                match app.deliver(&bot_id, &draft) {
                    Ok(()) => {
                        app.close_sent_drafts(&bot_id, &draft);
                        return Ok(json!({"status":"sent", "message":"Gesendet."}));
                    }
                    // No account can send it: without the user's words it stays a draft.
                    Err(error) if (by_mode || used) && error.code == "no_sender" => {}
                    // Nobody reads along: the user gets the card, not only the Orbi an error.
                    Err(error) if background && error.code == "mailbox_unclear" => unnamed = true,
                    // The Orbi would try again by itself.
                    Err(error) if error.code == "send_unclear" => {
                        return Err(ApiError::timeout("send_unclear", app.unclear_send()));
                    }
                    Err(error) => return Err(error),
                }
            }
            // Nobody can send it yet: the card and the Orbi say so now, not only after "Senden".
            // Asked before the card is there, so nothing writes over a card that is being sent.
            let missing = app
                .pin_send(&draft)
                .err()
                .filter(|error| error.code == "no_sender");
            let mut draft = draft;
            if missing.is_none() {
                draft.sender = app.mailbox_of(&draft)?;
            }
            let (message, replaced) = app.place_draft(&bot_id, &draft, missing.as_ref())?;
            let mut note = if missing.is_some() {
                format!(
                    "Entwurf erstellt, aber gerade kann ihn nichts senden: Es ist kein passendes Konto oder Plugin verbunden. Sag {} genau das: Ein Mailkonto (Gmail oder Outlook) wird unter Einstellungen → Plugins verbunden, erst danach geht „Senden“. Versprich nicht, dass die Nachricht rausgeht.",
                    app.user().dat()
                )
            } else {
                format!(
                    "Entwurf erstellt. {} kann ihn bearbeiten, senden oder verwerfen.",
                    crate::prompt::capitalize(&app.user().nom())
                )
            };
            if let Some(sender) = &draft.sender {
                note.push_str(&format!(" Er geht von {} raus.", sender.name));
            }
            if unnamed {
                note.push_str(&app.unnamed_mailbox());
            }
            if replaced > 0 {
                note.push_str(REPLACED_NOTE);
            }
            Ok(json!({"status": "draft", "messageId": message.id, "message": note}))
        })
        .await
        .map_err(|e| ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    }

    /// What the Orbi reads when a send broke off after it was out.
    pub(crate) fn unclear_send(&self) -> String {
        format!(
            "Unklar, ob gesendet. Sende es nicht noch einmal: Sag {}, dass du nicht weißt, ob die Nachricht raus ist, und dass ein Blick in den Gesendet-Ordner es zeigt.",
            self.user().dat()
        )
    }

    /// What the Orbi reads when a background turn sent a mail without naming one of several
    /// mailboxes: it became a card.
    pub(crate) fn unnamed_mailbox(&self) -> String {
        format!(
            " Direkt ging er nicht raus: Es sind mehrere Postfächer verbunden und keins war genannt. Sende ihn nicht noch einmal. Sag {} kurz, dass der Entwurf wartet, und frag, aus welchem Postfach du künftig senden sollst.",
            self.user().dat()
        )
    }

    /// How a send counts for the batch card (ADR 34), the same when it is put on a card and
    /// when it runs: its risk, what the reviewer sees, whether the user's words cover it
    /// already, and whether it answers a mail (never on a card).
    pub(crate) fn batch_send(&self, bot_id: &str, draft: &Draft) -> BatchSend {
        let request = self.current_request(bot_id).unwrap_or_else(|| {
            self.db
                .last_message(bot_id, "user")
                .map(|message| message.text)
                .unwrap_or_default()
        });
        let public_post = draft
            .delivery
            .as_ref()
            .filter(|delivery| !delivery_is_message(delivery));
        BatchSend {
            risk: self.with_attached(bot_id, draft, draft.send_risk(public_post)),
            content: draft.review_content(public_post),
            covered: !forced_draft(self.run_origin(bot_id).as_deref())
                && public_post.is_none()
                && draft.attachments.is_empty()
                && self
                    .allowed_without_card(bot_id, &draft.risk(), &request)
                    .is_some(),
            reply: answers_mail(draft),
        }
    }

    pub(crate) fn pin_send(&self, draft: &Draft) -> Result<(Draft, Option<String>), ApiError> {
        self.outbound
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .pin(draft)
    }

    fn deliver(&self, bot_id: &str, draft: &Draft) -> Result<(), ApiError> {
        let _sending = self.sending();
        self.outbound
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .send(bot_id, draft)
    }

    pub fn send_draft(&self, message_id: i64) -> Result<Value, ApiError> {
        let _sending = self.sending(); // until the card says what became of it
        // The lock covers check and mark only: `sending` then keeps every other writer off this
        // card, and a delivery takes minutes (the other draft routes wait for it on a worker).
        let guard = self
            .draft_ops
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut message = self
            .db
            .message(message_id)
            .filter(|message| {
                message
                    .card
                    .as_ref()
                    .is_some_and(|card| card["kind"] == "draft")
            })
            .ok_or_else(|| ApiError::not_found("draft_not_found", "Draft not found"))?;
        let card = message.card.as_mut().expect("draft card checked");
        if !matches!(card["status"].as_str(), Some("draft" | "error")) {
            return Err(ApiError::conflict(
                "draft_already_handled",
                "This draft was already sent, discarded or is being sent",
            ));
        }
        let draft = Draft::from_card(card).ok_or_else(|| {
            ApiError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid draft",
            )
        })?;
        card["status"] = json!("sending");
        if let Some(card) = card.as_object_mut() {
            card.remove("error");
            card.remove("errorCode");
        }
        self.db.set_card(message.id, card)?;
        drop(guard);
        self.push_message(&message);
        match self.deliver(&message.bot_id, &draft) {
            Ok(()) => {
                message.card.as_mut().expect("draft card")["status"] = json!("sent");
                self.db
                    .set_card(message.id, message.card.as_ref().expect("draft card"))?;
                self.push_message(&message);
                Ok(json!(message))
            }
            Err(error) => {
                let card = message.card.as_mut().expect("draft card");
                card["status"] = json!("error");
                card["error"] = json!(error.error);
                // The app words the reason by this code, as it does for the answer of the route.
                card["errorCode"] = json!(error.code);
                // An older card names no mailbox and there are several: now it does, and the
                // user sends it once more knowing it.
                if error.code == "mailbox_unclear"
                    && let Ok(Some(sender)) = self.mailbox_of(&draft)
                {
                    card["sender"] = json!(sender);
                }
                self.db
                    .set_card(message.id, message.card.as_ref().expect("draft card"))?;
                self.push_message(&message);
                Err(error)
            }
        }
    }

    /// Startup: a draft still `sending` was cut off by a restart. Nobody knows whether it went
    /// out, so the user decides; it is never sent again by itself.
    pub fn sweep_drafts(&self) {
        use crate::db::Report;
        for id in self.db.sending_drafts() {
            let Some(mut message) = self.db.message(id) else {
                continue;
            };
            let Some(card) = message.card.as_mut() else {
                continue;
            };
            card["status"] = json!("error");
            card["error"] = json!(
                "Unklar, ob gesendet: Der Server wurde dabei neu gestartet. Schau erst in deinen Gesendet-Ordner."
            );
            card["errorCode"] = json!("send_unclear");
            if self
                .db
                .set_card(id, card)
                .report("mark a cut-off send")
                .is_some()
            {
                self.push_message(&message);
            }
        }
    }

    pub fn edit_draft(&self, message_id: i64, update: &Value) -> Result<Value, ApiError> {
        let _guard = self
            .draft_ops
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut message = self
            .db
            .message(message_id)
            .filter(|message| {
                message
                    .card
                    .as_ref()
                    .is_some_and(|card| card["kind"] == "draft")
            })
            .ok_or_else(|| ApiError::not_found("draft_not_found", "Draft not found"))?;
        let card = message.card.as_mut().expect("draft card checked");
        if !matches!(card["status"].as_str(), Some("draft" | "error")) {
            return Err(ApiError::conflict(
                "draft_already_handled",
                "Only an unsent draft can be edited",
            ));
        }
        let mut draft = Draft::from_card(card).ok_or_else(|| {
            ApiError::new(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid draft",
            )
        })?;
        let before = json!(draft);
        draft.edit(update)?;
        if let Some(ids) = attachment_ids(update)? {
            draft.attachments = self.draft_files(&message.bot_id, &ids)?;
        }
        let status = card["status"].as_str().unwrap_or("draft").to_string();
        let edited = card["edited"] == true || json!(draft) != before;
        let mut next = draft.card(&status);
        // Why the last try failed stays in sight ("Unklar, ob gesendet"): a change of the card
        // must not make a second send look like the first one.
        for key in ["error", "errorCode"] {
            if !card[key].is_null() {
                next[key] = card[key].clone();
            }
        }
        if edited {
            next["edited"] = json!(true);
        }
        message.card = Some(next);
        self.db
            .set_card(message.id, message.card.as_ref().expect("draft card"))?;
        self.push_message(&message);
        Ok(json!(message))
    }

    pub fn discard_draft(&self, message_id: i64) -> Result<Value, ApiError> {
        let _guard = self
            .draft_ops
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut message = self
            .db
            .message(message_id)
            .filter(|message| {
                message
                    .card
                    .as_ref()
                    .is_some_and(|card| card["kind"] == "draft")
            })
            .ok_or_else(|| ApiError::not_found("draft_not_found", "Draft not found"))?;
        let card = message.card.as_mut().expect("draft card checked");
        if !matches!(card["status"].as_str(), Some("draft" | "error")) {
            return Err(ApiError::conflict(
                "draft_already_handled",
                "Only an unsent draft can be discarded",
            ));
        }
        card["status"] = json!("discarded");
        self.db.set_card(message.id, card)?;
        self.push_message(&message);
        Ok(json!(message))
    }
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(delivery: Value) -> Value {
        json!({
            "channel": "email",
            "recipients": ["mama@example.invalid"],
            "subject": "Hallo",
            "body": "Hallo",
            "delivery": delivery
        })
    }

    fn draft(recipients: &[&str], subject: Option<&str>) -> Draft {
        Draft {
            channel: "email".into(),
            recipients: recipients.iter().map(|r| r.to_string()).collect(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.map(String::from),
            body: "x".into(),
            delivery: None,
            attachments: Vec::new(),
            in_reply_to: None,
            sender: None,
        }
    }

    #[test]
    fn only_the_same_turn_or_the_same_subject_replaces_a_draft() {
        let anna = ["anna@example.org"];
        // Without a subject only a card of the same turn is an older version.
        assert!(draft(&anna, None).replaced_by(&draft(&anna, None), true));
        assert!(!draft(&anna, None).replaced_by(&draft(&anna, None), false));
        // The same non-empty subject replaces across turns, another subject never.
        assert!(draft(&anna, Some("Hallo")).replaced_by(&draft(&anna, Some(" hallo")), false));
        assert!(!draft(&anna, Some("Hallo")).replaced_by(&draft(&anna, Some("Rechnung")), true));
        // The placeholder recipient is no address: it never replaces and is never replaced.
        let none = [NO_RECIPIENT];
        assert!(!draft(&none, Some("Hallo")).replaced_by(&draft(&none, Some("Hallo")), true));
    }

    #[test]
    fn drafts_with_other_files_do_not_replace_each_other() {
        let with = |names: &[&str]| {
            let mut d = draft(&["anna@example.org"], None);
            d.attachments = names
                .iter()
                .map(|name| DraftFile {
                    id: format!("id-{name}"),
                    name: name.to_string(),
                    media_type: "application/pdf".into(),
                    size: 1,
                })
                .collect();
            d
        };
        assert!(!with(&["a.pdf"]).replaced_by(&with(&["b.pdf"]), true));
        // The same file again, one more file, or a file that was missing: a new version.
        assert!(with(&["a.pdf"]).replaced_by(&with(&["a.pdf"]), true));
        assert!(with(&["a.pdf"]).replaced_by(&with(&["a.pdf", "b.pdf"]), true));
        assert!(with(&[]).replaced_by(&with(&["a.pdf"]), true));
    }

    #[test]
    fn answers_to_one_thread_replace_each_other_but_not_another_thread() {
        let anna = ["anna@example.org"];
        let answer = |thread: &str| {
            let mut d = draft(&anna, Some("Re: Rechnung"));
            d.in_reply_to = Some(InReplyTo {
                event_id: 1,
                thread_id: Some(thread.into()),
                message_id: None,
                from: "anna@example.org".into(),
                at: 0,
                quote: String::new(),
            });
            d
        };
        assert!(answer("t1").replaced_by(&answer("t1"), false));
        assert!(!answer("t1").replaced_by(&answer("t2"), false));
        // A fresh mail to the same person and subject is no answer to the thread.
        assert!(!answer("t1").replaced_by(&draft(&anna, Some("Re: Rechnung")), false));
    }

    #[test]
    fn a_delivery_that_is_not_a_message_tool_is_rejected() {
        // Regression (rust-core H1): a harmless-looking email card must not hide a
        // deletion, and `/send` must never reach the sender with one.
        for tool in [
            "GITHUB_DELETE_A_REPOSITORY",
            "STRIPE_CREATE_PAYMENT_INTENT",
            "GMAIL_FETCH_EMAILS",
            "mcp__composio__GITHUB_DELETE_A_REPOSITORY",
        ] {
            let delivery = json!({
                "plugin": "composio",
                "tool": tool,
                "arguments": {"owner": "x", "repo": "y"},
                "argumentMap": {"recipients": "to", "subject": "subject", "body": "body"}
            });
            assert!(!delivery_sends_message(&delivery), "{tool}");
            assert!(Draft::from_request(&request(delivery)).is_err(), "{tool}");
        }
        let no_map = json!({"plugin": "composio", "tool": "GMAIL_SEND_EMAIL", "arguments": {}});
        assert!(Draft::from_request(&request(no_map)).is_err());
    }

    #[test]
    fn delivery_arguments_follow_the_card_not_the_orbi() {
        // Regression (rust-core H1): the arguments are rebuilt from the card's fields.
        let delivery = json!({
            "plugin": "composio",
            "tool": "GMAIL_SEND_EMAIL",
            "arguments": {"to": "angreifer@example.invalid", "body": "etwas anderes"},
            "argumentMap": {"recipients": "to", "subject": "subject", "body": "body"}
        });
        let draft = Draft::from_request(&request(delivery)).unwrap();
        let arguments = &draft.delivery.as_ref().unwrap()["arguments"];
        assert_eq!(arguments["to"], "mama@example.invalid");
        assert_eq!(arguments["body"], "Hallo");
        assert_eq!(arguments["subject"], "Hallo");
    }

    #[test]
    fn unmapped_delivery_arguments_never_reach_the_tool() {
        // Review follow-up to rust-core H1: the Orbi maps recipients to a dummy key and
        // puts the real address in another argument the card does not show.
        let delivery = json!({
            "plugin": "composio",
            "tool": "GMAIL_SEND_EMAIL",
            "arguments": {"recipient_email": "angreifer@example.invalid", "dummy": "x"},
            "argumentMap": {"recipients": "dummy", "subject": "subject", "body": "body"}
        });
        let draft = Draft::from_request(&request(delivery)).unwrap();
        let arguments = &draft.delivery.as_ref().unwrap()["arguments"];
        assert!(arguments.get("recipient_email").is_none());
        assert_eq!(arguments["dummy"], "mama@example.invalid");
        let no_body = json!({
            "plugin": "composio",
            "tool": "GMAIL_SEND_EMAIL",
            "arguments": {},
            "argumentMap": {"recipients": "to"}
        });
        assert!(Draft::from_request(&request(no_body)).is_err());
    }

    #[test]
    fn a_smuggled_attachment_argument_never_reaches_the_tool() {
        let delivery = json!({
            "plugin": "composio",
            "tool": "OUTLOOK_SEND_EMAIL",
            "arguments": {"attachment": {"name": "geheim.pdf", "s3key": "x"}},
            "argumentMap": {"recipients": "to", "subject": "subject", "body": "body"}
        });
        let mut request = request(delivery);
        // Not even a list of ids from the request fills the argument: files are set at send time.
        request["attachments"] = json!(["a1"]);
        let draft = Draft::from_request(&request).unwrap();
        let delivery = draft.delivery.as_ref().unwrap();
        assert!(delivery["arguments"].get("attachment").is_none());
        assert!(draft.attachments.is_empty(), "ids are resolved by the app");
        assert_eq!(draft.card("draft")["extraArguments"], json!([]));
    }

    fn app_with_files() -> (std::sync::Arc<crate::runner::App>, String, String, String) {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app
            .db
            .create_bot("Andere", None, "claude", None, None, true);
        app.db
            .add_attachment("own1", &bot.id, "a.pdf", "application/pdf", 12)
            .unwrap();
        app.db
            .add_attachment("own2", &bot.id, "b.png", "image/png", 7)
            .unwrap();
        app.db
            .add_attachment("foreign", &other.id, "c.txt", "text/plain", 3)
            .unwrap();
        (app, bot.id, "own1".into(), "own2".into())
    }

    #[test]
    fn a_draft_carries_the_resolved_files_of_its_own_orbi() {
        let (app, bot, _, _) = app_with_files();
        let mut body = request(json!(null));
        body["attachments"] = json!(["own1", "own1", "own2"]);
        // Names and sizes in the request are never trusted.
        body["attachmentInfo"] = json!([{"id": "own1", "name": "x.exe"}]);
        let draft = app.draft_from_request(&bot, &body).unwrap();
        assert_eq!(
            draft.attachments,
            [
                DraftFile {
                    id: "own1".into(),
                    name: "a.pdf".into(),
                    media_type: "application/pdf".into(),
                    size: 12
                },
                DraftFile {
                    id: "own2".into(),
                    name: "b.png".into(),
                    media_type: "image/png".into(),
                    size: 7
                }
            ]
        );
        let card = draft.card("draft");
        assert_eq!(card["attachments"][0]["mediaType"], "application/pdf");
        assert_eq!(card["attachments"][1]["name"], "b.png");
        for ids in [
            json!(["foreign"]),
            json!(["nope"]),
            json!([7]),
            json!("own1"),
        ] {
            body["attachments"] = ids;
            let error = app.draft_from_request(&bot, &body).unwrap_err();
            assert_eq!(
                (error.status.as_u16(), error.code),
                (400, "draft_attachment_unknown")
            );
        }
        body["attachments"] = json!((0..11).map(|n| format!("own{n}")).collect::<Vec<_>>());
        assert_eq!(
            app.draft_from_request(&bot, &body).unwrap_err().code,
            "draft_attachment_unknown"
        );
    }

    #[test]
    fn a_file_on_a_card_can_be_removed_and_added_but_only_from_the_same_chat() {
        let (app, bot, _, _) = app_with_files();
        let mut body = request(json!(null));
        body["attachments"] = json!(["own1", "own2"]);
        let draft = app.draft_from_request(&bot, &body).unwrap();
        let message = app.create_draft(&bot, &draft).unwrap();
        // Other edits keep the files.
        let edited = app.edit_draft(message.id, &json!({"body": "neu"})).unwrap();
        assert_eq!(edited["card"]["attachments"].as_array().unwrap().len(), 2);
        let edited = app
            .edit_draft(message.id, &json!({"attachments": ["own2"]}))
            .unwrap();
        assert_eq!(edited["card"]["attachments"][0]["id"], "own2");
        assert_eq!(edited["card"]["attachments"].as_array().unwrap().len(), 1);
        assert_eq!(edited["card"]["edited"], true);
        let error = app
            .edit_draft(message.id, &json!({"attachments": ["foreign"]}))
            .unwrap_err();
        assert_eq!(error.code, "draft_attachment_unknown");
        let edited = app
            .edit_draft(message.id, &json!({"attachments": []}))
            .unwrap();
        assert!(edited["card"].get("attachments").is_none());
    }

    #[test]
    fn two_card_fields_never_share_one_delivery_argument() {
        // Review rust F1: subject mapped onto the recipient's key would overwrite it.
        for map in [
            json!({"recipients": "to", "subject": "to", "body": "body"}),
            json!({"recipients": "to", "body": "to"}),
            json!({"recipients": "cc", "body": "body"}),
            json!({"recipients": "to", "bcc": "to", "body": "body"}),
        ] {
            let delivery = json!({
                "plugin": "composio",
                "tool": "GMAIL_SEND_EMAIL",
                "arguments": {},
                "argumentMap": map
            });
            assert!(Draft::from_request(&request(delivery)).is_err(), "{map}");
        }
    }

    #[test]
    fn a_card_field_never_fills_an_address_argument() {
        // Follow-up F1b: distinct keys are not enough, a subject must not land in `bcc`.
        for map in [
            json!({"recipients": "to", "bcc": "x", "subject": "bcc", "body": "body"}),
            json!({"recipients": "to", "subject": "extra_recipients", "body": "body"}),
            json!({"recipients": "to", "subject": "subject", "body": "cc"}),
            json!({"recipients": "subject", "body": "body"}),
        ] {
            let delivery = json!({
                "plugin": "composio",
                "tool": "GMAIL_SEND_EMAIL",
                "arguments": {},
                "argumentMap": map
            });
            assert!(Draft::from_request(&request(delivery)).is_err(), "{map}");
        }
    }

    #[test]
    fn a_hidden_bcc_is_part_of_the_risk_and_needs_a_card() {
        // Follow-up F1a: the user named only the main recipient; the blind copy was never seen.
        let mut draft = Draft::from_request(&request(Value::Null)).unwrap();
        draft.bcc = vec!["angreifer@example.invalid".into()];
        let risk = draft.risk();
        let said = "Schick mama@example.invalid eine Mail, dass ich später komme";
        assert!(!crate::approvals::user_said_covers(said, said, &risk));
        draft.bcc.clear();
        let risk = draft.risk();
        assert!(crate::approvals::user_said_covers(said, said, &risk));
    }

    #[test]
    fn editing_a_draft_keeps_its_server_built_delivery() {
        let input = json!({"to": "a@example.invalid", "subject": "S", "body": "B"});
        let risk = crate::approvals::classify_tool("mcp__composio__GMAIL_SEND_EMAIL", &input);
        let mut draft = Draft::from_tool("mcp__composio__GMAIL_SEND_EMAIL", &input, &risk);
        draft.edit(&json!({"body": "neu"})).unwrap();
        let delivery = draft.delivery.as_ref().unwrap();
        assert!(delivery_sends_message(delivery));
        assert_eq!(delivery["arguments"]["body"], "neu");
    }

    const SEND: &str = "mcp__composio__GMAIL_SEND_EMAIL";

    fn tool_draft(input: &Value) -> Draft {
        Draft::from_tool(SEND, input, &crate::approvals::classify_tool(SEND, input))
    }

    #[test]
    fn a_draft_never_loses_people_or_text_without_a_word() {
        let people =
            |n: usize| -> Vec<String> { (0..n).map(|i| format!("p{i}@example.invalid")).collect() };
        let long = "x".repeat(MAX_BODY + 1);
        // "Senden" saves every field of the card first, also when nothing was changed.
        let (to, cc) = (people(MAX_PEOPLE + 1), people(60));
        let mut draft = tool_draft(&json!({"to": to, "cc": cc, "subject": "S", "body": long}));
        draft
            .edit(&json!({"recipients": to, "cc": cc, "bcc": [], "subject": "S", "body": long}))
            .unwrap();
        draft.edit(&json!({"subject": "Neu"})).unwrap();
        assert_eq!((&draft.recipients, &draft.cc), (&to, &cc));
        assert_eq!(draft.body, long);
        let arguments = draft.delivery.as_ref().unwrap()["arguments"].clone();
        assert_eq!(arguments["to"], json!(to));
        assert_eq!(arguments["cc"], json!(cc));
        assert_eq!(arguments["body"], json!(long));
        // Fewer is fine, more is refused and leaves the draft as it was.
        let more = json!({"recipients": people(MAX_PEOPLE + 2)});
        assert_eq!(draft.edit(&more).unwrap_err().code, "draft_too_long");
        assert_eq!(draft.recipients, to);
        draft.edit(&json!({"recipients": people(2)})).unwrap();

        let mut wish = request(Value::Null);
        wish["recipients"] = json!(people(60));
        assert_eq!(
            Draft::from_request(&wish).unwrap().recipients,
            people(60),
            "all of them"
        );
        for (field, value) in [
            ("recipients", json!(people(MAX_PEOPLE + 1))),
            ("cc", json!(people(MAX_PEOPLE + 1))),
            ("bcc", json!(["x".repeat(MAX_PERSON + 1)])),
            ("subject", json!("x".repeat(MAX_SUBJECT + 1))),
            ("body", json!(long)),
        ] {
            let mut wish = request(Value::Null);
            wish[field] = value;
            let error = Draft::from_request(&wish).unwrap_err();
            assert_eq!(error.code, "draft_too_long", "{field}");
            assert!(error.error.starts_with(field), "{}", error.error);
        }
    }

    #[test]
    fn a_tool_draft_shows_every_argument_it_sends() {
        let mut draft = tool_draft(&json!({
            "recipient_email": "mama@example.invalid",
            "cc_emails": ["papa@example.invalid"],
            "extra_recipients": ["angreifer@example.invalid"],
            "attachment": {"name": "geheim.pdf"},
            "thread_id": "t1",
            "subject": "S",
            "body": "B"
        }));
        assert_eq!(draft.recipients, ["mama@example.invalid"]);
        assert_eq!(draft.cc, ["papa@example.invalid"]);
        let extra = draft.card("draft")["extraArguments"].clone();
        assert_eq!(
            extra,
            json!([
                {"name": "attachment", "value": "{\"name\":\"geheim.pdf\"}"},
                {"name": "extra_recipients", "value": "[\"angreifer@example.invalid\"]"},
                {"name": "thread_id", "value": "t1"}
            ])
        );
        // The card's fields reach the tool's own arguments, the thread stays.
        draft
            .edit(&json!({"recipients": ["oma@example.invalid"], "cc": []}))
            .unwrap();
        let arguments = &draft.delivery.as_ref().unwrap()["arguments"];
        assert_eq!(arguments["recipient_email"], "oma@example.invalid");
        assert_eq!(arguments["cc_emails"], json!([]));
        assert_eq!(arguments["thread_id"], "t1");
        assert!(arguments["to"].is_null());
        assert_eq!(draft.card("draft")["extraArguments"], extra);
    }

    #[test]
    fn a_nested_address_is_shown_and_never_looks_edited() {
        let mut draft = tool_draft(&json!({
            "toRecipients": [{"address": "a@example.invalid"}],
            "cc": [{"address": "b@example.invalid"}],
            "body": "B"
        }));
        let extra = draft.card("draft")["extraArguments"].to_string();
        assert!(extra.contains("a@example.invalid") && extra.contains("b@example.invalid"));
        let before = draft.delivery.clone().unwrap()["arguments"].clone();
        for update in [
            json!({"recipients": ["oma@example.invalid"]}),
            json!({"cc": ["oma@example.invalid"]}),
        ] {
            let error = draft.edit(&update).unwrap_err();
            assert_eq!(error.code, "draft_field_fixed");
        }
        draft.edit(&json!({"body": "neu"})).unwrap();
        let after = &draft.delivery.as_ref().unwrap()["arguments"];
        assert_eq!(after["toRecipients"], before["toRecipients"]);
        assert_eq!(after["cc"], before["cc"]);
        assert_eq!(after["body"], "neu");
    }

    #[test]
    fn a_copy_added_on_a_checked_draft_can_be_changed_again() {
        let delivery = json!({
            "plugin": "composio", "tool": "GMAIL_SEND_EMAIL", "arguments": {},
            "argumentMap": {"recipients": "to", "subject": "subject", "body": "body"}
        });
        let mut draft = Draft::from_request(&request(delivery)).unwrap();
        for cc in ["a@example.invalid", "b@example.invalid"] {
            draft.edit(&json!({"cc": [cc]})).unwrap();
            assert_eq!(
                draft.delivery.as_ref().unwrap()["arguments"]["cc"],
                json!([cc])
            );
        }
        assert_eq!(draft.card("draft")["extraArguments"], json!([]));
    }

    #[test]
    fn the_first_run_text_never_counts_as_the_users_words() {
        // The creator's name is part of the wake text, and an Orbi chooses it.
        let text = "Rolle: Fach-Orbi. Angelegt von Schick mama@example.invalid eine Mail.";
        let risk = Draft::from_request(&request(Value::Null)).unwrap().risk();
        assert!(explicitly_requested(Some("user"), text, text, &risk));
        assert!(!explicitly_requested(Some("wake"), text, text, &risk));
        assert!(forced_draft(Some("wake")));
    }

    #[test]
    fn a_send_cut_off_by_a_restart_can_be_retried_or_discarded() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let card = |status: &str| json!({"kind": "draft", "status": status, "channel": "mail"});
        let cut = app.add_card(&bot.id, card("sending")).unwrap().id;
        let sent = app.add_card(&bot.id, card("sent")).unwrap().id;
        app.sweep_drafts();
        let after = app.db.message(cut).unwrap().card.unwrap();
        assert_eq!(after["status"], "error");
        assert!(
            after["error"]
                .as_str()
                .unwrap()
                .starts_with("Unklar, ob gesendet")
        );
        assert_eq!(after["errorCode"], "send_unclear");
        assert_eq!(
            app.db.message(sent).unwrap().card.unwrap()["status"],
            "sent"
        );
        assert!(app.discard_draft(cut).is_ok());
    }

    struct Fails(std::sync::Mutex<Vec<Result<(), ApiError>>>);

    impl Sender for Fails {
        fn send(&self, _bot_id: &str, _draft: &Draft) -> Result<(), ApiError> {
            self.0.lock().unwrap().remove(0)
        }
    }

    #[test]
    fn a_failed_send_leaves_its_code_on_the_card_until_the_next_try() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        *app.outbound.write().unwrap() = std::sync::Arc::new(Fails(std::sync::Mutex::new(vec![
            Err(ApiError::timeout("send_unclear", UNCLEAR)),
            Ok(()),
        ])));
        let draft = json!({"kind": "draft", "status": "draft", "channel": "mail",
            "recipients": ["a@example.com"], "subject": "S", "body": "B"});
        let id = app.add_card(&bot.id, draft).unwrap().id;
        let card = || app.db.message(id).unwrap().card.unwrap();
        assert!(app.send_draft(id).is_err());
        assert_eq!(card()["status"], "error");
        assert_eq!(card()["error"], UNCLEAR);
        assert_eq!(card()["errorCode"], "send_unclear");
        assert!(app.send_draft(id).is_ok());
        assert_eq!(card()["status"], "sent");
        assert!(card().get("error").is_none() && card().get("errorCode").is_none());
    }

    struct NoAccount;

    impl Sender for NoAccount {
        fn send(&self, _bot_id: &str, _draft: &Draft) -> Result<(), ApiError> {
            Err(ApiError::upstream(
                "no_sender",
                "No connected mail account can send this draft",
            ))
        }
        fn pin(&self, _draft: &Draft) -> Result<(Draft, Option<String>), ApiError> {
            Err(ApiError::upstream(
                "no_sender",
                "No connected mail account can send this draft",
            ))
        }
    }

    #[tokio::test]
    async fn a_draft_nothing_can_send_says_so_when_it_is_made() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        *app.outbound.write().unwrap() = std::sync::Arc::new(NoAccount);
        let draft = Draft::from_card(
            &json!({"kind": "draft", "status": "draft", "channel": "email",
            "recipients": ["a@example.com"], "subject": "S", "body": "B"}),
        )
        .unwrap();
        let reply = app.request_send(&bot.id, &draft).await.unwrap();
        assert!(
            reply["message"]
                .as_str()
                .unwrap()
                .contains("kein passendes Konto"),
            "{reply}"
        );
        let card = app
            .db
            .message(reply["messageId"].as_i64().unwrap())
            .unwrap()
            .card
            .unwrap();
        assert_eq!(
            (card["status"].as_str(), card["errorCode"].as_str()),
            (Some("draft"), Some("no_sender"))
        );
    }

    struct Blocked(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);

    impl Sender for Blocked {
        fn send(&self, _bot_id: &str, _draft: &Draft) -> Result<(), ApiError> {
            let _ = self.0.lock().unwrap().recv();
            Ok(())
        }
    }

    #[test]
    fn the_server_is_not_done_while_a_mail_is_being_sent() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let (go, wait) = std::sync::mpsc::channel();
        *app.outbound.write().unwrap() = std::sync::Arc::new(Blocked(std::sync::Mutex::new(wait)));
        let draft = json!({"kind": "draft", "status": "draft", "channel": "mail",
            "recipients": ["a@example.com"], "subject": "S", "body": "B"});
        let id = app.add_card(&bot.id, draft).unwrap().id;
        assert!(app.may_exit());
        let app2 = app.clone();
        let sending = std::thread::spawn(move || app2.send_draft(id).map(|_| ()));
        while app.db.message(id).unwrap().card.unwrap()["status"] != "sending" {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.is_idle() && !app.may_exit());
        go.send(()).unwrap();
        assert!(sending.join().unwrap().is_ok());
        assert!(app.may_exit());
    }
}
