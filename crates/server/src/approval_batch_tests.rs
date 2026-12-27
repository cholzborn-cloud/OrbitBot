//! The abuse table of the batch card (ADR 34), as far as it can be tested without the routes.

use super::*;
use crate::approvals::{classify_mac_run, classify_tool};
use std::sync::Arc;

struct Setup {
    db: Db,
    bot: String,
    since: i64,
}

fn setup() -> Setup {
    setup_in(std::path::Path::new(":memory:"))
}

fn setup_in(path: &std::path::Path) -> Setup {
    let db = Db::open(path).unwrap();
    let bot = db.create_bot("Toni", None, "claude", None, None, true).id;
    Setup {
        db,
        bot,
        since: now() - 1000,
    }
}

fn mac(command: &str) -> (Action<'_>, Risk) {
    (
        Action::Mac { command, cwd: None },
        classify_mac_run(command),
    )
}

fn item<'a>((action, risk): (Action<'a>, Risk)) -> NewItem<'a> {
    NewItem {
        action,
        risk,
        why: None,
        rule: false,
        waived_by: None,
        account: None,
    }
}

const TURN: i64 = 40;
const ORDER: i64 = 40;

impl Setup {
    fn try_create(&self, items: Vec<NewItem>) -> Result<Created, BatchError> {
        self.db.create_batch(
            &NewBatch {
                bot_id: &self.bot,
                origin: "user",
                turn: TURN,
                order_id: Some(ORDER),
                request_since: self.since,
                items,
                questions: &[],
            },
            &|text| text.replace("hunter2", "***"),
        )
    }

    fn create(&self, items: Vec<NewItem>) -> i64 {
        self.try_create(items).unwrap().approval_id
    }

    /// A card for these Mac commands with the given positions ticked.
    fn allowed(&self, commands: &[&str], ticks: &[i64]) -> i64 {
        let id = self.create(commands.iter().map(|c| item(mac(c))).collect());
        self.db
            .decide_batch(id, &Decision::Allow(ticks))
            .unwrap()
            .expect("an open card");
        id
    }

