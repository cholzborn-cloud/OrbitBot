//! The shared skill library: one Markdown file per skill in `DATA_DIR/skills`, with the
//! description in a small front matter. Every Orbi sees names and descriptions in its
//! prompt and loads a body with `botctl skill <name>`.

use std::path::Path;

pub struct Skill {
    pub name: String,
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

fn parse(name: &str, text: &str) -> Skill {
    let text = text.replace("\r\n", "\n");
    let (description, body) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map(|(head, body)| {
            let description = head
                .lines()
                .find_map(|l| l.strip_prefix("description:"))
                .unwrap_or_default()
                .trim()
                .to_string();
            (description, body)
        })
        .unwrap_or((String::new(), text.as_str()));
    Skill {
        name: name.into(),
        description,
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
    let text = format!(
        "---\ndescription: {description}\n---\n{}\n",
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
    fn saves_lists_and_loads() {
        let dir = std::env::temp_dir().join(format!("orbitbot-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list(&dir).is_empty());
        let skill = Skill {
            name: "pdf-bauen".into(),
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
