//! Files an Orbi made become file cards (ADR 43). After a turn the server looks at the paths its
//! chat messages name: a new file of the Orbi's own area is attached as a copy, a new file on the
//! Mac becomes a card that points at the original. Only the server registers a path.

use crate::attachments as a;
use crate::computer::{Kind, quote};
use crate::db::{Attachment, Message};
use crate::runner::App;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Kinds that are a result. Scripts, programs, HTML, SVG, Markdown and plain text stay chips.
pub const KINDS: [&str; 32] = [
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pages", "numbers", "key", "odt", "ods", "odp",
    "rtf", "pdf", "csv", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "mp4", "mov",
    "m4v", "webm", "mkv", "avi", "mp3", "m4a", "wav",
];
/// Kinds the Mac app does not open (its list, ADR 25): a copy of the Orbi's area only, never a card
/// that points at the Mac.
const COPY_ONLY: [&str; 3] = ["webm", "mkv", "avi"];

fn copy_only(name: &str) -> bool {
    let kind = name.rsplit('.').next().unwrap_or_default();
    COPY_ONLY.contains(&kind.to_ascii_lowercase().as_str())
}

/// At most so many paths of one turn are looked up.
const MOST: usize = 10;
/// Clocks of a file system and of the server are compared with this much room.
const SLACK_MS: i64 = 5_000;
/// A script may finish writing a little after its `mac run` answered.
const AFTER_MS: i64 = 10_000;
/// So long a message waits for its files before it is posted.
const BEFORE_POST: Duration = Duration::from_secs(3);

/// When an Orbi worked on the Mac: (folder of the Mac sockets, start, end) in server milliseconds.
static MAC_USE: Mutex<Vec<(std::path::PathBuf, i64, i64)>> = Mutex::new(Vec::new());

pub fn note_mac(dir: &Path, start: i64, end: i64) {
    let mut all = crate::runner::lock(&MAC_USE);
    all.retain(|w| w.2 > end - 48 * 3600 * 1000);
    all.push((dir.to_path_buf(), start, end));
    let extra = all.len().saturating_sub(500);
    all.drain(..extra);
}

/// Middleware of the Orbi routes: every `botctl mac …` call leaves its time window.
pub async fn note_mac_use(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let mac = [
        "/mac/run",
        "/mac/push",
        "/mac/ui",
        "/mac/steps",
        "/mac/operate",
        "/mac/move",
    ]
    .iter()
    .any(|p| req.uri().path().ends_with(p));
    if !mac {
        return next.run(req).await;
    }
    let start = crate::db::now();
    let response = next.run(req).await;
    note_mac(&app.cfg.mac_socket_dir, start, crate::db::now());
    response
}

