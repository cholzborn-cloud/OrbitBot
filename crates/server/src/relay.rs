//! Relayed requests (ADR 16, "Relayed requests (D20)"): a turn that works for another Orbi
//! never carries the user's permission for private data. Private routes ask the user with
//! one approval card in the worker's own direct chat and tell the Orbi to answer "blocked".
//! A child module of `runner`, so it shares its private state.

use super::App;
use crate::approval_review::ApprovalMode;
use crate::approvals::{Risk, RiskReason};
use crate::db::{Approval, Report};
use crate::error::ApiError;
use axum::http::StatusCode;
use serde_json::{Value, json};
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

/// So much of a target stands in the question; a longer one is whole in the details.
const SHOWN: usize = 300;

/// What another Orbi's request is about. The yes counts for all of it.
#[derive(Default)]
pub struct RelayAsk<'a> {
    pub target: &'a str,
    /// Where or on what: a folder, the arguments of a plugin, the command that gets a secret.
    pub place: String,
    /// More of it for the details of the card.
    pub detail: Option<String>,
    /// What the texts leave out: ids behind a name, every argument.
    pub whole: Value,
}

impl<'a> RelayAsk<'a> {
    pub fn of(target: &'a str) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    pub fn with(target: &'a str, whole: Value) -> Self {
        Self {
            target,
            whole,
            ..Self::default()
        }
    }
}

/// Whether the card `kind` (`relay:scope:action:digest`) is the user's alone when its run comes
/// from outside: no approval mode answers it (`mode_allows`).
pub(crate) fn users_alone_from_outside(kind: &str) -> bool {
    let mut parts = kind.split(':');
    parts.next() == Some("relay")
        && parts
            .nth(1)
            .is_some_and(|action| asks_from_outside(action) || matches!(action, "history" | "pair"))
}

