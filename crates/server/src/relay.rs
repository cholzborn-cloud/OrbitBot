//! Relayed requests (ADR 16, "Relayed requests (D20)"): a turn that works for another Orbi
//! never carries the user's permission for private data. Private routes ask the user with
//! one approval card in the worker's own direct chat and tell the Orbi to answer "blocked".
//! A child module of `runner`, so it shares its private state.

use super::App;
use crate::approvals::{Risk, RiskReason};
use crate::db::{Approval, Report};
use crate::error::ApiError;
use axum::http::StatusCode;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

/// Who a relayed turn works for.
pub struct Relay {
    /// The name of the Orbi whose request this is.
    pub asker: String,
    /// The delegation, or for a group member that only another Orbi named, the turn: the
    /// grant of one card never reaches another job.
    pub scope: String,
}

impl App {
    /// A group member that only another Orbi named has no request of the user: its follow-up
    /// turn carries no text (`next_group_round`).
    pub(super) fn unasked_group_turn(&self, bot_id: &str) -> bool {
        let turn = self.with_run(bot_id, |run| run.turn);
        self.db.message(turn).is_some_and(|m| {
            let round = m.card.as_ref().and_then(|c| c["round"].as_i64());
            m.role == "group" && round > Some(1) && m.text.is_empty()
        })
    }

    /// Whether the running turn of this Orbi works for another Orbi instead of the user. The
    /// turn decides, never the text of a brief: a brief that quotes the user is still relayed.
    pub fn relayed_turn(&self, bot_id: &str) -> Option<Relay> {
        let (serving, origin, turn) = self.with_run(bot_id, |run| {
            (run.serving, Some(run.origin.clone()), run.turn)
        });
        if let Some(id) = serving {
            let asker = self
                .db
                .delegation(id)
                .and_then(|d| self.db.bot(&d.from_bot))
                .map_or_else(|| "Ein anderer Orbi".to_string(), |bot| bot.name);
            return Some(Relay {
                asker,
                scope: format!("d{id}"),
            });
        }
        if origin.as_deref() == Some("peer") || self.unasked_group_turn(bot_id) {
            return Some(Relay {
                asker: "Ein anderer Orbi".into(),
                scope: format!("t{turn}"),
            });
        }
        None
    }

    /// The user's words the work of this delegation started with: what they wrote in the turn of
    /// the first Orbi that asked for help. Only for the reviewer (ADR 33): in the worker's own
    /// chat they are not there, and without them a wish like "clean up Mia's chat" looks like
    /// another Orbi prying. They waive no card by themselves (D20).
    pub(crate) fn asked_of_the_asker(&self, bot_id: &str) -> Option<String> {
        let serving = self.with_run(bot_id, |run| run.serving)?;
        let first = self.db.delegation(serving)?;
        let root = self.db.delegation(first.root_id).unwrap_or(first);
        let turn = self.db.message(root.turn_id)?;
        let theirs = matches!(self.turn_origin(&turn).as_str(), "user" | "group")
            && !turn.card_answer
            && !turn.text.is_empty();
        theirs.then_some(turn.text)
    }

    /// The private route `action` (on `target`) may go ahead in this turn: always in a turn the
    /// user started, in a relayed turn only once the user allowed that very card. Without any
    /// running turn nothing is private-safe to tell, so the route is refused.
    pub async fn relay_gate(
        self: &Arc<Self>,
        bot_id: &str,
        action: &str,
        target: &str,
    ) -> Result<(), ApiError> {
        if !self.state().get(bot_id).is_some_and(|s| s.run.is_some()) {
            return Err(ApiError::coded(
                StatusCode::FORBIDDEN,
                "no_running_turn",
                "Nicht ausgeführt: Gerade läuft kein Auftrag für dich. Mac, Brain-Ordner, Routinen, neue Orbis und Gruppen, Geheimnisse, Plugins und andere Chats gehen nur innerhalb einer laufenden Aufgabe.",
            ));
        }
        match self.relayed_turn(bot_id) {
            Some(relay) => self.relay_check(bot_id, &relay, action, target).await,
            None => Ok(()),
        }
    }