/// The file kind of a path, when it is one of [`KINDS`].
fn result_kind(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `path` without a line number behind the file name (`a.rs:12`); `26:27/a.pdf` stays whole.
fn without_line(path: &str) -> &str {
    let name = file_name(path);
    match name.split_once(':') {
        Some((head, line))
            if head.contains('.') && line.bytes().all(|b| b.is_ascii_digit() || b == b':') =>
        {
            &path[..path.len() - line.len() - 1]
        }
        _ => path,
    }
}

/// The paths a message names, the same forms the chat shows as a chip (`core/markdown.js`):
/// `[name](datei:/path)`, `` `path` `` and a bare absolute path without spaces.
pub fn named_paths(text: &str) -> Vec<String> {
    fn add(out: &mut Vec<String>, raw: &str) {
        let path = without_line(raw.trim());
        if result_kind(path) && !path.contains('\n') && !out.iter().any(|p| p == path) {
            out.push(path.to_string());
        }
    }
    let mut out = Vec::new();
    let mut rest = String::new();
    let mut left = text;
    // datei: links first; one level of brackets may be part of a name ("Bericht (1).pptx").
    while let Some(at) = left.find("](datei:") {
        rest.push_str(&left[..at]);
        let after = &left[at + "](datei:".len()..];
        let mut depth = 0i32;
        let end = after.char_indices().find(|&(_, c)| match c {
            '(' => {
                depth += 1;
                false
            }
            ')' if depth == 0 => true,
            ')' => {
                depth -= 1;
                false
            }
            '\n' => true,
            _ => false,
        });
        match end {
            Some((end, ')')) => {
                add(&mut out, &after[..end]);
                left = &after[end + 1..];
            }
            _ => left = after,
        }
    }
    rest.push_str(left);
    for (i, part) in rest.split('`').enumerate() {
        if i % 2 == 1 {
            if part.contains('/') || !part.contains(' ') {
                add(&mut out, part);
            }
        } else {
            for word in part.split(|c: char| c.is_whitespace() || "()[]<>\"'*".contains(c)) {
                let word = word.trim_end_matches([',', ';', '.', '!', '?', ':']);
                if (word.starts_with('/') && !word.starts_with("//")) || word.starts_with("~/") {
                    add(&mut out, word);
                }
            }
        }
    }
    out
}

/// A place a card may point at on the Mac: not in a hidden folder and not in `Library`, iCloud
/// Drive and the other cloud folders excepted. The Mac app checks the same again.
fn place_allowed(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let cloud = |at: usize| {
        matches!(
            parts.get(at + 1),
            Some(&"Mobile Documents" | &"CloudStorage")
        )
    };
    path.starts_with('/')
        && !parts.iter().any(|p| p.starts_with('.'))
        && parts
            .iter()
            .enumerate()
            .all(|(i, p)| !p.eq_ignore_ascii_case("Library") || cloud(i))
}

/// Whether two paths name the same place: an umlaut can be spelled as one character or as two.
pub fn same_place(a: &str, b: &str) -> bool {
    fn plain(path: &str) -> impl Iterator<Item = char> + '_ {
        path.chars()
            .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
            .map(|c| match c {
                'à'..='å' => 'a',
                'ç' => 'c',
                'è'..='ë' => 'e',
                'ì'..='ï' => 'i',
                'ñ' => 'n',
                'ò'..='ö' => 'o',
                'ù'..='ü' => 'u',
                'À'..='Å' => 'A',
                'Ç' => 'C',
                'È'..='Ë' => 'E',
                'Ì'..='Ï' => 'I',
                'Ñ' => 'N',
                'Ò'..='Ö' => 'O',
                'Ù'..='Ü' => 'U',
                c => c,
            })
    }
    a == b || plain(a).eq(plain(b))
}

/// What the Mac said about a file.
struct MacFile {
    path: String,
    size: i64,
    /// When it last changed, in server time.
    changed: i64,
    sha1: Option<String>,
    /// Which file in which version, however its path is spelled: device, inode, content or time.
    mark: String,
}

/// Looks at one file on the Mac. `None`: no Mac, no regular file, a link on the way.
async fn look_on_mac(app: &App, path: &str) -> Option<MacFile> {
    if !crate::mac::connected(&app.cfg.mac_socket_dir).await {
        return None;
    }
    let script = format!(
        "p={}\ncase $p in '~/'*) p=$HOME/${{p#??}};; esac\n\
         [ -f \"$p\" ] && [ ! -L \"$p\" ] || exit 3\n\
         d=$(dirname -- \"$p\")\n\
         while [ \"$d\" != / ] && [ \"$d\" != . ]; do [ ! -L \"$d\" ] || exit 4; d=$(dirname -- \"$d\"); done\n\
         s=$(stat -f %z -- \"$p\") || exit 5\n\
         printf '%s\\n' \"$p\" \"$s\" \"$(stat -f %m -- \"$p\")\" \"$(date +%s)\" \"$(stat -f %d:%i -- \"$p\")\"\n\
         [ \"$s\" -le {} ] && shasum -a 1 -- \"$p\" | cut -c1-40\nexit 0",
        quote(path),
        a::MAX_BYTES,
    );
    let request = json!({ "command": script, "timeout": 20 });
    let answer = crate::mac::run(&app.cfg.mac_socket_dir, &request, 20)
        .await
        .ok()?;
    if answer["exitCode"] != 0 {
        return None;
    }
    let mut lines = answer["stdout"].as_str()?.lines();
    let path = lines.next()?.to_string();
    let size: i64 = lines.next()?.trim().parse().ok()?;
    let modified: i64 = lines.next()?.trim().parse().ok()?;
    let mac_now: i64 = lines.next()?.trim().parse().ok()?;
    let inode = lines.next()?.trim().to_string();
    let sha1: Option<String> = lines
        .next()
        .map(str::trim)
        .filter(|s| s.len() == 40)
        .map(String::from);
    // Ages, not clock readings: the Mac's clock may differ from the server's.
    let changed = crate::db::now() - (mac_now - modified).max(0) * 1000;
    let version = sha1.clone().unwrap_or_else(|| format!("{modified}"));
    let mark = format!("{inode}:{version}");
    place_allowed(&path).then_some(MacFile {
        mark,
        path,
        size,
        changed,
        sha1,
    })
}

