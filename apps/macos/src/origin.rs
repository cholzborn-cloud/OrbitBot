//! The local port of every server and the `ssh` programs that hold one.
//!
//! The page keeps unsent texts per address, and its address is the local port of the tunnel. So a server gets
//! the port it had last time. When that one is taken, the app copies the texts to the new address
//! (`carry.rs`), and until that worked the old port stays written down here.
//!
//! An app that crashed leaves its `ssh` behind, which keeps the port. The next start ends it, but only one
//! this app started itself.

use crate::connection::save_json;
use crate::host::{SIGKILL, SIGTERM, birth, signal};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

/// In the folder of the app.
pub const FILE: &str = "tunnel.json";
/// Two connects may write at the same time.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Record {
    /// By server: the port its page has now, then the earlier ones whose texts are not copied yet.
    ports: BTreeMap<String, Vec<u16>>,
    ssh: Vec<Ssh>,
}

/// A process number alone may belong to somebody else by now.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Ssh {
    pid: u32,
    birth: String,
}

impl Ssh {
    fn runs(&self) -> bool {
        !self.birth.is_empty() && birth(self.pid).as_ref() == Some(&self.birth)
    }

    /// The app that started it has ended: macOS gives its programs to process 1. The tunnel of an
    /// app that still runs, this one or a second one, is never touched.
    fn left_behind(&self) -> bool {
        let parent = Command::new("/bin/ps")
            .args(["-o", "ppid=", "-p", &self.pid.to_string()])
            .output();
        parent.is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "1")
            && self.runs()
    }
}

fn read(path: &Path) -> Record {
    fs::read(path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_default()
}

/// A record that cannot be written costs at most a copy of texts: no reason not to connect.
fn change(path: &Path, change: impl FnOnce(&mut Record)) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut record = read(path);
    change(&mut record);
    if let Err(error) = save_json(path, &record) {
        eprintln!("The local port is not written down: {error}");
    }
}

/// The local port `server` had last.
pub fn last(path: &Path, server: &str) -> Option<u16> {
    read(path).ports.get(server)?.first().copied()
}

/// `server` is now on `port`. `before` is where it was if nothing is written down: an app before this record.
pub fn moved_in(path: &Path, server: &str, port: u16, before: Option<u16>) {
    if last(path, server) == Some(port) {
        return;
    }
    change(path, |record| {
        let ports = record
            .ports
            .entry(server.into())
            .or_insert_with(|| before.into_iter().collect());
        ports.retain(|known| *known != port);
        ports.insert(0, port);
    });
}

/// The earlier ports of `server` whose texts are not on its present port yet, the oldest first.
pub fn uncopied(path: &Path, server: &str) -> Vec<u16> {
    let ports = read(path).ports.remove(server).unwrap_or_default();
    ports.into_iter().skip(1).rev().collect()
}

pub fn copied(path: &Path, server: &str, old: u16) {
    change(path, |record| {
        if let Some(ports) = record.ports.get_mut(server) {
            let now = ports.first().copied();
            ports.retain(|port| *port != old || Some(*port) == now);
        }
    });
}

/// Writes down the `ssh` this app just started, and forgets those that have ended.
pub fn started(path: &Path, pid: u32) {
    let Some(birth) = birth(pid) else {
        return;
    };
    change(path, |record| {
        record.ssh.retain(Ssh::runs);
        record.ssh.push(Ssh { pid, birth });
    });
}

/// Ends every `ssh` an earlier start of this app left behind, and waits until its port is free.
pub fn end_left_behind(path: &Path) {
    for ssh in read(path).ssh.iter().filter(|ssh| ssh.left_behind()) {
        for (number, limit) in [(SIGTERM, 2), (SIGKILL, 1)] {
            let end = Instant::now() + Duration::from_secs(limit);
            if ssh.runs() {
                signal(ssh.pid, number);
            }
            while ssh.runs() && Instant::now() < end {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::path::PathBuf;

    fn file(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("orbitbot-origin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join(FILE)
    }

    /// A program that has a free port and whose parent has ended, like the `ssh` of an app that crashed.
    fn orphan() -> (u32, u16) {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let script =
            format!("/usr/bin/nc -l 127.0.0.1 {port} </dev/null >/dev/null 2>&1 & echo $!");
        let output = Command::new("/bin/sh").args(["-c", &script]).output();
        let pid = String::from_utf8(output.unwrap().stdout).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while TcpListener::bind(("127.0.0.1", port)).is_ok() {
            assert!(Instant::now() < end, "nc does not listen");
            thread::sleep(Duration::from_millis(20));
        }
        (pid.trim().parse().unwrap(), port)
    }

    #[test]
    fn the_ssh_of_a_crashed_app_gives_its_port_back() {
        let path = file("orphan");
        let (pid, port) = orphan();
        started(&path, pid);
        end_left_behind(&path);
        let ended = birth(pid).is_none();
        if !ended {
            signal(pid, SIGKILL);
        }
        assert!(ended);
        TcpListener::bind(("127.0.0.1", port)).unwrap();
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_program_that_is_not_provably_left_behind_stays() {
        let path = file("others");
        // The tunnel of an app that runs.
        let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        started(&path, child.id());
        // The number was given out again.
        let (pid, _) = orphan();
        let birth = "Thu Jan  1 00:00:00 1970".to_string();
        change(&path, |record| record.ssh.push(Ssh { pid, birth }));
        end_left_behind(&path);
        let stays = (super::birth(pid).is_some(), child.try_wait().unwrap());
        signal(pid, SIGKILL);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(stays, (true, None));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_old_port_is_known_until_its_texts_are_copied() {
        let path = file("ports");
        assert_eq!(last(&path, "a"), None);
        // An app before this record had the page on the port of the server.
        moved_in(&path, "a", 5001, Some(5000));
        assert_eq!(last(&path, "a"), Some(5001));
        assert_eq!(uncopied(&path, "a"), [5000]);
        // Copying did not work, and the port changed once more.
        moved_in(&path, "a", 5002, Some(5000));
        assert_eq!(uncopied(&path, "a"), [5000, 5001]);
        copied(&path, "a", 5000);
        copied(&path, "a", 5002);
        assert_eq!(uncopied(&path, "a"), [5001]);
        assert_eq!(last(&path, "a"), Some(5002));
        // Back on an old port: its texts are there already.
        moved_in(&path, "a", 5001, None);
        assert_eq!(uncopied(&path, "a"), [5002]);
        // The usual case: nothing to copy.
        moved_in(&path, "b", 5000, Some(5000));
        assert!(uncopied(&path, "b").is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
