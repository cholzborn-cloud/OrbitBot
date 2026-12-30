//! Approval cards as they run: what needs none, asking, deciding and expiring (the rules are in
//! `crate::approvals`). A child module of `runner`, so it shares its private state.

use super::card_target::{card_target, shown};
use super::{App, WaiterGuard, lock, user_origin};
use crate::approval_review::{ACTION, ApprovalMode, REVIEW_CONTENT};
use crate::approvals::{Risk, RiskReason};
use crate::db::{Approval, ApprovalRule, DbResult, Report};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// How long an `order:` or `grant:` card waits for the user (D20).
pub const ORDER_CARD_MINUTES: u64 = 15;

/// A login read from 1Password (D14): no rule, no earlier card and no word of the user waives it,
/// and the card has no "Immer erlauben". The same holds for a way out of the sandbox on a Mac
/// (`mac_escape:`). The approval mode decides whether there is a card at all (ADR 33).
fn always_asks(kind: &str) -> bool {
    kind.starts_with("1password:")
        || kind.starts_with(crate::approvals::ESCAPE_KIND)
        || kind.starts_with(crate::approvals::SCRIPT_KIND)
        || kind.starts_with(crate::approvals::FOREIGN_LOGIN_KIND)
        // No rule is read for the user's own login in "Nachfragen": the button would do nothing.
        || kind == "login_own"
}

/// Whether an "Immer erlauben" rule would spare the user this card the next time. Where no rule is
/// read (`allowed_by_rules`, `app_card`, a relayed request) the button would do nothing here and
/// still allow everything else with the same reason, so it is not offered.
pub(crate) fn rule_can_waive(risk: &Risk) -> bool {
    let Risk::Ask { reason, kind, .. } = risk else {
        return false;
    };
    reason.can_be_always_allowed()
        && !always_asks(kind)
        && !kind.starts_with("mac_ui:")
        && !kind.ends_with(":unklar")
        && !kind.starts_with("relay:")
        // A change in the app (`botctl app`), and a batch card: only its items are decided.
        && !matches!(kind.as_str(), "app" | "batch")
        && !crate::approvals::sends_logins(risk)
        && !crate::approvals::is_private_load(risk)
}

/// A click, a key or a script that does the same: the call says how, the screen says what. A yes
/// counts for the one call that waits for it and never for the same call later.
pub(crate) fn acts_on_screen(kind: &str) -> bool {
    kind.starts_with("mac_ui")
}

/// Which of the user's rules hold for an action.
#[derive(Default)]
struct RuleMatch {
    ask: bool,
    /// When the newest matching "ask first" rule was made.
    ask_at: Option<i64>,
    allow: bool,
}

/// The user's latest choice wins: an "Immer erlauben" newer than an "Erst fragen" rule for the same reason
/// lifts it, but only when it is as wide: no text of its own, or the same text (a "Vorher fragen bei X"
/// rule stays when the allow rule is for something else).
pub(crate) fn lifted(ask: &ApprovalRule, rules: &[ApprovalRule]) -> bool {
    rules.iter().any(|r| {
        r.mode == "allow"
            && r.reason == ask.reason
            && r.id > ask.id
            && match (r.contains.as_deref(), ask.contains.as_deref()) {
                // A rule for one app is only lifted by an allow for that very app: "Immer
                // erlauben" on a card names none and leaves it.
                (text, Some(other)) => text.is_some_and(|text| {
                    crate::app_rules::key(text) == crate::app_rules::key(other)
                }),
                (text, None) => text.is_none(),
            }
    })
}

/// Whether a card of this kind outlives a new message from the user (D20).
fn survives_user_message(kind: &str) -> bool {
    kind.starts_with("order:") || kind.starts_with("grant:")
}

impl App {
    // Approvals

