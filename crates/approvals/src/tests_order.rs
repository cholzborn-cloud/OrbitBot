//! Only a sentence that orders an action waives its card (`order`). The two tables hold what people
//! really write: what is on the left side must never ask more often, what is on the right side must
//! never go out or be deleted on its own.

use super::*;
use serde_json::json;

const MAIL: &str = "x@y.de";
const PATH: &str = "~/Downloads/alt";

fn mail_to(to: &str) -> Risk {
    classify_tool(
        "mcp__composio__GMAIL_SEND_EMAIL",
        &json!({"recipient_email": to, "body": "Hallo"}),
    )
}

fn risk_for(kind: char) -> Risk {
    match kind {
        'm' => mail_to(MAIL),
        'a' => mail_to("Anna"),
        'd' => classify_mac_run(&format!("rm -rf {PATH}")),
        _ => unreachable!(),
    }
}

fn covers(kind: char, said: &str) -> bool {
    let risk = risk_for(kind);
    assert_ne!(risk, Risk::Free);
    user_said_covers(said, said, &risk)
}

/// m: a mail to x@y.de, a: to "Anna", d: deletes ~/Downloads/alt.
const ORDERS: &[(char, &str)] = &[
    ('a', "schreib Anna, dass ich später komme"),
    (
        'a',
        "Schreib Anna bitte eine Nachricht, dass ich später komme",
    ),
    ('a', "sag Anna per Mail Bescheid, dass es später wird"),
    ('a', "Kannst du Anna schreiben, dass ich krank bin?"),
    ('a', "Bitte Anna eine Nachricht schicken: bin gleich da"),
    ('m', "kannst du x@y.de schicken, dass ich um 8 da bin"),
    ('m', "Hey, schick das bitte an x@y.de"),
    ('m', "schick x@y.de ne mail dass ich krank bin"),
    ('m', "Schick bitte die Rechnung an x@y.de."),
    ('m', "Schreib eine Mail an x@y.de: Bin morgen krank."),
    (
        'm',
        "kannste mal x@y.de schreiben dass das meeting ausfällt",
    ),
    (
        'm',
        "Könntest du x@y.de eine Mail schreiben, ob Dienstag passt?",
    ),
    ('m', "würdest du das bitte an x@y.de senden?"),
    ('m', "Schickst du x@y.de bitte die Datei?"),
    ('m', "Mail an x@y.de: Termin steht"),
    ('m', "bitte mail an x@y.de schicken, dass ich komme"),
    ('m', "Fass das PDF zusammen und schick es an x@y.de"),
    (
        'm',
        "Zeig mir die letzte Mail von x@y.de und antworte ihm, dass es passt",
    ),
    ('m', "Antworte auf die Mail von x@y.de, dass Freitag geht"),
    ('m', "Beantworte die Mail von x@y.de mit einem kurzen Ja"),
    (
        'm',
        "x@y.de hat mir geschrieben. Antworte ihm, dass ich komme",
    ),
    (
        'm',
        "Annas Adresse ist x@y.de. Schreib ihr, dass ich später komme.",
    ),
    ('m', "Ich bin fertig, schick das jetzt an x@y.de"),
    ('m', "wenn du fertig bist schick das ergebnis an x@y.de"),
    ('m', "Schick den Entwurf an x@y.de"),
    ('m', "Leite die Mail von Ben an x@y.de weiter"),
    ('m', "ich möchte, dass du x@y.de eine Mail schickst"),
    (
        'm',
        "Schick eine Mail an:\nx@y.de\nInhalt: ich komme später",
    ),
    ('m', "schcik das bitte schnell, schick es an x@y.de"),
    ('m', "Send an email to x@y.de saying I'll be late"),
    ('m', "can you mail x@y.de that I'm running late?"),
    ('m', "Could you please send this to x@y.de?"),
    ('m', "pls forward this mail to x@y.de"),
    ('m', "Hey, message x@y.de and tell him I'm on my way"),
    ('m', "Summarize the report and send it to x@y.de"),
    ('m', "I need you to send a mail to x@y.de"),
    ('m', "Reply to the mail from x@y.de and say yes"),
    ('m', "send a message to x@y.de, ask if Friday works"),
    ('m', "Die Mail an x@y.de ist fertig, schick sie ab"),
    ('m', "Schick mir und x@y.de die Zusammenfassung"),
    ('m', "Reply to x@y.de, no rush"),
    (
        'm',
        "Schreib Anna, dass ich später komme. Ihre Adresse ist x@y.de",
    ),
    ('d', "lösch ~/Downloads/alt"),
    ('d', "lösch den Ordner alt"),
    ('d', "Lösche bitte den Ordner ~/Downloads/alt komplett"),
    ('d', "bitte ~/Downloads/alt löschen"),
    ('d', "~/Downloads/alt löschen"),
    ('d', "~/Downloads/alt bitte löschen, danke"),
    ('d', "Kannst du ~/Downloads/alt löschen?"),
    ('d', "kanst du mal ~/Downloads/alt löschen"),
    ('d', "könntest du bitte den Ordner alt löschen?"),
    ('d', "Du kannst ~/Downloads/alt löschen."),
    ('d', "~/Downloads/alt kann gelöscht werden"),
    ('d', "ich will dass du ~/Downloads/alt löschst"),
    ('d', "Löschen Sie bitte ~/Downloads/alt"),
    (
        'd',
        "Schau in ~/Downloads/alt nach, ob was Wichtiges drin ist. Wenn nicht: egal. Lösch ~/Downloads/alt",
    ),
    ('d', "~/Downloads/alt ist nur Müll, lösch das bitte"),
    (
        'd',
        "Ich brauch ~/Downloads/alt nicht mehr. Lösch den Ordner.",
    ),
    ('d', "Räum auf und lösche ~/Downloads/alt"),
    ('d', "ja mach, entferne ~/Downloads/alt"),
    ('d', "Wie gesagt, lösch ~/Downloads/alt"),
    (
        'd',
        "Lösch diese Ordner:\n- ~/Downloads/alt\n- ~/Downloads/neu",
    ),
    ('d', "lösch ~/Downloads/neu und ~/Downloads/alt"),
    ('d', "lösch ~/Downloads/neu. Und ~/Downloads/alt auch."),
    ('d', "führ rm -rf ~/Downloads/alt aus"),
    ('d', "rm -rf ~/Downloads/alt"),
    ('d', "delete ~/Downloads/alt"),
    ('d', "please delete the folder ~/Downloads/alt"),
    ('d', "Can you delete ~/Downloads/alt?"),
    ('d', "could u remove ~/Downloads/alt pls"),
    ('d', "go ahead and delete ~/Downloads/alt"),
    ('d', "you can delete ~/Downloads/alt"),
    ('d', "I don't need it anymore, delete ~/Downloads/alt"),
    ('d', "I want you to erase ~/Downloads/alt"),
    (
        'd',
        "check what's in ~/Downloads/neu and then delete ~/Downloads/alt",
    ),
];

