//! The session files the AI programs keep of a chat. OrbitBot notes every session it starts with
//! its chat (`chat_sessions`), so "Chat leeren" deletes exactly these files (maintainer,
//! 2026-12-25): never by age or by folder, only names that hold the saved session id, never through
//! a link, and never while the id belongs to another chat too. Only where an Orbi has a home of its
//! own (a container, directly on the Mac); on a computer over SSH the programs of the user keep
//! their sessions in the same folders.

use crate::db::{Db, DbResult, now};
use crate::sandbox::at;
use rusqlite::{Connection, Transaction, params};
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

/// Where a program keeps sessions, below the home of an Orbi. `*` in `folder` is any one folder.
pub struct Place {
    pub folder: &'static [&'static str],
    pub name: Name,
}

/// How the name of an entry holds the id of its session.
pub enum Name {
    /// The id alone: a folder of this session.
    Id,
    /// The id, then this: `<id>.jsonl`.
    With(&'static str),
    /// Any file whose name goes on after the id and a point: `<id>.db`, `<id>.db-wal`.
    AnyEnding,
    /// Starts with the first text and ends with the id and the second.
    Between(&'static str, &'static str),
}

impl Name {
    fn is(&self, name: &str, id: &str) -> bool {
        match self {
            Self::Id => name == id,
            Self::With(end) => name.strip_prefix(id) == Some(end),
            Self::AnyEnding => name
                .strip_prefix(id)
                .is_some_and(|end| end.starts_with('.')),
            Self::Between(start, end) => {
                name.starts_with(start)
                    && name
                        .strip_suffix(end)
                        .and_then(|name| name.strip_suffix(id))
                        .is_some_and(|before| before.ends_with('-'))
            }
        }
    }
}

/// The direct chat of an Orbi, in `chat_sessions`, `worklog` and `approvals`.
pub const DIRECT: &str = "direct";
/// Work for other Orbis: no chat of the user, so clearing one never touches it.
pub const PEER: &str = "peer";

pub fn group(id: &str) -> String {
    format!("group:{id}")
}

/// SQL: the chat `?2` is a group that is deleted.
pub const GROUP_GONE: &str = "(COALESCE(?2, '') LIKE 'group:%'
    AND NOT EXISTS (SELECT 1 FROM groups WHERE id = substr(?2, 7)))";

pub fn routine(id: &str) -> String {
    format!("routine:{id}")
}

/// Every program names its sessions with a UUID. Anything else could be a path or fit the name of
/// something that is no session.
fn is_uuid(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Deletes what the program keeps of session `id` below `bot_dir`/home. Every folder is opened
/// relative to the one before and never through a link (the Orbi can write there). What goes is
/// moved into `scratch` first, a folder on the same disk no Orbi reaches, and deleted there.
pub fn delete(bot_dir: &Path, places: &[Place], id: &str, scratch: &Path) -> Result<()> {
    if !is_uuid(id) {
        return Err(Error::new(ErrorKind::InvalidInput, "not a session id"));
    }
    let home = match at::open_root(bot_dir).and_then(|dir| at::open_dir(&dir, "home")) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        home => home?,
    };
    std::fs::create_dir_all(scratch)?;
    let bin = at::open_root(scratch)?;
    let mut failed = None;
    for place in places {
        in_place(&home, place.folder, &mut |dir| {
            for (entry, _) in at::entries(dir)? {
                if place.name.is(&entry, id) {
                    let gone = format!("gone-{}", crate::short_id());
                    at::rename_between(dir, &entry, &bin, &gone)?;
                    let gone = scratch.join(gone);
                    // A link is deleted itself, never what it points to.
                    if std::fs::symlink_metadata(&gone)?.is_dir() {
                        std::fs::remove_dir_all(&gone)?;
                    } else {
                        std::fs::remove_file(&gone)?;
                    }
                }
            }
            Ok(())
        })
        .unwrap_or_else(|e| failed = Some(e));
    }
    failed.map_or(Ok(()), Err)
}

