//! The shared skill library: one Markdown file per skill in `DATA_DIR/skills`, with the
//! description in a small front matter. Every Orbi sees names and descriptions in its
//! prompt and loads a body with `botctl skill <name>`. `name` is the short name for files and
//! commands; `title` is the name as the user typed it, when there is one.

use std::path::Path;

pub struct Skill {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub body: String,
}

pub fn valid_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
}

/// The short name of a typed one, as the app's editor builds it (`skills.js`).
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            'à' | 'á' | 'â' | 'ã' | 'å' => out.push('a'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ò' | 'ó' | 'ô' | 'õ' => out.push('o'),
            'ù' | 'ú' | 'û' => out.push('u'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    out.truncate(40);
    out.trim_end_matches('-').to_string()
}

/// The words of `message` that make up the short name `name`, as the user wrote them
/// ("Packliste schreiben" for "packliste-schreiben").
pub fn title_in(message: &str, name: &str) -> Option<String> {
    let words: Vec<&str> = message.split_whitespace().collect();
    (1..=6).find_map(|length| {
        words.windows(length).find_map(|run| {
            let text = run.join(" ");
            let text = text.trim_matches(|c: char| !c.is_alphanumeric());
            if slug(text) != name || text.chars().count() > 60 {
                return None;
            }
            let mut chars = text.chars();
            let first = chars.next()?;
            Some(first.to_uppercase().chain(chars).collect())
        })
    })
}

fn parse(name: &str, text: &str) -> Skill {
    let text = text.replace("\r\n", "\n");
    let (head, body) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .unwrap_or(("", text.as_str()));
    let field = |key: &str| {
        head.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(str::trim)
    };
    Skill {
        name: name.into(),
        title: field("title:").filter(|t| !t.is_empty()).map(String::from),
        description: field("description:").unwrap_or_default().into(),
        body: body.trim().into(),
    }
}

pub fn load(dir: &Path, name: &str) -> Option<Skill> {
    if !valid_name(name) {
        return None;
    }
    let path = dir.join(format!("{name}.md"));
    // Only plain files: never follow a link.
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    Some(parse(name, &std::fs::read_to_string(path).ok()?))
}

pub fn list(dir: &Path) -> Vec<Skill> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".md")
                .map(String::from)
        })
        .collect();
    names.sort();
    names.iter().filter_map(|n| load(dir, n)).collect()
}

pub fn save(dir: &Path, skill: &Skill) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let description = skill.description.replace('\n', " ");
    // A save without a title (a taught skill, an older client) keeps the one the user typed.
    let title = skill
        .title
        .clone()
        .or_else(|| load(dir, &skill.name)?.title)
        .map(|t| t.replace(char::is_control, " "));
    let title = title.map_or(String::new(), |t| format!("title: {}\n", t.trim()));
    let text = format!(
        "---\n{title}description: {description}\n---\n{}\n",
        skill.body.trim()
    );
    let temp = dir.join(format!(".{}.tmp", skill.name));
    std::fs::write(&temp, text)?;
    std::fs::rename(temp, dir.join(format!("{}.md", skill.name)))
}

pub fn delete(dir: &Path, name: &str) -> bool {
    valid_name(name) && std::fs::remove_file(dir.join(format!("{name}.md"))).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_crlf_and_plain_files() {
        let crlf = parse("a", "---\r\ndescription: Hi\r\n---\r\nBody\r\n");
        assert_eq!(
            (crlf.description.as_str(), crlf.body.as_str()),
            ("Hi", "Body")
        );
        let plain = parse("b", "Just text\n");
        assert_eq!(
            (plain.description.as_str(), plain.body.as_str()),
            ("", "Just text")
        );
    }

    #[test]
    fn the_typed_title_stays_until_a_new_one_is_sent() {
        let dir = temp_dir("title");
        let mut skill = Skill {
            name: "pruefung-fuer-aerzte".into(),
            title: Some("Prüfung für Ärzte:\nÜberblick & Co".into()),
            description: "d".into(),
            body: "b".into(),
        };
        let loaded = || load(&dir, "pruefung-fuer-aerzte").unwrap();
        save(&dir, &skill).unwrap();
        assert_eq!(loaded().title.unwrap(), "Prüfung für Ärzte: Überblick & Co");
        skill.title = None;
        skill.body = "neu".into();
        save(&dir, &skill).unwrap();
        assert_eq!(loaded().title.unwrap(), "Prüfung für Ärzte: Überblick & Co");
        assert_eq!(loaded().body, "neu");
        assert!(
            parse("old", "---\ndescription: x\n---\ny\n")
                .title
                .is_none()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saves_lists_and_loads() {
        let dir = std::env::temp_dir().join(format!("orbitbot-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list(&dir).is_empty());
        let skill = Skill {
            name: "pdf-bauen".into(),
            title: None,
            description: "PDF aus Markdown\nbauen".into(),
            body: "1. pandoc nutzen".into(),
        };
        save(&dir, &skill).unwrap();
        let all = list(&dir);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].description, "PDF aus Markdown bauen");
        assert_eq!(load(&dir, "pdf-bauen").unwrap().body, "1. pandoc nutzen");
        assert!(load(&dir, "../x").is_none());
        assert!(!valid_name("Gross") && !valid_name("-x") && valid_name("a-1"));
        assert!(delete(&dir, "pdf-bauen"));
        assert!(list(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orbitbot-skills-{name}-{}-{}",
            std::process::id(),
            crate::short_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_are_short_ascii_slugs() {
        assert!(valid_name(&"a".repeat(40)));
        assert!(!valid_name(&"a".repeat(41)));
        assert!(!valid_name(""));
        for bad in ["größe", "a/b", "..", "a..b", "a b", "a_b", "A"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_link_is_never_followed() {
        let dir = temp_dir("link");
        let outside = temp_dir("outside");
        std::fs::write(
            outside.join("secret.md"),
            "---\ndescription: x\n---\ngeheim\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("secret.md"), dir.join("link.md")).unwrap();
            assert!(load(&dir, "link").is_none());
            assert!(list(&dir).is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn delete_stays_inside_the_folder() {
        let dir = temp_dir("delete");
        let inner = dir.join("skills");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(dir.join("x.md"), "keep").unwrap();
        assert!(!delete(&inner, "../x"));
        assert!(dir.join("x.md").exists());
        assert!(!delete(&inner, "missing"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_leaves_no_temp_file_and_replaces_the_old_text() {
        let dir = temp_dir("save");
        let mut skill = Skill {
            name: "x".into(),
            title: None,
            description: "d".into(),
            body: "eins".into(),
        };
        save(&dir, &skill).unwrap();
        skill.body = "zwei".into();
        save(&dir, &skill).unwrap();
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(files, ["x.md"]);
        assert_eq!(load(&dir, "x").unwrap().body, "zwei");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
