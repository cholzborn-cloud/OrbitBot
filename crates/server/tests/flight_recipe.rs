//! The flight recipe of the travel module is one command: it opens the search, waits for the
//! first hits and reads them. Separate steps with fixed pauses made a search take 72 seconds.

use std::process::Command;

#[test]
fn the_flight_recipe_opens_waits_and_reads_in_one_command() {
    let prompt = include_str!("../../../share/prompts/modules/reisen.md");
    let recipe = prompt
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("`botctl browser open \"https://www.kayak.de/"))
        .expect("the recipe")
        .trim_matches('`');
    let dir = std::env::temp_dir().join(format!("orbitbot-flight-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The page needs three looks until the hits are there.
    let script = format!(
        "cd '{}'; rm -f n; sleep() {{ :; }}\n\
         botctl() {{ [ \"$2\" = snapshot ] || return 0; echo >> n\n\
         [ \"$(wc -l < n)\" -lt 3 ] || printf '%s\\n' 'checkbox \"Strecke 1: MUC 12:50. W' 'StaticText \"157 €\"'; }}\n\
         {recipe}",
        dir.display()
    );
    let out = Command::new("sh").args(["-c", &script]).output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(out.contains("Strecke 1") && out.contains("157 €"), "{out}");
}