    /// Like `relay_gate` for a turn already known to be relayed. One card per delegation, action
    /// and target (the key is the hash of the whole target, never a cut-off start); an allowed
    /// card is used up by the first call that passes. Looking at or using the Mac screen
    /// (`mac_view`, `mac_operate`) and reading in the Brain folder (`brain_read`) is one card for
    /// the whole delegation: it stays valid, and operating covers looking.
    pub async fn relay_check(
        self: &Arc<Self>,
        bot_id: &str,
        relay: &Relay,
        action: &str,
        target: &str,
    ) -> Result<(), ApiError> {
        let key = |action: &str| {
            use sha1::Digest;
            format!(
                "relay:{}:{action}:{}",
                relay.scope,
                crate::hex(&sha1::Sha1::digest(target.as_bytes()))
            )
        };
        let kind = key(action);
        let granted = match action {
            "mac_view" => {
                self.db.has_relay_grant(bot_id, &kind)
                    || self.db.has_relay_grant(bot_id, &key("mac_operate"))
            }
            "mac_operate" | "brain_read" => self.db.has_relay_grant(bot_id, &kind),
            _ => self.db.use_relay_grant(bot_id, &kind),
        };
        if granted {
            return Ok(());
        }
        // The card shows the whole target up to 300 characters; a longer one is cut with its
        // length and the full text goes into the detail.
        let length = target.chars().count();
        let shown: String = if length > 300 {
            let start: String = target.chars().take(300).collect();
            format!("{start}… ({length} Zeichen)")
        } else {
            target.to_string()
        };
        let user = crate::prompt::capitalize(&self.user().nom());
        let last = self.db.last_approval_status(bot_id, &kind);
        match last.as_deref() {
            Some("denied") => {
                return Err(self.relayed_error(relay, &user, "abgelehnt"));
            }
            Some("pending") => {}
            _ => {
                let risk = Risk::Ask {
                    reason: RiskReason::System,
                    kind: kind.clone(),
                    text: self.relay_question(&relay.asker, action, &shown),
                    detail: Some({
                        let mut detail: String = self.tr(
                            "Die Bitte kommt von einem anderen Orbi, nicht direkt von dir. Ohne deine Freigabe bleibt es dabei.",
                            "The request comes from another Orbi, not directly from you. Without your approval nothing happens.",
                        ).into();
                        if length > 300 {
                            detail.push_str(&format!(
                                "\n\n{}\n{target}",
                                self.tr("Vollständig:", "In full:")
                            ));
                        }
                        detail
                    }),
                };
                // In the modes "auto" and "all" no card and no stored grant is needed (ADR 33).
                if self.mode_allows(bot_id, &risk).await {
                    return Ok(());
                }
                let extra = json!({
                    "relay": true,
                    "label": self.tr("Bitte eines anderen Orbis", "Request from another Orbi"),
                    "asker": relay.asker,
                });
                // No waiting: the Orbi answers its asker "blocked", the card stays for the user.
                let _ = self
                    .approval_with(bot_id, &risk, Duration::ZERO, extra)
                    .await;
            }
        }
        Err(self.relayed_error(relay, &user, "wartet"))
    }

    /// What a decision on a relay card does (D20). It never starts a new turn: a turn without the
    /// relay would find every gated route open. A card allowed while the relayed work still runs
    /// just waits there for the call; once that work is over, one line in the worker's own chat
    /// says so. Denied and expired cards say nothing.
    pub(super) fn relay_decided(&self, a: &Approval, status: &str) {
        let scope = a.kind.split(':').nth(1).unwrap_or_default();
        if status != "allowed"
            || self
                .relayed_turn(&a.bot_id)
                .is_some_and(|r| r.scope == scope)
        {
            return;
        }
        let asker = a
            .message_id
            .and_then(|id| self.db.message(id))
            .and_then(|m| m.card)
            .and_then(|card| card["asker"].as_str().map(String::from))
            .unwrap_or_else(|| self.tr("der andere Orbi", "the other Orbi").to_string());
        let text = if self.language() == "Englisch" {
            format!("Allowed. Tell {asker} the request may come again.")
        } else {
            format!("Erlaubt. Sag {asker}, die Bitte darf noch einmal kommen.")
        };
        if let Some(m) = self
            .db
            .add_message(&a.bot_id, "bot", &text, None, false, None)
            .report("say that a relay card was allowed")
        {
            self.push_message(&m);
        }
    }