    fn caller(&self) -> Caller<'_> {
        Caller {
            bot_id: &self.bot,
            now: now(),
            request_since: self.since,
            turn: TURN,
            order_id: Some(ORDER),
            mode: "auto",
            ask_rule_at: None,
        }
    }

    fn redeem_as(&self, caller: &Caller, command: &str) -> Redeem {
        let (action, risk) = mac(command);
        self.db.redeem_batch(caller, &action, &risk).unwrap()
    }

    fn redeem(&self, command: &str) -> Redeem {
        self.redeem_as(&self.caller(), command)
    }

    fn statuses(&self, id: i64) -> Vec<String> {
        let card = self.db.batch_card(id, &[]).unwrap().unwrap();
        card["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["status"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn used(redeem: Redeem) -> bool {
    matches!(redeem, Redeem::Use { .. })
}

#[test]
fn the_card_text_comes_from_the_server_and_a_reason_cannot_change_it() {
    let s = setup();
    let mut harmless = item(mac("rm -rf ~/Documents"));
    harmless.why = Some("Ich räume nur den Zwischenspeicher auf.");
    let id = s.create(vec![harmless]);
    let card = s.db.batch_card(id, &[]).unwrap().unwrap();
    let shown = &card["items"][0];
    assert!(shown["text"].as_str().unwrap().contains("Documents"));
    assert_eq!(shown["detail"], "rm -rf ~/Documents");
    assert_eq!(shown["why"], "Ich räume nur den Zwischenspeicher auf.");
    assert!(!card.to_string().contains("digest"));
}

#[test]
fn any_change_to_the_action_has_another_digest() {
    let s = setup();
    let digest = |action: &Action| s.db.batch_digest(action).unwrap();
    let shell = |command, cwd| digest(&Action::Shell { command, cwd });
    let base = shell("rm -rf ~/alt", Some("/a"));
    assert_ne!(base, shell("rm -rf ~/alt; rm -rf ~", Some("/a")));
    assert_ne!(base, shell("rm -rf  ~/alt", Some("/a")));
    assert_ne!(base, shell("rm -rf ~/alt", Some("/b")));
    assert_ne!(base, shell("rm -rf ~/alt", None));
    assert_ne!(
        base,
        digest(&Action::Mac {
            command: "rm -rf ~/alt",
            cwd: Some("/a")
        })
    );
    // Outer space and the leading reason line say nothing about what runs.
    assert_eq!(
        base,
        shell("  # warum: doppelt\nrm -rf ~/alt\n", Some("/a"))
    );
    assert_eq!(shell("ls", None), shell("ls", Some("")));
    // Another recipient is another send.
    let mail = json!({"channel": "email", "recipients": ["a@b.de"], "body": "Hi"});
    let other = json!({"channel": "email", "recipients": ["x@b.de"], "body": "Hi"});
    assert_ne!(
        digest(&Action::Send { draft: &mail }),
        digest(&Action::Send { draft: &other })
    );
    // The same plugin arguments in another key order are the same call.
    let one: Value = serde_json::from_str(r#"{"a":1,"b":{"c":2,"d":3}}"#).unwrap();
    let two: Value = serde_json::from_str(r#"{"b":{"d":3,"c":2},"a":1}"#).unwrap();
    let plugin = |arguments| {
        digest(&Action::Plugin {
            tool: "mcp__x__send",
            account: None,
            arguments,
        })
    };
    assert_eq!(plugin(&one), plugin(&two));
    // The key belongs to this database.
    let elsewhere = setup();
    assert_ne!(
        base,
        elsewhere
            .db
            .batch_digest(&Action::Shell {
                command: "rm -rf ~/alt",
                cwd: Some("/a")
            })
            .unwrap()
    );
}

#[test]
fn an_item_runs_once_and_only_the_ticked_ones() {
    let s = setup();
    let id = s.allowed(&["rm -rf ~/a", "rm -rf ~/b"], &[1]);
    assert_eq!(s.statuses(id), ["allowed", "denied"]);
    assert!(used(s.redeem("rm -rf ~/a")));
    assert_eq!(s.redeem("rm -rf ~/a"), Redeem::Gate);
    assert_eq!(s.redeem("rm -rf ~/b"), Redeem::Denied { approval_id: id });
    assert_eq!(s.redeem("rm -rf ~/a; rm -rf ~/c"), Redeem::Gate);
    assert_eq!(s.statuses(id), ["used", "denied"]);
}

#[test]
fn two_calls_at_the_same_moment_use_an_item_once() {
    let s = Arc::new(setup());
    s.allowed(&["rm -rf ~/a"], &[1]);
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let s = s.clone();
            std::thread::spawn(move || used(s.redeem("rm -rf ~/a")))
        })
        .collect();
    let runs = calls.into_iter().map(|t| t.join().unwrap());
    assert_eq!(runs.filter(|used| *used).count(), 1);
}

#[test]
fn what_is_not_exact_or_hidden_makes_no_card() {
    let s = setup();
    for (command, error) in [
        ("rm -rf $DIR", BatchError::NotExact),
        ("rm -rf $(cat list)", BatchError::NotExact),
        ("rm ~/Downloads/*", BatchError::NotExact),
        ("rm ~/alt\u{202e}fdp.exe", BatchError::Hidden),
    ] {
        let (action, _) = mac(command);
        let risk = classify_mac_run("rm -rf ~/x");
        assert_eq!(
            s.try_create(vec![item((action, risk))]),
            Err(error),
            "{command:?}"
        );
    }
    let long = format!("rm -rf ~/{}", "a".repeat(MAX_CHARS));
    let risk = classify_mac_run("rm -rf ~/x");
    let (action, _) = mac(&long);
    assert_eq!(
        s.try_create(vec![item((action, risk))]),
        Err(BatchError::TooLong)
    );
    let mut why = item(mac("rm -rf ~/x"));
    why.why = Some("harm\u{2066}los");
    assert_eq!(s.try_create(vec![why]), Err(BatchError::Hidden));
    assert!(s.db.pending_approvals(None).is_empty(), "nothing is stored");
}

#[test]
fn money_screens_unreadable_commands_and_sends_with_files_are_never_collected() {
    let s = setup();
    let money = Risk::Ask {
        reason: RiskReason::Money,
        kind: "approve".into(),
        text: "Domain kaufen".into(),
        detail: None,
    };
    let approve = |risk: Risk| {
        item((
            Action::Approve {
                reason: RiskReason::Money,
                text: "x",
            },
            risk,
        ))
    };
    assert_eq!(
        s.try_create(vec![item(mac("rm -rf ~/x")), approve(money)]),
        Err(BatchError::Money)
    );
    for kind in [
        "mac_ui:loeschen",
        "mac_run:unklar",
        "login",
        "1password:a",
        "order:4",
    ] {
        let risk = Risk::Ask {
            reason: RiskReason::Delete,
            kind: kind.into(),
            text: "x".into(),
            detail: None,
        };
        assert_eq!(
            s.try_create(vec![approve(risk)]),
            Err(BatchError::Alone),
            "{kind}"
        );
    }
    for extra in ["attachments", "in_reply_to", "inReplyTo"] {
        let mut draft = json!({"channel": "email", "recipients": ["a@b.de"], "body": "Hi"});
        draft[extra] = json!([{"id": "a1"}]);
        let risk = crate::approvals::outbound("email", &["a@b.de".into()], &[], &[], "Hi");
        assert_eq!(
            s.try_create(vec![item((Action::Send { draft: &draft }, risk))]),
            Err(BatchError::Alone),
            "{extra}"
        );
    }
    assert_eq!(s.try_create(vec![]), Err(BatchError::Count));
    let many: Vec<String> = (0..11).map(|n| format!("rm -rf ~/{n}")).collect();
    assert_eq!(
        s.try_create(many.iter().map(|c| item(mac(c))).collect()),
        Err(BatchError::Count)
    );
    assert_eq!(
        s.try_create(vec![item(mac("rm ~/x")), item(mac("rm ~/x"))]),
        Err(BatchError::Duplicate)
    );
    assert_eq!(s.try_create(vec![item(mac("ls"))]), Err(BatchError::Free));
}

#[test]
fn a_pushed_file_is_bound_to_its_path_and_every_refusal_has_its_code() {
    let s = setup();
    let push = |path| {
        item((
            Action::Push { path },
            crate::approvals::mac_overwrite_card(path, true),
        ))
    };
    let id = s.create(vec![push("~/Liste.xlsx")]);
    let card = s.db.batch_card(id, &[]).unwrap().unwrap();
    assert_eq!(card["items"][0]["overwrite"], true);
    s.db.decide_batch(id, &Decision::Allow(&[1])).unwrap();
    let risk = crate::approvals::mac_overwrite_card("~/Liste.xlsx", true);
    let redeem = |path| {
        s.db.redeem_batch(&s.caller(), &Action::Push { path }, &risk)
            .unwrap()
    };
    assert_eq!(redeem("~/Anderes.xlsx"), Redeem::Gate);
    assert!(used(redeem("~/Liste.xlsx")));
    let refused = s.try_create(vec![push("~/a\u{200b}b")]).unwrap_err();
    assert_eq!(refused.code(), "batch_hidden");
    assert_eq!(BatchError::Money.code(), "batch_money");
    assert_eq!(BatchError::NotExact.code(), "batch_not_exact");
}

#[test]
fn a_ticked_item_is_no_yes_to_losing_the_old_version_unless_its_card_said_so() {
    let s = setup();
    let card = || crate::approvals::mac_overwrite_card("~/Liste.xlsx", true);
    let lost = crate::approvals::old_content_is_lost(card());
    let push = |path, risk| item((Action::Push { path }, risk));
    let id = s.create(vec![
        push("~/a.xlsx", card()),
        push("~/b.xlsx", lost.clone()),
    ]);
    s.db.decide_batch(id, &Decision::Allow(&[1, 2])).unwrap();
    let redeem = |path| {
        s.db.redeem_batch(&s.caller(), &Action::Push { path }, &lost)
            .unwrap()
    };
    assert_eq!(redeem("~/a.xlsx"), Redeem::Gate);
    assert!(used(redeem("~/b.xlsx")));
}

#[test]
fn a_refused_reason_is_refused_for_the_whole_request() {
    let s = setup();
    s.allowed(&["rm -rf ~/a", "npm publish"], &[2]);
    assert_eq!(
        s.db.batch_denied_reasons(&s.bot, s.since).unwrap(),
        [RiskReason::Delete]
    );
    // Slightly different is not the item: the gate decides, and it must ask for this reason.
    assert_eq!(s.redeem("rm -r ~/a"), Redeem::Gate);
    // The next request starts clean.
    assert!(
        s.db.batch_denied_reasons(&s.bot, now() + 1)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn answers_give_nothing_free() {
    let s = setup();
    let questions = [json!({"kind": "question", "question": "Alles löschen?", "options": []})];
    let created =
        s.db.create_batch(
            &NewBatch {
                bot_id: &s.bot,
                origin: "user",
                turn: TURN,
                order_id: Some(ORDER),
                request_since: 0,
                items: vec![item(mac("rm -rf ~/a"))],
                questions: &questions,
            },
            &str::to_owned,
        )
        .unwrap();
    // "Nichts erlauben" with the question answered "Ja": the decision knows items only.
    assert_eq!(
        s.db.decide_batch(created.approval_id, &Decision::Allow(&[]))
            .unwrap(),
        Some("denied")
    );
    assert_eq!(
        s.redeem("rm -rf ~/a"),
        Redeem::Denied {
            approval_id: created.approval_id
        }
    );
}

#[test]
fn another_turn_than_the_one_of_the_card_uses_nothing() {
    let s = setup();
    s.allowed(&["rm -rf ~/a"], &[1]);
    // A routine that runs later: another turn, another order.
    let routine = Caller {
        turn: 90,
        order_id: Some(90),
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&routine, "rm -rf ~/a"), Redeem::Gate);
    let no_order = Caller {
        turn: 90,
        order_id: None,
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&no_order, "rm -rf ~/a"), Redeem::Gate);
    // Another Orbi has no such item at all.
    let other = Caller {
        bot_id: "somebody",
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&other, "rm -rf ~/a"), Redeem::Gate);
    // A follow-up turn of the same order does.
    let followup = Caller {
        turn: 91,
        ..s.caller()
    };
    assert!(used(s.redeem_as(&followup, "rm -rf ~/a")));
}

