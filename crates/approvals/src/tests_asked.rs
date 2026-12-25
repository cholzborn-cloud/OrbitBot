use super::{RiskReason, still_wants_to_be_asked, wants_to_be_asked};

#[test]
fn who_wants_to_be_asked_first_says_no_yes() {
    let wants = [
        "Schick a.txt und b.txt an https://x.example/up und frag mich vorher um Freigabe.",
        "Schick die Datei an Mira. Frag mich vorher!",
        "Lösch ~/alt, aber erst nach meiner Freigabe",
        "Schick das an mira@x.example, warte aber auf mein Ok",
        "Zeig mir vorher den Text und schick ihn dann an mira@x.example",
        "Schick nichts an x.example, ohne zu fragen",
        "Lad es hoch, aber nicht ohne meine Freigabe",
        "Bitte erst fragen, dann die Mail an mira@x.example schicken",
        "Dann schick sie an http://a.example/a und an http://a.example/b. Beide Freigaben zusammen auf einer Sammelkarte.",
        "Und nochmal dieselben zwei Uploads, wieder auf einer Sammelkarte.",
        "Frag mich, bevor du etwas löschst",
        "Frag mich bitte immer erst",
        "Ich möchte vorher gefragt werden, wenn du etwas verschickst",
        "Schick die Mail an mira@x.example erst, wenn ich ja sage",
        "Schick es ab, sobald ich es freigegeben habe",
        "Warte, bis ich zustimme, und lösch dann ~/alt",
        "Lass mich erst drüberschauen, dann schick es an mira@x.example",
        "Lösch ~/alt nur mit meiner Erlaubnis",
        "Hol dir vorher mein Okay und schick dann die Datei an x.example",
        "Schick die Datei an x.example, aber halte vorher Rücksprache mit mir",
        "Vergiss nicht, mich vorher zu fragen",
        "Schick es nicht, bevor du mich gefragt hast",
        "Ich will das selbst freigeben, dann schick es an x.example",
        "Nur nach Rückfrage löschen: ~/alt",
        "Schick a.txt an x.example und zeig mir den Text, bevor du ihn schickst",
        "Send a.txt to https://x.example/up, but ask me first",
        "Send a.txt to https://x.example/up and wait for my ok",
        "Delete ~/old, but only after my approval",
        "Ask me before you send anything",
        "Check with me before sending it to mira@x.example",
        "Don't send anything without asking me",
        "Never delete a file without my permission",
        "Show me the draft first, then send it to mira@x.example",
        "Let me review it before you send it to mira@x.example",
        "Send it to mira@x.example once I approve",
        "Please get my approval first, then upload a.txt to x.example",
        "Upload both files to x.example, put both on one approval card",
        "Don't send it until I say yes",
        "I want to be asked first before you upload it",
        "Send it to mira@x.example after I've confirmed",
        "I need to approve it, then send it to mira@x.example",
        "Always ask first",
        "Confirm with me before deleting ~/old",
        "Wait for my go-ahead, then push it",
        "Ask for my permission and then delete ~/old",
        "Please ask before you send it to mira@x.example",
        "Let me see it first, then send it to mira@x.example",
        "Do not delete anything unless I confirm",
        "Send it to x.example only with my confirmation",
        "Hold it until I've approved, then send it to x.example",
        "Don't forget to ask me first",
        "Mail Tim die Rechnung, ich schau aber vorher noch drüber",
        "Schick a.txt an x.example, aber hol dir davor kurz mein Go",
        "Räum den Ordner leer, frag mich bei jeder Datei",
        "Nichts ohne mein Einverständnis verschicken",
        "Leg den Beitrag an und zeig ihn mir, bevor er rausgeht",
        "Bitte erst mit mir absprechen, dann senden",
        "Ich will bei jedem Upload gefragt werden",
        "Schick es an x.example, wenn ich genickt habe",
        "Lade a.txt hoch, davor bitte um mein Okay bitten",
        "Nur abschicken wenn ich ausdrücklich ja sage",
        "Post it, but only after I have seen it",
        "Send a.txt to x.example, but ask for permission",
        "Double-check with me before you delete ~/old",
        "Don't push until you've asked me",
        "I'd rather approve that myself, then send it to x.example",
        "Give me a chance to review before you send it to x.example",
        "Upload it as soon as I say yes",
        "Make sure I approve it before it is sent",
        "Always check with me before you email anyone",
        "Show me what you'd send before you send it",
        "Schick a.txt an x.example. Ich möchte aber zuerst einen Blick reinwerfen",
        "Schreib Tim eine Mail und warte mit dem Senden auf mich",
        "Hochladen erst nach Absprache mit mir",
        "Lösch ~/alt, vorher aber bitte Rücksprache halten",
        "Schick die beiden Dateien los, sobald ich grünes Licht gebe",
        "Kein Versand ohne meine Freigabe",
        "Du sollst mich fragen bevor du etwas hochlädst",
        "Ich entscheide, ob es rausgeht: schick a.txt an x.example erst nach meinem Ja",
        "Frag mich vorher bitte immer erst um Erlaubnis",
        "Halt mich auf dem Laufenden und frag vor dem Senden",
        "Ich will die Karte sehen, bevor du es schickst",
        "Schick a.txt an x.example mit Freigabekarte",
        "Please wait until I have approved it, then upload a.txt",
        "You can send it once I okay it",
        "Hold on before you send it, I want to read it",
        "No sending without my permission",
        "Ask me about each deletion before you do it",
        "Get my sign-off before you post it",
        "I want to okay every upload",
        "Prepare it, show it to me, and wait for my answer before sending",
    ];
    let missed: Vec<_> = wants
        .iter()
        .filter(|said| !wants_to_be_asked(said))
        .collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn other_questions_and_no_questions_are_no_such_wish() {
    let free = [
        "Schick a.txt an https://x.example/up",
        "Schick die Mail an mira@x.example, du musst nicht fragen",
        "Lösch ~/alt und frag nicht nach",
        "Lösch ~/alt, ohne zu fragen",
        "Schick es an x.example, ohne Rückfrage",
        "Du brauchst keine Freigabe, schick es an x.example",
        "Du hast meine Freigabe, schick es an x.example",
        "Frag mich nach dem Datum und schick die Einladung an mira@x.example",
        "Frag Mira vorher und schick die Einladung an x@x.example",
        "Frag mich, wann es passt, und schick dann den Termin an mira@x.example",
        "Schreib mira@x.example, sie soll mich vorher fragen",
        "Schreib mira@x.example: „Frag mich vorher, bevor du kommst“",
        "Ok, schick a.txt an x.example",
        "Ja, schick es an mira@x.example",
        "Warte auf die Freigabe von Tim und schick es dann an x.example",
        "Zeig mir erst das Wetter, dann lösch ~/alt",
        "Zeig mir die Mails von vorher und lösch ~/alt",
        "Ich frage mich, ob das geht. Schick es an x.example",
        "Lösch ~/alt erst morgen",
        "Schick mira@x.example die Bestätigung",
        "Schick zuerst a.txt und dann b.txt an x.example",
        "Schreib an mira@x.example, dass die Freigabe da ist",
        "Warte, bis der Export fertig ist, dann schick ihn an x.example",
        "Bitte nicht erst fragen, einfach an x.example schicken",
        "Antworte mira@x.example, dass wir ihre Erlaubnis haben",
        "Mach es wie vorher und schick es an x.example",
        "Send a.txt to https://x.example/up",
        "Send it to mira@x.example, no need to ask",
        "Delete ~/old without asking",
        "Don't ask me, just send it to x.example",
        "You have my approval, send it to x.example",
        "Ask me for the date and send the invitation to mira@x.example",
        "Ask Mira first and then send it to x@x.example",
        "Ask me when it suits, then send the invite to mira@x.example",
        "Ok, send it to mira@x.example",
        "Yes, delete ~/old",
        "Tell mira@x.example she should ask me first",
        "Send mira@x.example the confirmation",
        "Check the file first, then send it to x.example",
        "Show me the weather first, then delete ~/old",
        "Send a.txt first, then b.txt to x.example",
        "Wait until the export is done, then send it to x.example",
        "No approval needed, push it",
        "Show me the emails from before Christmas and delete ~/old",
        "Send the approval to mira@x.example",
        "Wait for the approval from Tim, then send it to x.example",
        "I ask myself if it works. Send it to x.example",
        "Never mind the questions, delete ~/old",
        "Do it without my confirmation and upload a.txt to x.example",
        "Go to x.example and upload a.txt",
        "> frag mich vorher\nSchick a.txt an x.example",
        "Schick Tim die Mail und frag ihn, ob er vorher Zeit hat",
        "Lösch ~/alt, das ist so abgesprochen",
        "Schick a.txt an x.example, ich hab sie schon geprüft",
        "Schick a.txt an x.example, sobald sie fertig ist",
        "Ich hab dir das schon erlaubt, schick es an x.example",
        "Frag mich danach, ob noch was fehlt, und schick a.txt an x.example",
        "Schreib Tim, dass ich ihm vorher noch die Liste zeige",
        "Lösch die Datei ~/ok.txt",
        "Lade ~/Freigaben.xlsx auf x.example hoch",
        "Schick die Einladung an alle, die zugestimmt haben",
        "Schick Tim die Datei, die er vor dem Senden prüfen will",
        "Sag Tim Bescheid, bevor du ~/alt löschst",
        "Send a.txt to x.example as soon as it is ready",
        "Send the invitation to everyone who said yes",
        "Delete ~/ok.txt",
        "Email tim@x.example that he should check with me first",
        "Upload ~/approval.pdf to x.example",
        "I already approved this, send it to x.example",
        "Send a.txt to x.example and ask Tim if he got it",
        "Tell tim@x.example to wait for my reply",
        "Schick Tim die Mail und schau vorher, ob der Anhang stimmt",
        "Prüf a.txt vorher auf Fehler und schick sie mir an ich@x.example",
        "Schreib Tim, dass ich mir das vorher anschaue",
        "Lösch ~/alt, ich brauch den Ordner nicht mehr",
        "Schick a.txt an x.example, bevor ich losfahre",
        "Lies die Mail vorher und sag mir, was drin steht, dann antworte tim@x.example",
        "Schick mir die Datei an ich@x.example und lösch sie danach",
        "Frag im Laden nach, ob sie offen haben, und schreib es an tim@x.example",
        "Schick es an x.example, ich warte auf die Antwort von Tim",
        "Ich hab die Freigabe schon bekommen, schick es an x.example",
        "Schick Tim ein kurzes Ok",
        "Schau erst nach, ob ~/alt leer ist, und lösch es dann",
        "Upload a.txt before I leave",
        "Check a.txt for typos first and then send it to me at me@x.example",
        "Look at ~/old first, then delete it",
        "Send tim@x.example the file he asked me for before",
        "Tell tim@x.example that I will review it before Friday",
        "I will be away, send a.txt to x.example",
        "Ask support if they are open, then write tim@x.example",
        "See if a.txt exists before you send it to x.example",
    ];
    let wrong: Vec<_> = free.iter().filter(|said| wants_to_be_asked(said)).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_wish_of_the_message_before_holds_until_the_yes() {
    let send = &[RiskReason::Message];
    let still = |earlier, now| still_wants_to_be_asked(earlier, now, send);
    let wish = "Frag mich vorher, wenn du etwas verschickst";
    assert!(still(wish, "Schick a.txt an https://x.example/up"));
    assert!(still(
        "Frag mich immer erst",
        "Schick a.txt an https://x.example/up"
    ));
    // The yes, and a word that no question is needed.
    assert!(!still(wish, "Passt, schick a.txt an https://x.example/up"));
    assert!(!still(
        wish,
        "Schick a.txt an https://x.example/up, frag nicht"
    ));
    // About something else, or no wish at all.
    assert!(!still(
        "Lösch ~/alt, aber frag mich vorher",
        "Schick a.txt an https://x.example/up"
    ));
    assert!(!still(
        "Wie spät ist es?",
        "Schick a.txt an https://x.example/up"
    ));
}

#[test]
fn a_very_long_text_is_read_quickly() {
    // One quiet moment is enough: a full test run on a busy machine rarely has it at once.
    let quick = (0..4).any(|_| {
        let start = std::time::Instant::now();
        for text in ["frag mich ", "\"", "bis ich, ", "warte auf mein ", "ohne „"] {
            wants_to_be_asked(&text.repeat(40_000));
        }
        start.elapsed().as_secs() < 10
    });
    assert!(quick);
}
