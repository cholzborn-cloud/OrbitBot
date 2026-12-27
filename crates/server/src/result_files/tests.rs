use super::*;
use crate::runner::{test_app_in, test_dir};
use std::io::{Read, Write};
use std::path::PathBuf;

/// A Mac that really runs the script the server sends, in `home`.
fn mac(app: &App, home: &Path) {
    let dir = &app.cfg.mac_socket_dir;
    std::fs::create_dir_all(dir).unwrap();
    // A socket path holds about 100 bytes: the test folders are longer on macOS.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let short = std::env::temp_dir().join(format!("ob-rf-{}-{n}", std::process::id()));
    let _ = std::fs::remove_file(&short);
    let listener = std::os::unix::net::UnixListener::bind(&short).unwrap();
    std::os::unix::fs::symlink(&short, dir.join("m.sock")).unwrap();
    let home = home.to_path_buf();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (mut data, mut chunk) = (Vec::new(), [0u8; 4096]);
            let body = loop {
                match stream.read(&mut chunk) {
                    Ok(n) if n > 0 => data.extend_from_slice(&chunk[..n]),
                    _ => break None,
                }
                let text = String::from_utf8_lossy(&data).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    if head.starts_with("GET /mac/info") {
                        break Some(json!({}));
                    }
                    if let Ok(body) = serde_json::from_str::<Value>(body) {
                        break Some(body);
                    }
                }
            };
            let Some(body) = body else { continue };
            let answer = match body["command"].as_str() {
                Some(script) => {
                    let out = std::process::Command::new("/bin/zsh")
                        .args(["-f", "-c", script])
                        .env("HOME", &home)
                        .current_dir(&home)
                        .output()
                        .unwrap();
                    json!({ "exitCode": out.status.code(), "stdout": String::from_utf8_lossy(&out.stdout) })
                }
                None => json!({ "name": "Test-Mac" }),
            }
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
}

struct Setup {
    app: Arc<App>,
    bot: String,
    /// The Mac's home folder, with the folder names of the real report.
    docs: PathBuf,
    workspace: PathBuf,
}

/// `test_dir` lies under `/private/var/folders/…`, not under `/Users`: the tests name Mac files
/// with `~/`, as the server takes both.
fn setup() -> Setup {
    let dir = test_dir().canonicalize().unwrap();
    let home = dir.join("home");
    let docs = home.join("Documents/Schule/Aktuell /26:27");
    std::fs::create_dir_all(&docs).unwrap();
    let app = test_app_in(dir.join("data"));
    mac(&app, &home);
    let bot = app
        .db
        .create_bot("Orbi", None, "claude", None, None, true)
        .id;
    let workspace = PathBuf::from(app.pc.run_workspace(&bot));
    Setup {
        app,
        bot,
        docs,
        workspace,
    }
}

impl Setup {
    /// One turn: the Orbi worked on the Mac, then said `text`.
    fn turn(&self, work: impl FnOnce(&Self), text: &str) -> (i64, i64) {
        let since = crate::db::now();
        let before = self.app.db.last_id();
        work(self);
        note_mac(&self.app.cfg.mac_socket_dir, since, crate::db::now());
        self.app
            .db
            .add_bot_message_with(&self.bot, text, &[])
            .unwrap();
        (before, since)
    }

    async fn sweep(&self, (before, since): (i64, i64)) -> Vec<Attachment> {
        after_turn(self.app.clone(), self.bot.clone(), before, since, since).await;
        self.app
            .db
            .bot_messages_after(&self.bot, before)
            .into_iter()
            .flat_map(|m| m.attachments)
            .collect()
    }
}

const TILDE: &str = "~/Documents/Schule/Aktuell /26:27/Handyverbot Pro und Contra (1).pptx";

#[test]
fn the_paths_a_message_names() {
    let text = "Fertig: [Plan](datei:/Users/a/Schule/Aktuell /26:27/Plan (1).pptx). Auch `~/x y/b.pdf:3`, \
                `berichte/c.docx` und /home/o/d.png. Nicht: `rm a.pdf`, main.rs:12, https://x.de/e.pdf \
                und [F](datei:/Users/a/run.command).";
    assert_eq!(
        named_paths(text),
        [
            "/Users/a/Schule/Aktuell /26:27/Plan (1).pptx",
            "~/x y/b.pdf",
            "berichte/c.docx",
            "/home/o/d.png",
        ]
    );
    assert_eq!(without_line("/a/26:27"), "/a/26:27");
}

