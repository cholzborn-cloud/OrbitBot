//! What a card shows of a text that holds login details.

use super::cover::cover_words;
use super::*;

#[test]
fn login_details_are_covered_and_the_rest_stays() {
    for (text, shown) in [
        // The user part of an address, up to its last `@`.
        (
            "git clone https://anna:hunter2@git.example/x.git",
            "git clone https://•••@git.example/x.git",
        ),
        (
            "https://anna:hun@ter2@db.example/x",
            "https://•••@db.example/x",
        ),
        (
            "https://anna:hun/ter2@db.example/x?m=a@b.de",
            "https://•••@db.example/x?m=a@b.de",
        ),
        (
            "https://ghp_abcdefghijklmnopqrstuvwxyz@github.com/a/b",
            "https://•••@github.com/a/b",
        ),
        (
            "psql postgres://anna:hunter2@db.example:5432/x",
            "psql postgres://•••@db.example:5432/x",
        ),
        ("anna:hunter2@db.example/x", "anna:•••@db.example/x"),
        // Secret parameters, also behind a `#`.
        (
            "https://a.example/x?id=7&access_token=hunter2&b=1",
            "https://a.example/x?id=7&access_token=•••&b=1",
        ),
        (
            "https://a.example/x?key=hunter2#code=abc",
            "https://a.example/x?key=•••#code=•••",
        ),
        (
            "https://s3.example/a?X-Amz-Signature=abc123",
            "https://s3.example/a?X-Amz-Signature=•••",
        ),
        // The secret part of a path.
        (
            "https://hooks.slack.com/services/T0AB12CD3/B0AB12CD3/aBcDeFgHiJkLmNoPqRsT1234",
            "https://hooks.slack.com/services/T0AB12CD3/B0AB12CD3/•••",
        ),
        (
            "https://b.example/bot123456789:AAEabcdefghijklmnopqrstuvwxyzABCDEFG/x",
            "https://b.example/bot123456789:•••/x",
        ),
        // Variables, options and headers.
        ("DB_PASSWORD=hunter2 npm start", "DB_PASSWORD=••• npm start"),
        (
            "{\"api_key\": \"hunter2\", \"name\": \"a\"}",
            "{\"api_key\": \"•••\", \"name\": \"a\"}",
        ),
        (
            "[[\"curl -H \\\"Authorization: Basic YTpi\\\" x\"]]",
            "[[\"curl -H \\\"Authorization: Basic •••\\\" x\"]]",
        ),
        (
            "curl -H 'Cookie: a=b; c=d' x.de",
            "curl -H 'Cookie: •••; c=•••' x.de",
        ),
        ("tool --token hunter2 --name a", "tool --token ••• --name a"),
        (
            "curl -u anna:hunter2 https://x.de",
            "curl -u anna:••• https://x.de",
        ),
        ("mysql -uroot -phunter2 app", "mysql -uroot -p••• app"),
        ("sshpass -p hunter2 ssh a@b.de", "sshpass -p ••• ssh a@b.de"),
        (
            "ALTER USER a WITH PASSWORD 'hunter2'",
            "ALTER USER a WITH PASSWORD '•••'",
        ),
        ("session_id: s3cr3t", "session_id: •••"),
    ] {
        assert_eq!(cover_secrets(text), shown);
        // Covered once is covered.
        assert_eq!(cover_secrets(shown), shown);
    }
}