#[test]
fn the_event_turn_of_a_late_decision_belongs_to_the_card() {
    let s = setup();
    let id = s.allowed(&["rm -rf ~/a"], &[1]);
    let event = Caller {
        turn: 77,
        order_id: Some(77),
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&event, "rm -rf ~/a"), Redeem::Gate);
    s.db.set_batch_event(id, 77).unwrap();
    assert!(used(s.redeem_as(&event, "rm -rf ~/a")));
}

#[test]
fn a_new_message_and_twelve_hours_end_what_was_allowed() {
    let s = setup();
    let id = s.allowed(&["rm -rf ~/a"], &[1]);
    let wrote_again = Caller {
        request_since: now() + 1,
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&wrote_again, "rm -rf ~/a"), Redeem::Gate);
    let next_day = Caller {
        now: now() + VALID_MS + 1000,
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&next_day, "rm -rf ~/a"), Redeem::Gate);
    assert!(s.db.end_dead_batch_items(now()).unwrap().is_empty());
    assert_eq!(
        s.db.end_dead_batch_items(now() + VALID_MS + 1000).unwrap(),
        [id]
    );
    assert_eq!(s.statuses(id), ["ended"]);
    assert_eq!(s.redeem("rm -rf ~/a"), Redeem::Gate);
}

