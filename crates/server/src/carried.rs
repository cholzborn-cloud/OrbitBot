//! The files a sending or publishing command takes along (ADR 16, "what covers nothing"): read from
//! the Orbi's work folder when the card is made, so that the card shows what goes out. Never
//! through a link, never outside the folder, and only text. What cannot be read safely is named.

use crate::approval_batch::Files;
use crate::approvals::{self, Carried, FileText, Risk, RiskReason};
use crate::archive;
use crate::runner::App;
use crate::sandbox::at;
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Where a container finds what the user attached.
const ATTACHED: &str = "/orbitbot/attachments/";

/// A longer file is named, not shown.
const MOST: u64 = 256 * 1024;

/// Folders that only hold packages.
const SKIPPED: &[&str] = &["node_modules", ".git", "target", ".venv", "venv"];

/// What a command sends along, as it was when it was read.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sent {
    files: Vec<FileText>,
    /// Name and digest of each: part of what a card stands for.
    digests: Vec<(String, String)>,
    /// Those that hold login details, whatever they are called.
    logins: Vec<String>,
    /// Archives nobody could look into.
    unread: Vec<String>,
}

/// What one look at a file found.
enum Look {
    Text(String),
    /// There, and not to be shown: a folder, a picture, too long, a link.
    Closed(Value),
    Missing,
    /// An archive with login files in it.
    Logins(Value, Vec<String>),
    /// An archive nobody can look into.
    Unread(Value),
    /// A link, with where it says it leads. Nobody follows it.
    Link(String),
}

impl Sent {
    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub(crate) fn same(&self, other: &Sent) -> bool {
        self.digests == other.digests
    }

    pub(crate) fn digests(&self) -> Value {
        json!(self.digests)
    }

    /// `risk` as the card shows it, with what stands in the files.
    pub(crate) fn on(&self, risk: &Risk) -> Risk {
        approvals::show_files(risk.clone(), &self.files)
    }

    /// `risk` when one of the files holds login details under another name (`cp .env a.txt`).
    pub(crate) fn judged(&self, risk: Risk, command: &str) -> Risk {
        if approvals::sends_logins(&risk) {
            return risk;
        }
        if !self.logins.is_empty() {
            return approvals::with_login_files(risk, command, &self.logins);
        }
        match self.unread.is_empty() {
            true => risk,
            false => approvals::with_unread_archive(risk, command, &self.unread),
        }
    }

    /// The files as an item of a batch card names and shows them. `None` when one has no name or
    /// cannot be shown (a folder, a picture, an archive) or holds login details: that command asks
    /// on its own.
    pub(crate) fn on_batch(&self) -> Option<Files> {
        let clear = self
            .files
            .iter()
            .all(|file| !file.name.trim().is_empty() && file.text.is_some());
        if self.is_empty() || !clear || !self.logins.is_empty() || !self.unread.is_empty() {
            return None;
        }
        let plain = Risk::Ask {
            reason: RiskReason::Message,
            kind: String::new(),
            text: String::new(),
            detail: None,
        };
        let Risk::Ask {
            detail: Some(shown),
            ..
        } = approvals::show_files(plain, &self.files)
        else {
            return None;
        };
        let names: Vec<String> = self
            .files
            .iter()
            .map(|file| approvals::show_hidden(&file.name))
            .collect();
        Some(Files {
            names: names.join(", "),
            shown,
            digests: self.digests(),
        })
    }

    /// The same for the reviewer of `auto`.
    pub(crate) fn for_review(&self) -> String {
        let one = |file: &FileText| {
            let text = file.text.as_deref().unwrap_or("nicht lesbar");
            format!("\nInhalt aus Datei {}: {text}", file.name)
        };
        let unread = |name: &String| format!("\nArchiv {name}: Inhalt nicht geprüft");
        let files = self.files.iter().map(one);
        files.chain(self.unread.iter().map(unread)).collect()
    }
}

/// `path` as the server finds it: relative to the work folder `own`, and only inside it.
fn inside(path: &str, own: &Path, folder: &Path) -> Option<PathBuf> {
    below(path, own, folder).filter(|rest| !rest.as_os_str().is_empty())
}

/// Like `inside`, the work folder itself too (an empty path).
fn below(path: &str, own: &Path, folder: &Path) -> Option<PathBuf> {
    if path.starts_with('~') || path.contains(['*', '?', '[', '\0']) || hops_back(path) {
        return None;
    }
    let mut clean: Vec<String> = Vec::new();
    for part in folder.join(path).components() {
        match part {
            Component::Normal(part) => clean.push(part.to_str()?.to_string()),
            Component::ParentDir => {
                clean.pop()?;
            }
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return None,
        }
    }
    let whole = Path::new("/").join(clean.iter().collect::<PathBuf>());
    whole.strip_prefix(own).ok().map(Path::to_path_buf)
}

