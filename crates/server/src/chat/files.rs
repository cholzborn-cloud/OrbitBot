//! Paths of an Orbi's own sandbox that a text names (used by delegations to carry files along).
//!
//! Pure: the text goes in, the paths come out. Since D26 nothing is attached to the chat from
//! the text of a message; only `botctl say --file` puts files into the chat.

/// The folders of an Orbi in its container.
pub const CONTAINER: [&str; 4] = [
    "/orbitbot/workspace/",
    "/orbitbot/attachments/",
    "/orbitbot/tmp/",
    "/tmp/",
];

/// Whether a path that stands bare in a text is over at `c`.
pub fn ends_bare(c: char) -> bool {
    c.is_whitespace() || "\"'`()[]<>,;*|„“".contains(c)
}

/// Where the path of a chip ends in `rest`: brackets may be part of a name ("Bericht (1).pptx"), as
/// in `result_files::named_paths`. One that never closes ends at the first `)`.
fn chip_end(rest: &str) -> Option<usize> {
    let line = rest.split('\n').next().unwrap_or_default();
    let mut depth = 0usize;
    for (at, c) in line.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
    }
    line.find(')')
        .or((line.len() < rest.len()).then_some(line.len()))
}

/// `path` without the punctuation behind it and a line number: `file.rs:120` points at a line.
fn plain(path: &str) -> &str {
    let path = path.trim_end().trim_end_matches(['.', ':', '!', '?', '/']);
    match path.rsplit_once(':') {
        Some((file, line)) if line.chars().all(|c| c.is_ascii_digit()) => file,
        _ => path,
    }
}

/// Files and folders of an Orbi's own sandbox that a text names, bare, in backticks or as a path chip.
/// `roots` are the folders that count, each with a `/` at the end (`App::own_folders`). What stands
/// in backticks may be one name with blanks or a command: first the whole of it, then its first word.
pub fn sandbox_paths(text: &str, roots: &[String]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(at) = roots
        .iter()
        .filter_map(|root| rest.find(root.as_str()))
        .min()
    {
        // A chip may hold blanks: `[x](datei:/orbitbot/workspace/a b.pdf)`.
        let chip = rest[..at].ends_with("(datei:");
        let ticked = rest[..at].ends_with('`');
        let own = at == 0 || chip || !rest[..at].ends_with(|c: char| c.is_alphanumeric());
        rest = &rest[at..];
        let end = if chip {
            chip_end(rest)
        } else {
            rest.find(ends_bare)
        }
        .unwrap_or(rest.len());
        let quoted = rest
            .find(['`', '\n'])
            .filter(|at| ticked && rest[*at..].starts_with('`'));
        for end in quoted.into_iter().chain([end]) {
            let path = plain(&rest[..end]);
            let inside = roots
                .iter()
                .any(|root| path.len() > root.len() && path.starts_with(root.as_str()));
            if own && inside && !path.contains("/..") && !paths.iter().any(|known| known == path) {
                paths.push(path.to_string());
            }
        }
        rest = &rest[end..];
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_an_orbi_straight_on_a_mac_are_found_and_none_of_another() {
        let root = |rest: &str| format!("/Users/x/.orbitbot-mac/{rest}/");
        let roots = [
            root("data/bots/ab/workspace"),
            root("data/bots/ab/attachments"),
            root("t/ab"),
        ];
        let text = "Fertig: /Users/x/.orbitbot-mac/data/bots/ab/workspace/a.pdf und `/Users/x/.orbitbot-mac/t/ab/b.csv`.";
        assert_eq!(
            sandbox_paths(text, &roots),
            [
                "/Users/x/.orbitbot-mac/data/bots/ab/workspace/a.pdf",
                "/Users/x/.orbitbot-mac/t/ab/b.csv"
            ]
        );
        for text in [
            "/Users/x/.orbitbot-mac/data/bots/cd/workspace/a.pdf",
            "/Users/x/.orbitbot-mac/data/orbitbot.sqlite",
            "/Users/x/.orbitbot-mac/data/bots/ab/MEMORY.md",
            "/Users/x/.orbitbot-mac/data/bots/ab/workspace/../../cd/x",
            "/tmp/x.csv",
            "/orbitbot/workspace/x",
        ] {
            assert!(sandbox_paths(text, &roots).is_empty(), "{text}");
        }
    }

    #[test]
    fn paths_of_the_own_sandbox_are_found_in_a_text() {
        let text = "Skript: /orbitbot/workspace/pv/a.py, Tests `/orbitbot/workspace/pv/test_a.py`. Blatt: [Blatt](datei:/orbitbot/workspace/pv/mein blatt.pdf). Code: /orbitbot/workspace/app/ und /tmp/x.csv:12. Film: /orbitbot/tmp/f.mp4. Nochmal /tmp/x.csv";
        assert_eq!(
            sandbox_paths(text, &CONTAINER.map(String::from)),
            [
                "/orbitbot/workspace/pv/a.py",
                "/orbitbot/workspace/pv/test_a.py",
                "/orbitbot/workspace/pv/mein blatt.pdf",
                "/orbitbot/workspace/app",
                "/tmp/x.csv",
                "/orbitbot/tmp/f.mp4",
            ]
        );
        // Names with blanks and brackets, as every second download has them.
        for (text, path) in [
            (
                "[R](datei:/orbitbot/workspace/Rechnung (1).pdf), bitte (bald)",
                "/orbitbot/workspace/Rechnung (1).pdf",
            ),
            (
                "Prüf `/orbitbot/workspace/Angebot Müller.pdf` und `das`",
                "/orbitbot/workspace/Angebot Müller.pdf",
            ),
            ("`/tmp/a (2).csv`", "/tmp/a (2).csv"),
            // A bracket that never closes, and a backtick that does not on its line.
            ("[R](datei:/tmp/a (2.csv) da", "/tmp/a (2.csv"),
            ("`/tmp/a.csv und\nmehr`", "/tmp/a.csv"),
        ] {
            let found = sandbox_paths(text, &CONTAINER.map(String::from));
            assert_eq!(found.first().map(String::as_str), Some(path), "{text}");
        }
        // A command in backticks still names its file, and two paths there are both found.
        let found = sandbox_paths(
            "`/orbitbot/workspace/a.py --x /tmp/b.csv`",
            &CONTAINER.map(String::from),
        );
        for path in ["/orbitbot/workspace/a.py", "/tmp/b.csv"] {
            assert!(found.iter().any(|known| known == path), "{found:?}");
        }
        // Never the whole workspace, a login, another root or a way out.
        for text in [
            "/orbitbot/workspace/",
            "/orbitbot/home/.claude/.credentials.json",
            "/Users/x/tmp/y",
            "/tmp/../orbitbot/home/x",
            "https://host.example/tmp/y",
        ] {
            assert!(
                sandbox_paths(text, &CONTAINER.map(String::from)).is_empty(),
                "{text}"
            );
        }
    }
}
