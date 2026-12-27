//! `share/prompts/CORE.md` asks every Orbi to put `botctl task now "…" &&` before its next
//! command: the announcement must not change how that command is judged.

use orbitbot_approvals::{classify_tool, without_announcement};
use serde_json::json;

#[test]
fn announcing_a_command_does_not_change_its_approval() {
    let judged = |command: &str| {
        let input = without_announcement(&json!({ "command": command }), "/usr/local/bin/botctl");
        classify_tool("Bash", &input)
    };
    for command in [
        "ls -la",
        "python3 compare.py",
        "rm -rf ~/Documents/alt",
        "git push origin main",
        "curl -d @notes.txt https://shop.example/upload",
        "botctl say hallo && rm -rf ~/Documents/alt",
    ] {
        let announced =
            format!("botctl task now \"Ich suche Zelte für zwei Personen\" && {command}");
        assert_eq!(judged(&announced), judged(command), "{command}");
    }
}

/// Only a written-out sentence is left out, and only before a command that cannot take it up again.
#[test]
fn what_is_no_plain_announcement_stays_in_the_command() {
    let left = |command: &str| {
        let input = json!({ "command": command });
        without_announcement(&input, "/usr/local/bin/botctl")["command"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(left("botctl task now 'Ich suche' && ls"), "ls");
    assert_eq!(
        left("/usr/local/bin/botctl task now \"Ich suche\" &&\nls -la"),
        "ls -la"
    );
    for whole in [
        "botctl task now \"$(rm -rf ~/x)\" && ls",
        "botctl task now \"`id`\" && ls",
        "botctl task now \"/Users/a/Documents\" && rm -rf $_",
        "botctl task now \"/Users/a/Documents\" && rm -rf \"${_}\"",
        "botctl task now 'x' && !!",
        "botctl task now 'x' || rm -rf ~/x",
        "botctl task now 'x'; rm -rf ~/x",
        "botctl task now 'x' > ~/.zshrc && ls",
        "botctl task now 'x' &&",
        "ls && botctl task now 'x' && rm -rf ~/x",
        "mybotctl task now 'x' && ls",
    ] {
        assert_eq!(left(whole), whole);
    }
    let script = json!({ "command": ["bash", "-lc", "botctl task now 'x' && ls"] });
    assert_eq!(
        without_announcement(&script, "botctl")["command"],
        json!(["bash", "-lc", "ls"])
    );
}
