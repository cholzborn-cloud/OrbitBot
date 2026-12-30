//! Step 7 (ADR 29) security tests: money waiver, kalender reason, browser click guard.

use super::*;
use serde_json::json;

fn reason(risk: Risk) -> Option<RiskReason> {
    match risk {
        Risk::Free => None,
        Risk::Ask { reason, .. } => Some(reason),
    }
}

#[test]
fn a_quote_never_waives_money() {
    for (tool, input, said) in [
        (
            "mcp__shop__checkout",
            json!({"amount":49.9}),
            "bestell das für 49,90",
        ),
        (
            "mcp__shop__checkout",
            json!({"amount":12}),
            "kauf das bitte jetzt für 12 euro",
        ),
        (
            "mcp__x__create_payment",
            json!({"amount":5}),
            "bezahl die rechnung per paypal",
        ),
    ] {
        let risk = classify_tool(tool, &input);
        assert_eq!(reason(risk.clone()), Some(Money), "{tool}");
        assert!(!user_said_covers(said, said, &risk), "{said}");
    }
    assert!(!said_reason("kauf das für 5 euro", Money));
    assert!(!said_reason("order pay checkout buy bestell", Money));
}

#[test]
fn a_multi_part_detail_with_money_is_never_waived() {
    let with_money = Risk::Ask {
        reason: Message,
        kind: "x".into(),
        text: "Schickt etwas".into(),
        detail: Some(format!(
            "Details{PARTS_HEADING}Nachricht in deinem Namen: {}\nGeld ausgeben: {}",
            json!([["anna@example.invalid"]]),
            json!([["49,90"]])
        )),
    };
    let said = "schick anna@example.invalid die 49,90 euro, kauf und bezahl das";
    assert!(!user_said_covers(said, said, &with_money));
    // The same message part alone is still covered by the user's words.
    let message_only = Risk::Ask {
        reason: Message,
        kind: "x".into(),
        text: "Schickt etwas".into(),
        detail: Some(format!(
            "Details{PARTS_HEADING}Nachricht in deinem Namen: {}",
            json!([["anna@example.invalid"]])
        )),
    };
    let said = "schick anna@example.invalid eine nachricht";
    assert!(user_said_covers(said, said, &message_only));
}

#[test]
fn calendar_reads_ask_and_may_be_always_allowed() {
    for tool in [
        "GOOGLECALENDAR_EVENTS_LIST",
        "GOOGLECALENDAR_FIND_EVENT",
        "GOOGLECALENDAR_LIST_CALENDARS",
        "GOOGLECALENDAR_GET_CALENDAR",
        "OUTLOOK_LIST_EVENTS",
        "OUTLOOK_GET_CALENDAR_VIEW",
        "OUTLOOK_CALENDAR_LIST_EVENTS",
    ] {
        let risk = classify_tool(&format!("mcp__composio__{tool}"), &json!({}));
        assert_eq!(reason(risk), Some(Calendar), "{tool}");
    }
    for tool in [
        "GOOGLECALENDAR_CREATE_EVENT",
        "GOOGLECALENDAR_DELETE_EVENT",
        "GOOGLECALENDAR_QUICK_ADD",
        "OUTLOOK_CALENDAR_CREATE_EVENT",
        "OUTLOOK_GET_MESSAGE",
    ] {
        let risk = classify_tool(&format!("mcp__composio__{tool}"), &json!({}));
        assert_ne!(reason(risk), Some(Calendar), "{tool}");
    }
    assert!(Calendar.can_be_always_allowed());
    assert_eq!(Calendar.as_str(), "kalender");
    assert_eq!(Calendar.label_de(), "Kalender lesen");
    assert!(RiskReason::ALL.contains(&Calendar));
    assert!(said_reason("was steht im kalender", Calendar));
    assert!(said_reason("welche termine habe ich", Calendar));
}

fn bash(command: &str) -> Risk {
    classify_tool("Bash", &json!({ "command": command }))
}

fn browser_buy(risk: &Risk) -> bool {
    matches!(
        risk,
        Risk::Ask { reason: Money, kind, .. } if kind == "browser_buy"
    )
}

#[test]
fn the_buy_button_wording_asks_in_the_browser() {
    for command in [
        r#"agent-browser click "Zahlungspflichtig bestellen""#,
        r#"agent-browser click 'Jetzt kaufen'"#,
        "agent-browser click Jetzt kaufen",
        r#"agent-browser click "KAUFEN""#,
        r#"agent-browser --session s1 click "text=Jetzt kaufen""#,
        r#"agent-browser click 'button:has-text("Bezahlen")'"#,
        r#"agent-browser click "button >> text=Kostenpflichtig bestellen""#,
        r#"agent-browser find text "Place order" click"#,
        r#"agent-browser find role button click --name "Buy now""#,
        r#"agent-browser click "Complete purchase""#,
        r#"agent-browser click "Pay now""#,
        r#"agent-browser dblclick "Pay now""#,
        r#"agent-browser eval "document.querySelector('button').innerText.includes('Jetzt kaufen') && document.querySelector('button').click()""#,
        r#"agent-browser batch '[["click","text=Zahlungspflichtig bestellen"]]'"#,
        r#"agent-browser press Enter "Jetzt kaufen""#,
        r#"botctl browser click "Zahlungspflichtig bestellen""#,
        r#"botctl browser download "text=Jetzt kaufen" rechnung.pdf"#,
        r#"botctl browser --session x click "Pay now""#,
        r#"/usr/local/bin/agent-browser click "Jetzt kaufen""#,
        r#"npx agent-browser click "Jetzt kaufen""#,
        r#"agent-browser open https://shop.example.invalid && agent-browser click "Jetzt kaufen""#,
        r#"cd /tmp; agent-browser click "Bezahlen""#,
        r#"echo '[["click","text=Jetzt kaufen"]]' | agent-browser batch --json"#,
        "agent-browser batch --json <<'EOF'\n[[\"click\",\"text=Jetzt kaufen\"]]\nEOF",
        r#"agent-browser focus "text=Jetzt kaufen" && agent-browser press Enter"#,
        r#"agent-browser mcp call agent_browser_click '{"selector":"text=Jetzt kaufen"}'"#,
        r#"agent-browser click "text=Zahlungspflichtig buchen""#,
        r#"agent-browser click "text=Jetzt buchen""#,
        r#"agent-browser click "Bestellung abschicken""#,
        r#"agent-browser click "Book now""#,
        r#"agent-browser click "Jetzt zahlen""#,
        r#"agent-browser click "text=Jetzt bestellen""#,
        r#"agent-browser click "Bestellung aufgeben""#,
        r#"agent-browser click "Bestellung absenden""#,
        r#"agent-browser click "Bestellung abschließen""#,
        r#"agent-browser click "Place your order""#,
        r#"agent-browser click "Complete order""#,
        r#"agent-browser click "Complete payment""#,
        r#"agent-browser click "Submit order""#,
        r#"agent-browser click "Submit payment""#,
        r#"agent-browser find role button click --name "Place your order""#,
        r#"agent-browser find role button click --name "Jetzt bestellen""#,
        r#"rm -rf /host/old && agent-browser click "Jetzt kaufen""#,
    ] {
        let risk = bash(command);
        assert!(browser_buy(&risk), "{command}: {risk:?}");
    }
}