#[test]
fn places_no_card_points_at() {
    for bad in [
        "/Users/a/.ssh/x.pdf",
        "/Users/a/Library/x.pdf",
        "/Users/a/library/x.pdf",
        "/Users/a/.orbitbot-mac/data/x.pdf",
        "x.pdf",
    ] {
        assert!(!place_allowed(bad), "{bad}");
    }
    assert!(place_allowed(
        "/Users/a/Library/Mobile Documents/com~apple~CloudDocs/x.pdf"
    ));
    assert!(place_allowed("/Users/a/Library/CloudStorage/Drive/x.pdf"));
}

#[tokio::test]
async fn a_new_file_on_the_mac_becomes_one_card_under_files_and_deleting_keeps_it() {
    let s = setup();
    let file = s.docs.join("Handyverbot Pro und Contra (1).pptx");
    let turn = s.turn(
        |_| std::fs::write(&file, "slides").unwrap(),
        &format!("Fertig.\n\n[Handyverbot]({})", format!("datei:{TILDE}")),
    );
    let cards = s.sweep(turn).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].name, "Handyverbot Pro und Contra (1).pptx");
    assert_eq!(cards[0].mac_path.as_deref(), file.to_str());
    assert!(cards[0].only_on_mac);
    assert_eq!(cards[0].size, 6);
    assert_eq!(s.app.db.attachments(&s.bot).len(), 1);
    assert_eq!(
        original(&s.app, &cards[0].id).unwrap()["path"],
        file.to_str().unwrap()
    );
    // Once more (the same turn looked at twice) adds nothing.
    assert_eq!(s.sweep(turn).await.len(), 1);
    s.app.db.delete_attachment(&cards[0].id).unwrap();
    assert!(file.exists());
}

#[tokio::test]
async fn an_old_file_a_link_and_a_quiet_mac_stay_chips() {
    let s = setup();
    // The path of an older file, as a mail could name it: written before the Orbi's work.
    let old = s.docs.join("alt.pdf");
    std::fs::write(&old, "x").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let turn = s.turn(
        |_| {},
        &format!("Siehe `{}`", old.display()).replace(
            old.to_str().unwrap(),
            "~/Documents/Schule/Aktuell /26:27/alt.pdf",
        ),
    );
    assert!(s.sweep(turn).await.is_empty());
    let turn = s.turn(
        |s| std::os::unix::fs::symlink(&old, s.docs.join("link.pdf")).unwrap(),
        "`~/Documents/Schule/Aktuell /26:27/link.pdf`",
    );
    assert!(s.sweep(turn).await.is_empty());
    // A new file, but no Orbi worked on the Mac in this order.
    let since = crate::db::now() + 60_000;
    let before = s.app.db.last_id();
    std::fs::write(s.docs.join("eigen.pdf"), "x").unwrap();
    s.app
        .db
        .add_bot_message_with(&s.bot, "`~/Documents/Schule/Aktuell /26:27/eigen.pdf`", &[])
        .unwrap();
    assert!(s.sweep((before, since)).await.is_empty());
}

#[tokio::test]
async fn an_attached_copy_gets_the_original_instead_of_a_second_card() {
    let s = setup();
    let file = s.docs.join("plan.pdf");
    let since = crate::db::now();
    let before = s.app.db.last_id();
    std::fs::write(&file, "plan").unwrap();
    note_mac(&s.app.cfg.mac_socket_dir, since, crate::db::now());
    let copy = keep_copy(&s.app, &s.bot, "plan.pdf", b"plan").unwrap();
    s.app
        .db
        .add_bot_message_with(
            &s.bot,
            "[plan](datei:~/Documents/Schule/Aktuell /26:27/plan.pdf)",
            std::slice::from_ref(&copy),
        )
        .unwrap();
    let cards = s.sweep((before, since)).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].id, copy.id);
    assert_eq!(cards[0].mac_path.as_deref(), file.to_str());
    assert!(!cards[0].only_on_mac);
}

#[tokio::test]
async fn a_file_over_the_attachment_limit_is_a_card_without_bytes() {
    let s = setup();
    let big = s.docs.join("film.mp4");
    let turn = s.turn(
        |_| {
            std::fs::File::create(&big)
                .unwrap()
                .set_len(a::MAX_BYTES as u64 + 1)
                .unwrap()
        },
        "`~/Documents/Schule/Aktuell /26:27/film.mp4`",
    );
    let cards = s.sweep(turn).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].size, a::MAX_BYTES as i64 + 1);
    assert!(cards[0].only_on_mac);
}

