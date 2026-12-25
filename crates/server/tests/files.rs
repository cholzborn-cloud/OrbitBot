//! An Orbi shows files in the chat with `botctl say --file` (images, videos and audio play there).

mod common;

use common::Server;
use std::time::Duration;

#[test]
fn an_orbi_shows_a_file_it_made_in_the_chat() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:sayfile:clip.mp4");
    let result = server.wait_control(&format!("{id}.sayfile"));
    assert!(result.starts_with("0|"), "{result}");
    server.wait_idle(&id);
    let message = server.wait_message(&id, "Hier ist die Datei.", Duration::from_secs(10));
    let files = message["attachments"].as_array().expect("attachments");
    assert_eq!(files.len(), 1, "{message}");
    assert_eq!(files[0]["name"], "clip.mp4");
    assert_eq!(files[0]["mediaType"], "video/mp4");
    assert_eq!(message["role"], "bot");
    // The chat loads the file itself.
    let (status, head, body) = server.raw(
        "GET",
        &format!("/api/attachments/{}", files[0]["id"].as_str().unwrap()),
        "text/plain",
        b"",
    );
    assert_eq!(status, 200);
    assert!(head.contains("video/mp4"), "{head}");
    assert_eq!(body, b"fake-bytes-clip.mp4");
}
#[test]
fn a_named_diff_becomes_a_previewable_text_card() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    server.send_text(&id, "job:sayfile:fix.diff");
    server.wait_control(&format!("{id}.sayfile"));
    server.wait_idle(&id);
    let message = server.wait_message(&id, "Hier ist die Datei.", Duration::from_secs(10));
    let files = message["attachments"].as_array().expect("attachments");
    // A text type, so the chat shows lines and opens a preview instead of a download card.
    assert_eq!(files[0]["name"], "fix.diff", "{message}");
    assert_eq!(files[0]["mediaType"], "text/x-diff", "{message}");
}

#[test]
fn an_octet_stream_upload_gets_its_type_from_the_name() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let text = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b\n";
    let octet = "application/octet-stream";
    for (name, sent, stored) in [
        ("fix.patch", octet, "text/x-diff"),
        ("zahlen.tsv", octet, "text/tab-separated-values"),
        ("main.rs", octet, "text/plain"),
        // A header that says something is trusted.
        ("notiz.md", "text/plain", "text/plain"),
        ("rohdaten.bin", octet, octet),
    ] {
        let (status, _, body) = server.raw(
            "POST",
            &format!("/api/bots/{id}/attachments?name={name}"),
            sent,
            text.as_bytes(),
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        let file: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(file["mediaType"], stored, "{name}");
    }
}

#[test]
fn a_text_preview_can_ask_for_its_first_bytes() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let body = "x".repeat(5000);
    let (_, _, created) = server.raw(
        "POST",
        &format!("/api/bots/{id}/attachments?name=long.diff"),
        "application/octet-stream",
        body.as_bytes(),
    );
    let file: serde_json::Value = serde_json::from_slice(&created).unwrap();
    let url = format!("/api/attachments/{}", file["id"].as_str().unwrap());
    let (status, head, _) = server.with_headers("GET", &url, &[("Range", "bytes=0-99")], None, "");
    assert_eq!(status, 206, "{head}");
    assert!(head.contains("content-range: bytes 0-99/5000"), "{head}");
}

/// "Nenn sie Rechnung-Mai.pdf und schick sie mir": the same content as the upload, so the server
/// left the file out and posted "Hier ist sie" without it.
#[test]
fn a_renamed_upload_is_never_announced_without_the_file() {
    let server = Server::start_ready(30);
    let id = server.primary()["id"].as_str().unwrap().to_string();
    let (status, _, made) = server.raw(
        "POST",
        &format!("/api/bots/{id}/attachments?name=scan.pdf"),
        "application/pdf",
        b"%PDF-1.4 Rechnung",
    );
    assert_eq!(status, 201);
    let file: serde_json::Value = serde_json::from_slice(&made).unwrap();
    server.write_control(
        "rename.sh",
        "printf '%s' '%PDF-1.4 Rechnung' > /tmp/orbitbot-$$-Rechnung-Mai.pdf\n\
         botctl say --file /tmp/orbitbot-$$-Rechnung-Mai.pdf 'Hier ist sie'; echo \"exit $?\"\n\
         botctl say --show --file /tmp/orbitbot-$$-Rechnung-Mai.pdf 'Hier ist sie wirklich'; echo \"exit $?\"\n\
         rm -f /tmp/orbitbot-$$-Rechnung-Mai.pdf\n",
    );
    let sent = server.post(
        &format!("/api/bots/{id}/messages"),
        serde_json::json!({"text": "job:relayscript:rename:silent", "attachments": [file["id"]]}),
    );
    assert!(sent.status < 300, "{:?}", sent.body);
    let out = server.wait_control(&format!("{id}.rename"));
    server.wait_idle(&id);
    assert!(out.contains("--show"), "{out}");
    let said: Vec<_> = server
        .messages(&id)
        .into_iter()
        .filter(|m| m["role"] == "bot" && m["text"].as_str().unwrap().starts_with("Hier ist sie"))
        .collect();
    assert_eq!(said.len(), 1, "{out}\n{said:?}");
    let files = said[0]["attachments"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert!(
        files[0]["name"]
            .as_str()
            .unwrap()
            .ends_with("Rechnung-Mai.pdf")
    );
}
