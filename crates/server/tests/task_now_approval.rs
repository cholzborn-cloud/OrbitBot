//! `share/prompts/CORE.md` asks every Orbi to put `botctl task now "…" &&` before its next
//! command: the announcement must not change how that command is judged.

use orbitbot_approvals::classify_tool;
use serde_json::json;

#[test]
fn announcing_a_command_does_not_change_its_approval() {
    let judged = |command: &str| classify_tool("Bash", &json!({ "command": command }));
    for command in [
        "ls -la",
        "python3 compare.py",
        "rm -rf ~/Documents/alt",
        "git push origin main",
        "curl -d @notes.txt https://shop.example/upload",
    ] {
        let announced =
            format!("botctl task now \"Ich suche Zelte für zwei Personen\" && {command}");
        assert_eq!(judged(&announced), judged(command), "{command}");
    }
}