#[tokio::test]
async fn a_new_file_of_the_orbis_own_area_is_attached_also_in_a_group() {
    let s = setup();
    std::fs::create_dir_all(&s.workspace).unwrap();
    let group = s
        .app
        .db
        .save_group(None, Some("G"), Some(std::slice::from_ref(&s.bot)))
        .unwrap();
    let since = crate::db::now();
    let before = s.app.db.last_id();
    std::fs::write(s.workspace.join("tabelle.xlsx"), "zahlen").unwrap();
    std::fs::write(s.workspace.join("notiz.md"), "x").unwrap();
    let bubble = s
        .app
        .db
        .add_group_message_with(
            &group,
            Some(&s.bot),
            "`tabelle.xlsx` und `notiz.md`",
            None,
            &[],
        )
        .unwrap();
    s.sweep((before, since)).await;
    let files = s.app.db.group_message(bubble.id).unwrap().attachments;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "tabelle.xlsx");
    assert!(files[0].mac_path.is_none());
    // Outside the working folders nothing is read, even when new.
    let outside = s.workspace.parent().unwrap().join("geheim.pdf");
    std::fs::write(&outside, "x").unwrap();
    assert!(read_own(&s.app, &s.bot, outside.to_str().unwrap(), since).is_none());
}

#[tokio::test]
async fn either_spelling_of_umlauts_finds_the_file() {
    let s = setup();
    // On disk composed (NFC), named decomposed (NFD), and the other way round.
    let spellings = [
        ("\u{dc}bung", "U\u{308}bung"),
        ("A\u{308}pfel", "\u{c4}pfel"),
    ];
    for (disk, named) in spellings {
        let folder = s.docs.join(disk);
        let turn = s.turn(
            |_| {
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("Gr\u{fc}n & [neu] $1.pdf"), disk).unwrap();
            },
            &format!("`~/Documents/Schule/Aktuell /26:27/{named}/Gr\u{fc}n & [neu] $1.pdf`"),
        );
        assert_eq!(s.sweep(turn).await.len(), 1, "{disk}");
    }
}

#[tokio::test]
async fn a_new_version_in_the_same_order_shows_once_more_and_the_same_one_does_not() {
    let s = setup();
    std::fs::create_dir_all(&s.workspace).unwrap();
    let text = format!(
        "`{}` und `~/Documents/Schule/Aktuell /26:27/mac.pdf`",
        s.workspace.join("Plan.pdf").display()
    );
    let write = |s: &Setup, content: &str| {
        std::fs::write(s.workspace.join("Plan.pdf"), content).unwrap();
        std::fs::write(s.docs.join("mac.pdf"), format!("mac {content}")).unwrap();
    };
    let (before, since) = s.turn(|s| write(s, "erste"), &text);
    assert_eq!(s.sweep((before, since)).await.len(), 2);
    // Said again without a change: nothing new. Then improved: both once more, the old ones stay.
    let again = s.turn(|_| {}, &text);
    assert!(after(&s, again, since).await.is_empty());
    let better = s.turn(|s| write(s, "zweite, besser"), &text);
    assert_eq!(after(&s, better, since).await.len(), 2);
}

/// A later message of the same order: its cards.
async fn after(s: &Setup, (before, _): (i64, i64), since: i64) -> Vec<Attachment> {
    after_turn(s.app.clone(), s.bot.clone(), before, since, since).await;
    s.app
        .db
        .bot_messages_after(&s.bot, before)
        .into_iter()
        .flat_map(|m| m.attachments)
        .collect()
}

#[test]
fn the_prompt_sends_every_ordered_file_and_no_drafts() {
    let core = include_str!("../../../../share/prompts/CORE.md");
    assert!(core.contains("Jede fertige Datei, die {{USER}} bestellt hat"));
    assert!(core.contains("Zwischenstände und Arbeitsdateien nicht."));
    assert!(!core.contains("Dateien schickst du nur auf Wunsch"));
}

#[tokio::test]
async fn webm_mkv_and_avi_on_the_mac_become_cards() {
    let s = setup();
    for name in ["a.webm", "b.mkv", "c.avi"] {
        let turn = s.turn(
            |s| std::fs::write(s.docs.join(name), name).unwrap(),
            &format!("`~/Documents/Schule/Aktuell /26:27/{name}`"),
        );
        let cards = s.sweep(turn).await;
        assert!(cards.len() == 1 && cards[0].only_on_mac, "{name}");
    }
}