#[test]
fn stop_ends_unused_items_and_a_closed_card_answers_nothing() {
    let s = setup();
    let id = s.allowed(&["rm -rf ~/a", "rm -rf ~/b"], &[1, 2]);
    assert!(used(s.redeem("rm -rf ~/a")));
    assert_eq!(s.db.end_batch_items(&s.bot).unwrap(), [id]);
    assert_eq!(s.statuses(id), ["used", "ended"]);
    assert_eq!(s.redeem("rm -rf ~/b"), Redeem::Gate);

    let open = s.create(vec![item(mac("rm -rf ~/c"))]);
    assert_eq!(
        s.redeem("rm -rf ~/c"),
        Redeem::Waiting { approval_id: open }
    );
    // A new message closes the card the way every card is closed.
    assert!(s.db.decide_approval(open, "closed").unwrap());
    assert_eq!(s.redeem("rm -rf ~/c"), Redeem::Gate);
    assert_eq!(s.db.decide_batch(open, &Decision::Allow(&[1])), Ok(None));
    assert_eq!(s.db.end_dead_batch_items(now()).unwrap(), [open]);
}

#[test]
fn a_card_allowed_the_old_way_allows_no_item() {
    let s = setup();
    let id = s.create(vec![item(mac("rm -rf ~/a"))]);
    assert!(s.db.decide_approval(id, "allowed").unwrap());
    assert_eq!(s.redeem("rm -rf ~/a"), Redeem::Gate);
}