    fn relayed_error(&self, relay: &Relay, user: &str, state: &str) -> ApiError {
        let asker = &relay.asker;
        let text = if state == "abgelehnt" {
            format!(
                "Nicht ausgeführt: {user} hat das für die Bitte von {asker} abgelehnt. Antworte {asker} mit „Status: blockiert“ und „Was fehlt: Freigabe von {user}, abgelehnt“. Versuch es nicht anders."
            )
        } else {
            format!(
                "Nicht ausgeführt: Die Bitte kommt von {asker}, nicht direkt von {user}. {user} bekommt dazu eine Frage in deinem Chat. Antworte {asker} jetzt mit „Status: blockiert“ und „Was fehlt: Freigabe von {user}“ und warte nicht. Versuch es nicht anders."
            )
        };
        ApiError::coded(StatusCode::FORBIDDEN, "relayed_private", text)
    }

    /// The question on the card, in the words of the Settings language.
    fn relay_question(&self, asker: &str, action: &str, target: &str) -> String {
        let english = self.language() == "Englisch";
        let (de, en) = match action {
            "mac_pull" | "mac_fetch" => (
                format!("`{target}` von deinem Mac lese"),
                format!("read `{target}` from your Mac"),
            ),
            "mac_run" => (
                format!("auf deinem Mac `{target}` ausführe"),
                format!("run `{target}` on your Mac"),
            ),
            "mac_view" => (
                "deinen Mac-Bildschirm ansehe".to_string(),
                "look at your Mac screen".to_string(),
            ),
            "mac_operate" => (
                "deinen Mac-Bildschirm bediene (klicken, tippen, Tasten)".to_string(),
                "use your Mac screen (click, type, keys)".to_string(),
            ),
            "mac_push" => (
                format!("eine Datei nach `{target}` auf deinem Mac lege"),
                format!("put a file at `{target}` on your Mac"),
            ),
            "brain_read" => (
                "in deinem Brain-Ordner suche und Notizen lese".to_string(),
                "search your Brain folder and read notes there".to_string(),
            ),
            "brain_write" => (
                format!("in deinen Brain-Ordner schreibe: {target}"),
                format!("write to your Brain folder: {target}"),
            ),
            // A routine runs later as the worker's own turn.
            "routine" => (
                format!("diese Routine einrichte: {target}"),
                format!("set up this routine: {target}"),
            ),
            // An Orbi or a group works later in turns of its own, a new one at once.
            "orbi_create" => (
                format!("diesen Orbi anlege: {target}"),
                format!("create this Orbi: {target}"),
            ),
            "orbi_change" => (
                format!("diesen Orbi ändere: {target}"),
                format!("change this Orbi: {target}"),
            ),
            "group_create" => (
                format!("diese Gruppe anlege: {target}"),
                format!("create this group: {target}"),
            ),
            "group_change" => (
                format!("diese Gruppe so ändere: {target}"),
                format!("change this group to: {target}"),
            ),
            "secret_run" => (
                format!("mit deinem Geheimnis „{target}“ einen Befehl ausführe"),
                format!("run a command with your secret “{target}”"),
            ),
            "secret_totp" => (
                format!("den Code für „{target}“ abrufe"),
                format!("fetch the code for “{target}”"),
            ),
            "browser_login" => (
                format!("mich mit „{target}“ im Browser anmelde"),
                format!("sign in with “{target}” in the browser"),
            ),
            "plugin_run" => (
                format!("`{target}` in deinen verbundenen Konten ausführe"),
                format!("run `{target}` in your connected accounts"),
            ),
            "history" if target == "direct" => (
                "unseren privaten Chat-Verlauf lese".to_string(),
                "read the history of our private chat".to_string(),
            ),
            "history" => (
                format!("den Verlauf des Chats „{target}“ lese"),
                format!("read the history of the chat “{target}”"),
            ),
            // `botctl app GET /pairs/…`: what the worker and another Orbi wrote each other.
            "pair" => (
                format!("meine Nachrichten mit {target} lese"),
                format!("read my messages with {target}"),
            ),
            _ => (format!("`{target}` mache"), format!("do `{target}`")),
        };
        if english {
            format!("{asker} wants me to {en}. Allow?")
        } else {
            format!("{asker} möchte, dass ich {de}. Erlauben?")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_app;
    use super::super::tests::idle_run;
    use super::*;
    use crate::approval_review::ApprovalMode;
    use crate::approval_review::fake::{self, FakeReviewer};

    #[tokio::test]
    async fn without_a_running_turn_a_private_route_is_refused() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let refused = app.relay_gate(&bot.id, "mac_run", "ls").await.unwrap_err();
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        assert_eq!(refused.code, "no_running_turn");
        // A turn of the user's own goes ahead.
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        assert!(app.relay_gate(&bot.id, "mac_run", "ls").await.is_ok());
    }

    #[test]
    fn an_unasked_group_member_is_relayed_too() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        // The follow-up turn of a member only another Orbi named: round 2, no text.
        let card = json!({ "round": 2 });
        let turn = app
            .db
            .add_message(&bot.id, "group", "", Some(&card), false, Some("running"))
            .unwrap();
        let mut run = idle_run();
        run.origin = "group".into();
        run.turn = turn.id;
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let relay = app.relayed_turn(&bot.id).expect("relayed");
        assert_eq!(relay.scope, format!("t{}", turn.id));
        // A group message with the user's words is not.
        let asked = app
            .db
            .add_message(
                &bot.id,
                "group",
                "Hallo",
                Some(&card),
                false,
                Some("running"),
            )
            .unwrap();
        app.with_run(&bot.id, |run| run.turn = asked.id);
        assert!(app.relayed_turn(&bot.id).is_none());
    }