/// Login files below `rest` of the work folder, by their names, the upper levels first. A short look,
/// not a search: a few thousand entries, no link is followed, and what only holds packages is skipped.
fn login_files(home: &Path, rest: &Path) -> Vec<String> {
    const DEPTH: usize = 12;
    const ENTRIES: usize = 2000;
    // Not one link on the way there.
    let mut way = home.to_path_buf();
    for part in rest.components() {
        way.push(part);
        if way.symlink_metadata().map_or(true, |meta| !meta.is_dir()) {
            return Vec::new();
        }
    }
    let mut found = Vec::new();
    let mut left = ENTRIES;
    let mut folders = std::collections::VecDeque::from([(rest.to_path_buf(), 1)]);
    while let Some((folder, depth)) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(home.join(&folder)) else {
            continue;
        };
        for entry in entries.take(left).flatten() {
            left -= 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = folder.join(&name).to_string_lossy().into_owned();
            if kind.is_dir() {
                if depth < DEPTH && !SKIPPED.contains(&name.as_str()) {
                    folders.push_back((folder.join(&name), depth + 1));
                }
            } else if approvals::holds_logins(&path, "") {
                found.push(path);
            }
        }
    }
    found.sort();
    found.truncate(20);
    found
}

/// `a/../b`: where `a` is a link to a folder, the system goes back from where it leads, not to
/// where the name reads. Such a file is not shown.
fn hops_back(path: &str) -> bool {
    Path::new(path)
        .components()
        .skip_while(|part| !matches!(part, Component::Normal(_)))
        .any(|part| part == Component::ParentDir)
}

/// Reads one file below `home`, folder by folder and never through a link.
fn look(home: &Path, rest: &Path) -> Look {
    let Some(rest) = rest.to_str() else {
        return Look::Closed(Value::Null);
    };
    let opened = at::parent(home, rest, false)
        .and_then(|(dir, name)| at::open(&dir, &name, at::O_RDONLY | at::O_NONBLOCK, 0));
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Look::Missing,
        Err(_) => {
            return match std::fs::read_link(home.join(rest)) {
                Ok(to) => Look::Link(to.to_string_lossy().into_owned()),
                Err(_) => Look::Closed(Value::Null),
            };
        }
    };
    let Ok(meta) = file.metadata() else {
        return Look::Closed(Value::Null);
    };
    use std::os::unix::fs::MetadataExt;
    let mark = json!([meta.ino(), meta.len(), meta.ctime(), meta.ctime_nsec()]);
    if meta.is_file() {
        match archive::names(&file, rest) {
            archive::Inside::Names(names) => {
                let mut logins: Vec<String> = names
                    .into_iter()
                    .filter(|name| !name.split('/').any(|part| SKIPPED.contains(&part)))
                    .filter(|name| approvals::holds_logins(name, ""))
                    .map(|name| format!("{rest}: {name}"))
                    .collect();
                logins.truncate(20);
                return match logins.is_empty() {
                    true => Look::Closed(mark),
                    false => Look::Logins(mark, logins),
                };
            }
            archive::Inside::Unread => return Look::Unread(mark),
            archive::Inside::None => {}
        }
    }
    if !meta.is_file() || meta.len() > MOST {
        return Look::Closed(mark);
    }
    let mut bytes = Vec::new();
    // `take` also stops a file that grows while it is read.
    match file.take(MOST + 1).read_to_end(&mut bytes) {
        Ok(read) if read as u64 <= MOST => {}
        _ => return Look::Closed(mark),
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Look::Text(text),
        _ => Look::Closed(mark),
    }
}