#[test]
fn a_second_decision_and_an_unknown_item_change_nothing() {
    let s = setup();
    let id = s.create(vec![item(mac("rm -rf ~/a")), item(mac("rm -rf ~/b"))]);
    assert_eq!(
        s.db.decide_batch(id, &Decision::Allow(&[1, 7])),
        Err(BatchError::NoSuchItem)
    );
    assert_eq!(s.statuses(id), ["pending", "pending"]);
    assert_eq!(s.db.approval(id).unwrap().status, "pending");
    assert_eq!(
        s.db.decide_batch(id, &Decision::Allow(&[2, 2])),
        Ok(Some("allowed"))
    );
    assert_eq!(s.statuses(id), ["denied", "allowed"]);
    assert_eq!(s.db.decide_batch(id, &Decision::Allow(&[1])), Ok(None));
    assert_eq!(s.db.decide_batch(id, &Decision::Deny), Ok(None));
    assert_eq!(s.statuses(id), ["denied", "allowed"]);
}

#[test]
fn a_rule_made_after_the_click_and_a_worse_risk_ask_again() {
    let s = setup();
    s.allowed(&["rm -rf ~/a"], &[1]);
    let ruled = Caller {
        ask_rule_at: Some(now() + 1000),
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&ruled, "rm -rf ~/a"), Redeem::Gate);
    // The same command judged worse now than when the card was made.
    let (action, risk) = mac("rm -rf ~/a");
    let money = crate::approvals::merge([
        risk.clone(),
        classify_tool("Bash", &json!({"command": "stripe --live charges create"})),
    ]);
    let overwrite = crate::approvals::merge([
        risk.clone(),
        crate::approvals::mac_overwrite_card("rm -rf ~/a", true),
    ]);
    let published = crate::approvals::merge([
        risk.clone(),
        classify_tool("Bash", &json!({"command": "npm publish"})),
    ]);
    for worse in [money, overwrite, published] {
        assert_eq!(
            s.db.redeem_batch(&s.caller(), &action, &worse).unwrap(),
            Redeem::Gate,
            "{worse:?}"
        );
    }
    // A rule from before the click was on the card.
    let older = Caller {
        ask_rule_at: Some(0),
        ..s.caller()
    };
    assert!(used(s.redeem_as(&older, "rm -rf ~/a")));
}

#[test]
fn a_waived_item_holds_without_a_card_while_mode_and_rules_stay() {
    let s = setup();
    let waived = |command| NewItem {
        waived_by: Some("auto"),
        ..item(mac(command))
    };
    let created = s.try_create(vec![waived("rm -rf ~/a")]).unwrap();
    assert!(!created.pending);
    assert!(s.db.pending_approvals(None).is_empty());
    assert!(s.db.batch_card(created.approval_id, &[]).unwrap().is_none());
    let asking = Caller {
        mode: "ask",
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&asking, "rm -rf ~/a"), Redeem::Gate);
    let ruled = Caller {
        ask_rule_at: Some(0),
        ..s.caller()
    };
    assert_eq!(s.redeem_as(&ruled, "rm -rf ~/a"), Redeem::Gate);
    assert!(used(s.redeem("rm -rf ~/a")));
    // What the user then refuses also stops what had been waived.
    s.create(vec![waived("rm -rf ~/b"), item(mac("rm -rf ~/c"))]);
    let card = s.db.pending_approvals(None)[0].id;
    s.db.decide_batch(card, &Decision::Deny).unwrap();
    assert_eq!(s.redeem("rm -rf ~/b"), Redeem::Gate);
}

#[test]
fn an_item_that_surely_did_not_run_can_run_later() {
    let s = setup();
    s.allowed(&["rm -rf ~/a"], &[1]);
    let Redeem::Use { item_id, .. } = s.redeem("rm -rf ~/a") else {
        panic!("not used");
    };
    s.db.give_back_batch_item(item_id).unwrap();
    assert!(used(s.redeem("rm -rf ~/a")));
    assert_eq!(s.redeem("rm -rf ~/a"), Redeem::Gate);
}

