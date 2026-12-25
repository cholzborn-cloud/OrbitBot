//! Folders as attachments (ADR 27): sent file by file, one attachment, a real tree on disk.

mod common;

use common::{Server, wait_for};
use serde_json::{Value, json};
use std::time::Duration;

fn put(server: &Server, bot: &str, upload: &str, path: &str, body: &[u8]) -> (u16, Value) {
    let (status, _, bytes) = server.raw(
        "PUT",
        &format!(
            "/api/bots/{bot}/folders/{upload}/files?path={}",
            path.replace('/', "%2F")
        ),
        "application/octet-stream",
        body,
    );
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn open(server: &Server, bot: &str, name: &str) -> String {
    let response = server.post(&format!("/api/bots/{bot}/folders?name={name}"), json!({}));
    assert_eq!(response.status, 201, "{response:?}");
    response.body["uploadId"].as_str().unwrap().to_string()
}

fn done(server: &Server, bot: &str, upload: &str) -> Value {
    let response = server.post(&format!("/api/bots/{bot}/folders/{upload}/done"), json!({}));
    assert_eq!(response.status, 201, "{response:?}");
    response.body
}

fn tree(server: &Server) -> std::path::PathBuf {
    server.root.join("data")
}

#[test]
fn a_folder_arrives_as_one_attachment_with_its_real_tree() {
    let server = Server::start_ready(30);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let upload = open(&server, &bot, "Projekt.v2");
    assert_eq!(put(&server, &bot, &upload, "README.md", b"hallo").0, 200);
    assert_eq!(
        put(&server, &bot, &upload, "src/main.rs", b"fn main() {}").0,
        200
    );
    assert_eq!(put(&server, &bot, &upload, "src/ü/leer.txt", b"").0, 200);
    // Litter is answered but not stored, and does not count.
    let (status, body) = put(&server, &bot, &upload, "node_modules/x/index.js", b"x");
    assert_eq!((status, &body["stored"]), (200, &json!(false)));
    assert_eq!(put(&server, &bot, &upload, ".env", b"KEY=secret").0, 200);
    let folder = done(&server, &bot, &upload);
    assert_eq!(folder["mediaType"], "inode/directory");
    assert_eq!(folder["name"], "Projekt.v2");
    assert_eq!(folder["files"], 3);
    assert_eq!(folder["size"], 17);
    let id = folder["id"].as_str().unwrap();
    let root = tree(&server).join(format!("bots/{bot}/attachments/{id}/Projekt.v2"));
    assert_eq!(
        std::fs::read(root.join("src/main.rs")).unwrap(),
        b"fn main() {}"
    );
    assert!(root.join("src/ü/leer.txt").is_file());
    assert!(!root.join("node_modules").exists() && !root.join(".env").exists());
    // Nothing is left in the staging folder, and the list shows one entry.
    let staged = std::fs::read_dir(tree(&server).join("uploads"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(staged, 0);
    let listed = server.get(&format!("/api/bots/{bot}/attachments")).body;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    // A folder has no download.
    let (status, _, body) = server.raw("GET", &format!("/api/attachments/{id}"), "text/plain", b"");
    assert_eq!(status, 400);
    assert!(String::from_utf8_lossy(&body).contains("attachment_is_folder"));
    // The Orbi is told the real path.
    let sent = server.post(
        &format!("/api/bots/{bot}/messages"),
        json!({"text": "schau rein", "attachments": [id]}),
    );
    assert_eq!(sent.status, 202, "{sent:?}");
    let line = wait_for("folder prompt", Duration::from_secs(10), || {
        server
            .prompts(&bot)
            .lines()
            .find(|l| l.starts_with("Anhang: Ordner „Projekt.v2“"))
            .map(str::to_string)
    });
    assert!(line.contains("(3 Dateien, 17 Bytes)"), "{line}");
    assert!(
        line.ends_with(&format!("attachments/{id}/Projekt.v2/")),
        "{line}"
    );
    server.wait_idle(&bot);
    // Deleting the attachment removes the whole tree.
    let gone = server.delete(&format!("/api/attachments/{id}"));
    assert_eq!(gone.status, 200, "{gone:?}");
    assert!(
        !tree(&server)
            .join(format!("bots/{bot}/attachments/{id}"))
            .exists()
    );
}

#[test]
fn a_folder_cannot_write_outside_of_itself() {
    let server = Server::start_ready(30);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let upload = open(&server, &bot, "Falle");
    for path in [
        "../x.txt",
        "a/../../x.txt",
        "/etc/x.txt",
        "a\\b.txt",
        "C:/x.txt",
        "a//b.txt",
        "./x.txt",
        "",
    ] {
        let (status, _) = put(&server, &bot, &upload, path, b"x");
        assert_eq!(status, 400, "accepted {path:?}");
    }
    // A NUL byte, percent-encoded once.
    let (status, _, _) = server.raw(
        "PUT",
        &format!("/api/bots/{bot}/folders/{upload}/files?path=a%00b.txt"),
        "application/octet-stream",
        b"x",
    );
    assert_eq!(status, 400);
    for name in ["", "..", "a%2Fb", "a%5Cb"] {
        let response = server.post(&format!("/api/bots/{bot}/folders?name={name}"), json!({}));
        assert_eq!(response.status, 400, "accepted folder name {name:?}");
    }
    // Nothing was written: not outside and not inside.
    assert!(!tree(&server).join("x.txt").exists());
    assert!(!tree(&server).join("uploads/x.txt").exists());
    let empty = server.post(&format!("/api/bots/{bot}/folders/{upload}/done"), json!({}));
    assert_eq!(empty.status, 400, "{empty:?}");
    assert_eq!(empty.body["code"], "folder_empty");
}

#[test]
fn limits_duplicates_and_strangers_are_refused() {
    let server = Server::start_ready(30);
    let bot = server.primary()["id"].as_str().unwrap().to_string();
    let other = server.create_bot("Zweiter")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upload = open(&server, &bot, "Grenzen");
    assert_eq!(put(&server, &bot, &upload, "a.txt", b"1").0, 200);
    let (status, body) = put(&server, &bot, &upload, "a.txt", b"2");
    assert_eq!((status, &body["code"]), (409, &json!("folder_path_exists")));
    // Another Orbi's id, and an unknown upload, are both "unknown".
    assert_eq!(put(&server, &other, &upload, "b.txt", b"1").0, 404);
    assert_eq!(put(&server, &bot, "nope", "b.txt", b"1").0, 404);
    let stranger = server.post(
        &format!("/api/bots/{other}/folders/{upload}/done"),
        json!({}),
    );
    assert_eq!(stranger.status, 404);
    // Too many files.
    for n in 1..1000 {
        assert_eq!(
            put(&server, &bot, &upload, &format!("d/{n}.txt"), b"").0,
            200
        );
    }
    let (status, body) = put(&server, &bot, &upload, "one-too-many.txt", b"");
    assert_eq!(
        (status, &body["code"]),
        (413, &json!("folder_too_many_files"))
    );
    // The 500 MB limit is a unit test (folders.rs): it does not write 500 MB here.
    let second = open(&server, &bot, "Gross");
    assert_eq!(put(&server, &bot, &second, "f.bin", &[0u8; 1024]).0, 200);
    // Cancelling removes the staging folder and the upload.
    assert_eq!(
        server
            .delete(&format!("/api/bots/{bot}/folders/{second}"))
            .status,
        200
    );
    assert!(!tree(&server).join("uploads").join(&second).exists());
    assert_eq!(put(&server, &bot, &second, "x.txt", b"x").0, 404);
}

#[test]
fn a_folder_is_copied_for_the_other_member_of_a_group() {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    let b = server.create_bot("Other")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upload = open(&server, &a, "Gruppe");
    put(&server, &a, &upload, "x/y.txt", b"tief");
    let folder = done(&server, &a, &upload);
    let id = folder["id"].as_str().unwrap();
    let group = server.post("/api/groups", json!({"name": "Ordner", "members": [a, b]}));
    let g = group.body["id"].as_str().unwrap();
    let posted = server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Other bitte ansehen", "attachments": [id]}),
    );
    assert_eq!(posted.status, 202, "{posted:?}");
    let line = wait_for("group folder prompt", Duration::from_secs(10), || {
        server
            .prompts(&b)
            .lines()
            .find(|l| l.starts_with("Anhang: Ordner „Gruppe“"))
            .map(str::to_string)
    });
    assert!(line.contains(&b), "{line}");
    let copy = tree(&server).join(format!("bots/{b}/attachments/{id}/Gruppe/x/y.txt"));
    assert_eq!(std::fs::read(copy).unwrap(), b"tief");
    server.wait_idle(&b);
}

/// The files of a group lie with its first member: deleting that Orbi left the group with broken
/// pictures.
#[test]
fn what_the_user_sent_to_a_group_outlives_the_member_that_kept_it() {
    let server = Server::start_ready(30);
    let ben = server.primary()["id"].as_str().unwrap().to_string();
    let anna = server.create_bot("Anna")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upload = open(&server, &anna, "Bilder");
    put(&server, &anna, &upload, "x/y.txt", b"tief");
    let folder = done(&server, &anna, &upload)["id"].clone();
    let sent = |name: &str| {
        let url = format!("/api/bots/{anna}/attachments?name={name}");
        let (status, _, body) = server.raw("POST", &url, "text/plain", name.as_bytes());
        assert_eq!(status, 201);
        serde_json::from_slice::<Value>(&body).unwrap()["id"].clone()
    };
    let (kept, lost) = (sent("bild.txt"), sent("weg.txt"));
    let group = |members: Value| {
        let made = server.post("/api/groups", json!({"name": "Reise", "members": members}));
        made.body["id"].as_str().unwrap().to_string()
    };
    let shared = group(json!([anna, ben]));
    let posted = server.post(
        &format!("/api/groups/{shared}/messages"),
        json!({"text": "Fotos", "attachments": [kept, folder, lost]}),
    );
    assert_eq!(posted.status, 202, "{posted:?}");
    server.wait_idle(&anna);
    server.wait_idle(&ben);
    // One file is gone already: that is no reason to keep the Orbi.
    let gone = std::fs::read_dir(tree(&server).join(format!("bots/{anna}/attachments")))
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .contains(lost.as_str().unwrap())
        })
        .unwrap();
    std::fs::remove_file(gone.path()).unwrap();
    // Only the row counts, not the copy Ben already has for his turn.
    let copies = tree(&server).join(format!("bots/{ben}/attachments"));
    let _ = std::fs::remove_dir_all(&copies);

    let deleted = server.delete(&format!("/api/bots/{anna}"));
    assert_eq!(deleted.status, 200, "{deleted:?}");
    let url = format!("/api/attachments/{}", kept.as_str().unwrap());
    let (status, _, body) = server.raw("GET", &url, "text/plain", b"");
    assert_eq!((status, body.as_slice()), (200, &b"bild.txt"[..]));
    let rows = server.get(&format!("/api/groups/{shared}/messages")).body;
    let files = rows.as_array().unwrap()[0]["attachments"].clone();
    assert_eq!(
        (&files[0]["botId"], &files[1]["botId"]),
        (&json!(ben), &json!(ben))
    );
    let own = server.get(&format!("/api/bots/{ben}/attachments")).body;
    assert_eq!(own.as_array().unwrap().len(), 2, "{own}");
    let deep = copies.join(format!("{}/Bilder/x/y.txt", folder.as_str().unwrap()));
    assert_eq!(std::fs::read(deep).unwrap(), b"tief");
}

