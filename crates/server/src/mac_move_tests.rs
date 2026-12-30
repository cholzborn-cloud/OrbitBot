use super::*;
use crate::runner::{test_app, test_app_in};
use std::os::unix::fs::symlink;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

/// What the stand-in Mac does wrong.
#[derive(Default)]
struct Faults {
    /// The connection ends without an answer on this many pieces.
    drop_pieces: u32,
    wrong_sum: bool,
    full: bool,
    old_app: bool,
    /// The folder of the arrived file was moved or deleted.
    no_folder: bool,
    /// Appended to this file when the first piece arrives.
    change: Option<PathBuf>,
}

#[derive(Default)]
struct Mac {
    faults: Faults,
    /// Received and not yet named, by job id.
    parts: std::collections::HashMap<String, Vec<u8>>,
    /// Arrived files by path.
    files: std::collections::HashMap<String, Vec<u8>>,
    /// The offset of every piece taken.
    offsets: Vec<u64>,
}

impl Mac {
    fn reply(&mut self, route: &str, body: &[u8]) -> Option<(u16, Value)> {
        if route.starts_with("/mac/info") {
            return Some((200, json!({ "name": "Test" })));
        }
        if self.faults.old_app {
            return Some((404, json!({ "error": "Unknown bridge request" })));
        }
        if let Some(query) = route.strip_prefix("/mac/transfer/chunk?") {
            let value = |key: &str| {
                query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix(key))
                    .unwrap_or_default()
                    .to_string()
            };
            if let Some(path) = self.faults.change.take() {
                let mut text = fs::read(&path).unwrap();
                text.extend_from_slice(b"more");
                fs::write(path, text).unwrap();
            }
            let part = self.parts.entry(value("id=")).or_default();
            // The first piece of a broken connection is kept, the answer is lost.
            let offset: u64 = value("offset=").parse().unwrap();
            if offset == part.len() as u64 {
                part.extend_from_slice(body);
                self.offsets.push(offset);
            }
            let there = part.len();
            if self.faults.drop_pieces > 0 {
                self.faults.drop_pieces -= 1;
                return None;
            }
            return Some((200, json!({ "offset": there })));
        }
        let request: Value = serde_json::from_slice(body).unwrap();
        let text = |key: &str| request[key].as_str().unwrap_or_default().to_string();
        let (path, id, sum) = (text("path"), text("id"), text("sha1"));
        let have = |files: &std::collections::HashMap<String, Vec<u8>>| {
            files
                .get(&path)
                .is_some_and(|bytes| crate::attachments::sha1_hex(bytes) == sum)
        };
        if self.faults.no_folder && request["check"] == true {
            return Some((404, json!({ "error": format!("Folder not found: {path}") })));
        }
        if have(&self.files) {
            return Some((200, json!({ "done": true, "path": path })));
        }
        if request["step"] == "begin" {
            if request["check"] == true {
                return Some((200, json!({ "done": false })));
            }
            if self.faults.full {
                return Some((507, json!({ "error": "Der Mac ist fast voll." })));
            }
            let offset = self.parts.get(&id).map_or(0, Vec::len);
            return Some((200, json!({ "offset": offset })));
        }
        let part = self.parts.remove(&id).unwrap_or_default();
        if self.faults.wrong_sum || crate::attachments::sha1_hex(&part) != sum {
            return Some((422, json!({ "error": "Size or checksum differ" })));
        }
        self.files.insert(path.clone(), part);
        Some((200, json!({ "done": true, "path": path })))
    }
}

/// Answers on a socket in the server's Mac folder, until the task is aborted.
fn connect(app: &App, mac: &Arc<Mutex<Mac>>) -> tokio::task::JoinHandle<()> {
    fs::create_dir_all(&app.cfg.mac_socket_dir).unwrap();
    let socket = app.cfg.mac_socket_dir.join("m.sock");
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(socket).unwrap();
    let mac = mac.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            let (route, body) = loop {
                let n = stream.read(&mut chunk).await.unwrap_or(0);
                data.extend_from_slice(&chunk[..n]);
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).into_owned();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .map_or(0, |v| v.parse().unwrap());
                    if data.len() >= end + 4 + length {
                        let route = head.split_whitespace().nth(1).unwrap_or_default();
                        break (route.to_string(), data[end + 4..].to_vec());
                    }
                }
                if n == 0 {
                    break (String::new(), Vec::new());
                }
            };
            if route.is_empty() {
                continue;
            }
            let answer = lock(&mac).reply(&route, &body);
            if let Some((status, value)) = answer {
                let value = value.to_string();
                let answer = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{value}",
                    value.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        }
    })
}

