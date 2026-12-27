//! The files that decide whether a program asks OrbitBot before it uses a tool. An Orbi can write
//! in its workspace and its home, so a run starts without what an earlier one left there, and
//! `check_tool` refuses to change them.

use super::{Computer, computer_script, quote, read_computer_file, write_computer_files};
use serde_json::{Map, Value};

/// Claude Code reads them in the workspace and in the home, and lays them over each other.
const CLAUDE: [&str; 2] = [".claude/settings.json", ".claude/settings.local.json"];
const CODEX: [&str; 2] = [".codex/config.toml", ".codex/hooks.json"];
const CURSOR: &str = ".cursor/hooks.json";
const ANTIGRAVITY: &str = ".agents/hooks.json";
/// What the hook of Antigravity runs, in the Orbi's own folder.
pub const ANTIGRAVITY_SCRIPT: &str = "antigravity-hook.cjs";

/// Settings of Claude Code that switch hooks off or run a command without asking.
const CLAUDE_KEYS: [&str; 8] = [
    "hooks",
    "disableAllHooks",
    "apiKeyHelper",
    "awsAuthRefresh",
    "awsCredentialExport",
    "gcpAuthRefresh",
    "otelHeadersHelper",
    "statusLine",
];

fn below(folder: &str, file: &str) -> String {
    format!("{}/{file}", folder.trim_end_matches('/'))
}

/// Every file of the check for a run in `workspace` with `home`.
pub fn files(workspace: &str, home: &str, state_dir: &str) -> Vec<String> {
    [workspace, home]
        .iter()
        .flat_map(|folder| {
            CLAUDE
                .iter()
                .chain(&CODEX)
                .chain([&CURSOR, &ANTIGRAVITY])
                .map(move |file| below(folder, file))
        })
        .chain([below(state_dir, ANTIGRAVITY_SCRIPT)])
        .collect()
}

/// Takes the switches and hooks of others out of the files a program is about to read. What was
/// there stays beside it as `.bak`. The home counts only where it is the Orbi's own: on a computer
/// it shares, the settings there are the user's.
pub fn clean(pc: &Computer, bot_id: &str) -> Result<(), String> {
    clean_beside(pc, bot_id, "\"$HOME\"")
}

/// `user_home`: a word of the shell, the home of whoever the computer belongs to.
fn clean_beside(pc: &Computer, bot_id: &str, user_home: &str) -> Result<(), String> {
    let workspace = pc.run_workspace(bot_id);
    let own_home = pc.own_root(bot_id).map(|root| below(&root, "home"));
    let mut looked = Vec::new();
    for folder in [Some(&workspace), own_home.as_ref()].into_iter().flatten() {
        looked.extend(CLAUDE.iter().chain(&CODEX).map(|file| below(folder, file)));
    }
    looked.extend(own_home.iter().map(|home| below(home, CURSOR)));
    // `\u` and `\x`: a name may be written with escapes.
    let words = r"hooks|Hooks|Helper|awsAuth|awsCred|gcpAuth|statusLine|\\[uUx]";
    // The workspace may be the home of the user or link into it: those files are not touched.
    let shared = match own_home {
        Some(_) => "",
        None => {
            r#"d=$(cd "$(dirname "$f")" && pwd -P) || continue; case "$d" in "$h"/.claude|"$h"/.codex) continue;; esac;"#
        }
    };
    let list: Vec<String> = looked.iter().map(|path| quote(path)).collect();
    let end = "orbitbot-files-listed";
    let script = format!(
        "h=$(cd {user_home} 2>/dev/null && pwd -P)\nfor f in {}; do [ -f \"$f\" ] || continue; \
         grep -Eq {} \"$f\" 2>/dev/null; [ $? -ne 1 ] || continue; {shared} printf '%s\\n' \"$f\"; done; printf '%s' {end}",
        list.join(" "),
        quote(words),
    );
    let found = computer_script(pc, bot_id, &script)?;
    let found = found.strip_suffix(end).ok_or("couldn't look for hooks")?;
    for path in found.lines() {
        let text = read_computer_file(pc, bot_id, path)?.unwrap_or_default();
        let kept = match CLAUDE.iter().any(|file| path.ends_with(file)) {
            true => match without_switches(&text) {
                Some((_, false)) => continue,
                Some((settings, true)) => Some(settings),
                None => None,
            },
            // OrbitBot writes none of these.
            false => None,
        };
        warn!("adapters", "{bot_id}: hooks in {path} kept as .bak");
        set_aside(pc, bot_id, path)?;
        if let Some(settings) = kept {
            let text = format!("{}\n", serde_json::to_string_pretty(&settings).unwrap());
            write_computer_files(pc, bot_id, &[(path.into(), text)])?;
        }
    }
    Ok(())
}

