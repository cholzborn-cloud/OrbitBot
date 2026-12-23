//! Which words of a `botctl` command a person reads. Only those get their written-out line breaks
//! (`line_breaks.rs`), before the command is sent; files, addresses and commands stay as they are.

use super::line_breaks::real_breaks;
use serde_json::Value;

/// The value after these is a path, an address, a command or somebody else's words.
const VERBATIM: [&str; 10] = [
    "--file",
    "--url",
    "--command",
    "--screenshot",
    "--image",
    "--json",
    "--said",
    "--origin",
    "--account",
    "--tool",
];
/// The value after these is one line: a break becomes a space.
const ONE_LINE: [&str; 6] = [
    "--subject",
    "--title",
    "--step",
    "--name",
    "--variant",
    "--shop",
];

/// Repairs the words of one `botctl` command that a person reads.
pub fn repair(args: &mut [String]) {
    let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    // Some commands take a text only after certain flags: their other words are files or commands.
    let only: Option<&[&str]> = match words.as_slice() {
        ["show", ..] => Some(&["--text", "--text-after"]),
        ["mac", ..] => Some(&["--why"]),
        ["brain", "write"] => Some(&["--text"]),
        ["approve", "--all"] => return,
        [
            "say" | "ask" | "draft" | "send" | "handoff" | "approve" | "teach",
            ..,
        ]
        | ["plan" | "step" | "finish", ..]
        | ["cart" | "order" | "parcel" | "watch" | "grant", ..]
        | ["task", "note"]
        | ["orbi" | "routine", "add" | "update"] => None,
        _ => return,
    };
    let title = matches!(words.as_slice(), ["step", "add"]);
    let mut before = String::new();
    for arg in args.iter_mut().skip(1) {
        // `mac run -- CMD …`: the rest is the command.
        if only.is_some() && arg == "--" {
            return;
        }
        let flag = std::mem::replace(&mut before, arg.clone());
        if only.map_or(VERBATIM.contains(&flag.as_str()), |only| {
            !only.contains(&flag.as_str())
        }) {
            continue;
        }
        let text = real_breaks(arg);
        *arg = if title || ONE_LINE.contains(&flag.as_str()) {
            one_line(arg, text)
        } else {
            text
        };
    }
}

fn one_line(before: &str, after: String) -> String {
    if before == after {
        return after;
    }
    after.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The same for the texts of a card. JSON has its own line break, so only a doubly escaped one
/// (`"a\\nb"`) is left over here. Files, links, commands and their arguments stay.
pub fn repair_json(value: &mut Value) {
    match value {
        Value::String(text) if !text.starts_with("file:") && !text.contains("://") => {
            *text = real_breaks(text);
        }
        Value::Array(list) => list.iter_mut().for_each(repair_json),
        Value::Object(map) => map
            .iter_mut()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "mac" | "shell" | "push" | "plugin" | "cwd" | "arguments" | "account" | "code"
                )
            })
            .for_each(|(_, item)| repair_json(item)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn repaired(line: &[&str]) -> Vec<String> {
        let mut args: Vec<String> = line.iter().map(|s| s.to_string()).collect();
        repair(&mut args);
        args
    }

    #[test]
    fn every_command_repairs_its_texts_and_keeps_the_rest() {
        assert_eq!(
            repaired(&["say", "--final", "--file", r"C:\neu\nx.pdf", r"Da.\nBitte"]),
            ["say", "--final", "--file", r"C:\neu\nx.pdf", "Da.\nBitte"]
        );
        assert_eq!(
            repaired(&[
                "ask",
                "--say",
                r"Los.\nGleich",
                "Second",
                r"Tu das.\nDann das"
            ]),
            [
                "ask",
                "--say",
                "Los.\nGleich",
                "Second",
                "Tu das.\nDann das"
            ]
        );
        assert_eq!(
            repaired(&[
                "approve",
                "--reason",
                "loeschen",
                "--said",
                r"Ja.\nLos",
                r"Weg.\nWeil alt"
            ]),
            [
                "approve",
                "--reason",
                "loeschen",
                "--said",
                r"Ja.\nLos",
                "Weg.\nWeil alt"
            ]
        );
        assert_eq!(
            repaired(&[
                "draft",
                "--to",
                "a@b.example",
                "--subject",
                r"Hallo\nDu",
                r"Hi,\n\nGruß"
            ]),
            [
                "draft",
                "--to",
                "a@b.example",
                "--subject",
                "Hallo Du",
                "Hi,\n\nGruß"
            ]
        );
        assert_eq!(
            repaired(&[
                "plan",
                r"Ziel.\nGanz",
                "--step",
                r"Eins\nZwei",
                "--title",
                r"T.\nU"
            ]),
            [
                "plan",
                "Ziel.\nGanz",
                "--step",
                "Eins Zwei",
                "--title",
                "T. U"
            ]
        );
        assert_eq!(
            repaired(&["step", "done", "1", "--command", r"printf Eins\nZwei"]),
            ["step", "done", "1", "--command", r"printf Eins\nZwei"]
        );
        assert_eq!(
            repaired(&["step", "add", r"Eins\nZwei"]),
            ["step", "add", "Eins Zwei"]
        );
        assert_eq!(
            repaired(&["show", r"Karte\nX.json", "--text", r"Da.\nBitte"]),
            ["show", r"Karte\nX.json", "--text", "Da.\nBitte"]
        );
        assert_eq!(
            repaired(&[
                "cart",
                "add",
                "--url",
                r"https://x.example/A\nB",
                "--name",
                r"Rad\nRot"
            ]),
            [
                "cart",
                "add",
                "--url",
                r"https://x.example/A\nB",
                "--name",
                "Rad Rot"
            ]
        );
    }

    #[test]
    fn commands_and_typed_text_are_never_touched() {
        for line in [
            &["mac", "run", r"printf Eins\nZwei"][..],
            &["mac", "run", "--", "x", "--why", r"A.\nB"],
            &["screen", "type", r"Eins\nZwei"],
            &["secret", "run", "x", "--env", "V", "--", r"Eins\nZwei"],
            &["app", "POST", "/x", r#"{"text":"A.\nB"}"#],
            &[
                "approve",
                "--all",
                r#"{"items":[{"mac":"x","why":"A.\nB"}]}"#,
            ],
            &["brain", "search", r"A.\nB"],
        ] {
            assert_eq!(repaired(line), line, "{line:?}");
        }
        assert_eq!(
            repaired(&[
                "mac",
                "run",
                r"printf Eins\nZwei",
                "--why",
                r"Alt.\nNeu liegt daneben"
            ]),
            [
                "mac",
                "run",
                r"printf Eins\nZwei",
                "--why",
                "Alt.\nNeu liegt daneben"
            ]
        );
    }

    #[test]
    fn cards_lose_only_the_doubly_escaped_break() {
        let mut card = json!({
            "title": "Eins.\\nZwei",
            "image": "file:Bild\\nX.png",
            "url": "https://x.example/A\\nB",
            "items": [{"mac": "printf A\\nB", "why": "Alt.\\nWeg damit"}, {"note": "C:\\neu"}],
            "price": 5
        });
        repair_json(&mut card);
        assert_eq!(
            card,
            json!({
                "title": "Eins.\nZwei",
                "image": "file:Bild\\nX.png",
                "url": "https://x.example/A\\nB",
                "items": [{"mac": "printf A\\nB", "why": "Alt.\nWeg damit"}, {"note": "C:\\neu"}],
                "price": 5
            })
        );
    }
}