/// Calls `found` for every folder `path` names below `dir`. A missing folder and a link are none.
fn in_place(dir: &File, path: &[&str], found: &mut dyn FnMut(&File) -> Result<()>) -> Result<()> {
    let Some((first, rest)) = path.split_first() else {
        return found(dir);
    };
    let names = if *first == "*" {
        at::entries(dir)?
            .into_iter()
            .filter(|(_, kind)| [0, at::DT_DIR].contains(kind))
            .map(|(name, _)| name)
            .collect()
    } else {
        vec![(*first).to_string()]
    };
    for name in names {
        if let Ok(next) = at::open_dir(dir, &name) {
            in_place(&next, rest, found)?;
        }
    }
    Ok(())
}

/// A session of a cleared chat whose files still have to go.
pub struct Cleared {
    pub bot_id: String,
    pub harness: String,
    pub session_id: String,
}

/// The table, and the sessions of a database from before it. Which chat older lines of the work log
/// and older approvals belong to is not known: their `chat` stays empty.
pub fn create(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_sessions (
           bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
           chat TEXT NOT NULL,
           session_id TEXT NOT NULL,
           harness TEXT NOT NULL,
           cleared INTEGER NOT NULL DEFAULT 0,
           created_at INTEGER NOT NULL,
           PRIMARY KEY (bot_id, chat, session_id)
         );
         INSERT OR IGNORE INTO chat_sessions (bot_id, chat, session_id, harness, created_at)
           SELECT id, 'direct', session_id, harness, 0 FROM bots WHERE session_id IS NOT NULL;
         INSERT OR IGNORE INTO chat_sessions (bot_id, chat, session_id, harness, created_at)
           SELECT m.bot_id, 'group:' || g.id, m.session_id, COALESCE(g.harness, 'claude'), 0
           FROM group_members m JOIN groups g ON g.id = m.group_id WHERE m.session_id IS NOT NULL;",
    )
}

/// Part of clearing or deleting `chat`: its sessions are marked, its lines of the work log and its
/// decided approvals go. Open approvals stay, and so do those of orders and purchase permissions:
/// they are the record of what was paid.
pub fn clear(tx: &Transaction, chat: &str, bot_id: Option<&str>) -> DbResult<()> {
    let of = "chat = ?1 AND (?2 IS NULL OR bot_id = ?2)";
    tx.execute(
        &format!("UPDATE chat_sessions SET cleared = 1 WHERE {of}"),
        params![chat, bot_id],
    )?;
    tx.execute(
        &format!("DELETE FROM worklog WHERE {of}"),
        params![chat, bot_id],
    )?;
    tx.execute(
        &format!(
            "DELETE FROM approvals WHERE {of} AND status != 'pending'
             AND kind NOT LIKE 'order:%' AND kind NOT LIKE 'grant:%'"
        ),
        params![chat, bot_id],
    )?;
    Ok(())
}

impl Db {
    /// The program named the session it writes this chat into.
    pub fn note_session(
        &self,
        bot_id: &str,
        chat: &str,
        harness: &str,
        session_id: &str,
    ) -> DbResult<()> {
        self.conn().execute(
            // Its group was deleted meanwhile: the file goes with the next tidying.
            &format!(
                "INSERT INTO chat_sessions (bot_id, chat, session_id, harness, created_at, cleared)
                 VALUES (?1, ?2, ?3, ?4, ?5, {GROUP_GONE})
                 ON CONFLICT (bot_id, chat, session_id) DO UPDATE SET cleared = excluded.cleared"
            ),
            params![bot_id, chat, session_id, harness, now()],
        )?;
        Ok(())
    }