const BOT: &str = "b1";

struct Rig {
    app: Arc<App>,
    mac: Arc<Mutex<Mac>>,
    work: PathBuf,
}

fn rig() -> Rig {
    let app = test_app();
    let work = PathBuf::from(&app.pc.workspace).canonicalize().unwrap();
    Rig {
        app,
        mac: Arc::default(),
        work,
    }
}

impl Rig {
    fn file(&self, name: &str, size: usize) -> PathBuf {
        let path = self.work.join(name);
        fs::write(
            &path,
            (0..size).map(|n| (n % 251) as u8).collect::<Vec<_>>(),
        )
        .unwrap();
        path
    }

    fn job(&self, path: &Path) -> Job {
        create(
            &self.app,
            BOT,
            path.to_str().unwrap(),
            "~/OrbitBot/Test/out.bin",
        )
        .unwrap()
    }

    fn now(&self, job_of: &Job) -> Job {
        job(&self.app.cfg.data_dir, &job_of.id).unwrap()
    }

    /// One pass, also over jobs that wait for a later time.
    async fn pass(&self) {
        let data = &self.app.cfg.data_dir;
        for mut job in jobs(data) {
            job.retry_at = 0;
            save(data, &job).unwrap();
        }
        run_due(&self.app).await;
    }

    fn arrived(&self) -> Option<Vec<u8>> {
        lock(&self.mac)
            .files
            .get("~/OrbitBot/Test/out.bin")
            .cloned()
    }

    fn link(&self, job: &Job) -> PathBuf {
        link_of(&self.app.cfg.data_dir, &job.id)
    }
}

const BIG: usize = 2 * CHUNK + 17;

#[tokio::test]
async fn a_file_arrives_checked_and_only_then_leaves_the_work_folder() {
    let rig = rig();
    let file = rig.file("film.mp4", BIG);
    let content = fs::read(&file).unwrap();
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    assert!(rig.link(&job).exists(), "the second name is there at once");
    rig.pass().await;
    let done = rig.now(&job);
    assert_eq!(done.state, State::Done, "{}", done.note);
    assert_eq!(rig.arrived().unwrap(), content);
    assert!(!file.exists() && !rig.link(&job).exists());
    // Asked again after it left: the answer is that it is there.
    assert_eq!(rig.job(&file).state, State::Done);
    assert!(
        answer(&done)["message"]
            .as_str()
            .unwrap()
            .contains("geprüft")
    );
}

#[tokio::test]
async fn a_broken_connection_keeps_the_file_and_goes_on_where_it_stopped() {
    let rig = rig();
    let file = rig.file("a.bin", BIG);
    lock(&rig.mac).faults.drop_pieces = 1;
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    rig.pass().await;
    let waiting = rig.now(&job);
    assert_eq!(waiting.state, State::Waiting);
    assert!(waiting.note.contains("abgebrochen"), "{}", waiting.note);
    assert!(file.exists() && rig.arrived().is_none());
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert_eq!(
        lock(&rig.mac).offsets,
        [0, CHUNK as u64, 2 * CHUNK as u64],
        "no piece twice"
    );
}

#[tokio::test]
async fn a_wrong_checksum_never_deletes() {
    let rig = rig();
    let file = rig.file("a.bin", 100);
    lock(&rig.mac).faults.wrong_sum = true;
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    for _ in 0..TRIES {
        rig.pass().await;
    }
    assert_eq!(rig.now(&job).state, State::Failed);
    assert!(file.exists() && rig.arrived().is_none());
    assert!(
        rig.link(&job).exists(),
        "a failed job keeps its second name"
    );
    // A second call tries again.
    lock(&rig.mac).faults.wrong_sum = false;
    let again = rig.job(&file);
    rig.pass().await;
    assert_eq!(rig.now(&again).state, State::Done);
}