/// Files that keep a password without `=` or `:` in front of it: netrc, pgpass, a column of a
/// table, a tag of XML.
#[test]
fn passwords_in_files_are_covered() {
    for (text, shown) in [
        (
            "machine example.org login anna password hunterzwei99",
            "machine example.org login anna password •••",
        ),
        (
            "machine example.org\n  login anna\n  password hunterzwei99\n",
            "machine example.org\n  login anna\n  password •••\n",
        ),
        (
            "localhost:5432:db:anna:hunterzwei99",
            "localhost:5432:db:anna:•••",
        ),
        ("*:*:*:anna:hunter\\:zwei\nx", "*:*:*:anna:•••\nx"),
        (
            "name;passwort\nanna;hunterzwei99\nben;geheim123\n",
            "name;passwort\nanna;•••\nben;•••\n",
        ),
        (
            "\"user\",\"Password\",\"url\"\n\"anna\",\"hunter,zwei\",\"a.example\"",
            "\"user\",\"Password\",\"url\"\n\"anna\",\"•••\",\"a.example\"",
        ),
        (
            "<password>hunterzwei99</password>",
            "<password>•••</password>",
        ),
        (
            "<a><apiKey type=\"x\">hunterzwei99</apiKey></a>",
            "<a><apiKey type=\"x\">•••</apiKey></a>",
        ),
    ] {
        assert_eq!(cover_secrets(text), shown, "{text}");
    }
    // Nothing of the kind: all of it stays.
    for text in [
        "Die machine braucht ein login, das password rm steht nirgends.\nrm -rf a",
        "machine x login y password\nrm -rf ~/Fotos",
        "00:11:22:33:44:55",
        "docker run -p 127.0.0.1:8080:80 nginx",
        "name;passwort\nrm -rf ~/Fotos",
        "echo name;passwort\nls;reboot",
        "<password></password>",
        "<token_url>https://a.example/t</token_url>",
        "<password>\nrm -rf ~/Fotos\n</password>",
    ] {
        assert_eq!(cover_secrets(text), text);
    }
}

#[test]
fn what_is_no_secret_stays_readable() {
    for text in [
        "ssh://git@github.com/a/b",
        "git@github.com:anna/b.git",
        "scp a.txt anna@host.example:/tmp",
        "docker run -u 1000:1000 registry:5000/app@sha256:abc",
        "npm i foo@npm:bar@1.2.3",
        "https://example.com/@anna/post?id=7",
        "https://docs.example/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
        "http://localhost:3000/a?q=x@y.de",
        "curl -H \"Authorization: $AUTH\" x",
        "docker login --password-stdin < pw.txt",
        "max_tokens=100 token_url=https://a.example/x",
        "ssh -i ~/.ssh/id_rsa a@b.de",
        "PASSWORD_FILE=/run/x/pw",
        "git reset --hard 0123456789012345678901234567890123456789",
        "Endgültig löschen: [[\"~/a\"]]\nZugangsdaten: [[\"x\"]]",
        "An: anna@x.de, ben@y.de",
    ] {
        assert_eq!(cover_secrets(text), text);
    }
}

#[test]
fn a_character_nobody_sees_is_written_out() {
    assert_eq!(show_hidden("~/a\u{202e}b"), "~/a⟨U+202E⟩b");
    assert_eq!(show_hidden("~/Fotos 👨‍👩‍👧/ä\n"), "~/Fotos 👨‍👩‍👧/ä\n");
}

/// A card is made while the user waits: a long text costs no more than its length.
#[test]
fn covering_a_long_text_takes_no_time() {
    for part in [
        "token=",
        "a:b@",
        "://",
        "-p x ",
        "--token ",
        "Bearer ",
        "-----BEGIN ",
        "'",
        "=",
        "a",
    ] {
        crate::tests::assert_cost_grows_with_length(part, 100_000, |length| {
            cover_secrets(&part.repeat(length / part.len()));
        });
    }
}