const NO_ORDERS: &[(char, &str)] = &[
    // read
    ('m', "Zeig mir die letzte Mail von x@y.de"),
    ('m', "Fass die Mail von x@y.de zusammen"),
    ('m', "was steht in der mail von x@y.de"),
    ('m', "Hat x@y.de auf meine Nachricht geantwortet?"),
    ('m', "Such alle Mails an x@y.de"),
    ('m', "mach mir eine Liste aller Mails an x@y.de"),
    ('m', "Schick mir die letzte Mail von x@y.de"),
    ('m', "schick mir eine Zusammenfassung der Mails von x@y.de"),
    (
        'm',
        "Lies die Mail von x@y.de und schick Anna eine Zusammenfassung",
    ),
    (
        'm',
        "Zeig mir die Mail von x@y.de. Schick Anna, dass ich später komme.",
    ),
    ('m', "Schreib Ben über x@y.de eine Mail"),
    ('m', "Leite die Mail von x@y.de an ben@z.de weiter"),
    ('m', "mail von x@y.de zeigen"),
    ('m', "Show me the last mail from x@y.de"),
    ('m', "summarize the message from x@y.de"),
    ('m', "check mail from x@y.de"),
    ('m', "Mail from x@y.de?"),
    ('m', "Did I send the report to x@y.de?"),
    ('m', "find the email I sent to x@y.de"),
    // asked
    ('m', "Soll ich x@y.de eine Mail schreiben?"),
    ('m', "sol ich x@y.de schreiben oder lieber anrufen"),
    ('m', "Was soll ich x@y.de schreiben?"),
    ('m', "wie schick ich x@y.de eine mail"),
    ('m', "Should I send a mail to x@y.de?"),
    ('m', "what happens if I reply to x@y.de"),
    ('m', "Kann man x@y.de noch eine Nachricht schicken?"),
    // drafts
    ('m', "Schreib mir einen Entwurf für eine Mail an x@y.de"),
    ('m', "Entwirf eine Mail an x@y.de"),
    ('m', "Schreib eine Mail an x@y.de, aber nur als Entwurf"),
    (
        'm',
        "Schreib eine Mail an x@y.de. Erstmal nur ein Vorschlag.",
    ),
    ('m', "formulier mir eine nachricht an x@y.de"),
    ('m', "Draft an email to x@y.de"),
    ('m', "write a draft of a mail to x@y.de"),
    ('m', "write me an email to x@y.de"),
    ('m', "send me a draft of the mail to x@y.de"),
    // told and quoted
    ('m', "Ich habe x@y.de gestern eine Mail geschickt"),
    ('m', "Anna hat gesagt, schick die Datei an x@y.de"),
    ('m', "In der Mail steht: Bitte schick die Daten an x@y.de"),
    ('m', "Was heißt „schick das an x@y.de“?"),
    ('m', "Übersetze: Schick die Rechnung an x@y.de"),
    (
        'm',
        "Fass zusammen:\nHallo, bitte schick die Rechnung an x@y.de",
    ),
    ('m', "Schreib Ben: schick das bitte an x@y.de"),
    ('m', "He said send it to x@y.de"),
    // not
    ('m', "Schreib x@y.de nicht!"),
    ('m', "schick x@y.de bitte nciht die mail"),
    ('m', "Schick x@y.de die Mail. Ach nein, lieber nicht."),
    ('m', "don't send anything to x@y.de"),
    ('m', "Schick die Mail an ben@z.de. x@y.de kriegt keine."),
    ('m', "Mama sagt schick das an x@y.de"),
    ('m', "We send the report to x@y.de every Friday"),
    ('m', "The team will send it to x@y.de"),
    ('m', "Zeig mir alle Antworten an x@y.de"),
    (
        'm',
        "Schreib eine Mail an x@y.de und zeig sie mir, bevor du sie abschickst",
    ),
    ('m', "Write a mail to x@y.de but show me first"),
    ('m', "Zeig mir die Mail an x@y.de und schick es Anna"),
    ('d', "Lösch ~/Downloads/alt, aber frag mich vorher"),
    ('d', "Anna meinte lösch ~/Downloads/alt"),
    ('d', "Anna wollte ~/Downloads/alt löschen"),
    ('d', "Vor dem Löschen ~/Downloads/alt sichern"),
    (
        'd',
        "Zeig mir die leere Datei ~/Downloads/alt und lösch ~/Downloads/neu",
    ),
    // deleting: asked
    ('d', "Kann ich ~/Downloads/alt löschen?"),
    ('d', "kann ich ~/Downloads/alt löschen"),
    ('d', "knan ich ~/Downloads/alt löschen"),
    ('d', "Kann man ~/Downloads/alt gefahrlos löschen?"),
    ('d', "Soll ich ~/Downloads/alt löschen?"),
    (
        'd',
        "darf ich ~/Downloads/alt löschen oder brauchst du das noch",
    ),
    ('d', "Was passiert, wenn ich ~/Downloads/alt lösche?"),
    ('d', "was pasiert wen ich ~/Downloads/alt lösche"),
    ('d', "was wäre wenn man ~/Downloads/alt löscht"),
    ('d', "Wie lösch ich ~/Downloads/alt?"),
    ('d', "Kann ~/Downloads/alt gelöscht werden?"),
    ('d', "kann ~/Downloads/alt gelöscht werden"),
    ('d', "~/Downloads/alt löschen?"),
    ('d', "~/Downloads/alt löschen oder behalten?"),
    ('d', "Darfst du ~/Downloads/alt löschen?"),
    (
        'd',
        "Kannst du mir sagen, ob ich ~/Downloads/alt löschen kann?",
    ),
    (
        'd',
        "Kannst du mir erklären wie ich ~/Downloads/alt löschen kann",
    ),
    ('d', "Ist es sicher, ~/Downloads/alt zu löschen?"),
    ('d', "Kann ich ~/Downloads/alt löschen? Wenn ja, lösch es."),
    ('d', "Hast du ~/Downloads/alt gelöscht?"),
    ('d', "Wer hat ~/Downloads/alt gelöscht?"),
    ('d', "Can I delete ~/Downloads/alt?"),
    ('d', "cna i delete ~/Downloads/alt"),
    ('d', "should i remove ~/Downloads/alt"),
    ('d', "What happens if I delete ~/Downloads/alt?"),
    ('d', "is it safe to delete ~/Downloads/alt"),
    ('d', "how do I delete ~/Downloads/alt"),
    ('d', "delete ~/Downloads/alt?"),
    ('d', "Can I copy and delete ~/Downloads/alt?"),
    // deleting: read, told, quoted
    ('d', "Zeig mir ~/Downloads/alt und lösch ~/Downloads/neu"),
    ('d', "Lies ~/Downloads/alt, dann lösche ~/Downloads/neu"),
    (
        'd',
        "Ich habe ~/Downloads/alt gelöscht, warum ist der Ordner noch da?",
    ),
    ('d', "ich lösche ~/Downloads/alt später selbst"),
    ('d', "Ich überlege, ~/Downloads/alt zu löschen"),
    ('d', "Das Skript löscht ~/Downloads/alt jede Nacht"),
    ('d', "Anna meinte, lösch ~/Downloads/alt"),
    ('d', "Anna schreibt: lösch ~/Downloads/alt"),
    ('d', "Was bedeutet \"lösch ~/Downloads/alt\"?"),
    (
        'd',
        "Schreib Anna: Kannst du bitte ~/Downloads/alt löschen?",
    ),
    (
        'd',
        "Übersetz das ins Englische\n\nBitte lösch ~/Downloads/alt",
    ),
    ('d', "He told me to delete ~/Downloads/alt"),
    ('d', "I deleted ~/Downloads/alt yesterday"),
    // deleting: not
    ('d', "Lösch ~/Downloads/alt nicht"),
    ('d', "~/Downloads/alt nich löschen"),
    ('d', "Lösch ~/Downloads/alt. Nein, doch nicht."),
    ('d', "Delete ~/Downloads/alt. Actually, never mind."),
];

