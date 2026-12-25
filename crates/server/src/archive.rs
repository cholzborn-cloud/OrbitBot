//! What a card has to know about an archive that is sent: the names of the files in it. Only the
//! list of an archive is read, never its content, and only up to a limit in size and time. What is
//! packed as a whole (`.tar.gz`) goes through the system's own `gzip`, `bzip2`, `xz` or `zstd`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MOST_FILES: usize = 50_000;
const MOST_LIST: u64 = 16 * 1024 * 1024;
const MOST_BYTES: u64 = 512 * 1024 * 1024;
const MOST_TIME: Duration = Duration::from_secs(4);

#[derive(Debug, PartialEq)]
pub(crate) enum Inside {
    /// Not an archive.
    None,
    Names(Vec<String>),
    /// An archive, and nobody can say what is in it.
    Unread,
}

/// The names in the archive `file`, told by its first bytes, whatever it is called. `path` is only
/// for a single packed file, which may not say its name.
pub(crate) fn names(file: &File, path: &str) -> Inside {
    let mut head = [0u8; 512];
    let mut from = file;
    let Ok(read) = from
        .seek(SeekFrom::Start(0))
        .and_then(|_| read_full(&mut from, &mut head))
    else {
        return Inside::None;
    };
    let head = &head[..read];
    let found = if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        zip(file)
    } else if is_tar(head) {
        from.seek(SeekFrom::Start(0))
            .and_then(|_| tar(&mut from, Instant::now() + MOST_TIME))
    } else if let Some(program) = program(head) {
        unpacked(file, program, path)
    } else if head.starts_with(b"7z\xBC\xAF\x27\x1C") || head.starts_with(b"Rar!\x1A\x07") {
        return Inside::Unread;
    } else {
        // A disk image has its mark at the end.
        let mut end = [0u8; 4];
        let image = from.seek(SeekFrom::End(-512)).is_ok()
            && from.read_exact(&mut end).is_ok()
            && &end == b"koly";
        let _ = from.seek(SeekFrom::Start(0));
        return if image { Inside::Unread } else { Inside::None };
    };
    let _ = from.seek(SeekFrom::Start(0));
    found.map_or(Inside::Unread, Inside::Names)
}

fn program(head: &[u8]) -> Option<&'static str> {
    [
        (&b"\x1F\x8B"[..], "gzip"),
        (b"BZh", "bzip2"),
        (b"\xFD7zXZ\0", "xz"),
        (b"\x28\xB5\x2F\xFD", "zstd"),
    ]
    .iter()
    .find(|(mark, _)| head.starts_with(mark))
    .map(|(_, program)| *program)
}

fn too_much() -> io::Error {
    io::Error::other("too much to read")
}

/// Fills `into` as far as there is something.
fn read_full(from: &mut impl Read, into: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < into.len() {
        match from.read(&mut into[read..])? {
            0 => break,
            more => read += more,
        }
    }
    Ok(read)
}

fn number(bytes: &[u8], at: usize, size: usize) -> io::Result<u64> {
    let bytes = bytes.get(at..at + size).ok_or_else(too_much)?;
    Ok(bytes
        .iter()
        .rev()
        .fold(0, |all, byte| all << 8 | u64::from(*byte)))
}

/// The list at the end of a zip file.
fn zip(mut file: &File) -> io::Result<Vec<String>> {
    let long = file.seek(SeekFrom::End(0))?;
    // The end record, with a comment of at most 64 KB behind it.
    let tail = long.min(22 + 0xFFFF);
    file.seek(SeekFrom::Start(long - tail))?;
    let mut end = Vec::new();
    file.take(tail).read_to_end(&mut end)?;
    let at = end
        .windows(4)
        .rposition(|mark| mark == b"PK\x05\x06")
        .ok_or_else(too_much)?;
    let (count, size, start) = (
        number(&end, at + 10, 2)?,
        number(&end, at + 12, 4)?,
        number(&end, at + 16, 4)?,
    );
    // The large format keeps its numbers elsewhere: nobody looks for them.
    if count == 0xFFFF || size > MOST_LIST || start == 0xFFFF_FFFF {
        return Err(too_much());
    }
    file.seek(SeekFrom::Start(start))?;
    let mut list = Vec::new();
    file.take(size).read_to_end(&mut list)?;
    let mut names = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        if list.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err(too_much());
        }
        let long = |part| number(&list, at + part, 2).map(|long| long as usize);
        let (name, extra, comment) = (long(28)?, long(30)?, long(32)?);
        let text = list.get(at + 46..at + 46 + name).ok_or_else(too_much)?;
        names.push(String::from_utf8_lossy(text).replace('\\', "/"));
        at += 46 + name + extra + comment;
    }
    Ok(names)
}

/// The sum of a tar header fits.
fn is_tar(head: &[u8]) -> bool {
    if head.len() < 512 || head[0] == 0 {
        return false;
    }
    let sum: u64 = head
        .iter()
        .enumerate()
        .map(|(at, byte)| {
            u64::from(if (148..156).contains(&at) {
                b' '
            } else {
                *byte
            })
        })
        .sum();
    octal(&head[148..156]) == Some(sum)
}

fn octal(field: &[u8]) -> Option<u64> {
    if field[0] & 0x80 != 0 {
        // A large number is written in bytes.
        let bytes = &field[field.len() - 8..];
        return Some(
            bytes
                .iter()
                .fold(0, |all, byte| all << 8 | u64::from(*byte)),
        );
    }
    let text = std::str::from_utf8(field).ok()?;
    u64::from_str_radix(text.trim_matches(['\0', ' ']), 8).ok()
}

