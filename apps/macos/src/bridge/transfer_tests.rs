use super::*;
use std::os::unix::net::UnixStream;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ob-transfer-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn sum_of(bytes: &[u8], dir: &Path) -> String {
    let file = dir.join("sum-input");
    fs::write(&file, bytes).unwrap();
    let sum = sha1(File::open(&file).unwrap()).unwrap();
    fs::remove_file(file).unwrap();
    sum
}

fn ask(path: &Path, size: usize, sum: &str) -> Value {
    json!({ "id": "a1", "path": path.display().to_string(), "size": size, "sha1": sum })
}

fn put(path: &Path, offset: u64, bytes: &[u8]) -> Result<Value, Failure> {
    let head = Head {
        method: "POST".into(),
        path: "/mac/transfer/chunk".into(),
        query: format!(
            "id=a1&path={}&offset={offset}",
            path.display()
                .to_string()
                .replace('/', "%2F")
                .replace(' ', "%20")
        ),
        content_length: bytes.len(),
        rest: Vec::new(),
    };
    chunk(&mut &bytes[..], &head, &Access::default(), &|| false)
}

fn open_begin(request: &Value) -> Result<Value, Failure> {
    begin(request, &Access::default(), |_, _| true)
}

fn end(request: &Value) -> Result<Value, Failure> {
    finish(request, &Access::default(), &|| false)
}