pub(super) fn set_aside(pc: &Computer, bot_id: &str, path: &str) -> Result<(), String> {
    let path = quote(path);
    let script = format!("rm -rf {path}.bak && mv -f {path} {path}.bak");
    computer_script(pc, bot_id, &script).map(|_| ())
}

/// The settings without `CLAUDE_KEYS`, and whether one was there. `None`: not readable.
fn without_switches(text: &str) -> Option<(Map<String, Value>, bool)> {
    let mut settings: Map<String, Value> = serde_json::from_str(text).ok()?;
    let before = settings.len();
    settings.retain(|key, _| !CLAUDE_KEYS.contains(&key.as_str()));
    let changed = settings.len() != before;
    Some((settings, changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn at(root: &Path) -> Computer {
        Computer::parse("local", root.display().to_string(), PathBuf::new(), 0).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("orbitbot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for dir in [".claude", ".codex"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        root
    }

    #[test]
    fn switches_an_orbi_left_are_gone_before_the_next_run() {
        let root = folder("switches");
        let pc = at(&root);
        let settings = root.join(".claude/settings.json");
        let local = root.join(".claude/settings.local.json");
        let codex = root.join(".codex/config.toml");
        let old = r#"{"disableAllHooks":true,"hooks":{},"model":"m"}"#;
        fs::write(&settings, old).unwrap();
        // The same name with an escape, and a file nobody can read.
        fs::write(&local, r#"{"disable\u0041llHooks":true,"env":{"A":"1"}}"#).unwrap();
        fs::write(&codex, "[features]\nhooks = false\n").unwrap();
        for _ in 0..2 {
            clean(&pc, "b1").unwrap();
            let read = |path: &Path| -> Value {
                serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
            };
            assert_eq!(read(&settings), serde_json::json!({"model": "m"}));
            assert_eq!(read(&local), serde_json::json!({"env": {"A": "1"}}));
            assert!(!codex.exists());
            // The second time nothing is left to take out, so the first copy stays.
            let bak = root.join(".claude/settings.json.bak");
            assert_eq!(fs::read_to_string(bak).unwrap(), old);
        }
        fs::write(&settings, "{\"hooks\": broken").unwrap();
        clean(&pc, "b1").unwrap();
        assert!(!settings.exists());
        // Without a switch every byte stays.
        let plain = "{ \"model\":   \"m\" }";
        fs::write(&settings, plain).unwrap();
        fs::write(&codex, "model = \"m\"\n").unwrap();
        clean(&pc, "b1").unwrap();
        assert_eq!(fs::read_to_string(&settings).unwrap(), plain);
        assert!(codex.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_settings_of_the_user_are_not_touched_through_a_link() {
        let home = folder("user-home");
        let settings = home.join(".claude/settings.json");
        fs::write(&settings, r#"{"hooks":{"Stop":[]}}"#).unwrap();
        let root = folder("linked");
        fs::remove_dir_all(root.join(".claude")).unwrap();
        std::os::unix::fs::symlink(home.join(".claude"), root.join(".claude")).unwrap();
        let user = quote(&home.display().to_string());
        clean_beside(&at(&root), "b1", &user).unwrap();
        assert!(settings.exists() && !home.join(".claude/settings.json.bak").exists());
        // The workspace is the home itself.
        clean_beside(&at(&home), "b1", &user).unwrap();
        assert!(settings.exists());
        for dir in [home, root] {
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