/// Whether an Orbi worked on the Mac when the file changed, in a call made since `since`.
fn during_mac_use(dir: &Path, changed: i64, since: i64) -> bool {
    crate::runner::lock(&MAC_USE).iter().any(|(d, start, end)| {
        d == dir
            && *start >= since - SLACK_MS
            && changed >= start - SLACK_MS
            && changed <= end + AFTER_MS
    })
}

/// The bytes of a file in the Orbi's own area that changed since `since`; a link never counts.
fn read_own(app: &App, bot_id: &str, path: &str, since: i64) -> Option<Vec<u8>> {
    let workspace = app.pc.run_workspace(bot_id);
    let full = if let Some(rest) = path.strip_prefix("~/") {
        // Only the kinds whose home the server knows.
        match app.pc.kind {
            Kind::Local => format!("{}/{rest}", std::env::var("HOME").ok()?),
            _ => return None,
        }
    } else if path.starts_with('/') {
        path.to_string()
    } else {
        format!("{workspace}/{path}")
    };
    let bytes = match app.pc.kind {
        Kind::Local => {
            let meta = std::fs::symlink_metadata(&full).ok()?;
            let changed = meta
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis() as i64;
            let real = std::fs::canonicalize(&full).ok()?;
            // Local Orbis share the server's user: only the working folder, never the server's data.
            let inside = std::fs::canonicalize(&workspace)
                .is_ok_and(|root| root != Path::new("/") && real.starts_with(root));
            if !meta.is_file() || changed < since - SLACK_MS || !inside {
                return None;
            }
            if meta.len() > a::MAX_BYTES as u64 {
                return None;
            }
            std::fs::read(real).ok()?
        }
        Kind::Docker | Kind::Mac => {
            // `-mmin` counts whole minutes: one more than the order is old.
            let minutes = (crate::db::now() - since).max(0) / 60_000 + 1;
            let script = format!(
                "[ -f \"$1\" ] && [ ! -L \"$1\" ] && [ -n \"$(find \"$1\" -prune -mmin -{minutes})\" ] && head -c \"$2\" -- \"$1\""
            );
            app.pc.read_as(bot_id, &full, &script).ok()?
        }
        Kind::Ssh { .. } => return None,
    };
    (!bytes.is_empty() && bytes.len() <= a::MAX_BYTES).then_some(bytes)
}

/// A card for a file that lies only on the Mac, of any size. Also the door for a file that was
/// moved to the Mac because it is large (the storage rule): `path` is absolute, `size` in bytes.
pub fn register_on_mac(app: &App, bot_id: &str, path: &str, size: i64) -> Option<Attachment> {
    add_mac_card(app, bot_id, path, size, None)
}