    /// Live test round 2: "Mia's chat is full of junk, do something" made a card in mode Auto,
    /// because the reviewer never saw what the user had asked.
    #[tokio::test]
    async fn the_reviewer_of_a_relayed_action_sees_what_the_user_asked_the_asker() {
        let app = test_app();
        let reviewer = FakeReviewer::allow();
        fake::set(&app, reviewer.clone());
        let asker = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let worker = app.db.create_bot("Mia", None, "claude", None, None, false);
        set_mode(&app, &worker.id, ApprovalMode::Auto);
        let wish = app
            .db
            .add_message(
                &asker.id,
                "user",
                "Mias Chat ist voll mit Müll",
                None,
                false,
                Some("done"),
            )
            .unwrap();
        let (delegation, ..) = app
            .db
            .create_delegation(&crate::db::NewDelegation {
                from_bot: &asker.id,
                to_bot: &worker.id,
                turn_id: wish.id,
                brief: "Sieh deinen Chat durch",
                idempotency_key: "k",
                origin: None,
                parent_id: None,
                root_id: None,
                depth: 1,
                deadline: None,
                say: None,
                join: false,
            })
            .unwrap();
        app.pretend_serving(&worker.id, delegation.id);
        assert!(
            app.relay_gate(&worker.id, "history", "direct")
                .await
                .is_ok()
        );
        let prompt = reviewer.prompts.lock().unwrap().join("");
        assert!(prompt.contains("Mias Chat ist voll mit Müll"), "{prompt}");
        assert!(app.db.pending_approvals(Some(&worker.id)).is_empty());
    }

    /// A draft whose delivery posts publicly must not go out on words that only ask to send a
    /// message: "schick die Mail an X" never covers a public post.
    #[tokio::test]
    async fn a_public_post_delivery_never_goes_out_on_message_words() {
        use super::super::tests::outbound_app;
        use std::sync::atomic::Ordering;
        let draft = |tool: &str| {
            crate::outbound::Draft::from_request(&json!({
                "channel": "email",
                "recipients": ["X"],
                "body": "Hallo",
                "delivery": {
                    "plugin": "composio", "tool": tool, "arguments": {},
                    "argumentMap": {"recipients": "to", "body": "text"}
                }
            }))
            .unwrap()
        };
        let (app, bot, sender) = outbound_app("user", "schick die Mail an X");
        let post = app
            .request_send(&bot.id, &draft("TWITTER_CREATION_OF_A_POST"))
            .await
            .unwrap();
        assert_eq!(post["status"], "draft");
        assert_eq!(sender.0.load(Ordering::Relaxed), 0);
        // A real message tool still goes out on the user's words.
        let mail = app
            .request_send(&bot.id, &draft("SLACK_SEND_MESSAGE"))
            .await
            .unwrap();
        assert_eq!(mail["status"], "sent");
        assert_eq!(sender.0.load(Ordering::Relaxed), 1);
    }

    fn set_mode(app: &App, id: &str, mode: ApprovalMode) {
        let patch = crate::db::BotPatch {
            approval_mode: Some(mode),
            ..Default::default()
        };
        app.db.update_bot(id, patch).unwrap();
    }