    /// Whether `risk` may go ahead without a card, with the reason as text. "Ask first" rules
    /// win; then a card the user already allowed for this reason since their last message
    /// (one card per request, not one per command; never for deleting); then the user's `quote` (only in a turn
    /// they started), which may also name paths from the Orbi's reply right before it; then
    /// "always allow" rules, which never cover sending or publishing from background work.
    /// In a check-in nothing that would ask goes ahead at all (ADR 40).
    pub fn allowed_without_card(
        &self,
        bot_id: &str,
        risk: &Risk,
        quote: &str,
    ) -> Option<&'static str> {
        if matches!(risk, Risk::Ask { .. }) && self.nudging(bot_id) {
            return None;
        }
        self.allowed_by_rules(bot_id, risk, quote)
    }

    /// `allowed_without_card` without a look at what kind of turn runs.
    pub(crate) fn allowed_by_rules(
        &self,
        bot_id: &str,
        risk: &Risk,
        quote: &str,
    ) -> Option<&'static str> {
        let Risk::Ask {
            reason, kind, text, ..
        } = risk
        else {
            return Some("Erlaubt.");
        };
        self.note_private(bot_id, risk);
        // A risky Mac GUI action has no target parts to compare with the user's words, so
        // nothing they wrote, no earlier card and no rule waives it.
        if kind.starts_with("mac_ui:") {
            return None;
        }
        // A command that could not be read is covered by nothing: no quote, no earlier card, no rule.
        if kind.ends_with(":unklar") {
            return None;
        }
        // Login details leave the computer only with a yes on the card that names file and address:
        // an address in the user's message says where to, not that every password goes along.
        if crate::approvals::sends_logins(risk) {
            // "Alles erlauben" decides where the card would be made (`mode_allows_showing`).
            return None;
        }
        // A server-built order or grant card (D2) is always decided by the user.
        if survives_user_message(kind) || always_asks(kind) {
            return None;
        }
        let rules = self.rule_match(bot_id, risk);
        if rules.ask {
            return None;
        }
        // A load that takes something along after private data was read goes to the mode: no
        // earlier card and no words waive the look.
        if crate::approvals::is_private_load(risk) {
            return None;
        }
        // What the user took off a batch card in this request is asked again: no earlier card
        // and no quote waives it (ADR 34).
        let refused = self.refused_in_request(bot_id, risk);
        // Only money, sending, permanent deletion and publishing ask on their own; the rest runs
        // without a card (an "Erst fragen" rule above still wins). The login of a site the entry
        // does not list ("login") is the phishing guard and keeps the old rules.
        // In approval mode "ask" all nine reasons ask (ADR 33), not only those four.
        // A bounded way out of the sandbox on a Mac asks whatever its reason is.
        // In a run that data from outside started, every reason goes on to the mode
        // (`outside_verdict`): what is free for the user is looked at there.
        let bounded = crate::approvals::is_bounded_escape(risk);
        let every = bounded
            || self.outside_run(bot_id)
            || self
                .db
                .bot(bot_id)
                .is_some_and(|bot| bot.approval_mode == ApprovalMode::Ask);
        if !every
            && !refused
            && !crate::approvals::asks_by_default(risk)
            && kind != "login"
            && !crate::approvals::has_money_part(risk)
        {
            return Some("Erlaubt.");
        }
        // Who wants to be asked first gave no yes with the same words: each action asks, also
        // after an earlier card and with an "Immer erlauben" rule.
        let asked_first = self.wants_to_be_asked(bot_id, risk);
        let refused = refused || asked_first;
        let origin = self.run_origin(bot_id);
        // A turn resumed after a restart may already have done what the user's words or an
        // earlier card allowed: in it nothing of the request waives a card, only standing rules.
        let turn = self
            .state()
            .get(bot_id)
            .and_then(|s| s.run.as_ref())
            .map(|run| run.turn);
        let resumed = turn.is_some_and(|turn| self.db.resumed(turn));
        // The answer to a question card repeats the Orbi's own questions and options: it is
        // never the user's own words, so it never waives a card (ADR 12, 16).
        let answered_card = self
            .db
            .last_message(bot_id, "user")
            .is_some_and(|message| message.card_answer);
        // Private data the user asked for in the running request needs no card. Only their own
        // words in their own chat count; every other part of the command that asks still does.
        let only_private = crate::approvals::risk_reasons(risk)
            .into_iter()
            .filter(|reason| every || reason.asks_by_default())
            .all(|reason| {
                matches!(
                    reason,
                    crate::approvals::RiskReason::Private | crate::approvals::RiskReason::Calendar
                )
            });
        if origin.as_deref() == Some("user")
            && only_private
            && !refused
            && !resumed
            && !answered_card
            && self
                .db
                .last_message(bot_id, "user")
                .is_some_and(|m| crate::approvals::user_asked_for_private(&m.text, risk))
        {
            return Some("Erlaubt: Du hast danach gefragt.");
        }
        if *reason == crate::approvals::RiskReason::Message {
            // Here the words are those of the running turn, so that turn decides, not a
            // message the user wrote while it runs.
            if refused || resumed || !self.state().contains_key(bot_id) {
                return None;
            }
            let answered_card = turn
                .and_then(|id| self.db.message(id))
                .map_or(answered_card, |message| message.card_answer);
            let last = if answered_card {
                String::new()
            } else {
                self.current_request(bot_id).unwrap_or_else(|| {
                    self.db
                        .last_message(bot_id, "user")
                        .map(|message| message.text)
                        .unwrap_or_default()
                })
            };
            if crate::outbound::explicitly_requested(origin.as_deref(), quote, &last, risk) {
                return Some("Erlaubt: Die aktuelle Nachricht deckt das Senden ab.");
            }
            return None;
        }
        let since = self.request_since(bot_id);
        let unasked = self.unasked_group_turn(bot_id);
        let in_request = match origin.as_deref() {
            _ if unasked || resumed => false,
            origin if user_origin(origin) => true,
            // The decision on a card that outlived the wait arrives as an [event] turn. Only
            // that turn, for a user card of this request, still belongs to the request;
            // routines and every other background turn never inherit the grant.
            Some("event") => self
                .current_request(bot_id)
                .and_then(|text| {
                    let (id, _) = text.strip_prefix("Freigabe ")?.split_once(" (")?;
                    self.db.approval(id.parse().ok()?)
                })
                .is_some_and(|a| {
                    a.origin == "user" && a.status == "allowed" && a.created_at > since
                        // The same `botctl approve` again: the late yes itself answers it, once.
                        && !(kind == "approve" && a.kind == "approve" && a.text == self.on_card(text))
                }),
            _ => false,
        };
        let money = crate::approvals::has_money_part(risk);
        // A replaced file is not named by a quote, and an earlier card for deleting does not
        // cover it either: it is its own question.
        if kind.starts_with("mac_overwrite:") {
            return None;
        }
        // An earlier allowed card covers only its own reason: every part of the command that asks
        // must have been allowed (`rm ~/x; npm publish` still asks for the publication).
        let asking: Vec<_> = crate::approvals::risk_reasons(risk)
            .into_iter()
            .filter(|reason| every || reason.asks_by_default())
            .collect();
        // A yes to a deletion holds for what its card showed and for nothing else. The same call
        // again after a late yes is taken by its fingerprint where the card would be made
        // (`take_late_yes`), which also tells folders and arguments apart.
        if in_request
            && !asking.contains(&crate::approvals::RiskReason::Delete)
            && !refused
            && !money
            && !asking.is_empty()
            && asking
                .iter()
                .all(|reason| self.db.allowed_since(bot_id, reason.as_str(), since))
            // Notes allowed is not the calendar allowed.
            && (!bounded || self.db.allowed_kind_since(bot_id, kind, since))
        {
            return Some("Erlaubt: Du hast das für diesen Auftrag schon erlaubt.");
        }
        let last = self
            .db
            .last_message(bot_id, "user")
            .filter(|message| !message.card_answer);
        // A replaced file is not named by a quote, so the user's words do not waive its card.
        if kind.starts_with("mac_overwrite:") {
            return None;
        }
        let listed = last
            .as_ref()
            .and_then(|last| self.db.reply_before(bot_id, last.id))
            .unwrap_or_default();
        let last = last.map(|m| m.text).unwrap_or_default();
        // Money is never waived by the user's words (step 7, ADR 29): `said_reason` already says
        // no, and this is the backstop should another rule ever change.
        if origin.as_deref() == Some("user")
            && !refused
            && !resumed
            && !money
            && !answered_card
            && !quote.trim().is_empty()
            // "Installier das" names neither the app nor the page.
            && !(bounded && *reason == crate::approvals::RiskReason::System)
            && crate::approvals::user_said_covers_listed(quote.trim(), &last, &listed, risk)
        {
            return Some("Erlaubt: Die letzte Nachricht deckt das ab.");
        }
        if !money && !asked_first && rules.allow {
            return Some("Erlaubt durch eine Regel.");
        }
        None
    }

    /// When the running request started: the newest message that starts a user turn (ADR 16).
    /// A follow-up round of a group belongs to the request of the user's message it answers.
    pub(crate) fn request_since(&self, bot_id: &str) -> i64 {
        self.db
            .last_message(bot_id, "user,group,wake")
            .map_or(i64::MAX, |m| {
                let card = m.card.as_ref().filter(|c| c["round"].as_i64() > Some(1));
                let root = card
                    .and_then(|c| c["groupMessageId"].as_i64())
                    .and_then(|id| self.db.group_message(id));
                let direct = self.db.last_message(bot_id, "user,wake");
                root.map_or(m.created_at, |root| {
                    root.created_at
                        .max(direct.map_or(0, |direct| direct.created_at))
                })
            })
    }

    /// `request_since` for what a batch card holds. After "Chat leeren" no message is left: an
    /// item and its refusal then still count, while nothing else is allowed (`i64::MAX` there).
    pub(crate) fn batch_since(&self, bot_id: &str) -> i64 {
        match self.request_since(bot_id) {
            i64::MAX => 0,
            since => since,
        }
    }

    /// Whether the user took an action with one of these reasons off a batch card in this request.
    fn refused_in_request(&self, bot_id: &str, risk: &Risk) -> bool {
        let denied = self
            .db
            .batch_denied_reasons(bot_id, self.batch_since(bot_id))
            .unwrap_or_default();
        crate::approvals::risk_reasons(risk)
            .iter()
            .any(|reason| denied.contains(reason))
    }

    /// Whether the user wrote that they want to be asked first ("frag mich vorher"), in the request
    /// that runs or in their message right before it. Only a turn of the user counts: the late yes
    /// on a card and background work carry other people's words.
    fn wants_to_be_asked(&self, bot_id: &str, risk: &Risk) -> bool {
        let origin = self.run_origin(bot_id);
        if !user_origin(origin.as_deref()) {
            return false;
        }
        let request = self.current_request(bot_id).unwrap_or_default();
        if crate::approvals::wants_to_be_asked(&request) {
            return true;
        }
        if origin.as_deref() != Some("user") {
            return false;
        }
        // Their newest message counts too: it may have come while the turn runs.
        let said = self.db.own_words(bot_id, 2).unwrap_or_default();
        let Some(last) = said.first() else {
            return false;
        };
        crate::approvals::wants_to_be_asked(last)
            || said.get(1).is_some_and(|earlier| {
                let reasons = crate::approvals::risk_reasons(risk);
                crate::approvals::still_wants_to_be_asked(earlier, last, &reasons)
            })
    }

    /// The "Erst fragen" rules that hold for this Orbi, in words for its turn. The server sees only some
    /// steps itself: for a click in the browser the Orbi has to know them.
    pub(crate) fn ask_first(&self, bot_id: &str) -> Vec<String> {
        let mut rules = self.db.approval_rules();
        rules.retain(|r| {
            r.bot_id.as_deref().is_none_or(|b| b == bot_id)
                && RiskReason::parse(&r.reason)
                    .is_some_and(|reason| r.mode == "ask" || reason.can_be_always_allowed())
        });
        let mut words: Vec<String> = rules
            .iter()
            .filter(|r| r.mode == "ask" && !lifted(r, &rules))
            .filter_map(|r| {
                let name = RiskReason::parse(&r.reason)?.label_de();
                // With a text of its own the rule holds for every step that names it.
                let name = match r.contains {
                    Some(_) => "Jeder Schritt",
                    None => name,
                };
                let only = r.contains.as_deref().map_or(String::new(), |text| {
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    format!(", nur bei „{text}“")
                });
                Some(format!("{name} (`{}`{only})", r.reason))
            })
            .collect();
        words.sort();
        words.dedup();
        words
    }

    /// A command of this Orbi was refused because it does not say why. It asks the user itself as soon as
    /// it does.
    pub(crate) fn reason_missing(&self, bot_id: &str) {
        if let Some(turn) = self.current_turn(bot_id) {
            lock(&self.reasons_missing).insert(bot_id.to_string(), turn);
        }
    }

    /// Whether `botctl approve` comes in the place of such a command. True once per refusal, and not any
    /// more when the command came back with its reason or the turn is over.
    pub(crate) fn asks_instead(&self, bot_id: &str) -> bool {
        let refused = lock(&self.reasons_missing).remove(bot_id);
        refused.is_some() && refused == self.current_turn(bot_id)
    }

    /// When the newest "ask first" rule that matches `risk` was made.
    pub(crate) fn ask_rule_at(&self, bot_id: &str, risk: &Risk) -> Option<i64> {
        self.rule_match(bot_id, risk).ask_at
    }

    /// The user's rules for `risk`: whether an "Erst fragen" rule holds, and whether an
    /// "Immer erlauben" rule does.
    fn rule_match(&self, bot_id: &str, risk: &Risk) -> RuleMatch {
        let Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } = risk
        else {
            return RuleMatch::default();
        };
        // The kind holds the tool name, which the card text no longer shows: rules still match it.
        let card =
            format!("{text}\n{}\n{kind}", detail.as_deref().unwrap_or_default()).to_lowercase();
        // Every reason found anywhere in the command: an "Erst fragen" rule for any of them
        // forces the card. An "allow" rule counts only for the card's own (worst) reason.
        let found = crate::approvals::risk_reasons(risk);
        let rules: Vec<_> = self
            .db
            .approval_rules()
            .into_iter()
            .filter(|r| {
                let named = r.contains.as_deref().is_some_and(|c| !c.trim().is_empty());
                (if r.mode == "ask" {
                    // A rule that names an app or a person holds whatever the step's reason is.
                    named || found.iter().any(|found| found.as_str() == r.reason)
                } else {
                    // An old "allow" rule for money, deletion, sending, publishing or account
                    // settings is ignored, whatever is stored.
                    r.reason == reason.as_str() && reason.can_be_always_allowed()
                }) && r.bot_id.as_deref().is_none_or(|b| b == bot_id)
                    && r.contains
                        .as_deref()
                        .is_none_or(|c| crate::app_rules::names_app(&card, c))
            })
            .collect();
        let asking = rules
            .iter()
            .filter(|r| r.mode == "ask" && !lifted(r, &rules));
        RuleMatch {
            ask_at: asking.clone().map(|r| r.created_at).max(),
            ask: asking.clone().next().is_some(),
            allow: rules.iter().any(|r| r.mode == "allow"),
        }
    }

    /// What gets the card in every approval mode (ADR 33): money, order and grant cards, the
    /// user's "Erst fragen" rules and what they took off a batch card (ADR 34).
    pub(crate) fn must_ask(&self, bot_id: &str, risk: &Risk) -> bool {
        let Risk::Ask { kind, .. } = risk else {
            return false;
        };
        // A command that could not be read may spend money or hit a rule: nothing rules it out.
        // A way out of the Mac sandbox follows the mode (ADR 38, amended 0.5.15): only "Nachfragen"
        // cards every one.
        kind.ends_with(":unklar")
            || crate::approvals::leaves_sandbox(risk)
                && self
                    .db
                    .bot(bot_id)
                    .is_none_or(|bot| bot.approval_mode == ApprovalMode::Ask)
            || crate::approvals::asks_in_every_mode(risk)
            || crate::approvals::has_money_part(risk)
            || survives_user_message(kind)
            || self.rule_match(bot_id, risk).ask
            || self.refused_in_request(bot_id, risk)
            // "Alles erlauben" follows no words, also no "nicht löschen": only the switch.
            || self
                .db
                .bot(bot_id)
                .is_some_and(|bot| bot.approval_mode == ApprovalMode::Auto)
                && self.wants_to_be_asked(bot_id, risk)
    }

    /// Asks the user to approve `risk` (must be `Risk::Ask`) with a card in the Orbi's direct
    /// chat. Only order and grant cards expire (D20); every other card stays open until decided.
    /// Some(allowed) once decided, None if still pending after
    /// `wait`: the decision then arrives as an [event].
    ///
    /// The future is boxed: it is big, and every route that waits for a card holds it, which
    /// would otherwise fill the 2 MB stack of a worker in a debug build.
    #[cfg(test)]
    pub fn approval<'a>(
        self: &'a Arc<Self>,
        bot_id: &'a str,
        risk: &'a Risk,
        wait: Duration,
    ) -> BoxFuture<'a, Option<bool>> {
        self.approval_with(bot_id, risk, wait, json!({}))
    }

    /// Like `approval`, with `extra` fields merged into the card (for example the login
    /// site that "Immer erlauben" adds to a vault entry).
    pub fn approval_with<'a>(
        self: &'a Arc<Self>,
        bot_id: &'a str,
        risk: &'a Risk,
        wait: Duration,
        extra: Value,
    ) -> BoxFuture<'a, Option<bool>> {
        Box::pin(self.ask_approval(bot_id, risk, wait, extra))
    }

    pub(super) async fn ask_approval(
        self: &Arc<Self>,
        bot_id: &str,
        risk: &Risk,
        wait: Duration,
        extra: Value,
    ) -> Option<bool> {
        self.ask_approval_expiring(bot_id, risk, wait, extra, None)
            .await
    }

    /// Like `approval_with`, and a card of the user's own turn expires after `expires_in` too
    /// (D20: order and grant cards run 15 minutes). `None` keeps the old rule: cards from
    /// turns the user started never expire.
    pub fn approval_with_expiry<'a>(
        self: &'a Arc<Self>,
        bot_id: &'a str,
        risk: &'a Risk,
        wait: Duration,
        extra: Value,
        expires_in: Option<Duration>,
    ) -> BoxFuture<'a, Option<bool>> {
        Box::pin(self.ask_approval_expiring(bot_id, risk, wait, extra, expires_in))
    }

    async fn ask_approval_expiring(
        self: &Arc<Self>,
        bot_id: &str,
        risk: &Risk,
        wait: Duration,
        mut extra: Value,
        expires_in: Option<Duration>,
    ) -> Option<bool> {
        let Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } = risk
        else {
            return Some(true);
        };
        let screen = acts_on_screen(kind);
        // What the action sends is for the reviewer only, never part of the card.
        let content = extra
            .as_object_mut()
            .and_then(|extra| extra.remove(REVIEW_CONTENT));
        let content = content.as_ref().and_then(Value::as_str).unwrap_or_default();
        let action = extra
            .as_object_mut()
            .and_then(|extra| extra.remove(ACTION))
            .filter(|action| !action.is_null());
        // The reviewer hears of the folder and the arguments too, and its yes to one call is
        // none to another that only reads the same.
        let whole = action
            .as_ref()
            .filter(|_| content.is_empty())
            .map(Value::to_string);
        let content = whole.as_deref().unwrap_or(content);
        let fingerprint = action.as_ref().filter(|_| !screen).and_then(|action| {
            self.card_fingerprint(bot_id, risk, action)
                .report("fingerprint an approval")
        });
        // A message names its target already; a login shows none.
        let target = action
            .as_ref()
            .filter(|_| !matches!(reason, RiskReason::Message | RiskReason::Credentials))
            .map(|action| {
                let money = crate::approvals::has_money_part(risk);
                let unknown = self.tr("Währung unbekannt", "currency unknown");
                card_target(action, money, unknown, &|text| self.vault.mask(text))
            })
            .filter(|target| !target.is_empty());
        // The one gate of the approval modes (ADR 33): every route that would make a card
        // comes through here. `wait` is the route's whole time, so the review comes out of it.
        let started = std::time::Instant::now();
        if self.mode_allows_showing(bot_id, risk, content).await {
            return Some(true);
        }
        let wait = wait.saturating_sub(started.elapsed());
        let text = self.on_card(text);
        let detail = detail.as_ref().map(|detail| self.on_card(detail));
        if let Some(why) = extra["why"].as_str().map(|why| self.on_card(why)) {
            extra["why"] = json!(why);
        }
        // The same action again in the turn that was just told no: no second card.
        if let Some(turn) = self.current_turn(bot_id).and_then(|id| self.db.message(id))
            && self
                .db
                .denied_since(bot_id, kind, &text, detail.as_deref(), turn.created_at)
        {
            return Some(false);
        }
        // A relayed card (D20) is never the user's request: it must not waive other cards.
        let relayed = extra["relay"] == true;
        if !relayed
            && fingerprint
                .as_deref()
                .is_some_and(|fingerprint| self.take_late_yes(bot_id, fingerprint))
        {
            return Some(true);
        }
        let origin = if user_origin(self.run_origin(bot_id).as_deref()) && !relayed {
            "user"
        } else {
            "background"
        };
        // An order or grant card always expires (D20), whichever route asked it.
        let expires_in = expires_in.or_else(|| {
            survives_user_message(kind).then(|| Duration::from_secs(ORDER_CARD_MINUTES * 60))
        });
        // Only order and grant cards run out (D20, money). Every other card stays open until the
        // user decides, from a background run too (maintainer 2026-12-10): a late decision still
        // reaches the Orbi as an event, like a card of the user's own turn always did.
        let expires_at = expires_in.map(|limit| crate::db::now() + limit.as_millis() as i64);
        let mut card = json!({
            "kind": "approval", "reason": reason.as_str(), "label": reason.label_de(),
            "alwaysAllow": rule_can_waive(risk)
                // An app's rule outlives the button, so it is not offered.
                && !self.named_ask_rule(
                    bot_id,
                    &format!("{text}\n{}\n{kind}", detail.as_deref().unwrap_or_default()),
                ), "text": text, "detail": detail, "status": "pending", "origin": origin, "expiresAt": expires_at,
        });
        // What the action hits, in the card's own lines: two cards that read the same are told
        // apart by it.
        if let Some(target) = target {
            card["target"] = json!(target);
        }
        // A replaced file keeps the reason `loeschen` (rules, no "Immer erlauben"), but the card
        // says "overwrite": the old content is lost, nothing is moved to the Trash.
        if kind.starts_with("mac_overwrite:") {
            card["overwrite"] = json!(true);
        }
        if let (Some(card), Some(extra)) = (card.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                if key == "label" {
                    card.insert(key.clone(), value.clone());
                } else {
                    card.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
        }
        self.note_task(bot_id, &mut card);
        // The waiter is there before anybody can see the approval: `decide` takes this lock after
        // it recorded a decision, so a quick answer always finds it. Otherwise the Orbi would wait
        // out the whole time for a decision already made. The same goes for a card that is still
        // open: read as pending under this lock, its decision has not looked for a waiter yet.
        let (tx, mut rx) = oneshot::channel();
        let chat = self.chat_of_run(bot_id);
        let (saved, open) = {
            let mut waiters = lock(&self.approval_waiters);
            let open = self
                .db
                .pending_approvals(Some(bot_id))
                .into_iter()
                .find(|a| {
                    !waiters.contains_key(&a.id)
                        && self.asks_the_same(a, kind, fingerprint.as_deref())
                });
            let again = open.is_some();
            let saved = match open {
                Some(a) => Ok(a),
                None => self.db.add_approval(
                    bot_id,
                    reason.as_str(),
                    kind,
                    &text,
                    detail.as_deref(),
                    origin,
                    expires_at,
                ),
            };
            if let Ok(a) = &saved {
                if let Some(fingerprint) = fingerprint.as_deref().filter(|_| !again) {
                    self.db
                        .set_approval_fingerprint(a.id, fingerprint)
                        .report("save what a card asks about");
                }
                if !again {
                    self.db
                        .set_approval_chat(a.id, chat.as_deref())
                        .report("save the chat of an approval");
                }
                waiters.insert(a.id, tx);
            }
            (saved, again)
        };
        // An approval that cannot be saved is never granted: the answer is "no".
        let Some(a) = saved.report("save an approval") else {
            return Some(false);
        };
        let waiting = WaiterGuard {
            map: &self.approval_waiters,
            id: a.id,
        };
        if !open {
            card["approvalId"] = json!(a.id);
            let Some(m) = self.add_card(bot_id, card).report("show an approval card") else {
                self.db
                    .decide_approval(a.id, "denied")
                    .report("close an approval");
                return Some(false);
            };
            self.db
                .set_approval_message(a.id, m.id)
                .report("link an approval to its card");
            // Decided before the card was linked: `close_approval` could not update it.
            let now = self.db.approval(a.id);
            if let Some(status) = now.as_ref().map(|a| &a.status).filter(|s| *s != "pending")
                && let Some(mut m) = self.db.message(m.id)
                && let Some(card) = m.card.as_mut()
            {
                card["status"] = json!(status);
                self.db
                    .set_card(m.id, card)
                    .report("update an approval card");
                self.push_message(&m);
            }
            self.send(json!({ "type": "approval", "approval": now }));
        }
        self.refresh_handoffs_to(bot_id);
        // A card the user has to answer: the missions of this Orbi wait for the user.
        self.reconcile_mission_hold(bot_id);
        let before = self.show_waiting(bot_id);
        let parked = self.park_slot(bot_id);
        let decision = match tokio::time::timeout(wait, &mut rx).await {
            Ok(decision) => decision.ok(),
            // Decided in the very moment the wait ended: take it, nobody else will.
            Err(_) => {
                rx.close();
                rx.try_recv().ok()
            }
        };
        if let Some(parked) = parked {
            parked.finish().await;
        }
        self.done_waiting(bot_id, &before);
        // Decided, expired or out of time: the waiter must be gone before the missions look.
        drop(waiting);
        // Nobody clicks for a later yes, so the card does not stay open. The Orbi hears it as the
        // answer to its call, not as an event.
        if screen && decision.is_none() {
            self.close_approval(a.id, "expired")
                .report("close a card for the screen");
        }
        self.reconcile_mission_hold(bot_id);
        decision
    }

    /// A text as a card may show it: no value of the vault, no other login details, and no
    /// character that hides or turns what is read.
    pub(crate) fn on_card(&self, text: &str) -> String {
        shown(text, &|text| self.vault.mask(text))
    }

    /// What `risk` with `action` asks about. Two cards that look alike (a plugin card names no
    /// arguments, a Mac card no folder) differ here.
    pub(crate) fn card_fingerprint(
        &self,
        bot_id: &str,
        risk: &Risk,
        action: &Value,
    ) -> crate::db::DbResult<String> {
        let Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } = risk
        else {
            return self.db.action_digest(action);
        };
        self.db.action_digest(&json!([
            bot_id,
            reason.as_str(),
            kind,
            text,
            detail,
            action
        ]))
    }

    /// Whether an open card nobody waits for any more (the server started again, or the wait ran
    /// out) asks for exactly this action: it then waits for that one instead of a second card,
    /// and one click decides it. Cards that run out or have a way of their own (orders, grants,
    /// delegations, batches, changes in the app) are never taken up again, nor is a card
    /// without a fingerprint, nor one for a step on the screen: what a click or a key hits depends
    /// on what the screen shows by now.
    fn asks_the_same(&self, open: &Approval, kind: &str, fingerprint: Option<&str>) -> bool {
        if open.kind != kind || !can_be_taken_up(open) {
            return false;
        }
        fingerprint.is_some()
            // A card whose message is gone could not be answered.
            && open.message_id.and_then(|id| self.db.message(id)).is_some()
            && self.db.approval_fingerprint(open.id).as_deref() == fingerprint
    }

    /// At the start: a server that stopped while it made a card left the approval without one. A
    /// card that is already in the chat gets linked; without one nobody could see or answer the
    /// approval, so it is closed and the next ask makes a whole card.
    pub(crate) fn repair_half_made_cards(self: &Arc<Self>) {
        for a in self.db.pending_approvals(None) {
            if a.message_id.is_some() {
                continue;
            }
            match self.db.approval_card_message(&a.bot_id, a.id) {
                Some(message) => {
                    self.db
                        .set_approval_message(a.id, message)
                        .report("link an approval to its card");
                }
                None => {
                    self.decide(a.id, "closed")
                        .report("close an approval without a card");
                }
            }
        }
    }

    /// A new message from the user closes the Orbi's open approval cards (counts as deny).
    /// Order and grant cards (D20) stay: the user may write something else while they decide,
    /// and they expire on their own after 15 minutes.
    pub fn close_open_cards(self: &Arc<Self>, bot_id: &str) {
        self.close_open_cards_since(bot_id, 0);
    }

    /// `close_open_cards` for those made since `since` (ms).
    pub(crate) fn close_open_cards_since(self: &Arc<Self>, bot_id: &str, since: i64) {
        for a in self.db.pending_approvals(Some(bot_id)) {
            if a.created_at < since || survives_user_message(&a.kind) {
                continue;
            }
            self.decide(a.id, "closed").report("close an approval card");
        }
        self.end_batches(bot_id);
    }

    /// "Chat leeren": the open cards stay with their bubble (maintainer, 2026-12-25), but what a
    /// batch card allowed or refused before counts no more.
    pub fn end_batches_of_cleared(self: &Arc<Self>, bot_id: &str) {
        let ended = self.db.end_decided_batch_items(bot_id);
        if let Some(ids) = ended.report("end batch items") {
            self.refresh_batches(&ids);
        }
        self.db
            .forget_batch_denials(bot_id)
            .report("forget batch denials");
    }

    /// Whether the Orbi's newest card was closed because the user wrote something new. That
    /// message now steers the running turn: the old action is dropped without a word, it was not
    /// turned down (live test round 2: "umstellen wurde abgelehnt" twice during a login).
    pub fn card_closed_by_message(&self, bot_id: &str) -> bool {
        self.db.newest_approval_status(bot_id).as_deref() == Some("closed")
    }

    /// The line for a turn whose message closed open cards: without it the Orbi only sees a
    /// "ja" and puts the same card up again without a word.
    pub(crate) fn closed_card_line(&self, bot_id: &str, sent_at: i64) -> Option<String> {
        // Without the card's text: a closed card's action is over and must not come back.
        self.db
            .approval_closed_between(bot_id, sent_at - 5_000, sent_at)
            .then(|| {
                format!(
                    "Durch diese Nachricht ging deine offene Freigabekarte zu. Getippter Text erlaubt nie etwas. Stimmt {} damit genau dieser Aktion zu, stell sie noch einmal und sag in einem Satz, dass nur der Knopf „Erlauben“ auf der Karte zählt. Sonst lass die alte Aktion.",
                    self.user().nom()
                )
            })
    }

    /// The live line says the run waits for the user's tap, not that it works. Returns what it
    /// said before, for `done_waiting`.
    pub(super) fn show_waiting(&self, bot_id: &str) -> String {
        let before = self
            .state()
            .get(bot_id)
            .and_then(|s| s.run.as_ref().map(|run| run.status.clone()))
            .unwrap_or_default();
        if !before.is_empty() {
            self.set_status(bot_id, crate::status::WAITING_USER);
        }
        before
    }

    pub(super) fn done_waiting(&self, bot_id: &str, before: &str) {
        let still = self.state().get(bot_id).is_some_and(|s| {
            s.run
                .as_ref()
                .is_some_and(|run| run.status == crate::status::WAITING_USER)
        });
        if still {
            self.set_status(bot_id, before);
        }
    }

    /// Records a decision ("allowed", "denied", "expired") on a pending approval, updates its
    /// card, and tells the waiting Orbi, or wakes it with an [event] if it stopped waiting.
    pub fn decide(self: &Arc<Self>, id: i64, status: &str) -> DbResult<Option<Approval>> {
        // A card past its time is expired, even when the sweep (every 15 seconds) has not seen it
        // yet: a late "Erlauben" must never allow an order or a grant (D20).
        let late = status == "allowed"
            && self
                .db
                .approval(id)
                .and_then(|a| a.expires_at)
                .is_some_and(|at| at <= crate::db::now());
        // A yes to a click whose call is gone (the server started again) does nothing any more.
        let late = late
            || status == "allowed"
                && self
                    .db
                    .approval(id)
                    .is_some_and(|a| acts_on_screen(&a.kind))
                && lock(&self.approval_waiters)
                    .get(&id)
                    .is_none_or(oneshot::Sender::is_closed);
        let status = if late { "expired" } else { status };
        // A batch card is allowed or denied only by the click on its items (ADR 34).
        if matches!(status, "allowed" | "denied")
            && self.db.approval(id).is_some_and(|a| a.kind == "batch")
        {
            return Ok(None);
        }
        let Some(a) = self.close_approval(id, status)? else {
            return Ok(None);
        };
        let waiter = lock(&self.approval_waiters).remove(&id);
        // A waiter whose request was cut off cannot take the decision: wake the Orbi instead.
        let delivered = waiter.is_some_and(|tx| tx.send(status == "allowed").is_ok());
        // A login "Erlauben" nobody waited for (the request ran out): the retry passes once.
        if !delivered && status == "allowed" && a.kind == "login" {
            let card = a
                .message_id
                .and_then(|id| self.db.message(id))
                .and_then(|m| m.card);
            if let Some((entry, site)) = card
                .as_ref()
                .and_then(|c| Some((c["secretId"].as_str()?, c["site"].as_str()?)))
            {
                self.note_late_allowance(&a.bot_id, entry, site);
            }
        }
        // A relay card (D20) never wakes the Orbi: a new turn would not be relayed any more.
        if a.kind.starts_with("relay:") {
            self.relay_decided(&a, status);
        // An order card (D2, D20) is handled by the shop code: it never needs the waiter, and
        // "Erlauben" starts the payment instead of waking the Orbi.
        } else if a.kind.starts_with("order:") {
            crate::shop::pay_a::decided(self, &a, status);
        // A grant card (ADR 30): "Erlauben" is the only thing that makes a routine's grant count.
        } else if a.kind.starts_with("grant:") {
            crate::shop::grant::decided(self, &a, status);
        // Closed by a new message from the user: that message wakes the Orbi anyway.
        } else if !delivered
            && status != "closed"
            && a.kind != "batch"
            && self.db.bot(&a.bot_id).is_some()
        {
            let word = match status {
                "allowed" => "erlaubt",
                "denied" => "abgelehnt",
                _ => "abgelaufen und damit abgelehnt",
            };
            let card = a
                .message_id
                .and_then(|id| self.db.message(id))
                .and_then(|m| m.card);
            let text = format!(
                "Freigabe {} ({}) wurde {word}.{}",
                a.id,
                a.text,
                self.late_answer_note(card.as_ref())
            );
            let m = self
                .db
                .add_message(&a.bot_id, "event", &text, None, false, Some("queued"));
            if let Some(m) = m.report("queue an approval answer") {
                if let Some(job) = card.as_ref().and_then(|c| c["delegation"].as_i64()) {
                    self.db
                        .link_to_delegation(m.id, job)
                        .report("link a late answer to its job");
                }
                self.db
                    .outside_of_approval(m.id, a.id)
                    .report("keep where an approval came from");
                // The Orbi may ask the same again before it hears of this.
                if status == "allowed"
                    && can_be_taken_up(&a)
                    && let Some(fingerprint) = self.db.approval_fingerprint(a.id)
                {
                    lock(&self.late_yes).insert(
                        (a.bot_id.clone(), fingerprint),
                        (m.id, std::time::Instant::now()),
                    );
                }
                self.push_message(&m);
                self.enqueue(m);
            }
        }
        // Every status, `closed` and `expired` too: the waiter is gone, so the missions go on.
        self.reconcile_mission_hold(&a.bot_id);
        Ok(Some(a))
    }

    fn close_approval(&self, id: i64, status: &str) -> DbResult<Option<Approval>> {
        if !self.db.decide_approval(id, status)? {
            return Ok(None);
        }
        let Some(a) = self.db.approval(id) else {
            return Ok(None);
        };
        if let Some(mut m) = a.message_id.and_then(|mid| self.db.message(mid)) {
            if let Some(card) = m.card.as_mut() {
                card["status"] = json!(status);
                self.db
                    .set_card(m.id, card)
                    .report("update an approval card");
            }
            self.push_message(&m);
        }
        if a.kind == "batch" {
            self.end_dead_batches();
            self.refresh_batches(&[a.id]);
        }
        self.send(json!({ "type": "approval", "approval": a }));
        self.refresh_handoffs_to(&a.bot_id);
        self.refresh_handoff_of(&a.kind);
        Ok(Some(a))
    }

    /// Unanswered background approvals count as denied once they expire.
    pub fn expire_approvals(self: &Arc<Self>) {
        for a in self.db.expired_approvals(crate::db::now()) {
            self.decide(a.id, "expired").report("expire an approval");
        }
        self.end_dead_batches();
    }
}