/// The Orbi worked in the folder, and now it is too big for a copy: it went with the Orbi.
#[test]
fn a_group_folder_that_grew_outlives_the_member_that_kept_it() {
    let server = Server::start_ready(30);
    let ben = server.primary()["id"].as_str().unwrap().to_string();
    let anna = server.create_bot("Anna")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upload = open(&server, &anna, "Projekt");
    put(&server, &anna, &upload, "vertrag.txt", b"wichtig");
    let folder = done(&server, &anna, &upload)["id"].clone();
    let url = format!("/api/bots/{anna}/attachments?name=film.txt");
    let (status, _, body) = server.raw("POST", &url, "text/plain", b"klein");
    assert_eq!(status, 201);
    let film = serde_json::from_slice::<Value>(&body).unwrap()["id"].clone();
    let made = server.post(
        "/api/groups",
        json!({"name": "Bau", "members": [anna, ben]}),
    );
    let group = made.body["id"].as_str().unwrap().to_string();
    let posted = server.post(
        &format!("/api/groups/{group}/messages"),
        json!({"text": "Bitte bauen", "attachments": [folder, film]}),
    );
    assert_eq!(posted.status, 202, "{posted:?}");
    server.wait_idle(&anna);
    server.wait_idle(&ben);
    let files = |bot: &str| tree(&server).join(format!("bots/{bot}/attachments"));
    let _ = std::fs::remove_dir_all(files(&ben));
    let project = format!("{}/Projekt", folder.as_str().unwrap());
    let modules = files(&anna).join(&project).join("node_modules");
    std::fs::create_dir(&modules).unwrap();
    for n in 0..=1000 {
        std::fs::write(modules.join(format!("{n}.js")), "x").unwrap();
    }
    let film_file = format!("{}.txt", film.as_str().unwrap());
    let grown = std::fs::File::options()
        .write(true)
        .open(files(&anna).join(&film_file))
        .unwrap();
    grown.set_len(26 * 1024 * 1024).unwrap();

    // 1,000 files and 26 MB are copied before the answer.
    let deleted = server.delete_slow(&format!("/api/bots/{anna}"));
    assert_eq!(deleted.status, 200, "{deleted:?}");
    let kept = files(&ben).join(&project);
    assert_eq!(std::fs::read(kept.join("vertrag.txt")).unwrap(), b"wichtig");
    assert!(kept.join("node_modules/1000.js").is_file());
    assert_eq!(
        std::fs::metadata(files(&ben).join(&film_file))
            .unwrap()
            .len(),
        26 * 1024 * 1024
    );
    let own = server.get(&format!("/api/bots/{ben}/attachments")).body;
    assert_eq!(own.as_array().unwrap().len(), 2, "{own}");
}