#[tokio::test]
async fn a_full_or_old_mac_keeps_the_file_waiting() {
    for (full, word) in [(true, "voll"), (false, "zu alt")] {
        let rig = rig();
        let file = rig.file("a.bin", 100);
        lock(&rig.mac).faults = Faults {
            full,
            old_app: !full,
            ..Faults::default()
        };
        let _mac = connect(&rig.app, &rig.mac);
        let job = rig.job(&file);
        rig.pass().await;
        let waiting = rig.now(&job);
        assert_eq!(waiting.state, State::Waiting);
        assert!(waiting.note.contains(word), "{}", waiting.note);
        assert!(waiting.retry_at > now(), "not every tick");
        assert!(file.exists() && rig.link(&job).exists());
    }
}

#[tokio::test]
async fn without_a_mac_it_waits_and_a_removed_file_is_still_delivered() {
    let rig = rig();
    let file = rig.file("a.bin", 100);
    let content = fs::read(&file).unwrap();
    let job = rig.job(&file);
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Waiting);
    assert!(
        answer(&rig.now(&job))["message"]
            .as_str()
            .unwrap()
            .contains("nicht verbunden")
    );
    // The Orbi (or the cleanup of tmp) removes it meanwhile.
    fs::remove_file(&file).unwrap();
    let _mac = connect(&rig.app, &rig.mac);
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert_eq!(rig.arrived().unwrap(), content);
}

#[tokio::test]
async fn a_failed_job_keeps_the_only_copy() {
    let rig = rig();
    let file = rig.file("a.bin", 100);
    lock(&rig.mac).faults.wrong_sum = true;
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    fs::remove_file(&file).unwrap();
    for _ in 0..TRIES {
        rig.pass().await;
    }
    assert_eq!(rig.now(&job).state, State::Failed);
    assert!(rig.link(&job).exists(), "it was the only copy");
    // The note put it back; gone once more, only the server holds it.
    assert!(file.exists());
    fs::remove_file(&file).unwrap();
    // A second call finds it although the file is gone from the work folder.
    lock(&rig.mac).faults.wrong_sum = false;
    let again = rig.job(&file);
    assert_eq!(
        (again.id.as_str(), again.note.as_str()),
        (job.id.as_str(), "")
    );
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert!(rig.arrived().is_some());
}

