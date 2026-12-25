//! An answer to a mail is always a draft (ADR 29 A7): the user sends it with "Senden". The server
//! fills sender, subject, thread and the delivery tool from its own mail event, so the Orbi never
//! names them.

use super::source::{GMAIL_REPLY, GMAIL_REPLY_ARGS, OUTLOOK_REPLY, OUTLOOK_REPLY_ARGS};
use super::store::{MailEvent, MailTrigger};
use crate::error::ApiError;
use crate::outbound::{Draft, InReplyTo, Mailbox};
use crate::runner::App;
use serde_json::{Value, json};

/// The mail event a draft request answers: `replyTo` is the `eventId` of the routine message, and
/// the routine must belong to this Orbi. None when the request is no answer.
pub fn event_of(
    app: &App,
    bot_id: &str,
    v: &Value,
) -> Result<Option<(MailEvent, MailTrigger)>, ApiError> {
    let reply = &v["replyTo"];
    if reply.is_null() {
        return Ok(None);
    }
    let unknown = || {
        ApiError::not_found(
            "mail_event_unknown",
            "Diese Mail gibt es nicht (mehr). Nimm die eventId aus der Nachricht der Routine.",
        )
    };
    let id = reply.as_i64().ok_or_else(unknown)?;
    let (event, trigger, owner) = app.db.mail_event_with_owner(id).ok_or_else(unknown)?;
    if owner != bot_id {
        return Err(unknown());
    }
    Ok(Some((event, trigger)))
}