impl App {
    /// The files `command` sends along, when it sends or publishes something at all. `cwd` is the
    /// folder it starts in; on the Mac (`None`) nothing is read.
    pub(crate) async fn sent_files(
        self: &Arc<Self>,
        bot_id: &str,
        risk: &Risk,
        command: &str,
        cwd: Option<&str>,
    ) -> Sent {
        let goes_out = approvals::risk_reasons(risk)
            .iter()
            .any(|reason| matches!(reason, RiskReason::Message | RiskReason::Publish));
        let folders = approvals::sent_folders(command);
        // On another server the work folder is not here.
        let here = matches!(self.pc.name(), "docker" | "local" | "mac");
        let own = PathBuf::from(self.pc.run_workspace(bot_id));
        let home = match self.pc.name() {
            "docker" => self.bot_dir(bot_id).join("workspace"),
            _ => own.clone(),
        };
        // What the user attached lies beside the work folder.
        let given = (self.pc.name() == "docker").then(|| self.bot_dir(bot_id).join("attachments"));
        let folder = cwd.filter(|_| here).map(|cwd| own.join(cwd));
        let command = command.to_string();
        let app = self.clone();
        // Reading and covering the files is work for no thread that answers requests.
        let read = tokio::task::spawn_blocking(move || {
            let found = |file: Carried| {
                let place = folder
                    .as_deref()
                    .filter(|_| file.as_is && !file.name.is_empty())
                    .and_then(|folder| inside(&file.name, &own, folder));
                // Named on the card even when it only might be a file: it may be one.
                let unseen = match hops_back(&file.name) {
                    true => json!(file.name),
                    false => Value::Null,
                };
                let look = place.map_or(Look::Closed(unseen), |place| look(&home, &place));
                (file, look)
            };
            // `scp shop.zip …` asks nothing by itself: only what is in the archive may.
            let packed = approvals::sent_archives(&command);
            let files = approvals::carried_files(&command);
            let mut sent = Sent::default();
            // A folder that goes out as a whole takes its login files with it.
            for folder_named in &folders {
                let place = folder
                    .as_deref()
                    .filter(|_| !hops_back(folder_named))
                    .and_then(|folder| below(folder_named, &own, folder));
                sent.logins
                    .extend(place.map_or_else(Vec::new, |place| login_files(&home, &place)));
            }
            // An archive the command makes itself: what it packs.
            for one in &packed {
                let mut seen = false;
                let mut closed = false;
                for source in &one.sources {
                    let (path, dots) = match source.path.strip_suffix('*') {
                        Some(path) => (path, false),
                        None => (source.path.as_str(), true),
                    };
                    let attached = given.as_deref().zip(path.strip_prefix(ATTACHED));
                    let place = match attached {
                        Some((given, path)) => {
                            below(path, given, given).map(|rest| (given.to_path_buf(), rest))
                        }
                        None => folder
                            .as_deref()
                            .and_then(|folder| below(path, &own, folder))
                            .map(|rest| (home.clone(), rest)),
                    };
                    let Some((root, rest)) = place else {
                        closed |= source.sure;
                        continue;
                    };
                    let Ok(meta) = root.join(&rest).symlink_metadata() else {
                        continue;
                    };
                    seen = true;
                    if meta.is_dir() {
                        let found = login_files(&root, &rest);
                        sent.logins.extend(found.into_iter().filter(|file| {
                            let below = Path::new(file).strip_prefix(&rest);
                            dots || !below.is_ok_and(|below| {
                                below.components().count() == 1
                                    && below.to_string_lossy().starts_with('.')
                            })
                        }));
                    } else {
                        match look(&root, &rest) {
                            Look::Text(text)
                                if approvals::holds_logins(&rest.to_string_lossy(), &text) =>
                            {
                                sent.logins.push(source.path.clone());
                            }
                            Look::Logins(_, names) => sent.logins.extend(names),
                            Look::Unread(_) | Look::Link(_) => closed |= source.sure,
                            _ => {}
                        }
                    }
                }
                if goes_out && (closed || !seen && !one.shown) {
                    sent.unread.push(one.name.clone());
                }
            }
            let last = |name: &str| name.rsplit('/').next().unwrap_or(name).to_string();
            for (file, look) in files.into_iter().map(found) {
                if !goes_out {
                    if let Look::Logins(_, names) = look {
                        sent.logins.extend(names);
                    }
                    continue;
                }
                let made = packed.iter().any(|one| last(&one.name) == last(&file.name));
                // Not there yet, or it changes first: nobody knows what will be in it.
                if !made
                    && file.sure
                    && approvals::is_archive(&file.name)
                    && matches!(
                        look,
                        Look::Closed(Value::Null | Value::String(_)) | Look::Missing
                    )
                {
                    sent.unread.push(file.name.clone());
                }
                let (text, mark) = match look {
                    // Packed anew by the command: judged above.
                    Look::Logins(mark, _) | Look::Unread(mark) if made => (None, mark),
                    Look::Logins(mark, names) => {
                        sent.logins.extend(names);
                        (None, mark)
                    }
                    Look::Unread(mark) => {
                        sent.unread.push(file.name.clone());
                        (None, mark)
                    }
                    Look::Text(text) if approvals::holds_logins(&file.name, &text) => {
                        sent.logins.push(file.name.clone());
                        (None, json!(text))
                    }
                    Look::Link(to) => {
                        if approvals::holds_logins(&to, "") {
                            sent.logins.push(file.name.clone());
                        }
                        (None, json!(to))
                    }
                    Look::Text(text) => (Some(app.on_card(&text)), json!(text)),
                    // A word that only might have been a file.
                    Look::Missing if !file.sure => continue,
                    Look::Closed(Value::Null) if !file.sure => continue,
                    Look::Closed(mark) => (None, mark),
                    Look::Missing => (None, Value::Null),
                };
                let digest = app
                    .db
                    .action_digest(&mark)
                    .unwrap_or_else(|_| mark.is_null().to_string());
                sent.digests.push((file.name.clone(), digest));
                sent.files.push(FileText {
                    name: file.name,
                    text,
                });
            }
            sent
        });
        read.await.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_file_is_found_however_deep_it_lies() {
        let home = crate::runner::test_dir().canonicalize().unwrap();
        let deep = "shop/apps/web/config/live/.env";
        for file in [deep, "shop/node_modules/x/.env", "shop/a.txt"] {
            let file = home.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "a").unwrap();
        }
        assert_eq!(login_files(&home, Path::new("shop")), [deep]);
    }
}