/// What data from outside must not do without the user's yes, in any approval mode: change who
/// does what later, and, working for such a run, read the chat of the asked Orbi.
fn asks_from_outside(action: &str) -> bool {
    matches!(
        action,
        "skill_create" | "orbi_create" | "orbi_change" | "group_create" | "group_change"
    )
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
        self.users_words(self.with_run(bot_id, |run| run.serving)?)
    }

    /// The same for a delegation the Orbi no longer works on.
    fn users_words(&self, delegation: i64) -> Option<String> {
        let first = self.db.delegation(delegation)?;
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
        self.relay_gate_for(bot_id, action, RelayAsk::of(target))
            .await
    }

    /// `relay_gate` for a call that is more than its name: the yes counts for `asked.whole` only.
    pub async fn relay_gate_for(
        self: &Arc<Self>,
        bot_id: &str,
        action: &str,
        asked: RelayAsk<'_>,
    ) -> Result<(), ApiError> {
        if !self.state().get(bot_id).is_some_and(|s| s.run.is_some()) {
            return Err(ApiError::coded(
                StatusCode::FORBIDDEN,
                "no_running_turn",
                "Nicht ausgeführt: Gerade läuft kein Auftrag für dich. Mac, Brain-Ordner, Routinen, neue Skills, Orbis und Gruppen, Geheimnisse, Plugins und andere Chats gehen nur innerhalb einer laufenden Aufgabe.",
            ));
        }
        match self.relayed_turn(bot_id) {
            // A check-in makes no card for the user to decide (ADR 40).
            Some(_) if self.nudging(bot_id) => Err(self.nudge_refusal()),
            Some(relay) => self.relay_check(bot_id, &relay, action, asked).await,
            None if asks_from_outside(action) && self.outside_run(bot_id) => {
                let turn = self.with_run(bot_id, |run| run.turn);
                let relay = Relay {
                    asker: self
                        .tr("Eine Mail oder ein Webhook", "A mail or a webhook")
                        .into(),
                    scope: format!("o{turn}"),
                };
                self.relay_check(bot_id, &relay, action, asked).await
            }
            None => Ok(()),
        }
    }

    /// The Orbi for whom this one may read chats without a card: the user asked that one directly, and
    /// it could read them itself just as well (ADR 33). Only if both are in "Auto", only for a search, a found file
    /// or a direct chat, and only as far as that Orbi sees (`find_for`, `sees_file`). A job handed on
    /// again, a run from outside, an "Ask first" of one of the two and a no in this job keep the card.
    pub(crate) fn reads_along(
        &self,
        bot_id: &str,
        action: &str,
        asked: &RelayAsk<'_>,
    ) -> Option<String> {
        let relay = self.relayed_turn(bot_id)?;
        let job = self
            .db
            .delegation(self.with_run(bot_id, |run| run.serving)?)?;
        let mode = |id: &str| self.db.bot(id).map(|bot| bot.approval_mode);
        let direct = job.parent_id.is_none() && self.users_words(job.id).is_some();
        if !direct
            || self.nudging(bot_id)
            || self.outside_run(bot_id)
            || self.db.outside_turn(job.turn_id)
            || mode(bot_id) != Some(ApprovalMode::Auto)
            || mode(&job.from_bot) != Some(ApprovalMode::Auto)
        {
            return None;
        }
        if action == "find_copy" && !self.sees_file(&job.from_bot, asked.whole.as_str()?) {
            return None;
        }
        let kind = self.relay_kind(&relay.scope, action, asked).ok()?;
        let denied = |status: Option<String>| status.as_deref() == Some("denied");
        if denied(self.db.last_approval_status(bot_id, &kind))
            || action == "find" && denied(self.db.last_chat_search_status(bot_id, &relay.scope))
        {
            return None;
        }
        let risk = Risk::Ask {
            reason: RiskReason::System,
            kind,
            text: self.relay_question(&relay.asker, action, &self.on_card(asked.target), ""),
            detail: None,
        };
        if self.must_ask(bot_id, &risk) || self.must_ask(&job.from_bot, &risk) {
            return None;
        }
        self.log_allowance(&self.db.bot(bot_id)?, RiskReason::System, &risk);
        Some(job.from_bot)
    }

    /// `relay:scope:action:digest`. Keyed: the kind is stored, and a call may hold login details.
    fn relay_kind(
        &self,
        scope: &str,
        action: &str,
        asked: &RelayAsk<'_>,
    ) -> Result<String, ApiError> {
        let digest = self
            .db
            .action_digest(&json!([asked.target, asked.place, asked.whole]))
            .map_err(crate::internal)?;
        Ok(format!("relay:{scope}:{action}:{digest}"))
    }

    /// Like `relay_gate` for a turn already known to be relayed. One card per delegation, action
    /// and whole call (the key is a keyed digest of all of it, never of a cut-off start); an allowed
    /// card is used up by the first call that passes. Looking at or using the Mac screen
    /// (`mac_view`, `mac_operate`) and reading in the Brain folder (`brain_read`) is one card for
    /// the whole delegation: it stays valid, and operating covers looking.
    pub async fn relay_check(
        self: &Arc<Self>,
        bot_id: &str,
        relay: &Relay,
        action: &str,
        asked: RelayAsk<'_>,
    ) -> Result<(), ApiError> {
        let kind = self.relay_kind(&relay.scope, action, &asked)?;
        let granted = match action {
            "mac_view" => {
                self.db.has_relay_grant(bot_id, &kind)
                    || self
                        .relay_kind(&relay.scope, "mac_operate", &asked)
                        .is_ok_and(|kind| self.db.has_relay_grant(bot_id, &kind))
            }
            "mac_operate" | "brain_read" => self.db.has_relay_grant(bot_id, &kind),
            _ => self.db.use_relay_grant(bot_id, &kind),
        };
        if granted {
            return Ok(());
        }
        let from_outside = relay.scope.starts_with('o');
        // The card shows the whole target up to 300 characters; a longer one is cut with its
        // length and the full text goes into the detail.
        // Covered before it is cut: half a password would not be known as one.
        let cut = |text: &str| {
            let length = text.chars().count();
            if length > SHOWN {
                let start: String = text.chars().take(SHOWN).collect();
                format!("{start}… ({length} Zeichen)")
            } else {
                text.to_string()
            }
        };
        let (target, place) = (self.on_card(asked.target), self.on_card(&asked.place));
        let mut full = [&target, &place]
            .into_iter()
            .filter(|text| text.chars().count() > SHOWN)
            .cloned()
            .collect::<Vec<_>>();
        full.extend(asked.detail.as_deref().map(|text| self.on_card(text)));
        let user = crate::prompt::capitalize(&self.user().nom());
        let last = self.db.last_approval_status(bot_id, &kind);
        // One question about searching the chats per job: a no counts for other words too, and an
        // open one is not joined by the next.
        let search = (action == "find")
            .then(|| self.db.last_chat_search_status(bot_id, &relay.scope))
            .flatten();
        if search.as_deref() == Some("denied") {
            return Err(self.relayed_error(relay, &user, "abgelehnt"));
        }
        match last.as_deref() {
            Some("denied") => {
                return Err(self.relayed_error(relay, &user, "abgelehnt"));
            }
            Some("pending") => {}
            _ => {
                let risk = Risk::Ask {
                    reason: RiskReason::System,
                    kind: kind.clone(),
                    text: self.relay_question(&relay.asker, action, &cut(&target), &cut(&place)),
                    detail: Some({
                        let mut detail: String = if from_outside {
                            self.tr(
                                "Diesen Lauf haben eine Mail, ein Webhook oder ein Prüf-Skript ausgelöst, nicht du. Ohne deine Freigabe bleibt es dabei.",
                                "A mail, a webhook or a check script started this run, not you. Without your approval nothing happens.",
                            )
                        } else {
                            self.tr(
                                "Die Bitte kommt von einem anderen Orbi, nicht direkt von dir. Ohne deine Freigabe bleibt es dabei.",
                                "The request comes from another Orbi, not directly from you. Without your approval nothing happens.",
                            )
                        }
                        .into();
                        if !full.is_empty() {
                            detail.push_str(&format!(
                                "\n\n{}\n{}",
                                self.tr("Vollständig:", "In full:"),
                                full.join("\n")
                            ));
                        }
                        detail
                    }),
                };
                // In the modes "auto" and "all" no card and no stored grant is needed (ADR 33).
                if self.mode_allows(bot_id, &risk).await {
                    return Ok(());
                }
                if search.as_deref() == Some("pending") {
                    return Err(self.relayed_error(relay, &user, "wartet"));
                }
                let extra = json!({
                    "relay": true,
                    "label": if from_outside {
                        self.tr("Aus Mail oder Webhook", "From a mail or webhook")
                    } else {
                        self.tr("Bitte eines anderen Orbis", "Request from another Orbi")
                    },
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
    /// says so and gives the job to send back. Denied and expired cards say nothing.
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
        // Asking again only makes the next card, and no new turn starts here (ADR 16). What
        // works is the user writing the job to this Orbi: that turn is their own.
        // The job in the user's own words, never the brief: that is one Orbi talking to another.
        let job = scope
            .strip_prefix('d')
            .and_then(|id| self.users_words(id.parse().ok()?))
            .map(|words| self.on_card(&words));
        let english = self.language() == "Englisch";
        let text = match job {
            Some(job) if english => format!(
                "Allowed, but nothing has happened yet: I am no longer working on the request of {asker}. To have me do it now, send me this here:\n\n\"{job}\""
            ),
            Some(job) => format!(
                "Erlaubt, aber noch nichts passiert: An der Bitte von {asker} arbeite ich nicht mehr. Damit ich es jetzt mache, schick mir hier:\n\n„{job}“"
            ),
            None if english => {
                "Allowed, but nothing has happened yet. Tell me here in full what to do.".into()
            }
            None => {
                "Erlaubt, aber noch nichts passiert. Schreib mir hier den ganzen Auftrag.".into()
            }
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
        if relay.scope.starts_with('o') {
            return ApiError::coded(
                StatusCode::FORBIDDEN,
                "outside_run",
                format!(
                    "Nicht ausgeführt ({state}): Diesen Lauf haben Daten von außen ausgelöst. Das geht nur mit dem Ja von {user} auf der Karte in deinem Chat. Warte nicht und versuch es nicht anders; sag kurz, was du vorhattest."
                ),
            );
        }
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
    fn relay_question(&self, asker: &str, action: &str, target: &str, place: &str) -> String {
        let english = self.language() == "Englisch";
        let (de, en) = match action {
            "mac_pull" | "mac_fetch" => (
                format!("`{target}` von deinem Mac lese"),
                format!("read `{target}` from your Mac"),
            ),
            "mac_run" if !place.is_empty() => (
                format!("auf deinem Mac im Ordner `{place}` `{target}` ausführe"),
                format!("run `{target}` on your Mac in the folder `{place}`"),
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
            "mac_push" if !place.is_empty() => (
                format!("eine Datei nach `{target}` auf deinem Mac lege und die alte dort ersetze"),
                format!("put a file at `{target}` on your Mac and replace the old one there"),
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
            "skill_create" => (
                format!("diesen Skill für alle Orbis anlege: {target}"),
                format!("create this skill for all Orbis: {target}"),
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
                format!("mit deinem Geheimnis „{target}“ diesen Befehl ausführe: `{place}`"),
                format!("run this command with your secret “{target}”: `{place}`"),
            ),
            "secret_totp" => (
                format!("den Code für „{target}“ abrufe"),
                format!("fetch the code for “{target}”"),
            ),
            "browser_login" if !place.is_empty() => (
                format!("mich mit „{target}“ auf `{place}` im Browser anmelde"),
                format!("sign in with “{target}” on `{place}` in the browser"),
            ),
            "browser_login" => (
                format!("mich mit „{target}“ im Browser anmelde"),
                format!("sign in with “{target}” in the browser"),
            ),
            "plugin_run" if !place.is_empty() => (
                format!("`{target}` in deinen verbundenen Konten ausführe ({place})"),
                format!("run `{target}` in your connected accounts ({place})"),
            ),
            "plugin_run" => (
                format!("`{target}` in deinen verbundenen Konten ausführe"),
                format!("run `{target}` in your connected accounts"),
            ),
            "find" => (
                format!("in den Chats aller Orbis nach „{target}“ suche"),
                format!("search all Orbis' chats for “{target}”"),
            ),
            "find_copy" => (
                format!("die Datei „{target}“ eines anderen Orbis hole"),
                format!("fetch another Orbi's file “{target}”"),
            ),
            "orbi_history" => (
                format!("den Chat mit {target} lese"),
                format!("read the chat with {target}"),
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

    fn told(app: &App, from: &str, to: &str, turn: i64, parent: Option<i64>, key: &str) -> i64 {
        app.db
            .create_delegation(&crate::db::NewDelegation {
                from_bot: from,
                to_bot: to,
                turn_id: turn,
                brief: "Sieh nach",
                idempotency_key: key,
                origin: None,
                parent_id: parent,
                root_id: parent,
                depth: 1,
                deadline: None,
                say: None,
                join: false,
            })
            .unwrap()
            .0
            .id
    }

    /// Live tests N20, T11 and A086: eight cards for what the asking Orbi may read itself. What it may
    /// not, and every other way to such a job, keeps the card.
    #[tokio::test]
    async fn chats_are_read_along_only_as_the_asking_orbi_reads_them() {
        let app = test_app();
        let [cleo, ava, bea] = ["Cleo", "Ava", "Bea"].map(|name| {
            let id = app
                .db
                .create_bot(name, None, "claude", None, None, false)
                .id;
            set_mode(&app, &id, ApprovalMode::Auto);
            id
        });
        let add = |bot: &str, role: &str, text: &str| {
            app.db
                .add_message(bot, role, text, None, false, Some("done"))
                .unwrap()
                .id
        };
        let wish = add(&ava, "user", "Was ist am wichtigsten?");
        let job = told(&app, &ava, &bea, wish, None, "a");
        app.pretend_serving(&bea, job);
        let find = RelayAsk::with("OrbitBot", json!("find"));
        let chat = RelayAsk::with("Cleo", json!(cleo));
        let own = RelayAsk::with("direct", Value::Null);
        let all = || {
            [("find", &find), ("orbi_history", &chat), ("history", &own)]
                .map(|(action, asked)| app.reads_along(&bea, action, asked).is_some())
        };
        assert_eq!(all(), [true; 3]);
        // The asking Orbi or the asked one has to ask itself.
        for id in [&ava, &bea] {
            set_mode(&app, id, ApprovalMode::Ask);
            assert_eq!(all(), [false; 3]);
            set_mode(&app, id, ApprovalMode::Auto);
        }
        set_mode(&app, &ava, ApprovalMode::All);
        assert_eq!(all(), [false; 3]);
        set_mode(&app, &ava, ApprovalMode::Auto);
        // A no counts for the whole job, whatever the words are.
        let kind = format!("relay:d{job}:find:ab");
        let card = app
            .db
            .add_approval(&bea, "system", &kind, "Suche", None, "background", None)
            .unwrap();
        app.db.decide_approval(card.id, "denied").unwrap();
        assert_eq!(all(), [false, true, true]);
        // From the user over Cleo and Ava to Bea: Ava asks for itself, too.
        let first = add(&cleo, "user", "Frag herum");
        let first = told(&app, &cleo, &ava, first, None, "b");
        let turn = add(&ava, "peer", "Frag Bea");
        app.pretend_serving(&bea, told(&app, &ava, &bea, turn, Some(first), "c"));
        assert_eq!(all(), [false; 3]);
        // Work nobody ordered in the chat, and a turn from outside.
        let turn = add(&ava, "routine", "Jeden Morgen");
        app.pretend_serving(&bea, told(&app, &ava, &bea, turn, None, "d"));
        assert_eq!(all(), [false; 3]);
        let turn = add(&ava, "user", "Und jetzt?");
        app.db.mark_outside(turn).unwrap();
        app.pretend_serving(&bea, told(&app, &ava, &bea, turn, None, "e"));
        assert_eq!(all(), [false; 3]);
    }

    /// Live test N20: after a no the asked Orbi searched on with other words, five cards in a row.
    #[tokio::test]
    async fn one_job_asks_only_once_to_search_the_chats() {
        let app = test_app();
        let asker = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let worker = app.db.create_bot("Mia", None, "claude", None, None, false);
        set_mode(&app, &worker.id, ApprovalMode::Ask);
        let job = |key: &str| {
            app.db
                .create_delegation(&crate::db::NewDelegation {
                    from_bot: &asker.id,
                    to_bot: &worker.id,
                    turn_id: 1,
                    brief: "Was ist am wichtigsten?",
                    idempotency_key: key,
                    origin: None,
                    parent_id: None,
                    root_id: None,
                    depth: 1,
                    deadline: None,
                    say: None,
                    join: false,
                })
                .unwrap()
                .0
                .id
        };
        let cards = || app.db.pending_approvals(Some(&worker.id));
        app.pretend_serving(&worker.id, job("a"));
        for word in ["fehlgeschlagen", "Übergabe"] {
            let refused = app.relay_gate(&worker.id, "find", word).await;
            assert_eq!(refused.unwrap_err().code, "relayed_private");
        }
        assert_eq!(cards().len(), 1, "the open question covers the next search");
        app.db.decide_approval(cards()[0].id, "denied").unwrap();
        let refused = app.relay_gate(&worker.id, "find", "OrbitBot").await;
        assert!(refused.unwrap_err().error.contains("abgelehnt"));
        assert!(cards().is_empty(), "a no counts for the whole job");
        // A single chat is another question.
        let direct = app.relay_gate(&worker.id, "history", "direct").await;
        assert!(direct.is_err());
        assert_eq!(cards().len(), 1);
        // Another job may ask again.
        app.pretend_serving(&worker.id, job("b"));
        assert!(
            app.relay_gate(&worker.id, "find", "OrbitBot")
                .await
                .is_err()
        );
        assert_eq!(cards().len(), 2);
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