/// Cards that run out or have a way of their own (orders, grants, delegations, batches, changes
/// in the app, steps on the screen) are never taken up again.
fn can_be_taken_up(a: &Approval) -> bool {
    !(a.expires_at.is_some()
        || survives_user_message(&a.kind)
        || a.kind.starts_with("relay:")
        || acts_on_screen(&a.kind)
        || matches!(a.kind.as_str(), "app" | "batch"))
}

#[cfg(test)]
mod tests {
    use super::super::test_app;
    use super::super::tests::idle_run;
    use super::*;

    /// The server stopped between saving an approval and showing its card: nobody could see or
    /// answer it, and the same question asked again got a second one beside it.
    #[tokio::test]
    async fn a_card_half_made_when_the_server_stopped_is_repaired_at_the_start() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.hold_drain(&bot.id);
        let save = || {
            app.db
                .add_approval(&bot.id, "loeschen", "approve", "x", None, "user", None)
                .unwrap()
                .id
        };
        let (unshown, unlinked) = (save(), save());
        let card = json!({"kind": "approval", "approvalId": unlinked, "status": "pending"});
        let shown = app
            .db
            .add_message(&bot.id, "bot", "", Some(&card), false, None)
            .unwrap();
        app.recover();
        assert_eq!(app.db.approval(unshown).unwrap().status, "closed");
        let kept = app.db.approval(unlinked).unwrap();
        assert_eq!(
            (kept.status.as_str(), kept.message_id),
            ("pending", Some(shown.id))
        );
    }

    #[test]
    fn a_risky_mac_gui_action_is_never_waived() {
        // Review rust F2 + follow-up 5: a user turn is running and their message holds loose
        // words ("Entfernung", "Antwort", "zahl"). Before the fix `said_reason` waived it.
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let said = "Wie groß ist die Entfernung nach Berlin? Was ist die Antwort? Anzahl?";
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        let mut run = idle_run();
        run.request = said.into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let ui =
            |key: &str| crate::approvals::classify_mac_ui("press_key", &json!({"key": key}), "");
        for risk in [
            ui("cmd+option+delete"),
            crate::approvals::classify_mac_ui("click", &json!({"title": "Senden"}), ""),
            crate::approvals::classify_mac_ui("click", &json!({"title": "Jetzt kaufen"}), ""),
        ] {
            assert!(matches!(risk, Risk::Ask { .. }));
            assert!(app.allowed_without_card(&bot.id, &risk, said).is_none());
        }
        // A shell command with target parts still follows the old rule.
        let rm = crate::approvals::classify_mac_run("rm -rf ~/Berlin");
        assert!(
            app.allowed_without_card(&bot.id, &rm, "Wie groß ist die Entfernung?")
                .is_none()
        );
    }

    fn money_risk() -> Risk {
        Risk::Ask {
            reason: crate::approvals::RiskReason::Money,
            kind: "approve".into(),
            text: "Domain kaufen".into(),
            detail: None,
        }
    }

    #[tokio::test]
    async fn an_approval_that_cannot_be_saved_is_never_granted() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db.break_inserts("approvals");
        let answer = app
            .approval(&bot.id, &money_risk(), Duration::from_millis(50))
            .await;
        assert_eq!(answer, Some(false));
        assert!(app.db.pending_approvals(None).is_empty());
    }

    #[test]
    fn an_old_allow_rule_for_a_risky_reason_is_ignored_at_runtime() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        // A rule written before the migration (or by an old client) is still in the table.
        app.db
            .add_approval_rule("geld", "allow", None, None)
            .unwrap();
        assert!(
            app.allowed_without_card(&bot.id, &money_risk(), "")
                .is_none(),
            "an allow rule never waives a money card"
        );
        // An ask rule still counts, and an allow rule still works for a reason that permits it.
        let permanent = Risk::Ask {
            reason: crate::approvals::RiskReason::Permanent,
            kind: "approve".into(),
            text: "Dauerhafte Änderung".into(),
            detail: None,
        };
        // Permanent, secret, calendar and system reasons ask nobody by default (2026-12-16) ...
        assert!(app.allowed_without_card(&bot.id, &permanent, "").is_some());
        // ... but an "Erst fragen" rule forces the card, and wins over any allow rule.
        app.db
            .add_approval_rule("dauerhaft", "allow", None, None)
            .unwrap();
        app.db
            .add_approval_rule("dauerhaft", "ask", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &permanent, "").is_none());
    }

    #[test]
    fn an_orbi_hears_of_the_ask_first_rules_that_hold_for_it() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app.db.create_bot("Mia", None, "claude", None, None, false);
        let rule = |reason, mode, bot: Option<&str>, contains| {
            app.db
                .add_approval_rule(reason, mode, bot, contains)
                .unwrap();
        };
        assert!(app.ask_first(&bot.id).is_empty());
        rule("veroeffentlichen", "ask", None, None);
        rule("dauerhaft", "ask", None, None);
        rule("dauerhaft", "allow", None, None);
        rule("nachricht", "ask", Some(&bot.id), Some("Chef"));
        assert_eq!(
            app.ask_first(&bot.id),
            [
                "Jeder Schritt (`nachricht`, nur bei „Chef“)",
                "Veröffentlichen (`veroeffentlichen`)"
            ]
        );
        assert_eq!(
            app.ask_first(&other.id),
            ["Veröffentlichen (`veroeffentlichen`)"]
        );
        let user = crate::prompt::User::new("Anna");
        let line =
            |rules: &[String]| crate::prompt::approval_mode_line(&user, ApprovalMode::Auto, rules);
        assert!(line(&app.ask_first(&other.id)).contains(
            "Anna will vorher immer gefragt werden bei: Veröffentlichen (`veroeffentlichen`)."
        ));
        assert!(!line(&[]).contains("immer gefragt"));
    }

    #[test]
    fn the_four_dropped_reasons_need_no_card_but_the_foreign_login_and_mac_ui_do() {
        use crate::approvals::RiskReason::*;
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let risk = |reason, kind: &str| Risk::Ask {
            reason,
            kind: kind.into(),
            text: "x".into(),
            detail: None,
        };
        for reason in [Credentials, System, Permanent, Calendar] {
            assert!(
                app.allowed_without_card(&bot.id, &risk(reason, "tool"), "")
                    .is_some(),
                "{reason:?}"
            );
            // The foreign-site login (phishing guard) and the Mac screen keep asking.
            if reason == Credentials {
                assert!(
                    app.allowed_without_card(&bot.id, &risk(reason, "login"), "")
                        .is_none()
                );
            }
            assert!(
                app.allowed_without_card(&bot.id, &risk(reason, "mac_ui:x"), "")
                    .is_none()
            );
            assert!(
                app.allowed_without_card(&bot.id, &risk(reason, "1password:a"), "")
                    .is_none()
            );
        }
        // Money, deletion and publishing still ask.
        for reason in [Money, Delete, Publish] {
            assert!(
                app.allowed_without_card(&bot.id, &risk(reason, "tool"), "")
                    .is_none(),
                "{reason:?}"
            );
        }
    }

    #[test]
    fn an_ask_rule_matches_any_reason_found_in_the_command() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        // The card's own reason is system; the secret is a part of it.
        let risk = crate::approvals::classify_bash("printenv | head -3; sudo true");
        assert!(app.allowed_without_card(&bot.id, &risk, "").is_some());
        app.db
            .add_approval_rule("geheimnis", "ask", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &risk, "").is_none());
        // A rule for a reason that is nowhere in the command changes nothing.
        let plain = crate::approvals::classify_bash("sudo true");
        assert!(app.allowed_without_card(&bot.id, &plain, "").is_some());
    }

    #[test]
    fn reading_a_credential_file_and_a_private_deploy_ask_only_after_a_rule() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let read = crate::approvals::classify_tool(
            "Read",
            &json!({"file_path": "/home/a/.ssh/id_ed25519"}),
        );
        let draft = crate::approvals::classify_bash("gh release create v1 --draft");
        for risk in [&read, &draft] {
            assert!(matches!(risk, Risk::Ask { .. }));
            assert!(app.allowed_without_card(&bot.id, risk, "").is_some());
        }
        for reason in ["geheimnis", "veroeffentlichen"] {
            app.db.add_approval_rule(reason, "ask", None, None).unwrap();
        }
        for risk in [&read, &draft] {
            assert!(app.allowed_without_card(&bot.id, risk, "").is_none());
        }
    }

    #[test]
    fn an_earlier_allowed_card_covers_only_its_own_reason_and_never_an_overwrite() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ms = || std::thread::sleep(Duration::from_millis(3));
        ms();
        app.db
            .add_message(&bot.id, "user", "räum auf", None, false, Some("done"))
            .unwrap();
        ms();
        let mut run = idle_run();
        run.origin = "user".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let rm = crate::approvals::classify_mac_run("npm publish");
        let both = crate::approvals::classify_mac_run("npm publish; rm -rf ~/y");
        let Risk::Ask { kind, text, .. } = &rm else {
            unreachable!()
        };
        let card = app
            .db
            .add_approval(&bot.id, "veroeffentlichen", kind, text, None, "user", None)
            .unwrap();
        app.db.decide_approval(card.id, "allowed").unwrap();
        // The publication is covered by the card, the deletion in the same command is not.
        assert!(app.allowed_without_card(&bot.id, &rm, "").is_some());
        assert!(app.allowed_without_card(&bot.id, &both, "").is_none());
        // A replaced file is its own question, also next to a deletion that was allowed.
        let overwrite = crate::approvals::merge([
            rm.clone(),
            crate::approvals::mac_overwrite_card("cp a ~/b", true),
        ]);
        assert!(app.allowed_without_card(&bot.id, &overwrite, "").is_none());
        // A yes to a deletion covers no deletion, not even one that reads the same: a card
        // names no folder.
        let delete = crate::approvals::classify_mac_run("rm -rf build");
        let Risk::Ask { kind, text, .. } = &delete else {
            unreachable!()
        };
        let card = app
            .db
            .add_approval(&bot.id, "loeschen", kind, text, None, "user", None)
            .unwrap();
        app.db.decide_approval(card.id, "allowed").unwrap();
        assert!(app.allowed_without_card(&bot.id, &delete, "").is_none());
    }

    #[test]
    fn an_ask_rule_with_a_text_matches_any_part_of_a_long_command() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let long = format!(
            "rm -rf ~/a{}; tccutil reset All; rm -rf ~/b{}",
            "x".repeat(60),
            "y".repeat(60)
        );
        let risk = crate::approvals::classify_mac_run(&long);
        assert!(app.allowed_without_card(&bot.id, &risk, "").is_none());
        // A deletion asks anyway; the point is a rule for the part that does not.
        let quiet = crate::approvals::classify_mac_run(&format!(
            "echo {}; tccutil reset All; echo {}",
            "x".repeat(60),
            "y".repeat(60)
        ));
        assert!(app.allowed_without_card(&bot.id, &quiet, "").is_some());
        app.db
            .add_approval_rule("system", "ask", None, Some("tccutil"))
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &quiet, "").is_none());
    }

    #[test]
    fn the_latest_choice_wins_between_an_ask_rule_and_always_allow() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app
            .db
            .create_bot("Zweiter", None, "claude", None, None, true);
        let read = crate::approvals::classify_tool(
            "Read",
            &json!({"file_path": "/home/a/.ssh/id_ed25519"}),
        );
        app.db
            .add_approval_rule("geheimnis", "ask", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &read, "").is_none());
        // "Immer erlauben" on that card (for this Orbi) is newer: it wins, for this Orbi only.
        app.db
            .add_approval_rule("geheimnis", "allow", Some(&bot.id), None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &read, "").is_some());
        assert!(app.allowed_without_card(&other.id, &read, "").is_none());
        // An "Erst fragen" made after it wins again; another reason is never lifted.
        app.db
            .add_approval_rule("geheimnis", "ask", Some(&bot.id), None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &read, "").is_none());
        let both = crate::approvals::classify_bash("printenv | head -3; sudo true");
        app.db
            .add_approval_rule("system", "allow", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &both, "").is_none());
    }

    #[test]
    fn an_unreadable_command_is_covered_by_no_earlier_card() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ms = || std::thread::sleep(Duration::from_millis(3));
        ms();
        app.db
            .add_message(&bot.id, "user", "räum auf", None, false, Some("done"))
            .unwrap();
        ms();
        let mut run = idle_run();
        run.origin = "user".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let rm = crate::approvals::classify_mac_run("npm publish");
        let Risk::Ask { kind, text, .. } = &rm else {
            unreachable!()
        };
        let card = app
            .db
            .add_approval(&bot.id, "veroeffentlichen", kind, text, None, "user", None)
            .unwrap();
        app.db.decide_approval(card.id, "allowed").unwrap();
        assert!(app.allowed_without_card(&bot.id, &rm, "").is_some());
        // The same task: a command nobody could read still asks, whatever was allowed before.
        let long = format!("echo {}", "a".repeat(40_000));
        for risk in [
            crate::approvals::unclear_card("x"),
            crate::approvals::classify_bash(&long),
            crate::approvals::classify_mac_run(&long),
        ] {
            assert!(app.allowed_without_card(&bot.id, &risk, "").is_none());
            assert!(
                app.allowed_without_card(&bot.id, &risk, "lösche bitte alles jetzt")
                    .is_none()
            );
        }
    }

    /// "Bei diesen Apps immer fragen" holds in a routine's turn too, also with "Alles erlauben".
    #[tokio::test]
    async fn an_app_rule_holds_in_a_background_turn() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .set_new_approval_mode(&bot.id, ApprovalMode::All)
            .unwrap();
        app.db
            .add_approval_rule("dauerhaft", "ask", None, Some("Gmail"))
            .unwrap();
        let mut run = idle_run();
        run.origin = "routine".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let send = app.plugin_risk(&bot.id, "GMAIL_SEND_EMAIL", &json!({"to": "a@example.com"}));
        assert!(app.allowed_without_card(&bot.id, &send, "").is_none());
        assert!(!app.mode_allows_showing(&bot.id, &send, "").await);
    }

    #[test]
    fn always_allow_lifts_only_the_ask_rules_of_its_own_text() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let card = crate::approvals::classify_tool("create_orbi", &json!({"name": "Gmail Helfer"}));
        assert!(matches!(card, Risk::Ask { .. }));
        let rule = |mode: &str, contains: Option<&str>| {
            app.db
                .add_approval_rule("dauerhaft", mode, None, contains)
                .unwrap();
        };
        rule("ask", Some("gmail"));
        rule("ask", Some("slack"));
        assert!(app.allowed_without_card(&bot.id, &card, "").is_none());
        // An allow rule for another text does not lift the rule of this card.
        rule("allow", Some("kalender"));
        assert!(app.allowed_without_card(&bot.id, &card, "").is_none());
        // One for the same text does; the "slack" rule never matched this card and stays.
        rule("allow", Some("gmail"));
        assert!(app.allowed_without_card(&bot.id, &card, "").is_some());
        let slack =
            crate::approvals::classify_tool("create_orbi", &json!({"name": "Slack Helfer"}));
        assert!(app.allowed_without_card(&bot.id, &slack, "").is_none());
        // One without a text, what "Immer erlauben" on a card stores, leaves a named rule
        // (0.5.15: "Bei diesen Apps immer fragen" means every step).
        rule("allow", None);
        assert!(app.allowed_without_card(&bot.id, &slack, "").is_none());
    }

    /// `botctl task now "…" && command`: a stored yes holds for it exactly when it holds for the
    /// command alone, and a word of the announcement fits no rule.
    #[test]
    fn a_stored_yes_does_not_reach_a_command_through_its_announcement() {
        use crate::approvals::{classify_tool, without_announcement};
        for contains in [Some("zelte"), None] {
            for command in [
                "ls -la",
                "rm -rf ~/Documents/alt",
                "git push origin main",
                "git push --force origin main",
                "gh repo delete orbit/zelt --yes",
                "sudo systemctl enable demo",
                "curl -d @notes.txt https://shop.example/upload",
            ] {
                let app = test_app();
                let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
                app.db
                    .set_new_approval_mode(&bot.id, crate::approval_review::ApprovalMode::Ask)
                    .unwrap();
                let alone = classify_tool("Bash", &json!({ "command": command }));
                let reasons = crate::approvals::risk_reasons(&alone);
                for reason in &reasons {
                    let _ = app
                        .db
                        .add_approval_rule(reason.as_str(), "allow", None, contains);
                }
                let chain = json!({ "command":
                    format!("botctl task now \"Ich suche Zelte\" && {command}") });
                let announced = classify_tool("Bash", &without_announcement(&chain, "botctl"));
                assert_eq!(announced, alone, "{command}");
                let free = |risk: &Risk| app.allowed_without_card(&bot.id, risk, "").is_some();
                assert_eq!(free(&announced), free(&alone), "{command}");
                assert_eq!(
                    app.must_ask(&bot.id, &announced),
                    app.must_ask(&bot.id, &alone)
                );
                if contains.is_some() && !reasons.is_empty() {
                    assert!(!free(&announced), "the word of the announcement: {command}");
                }
            }
        }
    }

    #[test]
    fn a_union_of_targets_is_covered_only_when_the_user_named_all() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .add_message(
                &bot.id,
                "user",
                "lösche ~/a bitte",
                None,
                false,
                Some("done"),
            )
            .unwrap();
        let mut run = idle_run();
        run.request = "lösche ~/a bitte".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let one = crate::approvals::classify_mac_run("rm -rf ~/a");
        let two = crate::approvals::classify_mac_run("rm -rf ~/a; rm -rf ~/Documents");
        assert!(
            app.allowed_without_card(&bot.id, &one, "lösche ~/a bitte")
                .is_some()
        );
        assert!(
            app.allowed_without_card(&bot.id, &two, "lösche ~/a bitte")
                .is_none()
        );
    }

    #[test]
    fn a_system_command_on_the_mac_asks_only_after_an_ask_rule() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let tccutil = crate::approvals::classify_mac_run("tccutil reset All");
        assert!(matches!(
            tccutil,
            Risk::Ask {
                reason: crate::approvals::RiskReason::System,
                ..
            }
        ));
        assert!(app.allowed_without_card(&bot.id, &tccutil, "").is_some());
        app.db
            .add_approval_rule("system", "ask", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &tccutil, "").is_none());
    }

    #[test]
    fn an_allowed_delete_never_covers_a_money_part() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        std::thread::sleep(Duration::from_millis(3));
        app.db
            .add_message(&bot.id, "user", "räum auf", None, false, Some("done"))
            .unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let mut run = idle_run();
        run.origin = "user".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let delete = crate::approvals::classify_mac_run("npm publish");
        let a = app
            .db
            .add_approval(
                &bot.id,
                "veroeffentlichen",
                "mac_run:veroeffentlichen",
                "x",
                None,
                "user",
                None,
            )
            .unwrap();
        app.db.decide_approval(a.id, "allowed").unwrap();
        assert!(app.allowed_without_card(&bot.id, &delete, "").is_some());
        for command in [
            r#"npm publish && agent-browser click "Jetzt kaufen""#,
            "npm publish && stripe --live charges create",
            r#"npm publish && echo '[["click","text=Jetzt kaufen"]]' | agent-browser batch --json"#,
            r#"npm publish && agent-browser focus "text=Jetzt kaufen" && agent-browser press Enter"#,
        ] {
            let risk = crate::approvals::classify_bash(command);
            assert!(crate::approvals::has_money_part(&risk), "{command}");
            assert!(
                app.allowed_without_card(&bot.id, &risk, command).is_none(),
                "{command}"
            );
        }
    }

    #[test]
    fn a_turn_resumed_after_a_restart_inherits_no_permission_of_its_request() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let said = "Lösch den Ordner ~/alt";
        let order = app
            .db
            .add_message(&bot.id, "user", said, None, false, Some("running"))
            .unwrap();
        std::thread::sleep(Duration::from_millis(3));
        let mut run = idle_run();
        run.origin = "user".into();
        run.turn = order.id;
        run.request = said.into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let rm = |path: &str| crate::approvals::classify_mac_run(&format!("rm -rf {path}"));
        let post = |path: &str| crate::approvals::classify_mac_run(&format!("npm publish {path}"));
        let Risk::Ask {
            reason, kind, text, ..
        } = post("./a")
        else {
            unreachable!()
        };
        let card = app
            .db
            .add_approval(&bot.id, reason.as_str(), &kind, &text, None, "user", None)
            .unwrap();
        app.db.decide_approval(card.id, "allowed").unwrap();
        // The first run: the card covers the rest of the request, the user's words their target.
        assert!(
            app.allowed_without_card(&bot.id, &post("./b"), "")
                .is_some()
        );
        assert!(
            app.allowed_without_card(&bot.id, &rm("~/alt"), said)
                .is_some()
        );
        // The same turn again after a restart may already have done it: everything asks again.
        assert!(app.db.claim_resume(order.id).unwrap());
        assert!(!app.db.claim_resume(order.id).unwrap(), "only once");
        assert!(
            app.allowed_without_card(&bot.id, &post("./b"), "")
                .is_none()
        );
        assert!(
            app.allowed_without_card(&bot.id, &rm("~/alt"), said)
                .is_none()
        );
    }

    #[test]
    fn private_mac_data_runs_without_a_card_only_when_the_user_asked_for_it() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ask = |text: &str, origin: &str| {
            app.db
                .add_message(&bot.id, "user", text, None, false, Some("done"))
                .unwrap();
            let mut run = idle_run();
            run.origin = origin.into();
            app.state().entry(bot.id.clone()).or_default().run = Some(run);
        };
        let mac = crate::approvals::classify_mac_run;
        let calendar = mac(r#"osascript -e 'tell application "Calendar" to get events'"#);
        let contacts = mac(r#"osascript -e 'tell application "Contacts" to get my card'"#);
        ask("was steht morgen an", "user");
        assert!(app.allowed_without_card(&bot.id, &calendar, "").is_some());
        assert!(app.allowed_without_card(&bot.id, &contacts, "").is_none());
        // What else the command does still asks.
        let both = mac(r#"rm -rf ~/x; osascript -e 'tell application "Calendar" to get events'"#);
        assert!(app.allowed_without_card(&bot.id, &both, "").is_none());
        // A routine or another background turn is not the user asking.
        ask("was steht morgen an", "routine");
        assert!(app.allowed_without_card(&bot.id, &calendar, "").is_none());
        ask("italienisch in meiner nähe", "user");
        assert!(app.allowed_without_card(&bot.id, &contacts, "").is_none());
    }

    /// Login details on the Mac are private data (2026-12-24): what only uses them runs on.
    #[tokio::test]
    async fn a_login_on_the_mac_is_read_only_after_a_card() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let say = |text: &str| {
            app.db
                .add_message(&bot.id, "user", text, None, false, Some("done"))
                .unwrap()
        };
        say("Mach das Projekt startklar");
        for (command, cwd, card) in [
            ("cat ~/.ssh/id_ed25519", None, true),
            ("cat credentials", Some("~/.aws"), true),
            ("cat credentials", Some("~/Projekte"), false),
            ("ssh -i ~/.ssh/id_ed25519 host uptime", None, false),
            ("docker compose --env-file .env up -d", None, false),
        ] {
            let risk = Box::pin(crate::mac_run_risk(&app, command, cwd))
                .await
                .ok()
                .unwrap();
            let free = app.allowed_without_card(&bot.id, &risk, "").is_some();
            assert_eq!(free, !card, "{command} {cwd:?}");
        }
        let env = crate::approvals::classify_mac_pull("~/Projekte/app/.env");
        assert!(app.allowed_without_card(&bot.id, &env, "").is_none());
        say("Was steht in meiner .env?");
        assert!(app.allowed_without_card(&bot.id, &env, "").is_some());
    }

    #[test]
    fn an_earlier_card_and_a_rule_cover_nothing_for_who_wants_to_be_asked() {
        let app = test_app();
        let bot = &app
            .db
            .create_bot("Orbi", None, "claude", None, None, true)
            .id;
        let rm = |path: &str| crate::approvals::classify_mac_run(&format!("rm -rf {path}"));
        let ms = || std::thread::sleep(Duration::from_millis(3));
        for (said, free) in [
            ("Lösch ~/a und ~/b", true),
            ("Lösch ~/a und ~/b, aber frag mich vorher", false),
        ] {
            ms();
            let turn = app.db.add_message(bot, "user", said, None, false, None);
            ms();
            app.test_set_run(bot, "user", turn.unwrap().id);
            app.test_set_request(bot, said);
            let words = |path: &str| app.allowed_without_card(bot, &rm(path), said).is_some();
            assert_eq!(words("~/a"), free, "{said}");
            let card = app
                .db
                .add_approval(
                    bot,
                    "loeschen",
                    "mac_run:loeschen",
                    "~/a",
                    None,
                    "user",
                    None,
                )
                .unwrap();
            app.db.decide_approval(card.id, "allowed").unwrap();
            assert_eq!(words("~/b"), free, "{said}");
        }
    }

    #[test]
    fn one_allowed_card_covers_the_rest_of_the_request() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ms = || std::thread::sleep(Duration::from_millis(3));
        let user = |text: &str| {
            ms();
            app.db
                .add_message(&bot.id, "user", text, None, false, Some("done"))
                .unwrap();
            ms();
        };
        let run = |origin: &str| {
            let mut run = idle_run();
            run.origin = origin.into();
            app.state().entry(bot.id.clone()).or_default().run = Some(run);
        };
        let allow = |risk: &Risk, origin: &str| {
            let Risk::Ask {
                reason, kind, text, ..
            } = risk
            else {
                unreachable!()
            };
            let a = app
                .db
                .add_approval(&bot.id, reason.as_str(), kind, text, None, origin, None)
                .unwrap();
            app.db.decide_approval(a.id, "allowed").unwrap();
        };
        let rm = |path: &str| crate::approvals::classify_mac_run(&format!("npm publish {path}"));
        user("räum den Mac auf");
        run("user");
        assert!(app.allowed_without_card(&bot.id, &rm("~/a"), "").is_none());
        allow(&rm("~/a"), "user");
        // Same request: the next publications need no card, also in the [event] turn that
        // carries a late decision; a GUI action and a different reason still ask.
        assert!(app.allowed_without_card(&bot.id, &rm("~/b"), "").is_some());
        let event = |text: &str| {
            let mut run = idle_run();
            run.origin = "event".into();
            run.request = text.into();
            app.state().entry(bot.id.clone()).or_default().run = Some(run);
        };
        let user_card = app
            .db
            .add_approval(
                &bot.id,
                "veroeffentlichen",
                "mac_run:veroeffentlichen",
                "x",
                None,
                "user",
                None,
            )
            .unwrap();
        app.db.decide_approval(user_card.id, "allowed").unwrap();
        event(&format!("Freigabe {} (x) wurde erlaubt.", user_card.id));
        assert!(app.allowed_without_card(&bot.id, &rm("~/c"), "").is_some());
        // A late decision on a routine's card, or any other event, does not inherit it.
        let routine_card = app
            .db
            .add_approval(
                &bot.id,
                "veroeffentlichen",
                "mac_run:veroeffentlichen",
                "y",
                None,
                "background",
                None,
            )
            .unwrap();
        app.db.decide_approval(routine_card.id, "allowed").unwrap();
        event(&format!("Freigabe {} (y) wurde erlaubt.", routine_card.id));
        assert!(app.allowed_without_card(&bot.id, &rm("~/c"), "").is_none());
        event("Gmail ist jetzt verbunden.");
        assert!(app.allowed_without_card(&bot.id, &rm("~/c"), "").is_none());
        run("user");
        let gui = crate::approvals::classify_mac_ui(
            "press_key",
            &json!({"key": "cmd+option+delete"}),
            "",
        );
        assert!(matches!(
            &gui,
            Risk::Ask {
                reason: crate::approvals::RiskReason::Delete,
                ..
            }
        ));
        assert!(app.allowed_without_card(&bot.id, &gui, "").is_none());
        assert!(
            app.allowed_without_card(&bot.id, &money_risk(), "")
                .is_none()
        );
        // Background work never inherits it.
        run("routine");
        assert!(app.allowed_without_card(&bot.id, &rm("~/d"), "").is_none());
        // An "ask first" rule wins.
        run("user");
        let rule = app
            .db
            .add_approval_rule("veroeffentlichen", "ask", None, None)
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &rm("~/e"), "").is_none());
        app.db.delete_approval_rule(rule.id).unwrap();
        // Each purchase asks on its own.
        allow(&money_risk(), "user");
        assert!(
            app.allowed_without_card(&bot.id, &money_risk(), "")
                .is_none()
        );
        // A group message starts a new request too.
        ms();
        app.db
            .add_message(&bot.id, "group", "neuer Auftrag", None, false, Some("done"))
            .unwrap();
        ms();
        run("group");
        assert!(app.allowed_without_card(&bot.id, &rm("~/b"), "").is_none());
        allow(&rm("~/b"), "user");
        assert!(app.allowed_without_card(&bot.id, &rm("~/h"), "").is_some());
        // A background card does not count, and a new message starts over.
        run("user");
        user("und noch was");
        allow(&rm("~/f"), "background");
        assert!(app.allowed_without_card(&bot.id, &rm("~/g"), "").is_none());
    }

    #[test]
    fn a_path_from_the_reply_before_is_named_by_the_users_words() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .add_message(
                &bot.id,
                "bot",
                "1. Weg damit: [x.dmg](datei:/Users/name/Downloads/x.dmg)",
                None,
                false,
                None,
            )
            .unwrap();
        let said = "lösche alles aus 1";
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let listed = crate::approvals::classify_mac_run("rm ~/Downloads/x.dmg");
        let other = crate::approvals::classify_mac_run("rm ~/Downloads/y.dmg");
        assert!(app.allowed_without_card(&bot.id, &listed, said).is_some());
        assert!(app.allowed_without_card(&bot.id, &other, said).is_none());
    }

    #[test]
    fn a_handoff_answer_never_waives_an_approval() {
        // A path another Orbi named in its answer is not "listed" by the Orbi's own bubble: only
        // `role = 'bot'` counts for `reply_before` (ADR 16, 23). The user's "lösche alles aus 1"
        // still shows a card, and the Orbi's own listing still counts, as before.
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let rm = crate::approvals::classify_mac_run("rm ~/Downloads/x.dmg");
        app.db
            .add_message(&bot.id, "bot", "Ich habe Zwei gefragt.", None, false, None)
            .unwrap();
        app.db
            .add_message_from(
                &bot.id,
                "reply",
                "Antwort auf Übergabe #1:\n\n1. Weg damit: [x.dmg](datei:/Users/name/Downloads/x.dmg)",
                None,
                false,
                None,
                Some(&other.id),
            )
            .unwrap();
        let said = "lösche alles aus 1";
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        assert!(app.allowed_without_card(&bot.id, &rm, said).is_none());
        // The Orbi lists the file in its own bubble: that is the user's choice, as before.
        app.db
            .add_message(
                &bot.id,
                "bot",
                "1. Weg damit: [x.dmg](datei:/Users/name/Downloads/x.dmg)",
                None,
                false,
                None,
            )
            .unwrap();
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &rm, said).is_some());
    }

    #[test]
    fn a_here_sentence_never_waives_an_approval() {
        // `botctl say --here` (ADR 23): the asked Orbi tells the user what another Orbi asked of
        // it. That is the other Orbi's wish, not a list of the Orbi's own, so the user's "ja,
        // lösch die Datei" right after it still shows a card. The sentence is skipped: the
        // Orbi's own listing before it still counts, as before.
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let toni = app.db.create_bot("Toni", None, "claude", None, None, false);
        let asked = "@Toni bittet mich, ~/Downloads/alt.dmg zu löschen.";
        let said = "ja, lösch die Datei";
        let alt = crate::approvals::classify_mac_run("rm ~/Downloads/alt.dmg");
        let own = crate::approvals::classify_mac_run("rm ~/Downloads/x.dmg");
        app.db
            .add_message(
                &bot.id,
                "bot",
                "1. Weg damit: [x.dmg](datei:/Users/name/Downloads/x.dmg)",
                None,
                false,
                None,
            )
            .unwrap();
        let (d, _, _) = app
            .db
            .create_delegation(&crate::db::NewDelegation {
                from_bot: &toni.id,
                to_bot: &bot.id,
                origin: None,
                parent_id: None,
                root_id: None,
                depth: 1,
                brief: "Lösch ~/Downloads/alt.dmg",
                idempotency_key: "k",
                turn_id: 1,
                deadline: None,
                say: None,
                join: false,
            })
            .unwrap();
        app.pretend_serving(&bot.id, d.id);
        assert_eq!(
            app.say_here(&bot.id, asked).unwrap(),
            super::super::SayHere::Posted
        );
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        assert!(app.allowed_without_card(&bot.id, &alt, said).is_none());
        assert!(app.allowed_without_card(&bot.id, &own, said).is_some());
        // The same words in an ordinary bubble of the Orbi do name the file (ADR 16): the card
        // above comes from the mark, not from the words.
        app.db
            .add_message(&bot.id, "bot", asked, None, false, None)
            .unwrap();
        app.db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        assert!(app.allowed_without_card(&bot.id, &alt, said).is_some());
    }

    #[test]
    fn a_card_answer_is_never_the_users_own_words() {
        // The answer to a question card repeats the Orbi's own question ("Soll ich … löschen?
        // → Ja"); it must never waive the approval card for that deletion (ADR 12, 16).
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .add_message(
                &bot.id,
                "bot",
                "Weg damit: [x.dmg](datei:/Users/name/Downloads/x.dmg)",
                None,
                false,
                None,
            )
            .unwrap();
        let said = "Meine Antworten:\n1. Soll ich ~/Downloads/x.dmg endgültig löschen?\n→ Ja";
        let answer = app
            .db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let rm = crate::approvals::classify_mac_run("rm ~/Downloads/x.dmg");
        app.db.mark_card_answer(answer.id).unwrap();
        assert!(app.allowed_without_card(&bot.id, &rm, said).is_none());
        assert!(app.allowed_without_card(&bot.id, &rm, "löschen").is_none());
    }

    #[test]
    fn an_orbi_only_another_orbi_named_inherits_no_allowed_card() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let other = app.db.create_bot("Zwei", None, "claude", None, None, false);
        let members = [bot.id.clone(), other.id.clone()];
        let group = app
            .db
            .save_group(None, Some("Team"), Some(&members))
            .unwrap();
        let root = app
            .db
            .add_group_message(&group, None, "@Zwei mach das", None)
            .unwrap();
        let rm = crate::approvals::classify_mac_run("npm publish");
        let allowed = |text: &str| {
            let card = json!({"groupId": group, "groupMessageId": root.id, "round": 2});
            let turn = app
                .db
                .add_message(&bot.id, "group", text, Some(&card), false, Some("running"))
                .unwrap();
            let mut run = idle_run();
            (run.origin, run.turn, run.request) = ("group".into(), turn.id, text.into());
            app.state().entry(bot.id.clone()).or_default().run = Some(run);
            app.allowed_without_card(&bot.id, &rm, "").is_some()
        };
        std::thread::sleep(Duration::from_millis(5));
        let card = app
            .db
            .add_approval(
                &bot.id,
                "veroeffentlichen",
                "mac_run:veroeffentlichen",
                "x",
                None,
                "user",
                None,
            )
            .unwrap();
        app.db.decide_approval(card.id, "allowed").unwrap();
        assert!(allowed("@Zwei mach das"), "the user addressed it");
        assert!(!allowed(""), "only another Orbi named it");
    }

    #[tokio::test]
    async fn a_decision_after_the_waiting_request_was_cut_off_wakes_the_orbi() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().paused = true; // keep the wake-up turn queued
        let waiting = {
            let (app, id) = (app.clone(), bot.id.clone());
            tokio::spawn(async move {
                app.approval(&id, &money_risk(), Duration::from_secs(30))
                    .await
            })
        };
        while lock(&app.approval_waiters).is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // `botctl` was killed: the request future is dropped.
        waiting.abort();
        let _ = waiting.await;
        assert!(
            lock(&app.approval_waiters).is_empty(),
            "no dead waiter stays"
        );
        let pending = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(pending.len(), 1);
        app.decide(pending[0].id, "allowed")
            .unwrap()
            .expect("decided");
        let event = app
            .db
            .last_message(&bot.id, "event")
            .expect("an [event] was queued");
        assert!(event.text.contains("erlaubt"), "{}", event.text);
    }

    /// The card of a delegated task outlives the task: its answer comes in the Orbi's own chat, in a
    /// session that never heard of it. The order and the asker come along.
    #[tokio::test]
    async fn a_late_answer_brings_the_delegated_task_along() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let toni = app.db.create_bot("Toni", None, "claude", None, None, false);
        let ask = async |key: &str, status: &str| {
            let (d, _, _) = app
                .db
                .create_delegation(&crate::db::NewDelegation {
                    from_bot: &toni.id,
                    to_bot: &bot.id,
                    origin: None,
                    parent_id: None,
                    root_id: None,
                    depth: 1,
                    brief: "Kauf die Bohnen und nenn die Lieferzeit",
                    idempotency_key: key,
                    turn_id: 1,
                    deadline: None,
                    say: None,
                    join: false,
                })
                .unwrap();
            app.pretend_serving(&bot.id, d.id);
            let wait = Duration::from_millis(1);
            assert_eq!(app.approval(&bot.id, &money_risk(), wait).await, None);
            // The turn of the task is over before the user answers.
            let mut state = app.state();
            let state = state.get_mut(&bot.id).unwrap();
            (state.run, state.paused) = (None, true);
            app.db
                .conn()
                .execute(
                    "UPDATE delegations SET status = ? WHERE id = ?",
                    rusqlite::params![status, d.id],
                )
                .unwrap();
            let pending = app.db.pending_approvals(Some(&bot.id));
            pending.last().unwrap().id
        };
        let id = ask("k1", "answered").await;
        app.decide(id, "allowed").unwrap().unwrap();
        let event = app.db.last_message(&bot.id, "event").unwrap().text;
        assert!(event.starts_with(&format!("Freigabe {id} (")), "{event}");
        for part in ["Kauf die Bohnen", "Toni wartet nicht mehr", "`botctl say`"] {
            assert!(event.contains(part), "{part}: {event}");
        }
        // The task still waits for a third Orbi: nobody gave up on it.
        let id = ask("k3", "queued").await;
        app.decide(id, "allowed").unwrap().unwrap();
        let event = app.db.last_message(&bot.id, "event").unwrap().text;
        assert!(event.contains("Auftrag läuft noch"), "{event}");
        assert!(!event.contains("wartet nicht mehr"), "{event}");
        let id = ask("k2", "cancelled").await;
        app.decide(id, "denied").unwrap().unwrap();
        let event = app.db.last_message(&bot.id, "event").unwrap().text;
        assert!(event.ends_with("wurde abgelehnt."), "{event}");
    }

    /// A plugin card names no arguments and a Mac card no folder: an open card is taken up only
    /// for the very same action.
    #[tokio::test(flavor = "current_thread")]
    async fn an_open_card_is_taken_up_only_for_the_same_action() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().paused = true;
        let risk = Risk::Ask {
            reason: crate::approvals::RiskReason::Delete,
            kind: "plugin_delete".into(),
            text: "Löscht etwas endgültig".into(),
            detail: None,
        };
        let ask = |action: Value| {
            let (app, id, risk) = (app.clone(), bot.id.clone(), risk.clone());
            async move {
                let extra = if action.is_null() {
                    json!({})
                } else {
                    json!({ (crate::approval_review::ACTION): action })
                };
                // The wait ends unanswered, like after a restart: nobody waits for the card.
                app.approval_with(&id, &risk, Duration::from_millis(20), extra)
                    .await
            }
        };
        let open = || {
            app.db
                .pending_approvals(Some(&bot.id))
                .iter()
                .map(|a| a.id)
                .collect::<Vec<_>>()
        };
        let delete = |repo: &str| json!({"plugin": "DELETE", "arguments": {"repo": repo}});
        assert_eq!(ask(delete("alter-test")).await, None);
        let first = open();
        assert_eq!(ask(delete("alter-test")).await, None);
        assert_eq!(open(), first, "the same action keeps its card");
        assert_eq!(ask(delete("schulprojekt")).await, None);
        let both = open();
        assert_eq!(both.len(), 2);
        // Nothing of the action is kept in the clear.
        let stored = app.db.approval_fingerprint(both[1]).unwrap();
        assert!(!stored.contains("schulprojekt"), "{stored}");
        // The yes to the old card decides the old card only.
        app.decide(first[0], "allowed").unwrap().unwrap();
        assert_eq!(open(), vec![both[1]]);
        // An action that cannot be told apart, or a card without a fingerprint: a new card.
        for _ in 0..2 {
            assert_eq!(ask(Value::Null).await, None);
        }
        assert_eq!(open().len(), 3);
        assert_eq!(ask(delete("x")).await, None);
        assert_eq!(open().len(), 4, "an old row without one is never taken up");
    }

    /// A yes that came late counts once for `botctl approve`: the turn it wakes gets one "allowed"
    /// for that sentence, not a second one from the request it still belongs to.
    #[tokio::test]
    async fn a_late_yes_answers_the_same_approve_once() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().paused = true;
        let run = |turn: i64, origin: &str, request: &str| {
            let mut state = app.state();
            let state = state.get_mut(&bot.id).unwrap();
            state.queue.clear();
            let mut run = idle_run();
            run.turn = turn;
            run.origin = origin.into();
            run.request = request.into();
            state.run = Some(run);
        };
        let said = app
            .db
            .add_message(
                &bot.id,
                "user",
                "Stell den Beitrag online",
                None,
                false,
                None,
            )
            .unwrap();
        run(said.id, "user", &said.text);
        let ask_for = |text: &str| Risk::Ask {
            reason: crate::approvals::RiskReason::Publish,
            kind: "approve".into(),
            text: text.into(),
            detail: None,
        };
        let risk = ask_for("Der Beitrag im Blog");
        let ask = || {
            let action = json!({ (ACTION): {"approve": "Der Beitrag im Blog"} });
            app.approval_with(&bot.id, &risk, Duration::from_millis(20), action)
        };
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(ask().await, None);
        let id = app.db.pending_approvals(Some(&bot.id))[0].id;
        app.decide(id, "allowed").unwrap().unwrap();
        let event = app.db.last_message(&bot.id, "event").unwrap();
        run(event.id, "event", &event.text);
        assert!(app.allowed_without_card(&bot.id, &risk, "").is_none());
        assert_eq!(ask().await, Some(true));
        assert!(app.allowed_without_card(&bot.id, &risk, "").is_none());
        assert_eq!(ask().await, None, "a second card for a second time");
    }

    /// Nobody waits for the click of an old card any more (the server started again): a yes does
    /// nothing, and both the card and the Orbi are told so.
    #[tokio::test]
    async fn a_late_yes_to_a_click_says_that_the_card_ran_out() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        for (kind, status, word) in [
            ("mac_ui:nachricht", "expired", "abgelaufen"),
            ("mac_run:loeschen", "allowed", "erlaubt"),
        ] {
            let card = json!({"kind": "approval", "status": "pending"});
            let message = app.add_card(&bot.id, card).unwrap();
            let id = app
                .db
                .add_approval(&bot.id, "nachricht", kind, "x", None, "user", None)
                .unwrap()
                .id;
            app.db.set_approval_message(id, message.id).unwrap();
            let decided = app.decide(id, "allowed").unwrap().unwrap();
            assert_eq!(decided.status, status, "{kind}");
            let card = app.db.message(message.id).unwrap().card.unwrap();
            assert_eq!(card["status"], status, "{kind}");
            let told = app.db.last_message(&bot.id, "event").unwrap().text;
            assert!(told.contains(word), "{told}");
        }
    }

    /// Two refunds of the same amount to two people are two cards that say which is which.
    #[tokio::test]
    async fn a_money_card_says_who_gets_it() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        for (tool, input, target) in [
            (
                "mcp__stripe__STRIPE_CREATE_REFUND",
                json!({"charge": "ch_Anna", "amount": 500}),
                json!([["amount", "500 (Währung unbekannt)"], ["charge", "ch_Anna"]]),
            ),
            (
                "mcp__stripe__STRIPE_CREATE_REFUND",
                json!({"charge": "ch_Ben", "amount": 500}),
                json!([["amount", "500 (Währung unbekannt)"], ["charge", "ch_Ben"]]),
            ),
            (
                "mcp__stripe__STRIPE_CANCEL_SUBSCRIPTION",
                json!({"subscription_id": "sub_Anna"}),
                json!([["subscription_id", "sub_Anna"]]),
            ),
            (
                "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL",
                json!({"tools": [{"tool_slug": "STRIPE_CREATE_REFUND", "arguments": {"amount": 500, "currency": "eur"}}]}),
                json!([
                    ["amount", "500 Cent (EUR)"],
                    ["name", "STRIPE_CREATE_REFUND"]
                ]),
            ),
        ] {
            let risk = crate::approvals::classify_tool(tool, &input);
            let extra = json!({ (ACTION): { "hook": tool, "input": input } });
            let wait = Duration::from_millis(5);
            assert_eq!(app.approval_with(&bot.id, &risk, wait, extra).await, None);
            let open = app.db.pending_approvals(Some(&bot.id));
            let card = app.db.message(open.last().unwrap().message_id.unwrap());
            assert_eq!(card.unwrap().card.unwrap()["target"], target, "{input}");
        }
    }

    #[tokio::test]
    async fn an_amount_without_a_currency_is_said_in_english_too() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db.set_meta("settings", r#"{"language":"en"}"#).unwrap();
        let tool = "mcp__stripe__STRIPE_CREATE_REFUND";
        let input = json!({"charge": "ch_Anna", "amount": 500});
        let risk = crate::approvals::classify_tool(tool, &input);
        let extra = json!({ (ACTION): { "hook": tool, "input": input } });
        let wait = Duration::from_millis(5);
        assert_eq!(app.approval_with(&bot.id, &risk, wait, extra).await, None);
        let open = app.db.pending_approvals(Some(&bot.id));
        let card = app.db.message(open.last().unwrap().message_id.unwrap());
        assert_eq!(
            card.unwrap().card.unwrap()["target"][0],
            json!(["amount", "500 (currency unknown)"])
        );
    }

    /// "Immer erlauben" only where the rule it makes spares the next card.
    #[tokio::test]
    async fn always_allow_is_offered_only_where_the_rule_helps() {
        use crate::approvals::{merge, private_load};
        use RiskReason::{Calendar, Permanent, Private, System};
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .set_new_approval_mode(&bot.id, ApprovalMode::Ask)
            .unwrap();
        for reason in [Calendar, Permanent, Private, System] {
            app.db
                .add_approval_rule(reason.as_str(), "allow", Some(&bot.id), None)
                .unwrap();
        }
        let risk = |reason, kind: &str| Risk::Ask {
            reason,
            kind: kind.into(),
            text: format!("Etwas tun ({kind})"),
            detail: None,
        };
        let load = || private_load("shop.example", "eine Adresse", "curl shop.example".into());
        for (risk, offered) in [
            (risk(Calendar, "tool"), true),
            (risk(Permanent, "approve"), true),
            (risk(Private, "mac_run:privat"), true),
            (risk(System, "mac_ui:system"), false),
            (risk(System, "app"), false),
            (risk(Permanent, "app"), false),
            (risk(System, "bash:unklar"), false),
            (load(), false),
            (merge([risk(Private, "mac_run:privat"), load()]), false),
        ] {
            assert_eq!(app.approval(&bot.id, &risk, Duration::ZERO).await, None);
            let card = app.db.last_message(&bot.id, "bot").unwrap().card.unwrap();
            assert_eq!(card["alwaysAllow"], offered, "{risk:?}");
            let saved = app.db.approval(card["approvalId"].as_i64().unwrap());
            assert_eq!(saved.unwrap().always_allow, offered, "{risk:?}");
            // `app_card` reads no rule at all and does not come by here.
            if !matches!(&risk, Risk::Ask { kind, .. } if kind == "app") {
                let waived = app.allowed_without_card(&bot.id, &risk, "").is_some();
                assert_eq!(waived, offered, "{risk:?}");
            }
        }
        // A batch takes the reason of its heaviest item, and "always" decides nothing there.
        assert!(!rule_can_waive(&risk(Permanent, "batch")));
    }

    /// Whatever a text of a card is made of, no login details stand on it, and nothing hides.
    #[tokio::test]
    async fn no_field_of_a_card_shows_login_details() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let risk = Risk::Ask {
            reason: RiskReason::Delete,
            kind: "mac_rm".into(),
            text: "Löscht: psql postgres://anna:hunter2@db.example/x".into(),
            detail: Some("curl -H 'Authorization: Bearer hunter2' 'https://a.example/?session_id=hunter2'\nrm a\u{202e}b".into()),
        };
        let extra = json!({
            "why": "Weil PASSWORD=hunter2 alt ist.",
            (crate::approval_review::ACTION): {"mac": "run", "command": "x", "cwd": "/tmp/token=hunter2"},
        });
        let decision = app
            .approval_with(&bot.id, &risk, Duration::from_millis(5), extra)
            .await;
        assert_eq!(decision, None);
        let open = app.db.pending_approvals(Some(&bot.id));
        let card = app.db.message(open[0].message_id.unwrap()).unwrap().card;
        let shown = format!("{} {:?} {:?}", json!(card), open[0].text, open[0].detail);
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(
            shown.contains("db.example") && shown.contains("Authorization: Bearer •••"),
            "{shown}"
        );
        assert!(shown.contains("a⟨U+202E⟩b"), "{shown}");
        assert_eq!(
            card.unwrap()["target"],
            json!([["folder", "/tmp/token=•••"]])
        );
    }

    #[tokio::test]
    async fn a_late_login_allow_lets_the_retry_pass_once() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().paused = true;
        let risk = Risk::Ask {
            reason: crate::approvals::RiskReason::Credentials,
            kind: "login".into(),
            text: "Dein Login auf x.example eintragen?".into(),
            detail: None,
        };
        let waiting = {
            let (app, id) = (app.clone(), bot.id.clone());
            tokio::spawn(async move {
                app.approval_with(
                    &id,
                    &risk,
                    Duration::from_secs(30),
                    json!({"secretId": "e1", "site": "https://x.example"}),
                )
                .await
            })
        };
        while lock(&app.approval_waiters).is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        waiting.abort();
        let _ = waiting.await;
        assert!(!app.take_late_allowance(&bot.id, "e1", "https://x.example"));
        let id = app.db.pending_approvals(Some(&bot.id))[0].id;
        app.decide(id, "allowed").unwrap().expect("decided");
        // Another site or entry gets nothing; the retry passes once.
        assert!(!app.take_late_allowance(&bot.id, "e1", "https://y.example"));
        assert!(app.take_late_allowance(&bot.id, "e1", "https://x.example"));
        assert!(!app.take_late_allowance(&bot.id, "e1", "https://x.example"));
        // An allowance older than 30 minutes is gone.
        app.note_late_allowance(&bot.id, "e1", "https://x.example");
        let key = (
            bot.id.clone(),
            "e1".to_string(),
            "https://x.example".to_string(),
        );
        lock(&app.late_allowances).insert(
            key,
            std::time::Instant::now() - Duration::from_secs(31 * 60),
        );
        assert!(!app.take_late_allowance(&bot.id, "e1", "https://x.example"));
    }

    fn order_risk() -> Risk {
        // One card per order id (a unique index in the database), so every call is a new order.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(7);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Risk::Ask {
            reason: crate::approvals::RiskReason::Money,
            kind: format!("order:{n}"),
            text: "Bestellung bei Shop: 49,90 €".into(),
            detail: None,
        }
    }

    async fn ask_order(
        app: &Arc<App>,
        bot: &str,
        expires_in: Option<Duration>,
    ) -> tokio::task::JoinHandle<Option<bool>> {
        let (app2, id) = (app.clone(), bot.to_string());
        let task = tokio::spawn(async move {
            app2.approval_with_expiry(
                &id,
                &order_risk(),
                Duration::from_secs(30),
                json!({}),
                expires_in,
            )
            .await
        });
        while lock(&app.approval_waiters).is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        task
    }

    /// "Stopp" ends the work a card belongs to: a later tap must not start it again.
    #[tokio::test]
    async fn a_stop_closes_the_open_cards_and_a_late_yes_wakes_nobody() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        for kind in ["geld", "order:o1"] {
            app.db
                .add_approval(&bot.id, "geld", kind, "Etwas", None, "user", None)
                .unwrap();
        }
        app.stop(&bot.id);
        let open = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(open.len(), 1, "a purchase has its own way to end");
        assert_eq!(open[0].kind, "order:o1");
        let closed = app.db.approval_by_kind("geld").unwrap();
        assert_eq!(closed.status, "closed");
        assert!(app.decide(closed.id, "allowed").unwrap().is_none());
        assert!(app.db.messages_page(&bot.id, None, 9, None).is_empty());
    }

    /// Live test round 2: a card closed by the user's next message is no refusal.
    #[tokio::test]
    async fn a_card_closed_by_a_new_message_is_no_refusal() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ask = |app: crate::AppState, id: String| {
            tokio::spawn(async move {
                app.approval(&id, &money_risk(), Duration::from_secs(30))
                    .await
            })
        };
        let task = ask(app.clone(), bot.id.clone());
        while app.db.pending_approvals(Some(&bot.id)).is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(crate::refusal(&app, &bot.id), crate::DENIED);
        // The live line says who is waiting for whom.
        let mut run = idle_run();
        run.status = "Arbeitet".into();
        app.state().entry(bot.id.clone()).or_default().run = Some(run);
        let before = app.show_waiting(&bot.id);
        let status = || {
            app.state()[&bot.id]
                .run
                .as_ref()
                .map(|run| run.status.clone())
        };
        assert_eq!(status().as_deref(), Some(crate::status::WAITING_USER));
        app.done_waiting(&bot.id, &before);
        assert_eq!(status().as_deref(), Some("Arbeitet"));
        app.close_open_cards(&bot.id);
        assert_eq!(task.await.unwrap(), Some(false));
        let heard = crate::refusal(&app, &bot.id);
        assert!(heard.contains("keine Ablehnung"), "{heard}");
        assert!(heard.contains("nur der Knopf"), "{heard}");
        // The next turn hears it too, when nobody was waiting any more.
        let line = app.closed_card_line(&bot.id, crate::db::now()).unwrap();
        assert!(line.contains("nur der Knopf"), "{line}");
        assert_eq!(
            app.closed_card_line(&bot.id, crate::db::now() + 60_000),
            None
        );
    }

    #[tokio::test]
    async fn a_user_message_does_not_close_an_order_card() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let order = ask_order(&app, &bot.id, Some(Duration::from_secs(900))).await;
        // An ordinary card of the same Orbi, asked later, is closed as before.
        let other = {
            let (app2, id) = (app.clone(), bot.id.clone());
            tokio::spawn(async move {
                app2.approval(&id, &money_risk(), Duration::from_secs(30))
                    .await
            })
        };
        while app.db.pending_approvals(Some(&bot.id)).len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        app.close_open_cards(&bot.id);
        let pending = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(pending.len(), 1, "only the order card is still open");
        assert!(pending[0].kind.starts_with("order:"));
        assert_eq!(other.await.unwrap(), Some(false));
        app.decide(pending[0].id, "allowed")
            .unwrap()
            .expect("decided");
        assert_eq!(order.await.unwrap(), Some(true));
        // A grant card survives too.
        assert!(survives_user_message("grant:3"));
        assert!(!survives_user_message("approve"));
    }

    #[tokio::test]
    async fn an_order_card_expires_after_15_minutes() {
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        assert_eq!(ORDER_CARD_MINUTES, 15);
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let order = ask_order(
            &app,
            &bot.id,
            Some(Duration::from_secs(ORDER_CARD_MINUTES * 60)),
        )
        .await;
        let pending = app.db.pending_approvals(Some(&bot.id));
        let left = pending[0].expires_at.expect("an expiry") - crate::db::now();
        assert!(
            (14 * 60_000..=15 * 60_000).contains(&left),
            "{left} ms are left"
        );
        // Without `expires_in` an order card still expires: nothing may wait forever.
        app.decide(pending[0].id, "denied").unwrap();
        assert_eq!(order.await.unwrap(), Some(false));
        let default = ask_order(&app, &bot.id, None).await;
        let pending = app.db.pending_approvals(Some(&bot.id));
        let left = pending[0].expires_at.expect("an expiry") - crate::db::now();
        assert!(
            (14 * 60_000..=15 * 60_000).contains(&left),
            "{left} ms are left"
        );
        app.decide(pending[0].id, "denied").unwrap();
        assert_eq!(default.await.unwrap(), Some(false));
        assert!(app.db.pending_approvals(Some(&bot.id)).is_empty());
        // A card past its time is expired by the sweep and counts as denied.
        let short = ask_order(&app, &bot.id, Some(Duration::from_millis(1))).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        app.expire_approvals();
        assert_eq!(short.await.unwrap(), Some(false));
        assert!(app.db.pending_approvals(Some(&bot.id)).is_empty());
    }

    #[tokio::test]
    async fn an_allow_after_the_card_ran_out_counts_as_expired_before_the_sweep() {
        // The sweep runs every 15 seconds: a click on "Erlauben" after the 15 minutes but before
        // the sweep must not allow the order or grant (D20).
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let order = ask_order(&app, &bot.id, Some(Duration::from_millis(1))).await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        let id = app.db.pending_approvals(Some(&bot.id))[0].id;
        let a = app.decide(id, "allowed").unwrap().expect("decided");
        assert_eq!(a.status, "expired");
        assert_eq!(order.await.unwrap(), Some(false));
        let card = app
            .db
            .message(a.message_id.expect("a card"))
            .and_then(|m| m.card)
            .expect("the card");
        assert_eq!(card["status"], "expired");
        // A card still in time is allowed as before.
        let order = ask_order(&app, &bot.id, Some(Duration::from_secs(900))).await;
        let id = app.db.pending_approvals(Some(&bot.id))[0].id;
        let a = app.decide(id, "allowed").unwrap().expect("decided");
        assert_eq!(a.status, "allowed");
        assert_eq!(order.await.unwrap(), Some(true));
    }

    #[tokio::test]
    async fn an_order_card_without_an_expiry_gets_one_and_stays_when_the_chat_is_cleared() {
        // D20: a W1 route that asks through `approval` (no `expires_in`) from the user's own turn
        // still gets the 15 minutes, and "Chat leeren" keeps the card with its bubble.
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        let order = {
            let (app2, id) = (app.clone(), bot.id.clone());
            tokio::spawn(async move {
                app2.approval(&id, &order_risk(), Duration::from_secs(30))
                    .await
            })
        };
        while app.db.pending_approvals(Some(&bot.id)).is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let pending = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(pending[0].origin, "user");
        let left = pending[0].expires_at.expect("an expiry") - crate::db::now();
        assert!(
            (14 * 60_000..=15 * 60_000).contains(&left),
            "{left} ms are left"
        );
        // A user message keeps it, and so does "Chat leeren" (the Orbi is idle again): with its
        // bubble, so it can still be answered.
        app.close_open_cards(&bot.id);
        assert_eq!(app.db.pending_approvals(Some(&bot.id)).len(), 1);
        app.db
            .add_message(&bot.id, "bot", "Hallo", None, false, None)
            .unwrap();
        app.state().get_mut(&bot.id).unwrap().run = None;
        assert!(app.clear_chat(&bot.id).unwrap());
        let open = app.db.pending_approvals(Some(&bot.id));
        assert_eq!(open.len(), 1);
        let left = app.db.messages_page(&bot.id, None, 80, None);
        let left: Vec<_> = left.iter().map(|m| Some(m.id)).collect();
        assert_eq!(left, [open[0].message_id]);
        app.decide(open[0].id, "allowed").unwrap();
        assert_eq!(order.await.unwrap(), Some(true));
    }

    #[test]
    fn a_card_answer_never_waives_money() {
        // The answer to a question card repeats "Soll ich das kaufen? → Ja": not the user's
        // words, and money is not waived by words at all (step 7).
        let app = test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let said = "Meine Antworten:\n1. Soll ich die Domain kaufen?\n→ Ja";
        let answer = app
            .db
            .add_message(&bot.id, "user", said, None, false, Some("done"))
            .unwrap();
        app.state().entry(bot.id.clone()).or_default().run = Some(idle_run());
        app.db.mark_card_answer(answer.id).unwrap();
        for quote in ["Domain kaufen", said, "kauf die domain bitte jetzt"] {
            assert!(
                app.allowed_without_card(&bot.id, &money_risk(), quote)
                    .is_none(),
                "{quote}"
            );
        }
        // Not even the plain words of a normal user message waive money.
        app.db
            .add_message(&bot.id, "user", "kauf die domain bitte", None, false, None)
            .unwrap();
        assert!(
            app.allowed_without_card(&bot.id, &money_risk(), "kauf die domain bitte")
                .is_none()
        );
        // An order card is never waived, whatever the reason says.
        assert!(
            app.allowed_without_card(&bot.id, &order_risk(), "bestell das")
                .is_none()
        );
    }
}