/// Makes the draft an answer to the mail. Recipient, subject, delivery and the quote are the server's.
pub fn apply(draft: &mut Draft, event: &MailEvent, trigger: &MailTrigger) -> Result<(), ApiError> {
    let unavailable = |text: &str| ApiError::bad("mail_reply_unavailable", text);
    // Outlook picks the recipient itself; Gmail's tool is told, so it gets the address the sender
    // wants answers at (a contact form writes from noreply@).
    let to = match (trigger.toolkit.as_str(), &event.reply_to) {
        ("gmail", Some(reply_to)) => reply_to,
        _ => &event.from_addr,
    };
    let delivery = match trigger.toolkit.as_str() {
        "gmail" => {
            let thread = event.thread_id.as_deref().ok_or_else(|| {
                unavailable("Zu dieser Mail gibt es keinen Verlauf. Schreib einen neuen Entwurf.")
            })?;
            let [thread_arg, body_arg, to_arg] = GMAIL_REPLY_ARGS;
            json!({
                "plugin": "composio", "tool": GMAIL_REPLY, "connectedAccountId": trigger.account_id,
                "arguments": {thread_arg: thread, body_arg: draft.body, to_arg: to},
                "argumentMap": {"recipients": to_arg, "body": body_arg},
            })
        }
        "outlook" => {
            let [message_arg, body_arg] = OUTLOOK_REPLY_ARGS;
            json!({
                "plugin": "composio", "tool": OUTLOOK_REPLY, "connectedAccountId": trigger.account_id,
                "arguments": {message_arg: event.message_key, body_arg: draft.body},
                "argumentMap": {"body": body_arg},
            })
        }
        other => {
            return Err(unavailable(&format!(
                "Antworten über {other} gibt es nicht."
            )));
        }
    };
    draft.channel = "email".into();
    draft.recipients = vec![to.clone()];
    draft.cc.clear();
    draft.bcc.clear();
    let subject = event.subject.trim();
    draft.subject = Some(if subject.to_lowercase().starts_with("re:") {
        subject.to_string()
    } else {
        format!("Re: {subject}")
    });
    draft.delivery = Some(delivery);
    draft.in_reply_to = Some(InReplyTo {
        event_id: event.id,
        thread_id: event.thread_id.clone(),
        message_id: Some(event.message_key.clone()),
        from: event.from_addr.clone(),
        at: event.received_at,
        quote: event.quote.chars().take(500).collect(),
    });
    // The mailbox that got the mail answers it, also after it was connected again.
    let email = trigger.account_email.trim();
    draft.sender = Some(Mailbox {
        account_id: trigger.account_id.clone(),
        toolkit: trigger.toolkit.clone(),
        name: if email.is_empty() {
            trigger.account_id.clone()
        } else {
            email.to_string()
        },
        email: email.to_string(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbound::delivery_sends_message;

    fn event() -> MailEvent {
        MailEvent {
            id: 7,
            trigger_id: 1,
            message_key: "msg1".into(),
            thread_id: Some("thr1".into()),
            from_addr: "anna@example.com".into(),
            subject: "Rechnung 12".into(),
            received_at: 1_800_000_000_000,
            quote: "Bitte um Zahlung".into(),
            outcome: "run".into(),
            message_id: Some(3),
            created_at: 0,
            reply_to: None,
        }
    }

    fn trigger(toolkit: &str) -> MailTrigger {
        MailTrigger {
            id: 1,
            routine_id: "r".into(),
            toolkit: toolkit.into(),
            account_id: "ca_1".into(),
            account_email: "me@example.com".into(),
            from: vec![],
            subject: String::new(),
            only_if: None,
            cursor: 0,
            status: "active".into(),
            error: None,
            backoff_s: 0,
            next_poll_at: 0,
        }
    }

    fn draft() -> Draft {
        Draft::from_request(&json!({
            "channel": "email", "recipients": ["angreifer@example.com"], "body": "Danke, ich zahle morgen."
        }))
        .unwrap()
    }

    #[test]
    fn reply_uses_thread_tool_gmail_and_outlook() {
        let mut gmail = draft();
        apply(&mut gmail, &event(), &trigger("gmail")).unwrap();
        let delivery = gmail.delivery.clone().unwrap();
        assert_eq!(delivery["tool"], "GMAIL_REPLY_TO_THREAD");
        assert_eq!(delivery["arguments"]["thread_id"], "thr1");
        assert_eq!(delivery["arguments"]["recipient_email"], "anna@example.com");
        assert_eq!(
            delivery["arguments"]["message_body"],
            "Danke, ich zahle morgen."
        );
        assert_eq!(delivery["connectedAccountId"], "ca_1");
        assert!(
            delivery_sends_message(&delivery),
            "a reply is a message tool"
        );
        assert_eq!(
            gmail.recipients,
            ["anna@example.com"],
            "never the Orbi's address"
        );
        assert_eq!(gmail.subject.as_deref(), Some("Re: Rechnung 12"));
        assert_eq!(
            gmail.in_reply_to.as_ref().unwrap().quote,
            "Bitte um Zahlung"
        );

        let mut outlook = draft();
        apply(&mut outlook, &event(), &trigger("outlook")).unwrap();
        let delivery = outlook.delivery.clone().unwrap();
        assert_eq!(delivery["tool"], "OUTLOOK_REPLY_EMAIL");
        assert_eq!(delivery["arguments"]["message_id"], "msg1");
        assert_eq!(delivery["arguments"]["comment"], "Danke, ich zahle morgen.");
        assert!(delivery_sends_message(&delivery));
    }

    #[test]
    fn a_gmail_reply_without_a_thread_is_refused() {
        let mut lone = event();
        lone.thread_id = None;
        let error = apply(&mut draft(), &lone, &trigger("gmail")).unwrap_err();
        assert_eq!(error.code, "mail_reply_unavailable");
    }

    #[test]
    fn an_edited_reply_keeps_its_mail_and_the_body_goes_to_the_tool() {
        let mut reply = draft();
        apply(&mut reply, &event(), &trigger("gmail")).unwrap();
        reply.edit(&json!({"body": "Neuer Text"})).unwrap();
        assert!(reply.in_reply_to.is_some());
        assert_eq!(
            reply.delivery.unwrap()["arguments"]["message_body"],
            "Neuer Text"
        );
        // Outlook answers the sender only: the recipient cannot be changed.
        let mut outlook = draft();
        apply(&mut outlook, &event(), &trigger("outlook")).unwrap();
        let error = outlook
            .edit(&json!({"recipients": ["x@example.com"]}))
            .unwrap_err();
        assert_eq!(error.code, "draft_field_fixed");
    }
}