fn add_mac_card(
    app: &App,
    bot_id: &str,
    path: &str,
    size: i64,
    mark: Option<&str>,
) -> Option<Attachment> {
    if !place_allowed(path) {
        return None;
    }
    let name = a::file_name(file_name(path)).ok()?;
    if let Some(known) = app.db.attachments(bot_id).into_iter().find(|f| {
        f.only_on_mac
            && f.mac_path.as_deref() == Some(path)
            && f.size == size
            && app.db.attachment_sha1(&f.id).as_deref() == mark
    }) {
        return Some(known);
    }
    let id = crate::short_id();
    let file = app
        .db
        .add_mac_attachment(
            &id,
            bot_id,
            &name,
            crate::text::media_type_for(&name),
            size,
            path,
        )
        .ok()?;
    if let Some(mark) = mark {
        app.db.set_attachment_sha1(&file.id, mark);
    }
    app.send(json!({ "type": "attachment", "attachment": file }));
    Some(file)
}

/// Stores a copy of a file of the Orbi's area as a normal attachment.
fn keep_copy(app: &App, bot_id: &str, name: &str, bytes: &[u8]) -> Option<Attachment> {
    let name = a::file_name(name).ok()?;
    let sha1 = a::sha1_hex(bytes);
    if let Some(known) = app.db.attachments(bot_id).into_iter().find(|f| {
        f.name == name && !f.only_on_mac && app.db.attachment_sha1(&f.id) == Some(sha1.clone())
    }) {
        return Some(known);
    }
    let id = crate::short_id();
    let dir = app.attachment_dir(bot_id);
    a::ensure_dir(&dir)
        .and_then(|()| a::write_new(&dir, &a::stored_name(&id, &name), bytes))
        .ok()?;
    let file = app
        .db
        .add_attachment(
            &id,
            bot_id,
            &name,
            crate::text::media_type_for(&name),
            bytes.len() as i64,
        )
        .ok()?;
    app.db.set_attachment_sha1(&file.id, &sha1);
    app.send(json!({ "type": "attachment", "attachment": file }));
    Some(file)
}

/// What the bytes of a card are: the SHA-1 of a stored attachment, or for a card that only points
/// at the Mac the mark of the version it was made from.
fn sha1_of(app: &App, file: &Attachment) -> Option<String> {
    if file.only_on_mac {
        return app.db.attachment_sha1(&file.id);
    }
    let bytes = app
        .read_attachment(&file.bot_id, &a::stored_name(&file.id, &file.name))
        .ok()?;
    Some(a::sha1_hex(&bytes))
}

/// Looks up the files `text` names and appends their cards to `files`. `shown` are the cards the
/// chat has already since the order began: the same version of a file is never shown twice, a new
/// version is. `true` when `files` changed.
async fn add_named(
    app: &Arc<App>,
    bot_id: &str,
    text: &str,
    files: &mut Vec<Attachment>,
    shown: &mut Vec<Attachment>,
    since: i64,
) -> bool {
    let mut changed = false;
    // The cards this message came with: one of them already stands for its file, also when the
    // file changed after the message was posted.
    let own = files.clone();
    for path in named_paths(text).into_iter().take(MOST) {
        if files.len() >= MOST {
            break;
        }
        let name = file_name(&path).to_string();
        let of_mac = path.starts_with("~/") || path.starts_with("/Users/");
        let on_mac = if of_mac && !copy_only(&name) {
            look_on_mac(app, &path).await.filter(|f| {
                during_mac_use(&app.cfg.mac_socket_dir, f.changed, since)
                        // Moved there by the server, which keeps the time of the file.
                        || crate::mac_move::brought(app, bot_id, &f.path, since - SLACK_MS)
            })
        } else {
            None
        };
        if let Some(found) = on_mac {
            if own
                .iter()
                .any(|f| f.mac_path.as_deref() == Some(found.path.as_str()))
            {
                continue;
            }
            let same = shown.iter().position(|f| {
                if f.size != found.size {
                    return false;
                }
                let known = sha1_of(app, f);
                let here = f
                    .mac_path
                    .as_deref()
                    .is_some_and(|p| same_place(p, &found.path));
                known.as_deref() == Some(found.mark.as_str())
                    // A card of `register_on_mac` has no mark.
                    || (known.is_none() && f.only_on_mac && here)
                    // An attached copy of this content.
                    || (!f.only_on_mac && found.sha1.is_some() && known == found.sha1)
            });
            if let Some(i) = same {
                // That copy gets the original, no second card.
                if shown[i].mac_path.is_none()
                    && app.db.set_mac_path(&shown[i].id, &found.path).is_ok()
                {
                    shown[i].mac_path = Some(found.path.clone());
                    if let Some(own) = files.iter_mut().find(|f| f.id == shown[i].id) {
                        own.mac_path = Some(found.path.clone());
                        changed = true;
                    }
                    app.send(json!({ "type": "attachment", "attachment": shown[i] }));
                }
                continue;
            }
            if let Some(file) =
                add_mac_card(app, bot_id, &found.path, found.size, Some(&found.mark))
            {
                shown.push(file.clone());
                files.push(file);
                changed = true;
            }
        } else if !own.iter().any(|f| f.name == name) {
            let (reader, bot, path) = (app.clone(), bot_id.to_string(), path.clone());
            let bytes =
                tokio::task::spawn_blocking(move || read_own(&reader, &bot, &path, since)).await;
            let Ok(Some(bytes)) = bytes else { continue };
            let sha1 = a::sha1_hex(&bytes);
            let there = shown
                .iter()
                .any(|f| f.name == name && sha1_of(app, f).as_ref() == Some(&sha1));
            if !there && let Some(file) = keep_copy(app, bot_id, &name, &bytes) {
                shown.push(file.clone());
                files.push(file);
                changed = true;
            }
        }
    }
    changed
}