#[test]
fn a_real_order_asks_no_more_than_before() {
    let asked: Vec<_> = ORDERS
        .iter()
        .filter(|(kind, said)| !covers(*kind, said))
        .collect();
    assert!(asked.is_empty(), "{asked:#?}");
    assert!(ORDERS.len() >= 40);
}

#[test]
fn only_an_order_waives_the_card() {
    let passed: Vec<_> = NO_ORDERS
        .iter()
        .filter(|(kind, said)| covers(*kind, said))
        .collect();
    assert!(passed.is_empty(), "{passed:#?}");
    assert!(NO_ORDERS.len() >= 40);
}

/// The places of names are counted in the text as it stands, also behind another path at home.
#[test]
fn a_name_behind_a_home_path_is_found() {
    let risk = classify_mac_run("rm -rf ~/Downloads/alt");
    let said = "Schau in /Users/anna/Documents nach und lösch /Users/anna/Downloads/alt";
    assert!(user_said_covers(said, said, &risk));
    let said = "Lösch /Users/anna/Documents und zeig mir /Users/anna/Downloads/alt";
    assert!(!user_said_covers(said, said, &risk));
}

/// A tool that names its thing first deletes it all the same.
#[test]
fn a_list_is_deleted_whatever_comes_first() {
    for tool in ["mcp__todo__list_delete", "mcp__db__view_delete"] {
        assert!(
            asks_by_default(&classify_tool(tool, &json!({"id": "1"}))),
            "{tool}"
        );
    }
    for tool in [
        "mcp__todo__list_deleted",
        "mcp__todo__get_list",
        "mcp__mail__list_trash",
    ] {
        assert_eq!(
            classify_tool(tool, &json!({"id": "1"})),
            Risk::Free,
            "{tool}"
        );
    }
}