#[tokio::test]
async fn a_failed_file_is_told_put_back_and_tried_again_and_never_deleted() {
    let rig = rig();
    let bot = rig
        .app
        .db
        .create_bot("Orbi", None, "none", None, None, true);
    let file = rig.file("film.mp4", 100);
    let content = fs::read(&file).unwrap();
    lock(&rig.mac).faults.wrong_sum = true;
    let _mac = connect(&rig.app, &rig.mac);
    let job = create(
        &rig.app,
        &bot.id,
        file.to_str().unwrap(),
        "~/OrbitBot/Test/out.bin",
    )
    .unwrap();
    fs::remove_file(&file).unwrap();
    for _ in 0..TRIES {
        rig.pass().await;
    }
    let failed = rig.now(&job);
    assert_eq!(failed.state, State::Failed);
    assert!(failed.retry_at > now(), "tried again, not forgotten");
    assert_eq!(fs::read(&file).unwrap(), content, "back at its place");
    let said = || -> Vec<String> {
        rig.app
            .db
            .conn()
            .prepare("SELECT text FROM messages WHERE bot_id = ?1 ORDER BY id")
            .unwrap()
            .query_map([&bot.id], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(said().len(), 1, "{:?}", said());
    assert!(said()[0].contains("film.mp4") && said()[0].contains("nicht gelöscht"));
    // The day is over and the Mac is fine again.
    lock(&rig.mac).faults.wrong_sum = false;
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert_eq!(rig.arrived().unwrap(), content);
    assert_eq!(said().len(), 2, "{:?}", said());
    assert!(said()[1].contains("jetzt auf deinem Mac"));
}

#[tokio::test]
async fn cancel_leaves_the_file_with_the_orbi_and_replaces_nothing() {
    let rig = rig();
    let bot = rig
        .app
        .db
        .create_bot("Orbi", None, "none", None, None, true);
    let file = rig.file("keep.mp4", 100);
    let content = fs::read(&file).unwrap();
    let make = || {
        create(
            &rig.app,
            &bot.id,
            file.to_str().unwrap(),
            "~/OrbitBot/Test/out.bin",
        )
        .unwrap()
    };
    let job = make();
    assert_eq!(cancel(&rig.app, &job.id).unwrap(), "keep.mp4");
    assert_eq!(fs::read(&file).unwrap(), content);
    assert!(!rig.link(&job).exists() && jobs(&rig.app.cfg.data_dir).is_empty());
    // A worker that still holds the job does not bring it back.
    keep(&rig.app.cfg.data_dir, &job);
    assert!(jobs(&rig.app.cfg.data_dir).is_empty());
    // Another file took the name meanwhile: the held one comes back beside it.
    let job = make();
    fs::remove_file(&file).unwrap();
    fs::write(&file, b"newer").unwrap();
    assert_eq!(cancel(&rig.app, &job.id).unwrap(), "keep 2.mp4");
    assert_eq!(fs::read(&file).unwrap(), b"newer");
    assert_eq!(fs::read(rig.work.join("keep 2.mp4")).unwrap(), content);
    assert!(cancel(&rig.app, &job.id).is_err(), "gone");
}

#[tokio::test]
async fn an_orbi_sees_and_changes_only_its_own_moves() {
    use crate::{Bridged, api_mac_move_cancel, api_mac_move_retry, api_mac_moves};
    use axum::{Extension, extract::Path as Id, extract::State as With};
    let rig = rig();
    let db = &rig.app.db;
    let own = db.create_bot("Ava", None, "none", None, None, true);
    let other = db.create_bot("Bea", None, "none", None, None, false);
    let file = rig.file("private.pdf", 100);
    let make = |bot: &str| create(&rig.app, bot, file.to_str().unwrap(), "~/x/out.bin").unwrap();
    let job = make(&own.id);
    let by = |bot: &str| Some(Extension(Bridged(bot.to_string())));
    let list = async |by| api_mac_moves(With(rig.app.clone()), by).await.0;
    assert_eq!(list(by(&other.id)).await, json!([]));
    assert_eq!(list(by(&own.id)).await[0]["id"], job.id.as_str());
    assert_eq!(list(None).await[0]["id"], job.id.as_str(), "the user");
    // Another Orbi learns nothing and changes nothing, also about a move of a deleted one.
    let orphan = make("deleted");
    for id in [&job.id, &orphan.id] {
        let retried =
            api_mac_move_retry(With(rig.app.clone()), Id(id.clone()), by(&other.id)).await;
        assert_eq!(retried.unwrap_err().status, StatusCode::NOT_FOUND);
        let cancelled =
            api_mac_move_cancel(With(rig.app.clone()), Id(id.clone()), by(&other.id)).await;
        assert_eq!(cancelled.unwrap_err().status, StatusCode::NOT_FOUND);
    }
    assert!(rig.link(&job).exists() && rig.link(&orphan).exists());
    let cancelled =
        api_mac_move_cancel(With(rig.app.clone()), Id(job.id.clone()), by(&own.id)).await;
    assert_eq!(cancelled.unwrap().0["name"], "private.pdf");
}

#[tokio::test]
async fn a_file_from_tmp_goes_back_into_the_work_folder() {
    let rig = rig();
    let file = rig.file("t.mp4", 100);
    let content = fs::read(&file).unwrap();
    let job = rig.job(&file);
    // The local rig has no `$TMPDIR` of its own: the other place is given directly.
    let _one = lock(&JOBS);
    let data = &rig.app.cfg.data_dir;
    assert_eq!(
        hand_back(data, &job, &rig.work, "workspace/t.mp4").unwrap(),
        "t.mp4"
    );
    drop_job(data, &job.id).unwrap();
    assert_eq!(fs::read(rig.work.join("workspace/t.mp4")).unwrap(), content);
}

#[tokio::test]
async fn trying_again_takes_the_mac_that_is_there_now() {
    let rig = rig();
    let file = rig.file("m.mp4", 100);
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    let mut pinned = rig.now(&job);
    pinned.mac = Some("gone.sock".into());
    save(&rig.app.cfg.data_dir, &pinned).unwrap();
    retry(&rig.app, &job.id).unwrap();
    for _ in 0..200 {
        if rig.now(&job).state == State::Done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(rig.now(&job).state, State::Done);
    assert!(rig.arrived().is_some());
}

#[tokio::test]
async fn only_a_file_of_a_deleted_orbi_can_be_discarded() {
    let rig = rig();
    let bot = rig
        .app
        .db
        .create_bot("Orbi", None, "none", None, None, true);
    let file = rig.file("orphan.mp4", 100);
    let job = create(
        &rig.app,
        &bot.id,
        file.to_str().unwrap(),
        "~/OrbitBot/Test/out.bin",
    )
    .unwrap();
    assert!(discard(&rig.app, &job.id).is_err());
    assert!(discard(&rig.app, "../x").is_err());
    assert!(rig.link(&job).exists());
    rig.app.db.delete_bot(&bot.id).unwrap();
    assert_eq!(pending(&rig.app, None)[0]["orbi"], Value::Null);
    assert!(cancel(&rig.app, &job.id).is_err(), "no Orbi to keep it");
    assert!(rig.link(&job).exists(), "nothing goes on its own");
    discard(&rig.app, &job.id).unwrap();
    assert!(!rig.link(&job).exists() && pending(&rig.app, None).is_empty());
}

const ON_MAC: &str = "/Users/test/OrbitBot/Jörg/Film.mp4";

fn cards(app: &App, bot: &str) -> Vec<(i64, String, String)> {
    let mut found = Vec::new();
    for m in app.db.messages_page(bot, None, 100, None) {
        for f in m.attachments {
            found.push((m.id, m.text.clone(), f.mac_path.unwrap_or_default()));
        }
    }
    found
}

/// A file that arrives after the Orbi's answer gets one card at the bottom; nothing above changes.
#[tokio::test]
async fn a_file_that_arrives_later_gets_exactly_one_card_at_the_bottom() {
    let rig = rig();
    let bot = rig
        .app
        .db
        .create_bot("Jörg", None, "none", None, None, true)
        .id;
    let file = rig.file("Film.mp4", 100);
    let job = create(&rig.app, &bot, file.to_str().unwrap(), ON_MAC).unwrap();
    let answer = rig
        .app
        .db
        .add_bot_message_with(&bot, &format!("Kommt nach `{ON_MAC}`."), &[])
        .unwrap();
    // No Mac yet: no card. While the Orbi works on something else, none comes in between.
    rig.pass().await;
    assert!(cards(&rig.app, &bot).is_empty());
    rig.app.run_for_test(&bot);
    let _mac = connect(&rig.app, &rig.mac);
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Verified);
    assert!(cards(&rig.app, &bot).is_empty());
    // The Orbi rests: one card, below the answer, which stays as it was. Every pass reads the job from
    // the disk, as after a new start.
    rig.app.end_run_for_test(&bot);
    for _ in 0..3 {
        rig.pass().await;
    }
    let shown = cards(&rig.app, &bot);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].2, ON_MAC);
    assert!(shown[0].0 > answer.id);
    let kept = rig.app.db.message(answer.id).unwrap();
    assert_eq!((kept.text, kept.attachments.len()), (answer.text, 0));
    // Delivered a second time (the job is looked at from the start): still one.
    let mut twice = rig.now(&job);
    twice.carded = false;
    save(&rig.app.cfg.data_dir, &twice).unwrap();
    rig.pass().await;
    assert_eq!(cards(&rig.app, &bot).len(), 1);
}