/// The cards the Orbi's chats show since `since`.
fn shown_since(app: &App, bot_id: &str, since: i64) -> Vec<Attachment> {
    let mut shown: Vec<Attachment> = app
        .db
        .chat_files_of(bot_id, since)
        .into_iter()
        .chain(
            app.db
                .group_messages_of(bot_id, since)
                .into_iter()
                .flat_map(|m| m.attachments),
        )
        .collect();
    shown.dedup_by(|a, b| a.id == b.id);
    shown
}

/// Before a text is posted: its files, so the cards are there with the message and nothing below
/// it moves later. Waits at most [`BEFORE_POST`]; what takes longer is added after the turn.
pub async fn before_post(
    app: &Arc<App>,
    bot_id: &str,
    text: &str,
    files: Vec<Attachment>,
) -> Vec<Attachment> {
    if named_paths(text).is_empty() {
        return files;
    }
    let Some(since) = app.order_start(bot_id) else {
        return files;
    };
    let (app, bot, text) = (app.clone(), bot_id.to_string(), text.to_string());
    let had = files.clone();
    let work = tokio::spawn(async move {
        let mut files = files;
        let mut shown = shown_since(&app, &bot, since);
        shown.extend(files.iter().cloned());
        add_named(&app, &bot, &text, &mut files, &mut shown, since).await;
        files
    });
    match tokio::time::timeout(BEFORE_POST, work).await {
        Ok(Ok(found)) => found,
        _ => had,
    }
}

/// After a turn of `bot_id`: files its chat messages name and that got no card while posting. A
/// message with nothing below it gets the card itself; else the card is a new block at the bottom,
/// so nothing the user reads moves. `since` is when the order began.
pub async fn after_turn(app: Arc<App>, bot_id: String, before: i64, started: i64, since: i64) {
    let direct: Vec<Message> = app.db.bot_messages_after(&bot_id, before);
    let group = app.db.group_messages_of(&bot_id, started);
    let mut shown = shown_since(&app, &bot_id, since);
    shown.extend(direct.iter().flat_map(|m| m.attachments.clone()));
    for m in direct.into_iter().filter(|m| !m.error) {
        let mut files = m.attachments.clone();
        if !add_named(&app, &bot_id, &m.text, &mut files, &mut shown, since).await {
            continue;
        }
        place(&app, m, files);
    }
    for m in group {
        let mut files = m.attachments.clone();
        if !add_named(&app, &bot_id, &m.text, &mut files, &mut shown, since).await {
            continue;
        }
        let grew = files.len() > m.attachments.len();
        if grew && app.db.last_group_message(&m.group_id) != Some(m.id) {
            let added = files.split_off(m.attachments.len());
            if let Ok(late) =
                app.db
                    .add_group_message_with(&m.group_id, Some(&bot_id), "", None, &added)
            {
                app.push_group_message(&late);
            }
        }
        if app.db.set_group_message_files(m.id, &files).is_ok()
            && let Some(updated) = app.db.group_message(m.id)
        {
            app.push_group_message(&updated);
        }
    }
}