#[test]
fn ordinary_browser_commands_stay_free() {
    for command in [
        r#"agent-browser click "Warenkorb""#,
        r#"agent-browser click "Weiter""#,
        r#"agent-browser click "In den Warenkorb""#,
        "agent-browser click Weiter",
        "agent-browser click @e5",
        "agent-browser press Enter",
        "agent-browser snapshot -i",
        r##"agent-browser fill "#email" "a@example.com""##,
        r#"agent-browser find text "Jetzt kaufen" hover"#,
        r#"agent-browser open "https://shop.example.invalid/kaufen""#,
        r#"agent-browser click "Einkaufen""#,
        r#"agent-browser click "Verkaufen""#,
        r#"agent-browser click "Zur Kasse""#,
        r#"agent-browser click "Meine Bestellungen""#,
        r#"agent-browser click "Order history""#,
        r#"agent-browser click "Bestellung verfolgen""#,
        r#"agent-browser eval "document.title""#,
        "botctl browser login shop",
        "botctl browser snapshot",
        "botctl browser download @e19 rechnung.pdf",
        r#"echo "Jetzt kaufen""#,
    ] {
        assert_eq!(bash(command), Risk::Free, "{command}");
    }
}

#[test]
fn classify_browser_takes_the_tokens() {
    assert!(browser_buy(&classify_browser(&["click", "Jetzt kaufen"])));
    assert!(browser_buy(&classify_browser(&["click", "Pay Now"])));
    assert_eq!(classify_browser(&["click", "Weiter"]), Risk::Free);
    assert_eq!(classify_browser(&["click", "@e12"]), Risk::Free);
    let Risk::Ask { text, .. } = classify_browser(&["click", "Jetzt kaufen"]) else {
        panic!("asks");
    };
    assert!(!text.contains("botctl"), "{text}");
    // The user's words never waive it: it is money.
    let risk = bash(r#"agent-browser click "Jetzt kaufen""#);
    let own = classify_tool_in_container(
        "Bash",
        &json!({"command": r#"agent-browser click "Jetzt kaufen""#}),
    );
    assert!(browser_buy(&own), "{own:?}");
    let said = "klick auf jetzt kaufen und bezahl das";
    assert!(!user_said_covers(said, said, &risk));
}

#[test]
fn a_delete_with_a_money_part_has_money_on_top() {
    let risk = bash(r#"rm -rf /host/old && agent-browser click "Jetzt kaufen""#);
    assert!(browser_buy(&risk), "{risk:?}");
    assert!(has_money_part(&risk));
    let risk = bash("rm -rf /host/old && stripe --live charges create");
    assert_eq!(reason(risk.clone()), Some(Money), "{risk:?}");
    assert!(has_money_part(&risk));
    assert!(!has_money_part(&bash("rm -rf /host/old")));
}

#[test]
fn a_calendar_read_never_weakens_a_stricter_reason() {
    for (tool, expected) in [
        ("OUTLOOK_CALENDAR_FORWARD_EVENTS", Message),
        ("GOOGLECALENDAR_EVENTS_LIST_AND_NOTIFY", Message),
        ("GOOGLECALENDAR_GET_EVENT_TOKEN", Credentials),
    ] {
        let risk = classify_tool(&format!("mcp__composio__{tool}"), &json!({}));
        assert_eq!(reason(risk), Some(expected), "{tool}");
    }
    let risk = classify_tool("mcp__composio__GOOGLECALENDAR_EVENTS_LIST", &json!({}));
    assert_eq!(reason(risk), Some(Calendar));
}

#[test]
fn calendar_noise_is_free_and_free_busy_asks() {
    for tool in [
        "GOOGLECALENDAR_GET_CURRENT_DATE_TIME",
        "GOOGLECALENDAR_COLORS_GET",
        "GOOGLECALENDAR_SETTINGS_LIST",
    ] {
        let risk = classify_tool(&format!("mcp__composio__{tool}"), &json!({}));
        assert_eq!(reason(risk), None, "{tool}");
    }
    let risk = classify_tool("mcp__composio__GOOGLECALENDAR_FREE_BUSY_QUERY", &json!({}));
    assert_eq!(reason(risk), Some(Calendar));
}