/// The answer came with the card of the file already, its umlaut spelled the other way: no second.
#[tokio::test]
async fn a_moved_file_whose_card_is_there_gets_no_second_one() {
    let rig = rig();
    let bot = rig
        .app
        .db
        .create_bot("Jörg", None, "none", None, None, true)
        .id;
    let file = rig.file("Film.mp4", 100);
    let job = create(&rig.app, &bot, file.to_str().unwrap(), ON_MAC).unwrap();
    let other = ON_MAC.replace('ö', "o\u{308}");
    let card = result_files::register_on_mac(&rig.app, &bot, &other, 100).unwrap();
    rig.app
        .db
        .add_bot_message_with(&bot, "Fertig.", &[card])
        .unwrap();
    let _mac = connect(&rig.app, &rig.mac);
    rig.pass().await;
    assert!(rig.now(&job).carded);
    assert_eq!(cards(&rig.app, &bot).len(), 1);
    assert!(brought(&rig.app, &bot, &other, 0));
    assert!(!brought(&rig.app, &bot, "/Users/test/anderes.mp4", 0));
}

#[test]
fn every_computer_names_its_work_folder_and_tmp_its_own_way() {
    let dir = crate::runner::test_dir().canonicalize().unwrap();
    let docker =
        crate::computer::Computer::parse("docker", String::new(), PathBuf::new(), 0).unwrap();
    let app = crate::runner::test_app_on(dir.join("docker"), docker);
    let bots = app.cfg.data_dir.join("bots").join(BOT);
    for (seen, below) in [
        ("/orbitbot/workspace/a/b.mp4", "workspace/a/b.mp4"),
        ("/orbitbot/tmp/c.mp4", "tmp/c.mp4"),
    ] {
        assert_eq!(
            locate(&app, BOT, seen).unwrap(),
            (bots.clone(), below.into())
        );
    }
    for refused in [
        "/orbitbot/attachments/x",
        "/orbitbot/MEMORY.md",
        "/orbitbot/home/x",
        "/orbitbot/workspace",
        "/etc/hosts",
    ] {
        assert!(locate(&app, BOT, refused).is_err(), "{refused}");
    }

    let mut mac =
        crate::computer::Computer::parse("local", String::new(), PathBuf::new(), 0).unwrap();
    mac.kind = crate::computer::Kind::Mac;
    mac.mac = crate::computer::MacRoots::open(
        &dir.join("mac"),
        &dir.join("programs"),
        &dir.join("tmproot"),
    )
    .unwrap();
    let app = crate::runner::test_app_on(dir.join("mac"), mac);
    let own = app.bot_dir(BOT);
    let workspace = own.join("workspace/v.mp4");
    assert_eq!(
        locate(&app, BOT, workspace.to_str().unwrap()).unwrap(),
        (own.clone(), "workspace/v.mp4".into())
    );
    let tmp = app.pc.mac.tmp.join(BOT).join("t.mp4");
    assert_eq!(
        locate(&app, BOT, tmp.to_str().unwrap()).unwrap(),
        (app.pc.mac.tmp.clone(), format!("{BOT}/t.mp4"))
    );
    let other = app.pc.mac.tmp.join("b2/t.mp4");
    assert!(locate(&app, BOT, other.to_str().unwrap()).is_err());
    assert!(locate(&app, BOT, own.join("attachments/x").to_str().unwrap()).is_err());
}