#[test]
fn the_same_list_keeps_its_card_and_another_one_replaces_it() {
    let s = setup();
    let first = s.try_create(vec![item(mac("rm -rf ~/a"))]).unwrap();
    let again = s.try_create(vec![item(mac("rm -rf ~/a"))]).unwrap();
    assert!(again.reused && again.approval_id == first.approval_id);
    let other = s.try_create(vec![item(mac("rm -rf ~/b"))]).unwrap();
    assert_eq!(other.superseded, [first.approval_id]);
}

#[test]
fn the_same_list_after_the_decision_brings_the_result_not_a_second_card() {
    let s = setup();
    let list = || vec![item(mac("rm -rf ~/a")), item(mac("rm -rf ~/b"))];
    let first = s.allowed(&["rm -rf ~/a", "rm -rf ~/b"], &[1]);
    let again = s.try_create(list()).unwrap();
    assert_eq!(again.approval_id, first);
    assert!(again.reused && !again.pending);
    // The refused one stays refused, also once the allowed one is used up.
    assert!(used(s.redeem("rm -rf ~/a")));
    assert_eq!(s.try_create(list()).unwrap().approval_id, first);
    // Everything used and nothing refused: the same command anew is a new question.
    let one = || vec![item(mac("rm -rf ~/c"))];
    let second = s.allowed(&["rm -rf ~/c"], &[1]);
    assert!(used(s.redeem("rm -rf ~/c")));
    let new = s.try_create(one()).unwrap();
    assert!(new.pending && new.approval_id != second);
}

#[test]
fn the_card_names_the_recipient_hides_vault_values_and_takes_the_worst_reason() {
    let s = setup();
    let draft = json!({"channel": "email", "recipients": ["a@b.de"], "subject": "Passwort",
                       "body": "Das ist hunter2"});
    let risk = crate::approvals::outbound("email", &["a@b.de".into()], &[], &[], "x");
    let id = s.create(vec![
        item((Action::Send { draft: &draft }, risk)),
        item(mac("rm -rf ~/a")),
    ]);
    let a = s.db.approval(id).unwrap();
    assert_eq!((a.kind.as_str(), a.reason.as_str()), ("batch", "loeschen"));
    assert_eq!((a.text.as_str(), a.expires_at), ("2 Freigaben", None));
    let card = s.db.batch_card(id, &[]).unwrap().unwrap();
    assert_eq!(
        card["items"][0]["text"],
        "Sendet per E-Mail an a@b.de: Passwort"
    );
    let detail = card["items"][0]["detail"].as_str().unwrap();
    assert!(detail.contains("An: a@b.de") && detail.ends_with("Das ist ***"));
    let mut shown = card.clone();
    shown["name"] = json!("Toni");
    s.db.decide_batch(id, &Decision::Allow(&[2])).unwrap();
    s.db.refresh_batch_card(id, &mut shown).unwrap();
    assert_eq!(shown["status"], "allowed");
    assert_eq!(shown["items"][0]["status"], "denied");
    assert_eq!(shown["name"], "Toni");
}

