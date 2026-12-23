//! A `\n` written inside plain shell quotes, from the real shell through `botctl` to the chat and the cards.
mod common;

use common::Server;
use serde_json::json;

#[test]
fn a_written_out_line_break_is_one_in_every_text_of_the_chat() {
    let server = Server::start_ready(30);
    let me = server.primary()["id"].as_str().unwrap().to_owned();
    let other = server.create_bot("Bea")["id"].as_str().unwrap().to_owned();
    server.write_control(
        "texts.sh",
        r#"
botctl say "Drei Punkte:\n- eins\n- zwei" # the colon in front of it kept every break in the chat
botctl say 'Der Befehl:\n`printf "a\nb"`\nLiegt in C:\neu'
botctl draft --to a@b.example --subject "Gruß\nDu" "Hallo Anna,\n\nbis morgen"
botctl question '{"title":"Welche Farbe?\\nNimm eine","options":["Blau","Rot"]}'
botctl ask --no-wait Bea "Schau nach.\nDann melde dich"
"#,
    );
    server.send_text(&me, "job:relayscript:texts:silent");
    server.wait_control(&format!("{me}.texts"));
    server.wait_idle(&me);
    server.wait_idle(&other);
    let messages = server.messages(&me);
    let texts: Vec<&str> = messages.iter().filter_map(|m| m["text"].as_str()).collect();
    for text in [
        "Drei Punkte:\n- eins\n- zwei",
        "Der Befehl:\n`printf \"a\\nb\"`\nLiegt in C:\\neu",
    ] {
        assert!(texts.contains(&text), "{texts:#?}");
    }
    let draft = messages
        .iter()
        .find(|m| m["card"]["body"].is_string())
        .unwrap_or_else(|| panic!("a draft card: {messages:#?}"));
    assert_eq!(
        draft["card"]["body"], "Hallo Anna,\n\nbis morgen",
        "{draft}"
    );
    assert_eq!(draft["card"]["subject"], "Gruß Du", "{draft}");
    assert!(
        messages.iter().any(|m| m["card"]
            .to_string()
            .contains(&json!("Welche Farbe?\nNimm eine").to_string())),
        "{messages:#?}"
    );
    let asked = server.prompts(&other);
    assert!(asked.contains("Schau nach.\nDann melde dich"), "{asked}");
}