/// Gives the answer `m` its new set of cards `files` (its own first). With something below it,
/// the new ones become their own block at the bottom, so nothing the user reads moves.
pub fn place(app: &Arc<App>, m: Message, mut files: Vec<Attachment>) {
    let grew = files.len() > m.attachments.len();
    if grew && app.db.last_message_of(&m.bot_id) != Some(m.id) {
        let added = files.split_off(m.attachments.len());
        if let Ok(late) = app.db.add_bot_message_with(&m.bot_id, "", &added) {
            app.push_message(&late);
        }
    }
    if app.db.set_message_files(m.id, &files).is_ok()
        && let Some(updated) = app.db.message(m.id)
    {
        app.push_message(&updated);
    }
}

/// The chats (data folder, Orbi) whose last messages are being looked through right now.
static LOOKING: Mutex<Vec<(std::path::PathBuf, String)>> = Mutex::new(Vec::new());

/// Leaves [`LOOKING`] also when the look ends early.
struct Looking((std::path::PathBuf, String));

impl Drop for Looking {
    fn drop(&mut self) {
        let mut all = crate::runner::lock(&LOOKING);
        if let Some(at) = all.iter().position(|one| *one == self.0) {
            all.swap_remove(at);
        }
    }
}

/// A file that `mac move` brought to the Mac gets its one card (ADR 45): a new block at the bottom
/// of the Orbi's chat, so nothing above it moves. `words` stand above the card. `None`: the Orbi
/// still works or its last messages are being looked through, so their own card may still come.
pub fn show_moved(
    app: &Arc<App>,
    bot_id: &str,
    path: &str,
    size: i64,
    since: i64,
    words: &str,
) -> Option<()> {
    let chat = (app.cfg.data_dir.clone(), bot_id.to_string());
    if app.is_held_or_busy(bot_id) || crate::runner::lock(&LOOKING).contains(&chat) {
        return None;
    }
    let there = shown_since(app, bot_id, since)
        .iter()
        .any(|f| f.mac_path.as_deref().is_some_and(|p| same_place(p, path)));
    let name = file_name(path);
    let card = (!there && result_kind(name) && !copy_only(name))
        .then(|| register_on_mac(app, bot_id, path, size))
        .flatten();
    if card.is_none() && words.is_empty() {
        return Some(());
    }
    let files: Vec<Attachment> = card.into_iter().collect();
    if let Ok(late) = app.db.add_bot_message_with(bot_id, words, &files) {
        let unread = crate::db::BotPatch {
            unread: Some(true),
            ..Default::default()
        };
        let _ = app.db.update_bot(bot_id, unread);
        app.push_message(&late);
    }
    Some(())
}

/// Runs [`after_turn`] beside the queue: the next turn does not wait for the Mac.
pub fn spawn_after_turn(app: &Arc<App>, bot_id: &str, before: i64, started: i64, msg: &Message) {
    let since = app.root_of(msg).created_at.min(started);
    let chat = (app.cfg.data_dir.clone(), bot_id.to_string());
    crate::runner::lock(&LOOKING).push(chat.clone());
    let looking = Looking(chat);
    let work = after_turn(app.clone(), bot_id.to_string(), before, started, since);
    tokio::spawn(async move {
        let _looking = looking;
        // A Mac that stopped answering must not keep this alive.
        let _ = tokio::time::timeout(Duration::from_secs(120), work).await;
    });
}

/// `GET /api/attachments/{id}/original`: where on the Mac the original of a card lies. Read by
/// the Mac app, which checks the file itself before it opens anything.
pub fn original(app: &App, id: &str) -> Option<Value> {
    let path = app.db.attachment(id)?.mac_path?;
    Some(json!({ "path": path }))
}

#[cfg(test)]
mod tests;