fn text(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// The names in a tar file, header by header.
fn tar(from: &mut impl Read, until: Instant) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut long: Option<String> = None;
    let mut bytes = 0u64;
    loop {
        let mut head = [0u8; 512];
        // The end: an empty block, or nothing more behind a whole file.
        if read_full(from, &mut head)? == 0 || head[0] == 0 {
            return Ok(names);
        }
        if !is_tar(&head) || names.len() > MOST_FILES || Instant::now() > until {
            return Err(too_much());
        }
        let size = octal(&head[124..136]).ok_or_else(too_much)?;
        let whole = size.checked_next_multiple_of(512).ok_or_else(too_much)?;
        bytes = bytes.saturating_add(whole);
        if bytes > MOST_BYTES {
            return Err(too_much());
        }
        match head[156] {
            // A name that does not fit into the header stands in a file of its own.
            kind @ (b'L' | b'x') => {
                if size > 64 * 1024 {
                    return Err(too_much());
                }
                let mut body = vec![0; whole as usize];
                from.read_exact(&mut body)?;
                let body = text(&body[..size as usize]);
                let named = match kind {
                    b'L' => Some(body),
                    _ => body
                        .lines()
                        .find_map(|line| line.split_once(" path="))
                        .map(|(_, path)| path.to_string()),
                };
                long = named.or(long);
                continue;
            }
            _ => {
                let (front, name) = (text(&head[345..500]), text(&head[..100]));
                let front =
                    Some(front).filter(|front| !front.is_empty() && &head[257..262] == b"ustar");
                names.push(long.take().unwrap_or_else(|| match front {
                    Some(front) => format!("{front}/{name}"),
                    None => name,
                }));
            }
        }
        if io::copy(&mut from.by_ref().take(whole), &mut io::sink())? < whole {
            return Err(too_much());
        }
    }
}

/// What `program` unpacks from `file`: a tar file, or one file alone.
fn unpacked(file: &File, program: &str, path: &str) -> io::Result<Vec<String>> {
    let mut given = file.try_clone()?;
    given.seek(SeekFrom::Start(0))?;
    let mut child = Command::new(program)
        .arg("-dc")
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
        .stdin(Stdio::from(given))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut out = child.stdout.take().ok_or_else(too_much)?;
    let mut head = [0u8; 512];
    let found = read_full(&mut out, &mut head).and_then(|read| {
        if read == 512 && is_tar(&head) {
            return tar(
                &mut io::Cursor::new(head).chain(&mut out),
                Instant::now() + MOST_TIME,
            );
        }
        // One file alone: its name, and what stands in it says whether it is one with logins.
        let mut body = head[..read].to_vec();
        (&mut out).take(256 * 1024).read_to_end(&mut body)?;
        // It broke off: what came out is not all of it.
        if body.len() < 256 * 1024 && !child.wait()?.success() {
            return Err(too_much());
        }
        let name = path.rsplit_once('.').map_or(path, |(name, _)| name);
        let holds = crate::approvals::holds_logins(name, &String::from_utf8_lossy(&body));
        Ok(vec![if holds {
            ".env".into()
        } else {
            name.to_string()
        }])
    });
    drop(out);
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// A zip file with these names and nothing in the files.
#[cfg(test)]
pub(crate) fn zip_of(names: &[&str]) -> Vec<u8> {
    let short = |number: usize| (number as u16).to_le_bytes();
    let mut out = Vec::new();
    let mut list = Vec::new();
    for name in names {
        let at = (out.len() as u32).to_le_bytes();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[0; 22]);
        out.extend_from_slice(&short(name.len()));
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(name.as_bytes());
        list.extend_from_slice(b"PK\x01\x02");
        list.extend_from_slice(&[0; 24]);
        list.extend_from_slice(&short(name.len()));
        list.extend_from_slice(&[0; 12]);
        list.extend_from_slice(&at);
        list.extend_from_slice(name.as_bytes());
    }
    let start = (out.len() as u32).to_le_bytes();
    let size = (list.len() as u32).to_le_bytes();
    out.extend(list);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&short(names.len()));
    out.extend_from_slice(&short(names.len()));
    out.extend_from_slice(&size);
    out.extend_from_slice(&start);
    out.extend_from_slice(&[0; 2]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8], path: &str) -> Inside {
        let dir = crate::runner::test_app().cfg.data_dir.join("archive-test");
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("a");
        std::fs::write(&at, bytes).unwrap();
        names(&File::open(at).unwrap(), path)
    }

    #[test]
    fn a_broken_archive_is_unread_and_never_a_panic() {
        let whole = zip_of(&["a/b.txt", "a/.env"]);
        let list = Inside::Names(vec!["a/b.txt".into(), "a/.env".into()]);
        assert_eq!(read(&whole, "a.zip"), list);
        for cut in 4..whole.len() - 6 {
            assert_ne!(read(&whole[..cut], "a.zip"), list, "{cut}");
        }
        for at in 0..whole.len() {
            let mut bent = whole.clone();
            bent[at] ^= 0xFF;
            read(&bent, "a.zip");
        }
        assert_eq!(read(b"nur ein Text", "a.zip"), Inside::None);
        assert_eq!(read(b"", "a.zip"), Inside::None);
        assert_eq!(read(b"\x1F\x8Bkaputt", "a.gz"), Inside::Unread);
    }
}