    #[tokio::test]
    async fn a_relayed_route_follows_the_mode_of_the_worker() {
        for (mode, passes) in [
            (ApprovalMode::Ask, false),
            (ApprovalMode::Auto, true),
            (ApprovalMode::All, true),
        ] {
            let app = test_app();
            fake::set(&app, FakeReviewer::allow());
            let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
            set_mode(&app, &bot.id, mode);
            app.pretend_serving(&bot.id, 1);
            let result = app.relay_gate(&bot.id, "mac_run", "ls").await;
            assert_eq!(result.is_ok(), passes, "{mode:?}");
            // Allowed by the mode leaves neither a card nor a grant.
            assert_eq!(
                app.db.pending_approvals(Some(&bot.id)).len(),
                usize::from(!passes)
            );
        }
        // The reviewer said no: the card as before.
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.pretend_serving(&bot.id, 1);
        assert!(app.relay_gate(&bot.id, "mac_run", "ls").await.is_err());
        assert_eq!(app.db.pending_approvals(Some(&bot.id)).len(), 1);
    }

    /// `botctl send` from the user's turn, a routine and a peer: what the mode allows goes out.
    #[tokio::test]
    async fn a_send_follows_the_mode_unless_a_rule_or_a_reply_keeps_the_draft() {
        use super::super::tests::{outbound_app, outbound_draft};
        use std::sync::atomic::Ordering;
        for origin in ["user", "routine", "event"] {
            for (mode, reviewer, sent) in [
                (ApprovalMode::Ask, FakeReviewer::allow(), false),
                (ApprovalMode::Auto, FakeReviewer::allow(), true),
                (
                    ApprovalMode::Auto,
                    FakeReviewer::says(r#"{"decision":"ask"}"#),
                    false,
                ),
                (ApprovalMode::All, FakeReviewer::allow(), true),
            ] {
                let (app, bot, sender) = outbound_app(origin, "Kümmere dich um die Post");
                fake::set(&app, reviewer);
                set_mode(&app, &bot.id, mode);
                let result = app.request_send(&bot.id, &outbound_draft()).await.unwrap();
                let want = if sent { "sent" } else { "draft" };
                assert_eq!(result["status"], want, "{origin} {mode:?}");
                assert_eq!(sender.0.load(Ordering::Relaxed), usize::from(sent));
            }
        }
        let (app, bot, sender) = outbound_app("routine", "");
        set_mode(&app, &bot.id, ApprovalMode::All);
        app.db
            .add_attachment("f1", &bot.id, "a.pdf", "application/pdf", 12)
            .unwrap();
        let mut reply = outbound_draft();
        reply.in_reply_to = Some(crate::outbound::InReplyTo {
            event_id: 1,
            thread_id: None,
            message_id: None,
            from: "x@example.com".into(),
            at: 0,
            quote: "Hallo".into(),
        });
        let result = app.request_send(&bot.id, &reply).await.unwrap();
        assert_eq!(result["status"], "draft", "a reply to a mail stays a draft");
        app.db
            .add_approval_rule("nachricht", "ask", None, None)
            .unwrap();
        let result = app.request_send(&bot.id, &outbound_draft()).await.unwrap();
        assert_eq!(result["status"], "draft", "an Erst fragen rule wins");
        assert_eq!(sender.0.load(Ordering::Relaxed), 0);
        // A public post and a file go out in "all" too.
        let (app, bot, sender) = outbound_app("routine", "");
        set_mode(&app, &bot.id, ApprovalMode::All);
        app.db
            .add_attachment("f1", &bot.id, "a.pdf", "application/pdf", 12)
            .unwrap();
        let mut file = outbound_draft();
        file.attachments = app.draft_files(&bot.id, &["f1".to_string()]).unwrap();
        let result = app.request_send(&bot.id, &file).await.unwrap();
        assert_eq!(result["status"], "sent");
        assert_eq!(sender.0.load(Ordering::Relaxed), 1);
        let log = app.db.worklog(&bot.id, 1);
        assert!(log[0]["text"].as_str().unwrap().contains("Alles erlauben"));
    }

    #[tokio::test]
    async fn without_an_account_an_allowed_send_stays_a_draft() {
        use super::super::tests::{outbound_app, outbound_draft};
        let (app, bot, _) = outbound_app("routine", "");
        set_mode(&app, &bot.id, ApprovalMode::All);
        *app.outbound.write().unwrap() = std::sync::Arc::new(crate::outbound::Unavailable);
        let result = app.request_send(&bot.id, &outbound_draft()).await.unwrap();
        assert_eq!(result["status"], "draft");
    }
}