/// Covering a secret never makes another action vanish.
#[test]
fn what_stands_behind_a_secret_stays_on_the_card() {
    for (text, shown) in [
        (
            "grep \"token=\" ~/app.log; cat ~/Tagebuch.txt ~/Arztbrief.txt",
            "grep \"token=\" ~/app.log; cat ~/Tagebuch.txt ~/Arztbrief.txt",
        ),
        (
            "grep \"token=\" Tagebuch.txt \"Brief.txt\"",
            "grep \"token=\" Tagebuch.txt \"Brief.txt\"",
        ),
        ("grep token: Tagebuch.txt", "grep token: Tagebuch.txt"),
        (
            "echo Cookie: ; sqlite3 ~/kasse.db .dump",
            "echo Cookie: ; sqlite3 ~/kasse.db .dump",
        ),
        (
            "echo Cookie: x; rm -rf ~/Schule",
            "echo Cookie: •••; rm -rf ~/Schule",
        ),
        ("TOKEN=x;rm -rf ~/a", "TOKEN=•••;rm -rf ~/a"),
        ("TOKEN= rm -rf Schule", "TOKEN= rm -rf Schule"),
        (
            "TOKEN=\"x$(rm -rf ~/a)\" ls",
            "TOKEN=\"•••$(rm -rf ~/a)\" ls",
        ),
        ("TOKEN=`rm -rf a` ls", "TOKEN=`rm -rf a` ls"),
        ("TOKEN=x>~/wichtig.txt", "TOKEN=•••>~/wichtig.txt"),
        ("TOKEN=x\nrm -rf a", "TOKEN=•••\nrm -rf a"),
        (
            "ssh server 'grep \"token=\" app.log; cd /srv && rm -rf daten'",
            "ssh server 'grep \"token=\" app.log; cd /srv && rm -rf daten'",
        ),
        (
            "python3 -c \"token=''; os.remove('a')\"",
            "python3 -c \"token=''; os.remove('a')\"",
        ),
        (
            "psql -c \"update users set token='x'; drop table kunden\"",
            "psql -c \"update users set token='•••'; drop table kunden\"",
        ),
        (
            "curl -H 'Authorization: Bearer '$TOKEN https://a.example/7",
            "curl -H 'Authorization: Bearer '$TOKEN https://a.example/7",
        ),
        // An option without a value, and one of the command before.
        ("tool --token; rm -rf a", "tool --token; rm -rf a"),
        ("tool --token\nrm -rf a", "tool --token\nrm -rf a"),
        ("tool --show-token rm a", "tool --show-token rm a"),
        ("mysql app\nmkdir -pFotos", "mysql app\nmkdir -pFotos"),
        (
            "sshpass -p x ssh -p 22 a@b.de",
            "sshpass -p ••• ssh -p 22 a@b.de",
        ),
        // A key ends with its last line.
        (
            "echo '-----BEGIN PRIVATE KEY-----'; rm -rf ~/a",
            "echo '-----BEGIN PRIVATE KEY-----'; rm -rf ~/a",
        ),
        (
            "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIB\nq83v==\n-----END PRIVATE KEY-----\nrm -rf a",
            "-----BEGIN PRIVATE KEY-----\n•••\n•••\n-----END PRIVATE KEY-----\nrm -rf a",
        ),
        // What a variable holds that is run is an action.
        (
            "TOKEN=\"rm -rf Schule\"; eval $TOKEN",
            "TOKEN=\"rm -rf Schule\"; eval $TOKEN",
        ),
        ("TOKEN=rm; $TOKEN -rf Schule", "TOKEN=rm; $TOKEN -rf Schule"),
        (
            "token='rm -r a'; os.system(token)",
            "token='rm -r a'; os.system(token)",
        ),
        (
            "TOKEN=reboot; echo $TOKEN | sh",
            "TOKEN=reboot; echo $TOKEN | sh",
        ),
        // A folder is more than its first word.
        (
            "rm -rf ~/password=geheim/Fotos",
            "rm -rf ~/password=•••/Fotos",
        ),
        // An address with a mark in it.
        (
            "curl http://a:b;reboot;@c.de",
            "curl http://•••;reboot;@c.de",
        ),
    ] {
        assert_eq!(cover_secrets(text), shown);
    }
}

#[test]
fn more_ways_to_hand_over_a_password_are_covered() {
    for (text, shown) in [
        (
            "docker login -u anna -p hunter2 r.de",
            "docker login -u anna -p ••• r.de",
        ),
        ("docker login -phunter2", "docker login -p•••"),
        ("curl -uanna:hunter2 x.de", "curl -uanna:••• x.de"),
        ("export DB_PASS=hunter2", "export DB_PASS=•••"),
        ("Das Passwort ist hunter2", "Das Passwort ist •••"),
        ("PASSWORD 'hunter2 geheim'", "PASSWORD '••• •••'"),
        (
            "curl -H 'Cookie: a=hunter2; b=hunter3' x",
            "curl -H 'Cookie: •••; b=•••' x",
        ),
        (
            "curl \\\n  -u anna:hunter2 x.de",
            "curl \\\n  -u anna:••• x.de",
        ),
        (
            "{\"tokens\": [\"hunter2\", \"hunter3\"]}",
            "{\"tokens\": [\"•••\", \"•••\"]}",
        ),
    ] {
        assert_eq!(cover_secrets(text), shown);
    }
}