#[test]
fn allowed_items_survive_a_restart_and_the_migration_runs_twice() {
    let dir = std::env::temp_dir().join(format!("orbit-batch-{}", crate::short_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    let (bot, since) = {
        let s = setup_in(&path);
        s.allowed(&["rm -rf ~/a", "rm -rf ~/b"], &[1, 2]);
        assert!(used(s.redeem("rm -rf ~/a")));
        (s.bot.clone(), s.since)
    };
    let s = Setup {
        db: Db::open(&path).unwrap(),
        bot,
        since,
    };
    migrate(&s.db.conn()).unwrap();
    assert_eq!(s.redeem("rm -rf ~/a"), Redeem::Gate, "used stays used");
    assert!(used(s.redeem("rm -rf ~/b")));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_batch_card_never_opens_its_reason_for_the_rest_of_the_request() {
    let s = setup();
    s.allowed(&["rm ~/a"], &[1]);
    assert!(!s.db.allowed_since(&s.bot, "loeschen", s.since));
}

#[tokio::test]
async fn only_the_click_on_the_items_allows_a_batch_card() {
    let app = crate::runner::test_app();
    let bot = app.db.create_bot("Toni", None, "claude", None, None, true);
    let created = app
        .db
        .create_batch(
            &NewBatch {
                bot_id: &bot.id,
                origin: "user",
                turn: TURN,
                order_id: Some(ORDER),
                request_since: 0,
                items: vec![item(mac("rm ~/a"))],
                questions: &[],
            },
            &str::to_owned,
        )
        .unwrap();
    assert!(
        app.decide(created.approval_id, "allowed")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        app.db.approval(created.approval_id).unwrap().status,
        "pending"
    );
}

#[tokio::test]
async fn the_route_refuses_an_allow_that_names_no_items() {
    let app = crate::runner::test_app();
    let bot = app.db.create_bot("Toni", None, "claude", None, None, true);
    let created = app
        .db
        .create_batch(
            &NewBatch {
                bot_id: &bot.id,
                origin: "user",
                turn: TURN,
                order_id: Some(ORDER),
                request_since: 0,
                items: vec![item(mac("rm ~/a"))],
                questions: &[],
            },
            &str::to_owned,
        )
        .unwrap();
    let click = |body: serde_json::Value| {
        crate::decide_approval(
            axum::extract::State(app.clone()),
            axum::extract::Path(created.approval_id),
            axum::Json(body),
        )
    };
    let error = click(serde_json::json!({"decision": "allow"}))
        .await
        .unwrap_err();
    assert_eq!(error.code, "batch_items_required");
    assert!(
        click(serde_json::json!({"decision": "always"}))
            .await
            .is_err()
    );
    assert_eq!(
        app.db.approval(created.approval_id).unwrap().status,
        "pending"
    );
}

fn card_of(s: &Setup, action: Action, risk: Risk) -> Value {
    let id = s.create(vec![item((action, risk))]);
    s.db.batch_card(id, &[]).unwrap().unwrap()["items"][0].clone()
}

#[test]
fn the_line_names_the_channel_every_recipient_and_a_public_post() {
    let s = setup();
    let draft = json!({"channel": "email", "recipients": ["chef@firma.de"], "cc": ["c@firma.de"],
                       "bcc": ["fremd@evil.example"], "subject": "Bericht", "body": "Text"});
    let risk = crate::approvals::outbound("email", &["chef@firma.de".into()], &[], &[], "x");
    let line = card_of(&s, Action::Send { draft: &draft }, risk)["text"].to_string();
    for part in [
        "E-Mail",
        "chef@firma.de",
        "Cc c@firma.de",
        "Bcc fremd@evil.example",
        "Bericht",
    ] {
        assert!(line.contains(part), "{part}: {line}");
    }
    let draft = json!({"channel": "x", "recipients": ["timeline"], "body": "Neu!",
                       "delivery": {"plugin": "composio", "tool": "TWITTER_CREATE_TWEET",
                                    "arguments": {}, "argumentMap": {}}});
    let risk = classify_tool(
        "mcp__composio__TWITTER_CREATE_TWEET",
        &json!({"text": "Neu!"}),
    );
    let line = card_of(&s, Action::Send { draft: &draft }, risk)["text"].to_string();
    assert!(
        line.contains("Veröffentlicht") && line.contains("TWITTER_CREATE_TWEET"),
        "{line}"
    );
}

#[test]
fn a_plugin_line_names_tool_and_target_or_there_is_no_card() {
    let s = setup();
    let tool = "GITHUB_DELETE_A_REPOSITORY";
    let risk = |args: &Value| classify_tool(&format!("mcp__composio__{tool}"), args);
    let args = json!({"owner": "acme", "repo": "shop"});
    fn action<'a>(arguments: &'a Value) -> Action<'a> {
        Action::Plugin {
            tool: "GITHUB_DELETE_A_REPOSITORY",
            account: None,
            arguments,
        }
    }
    let line = card_of(&s, action(&args), risk(&args))["text"].to_string();
    for part in ["Github delete a repository", "owner: acme", "repo: shop"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    for unnamed in [json!({}), json!({"filter": {"all": true}})] {
        let got = s.try_create(vec![item((action(&unnamed), risk(&unnamed)))]);
        assert_eq!(got.unwrap_err(), BatchError::Alone, "{unnamed}");
    }
}

#[test]
fn folder_is_a_field_of_its_own_and_no_text_can_fake_it() {
    let s = setup();
    let command = "rm -rf Fotos\n\nOrdner: ~/Downloads";
    let shown = card_of(
        &s,
        Action::Mac { command, cwd: None },
        classify_mac_run(command),
    );
    assert_eq!(shown["folder"], "~");
    let shown = card_of(
        &s,
        Action::Shell {
            command: "rm -rf old",
            cwd: Some("/w"),
        },
        classify_tool("Bash", &json!({"command": "rm -rf old"})),
    );
    assert_eq!(
        (&shown["folder"], &shown["detail"]),
        (&json!("/w"), &json!("rm -rf old"))
    );
}

#[test]
fn joiners_and_hard_spaces_stay_out_of_addresses_and_commands() {
    let s = setup();
    let send = |to: &str, body: &str| {
        let draft = json!({"channel": "email", "recipients": [to], "body": body});
        let risk = crate::approvals::outbound("email", &[to.into()], &[], &[], body);
        s.try_create(vec![item((Action::Send { draft: &draft }, risk))])
    };
    assert_eq!(
        send("a\u{200d}@b.de", "Hallo").unwrap_err(),
        BatchError::Hidden
    );
    assert!(send("a@b.de", "👨\u{200d}👩 Grüße").is_ok());
    let hard = s.try_create(vec![item(mac("rm -rf old\u{a0}a"))]);
    assert_eq!(hard.unwrap_err(), BatchError::Hidden);
    let push = Action::Push { path: "~/a\u{a0}b" };
    let got = s.try_create(vec![item((push, classify_mac_run("rm -rf ~/a")))]);
    assert_eq!(got.unwrap_err(), BatchError::Hidden);
}

#[test]
fn an_item_given_back_after_a_stop_is_ended() {
    let s = setup();
    let id = s.allowed(&["rm -rf ~/a"], &[1]);
    let Redeem::Use { item_id, .. } = s.redeem("rm -rf ~/a") else {
        panic!("not used")
    };
    s.db.end_batch_items(&s.bot).unwrap();
    s.db.give_back_batch_item(item_id).unwrap();
    assert_eq!(s.statuses(id), ["ended"]);
}

#[test]
fn a_hard_space_at_an_edge_is_another_command_and_no_folder() {
    let db = setup().db;
    let shell = |command, cwd| Action::Shell { command, cwd };
    let digest = |command| db.batch_digest(&shell(command, Some("/w"))).unwrap();
    assert_ne!(digest("rm -rf ~/a\u{a0}"), digest("rm -rf ~/a"));
    assert_ne!(
        digest("# warum: alt\nrm -rf ~/a\u{a0}"),
        digest("rm -rf ~/a")
    );
    assert_eq!(digest(" rm -rf ~/a\n"), digest("rm -rf ~/a"));
    let risk = crate::approvals::classify_tool("Bash", &json!({"command": "rm -rf old"}));
    let folder = shell("rm -rf old", Some("/w\u{a0}"));
    assert_eq!(folder.check(&risk), Err(BatchError::Hidden));
}

/// A card the user decided stays decided in the chat, also after the next message took the
/// unused actions back (user test: "Nicht mehr gültig" instead of "Erlaubt").
#[test]
fn a_decided_card_still_reads_as_decided_after_the_next_message() {
    let s = setup();
    let worded = |text| {
        item((
            Action::Approve {
                reason: RiskReason::Permanent,
                text,
            },
            Risk::Ask {
                reason: RiskReason::Permanent,
                kind: "approve".into(),
                text: text.into(),
                detail: None,
            },
        ))
    };
    let id = s.create(vec![
        worded("Das alte Konto schließen"),
        worded("Die Sicherung verwerfen"),
    ]);
    s.db.decide_batch(id, &Decision::Allow(&[1]))
        .unwrap()
        .expect("an open card");
    // The card in the chat, written when it was decided and again when the items end.
    let mut card = s.db.batch_card(id, &[]).unwrap().unwrap();
    s.db.end_batch_items(&s.bot).unwrap();
    s.db.refresh_batch_card(id, &mut card).unwrap();
    let shown: Vec<&str> = card["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["status"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["allowed", "denied"]);
    // Only the card: the yes itself is taken back as before.
    assert_eq!(s.statuses(id), ["ended", "denied"]);

    // An action nobody decided on is over.
    let open = s.create(vec![item(mac("rm -rf ~/c"))]);
    let mut card = s.db.batch_card(open, &[]).unwrap().unwrap();
    s.db.end_batch_items(&s.bot).unwrap();
    s.db.refresh_batch_card(open, &mut card).unwrap();
    assert_eq!(card["items"][0]["status"], "ended");
}
