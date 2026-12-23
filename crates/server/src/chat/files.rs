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

/// Files and folders of an Orbi's own sandbox that a text names, bare or as a path chip.
/// `roots` are the folders that count, each with a `/` at the end (`App::own_folders`).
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
        let own = at == 0 || chip || !rest[..at].ends_with(|c: char| c.is_alphanumeric());
        rest = &rest[at..];
        let end = if chip {
            rest.find([')', '\n'])
        } else {
            rest.find(|c: char| c.is_whitespace() || "\"'`()[]<>,;*|„“".contains(c))
        }
        .unwrap_or(rest.len());
        let mut path = rest[..end].trim_end_matches(['.', ':', '!', '?', '/']);
        // `file.rs:120` points at a line.
        if let Some((file, line)) = path.rsplit_once(':')
            && line.chars().all(|c| c.is_ascii_digit())
        {
            path = file;
        }
        let inside = roots
            .iter()
            .any(|root| path.len() > root.len() && path.starts_with(root.as_str()));
        if own && inside && !path.contains("/..") && !paths.iter().any(|known| known == path) {
            paths.push(path.to_string());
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