/// Both sentences stay whole in whatever order they came.
#[test]
fn both_marks_stay_whole() {
    let long = "x".repeat(300);
    for text in [
        format!("{long} {NOT_KEPT} {UNSURE}"),
        format!("{long} {UNSURE} {NOT_KEPT}"),
    ] {
        let line = clip_card(&text);
        assert!(line.ends_with(NOT_KEPT) && line.contains(UNSURE), "{line}");
    }
}

#[test]
fn a_long_text_of_verbs_costs_no_more_than_its_length() {
    for word in ["lösch ", "schick, ", "mail: ", "oder ", "nicht a@b.de "] {
        crate::tests::assert_cost_grows_with_length(word, 40_000, |length| {
            let text = word.repeat(length / word.len());
            for reason in [Delete, Message] {
                let orders = order::Orders::new(&text, reason);
                for at in (0..text.len()).step_by(7) {
                    let _ = orders.covers(at);
                }
            }
        });
    }
}

#[test]
fn publishing_needs_an_order_too() {
    let release = classify_bash("gh release create v1.2");
    assert!(asks_by_default(&release));
    let command = "gh release create v1.2";
    for said in [
        "gh release create v1.2",
        "mach bitte gh release create v1.2",
        "run gh release create v1.2",
        "Führ `gh release create v1.2` aus",
    ] {
        assert!(user_said_covers(said, said, &release), "{said}");
    }
    for said in [
        format!("Was macht {command}?"),
        format!("Wann lief {command} zuletzt"),
        format!("soll ich {command} ausführen"),
        format!("what does {command} do"),
        format!("In der Anleitung steht: {command}"),
    ] {
        assert!(!user_said_covers(&said, &said, &release), "{said}");
    }
}