    /// The sessions of cleared chats that no other chat, routine or Orbi uses.
    pub fn cleared_sessions(&self) -> DbResult<Vec<Cleared>> {
        let c = self.conn();
        let mut s = c.prepare(
            "SELECT DISTINCT bot_id, harness, session_id FROM chat_sessions AS s WHERE cleared = 1
             AND NOT EXISTS (SELECT 1 FROM chat_sessions o
                             WHERE o.session_id = s.session_id AND o.cleared = 0)
             AND NOT EXISTS (SELECT 1 FROM bots
                             WHERE s.session_id IN (session_id, peer_session_id))
             AND NOT EXISTS (SELECT 1 FROM group_members g WHERE g.session_id = s.session_id)
             AND NOT EXISTS (SELECT 1 FROM routines r WHERE r.session_id = s.session_id)",
        )?;
        let rows = s.query_map([], |r| {
            Ok(Cleared {
                bot_id: r.get(0)?,
                harness: r.get(1)?,
                session_id: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn session_deleted(&self, gone: &Cleared) -> DbResult<()> {
        self.conn().execute(
            "DELETE FROM chat_sessions WHERE cleared = 1 AND bot_id = ?1 AND session_id = ?2",
            params![gone.bot_id, gone.session_id],
        )?;
        Ok(())
    }

    /// Which chat an approval belongs to (`App::chat_of_run`).
    pub fn set_approval_chat(&self, id: i64, chat: Option<&str>) -> DbResult<()> {
        self.conn().execute(
            "UPDATE approvals SET chat = ?2 WHERE id = ?1",
            params![id, chat],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const GONE: &str = "0196f0aa-1111-7222-8333-0123456789ab";
    const KEPT: &str = "0196f0aa-1111-7222-8333-0123456789ac";

    fn put(home: &Path, file: &str) -> PathBuf {
        let path = home.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "Gespräch").unwrap();
        path
    }

    /// Of every program: the files of one session go, every other session and the sign-in stay.
    #[test]
    fn only_the_files_of_the_named_session_go() {
        for (harness, login, files) in [
            (
                "claude",
                ".claude/.credentials.json",
                &[
                    ".claude/projects/-w/ID.jsonl",
                    ".claude/projects/-w/ID/tool-results/a.txt",
                    ".claude/projects/-other/ID.jsonl",
                    ".claude/file-history/ID/a",
                ][..],
            ),
            (
                "codex",
                ".codex/auth.json",
                &[
                    ".codex/sessions/2026/12/25/rollout-2026-12-25T10-00-00-ID.jsonl",
                    ".codex/archived_sessions/rollout-2026-12-24T10-00-00-ID.jsonl.zst",
                ],
            ),
            (
                "cursor",
                ".cursor/auth.json",
                &[
                    ".cursor/chats/0a1b/ID/store.db",
                    ".cursor/projects/w/agent-transcripts/ID/ID.jsonl",
                ],
            ),
            (
                "antigravity",
                ".gemini/oauth_creds.json",
                &[
                    ".gemini/antigravity-cli/conversations/ID.db-wal",
                    ".gemini/antigravity-cli/conversations/ID.db",
                    ".gemini/antigravity-cli/implicit/ID.pb",
                    ".gemini/antigravity-cli/brain/ID/plan.md",
                ],
            ),
        ] {
            let dir = crate::runner::test_dir();
            let home = dir.join("home");
            let of = |id: &str| -> Vec<PathBuf> {
                let named = files.iter().map(|file| put(&home, &file.replace("ID", id)));
                named.collect()
            };
            let (gone, kept) = (of(GONE), of(KEPT));
            let mut kept = kept;
            kept.push(put(&home, login));
            // Names that only look alike.
            kept.push(put(&home, &files[0].replace("ID", &format!("{GONE}0"))));
            let places = crate::adapters::get(harness).unwrap().sessions();
            let scratch = dir.join("uploads");
            delete(&dir, places, GONE, &scratch).unwrap();
            for file in gone {
                assert!(!file.exists(), "{}", file.display());
            }
            for file in kept {
                assert!(file.exists(), "{}", file.display());
            }
            assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0);
            // Nothing is there any more: no error.
            delete(&dir, places, GONE, &scratch).unwrap();
            for id in ["", "*", "..", "../../x", "abc", &GONE[1..]] {
                assert!(delete(&dir, places, id, &scratch).is_err(), "{id:?}");
            }
        }
    }

    /// An Orbi can make every folder of its home a link: nothing outside is ever touched.
    #[test]
    fn a_link_leads_nowhere() {
        use std::os::unix::fs::symlink;
        let dir = crate::runner::test_dir();
        let outside = dir.join("outside");
        let file = put(&outside, &format!("w/{GONE}.jsonl"));
        let folder = put(&outside, &format!("w/{GONE}/a.txt"));
        let places = crate::adapters::get("claude").unwrap().sessions();
        let check = |bot: &str| {
            delete(&dir.join(bot), places, GONE, &dir.join("uploads")).ok();
            assert!(file.exists() && folder.exists(), "{bot}");
        };
        let claude = dir.join("a/home/.claude");
        std::fs::create_dir_all(&claude).unwrap();
        symlink(&outside, claude.join("projects")).unwrap();
        check("a");
        let projects = dir.join("b/home/.claude/projects");
        std::fs::create_dir_all(&projects).unwrap();
        symlink(outside.join("w"), projects.join("w")).unwrap();
        check("b");
        let project = dir.join("c/home/.claude/projects/w");
        std::fs::create_dir_all(&project).unwrap();
        symlink(outside.join("w").join(GONE), project.join(GONE)).unwrap();
        check("c");
        assert!(std::fs::symlink_metadata(project.join(GONE)).is_err());
        std::fs::create_dir_all(dir.join("d")).unwrap();
        symlink(&outside, dir.join("d/home")).unwrap();
        check("d");
    }

    /// The transcript of a session in the home of an Orbi.
    fn transcript(app: &crate::runner::App, bot: &str, id: &str) -> PathBuf {
        let home = app.cfg.data_dir.join("bots").join(bot).join("home");
        put(&home, &format!(".claude/projects/w/{id}.jsonl"))
    }

    fn id(n: usize) -> String {
        format!("0196f0aa-1111-7222-8333-{n:012}")
    }

    /// Clearing the direct chat takes its sessions, also an earlier one, its work log and its
    /// decided approvals. What belongs to a group, another Orbi, an order or nobody sure stays.
    #[test]
    fn a_cleared_chat_takes_its_sessions_log_and_decided_approvals() {
        let (app, ..) = crate::on_mac::test_jail::mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ids = [bot.id.clone()];
        let group = group(&app.db.save_group(None, Some("Team"), Some(&ids)).unwrap());
        let chats = [DIRECT, DIRECT, PEER, group.as_str(), "routine:r1"];
        let mut files = Vec::new();
        for (n, chat) in chats.iter().enumerate() {
            app.db
                .note_session(&bot.id, chat, "claude", &id(n))
                .unwrap();
            files.push(transcript(&app, &bot.id, &id(n)));
        }
        // One id in two chats is in use as long as one of them is.
        app.db
            .note_session(&bot.id, DIRECT, "claude", &id(5))
            .unwrap();
        app.db
            .note_session(&bot.id, PEER, "claude", &id(5))
            .unwrap();
        files.push(transcript(&app, &bot.id, &id(5)));
        let approve = |kind: &str, chat: Option<&str>, status: Option<&str>| {
            let a = app
                .db
                .add_approval(&bot.id, "loeschen", kind, kind, None, "user", None)
                .unwrap();
            app.db.set_approval_chat(a.id, chat).unwrap();
            if let Some(status) = status {
                app.db.decide_approval(a.id, status).unwrap();
            }
            a.id
        };
        let gone = [
            approve("app", Some(DIRECT), Some("allowed")),
            approve("approve", Some(DIRECT), Some("denied")),
        ];
        let kept = [
            approve("approve", Some(DIRECT), None),
            approve("order:o1", Some(DIRECT), Some("allowed")),
            approve("grant:g1", Some(DIRECT), Some("allowed")),
            approve("approve", Some(&group), Some("allowed")),
            approve("approve", Some(PEER), Some("allowed")),
            approve("approve", None, Some("allowed")),
        ];
        for chat in [Some(DIRECT), Some(PEER), Some(group.as_str()), None] {
            app.db
                .add_log(&bot.id, chat, chat.unwrap_or("alt"))
                .unwrap();
        }
        assert!(app.clear_chat(&bot.id).unwrap());
        app.delete_cleared_sessions_now();
        let there: Vec<bool> = files.iter().map(|file| file.exists()).collect();
        assert_eq!(there, [false, false, true, true, true, true]);
        assert!(gone.iter().all(|id| app.db.approval(*id).is_none()));
        assert!(kept.iter().all(|id| app.db.approval(*id).is_some()));
        let log = serde_json::json!(app.db.worklog(&bot.id, 10)).to_string();
        assert!(!log.contains(DIRECT), "{log}");
        for chat in [PEER, group.as_str(), "alt"] {
            assert!(log.contains(chat), "{log}");
        }
    }

    /// On a computer shared with the user nothing is deleted, and neither while another Orbi or a
    /// routine still names the same session.
    #[test]
    fn in_doubt_a_session_stays() {
        let app = crate::runner::test_app();
        assert_eq!(app.pc.name(), "local");
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .note_session(&bot.id, DIRECT, "claude", GONE)
            .unwrap();
        let file = transcript(&app, &bot.id, GONE);
        assert!(app.clear_chat(&bot.id).unwrap());
        app.delete_cleared_sessions_now();
        assert!(file.exists());

        let (app, ..) = crate::on_mac::test_jail::mac_app();
        let [bot, other] = ["Ava", "Bea"].map(|name| {
            let first = name == "Ava";
            app.db.create_bot(name, None, "claude", None, None, first)
        });
        let named_by = |sql: &str, id: &str| {
            app.db
                .note_session(&bot.id, DIRECT, "claude", GONE)
                .unwrap();
            let file = transcript(&app, &bot.id, GONE);
            app.db.conn().execute(sql, [id]).unwrap();
            assert!(app.clear_chat(&bot.id).unwrap());
            app.delete_cleared_sessions_now();
            file.exists()
        };
        let set = |bot: &str, column: &str, id: &str| {
            let sql = format!("UPDATE bots SET {column} = '{id}' WHERE id = ?1");
            named_by(&sql, bot)
        };
        assert!(set(&other.id, "session_id", GONE));
        set(&other.id, "session_id", KEPT);
        assert!(set(&bot.id, "peer_session_id", GONE));
        assert!(!set(&bot.id, "peer_session_id", KEPT));
    }

    /// A turn that a deleted group stopped ends after that: it leaves nothing behind.
    #[test]
    fn what_a_turn_leaves_after_its_group_is_deleted_goes_too() {
        let (app, ..) = crate::on_mac::test_jail::mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ids = [bot.id.clone()];
        let made = app.db.save_group(None, Some("Team"), Some(&ids)).unwrap();
        let chat = group(&made);
        app.db.delete_group(&made).unwrap();
        app.db.note_session(&bot.id, &chat, "claude", GONE).unwrap();
        app.db.add_log(&bot.id, Some(&chat), "Frage").unwrap();
        let file = transcript(&app, &bot.id, GONE);
        app.delete_cleared_sessions_now();
        assert!(!file.exists());
        assert!(app.db.worklog(&bot.id, 10).is_empty());
    }

    /// The program of a turn that was just stopped may still write its file: it goes once it ended.
    #[test]
    fn the_session_of_a_program_that_still_ends_goes_after_it() {
        let (app, ..) = crate::on_mac::test_jail::mac_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.db
            .note_session(&bot.id, DIRECT, "claude", GONE)
            .unwrap();
        let file = transcript(&app, &bot.id, GONE);
        app.stopping_for_test(&bot.id, 1);
        assert!(app.clear_chat(&bot.id).unwrap());
        app.delete_cleared_sessions_now();
        assert!(file.exists());
        app.lift_stop_gate(&bot.id);
        assert!(!file.exists());
    }

    /// The same for a group, for the sessions of every member, also when the group is deleted.
    #[test]
    fn a_cleared_or_deleted_group_takes_its_sessions() {
        for delete in [false, true] {
            let (app, ..) = crate::on_mac::test_jail::mac_app();
            let bots = ["Ava", "Bea"].map(|name| {
                app.db
                    .create_bot(name, None, "claude", None, None, name == "Ava")
                    .id
            });
            let made = app.db.save_group(None, Some("Team"), Some(&bots)).unwrap();
            let chat = group(&made);
            let mut files = Vec::new();
            for (n, bot) in bots.iter().enumerate() {
                app.db.note_session(bot, &chat, "claude", &id(n)).unwrap();
                app.db
                    .set_group_session(&made, bot, "claude", Some(&id(n)))
                    .unwrap();
                app.db.add_log(bot, Some(&chat), "in der Gruppe").unwrap();
                files.push(transcript(&app, bot, &id(n)));
            }
            app.db
                .note_session(&bots[0], DIRECT, "claude", &id(7))
                .unwrap();
            let direct = transcript(&app, &bots[0], &id(7));
            if delete {
                app.db.delete_group(&made).unwrap();
            } else {
                app.db.clear_group_messages(&made).unwrap();
            }
            app.delete_cleared_sessions_now();
            assert!(files.iter().all(|file| !file.exists()), "{delete}");
            assert!(direct.exists());
            assert!(bots.iter().all(|bot| app.db.worklog(bot, 10).is_empty()));
        }
    }
}