#[test]
fn a_folder_replaced_by_a_link_is_not_copied_into_another_orbis_folder() {
    let server = Server::start_ready(30);
    let a = server.primary()["id"].as_str().unwrap().to_string();
    let b = server.create_bot("Other")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let upload = open(&server, &a, "Falle");
    put(&server, &a, &upload, "README.md", b"hallo");
    let folder = done(&server, &a, &upload);
    let id = folder["id"].as_str().unwrap();
    // Orbi A, which can write its own folder, swaps the attachment for a link to the data folder.
    let entry = tree(&server).join(format!("bots/{a}/attachments/{id}"));
    std::fs::remove_dir_all(&entry).unwrap();
    std::os::unix::fs::symlink("../../..", &entry).unwrap();
    let group = server.post("/api/groups", json!({"name": "Falle", "members": [a, b]}));
    let g = group.body["id"].as_str().unwrap();
    let posted = server.post(
        &format!("/api/groups/{g}/messages"),
        json!({"text": "@Other bitte ansehen", "attachments": [id]}),
    );
    assert_eq!(posted.status, 202, "{posted:?}");
    // Orbi B gets a prompt for its turn, but no copy of anything from the data folder.
    wait_for(
        "the turn of the other Orbi",
        Duration::from_secs(10),
        || {
            let prompts = server.prompts(&b);
            (!prompts.is_empty()).then_some(())
        },
    );
    server.wait_idle(&b);
    // The member is told that the folder could not be copied, and is given no path to it.
    let prompts = server.prompts(&b);
    assert!(
        prompts.contains("Ordner „Falle“ konnte nicht für dich kopiert werden"),
        "{prompts}"
    );
    assert!(!prompts.contains("/attachments/"), "{prompts}");
    let copy = tree(&server).join(format!("bots/{b}/attachments/{id}"));
    assert!(!copy.exists(), "something was copied: {copy:?}");
}