#[test]
fn a_broken_transfer_goes_on_where_it_stopped() {
    let dir = temp("resume");
    let target = dir.join("Film.mp4");
    let bytes = b"0123456789abcdef".repeat(1000);
    let request = ask(&target, bytes.len(), &sum_of(&bytes, &dir));
    assert_eq!(open_begin(&request).unwrap()["offset"], 0);
    assert_eq!(put(&target, 0, &bytes[..5000]).unwrap()["offset"], 5000);
    // The connection breaks here. Nothing has the final name yet.
    assert!(!target.exists());
    assert_eq!(open_begin(&request).unwrap()["offset"], 5000);
    // A piece for another place changes nothing.
    assert_eq!(put(&target, 0, b"xxxx").unwrap()["offset"], 5000);
    assert_eq!(
        put(&target, 5000, &bytes[5000..]).unwrap()["offset"],
        bytes.len()
    );
    let done = end(&request).unwrap();
    assert_eq!(done["path"], target.display().to_string());
    assert_eq!(fs::read(&target).unwrap(), bytes);
    // The answer was lost: asking again finds the file instead of making a second one.
    assert_eq!(end(&request).unwrap()["done"], true);
    assert_eq!(open_begin(&request).unwrap()["done"], true);
    let mut check = request.clone();
    check["check"] = json!(true);
    assert_eq!(open_begin(&check).unwrap()["done"], true);
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        1,
        "no part, no second file"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_keys_of_the_app_take_no_file_also_not_through_a_link() {
    let keys = crate::bridge::keys_folder().unwrap();
    fs::create_dir_all(&keys).unwrap();
    let dir = temp("keys");
    let link = dir.join("link");
    std::os::unix::fs::symlink(&keys, &link).unwrap();
    for folder in [&keys, &link] {
        let target = folder.join("transfer-test.bin");
        // The piece alone, without the step before it, and the steps themselves.
        assert_eq!(put(&target, 0, b"new").unwrap_err().0, 403);
        let request = ask(&target, 3, &sum_of(b"new", &dir));
        assert_eq!(open_begin(&request).unwrap_err().0, 403);
        assert_eq!(end(&request).unwrap_err().0, 403);
        assert!(!target.exists() && !keys.join(".orbitbot-a1.part").exists());
    }
    fs::remove_dir_all(dir).unwrap();
}

/// `d` becomes a link to `outside`.
fn swap(dir: &Path) {
    fs::rename(dir.join("d"), dir.join("old")).unwrap();
    std::os::unix::fs::symlink(dir.join("outside"), dir.join("d")).unwrap();
}

#[test]
fn a_folder_swapped_for_a_link_after_the_check_leads_nowhere() {
    let dir = temp("swap");
    let (d, outside) = (dir.join("d"), dir.join("outside"));
    fs::create_dir_all(&d).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let target = d.join("a.plist");
    let head = Head {
        method: "POST".into(),
        path: "/mac/transfer/chunk".into(),
        query: format!(
            "id=a1&path={}&offset=0",
            target.display().to_string().replace('/', "%2F")
        ),
        content_length: 3,
        rest: Vec::new(),
    };
    // Asked between the check of the folder and the first write.
    chunk(&mut &b"new"[..], &head, &Access::default(), &|| {
        swap(&dir);
        false
    })
    .unwrap();
    let parts = |folder: &str| fs::read_dir(dir.join(folder)).unwrap().count();
    assert_eq!((parts("outside"), parts("old")), (0, 1), "the piece");
    // The same before the name is given, with a part that came to the wrong place earlier.
    fs::remove_file(&d).unwrap();
    fs::rename(dir.join("old"), &d).unwrap();
    fs::write(outside.join(".orbitbot-a1.part"), "new").unwrap();
    let request = ask(&target, 3, &sum_of(b"new", &dir));
    finish(&request, &Access::default(), &|| {
        swap(&dir);
        false
    })
    .unwrap();
    assert!(!outside.join("a.plist").exists(), "the name");
    assert_eq!(fs::read(dir.join("old/a.plist")).unwrap(), b"new");
    assert_eq!((parts("outside"), parts("old")), (1, 1));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_wrong_checksum_gives_no_file() {
    let dir = temp("sum");
    let target = dir.join("a.bin");
    let request = ask(&target, 4, &sum_of(b"good", &dir));
    put(&target, 0, b"baad").unwrap();
    assert_eq!(end(&request).unwrap_err().0, 422);
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        0,
        "the part is gone, too"
    );
    // Too short is refused the same way.
    put(&target, 0, b"go").unwrap();
    assert_eq!(end(&request).unwrap_err().0, 422);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nothing_is_replaced_also_when_the_name_appears_meanwhile() {
    let dir = temp("names");
    let target = dir.join("Mein Film.mp4");
    let request = ask(&target, 3, &sum_of(b"new", &dir));
    put(&target, 0, b"new").unwrap();
    fs::write(&target, b"the user's own").unwrap();
    std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("Mein Film 2.mp4")).unwrap();
    let done = end(&request).unwrap();
    assert_eq!(
        done["path"],
        dir.join("Mein Film 3.mp4").display().to_string()
    );
    assert_eq!(fs::read(&target).unwrap(), b"the user's own");
    assert!(!dir.join("nowhere").exists(), "no link was followed");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_full_mac_refuses_and_a_link_as_part_is_not_written() {
    let dir = temp("full");
    let target = dir.join("big.bin");
    let request = ask(
        &target,
        20 * 1024 * 1024,
        "0000000000000000000000000000000000000000",
    );
    assert_eq!(
        begin(&request, &Access::default(), |_, _| false)
            .unwrap_err()
            .0,
        507
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::write(dir.join("victim"), b"keep").unwrap();
    std::os::unix::fs::symlink(dir.join("victim"), dir.join(".orbitbot-a1.part")).unwrap();
    assert!(put(&target, 4, b"evil").is_err());
    assert_eq!(fs::read(dir.join("victim")).unwrap(), b"keep");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn paused_and_closed_places_take_nothing() {
    let dir = temp("closed");
    let own = dir.join("own");
    fs::create_dir_all(&own).unwrap();
    let access = Access {
        peer: 1,
        native: false,
        own: Some(own.clone()),
    };
    let request = ask(&own.join("x"), 1, "00");
    assert_eq!(begin(&request, &access, |_, _| true).unwrap_err().0, 403);
    let ok = ask(&dir.join("y"), 1, "00");
    put(&dir.join("y"), 0, b"y").unwrap();
    assert!(finish(&ok, &access, &|| true).is_err());
    assert!(!dir.join("y").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_server_on_this_mac_hands_its_file_over_as_a_copy() {
    let dir = temp("native");
    let own = dir.join("own");
    fs::create_dir_all(own.join("outgoing")).unwrap();
    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();
    fs::write(own.join("outgoing/j1"), b"video").unwrap();
    let access = Access {
        peer: 1,
        native: true,
        own: Some(own.clone()),
    };
    let target = out.join("v.mp4");
    let mut request = ask(&target, 5, &sum_of(b"video", &dir));
    // A file outside OrbitBot's folder is not taken this way.
    fs::write(dir.join("elsewhere"), b"video").unwrap();
    request["source"] = json!(dir.join("elsewhere").display().to_string());
    assert_eq!(begin(&request, &access, |_, _| true).unwrap()["offset"], 0);
    request["source"] = json!(own.join("outgoing/j1").display().to_string());
    assert_eq!(begin(&request, &access, |_, _| true).unwrap()["offset"], 5);
    assert_eq!(finish(&request, &access, &|| false).unwrap()["done"], true);
    assert_eq!(fs::read(&target).unwrap(), b"video");
    assert_eq!(
        fs::read(own.join("outgoing/j1")).unwrap(),
        b"video",
        "a copy, not a move"
    );
    fs::remove_dir_all(dir).unwrap();
}

/// Not a check by itself: the server's `mac_move` check of a large file runs the real code above
/// through this socket. `ORBITBOT_TEST_BRIDGE=<socket> cargo test serve_for_the_server -- --ignored`
#[test]
#[ignore = "serves the server's large-file check"]
fn serve_for_the_server() {
    let socket = PathBuf::from(std::env::var("ORBITBOT_TEST_BRIDGE").unwrap());
    let log = socket.parent().unwrap().to_path_buf();
    let _ = fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = socket.with_extension("stop");
    while !stop.exists() {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                let access = Access {
                    peer: super::super::peer_pid(&stream).unwrap(),
                    ..Access::default()
                };
                let _ = super::super::handle(stream, &access, &log);
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
    }
    let _ = fs::remove_file(&socket);
}

#[test]
fn the_route_takes_a_piece_over_a_real_socket() {
    let dir = temp("route");
    let target = dir.join("r.bin");
    let (mut client, server) = UnixStream::pair().unwrap();
    let path = target.display().to_string().replace('/', "%2F");
    write!(client, "POST /mac/transfer/chunk?id=a1&path={path}&offset=0 HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc").unwrap();
    let access = Access {
        peer: std::process::id(),
        ..Access::default()
    };
    super::super::handle(server, &access, &dir).unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 200") && answer.ends_with("{\"offset\":3}"),
        "{answer}"
    );
    let _ = fs::remove_dir_all(dir);
}