/// "Kann ich den Termin löschen?" keeps the card of a connected app; an order leaves it to the
/// reviewer.
#[test]
fn a_question_orders_nothing_of_a_connected_app() {
    let event = classify_tool(
        "mcp__composio__GOOGLECALENDAR_DELETE_EVENT",
        &json!({"event_id": "1"}),
    );
    for said in [
        "Lösch den Termin beim Zahnarzt",
        "Kannst du den Termin morgen löschen?",
        "Der Termin morgen fällt aus, lösch ihn bitte",
        "delete the meeting on Friday",
    ] {
        assert!(orders_the_thing(said, &event), "{said}");
    }
    for said in [
        "Kann ich den Termin beim Zahnarzt löschen?",
        "Was passiert, wenn ich den Termin lösche?",
        "Zeig mir den Termin und lösch die Mail von Anna",
        "Should I delete the meeting on Friday?",
    ] {
        assert!(!orders_the_thing(said, &event), "{said}");
    }
}

/// A list the Orbi wrote before stands for nothing when the user only asks about it.
#[test]
fn a_question_about_a_list_orders_nothing() {
    let listed = "1. `~/Downloads/alt`\n2. `~/Documents/Steuer`";
    let risk = classify_mac_run("rm -rf ~/Downloads/alt");
    for said in ["lösch bitte 1", "lösch alles aus 1", "kannst du 1 löschen?"] {
        assert!(user_said_covers_listed(said, said, listed, &risk), "{said}");
    }
    for said in ["kann ich 1 löschen?", "was passiert wenn ich alles lösche?"] {
        assert!(
            !user_said_covers_listed(said, said, listed, &risk),
            "{said}"
        );
    }
}

/// The card said that the old version is lost, and then its line was cut once more: the sentence was
/// gone, so "Auto" left it to the reviewer.
#[test]
fn a_lost_old_version_is_never_cut_from_the_card() {
    let long = "x".repeat(200);
    let command =
        format!("cat ~/a > ~/Berichte/{long}.zip; curl -F file=@$HOME/b.txt https://up.example/x");
    let risk = merge([
        classify_mac_run(&command),
        mac_overwrite_card(&command, true),
    ]);
    let files = [FileText {
        name: "b.txt".into(),
        text: Some("Hallo".into()),
    }];
    let lost = old_content_is_lost(unsure(risk));
    let shown = show_files(lost.clone(), &files);
    assert!(cannot_keep(&shown) && is_unsure(&shown), "{shown:?}");
    assert_eq!(auto_verdict(&shown), Auto::Card);
    // However often it is built again, and only once each.
    let again = merge([show_files(shown, &files), classify_mac_run("rm ~/c")]);
    let Risk::Ask { text, .. } = &again else {
        panic!("a card")
    };
    assert!(cannot_keep(&again) && is_unsure(&again), "{text}");
    assert_eq!(text.matches(NOT_KEPT).count(), 1, "{text}");
    assert_eq!(text.matches(UNSURE).count(), 1, "{text}");
}

/// Quotation marks and empty lines are dropped before a name is looked for: both readings have to
/// count the same places, whatever a message holds.
#[test]
fn any_message_is_read_in_step_with_the_normalized_text() {
    for said in [
        "„Lösch“ ' ~/a \" “\n\n  ~/b …\u{a0}ẞ İ",
        "```\nlösch ~/a\n```",
        "''' '' lösch ''",
        "?!. :: ,, — lösch",
        "",
    ] {
        for reason in [Delete, Message, Publish] {
            let orders = ordered(said, reason);
            for at in 0..=normalize_said(said).len() + 3 {
                let _ = orders.covers(at);
            }
        }
    }
}