#[tokio::test]
async fn links_attachments_and_other_folders_are_refused() {
    let rig = rig();
    let outside = rig.app.cfg.data_dir.join("secret.txt");
    fs::write(&outside, "secret").unwrap();
    symlink(&outside, rig.work.join("link")).unwrap();
    symlink(&rig.app.cfg.data_dir, rig.work.join("dir-link")).unwrap();
    fs::create_dir_all(rig.work.join("attachments")).unwrap();
    fs::write(rig.work.join("attachments/x"), "x").unwrap();
    for path in [
        rig.work.join("link"),
        rig.work.join("dir-link/secret.txt"),
        rig.work.join("attachments/x"),
        rig.work.join("../secret.txt"),
        outside.clone(),
        rig.work.clone(),
    ] {
        let refused = create(&rig.app, BOT, path.to_str().unwrap(), "~/x");
        assert!(refused.is_err(), "{}", path.display());
    }
    assert!(jobs(&rig.app.cfg.data_dir).is_empty());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}

#[tokio::test]
async fn a_folder_swapped_for_a_link_after_the_job_deletes_nothing() {
    let rig = rig();
    fs::create_dir_all(rig.work.join("sub")).unwrap();
    let file = rig.file("sub/a.bin", 100);
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    // The user's folder holds a file of the same name, and the work folder now points there.
    let users = rig.app.cfg.data_dir.join("users");
    fs::create_dir_all(&users).unwrap();
    fs::write(users.join("a.bin"), "the user's").unwrap();
    fs::rename(rig.work.join("sub"), rig.work.join("sub-old")).unwrap();
    symlink(&users, rig.work.join("sub")).unwrap();
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert_eq!(
        fs::read_to_string(users.join("a.bin")).unwrap(),
        "the user's"
    );
    assert!(rig.work.join("sub-old/a.bin").exists());
}

