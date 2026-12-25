//! Which connected mailbox a mail goes out from. The card names it, and exactly that one sends:
//! with several mailboxes and none named nothing goes out, and a mailbox that is gone is never
//! replaced by another one. Connected again it has a new account id, but the same address.

use crate::db::Report;
use crate::error::ApiError;
use crate::outbound::{Draft, Mailbox};
use crate::runner::App;
use axum::http::StatusCode;
use serde_json::{Value, json};

/// The mail toolkits, in the order a draft that names no account takes them.
const TOOLKITS: [&str; 2] = ["outlook", "gmail"];

/// The mail toolkit of a Composio tool (`GMAIL_SEND_EMAIL`).
fn toolkit_of(tool: &str) -> Option<&'static str> {
    let tool = tool.to_ascii_lowercase();
    TOOLKITS.into_iter().find(|toolkit| {
        tool.strip_prefix(toolkit)
            .is_some_and(|rest| rest.starts_with('_'))
    })
}

fn gone(name: &str) -> ApiError {
    ApiError::upstream(
        "mailbox_gone",
        format!(
            "Das Postfach {name} ist nicht verbunden. Von einem anderen wird die Nachricht nicht gesendet."
        ),
    )
}

impl App {
    /// The toolkits whose mailbox could send this draft; none when it is no mail.
    fn mail_toolkits(&self, draft: &Draft) -> Vec<&'static str> {
        match &draft.delivery {
            None if draft.channel.to_lowercase().contains("mail") => TOOLKITS.to_vec(),
            None => Vec::new(),
            Some(delivery) => self
                .delivery_call(delivery)
                .ok()
                .and_then(|tool| toolkit_of(&tool))
                .into_iter()
                .collect(),
        }
    }

    /// The active mailboxes of these toolkits, in their order, as Composio lists them.
    fn active_mailboxes(
        &self,
        toolkits: &[&'static str],
    ) -> Result<Vec<(&'static str, Value)>, ApiError> {
        if toolkits.is_empty() {
            return Ok(Vec::new());
        }
        let accounts = match self.connected_accounts() {
            Ok(accounts) => accounts,
            Err(error)
                if matches!(error.code, "composio_key_missing" | "composio_key_rejected") =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let slug = |account: &Value| {
            account["toolkit"]["slug"]
                .as_str()
                .or_else(|| account["toolkit_slug"].as_str())
                .or_else(|| account["toolkitSlug"].as_str())
                .map(str::to_lowercase)
        };
        Ok(toolkits
            .iter()
            .flat_map(|toolkit| {
                accounts
                    .iter()
                    .filter(|account| slug(account).as_deref() == Some(*toolkit))
                    .filter(|account| account["status"].as_str().is_none_or(|s| s == "ACTIVE"))
                    .map(|account| (*toolkit, account.clone()))
            })
            .collect())
    }

    /// The account with its address. The provider is asked for it once per account.
    fn mailbox_from(&self, toolkit: &str, account: &Value) -> Mailbox {
        let id = account["id"].as_str().unwrap_or_default().to_string();
        let key = format!("mail_address_{id}");
        let email = self.db.meta(&key).filter(|email| !email.is_empty());
        let email = email.unwrap_or_else(|| {
            let email = super::account_of(self, toolkit, account).email;
            if !email.is_empty() {
                self.db
                    .set_meta(&key, &email)
                    .report("remember the address of a mailbox");
            }
            email
        });
        let name = [
            Some(email.as_str()),
            account["alias"].as_str(),
            account["word_id"].as_str(),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty())
        .unwrap_or(&id)
        .to_string();
        Mailbox {
            account_id: id,
            toolkit: toolkit.into(),
            name,
            email,
        }
    }

    /// The mailbox a draft goes out from: the one it names, else the first one that could send it.
    pub(crate) fn mailbox_for(&self, draft: &Draft) -> Result<Option<Mailbox>, ApiError> {
        if let Some(sender) = draft.sender.as_ref().filter(|s| !s.toolkit.is_empty()) {
            return Ok(Some(sender.clone()));
        }
        let named = draft
            .sender
            .as_ref()
            .map(|sender| sender.account_id.clone())
            .or_else(|| draft.delivery.as_ref().and_then(named_account));
        let open = self.active_mailboxes(&self.mail_toolkits(draft))?;
        let found = open.iter().find(|(_, account)| {
            named
                .as_deref()
                .is_none_or(|id| account["id"].as_str() == Some(id))
        });
        match (found, &draft.sender) {
            (Some((toolkit, account)), _) => Ok(Some(self.mailbox_from(toolkit, account))),
            (None, Some(sender)) => Err(gone(&sender.account_id)),
            (None, None) => Ok(None),
        }
    }

    /// The draft with the account it is sent from written into its delivery.
    pub(crate) fn with_mailbox(&self, draft: &Draft) -> Result<Draft, ApiError> {
        let mut draft = draft.clone();
        if draft.sender.is_none() {
            if draft.delivery.as_ref().and_then(named_account).is_none() {
                self.one_mailbox(&self.mail_toolkits(&draft))?;
            }
            return Ok(draft);
        }
        let Some(sender) = self.mailbox_for(&draft)? else {
            return Ok(draft);
        };
        let account_id = self.account_of_mailbox(&sender)?;
        let mut delivery = match draft.delivery.take() {
            Some(delivery) => delivery,
            None => crate::plugins::mail_delivery_for(&sender.toolkit, &draft),
        };
        delivery["connectedAccountId"] = json!(account_id);
        draft.delivery = Some(delivery);
        Ok(draft)
    }

    /// The active account of this mailbox now: the same one, else the one with the same address.
    fn account_of_mailbox(&self, sender: &Mailbox) -> Result<String, ApiError> {
        let toolkit: Vec<&'static str> = TOOLKITS
            .into_iter()
            .filter(|toolkit| *toolkit == sender.toolkit)
            .collect();
        let open = self.active_mailboxes(&toolkit)?;
        if open
            .iter()
            .any(|(_, account)| account["id"].as_str() == Some(&sender.account_id))
        {
            return Ok(sender.account_id.clone());
        }
        let same = |mailbox: &Mailbox| {
            !sender.email.is_empty() && mailbox.email.eq_ignore_ascii_case(&sender.email)
        };
        open.iter()
            .map(|(toolkit, account)| self.mailbox_from(toolkit, account))
            .find(same)
            .map(|mailbox| mailbox.account_id)
            .ok_or_else(|| gone(&sender.name))
    }

    /// A call that sends with a mail tool and names no account: with several mailboxes nobody
    /// knows which one is meant.
    pub(crate) fn one_mailbox_for_tool(&self, tool: &str) -> Result<(), ApiError> {
        let toolkit: Vec<&'static str> = toolkit_of(tool).into_iter().collect();
        self.one_mailbox(&toolkit)
    }

    fn one_mailbox(&self, toolkits: &[&'static str]) -> Result<(), ApiError> {
        let open = self.active_mailboxes(toolkits)?;
        if open.len() < 2 {
            return Ok(());
        }
        let open: Vec<Mailbox> = open
            .iter()
            .map(|(toolkit, account)| self.mailbox_from(toolkit, account))
            .collect();
        // Signed in to twice: two accounts, but one mailbox.
        let same = |other: &Mailbox| {
            other.toolkit == open[0].toolkit && other.email.eq_ignore_ascii_case(&open[0].email)
        };
        if !open[0].email.is_empty() && open.iter().all(same) {
            return Ok(());
        }
        let list: Vec<String> = open
            .iter()
            .map(|mailbox| format!("{} ({})", mailbox.name, mailbox.account_id))
            .collect();
        Err(ApiError::coded(
            StatusCode::CONFLICT,
            "mailbox_unclear",
            format!(
                "Nicht gesendet: Mehrere Postfächer sind verbunden und keins ist genannt. Nenne das richtige mit `--account ID`: {}. Weißt du nicht, welches gemeint ist, frag nach.",
                list.join(", ")
            ),
        ))
    }
}

/// The account a delivery names itself.
fn named_account(delivery: &Value) -> Option<String> {
    ["connectedAccountId", "connected_account_id"]
        .iter()
        .find_map(|key| delivery[*key].as_str())
        .filter(|id| !id.is_empty())
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mail_tool_belongs_to_a_mailbox() {
        assert_eq!(toolkit_of("GMAIL_SEND_EMAIL"), Some("gmail"));
        assert_eq!(toolkit_of("OUTLOOK_REPLY_EMAIL"), Some("outlook"));
        for tool in ["SLACK_SEND_MESSAGE", "mcp__post__gmail_send", "GMAILER_X"] {
            assert_eq!(toolkit_of(tool), None, "{tool}");
        }
    }
}