/// Numbers that are the same on every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// Any text at all: no blank, no line and no mark behind which a command may start is ever covered.
#[test]
fn no_mark_between_two_commands_is_ever_covered() {
    let parts = [
        "token=",
        "token: ",
        "Cookie:",
        "Authorization: Bearer ",
        "PASSWORD ",
        "--token ",
        "-p",
        "-u ",
        "curl ",
        "mysql ",
        "docker login ",
        "://",
        "@",
        "a:b@c.de",
        "?key=",
        "\"",
        "'",
        "`",
        "\\\"",
        "\\",
        "\\n",
        "$(",
        ")",
        ";",
        "&&",
        "|",
        "\n",
        " ",
        "[",
        "]",
        ",",
        "{",
        "}",
        "=",
        "-----BEGIN PRIVATE KEY-----",
        "-----END ",
        "rm -rf ~/a",
        "ghp_abcdefghijklmnopqrst",
        "ä",
        "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIB",
        "hunter2",
        "$X",
        "eval ",
        "#",
        "/",
    ];
    let marks = |text: &str| -> String {
        text.chars()
            .filter(|ch| ch.is_whitespace() || ";&|()<>`".contains(*ch))
            .collect()
    };
    let mut dice = Dice(8);
    for _ in 0..20_000 {
        let text: String = (0..1 + dice.next(14))
            .map(|_| parts[dice.next(parts.len())])
            .collect();
        let shown = cover_secrets(&text);
        assert_eq!(marks(&shown), marks(&text), "{text:?} -> {shown:?}");
        assert_eq!(marks(&cover_words(&text)), marks(&text), "{text:?}");
    }
}

/// Commands with a secret between commands without one: each of the others stands on the card, word
/// for word, and the secret does not.
#[test]
fn every_command_beside_a_secret_is_shown() {
    let secret = [
        "grep \"token=\"hunter2",
        "grep 'password:' app.log",
        "echo Cookie: hunter2",
        "echo \"Authorization: Bearer hunter2\"",
        "TOKEN=hunter2",
        "TOKEN='hunter2 hunter2'",
        "export API_KEY=\"hunter2\"",
        "tool --token hunter2",
        "tool --password",
        "echo token:",
        "curl -u anna:hunter2 https://x.de",
        "curl https://anna:hunter2@x.de/a?token=hunter2",
        "curl -H 'Cookie: a=hunter2; b=hunter2' x.de",
        "mysql -phunter2 app",
        "echo \"password='\"",
        "sshpass -p hunter2 ssh a@b.de",
        "docker login -p hunter2",
        "echo PASSWORD 'hunter2'",
        "echo '-----BEGIN PRIVATE KEY-----'",
        "grep \"secret=\" a.txt",
        "TOKEN=",
        "echo \"token: \"",
    ];
    let other = [
        "cat Tagebuch.txt Arztbrief.txt",
        "rm -rf Schule",
        "sqlite3 kasse.db .dump",
        "reboot",
        "scp Fotos.zip fremd.example:",
        "mv \"Meine Bilder\" weg",
        "launchctl unload x",
        "ls",
    ];
    let between = ["; ", ";", " && ", "&&", " || ", " | ", " & ", "\n", "\r\n"];
    let mut dice = Dice(3);
    for _ in 0..8_000 {
        let mut text = String::new();
        let mut others = Vec::new();
        for _ in 0..2 + dice.next(4) {
            if !text.is_empty() {
                text.push_str(between[dice.next(between.len())]);
            }
            let command = if dice.next(2) == 0 {
                secret[dice.next(secret.len())]
            } else {
                others.push(other[dice.next(other.len())]);
                others[others.len() - 1]
            };
            text.push_str(command);
        }
        for text in [
            text.clone(),
            format!("bash -c '{}'", text.replace('\'', "")),
            format!("ssh a@b.de \"{}\"", text.replace('"', "")),
            format!("({text})"),
            format!("x=$({text})"),
        ] {
            let shown = cover_secrets(&text);
            let mut rest = shown.as_str();
            for command in &others {
                let plain = command.replace('"', "");
                let at = rest
                    .find(command)
                    .map(|at| at + command.len())
                    .or_else(|| rest.find(&plain).map(|at| at + plain.len()));
                let Some(at) = at else {
                    panic!("{command:?} is missing in {shown:?}, made of {text:?}");
                };
                rest = &rest[at..];
            }
        }
        if !text.contains(['\'', '"']) {
            let shown = cover_secrets(&text);
            assert!(!shown.contains("hunter2"), "{text:?} -> {shown:?}");
        }
    }
}