#[tokio::test]
async fn a_file_that_changes_on_the_way_stays_until_the_new_content_arrived() {
    let rig = rig();
    let file = rig.file("a.bin", BIG);
    lock(&rig.mac).faults.change = Some(file.clone());
    let _mac = connect(&rig.app, &rig.mac);
    let job = rig.job(&file);
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Waiting);
    assert!(file.exists() && rig.arrived().is_none());
    let changed = fs::read(&file).unwrap();
    // The stand-in holds the pieces of the old content: its checksum refuses them once.
    rig.pass().await;
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Done, "{}", rig.now(&job).note);
    assert_eq!(rig.arrived().unwrap(), changed);
}

#[tokio::test]
async fn a_working_orbi_keeps_its_copy_and_a_restart_still_removes_it() {
    let rig = rig();
    let file = rig.file("a.bin", 100);
    let _mac = connect(&rig.app, &rig.mac);
    rig.app.run_for_test(BOT);
    let job = rig.job(&file);
    rig.pass().await;
    assert_eq!(rig.now(&job).state, State::Verified);
    assert!(file.exists() && rig.arrived().is_some());
    // The server starts again: the job is on the disk.
    let again = test_app_in_same(&rig);
    let _mac = connect(&again, &rig.mac);
    run_due(&again).await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert!(!file.exists() && !rig.link(&job).exists());
}

/// A second server on the same data folder, without emptying it.
fn test_app_in_same(rig: &Rig) -> Arc<App> {
    test_app_in(rig.app.cfg.data_dir.clone())
}

#[tokio::test]
async fn a_copy_that_left_the_mac_or_a_replaced_file_is_not_deleted() {
    // The user removed the Mac's copy before the Orbi's was deleted.
    let rig = rig();
    let file = rig.file("a.bin", 100);
    let _mac = connect(&rig.app, &rig.mac);
    rig.app.run_for_test(BOT);
    let job = rig.job(&file);
    rig.pass().await;
    lock(&rig.mac).files.clear();
    let again = test_app_in_same(&rig);
    let _mac = connect(&again, &rig.mac);
    run_due(&again).await;
    assert_eq!(rig.now(&job).state, State::Failed);
    assert!(file.exists());

    // Another file under the same name stays; only what was delivered goes.
    let rig = self::rig();
    let file = rig.file("b.bin", 100);
    let _mac = connect(&rig.app, &rig.mac);
    rig.app.run_for_test(BOT);
    let job = rig.job(&file);
    rig.pass().await;
    fs::remove_file(&file).unwrap();
    fs::write(&file, "newer").unwrap();
    let again = test_app_in_same(&rig);
    let _mac = connect(&again, &rig.mac);
    // Removing a name changed the file's stamp: the first pass only looks at it again.
    run_due(&again).await;
    run_due(&again).await;
    assert_eq!(rig.now(&job).state, State::Done);
    assert_eq!(fs::read_to_string(&file).unwrap(), "newer");
}

#[tokio::test]
async fn a_folder_that_left_the_mac_ends_the_job_but_an_unplugged_drive_does_not() {
    for unplugged in [false, true] {
        let rig = rig();
        let file = rig.file("a.bin", 100);
        let _mac = connect(&rig.app, &rig.mac);
        rig.app.run_for_test(BOT);
        let job = rig.job(&file);
        rig.pass().await;
        let mut there = rig.now(&job);
        assert_eq!(there.state, State::Verified, "{}", there.note);
        if unplugged {
            there.path = Some("/Volumes/Stick/out.bin".into());
            save(&rig.app.cfg.data_dir, &there).unwrap();
        }
        lock(&rig.mac).faults.no_folder = true;
        let again = test_app_in_same(&rig);
        let _mac = connect(&again, &rig.mac);
        run_due(&again).await;
        let left = rig.now(&job);
        if unplugged {
            assert_eq!(left.state, State::Verified);
            assert!(left.retry_at > now() && left.retry_at < i64::MAX);
        } else {
            assert_eq!(left.state, State::Failed);
            assert!(
                left.note.contains("nicht mehr an ihrem Ort"),
                "{}",
                left.note
            );
            assert_eq!(left.retry_at, i64::MAX, "no further try on its own");
        }
        assert!(file.exists() && rig.link(&job).exists());
    }
}

#[test]
fn the_default_place_is_one_folder_per_orbi() {
    assert_eq!(default_target("Schule", "a.mp4"), "~/OrbitBot/Schule/a.mp4");
    assert_eq!(default_target("../x/y", "a"), "~/OrbitBot/x y/a");
    assert_eq!(default_target("..", "a"), "~/OrbitBot/Orbi/a");
}

/// A file over 200 MB against the real code of the Mac app, with the memory the server takes.
/// First: `ORBITBOT_TEST_BRIDGE=<dir>/b.sock cargo test --manifest-path apps/macos/Cargo.toml
/// serve_for_the_server -- --ignored`, then this with the same variable.
#[tokio::test]
#[ignore = "needs the Mac app's serve_for_the_server running"]
async fn a_large_file_through_the_real_bridge() {
    let bridge = PathBuf::from(std::env::var("ORBITBOT_TEST_BRIDGE").unwrap());
    let rig = rig();
    fs::create_dir_all(&rig.app.cfg.mac_socket_dir).unwrap();
    symlink(&bridge, rig.app.cfg.mac_socket_dir.join("real.sock")).unwrap();
    let out = bridge.parent().unwrap().join("on-the-mac");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    let out = out.canonicalize().unwrap();
    let size: u64 = 300 * 1024 * 1024;
    let file = rig.work.join("big.mp4");
    {
        use std::io::Write;
        let mut writer = File::create(&file).unwrap();
        let mut block = vec![0u8; 1024 * 1024];
        for n in 0..size / (1024 * 1024) {
            for (i, byte) in block.iter_mut().enumerate() {
                *byte = ((i as u64 * 31 + n * 7) % 251) as u8;
            }
            writer.write_all(&block).unwrap();
        }
    }
    let sum = measure(&file).unwrap().1.unwrap();
    let rss = || {
        let out = std::process::Command::new("/bin/ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .unwrap()
            / 1024
    };
    let before = rss();
    let peak = Arc::new(std::sync::atomic::AtomicU64::new(before));
    let seen = peak.clone();
    let watch = std::thread::spawn(move || {
        while Arc::strong_count(&seen) > 1 {
            seen.fetch_max(rss(), std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let started = std::time::Instant::now();
    let target = out.join("big.mp4");
    let job = create(
        &rig.app,
        BOT,
        file.to_str().unwrap(),
        target.to_str().unwrap(),
    )
    .unwrap();
    run_due(&rig.app).await;
    let took = started.elapsed();
    let most = peak.load(std::sync::atomic::Ordering::Relaxed);
    drop(peak);
    watch.join().unwrap();
    let done = rig.now(&job);
    assert_eq!(done.state, State::Done, "{}", done.note);
    assert_eq!(measure(&target).unwrap().1.unwrap(), sum);
    assert!(!file.exists());
    println!(
        "{size} bytes in {:.1} s; server memory {before} MB before, {most} MB at most",
        took.as_secs_f32()
    );
    File::create(bridge.with_extension("stop")).unwrap();
    fs::remove_dir_all(out).unwrap();
}
